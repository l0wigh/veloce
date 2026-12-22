//! `veloce mcp-bridge` takes `--tools`, which Vibe's config uses to tell tool
//! sets apart; it connects as without.

use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};

#[test]
fn the_bridge_accepts_tools_and_connects() {
    let dir = std::env::temp_dir().join(format!("veloce-bridge-args-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s");
    let listener = UnixListener::bind(&path).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(["mcp-bridge", "--socket"])
        .arg(&path)
        .args(["--tools", "0123456789abcdef"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // An argument that clap refuses would exit without connecting.
    let accepted = listener.accept();
    // Connected is enough: stop it, whatever it waits for.
    let _ = child.kill();
    let out = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(accepted.is_ok(), "{}", String::from_utf8_lossy(&out.stderr));
}
