//! `veloce update`: signed binary (minisign), replaced in place.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use minisign_verify::{PublicKey, Signature};
use veloce_core::config::UpdateConfig;
use veloce_i18n::t;

const MAX_BINARY: usize = 100_000_000;

fn target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Version announced by the signed comment `veloce <version> <target>`, if it
/// is newer. The comment is signed: one can neither serve an old version again
/// nor serve the binary of another machine.
fn newer(comment: &str, current: &str) -> Result<Option<String>> {
    let fields: Vec<&str> = comment.split_whitespace().collect();
    let ["veloce", offered, built_for] = fields[..] else {
        bail!(t!("app.update.unexpected_comment", comment = comment));
    };
    ensure!(
        built_for == target(),
        t!("app.update.wrong_target", target = built_for)
    );
    let offered_number = version(offered).context(t!("app.update.bad_version"))?;
    Ok((Some(offered_number) > version(current)).then(|| offered.to_owned()))
}

/// Longest wait for the signature, a few hundred bytes: the interface waits for
/// it. The binary has the longer limit of the client.
const LOOKUP: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 5 } else { 15 });

async fn download(client: &reqwest::Client, url: &str, max: usize) -> Result<Vec<u8>> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            body.len() + chunk.len() <= max,
            t!("app.update.too_big", url = url)
        );
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The version announced by the release, if it is newer. Only reads the
/// signature; the binary is verified when it is installed.
pub(crate) async fn newer_available(
    config: &UpdateConfig,
    current: &str,
) -> Result<Option<String>> {
    Ok(announced(config, current).await?.map(|a| a.version))
}

struct Announced {
    client: reqwest::Client,
    url: String,
    key: PublicKey,
    signature: Signature,
    version: String,
}

async fn announced(config: &UpdateConfig, current: &str) -> Result<Option<Announced>> {
    let base = config.url.trim_end_matches('/');
    ensure!(
        base.starts_with("https://") || base.starts_with("http://127.0.0.1"),
        t!("app.update.https_required")
    );
    let key = PublicKey::from_base64(&config.public_key).context(t!("app.update.bad_key"))?;
    let client = reqwest::Client::builder()
        .user_agent(concat!("veloce/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let url = format!("{base}/veloce-{}", target());
    let signature_url = format!("{url}.minisig");
    let signature = download(&client, &signature_url, 4_096);
    let signature = tokio::time::timeout(LOOKUP, signature)
        .await
        .with_context(|| t!("app.update.silent", url = base))??;
    let signature = Signature::decode(std::str::from_utf8(&signature)?)?;
    let Some(version) = newer(signature.trusted_comment(), current)? else {
        return Ok(None);
    };
    Ok(Some(Announced {
        client,
        url,
        key,
        signature,
        version,
    }))
}

/// Returns the available version and the verified binary, if it is newer.
pub(crate) async fn fetch(
    config: &UpdateConfig,
    current: &str,
) -> Result<Option<(String, Vec<u8>)>> {
    let Some(found) = announced(config, current).await? else {
        return Ok(None);
    };
    let binary = download(&found.client, &found.url, MAX_BINARY).await?;
    found
        .key
        .verify(&binary, &found.signature, false)
        .context(t!("app.update.bad_signature"))?;
    Ok(Some((found.version, binary)))
}

/// Writes a verified binary next to the one it will replace, and tries it.
pub(crate) fn stage(binary: &[u8], staged: &Path) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
    let mut file = options.open(staged)?;
    file.write_all(binary)?;
    // Whole on the disk before it takes a place.
    file.sync_all()?;
    drop(file);
    // Signed, but maybe built for a newer system: a binary that does not start
    // could not even repair itself.
    if !try_starting(staged) {
        std::fs::remove_file(staged)?;
        anyhow::bail!(t!("app.update.does_not_start"));
    }
    Ok(())
}

/// Runs `staged --version`. Another thread of this process that forks while
/// `staged` is open for writing leaves the child holding that descriptor until
/// it execs its own program: the kernel then refuses to exec `staged` with
/// ETXTBSY. That refusal is not about the binary, so it is retried; anything
/// else is the answer.
///
/// The wait is a time, not a number of tries: the child holds the descriptor
/// until the scheduler lets it reach its exec, which on a loaded machine takes
/// as long as it takes (it is no longer the case once it has run). The limit
/// only stops a descriptor that would never be released.
fn try_starting(staged: &Path) -> bool {
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);
    let start = std::time::Instant::now();
    loop {
        match std::process::Command::new(staged).arg("--version").output() {
            Ok(output) => return output.status.success(),
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && start.elapsed() < PATIENCE =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => return false,
        }
    }
}

