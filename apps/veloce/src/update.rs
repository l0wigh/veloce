//! `veloce update` : binaire signé (minisign), remplacé sur place.

use std::io::Write;

use anyhow::{Context, Result, bail, ensure};
use minisign_verify::{PublicKey, Signature};
use veloce_core::config::UpdateConfig;

const MAX_BINARY: usize = 100_000_000;

fn target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Version annoncée par le commentaire signé `veloce <version> <cible>`, si elle
/// est plus récente. Le commentaire est signé : on ne peut ni resservir une
/// ancienne version ni servir le binaire d'une autre machine.
fn newer(comment: &str, current: &str) -> Result<Option<String>> {
    let fields: Vec<&str> = comment.split_whitespace().collect();
    let ["veloce", offered, built_for] = fields[..] else {
        bail!("commentaire signé inattendu : {comment}");
    };
    ensure!(built_for == target(), "binaire destiné à {built_for}");
    let offered_number = version(offered).context("version illisible")?;
    Ok((Some(offered_number) > version(current)).then(|| offered.to_owned()))
}

async fn download(client: &reqwest::Client, url: &str, max: usize) -> Result<Vec<u8>> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(body.len() + chunk.len() <= max, "{url} : trop gros");
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Renvoie la version disponible et le binaire vérifié, s'il est plus récent.
async fn fetch(config: &UpdateConfig, current: &str) -> Result<Option<(String, Vec<u8>)>> {
    let base = config.url.trim_end_matches('/');
    ensure!(
        base.starts_with("https://") || base.starts_with("http://127.0.0.1"),
        "l'adresse de mise à jour doit être en https"
    );
    let key = PublicKey::from_base64(&config.public_key).context("clé publique invalide")?;
    let client = reqwest::Client::builder()
        .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let name = format!("veloce-{}", target());
    let signature = download(&client, &format!("{base}/{name}.minisig"), 4_096).await?;
    let signature = Signature::decode(std::str::from_utf8(&signature)?)?;
    let Some(offered) = newer(signature.trusted_comment(), current)? else {
        return Ok(None);
    };
    let binary = download(&client, &format!("{base}/{name}"), MAX_BINARY).await?;
    key.verify(&binary, &signature, false)
        .context("signature refusée : rien n'a été modifié")?;
    Ok(Some((offered, binary)))
}

pub async fn run(config: Option<UpdateConfig>, check: bool) -> Result<()> {
    let config = config.context(
        "aucune source de mise à jour : ajouter `[update]` (url, public_key) à la config globale",
    )?;
    let current = env!("CARGO_PKG_VERSION");
    let Some((offered, binary)) = fetch(&config, current).await? else {
        println!("Déjà à jour ({current}).");
        return Ok(());
    };
    if check {
        println!("Version {offered} disponible (actuelle : {current}).");
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let staged = exe.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
    options.open(&staged)?.write_all(&binary)?;
    let replaced = self_replace::self_replace(&staged);
    std::fs::remove_file(&staged)?;
    replaced?;
    println!("Mis à jour : {current} → {offered}. Relancer `veloce serve` s'il tourne.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn only_a_newer_build_for_this_machine_is_accepted() {
        let comment = |v: &str| format!("veloce {v} {}", target());
        assert_eq!(
            newer(&comment("0.2.0"), "0.1.0").unwrap().as_deref(),
            Some("0.2.0")
        );
        assert_eq!(newer(&comment("0.1.0"), "0.1.0").unwrap(), None);
        assert_eq!(newer(&comment("0.0.9"), "0.1.0").unwrap(), None);
        assert!(newer("veloce 9.0.0 plan9-mips", "0.1.0").is_err());
        assert!(newer("autre chose", "0.1.0").is_err());
    }

    async fn serve(binary: Vec<u8>, signature: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 2048];
                let n = socket.read(&mut request).await.unwrap();
                let line = String::from_utf8_lossy(&request[..n]).into_owned();
                let body = if line.split(' ').nth(1).unwrap().ends_with(".minisig") {
                    signature.clone().into_bytes()
                } else {
                    binary.clone()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        url
    }

    #[tokio::test]
    async fn a_tampered_binary_is_refused() {
        let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let comment = format!("veloce 9.0.0 {}", target());
        let signature = minisign::sign(
            None,
            &keys.sk,
            std::io::Cursor::new(b"binaire"),
            Some(&comment),
            None,
        )
        .unwrap()
        .into_string();
        let config = |url| UpdateConfig {
            url,
            public_key: keys.pk.to_base64(),
        };

        let url = serve(b"binaire".to_vec(), signature.clone()).await;
        let found = fetch(&config(url), "0.1.0").await.unwrap().unwrap();
        assert_eq!(found, ("9.0.0".to_owned(), b"binaire".to_vec()));
        let url = serve(b"pirate".to_vec(), signature).await;
        assert!(fetch(&config(url), "0.1.0").await.is_err());
    }
}
