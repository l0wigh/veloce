//! Runs the local engines, only while they are used.
//!
//! An engine is a program that listens on a free port of the loopback. It is
//! started by the first request, shared by the next ones, started again if it
//! died or if its [`Launch`] changed, and stopped once unused for a while.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use veloce_proto::VoicePackage;

/// How long an engine stays without being used.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// Longest start of an engine.
pub const START: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    /// `{port}` is replaced by the port, here and in the values of `env`.
    pub args: Vec<OsString>,
    /// With `PATH` and `HOME`, the only variables the program gets: the keys
    /// of Veloce are not for it.
    pub env: Vec<(OsString, OsString)>,
    /// Path of a `GET` that gets any HTTP answer once the engine is ready.
    pub ready: String,
}

/// The engines of a server.
pub struct Engines {
    #[allow(dead_code)] // Lot B.
    idle: Duration,
}

/// An engine in use: it is not stopped for being unused as long as this lives.
pub struct Lease {
    /// `http://127.0.0.1:<port>`, without a final `/`.
    pub url: String,
}

impl Engines {
    /// `idle`: [`IDLE`], or less in a test.
    pub fn new(idle: Duration) -> Arc<Self> {
        Arc::new(Self { idle })
    }

    /// The engine `package` run by `launch`, started if need be. Requests that
    /// arrive together start it once. The error holds the last lines that the
    /// program wrote on its stderr.
    pub async fn get(self: &Arc<Self>, _package: VoicePackage, _launch: Launch) -> Result<Lease> {
        todo!("lot B")
    }

    /// Stops an engine at once, used or not: it is removed or replaced.
    pub async fn stop(&self, _package: VoicePackage) {
        todo!("lot B")
    }

    /// Stops them all: the server ends.
    pub async fn shutdown(&self) {
        todo!("lot B")
    }

    pub async fn running(&self, _package: VoicePackage) -> bool {
        todo!("lot B")
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
