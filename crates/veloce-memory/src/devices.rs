//! Paired browsers: one secret per device, only its hash is kept.

use std::time::Duration;

use veloce_proto::Device;

use crate::{Result, Store};

/// Tables of this module, created with the others.
pub(crate) const SCHEMA: &str = "";

const TODO: &str = "device pairing is not implemented yet";

/// A pairing just created: what to show to the person adding a device.
#[derive(Debug, Clone)]
pub struct NewPairing {
    /// Long secret, carried by the link and the QR code.
    pub secret: String,
    /// Short code to type, such as `K7QM-4XHD`.
    pub code: String,
    /// Unix time in seconds.
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// Unknown, used or expired secret or code.
    Invalid,
    /// Too many wrong codes: try again later.
    Locked,
    Store(String),
}

impl Store {
    /// A single-use secret and code, valid for `ttl`.
    pub fn create_pairing(&self, _ttl: Duration) -> Result<NewPairing> {
        Err(TODO.into())
    }

    /// Consumes a secret or a code; returns the new device and its token.
    pub fn redeem_pairing(
        &self,
        _secret_or_code: &str,
        _name: &str,
    ) -> std::result::Result<(String, Device), PairError> {
        Err(PairError::Store(TODO.into()))
    }

    /// The device holding this token, if not revoked nor expired.
    pub fn authenticate_device(&self, _token: &str) -> Result<Option<Device>> {
        Ok(None)
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        Err(TODO.into())
    }

    pub fn rename_device(&self, _id: i64, _name: &str) -> Result<Device> {
        Err(TODO.into())
    }

    /// `false` if there was no such device.
    pub fn revoke_device(&self, _id: i64) -> Result<bool> {
        Err(TODO.into())
    }
}
