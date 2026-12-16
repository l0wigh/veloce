//! Network transport: WebSocket connections that present the token first.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Message as Frame, protocol::WebSocketConfig};

use super::rpc::Client;
use super::{MAX_REQUEST, Server};

/// Constant-time comparison.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

async fn connection(stream: TcpStream, server: Arc<Server>) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_REQUEST))
        .max_frame_size(Some(MAX_REQUEST));
    let handshake = tokio_tungstenite::accept_async_with_config(stream, Some(config));
    let socket = tokio::time::timeout(Duration::from_secs(10), handshake).await??;
    let (mut sink, mut source) = socket.split();

    // First message: {"method":"auth","params":{"token":…}}.
    let first = tokio::time::timeout(Duration::from_secs(10), source.next()).await?;
    let auth: Value = match first {
        Some(Ok(Frame::Text(text))) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Value::Null,
    };
    let given = auth["params"]["token"].as_str().unwrap_or_default();
    if auth["method"] != "auth" || !same(given, &server.token) {
        sink.close().await?;
        bail!("connection refused: missing or wrong token");
    }
    let ok = json!({"jsonrpc": "2.0", "id": auth["id"], "result": true});
    sink.send(Frame::text(ok.to_string())).await?;

    let (out, mut lines) = mpsc::channel::<String>(256);
    let writer = tokio::spawn(async move {
        while let Some(line) = lines.recv().await {
            if sink.send(Frame::text(line)).await.is_err() {
                break;
            }
        }
    });
    let mut client = Client::new(server, out, None);
    while let Some(frame) = source.next().await {
        match frame? {
            Frame::Text(text) => {
                if !client.handle(&text).await {
                    break;
                }
            }
            Frame::Close(_) => break,
            _ => {}
        }
    }
    drop(client);
    writer.await?;
    Ok(())
}

pub async fn listen(server: Arc<Server>, address: SocketAddr) -> Result<()> {
    let listener = TcpListener::bind(address).await?;
    eprintln!("veloce serve: ws://{}", listener.local_addr()?);
    if !address.ip().is_loopback() {
        eprintln!(
            "warning: listening beyond this machine, without encryption. The token and the \
             conversations travel in clear text; prefer an SSH tunnel or a TLS proxy."
        );
    }
    loop {
        let (stream, peer) = listener.accept().await?;
        let server = server.clone();
        tokio::spawn(async move {
            if let Err(e) = connection(stream, server).await {
                eprintln!("{peer}: {e}");
            }
        });
    }
}
