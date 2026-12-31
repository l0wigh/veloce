//! Downloads a package and puts it in place, or removes it.
//!
//! Each file is checked against its SHA-256 before anything is done with it.
//! A download cut short goes on where it stopped. The folder of the package
//! appears at once, complete, or not at all.

use std::fs::{self, File};
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use aws_lc_rs::digest;
use futures::StreamExt as _;
use reqwest::{StatusCode, header};
use veloce_i18n::t;
use veloce_proto::VoicePackage;

use super::catalog::{self, Package, Piece, Unpack};

/// File of an installed package that says which version it is.
const VERSION: &str = "version";
const CONNECT: Duration = Duration::from_secs(20);
/// Longest silence in the middle of a download.
const SILENCE: Duration = Duration::from_secs(60);
/// A network that drops is common in 280 MB.
const TRIES: usize = 4;
/// Left free on the disk, besides the package.
const MARGIN: u64 = 200_000_000;

/// `~/.veloce/voice`.
pub fn root(global: &Path) -> PathBuf {
    global.join("voice")
}

/// Folder of an installed package.
pub fn folder(root: &Path, id: VoicePackage) -> PathBuf {
    root.join(catalog::slug(id))
}

/// Where a package is prepared.
fn staging(root: &Path, id: VoicePackage) -> PathBuf {
    root.join(format!(".{}.new", catalog::slug(id)))
}

/// Whether this version of the package is installed.
pub fn installed(root: &Path, package: &Package) -> bool {
    let folder = folder(root, package.id);
    is_version(&folder, package)
        && (package.id != VoicePackage::PocketEnglish || catalog::program(&folder).exists())
}

fn is_version(dir: &Path, package: &Package) -> bool {
    fs::read_to_string(dir.join(VERSION)).is_ok_and(|v| v == package.version)
}

/// One installation or removal of a package at a time, `veloce voice` and the
/// server included.
fn lock(root: &Path, id: VoicePackage) -> Result<File> {
    fs::create_dir_all(root)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(format!(".{}.lock", catalog::slug(id))))?;
    if file.try_lock().is_err() {
        bail!(t!("voice.busy"));
    }
    Ok(file)
}

/// Installs a package. `progress`: bytes received, of `package.size()`.
pub async fn install(
    root: &Path,
    package: &Package,
    mut progress: impl FnMut(u64) + Send,
) -> Result<()> {
    if installed(root, package) {
        return Ok(());
    }
    let lock = lock(root, package.id)?;
    let staging = staging(root, package.id);
    if !is_version(&staging, package) {
        remove_dir(&staging)?;
        fs::create_dir_all(&staging)?;
        fs::write(staging.join(VERSION), &package.version)?;
    }
    // Archives are kept beside what they hold while it is unpacked.
    let needed = package.size() * 3 / 2 + MARGIN;
    if free(root).is_some_and(|free| free < needed) {
        bail!(t!("voice.no_space", needed = needed / 1_000_000));
    }
    let client = reqwest::Client::builder()
        .connect_timeout(CONNECT)
        .read_timeout(SILENCE)
        .build()?;
    let mut before = 0;
    for piece in &package.pieces {
        fetch(&client, &staging, piece, &mut |received| {
            progress(before + received);
        })
        .await?;
        before += piece.size;
        progress(before);
    }
    let (package, root) = (package.clone(), root.to_owned());
    tokio::task::spawn_blocking(move || {
        // Kept to the end, even if who waits for it gives up.
        let _lock = lock;
        put_in_place(&root, &staging, &package)
    })
    .await?
}

