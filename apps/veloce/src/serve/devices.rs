//! Paired devices: pairing, authentication and the `device.*` methods.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use qrcode::QrCode;
use qrcode::render::svg;
use veloce_memory::Store;
use veloce_proto::{Device, Pairing};

use super::Notice;
use super::rpc::{Client, Outcome, Params, reply, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "pairing.create",
    "device.list",
    "device.rename",
    "device.revoke",
];

/// Time to scan the code or type it.
const TTL: Duration = Duration::from_secs(5 * 60);

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    if !METHODS.contains(&method) {
        return unknown(method);
    }
    let server = client.server.clone();
    let store: Arc<Store> = server.hub.team().store()?.clone();
    let current = client.device;
    let mark = |mut device: Device| {
        device.current = current == Some(device.id);
        device
    };
    match method {
        "pairing.create" => {
            let base = base_url(
                server.public_url.as_deref(),
                server.address.map(|a| a.port()),
            )?;
            reply(pairing_by(&store, current, &base, TTL)?)
        }
        "device.list" => {
            let devices = store.devices().map_err(anyhow::Error::msg)?;
            reply(devices.into_iter().map(mark).collect::<Vec<_>>())
        }
        "device.rename" => {
            let renamed = store
                .rename_device(p.number("id")?, p.text("name")?)
                .map_err(anyhow::Error::msg)?;
            reply(mark(renamed))
        }
        "device.revoke" => {
            let id = p.number("id")?;
            let revoked = store.revoke_device(id).map_err(anyhow::Error::msg)?;
            if revoked {
                server.push.forget(id);
                // Nobody listening is not an error.
                let _ = server.notices.send(Notice::DeviceRevoked(id));
            }
            reply(revoked)
        }
        _ => unknown(method),
    }
}

/// Where a browser reaches this server: the public address if there is one,
/// else this machine.
fn base_url(public_url: Option<&str>, port: Option<u16>) -> Result<String> {
    public_url
        .map(str::to_owned)
        .or_else(|| port.map(|port| format!("http://127.0.0.1:{port}")))
        .with_context(|| veloce_i18n::t!("devices.needs_public_url"))
}

/// A new single-use pairing for a server reachable at `base_url`, with its
/// link and QR code. Used by `pairing.create` and by the command line.
pub fn pairing(store: &Store, base_url: &str, ttl: Duration) -> Result<Pairing> {
    pairing_by(store, None, base_url, ttl)
}

fn pairing_by(store: &Store, by: Option<i64>, base_url: &str, ttl: Duration) -> Result<Pairing> {
    let new = store
        .create_pairing_by(by, ttl)
        .map_err(anyhow::Error::msg)?;
    // In the fragment, the secret reaches no log.
    let url = format!("{}/pair#c={}", base_url.trim_end_matches('/'), new.secret);
    let qr_svg = QrCode::new(&url)
        .map_err(|e| anyhow!("QR code: {e}"))?
        .render::<svg::Color>()
        .min_dimensions(256, 256)
        .build();
    Ok(Pairing {
        url,
        code: new.code,
        qr_svg,
        expires_at: new.expires_at,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use tokio::sync::mpsc;
    use veloce_core::hub::Hub;
    use veloce_core::team::Team;

    use super::super::Server;
    use super::super::rpc::Heard;
    use super::*;

    fn server(test: &str, port: Option<u16>) -> Arc<Server> {
        let dir = std::env::temp_dir().join(format!("veloce-rpc-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("cache");
        let mut team = Team::new(dir, None, None);
        team.attachments = veloce_core::Attachments::new(cache);
        team.open_store().unwrap();
        let address = port.map(|port| ([127, 0, 0, 1], port).into());
        Server::new(Arc::new(Hub::new(team)), "t".into(), address, None).unwrap()
    }

    async fn ask(client: &mut Client, method: &str, params: Value) -> Result<Value, String> {
        match call(client, method, Params(&params)).await {
            Ok(r) => Ok(r.result),
            Err(e) => Err(e.message),
        }
    }

    fn pair(server: &Server, name: &str) -> Device {
        let store = server.hub.team().store().unwrap();
        let new = store.create_pairing(TTL).unwrap();
        store.redeem_pairing(&new.secret, name).unwrap().1
    }

    #[tokio::test]
    async fn pairing_gives_a_link_a_code_and_a_qr_code() {
        let server = server("create", Some(4321));
        let mut client = Client::new(server.clone(), mpsc::channel(8).0, None);
        let result = ask(&mut client, "pairing.create", json!({})).await.unwrap();
        let pairing: Pairing = serde_json::from_value(result).unwrap();
        let secret = pairing
            .url
            .strip_prefix("http://127.0.0.1:4321/pair#c=")
            .unwrap();
        assert!(pairing.qr_svg.contains("<svg"));
        let store = server.hub.team().store().unwrap();
        store.redeem_pairing(secret, "a").unwrap();
    }

    #[tokio::test]
    async fn without_any_address_pairing_is_refused() {
        let mut client = Client::new(server("stdio", None), mpsc::channel(8).0, None);
        let error = ask(&mut client, "pairing.create", json!({})).await;
        assert!(error.unwrap_err().contains("public_url"));
    }

    #[test]
    fn the_public_address_comes_first() {
        let base = base_url(Some("https://v.example.org/"), Some(1)).unwrap();
        assert_eq!(base, "https://v.example.org/");
        let store = server("public", None);
        let pairing = pairing(store.hub.team().store().unwrap(), &base, TTL).unwrap();
        assert!(pairing.url.starts_with("https://v.example.org/pair#c="));
    }

    #[tokio::test]
    async fn devices_are_listed_renamed_and_revoked() {
        let server = server("manage", Some(1));
        let (mine, other) = (pair(&server, "mine"), pair(&server, "other"));
        let mut client = Client::new(server.clone(), mpsc::channel(8).0, Some(mine.id));
        let mut notices = server.notices.subscribe();

        let list = ask(&mut client, "device.list", json!({})).await.unwrap();
        assert_eq!(list[0]["current"], true);
        assert_eq!(list[1]["current"], false);
        let params = json!({"id": other.id, "name": "tablet"});
        let renamed = ask(&mut client, "device.rename", params).await.unwrap();
        assert_eq!(renamed["name"], "tablet");

        let params = json!({"id": other.id});
        let revoked = ask(&mut client, "device.revoke", params.clone()).await;
        assert_eq!(revoked.unwrap(), true);
        let notice = notices.try_recv().unwrap();
        assert!(matches!(client.hear(notice), Heard::Send(_)));
        let again = ask(&mut client, "device.revoke", params).await;
        assert_eq!(again.unwrap(), false);
        assert!(notices.try_recv().is_err());

        let unknown = ask(&mut client, "device.forget", json!({})).await;
        assert!(unknown.unwrap_err().contains("unknown method"));
    }
}
