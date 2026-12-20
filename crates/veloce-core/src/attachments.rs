//! Files attached to messages. They live in a cache folder that may be deleted
//! at any time: the conversations only keep references, and what is gone is
//! told to the model and to the interfaces as such.
//!
//! `<root>/<sha256>.<ext>` holds what was uploaded and `<sha256>.meta` its name
//! and type. A file that is not an image is also copied to
//! `<root>/conv-<id>/<name>`, where the tools of that conversation read it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use sha2::{Digest, Sha256};
use veloce_proto::{Attachment, ContentPart, Message, Role};

/// Largest file accepted, in bytes.
pub const MAX_SIZE: u64 = 100 * 1024 * 1024;
/// Images of the latest user messages are sent; older ones are only named.
const IMAGE_TURNS: usize = 3;
/// Longest file name, in bytes: room is left for a prefix.
const MAX_NAME: usize = 180;
/// Starts the line that gives a bot the path of a file. Read by the model.
const ATTACHED: &str = "Attached file: ";

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("file too large")]
    TooLarge,
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone)]
pub struct Attachments {
    root: PathBuf,
}

impl Attachments {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// `$XDG_CACHE_HOME/veloce/attachments`, else under `~/.cache`. Not the
    /// temporary folder, often held in memory and emptied at each start.
    pub fn from_env() -> Self {
        let absolute = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let cache =
            absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".cache")));
        // Without either, the root stays empty and nothing can be uploaded.
        Self::new(cache.map_or_else(PathBuf::new, |c| c.join("veloce").join("attachments")))
    }

    /// Where the files of a conversation are copied for its tools.
    pub fn conversation_dir(&self, conversation: i64) -> PathBuf {
        self.root.join(format!("conv-{conversation}"))
    }

    /// Removes the copies made for a conversation.
    pub fn forget(&self, conversation: i64) {
        let folder = self.conversation_dir(conversation);
        if let Err(e) = self.has_root().and_then(|there| match there {
            true => remove_folder(&folder),
            false => Ok(()),
        }) {
            eprintln!("attachments of conversation {conversation}: {e}");
        }
    }

    /// Removes everything kept here, once no conversation is left to refer to
    /// it. What does not bear one of our names stays.
    pub fn purge(&self) -> io::Result<()> {
        if !self.has_root()? {
            return Ok(());
        }
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            // The type of the entry itself: a link is neither.
            let kind = entry.file_type()?;
            let removed = if kind.is_file() && is_stored(name) {
                fs::remove_file(entry.path())
            } else if kind.is_dir() && is_conversation(name) {
                fs::remove_dir_all(entry.path())
            } else {
                Ok(())
            };
            match removed {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether there is a folder to remove from. A link in its place is
    /// refused: what it leads to is not ours.
    fn has_root(&self) -> io::Result<bool> {
        // Empty, it would name the current folder.
        if !self.root.is_absolute() {
            return Ok(false);
        }
        match self.root.symlink_metadata() {
            Ok(m) if m.is_dir() => Ok(true),
            Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn upload(&self, limit: u64) -> Result<Upload, UploadError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if !self.root.is_absolute() {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        private_dir(&self.root)?;
        let temporary = Temporary(self.root.join(format!(
            "upload-{}-{}.part",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        // Left by a process of the same id that was killed.
        let _ = fs::remove_file(&temporary.0);
        let file = private_file(&temporary.0)?;
        Ok(Upload {
            attachments: self.clone(),
            temporary,
            file,
            hasher: Sha256::new(),
            head: Vec::new(),
            size: 0,
            limit,
        })
    }

    /// What was uploaded as `id`, and where its content is.
    pub fn get(&self, id: &str) -> Option<(Attachment, PathBuf)> {
        if !is_id(id) {
            return None;
        }
        let meta = fs::read(self.root.join(format!("{id}.meta"))).ok()?;
        let attachment: Attachment = serde_json::from_slice(&meta).ok()?;
        let path = self.blob(id, &attachment.media_type, &attachment.name);
        (attachment.id == id && path.is_file()).then_some((attachment, path))
    }

    /// What was stored by `show_html` as `id`; nothing for any other file.
    pub fn artifact(&self, id: &str) -> Option<(Attachment, PathBuf)> {
        self.get(id).filter(|(a, _)| a.media_type == ARTIFACT)
    }

    fn blob(&self, id: &str, media_type: &str, name: &str) -> PathBuf {
        self.root
            .join(format!("{id}.{}", extension(media_type, name)))
    }

    /// The parts that the ids of a message add to it.
    pub(crate) fn parts(&self, conversation: Option<i64>, ids: &[String]) -> Vec<ContentPart> {
        ids.iter()
            .flat_map(|id| self.part(conversation, id))
            .collect()
    }

    fn part(&self, conversation: Option<i64>, id: &str) -> Vec<ContentPart> {
        // Its name is gone with it.
        let short = id.get(..8).unwrap_or(id);
        let Some((attachment, blob)) = self.get(id) else {
            return vec![text(missing(short))];
        };
        if attachment.media_type.starts_with("image/") {
            return vec![ContentPart::Image {
                media_type: attachment.media_type,
                id: attachment.id,
                name: attachment.name,
                data: None,
            }];
        }
        let copied = conversation
            .ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))
            .and_then(|c| self.copy(c, &attachment, &blob));
        match copied {
            Ok(path) => {
                let line = format!("{ATTACHED}{} ({} bytes)", path.display(), attachment.size);
                vec![text(line), ContentPart::File(attachment)]
            }
            Err(e) => {
                eprintln!("attachment {short}: {e}");
                vec![text(missing(&attachment.name))]
            }
        }
    }

    /// A copy, never a link: a bot may write into it.
    fn copy(&self, conversation: i64, attachment: &Attachment, blob: &Path) -> io::Result<PathBuf> {
        let folder = self.conversation_dir(conversation);
        private_dir(&folder)?;
        let name = shell_name(&attachment.name);
        let short = &attachment.id[..8];
        // Another file of this name, or one a bot has changed, is kept.
        let names = std::iter::once(name.clone())
            .chain(std::iter::once(format!("{short}-{name}")))
            .chain((2..100).map(|n| format!("{short}-{n}-{name}")));
        for name in names {
            let path = folder.join(name);
            match private_file(&path) {
                Ok(mut file) => {
                    io::copy(&mut File::open(blob)?, &mut file)?;
                    return Ok(path);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let same = path.symlink_metadata().is_ok_and(|m| m.is_file())
                        && digest(&path).is_ok_and(|d| d == attachment.id);
                    if same {
                        return Ok(path);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// The line naming a copied file that is gone, replaced.
    fn gone(&self, line: &str) -> Option<String> {
        let path = line.strip_prefix(ATTACHED)?.strip_suffix(" bytes)")?;
        let path = Path::new(path.rsplit_once(" (")?.0);
        if !path.starts_with(&self.root) || path.is_file() {
            return None;
        }
        Some(missing(&path.file_name()?.to_string_lossy()))
    }

    /// History as shown to an interface: what is gone is said so.
    pub(crate) fn show(&self, messages: &mut [Message]) {
        for message in messages.iter_mut() {
            let mut i = 0;
            while i < message.content.len() {
                if let ContentPart::File(file) = &message.content[i]
                    && self.get(&file.id).is_none()
                {
                    // Takes the place of its line, under the original name.
                    let gone = text(missing(&file.name));
                    message.content.remove(i);
                    match i.checked_sub(1) {
                        Some(line) => message.content[line] = gone,
                        None => message.content.insert(0, gone),
                    }
                }
                i += 1;
            }
        }
        self.mark_missing(messages);
    }

    /// What is gone is said so, to the model as to the interfaces.
    pub(crate) fn mark_missing(&self, messages: &mut [Message]) {
        for message in messages.iter_mut().filter(|m| m.role != Role::Assistant) {
            for part in &mut message.content {
                let replaced = match part {
                    ContentPart::Text { text } => self.gone(text),
                    ContentPart::Image { id, name, .. } => {
                        self.get(id).is_none().then(|| missing(name))
                    }
                    _ => None,
                };
                if let Some(replaced) = replaced {
                    *part = text(replaced);
                }
            }
        }
    }

    /// The messages of one request: the content of the recent images is
    /// loaded, the older ones are only named.
    pub(crate) fn load(&self, messages: &mut [Message]) {
        let recent = messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role == Role::User)
            .rev()
            .nth(IMAGE_TURNS - 1)
            .map_or(0, |(i, _)| i);
        self.mark_missing(messages);
        for (i, message) in messages.iter_mut().enumerate() {
            for part in &mut message.content {
                let ContentPart::Image {
                    media_type,
                    id,
                    name,
                    data,
                } = part
                else {
                    continue;
                };
                if i < recent {
                    *part = text(format!("[image: {name}]"));
                    continue;
                }
                match fs::read(self.blob(id, media_type, name)) {
                    Ok(bytes) => {
                        *data = Some(base64::engine::general_purpose::STANDARD.encode(bytes));
                    }
                    Err(_) => *part = text(missing(name)),
                }
            }
        }
    }
}

/// A file being received; dropped before [`Upload::finish`], it leaves nothing.
pub struct Upload {
    attachments: Attachments,
    temporary: Temporary,
    file: File,
    hasher: Sha256,
    /// First bytes, which tell the type.
    head: Vec<u8>,
    size: u64,
    limit: u64,
}

impl Upload {
    pub fn write(&mut self, chunk: &[u8]) -> Result<(), UploadError> {
        self.size += chunk.len() as u64;
        if self.size > self.limit {
            return Err(UploadError::TooLarge);
        }
        let wanted = 12usize.saturating_sub(self.head.len()).min(chunk.len());
        self.head.extend_from_slice(&chunk[..wanted]);
        self.hasher.update(chunk);
        self.file.write_all(chunk)?;
        Ok(())
    }

    /// Puts the file in place under its digest.
    pub fn finish(self, name: &str) -> Result<Attachment, UploadError> {
        let kind = media_type(&self.head).to_owned();
        self.finish_as(name, kind)
    }

    /// As [`Upload::finish`], with a type given by the server, never by a client:
    /// this is how an artifact is told from an attachment.
    pub(crate) fn finish_as(
        self,
        name: &str,
        media_type: String,
    ) -> Result<Attachment, UploadError> {
        let attachment = Attachment {
            id: hex(&self.hasher.finalize()),
            name: clean_name(name),
            media_type,
            size: self.size,
        };
        let store = &self.attachments;
        let blob = store.blob(&attachment.id, &attachment.media_type, &attachment.name);
        fs::rename(&self.temporary.0, blob)?;
        // The same content under another name takes the latest one.
        let meta = store.root.join(format!("{}.meta", attachment.id));
        let written = self.temporary.0.with_extension("meta-part");
        let written = Temporary(written);
        let _ = fs::remove_file(&written.0);
        private_file(&written.0)?
            .write_all(&serde_json::to_vec(&attachment).map_err(io::Error::from)?)?;
        fs::rename(&written.0, meta)?;
        Ok(attachment)
    }
}

struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        // Already renamed, there is nothing to remove.
        let _ = fs::remove_file(&self.0);
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)?;
    // A link in its place would send the files elsewhere.
    if !path.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

/// Removes a folder and its content, never through a link in its place.
fn remove_folder(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// `<id>.<extension>`, or a file being received.
fn is_stored(name: &str) -> bool {
    if name.starts_with("upload-") {
        return name.ends_with(".part") || name.ends_with(".meta-part");
    }
    name.split_once('.').is_some_and(|(id, _)| is_id(id))
}

fn is_conversation(name: &str) -> bool {
    name.strip_prefix("conv-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// A new file, readable by the user only.
fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&hasher.finalize())),
            n => hasher.update(&buffer[..n]),
        }
    }
}

/// A SHA-256 in lowercase hexadecimal: never anything that leaves the folder.
pub fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// From the first bytes; the name is not believed.
fn media_type(head: &[u8]) -> &'static str {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if head.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        "image/gif"
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

/// Whether the first bytes are one of the images that can be shown.
pub(crate) fn is_image(head: &[u8]) -> bool {
    media_type(head).starts_with("image/")
}

/// The type of what `show_html` stores. An upload never gets it: its type
/// comes from its first bytes, which only tell images.
pub const ARTIFACT: &str = "application/vnd.veloce.artifact";

fn extension(media_type: &str, name: &str) -> String {
    if media_type == ARTIFACT {
        return "html".into();
    }
    let image = match media_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    };
    if let Some(image) = image {
        return image.into();
    }
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        // `meta` is taken.
        .filter(|e| (1..=10).contains(&e.len()) && e != "meta")
        .filter(|e| e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "bin".into())
}

/// The last component of a name given by a client, without anything that
/// could hide or forge what surrounds it, and of bounded length.
pub fn clean_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|&c| {
            !c.is_control()
                // Invisible marks and direction overrides.
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() {
        return "file".into();
    }
    if name.len() <= MAX_NAME {
        return name.into();
    }
    // The extension survives the cut.
    let end = name
        .rfind('.')
        .filter(|i| name.len() - i <= 16)
        .map_or("", |i| &name[i..]);
    let mut cut = MAX_NAME - end.len();
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{end}", &name[..cut])
}

/// A name that a shell command can use without quotes.
fn shell_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '.' | '-' | '_' => c,
            c if c.is_alphanumeric() => c,
            _ => '_',
        })
        .collect();
    // Neither an option nor a hidden file.
    match name.starts_with(['-', '.']) {
        true => format!("_{name}"),
        false => name,
    }
}

fn missing(name: &str) -> String {
    format!("[attachment missing: {name}]")
}

fn text(text: String) -> ContentPart {
    ContentPart::Text { text }
}

#[cfg(test)]
#[path = "attachments_tests.rs"]
mod tests;