/// Downloads a piece, unless a former attempt did.
async fn fetch(
    client: &reqwest::Client,
    staging: &Path,
    piece: &Piece,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<()> {
    let path = staging.join(&piece.path);
    // Only a checked file has this name.
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = staging.join(format!("{}.part", piece.path));
    let mut tries = 0;
    loop {
        match receive(client, &part, piece, progress).await {
            Ok(()) => break,
            Err(e) => {
                tries += 1;
                if tries == TRIES || !e.passing {
                    let error = e.reason;
                    bail!(t!(
                        "voice.download_failed",
                        file = piece.path,
                        error = error
                    ));
                }
                tokio::time::sleep(Duration::from_millis(500) * (1 << tries)).await;
            }
        }
    }
    let read = part.clone();
    let sum = tokio::task::spawn_blocking(move || sha256(&read)).await??;
    if sum != piece.sha256 {
        fs::remove_file(&part)?;
        bail!(t!("voice.altered", file = piece.path));
    }
    fs::rename(&part, &path)?;
    Ok(())
}

/// Why a download stopped, and whether trying again may help.
struct Stopped {
    reason: String,
    passing: bool,
}

impl From<reqwest::Error> for Stopped {
    fn from(e: reqwest::Error) -> Self {
        Self {
            reason: crate::web::chain(&e.without_url()),
            passing: true,
        }
    }
}

impl From<std::io::Error> for Stopped {
    fn from(e: std::io::Error) -> Self {
        Self {
            reason: e.to_string(),
            passing: false,
        }
    }
}

/// Goes on with `part` until it has the size of the piece.
async fn receive(
    client: &reqwest::Client,
    part: &Path,
    piece: &Piece,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<(), Stopped> {
    let mut have = part.metadata().map_or(0, |m| m.len());
    if have > piece.size {
        fs::remove_file(part)?;
        have = 0;
    }
    if have == piece.size {
        return Ok(());
    }
    let mut request = client.get(&piece.url);
    if have > 0 {
        request = request.header(header::RANGE, format!("bytes={have}-"));
    }
    let response = request.send().await?;
    let status = response.status();
    let file = match status {
        StatusCode::PARTIAL_CONTENT if have > 0 => File::options().append(true).open(part),
        // From the start: this server does not resume.
        StatusCode::OK => {
            have = 0;
            File::create(part)
        }
        _ => {
            return Err(Stopped {
                reason: format!("HTTP {status}"),
                passing: status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS,
            });
        }
    };
    let mut file = file?;
    let mut body = response.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        have += chunk.len() as u64;
        if have > piece.size {
            drop(file);
            fs::remove_file(part)?;
            return Err(Stopped {
                reason: t!("voice.altered", file = piece.path),
                passing: false,
            });
        }
        file.write_all(&chunk)?;
        progress(have);
    }
    if have < piece.size {
        return Err(Stopped {
            reason: ErrorKind::UnexpectedEof.to_string(),
            passing: true,
        });
    }
    file.sync_all()?;
    Ok(())
}

fn sha256(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut context = digest::Context::new(&digest::SHA256);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            n => context.update(&buffer[..n]),
        }
    }
    let sum = context.finish();
    Ok(sum.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// Unpacks the archives, then gives the folder its name.
fn put_in_place(root: &Path, staging: &Path, package: &Package) -> Result<()> {
    for piece in &package.pieces {
        if let Some(how) = &piece.unpack {
            unpack(&staging.join(&piece.path), staging, how)
                .map_err(|e| t!("voice.unpack_failed", file = piece.path, error = e))
                .map_err(anyhow::Error::msg)?;
        }
    }
    let folder = folder(root, package.id);
    remove_dir(&folder)?;
    fs::rename(staging, &folder).with_context(|| folder.display().to_string())
}

/// With the `tar` or the `gzip` of the system. The archive has been checked
/// already, and is removed.
fn unpack(archive: &Path, into: &Path, how: &Unpack) -> Result<(), String> {
    match how {
        Unpack::Members(members) => {
            untar(archive, into, members)?;
            fs::remove_file(archive).map_err(|e| e.to_string())
        }
        Unpack::Gzip => ran(Command::new("gzip")
            .args(["--decompress", "--force", "--"])
            .arg(archive)),
    }
}

fn untar(archive: &Path, into: &Path, members: &[String]) -> Result<(), String> {
    ran(Command::new("tar")
        .args(["--extract", "--gzip", "--strip-components=1"])
        .args(["--no-same-owner", "--no-same-permissions", "--wildcards"])
        .arg("--file")
        .arg(archive)
        .arg("--directory")
        .arg(into)
        .arg("--")
        .args(members))
}

fn ran(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{name}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(error.lines().next().unwrap_or(&name).to_owned())
}

/// Bytes free where `path` is, if `df` can tell.
fn free(path: &Path) -> Option<u64> {
    let output = Command::new("df").arg("-Pk").arg(path).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let line = text.lines().nth(1)?;
    let blocks: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    Some(blocks * 1024)
}

/// Removes a package and what was left of its downloads; `false` if there was
/// nothing. The engine must be stopped.
pub fn remove(root: &Path, id: VoicePackage) -> Result<bool> {
    if !root.exists() {
        return Ok(false);
    }
    let _lock = lock(root, id)?;
    if id == VoicePackage::Pocket {
        leave_program(root)?;
    }
    let folder = remove_dir(&folder(root, id))?;
    let staging = remove_dir(&staging(root, id))?;
    Ok(folder || staging)
}

/// French goes: an English package without the program takes it.
fn leave_program(root: &Path) -> Result<()> {
    let french = folder(root, VoicePackage::Pocket);
    let english = folder(root, VoicePackage::PocketEnglish);
    let needed = english.join(VERSION).exists() && !english.join(catalog::PROGRAM).exists();
    for file in ["LICENSE", catalog::PROGRAM] {
        if needed && french.join(file).exists() {
            fs::rename(french.join(file), english.join(file))?;
        }
    }
    Ok(())
}

fn remove_dir(path: &Path) -> Result<bool> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
