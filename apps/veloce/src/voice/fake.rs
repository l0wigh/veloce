//! An HTTP server for the tests, which says what it is told to and keeps what
//! it was asked.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A request, as received.
#[derive(Debug, Clone)]
pub struct Asked {
    /// Request line and headers.
    pub head: String,
    pub body: Vec<u8>,
}

pub struct Fake {
    /// `http://127.0.0.1:<port>`.
    pub url: String,
    pub asked: Arc<Mutex<Vec<Asked>>>,
    /// Connections that the client closed before the end of the answer.
    pub dropped: Arc<Mutex<usize>>,
}

/// Every request gets `head` (status line and headers, without the empty
/// line), then the pieces of the body, one every `pause`.
pub async fn serve(head: &str, body: Vec<Vec<u8>>, pause: Duration) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let dropped = Arc::new(Mutex::new(0));
    let (head, log, gone) = (head.to_owned(), asked.clone(), dropped.clone());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (head, body) = (head.clone(), body.clone());
            let (log, gone) = (log.clone(), gone.clone());
            tokio::spawn(async move {
                let mut read = Vec::new();
                let mut buffer = [0u8; 8192];
                let split = loop {
                    let n = stream.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    read.extend_from_slice(&buffer[..n]);
                    if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let text = String::from_utf8_lossy(&read[..split]).into_owned();
                let length = text
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, n)| n.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                while read.len() < split + length {
                    let n = stream.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    read.extend_from_slice(&buffer[..n]);
                }
                log.lock().unwrap().push(Asked {
                    head: text,
                    body: read.split_off(split),
                });
                let start = format!("{head}\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(start.as_bytes()).await;
                for piece in body {
                    // Anything to read now is the end of the connection.
                    let closed = tokio::time::timeout(pause, stream.read(&mut buffer)).await;
                    if closed.is_ok() || stream.write_all(&piece).await.is_err() {
                        *gone.lock().unwrap() += 1;
                        return;
                    }
                }
                let _ = stream.shutdown().await;
            });
        }
    });
    Fake {
        url,
        asked,
        dropped,
    }
}

/// Header of a WAV of unknown length, as an engine that streams writes it.
pub fn wav_header(rate: u32, channels: u16, bits: u16) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF\xff\xff\xff\xffWAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&channels.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    h.extend_from_slice(&block.to_le_bytes());
    h.extend_from_slice(&bits.to_le_bytes());
    h.extend_from_slice(b"data\xff\xff\xff\xff");
    h
}
