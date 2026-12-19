//! For the tests of `veloce-mcp` only: starts the test server, prints its
//! process id, and waits to be killed.

use std::path::PathBuf;
use veloce_mcp::{Manager, Options, ServerSpec};

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let server = args.next().expect("server path");
    let dir = PathBuf::from(args.next().expect("folder"));
    let manager = Manager::from_env(Options::default());
    let spec = ServerSpec::new("srv", &server);
    manager.tools(&spec, &dir).await.expect("tools");
    let pids = manager.pids().await;
    println!("{}", pids[0]);
    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
}
