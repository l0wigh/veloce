//! `provider.check_key`: is a key good, before it is stored; and
//! `provider.local`: the local providers that run with at least one model.

use veloce_proto::{KeyCheck, KeyVerdict, LocalProvider};

use super::rpc::{Client, Outcome, Params, reply, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["provider.check_key", "provider.local"];

pub async fn call(_client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    match method {
        // Lot `cles`.
        "provider.check_key" => {
            let (_provider, _key) = (p.text("provider")?, p.text("key")?);
            reply(KeyCheck {
                verdict: KeyVerdict::Unknown,
                detail: None,
            })
        }
        "provider.local" => reply(Vec::<LocalProvider>::new()),
        _ => unknown(method),
    }
}
