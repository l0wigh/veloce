//! Paired devices: pairing, authentication and the `device.*` methods.

use std::time::Duration;

use anyhow::{Result, bail};
use veloce_memory::Store;
use veloce_proto::Pairing;

use super::rpc::{Client, Outcome, Params, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[];

pub async fn call(_client: &mut Client, method: &str, _p: Params<'_>) -> Outcome {
    unknown(method)
}

/// A new single-use pairing for a server reachable at `base_url`, with its
/// link and QR code. Used by `pairing.create` and by the command line.
pub fn pairing(_store: &Store, _base_url: &str, _ttl: Duration) -> Result<Pairing> {
    bail!("device pairing is not implemented yet")
}
