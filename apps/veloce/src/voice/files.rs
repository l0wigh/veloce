//! The voices of Pocket TTS, served to the local engines on an address of the
//! loopback: Pocket TTS takes another voice than its own by a URL only.
//!
//! `GET /<package>/<voice>.safetensors`, names of the catalog only: no path of
//! the request reaches the disk.

use std::convert::Infallible;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use veloce_proto::VoicePackage;

use super::{catalog, install};

/// The server of the voice files; dropping it ends it.
pub struct VoiceFiles {
    url: String,
    task: JoinHandle<()>,
}

impl VoiceFiles {
    /// Serves the voices installed under `root`, on a free port.
    pub async fn start(root: PathBuf) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let url = format!("http://{}", listener.local_addr()?);
        // The engines cache a voice by its address, which has a new port now.
        for package in catalog::ALL {
            let cache = install::folder(&root, package).join(catalog::CACHE_HOME);
            match tokio::fs::remove_dir_all(cache).await {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    // Out of descriptors: not to spin on it.
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                };
                let root = root.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| answer(root.clone(), request));
                    // An engine that goes away is nothing to report.
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Ok(Self { url, task })
    }

    /// The address of a voice of a package of Pocket TTS.
    pub fn url_of(&self, package: VoicePackage, voice: &str) -> String {
        let slug = catalog::slug(package);
        format!("{}/{slug}/{voice}.safetensors", self.url)
    }
}

impl Drop for VoiceFiles {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The package and the voice of a path, both of the catalog.
fn resolve(path: &str) -> Option<(VoicePackage, &'static str)> {
    let (slug, file) = path.strip_prefix('/')?.split_once('/')?;
    let package = catalog::from_slug(slug).filter(|id| !catalog::LISTENERS.contains(id))?;
    let voice = catalog::voice(file.strip_suffix(".safetensors")?)?;
    Some((package, voice))
}

async fn answer(
    root: PathBuf,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let asked = resolve(request.uri().path()).filter(|_| request.method() == Method::GET);
    let content = match asked {
        Some((package, voice)) => {
            let folder = install::folder(&root, package);
            tokio::fs::read(folder.join(catalog::voice_file(voice)))
                .await
                .ok()
        }
        None => None,
    };
    let mut response = Response::default();
    match content {
        Some(content) => *response.body_mut() = Full::new(content.into()),
        None => *response.status_mut() = StatusCode::NOT_FOUND,
    }
    Ok(response)
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
