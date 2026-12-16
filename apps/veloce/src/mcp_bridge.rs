//! `veloce mcp-bridge`: the stdio MCP server that `claude` starts for the
//! `claude-code` provider. The protocol is served by veloce at the other end of
//! the socket; this only copies bytes both ways.

use std::io::{Read, Write, stdin, stdout};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;

use anyhow::Result;

pub fn run(socket: &Path) -> Result<()> {
    let stream = UnixStream::connect(socket)?;
    let mut up = stream.try_clone()?;
    std::thread::spawn(move || {
        let _ = forward(stdin().lock(), &mut up);
        let _ = up.shutdown(Shutdown::Write);
    });
    forward(&stream, stdout().lock())?;
    Ok(())
}

/// `std::io::copy`, passing on each piece at once: each side waits for the
/// other's message before it says more.
fn forward(mut from: impl Read, mut to: impl Write) -> std::io::Result<()> {
    let mut buffer = [0; 16 * 1024];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(()),
            n => {
                to.write_all(&buffer[..n])?;
                to.flush()?;
            }
        }
    }
}