pub async fn run(config: Option<UpdateConfig>, check: bool) -> Result<()> {
    let config = config.context(t!("app.update.no_source"))?;
    let current = env!("CARGO_PKG_VERSION");
    let Some((offered, binary)) = fetch(&config, current).await? else {
        println!("{}", t!("app.update.up_to_date", current = current));
        return Ok(());
    };
    if check {
        println!(
            "{}",
            t!("app.update.available", offered = offered, current = current)
        );
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let staged = exe.with_extension("new");
    stage(&binary, &staged)?;
    let replaced = self_replace::self_replace(&staged);
    std::fs::remove_file(&staged)?;
    replaced?;
    println!(
        "{}",
        t!("app.update.done", current = current, offered = offered)
    );
    // The update is done: a service that does not restart is only a warning.
    if let Err(e) = crate::service::restart_if_running() {
        eprintln!("{}", t!("service.restart_failed", error = e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A write descriptor on the file, in this process, makes exec fail with
    /// ETXTBSY until it is closed. The retry must outlast that.
    #[cfg(unix)]
    #[test]
    fn a_binary_held_open_for_writing_is_tried_again() {
        let dir = std::env::temp_dir().join(format!("veloce-stage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("veloce.update");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let held = std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(held);
        });
        assert!(try_starting(&script));
        release.join().unwrap();
        // A binary that truly does not start is still refused.
        std::fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
        assert!(!try_starting(&script));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// What a loaded machine does: a thread forks while `staged` is open for
    /// writing, and its child waits for the processor between fork and exec
    /// with a copy of the descriptor. Here the child waits 1.5 s.
    #[cfg(unix)]
    #[test]
    fn a_descriptor_kept_by_a_slow_child_is_waited_for() {
        use std::os::unix::{fs::PermissionsExt as _, process::CommandExt as _};
        let dir = std::env::temp_dir().join(format!("veloce-slow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("veloce.update");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let held = std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .unwrap();
        let mut command = std::process::Command::new("true");
        // SAFETY: only sleeps, which is async-signal-safe.
        unsafe {
            command.pre_exec(|| {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                Ok(())
            });
        }
        // `spawn` returns when the child has exec'd, so from another thread.
        let child = std::thread::spawn(move || command.status().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(held);
        assert!(try_starting(&script));
        child.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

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
        assert!(newer("something else", "0.1.0").is_err());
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

    /// `update.check` waits for it, and the connection of the interface with it.
    #[tokio::test]
    async fn a_silent_source_is_not_waited_for_long() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = UpdateConfig {
            url: format!("http://{}", listener.local_addr().unwrap()),
            public_key: minisign::KeyPair::generate_unencrypted_keypair()
                .unwrap()
                .pk
                .to_base64(),
        };
        let asked = newer_available(&config, "0.1.0");
        let answer = tokio::time::timeout(std::time::Duration::from_secs(20), asked).await;
        assert!(answer.expect("still waiting").is_err());
    }

    #[tokio::test]
    async fn a_tampered_binary_is_refused() {
        let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let comment = format!("veloce 9.0.0 {}", target());
        let signature = minisign::sign(
            None,
            &keys.sk,
            std::io::Cursor::new(b"binary"),
            Some(&comment),
            None,
        )
        .unwrap()
        .into_string();
        let config = |url| UpdateConfig {
            url,
            public_key: keys.pk.to_base64(),
        };

        let url = serve(b"binary".to_vec(), signature.clone()).await;
        let found = fetch(&config(url), "0.1.0").await.unwrap().unwrap();
        assert_eq!(found, ("9.0.0".to_owned(), b"binary".to_vec()));
        let url = serve(b"tampered".to_vec(), signature).await;
        assert!(fetch(&config(url), "0.1.0").await.is_err());
    }
}
