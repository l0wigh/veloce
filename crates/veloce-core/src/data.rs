//! Deletion, reset, export and import.
//!
//! Only the global folder is concerned: the `.veloce/` of projects
//! belong to their repositories.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use veloce_memory::{Dump, DumpFile, Store, chat_key};
use veloce_proto::{ContentPart, Message, Profile};
use veloce_tools::Doomed;

use crate::config::{bot_files, bot_text, parse_bot};

use crate::attachments::Attachments;
use crate::config::{Config, RoomMode, RoomSpec};
use crate::limits;
use crate::team::Team;

type Result<T> = std::result::Result<T, String>;

const FORMAT: &str = "veloce-export";
const MAX_EXPORT: u64 = 500_000_000;
/// Most that the files sent by the human take in a backup, before base64, for
/// the whole to stay under [`MAX_EXPORT`].
const MAX_UPLOADS: u64 = 200_000_000;
/// Marks the paths of the global folder, which differs from one machine to another.
const GLOBAL: &str = "~global/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Backup,
    Pack,
}

/// What a pack carries in addition to the bots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Definitions, personas and named skills.
    Bot,
    /// And the personal memories of the bots.
    Memory,
    /// And their conversations.
    Full,
}

impl std::str::FromStr for Level {
    type Err = String;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "bot" => Ok(Self::Bot),
            // The French names are still accepted for existing scripts.
            "memory" | "memoire" => Ok(Self::Memory),
            "full" | "complet" => Ok(Self::Full),
            _ => Err(veloce_i18n::t!("core.data.levels")),
        }
    }
}

/// Keeps from the data only what belongs to the `bots`.
fn owned_by(mut data: Dump, bots: &BTreeSet<String>, level: Level) -> Dump {
    data.conversations
        .retain(|c| level == Level::Full && bots.contains(&c.1));
    let kept: BTreeSet<String> = data.conversations.iter().map(|c| chat_key(c.0)).collect();
    data.reasoning.retain(|r| kept.contains(&chat_key(r.0)));
    data.models.retain(|m| kept.contains(&chat_key(m.0)));
    data.plans.retain(|p| kept.contains(&chat_key(p.0)));
    data.copilot.retain(|id| kept.contains(&chat_key(*id)));
    let inside = |key: &str| kept.contains(key.split('/').next().unwrap_or(key));
    data.messages.retain(|m| inside(&m.1));
    data.summaries.retain(|s| inside(&s.0));
    data.traces.retain(|t| inside(&t.0));
    data.notes.retain(|n| inside(&n.0));
    data.memories.retain(|m| {
        level >= Level::Memory && m.1.strip_prefix("bot:").is_some_and(|b| bots.contains(b))
    });
    data.skill_versions.clear();
    // A pack carries no file of the cache.
    data.files.clear();
    // Nor anything that would run by itself, nor what the human has read.
    data.reads.clear();
    data.tasks.clear();
    data.cronjobs.clear();
    // Consumption is not shared.
    data.usage.clear();
    data
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    format: String,
    version: u32,
    pub kind: Kind,
    /// Path relative to the global folder → content.
    pub files: BTreeMap<String, String>,
    pub data: Option<Dump>,
}

fn show(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn path_error(path: &Path, error: &dyn std::fmt::Display) -> String {
    veloce_i18n::t!("core.data.path_error", path = path.display(), error = error)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The only paths an export may contain.
fn allowed(path: &str, kind: Kind) -> bool {
    let named = |file: &str, ext: &str| file.strip_suffix(ext).is_some_and(valid_name);
    let backup = kind == Kind::Backup;
    match path.split('/').collect::<Vec<_>>()[..] {
        ["config.toml" | "policy.toml" | limits::FILE] => backup,
        ["rooms", file] => backup && named(file, ".toml"),
        ["bots", file] => named(file, ".toml"),
        ["personas", file] => named(file, ".md"),
        ["skills", name, "SKILL.md"] => valid_name(name),
        ["docs", ..] => backup && crate::docs::is_own(path),
        _ => false,
    }
}

/// A file of the global folder, without following links.
fn read_file(global: &Path, relative: &str) -> Option<String> {
    let path = global.join(relative);
    let plain = path.symlink_metadata().is_ok_and(|m| m.is_file());
    plain.then(|| std::fs::read_to_string(path).ok()).flatten()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

impl Export {
    fn new(kind: Kind) -> Self {
        Self {
            format: FORMAT.into(),
            version: 1,
            kind,
            files: BTreeMap::new(),
            data: None,
        }
    }

    fn add(&mut self, global: &Path, relative: String) -> bool {
        if !allowed(&relative, self.kind) {
            return false;
        }
        match read_file(global, &relative) {
            Some(content) => {
                self.files.insert(relative, content);
                true
            }
            None => false,
        }
    }

    /// Full backup, excluding the token and undo points.
    pub fn backup(global: &Path, store: &Store, attachments: &Attachments) -> Result<Self> {
        let mut export = Self::new(Kind::Backup);
        export.add(global, "config.toml".into());
        export.add(global, "policy.toml".into());
        export.add(global, limits::FILE.into());
        for dir in ["bots", "personas", "rooms"] {
            for name in names(&global.join(dir)) {
                export.add(global, format!("{dir}/{name}"));
            }
        }
        for name in names(&global.join("skills")) {
            export.add(global, format!("skills/{name}/SKILL.md"));
        }
        for name in crate::docs::own(global) {
            export.add(global, format!("docs/{name}"));
        }
        let mut data = store.dump()?;
        data.files = shown_files(&data, attachments);
        data.files.extend(sent_files(&data, attachments));
        let prefix = format!("{}/", global.display());
        for version in &mut data.skill_versions {
            if let Some(rest) = version.1.strip_prefix(&prefix) {
                version.1 = format!("{GLOBAL}{rest}");
            }
        }
        export.data = Some(data);
        Ok(export)
    }

    /// Global bots, their personas, the named skills, and depending on `level`
    /// their memories and conversations.
    pub fn pack(
        global: &Path,
        store: &Store,
        bots: &[String],
        skills: &[String],
        level: Level,
    ) -> Result<Self> {
        let config = Config::load(global, None).map_err(show)?;
        let mut export = Self::new(Kind::Pack);
        for name in bots {
            let bot = config.bot(name).map_err(show)?;
            if !export.add(global, format!("bots/{name}.toml")) {
                return Err(veloce_i18n::t!("core.data.bot_file_name", name = name));
            }
            if let Some(persona) = &bot.persona {
                export.add(global, format!("personas/{persona}.md"));
            }
        }
        for name in skills {
            if !export.add(global, format!("skills/{name}/SKILL.md")) {
                return Err(veloce_i18n::t!("core.data.skill_not_found", name = name));
            }
        }
        if level > Level::Bot {
            let bots = bots.iter().cloned().collect();
            export.data = Some(owned_by(store.dump()?, &bots, level));
        }
        Ok(export)
    }

    /// Writes into a new file, readable by its owner only.
    pub fn write(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_vec(self).map_err(show)?;
        // `read` would refuse it: better known now than on the day it is needed.
        if json.len() as u64 > MAX_EXPORT {
            return Err(path_error(path, &veloce_i18n::t!("core.data.too_big")));
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(path)
            .and_then(|mut file| file.write_all(&json))
            .map_err(|e| path_error(path, &e))
    }

    pub fn read(path: &Path) -> Result<Self> {
        let fail = |e: &dyn std::fmt::Display| path_error(path, e);
        let meta = std::fs::metadata(path).map_err(|e| fail(&e))?;
        if meta.len() > MAX_EXPORT {
            return Err(fail(&veloce_i18n::t!("core.data.too_big")));
        }
        let export: Export = serde_json::from_slice(&std::fs::read(path).map_err(|e| fail(&e))?)
            .map_err(|e| fail(&e))?;
        if export.format != FORMAT || export.version != 1 {
            return Err(fail(&veloce_i18n::t!("core.data.unknown_format")));
        }
        if let Some(bad) = export.files.keys().find(|p| !allowed(p, export.kind)) {
            return Err(fail(&veloce_i18n::t!(
                "core.data.refused_path",
                path = format!("{bad:?}")
            )));
        }
        if export.kind == Kind::Backup && export.data.is_none() {
            return Err(fail(&veloce_i18n::t!("core.data.inconsistent")));
        }
        Ok(export)
    }
}

/// Prepared import: to be shown to the human before `apply`.
#[derive(Debug)]
pub struct Import {
    /// Files that will be created; none exists already.
    pub files: BTreeMap<String, String>,
    /// What the import changes or leaves aside.
    pub notes: Vec<String>,
    kind: Kind,
    data: Option<Dump>,
}

impl Import {
    /// `folder`: folder given to the conversations of a pack.
    pub fn prepare(
        global: &Path,
        store: &Store,
        export: Export,
        folder: Option<&Path>,
    ) -> Result<Self> {
        let mut import = Import {
            files: BTreeMap::new(),
            notes: Vec::new(),
            kind: export.kind,
            data: export.data,
        };
        match export.kind {
            Kind::Backup => import.backup(global, store, export.files)?,
            Kind::Pack => {
                let installed = import.pack(global, export.files)?;
                import.pack_data(&installed, folder)?;
            }
        }
        Ok(import)
    }

    fn keep(&mut self, global: &Path, path: String, content: String) {
        if global.join(&path).symlink_metadata().is_ok() {
            self.notes
                .push(veloce_i18n::t!("core.data.kept", path = path));
        } else {
            self.files.insert(path, content);
        }
    }

    fn backup(
        &mut self,
        global: &Path,
        store: &Store,
        files: BTreeMap<String, String>,
    ) -> Result<()> {
        if !store.is_empty()? {
            return Err(veloce_i18n::t!("core.data.restore_not_empty"));
        }
        for (path, content) in files {
            self.keep(global, path, content);
        }
        // These two files decide where keys go and what is allowed.
        for name in ["config.toml", "policy.toml"] {
            if let Some(content) = self.files.get(name) {
                self.notes.push(veloce_i18n::t!(
                    "core.data.will_install",
                    name = name,
                    content = content
                ));
            }
        }
        let data = self
            .data
            .as_mut()
            .ok_or_else(|| veloce_i18n::t!("core.data.backup_without_data"))?;
        for version in &mut data.skill_versions {
            if let Some(rest) = version.1.strip_prefix(GLOBAL) {
                version.1 = global.join(rest).display().to_string();
            }
        }
        self.notes.push(veloce_i18n::t!(
            "core.data.summary",
            conversations = data.conversations.len(),
            messages = data.messages.len(),
            memories = data.memories.len()
        ));
        Ok(())
    }

    /// A pack comes from a third party: its bots get no privilege.
    fn pack(
        &mut self,
        global: &Path,
        mut files: BTreeMap<String, String>,
    ) -> Result<BTreeSet<String>> {
        let config = Config::load(global, None).map_err(show)?;
        let bots: Vec<String> = files
            .keys()
            .filter(|p| p.starts_with("bots/"))
            .cloned()
            .collect();
        let mut personas = BTreeSet::new();
        let mut installed = BTreeSet::new();
        for path in bots {
            let text = files.remove(&path).unwrap_or_default();
            let mut bot = parse_bot(Path::new(&path), &text).map_err(show)?;
            if path != format!("bots/{}.toml", bot.name) {
                return Err(veloce_i18n::t!("core.data.name_mismatch", path = path));
            }
            if bot.persona.as_deref().is_some_and(|p| !valid_name(p)) {
                return Err(veloce_i18n::t!("core.data.invalid_persona", path = path));
            }
            if config.bots.contains_key(&bot.name) || config.broken.contains_key(&bot.name) {
                self.notes
                    .push(veloce_i18n::t!("core.data.bot_present", name = bot.name));
                continue;
            }
            if bot.policy > Profile::Auto {
                bot.policy = Profile::Auto;
                self.notes
                    .push(veloce_i18n::t!("core.data.policy_lowered", name = bot.name));
            }
            if bot.can_create_bots {
                bot.can_create_bots = false;
                self.notes.push(veloce_i18n::t!(
                    "core.data.creation_disabled",
                    name = bot.name
                ));
            }
            bot.parent = None;
            let tools = if bot.tools.is_empty() {
                veloce_i18n::t!("core.data.no_tools")
            } else {
                bot.tools.join(", ")
            };
            self.notes.push(veloce_i18n::t!(
                "core.data.bot",
                name = bot.name,
                provider = bot.provider,
                model = bot.model,
                tools = tools
            ));
            if !config.providers.contains_key(&bot.provider) {
                self.notes.push(veloce_i18n::t!(
                    "core.data.missing_provider",
                    name = bot.name,
                    provider = bot.provider
                ));
            }
            personas.extend(bot.persona.clone());
            installed.insert(bot.name.clone());
            let text = bot_text(&bot).map_err(show)?;
            self.keep(global, path, text);
        }
        for (path, content) in files {
            if let Some(name) = path
                .strip_prefix("personas/")
                .and_then(|p| p.strip_suffix(".md"))
            {
                if personas.contains(name) {
                    self.keep(global, path, content);
                }
            } else {
                self.notes
                    .push(veloce_i18n::t!("core.data.global_skill", path = path));
                self.keep(global, path, content);
            }
        }
        Ok(installed)
    }

    /// Memories and conversations of the installed bots only. They will be read back
    /// by the model: memories are shown in full before confirmation.
    fn pack_data(&mut self, installed: &BTreeSet<String>, folder: Option<&Path>) -> Result<()> {
        let Some(data) = self.data.take() else {
            return Ok(());
        };
        let mut data = owned_by(data, installed, Level::Full);
        let folder = folder
            .map(|f| {
                let path = f.canonicalize().ok().filter(|p| p.is_dir());
                path.ok_or_else(|| veloce_i18n::t!("core.folder_not_found", path = f.display()))
            })
            .transpose()?;
        // The original folder would open local files to bots from elsewhere.
        for conversation in &mut data.conversations {
            conversation.2 = folder.as_ref().map(|f| f.display().to_string());
        }
        for (_, scope, text, pinned, _) in &data.memories {
            let text = text.replace('\n', " ");
            self.notes.push(if *pinned {
                veloce_i18n::t!("core.data.pinned_memory", scope = scope, text = text)
            } else {
                veloce_i18n::t!("core.data.memory", scope = scope, text = text)
            });
        }
        for (_, bot, _, title, _) in &data.conversations {
            self.notes.push(veloce_i18n::t!(
                "core.data.conversation",
                bot = bot,
                title = title
            ));
        }
        self.data = Some(data);
        Ok(())
    }

    pub fn apply(self, global: &Path, store: &Store, attachments: &Attachments) -> Result<()> {
        // The database first: on failure, no file has been written.
        if let Some(data) = &self.data {
            match self.kind {
                Kind::Backup => {
                    let _locks = store.claim_all()?;
                    store.restore(data)?;
                    // The cache is best effort: a file that cannot be put back
                    // shows as no longer available, like any other.
                    for file in &data.files {
                        let _ = restore_file(attachments, file);
                    }
                }
                Kind::Pack => store.merge(data)?,
            }
        }
        for (path, content) in &self.files {
            let target = global.join(path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(show)?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .and_then(|mut file| file.write_all(content.as_bytes()))
                .map_err(|e| path_error(&target, &e))?;
            if self.kind == Kind::Pack && path.starts_with("skills/") {
                store.add_skill_version(&target.display().to_string(), "(import)", content)?;
            }
        }
        Ok(())
    }
}

/// The files that the results of `show_image` and `show_html` of the
/// conversations cite and that the cache still has.
fn shown_files(data: &Dump, attachments: &Attachments) -> Vec<DumpFile> {
    let mut ids = BTreeSet::new();
    for (_, _, body, _, _) in &data.messages {
        let Ok(message) = serde_json::from_str::<Message>(body) else {
            continue;
        };
        for part in &message.content {
            if let ContentPart::ToolResult { content, .. } = part
                && let Some(id) = crate::images::cited(content)
            {
                ids.insert(id.to_owned());
            }
        }
    }
    ids.iter()
        .filter_map(|id| {
            let (attachment, path) = attachments.get(id)?;
            let kind = if attachment.media_type == crate::attachments::ARTIFACT {
                "artifact"
            } else if attachment.media_type.starts_with("image/") {
                "image"
            } else {
                return None;
            };
            let bytes = std::fs::read(path).ok()?;
            Some(DumpFile {
                id: attachment.id,
                name: attachment.name,
                kind: kind.into(),
                data: base64::engine::general_purpose::STANDARD.encode(bytes),
            })
        })
        .collect()
}

/// The files that the human sent in the conversations and that the cache still
/// has, the latest first as long as there is room.
fn sent_files(data: &Dump, attachments: &Attachments) -> Vec<DumpFile> {
    let known: BTreeSet<&str> = data.files.iter().map(|f| f.id.as_str()).collect();
    let mut seen = BTreeSet::new();
    let mut room = MAX_UPLOADS;
    let mut files = Vec::new();
    for (_, _, body, _, _) in data.messages.iter().rev() {
        let Ok(message) = serde_json::from_str::<Message>(body) else {
            continue;
        };
        for part in message.content {
            let id = match part {
                ContentPart::Image { id, .. } => id,
                ContentPart::File(file) => file.id,
                _ => continue,
            };
            if known.contains(id.as_str()) || !seen.insert(id.clone()) {
                continue;
            }
            let Some((attachment, path)) = attachments.get(&id) else {
                continue;
            };
            let size = std::fs::metadata(&path).map_or(u64::MAX, |m| m.len());
            if size > room {
                continue;
            }
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            room -= size;
            files.push(DumpFile {
                id: attachment.id,
                name: attachment.name,
                kind: "upload".into(),
                data: base64::engine::general_purpose::STANDARD.encode(bytes),
            });
        }
    }
    files
}

/// Puts a file back in the cache under its id. The id is the digest of the
/// content: a file that does not match is refused, and the kind is checked
/// again (an image reads as one, an artifact is UTF-8) as `show_image` and
/// `show_html` did.
fn restore_file(attachments: &Attachments, file: &DumpFile) -> Result<()> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&file.data)
        .map_err(show)?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != file.id {
        return Err("file does not match its id".into());
    }
    let artifact = match file.kind.as_str() {
        "artifact" => {
            if bytes.len() > crate::images::MAX_ARTIFACT || std::str::from_utf8(&bytes).is_err() {
                return Err("not an artifact".into());
            }
            true
        }
        "image" => {
            if bytes.len() as u64 > crate::images::MAX_IMAGE
                || !crate::attachments::is_image(&bytes)
            {
                return Err("not an image".into());
            }
            false
        }
        // Any file can be sent; its type is read again from its content.
        "upload" if bytes.len() as u64 <= crate::attachments::MAX_SIZE => false,
        _ => return Err("unknown kind of file".into()),
    };
    let mut upload = attachments.upload(bytes.len() as u64).map_err(show)?;
    upload.write(&bytes).map_err(show)?;
    if artifact {
        upload.finish_as(&file.name, crate::attachments::ARTIFACT.to_owned())
    } else {
        upload.finish(&file.name)
    }
    .map(|_| ())
    .map_err(show)
}

/// Erases everything except the config, the policy and the server token.
pub fn clean(global: &Path, store: &Store, attachments: &Attachments) -> Result<()> {
    let _locks = store.claim_all()?;
    store.wipe()?;
    for dir in [
        "bots",
        "personas",
        "rooms",
        "skills",
        "checkpoints",
        crate::changes::DIR,
        "prices",
        "processes",
    ] {
        match std::fs::remove_dir_all(global.join(dir)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(path_error(Path::new(dir), &e));
            }
            _ => {}
        }
    }
    // The devices are gone, their subscriptions with them.
    match std::fs::remove_file(global.join("push.json")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(path_error(Path::new("push.json"), &e));
        }
        _ => {}
    }
    // No conversation is left to refer to an attached file.
    attachments
        .purge()
        .map_err(|e| path_error(Path::new("attachments"), &e))
}

/// A room file, by the name of the room.
struct RoomFile {
    name: String,
    path: PathBuf,
    room: RoomSpec,
}

/// The rooms `bot` is in, then the files that do not read, where it may be too.
fn rooms_of(roots: &[PathBuf], bot: &str) -> (Vec<RoomFile>, Vec<String>) {
    let (mut rooms, mut unread) = (Vec::new(), Vec::new());
    for dir in roots.iter().map(|r| r.join("rooms")) {
        for file in names(&dir) {
            let Some(name) = file.strip_suffix(".toml").map(str::to_owned) else {
                continue;
            };
            let path = dir.join(&file);
            let room = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| toml::from_str::<RoomSpec>(&t).ok());
            match room {
                Some(room) if room.bots.iter().any(|b| b == bot) => {
                    rooms.push(RoomFile { name, path, room });
                }
                Some(_) => {}
                None => unread.push(name),
            }
        }
    }
    (rooms, unread)
}

/// What became of a room that a bot left.
enum Left {
    /// It was alone there.
    Deleted(String),
    Smaller(String),
    /// It led it: everyone speaks there now.
    Freed(String),
}

/// Removes `bot` from the rooms.
fn leave_rooms(roots: &[PathBuf], bot: &str) -> Result<Vec<Left>> {
    let mut changes = Vec::new();
    for RoomFile {
        name,
        path,
        mut room,
    } in rooms_of(roots, bot).0
    {
        room.bots.retain(|b| b != bot);
        if room.bots.is_empty() {
            std::fs::remove_file(&path).map_err(show)?;
            changes.push(Left::Deleted(name));
            continue;
        }
        let mut change = Left::Smaller(name.clone());
        if room.lead.as_deref() == Some(bot) {
            room.lead = None;
            if room.mode == RoomMode::Orchestrated {
                room.mode = RoomMode::Free;
                change = Left::Freed(name);
            }
        }
        std::fs::write(&path, toml::to_string(&room).map_err(show)?).map_err(show)?;
        changes.push(change);
    }
    Ok(changes)
}

/// Its cron jobs were tables of its file: they go with it, and a bot created
/// later under the same name does not find them again. Returns how many.
fn forget_jobs(store: &Store, bot: &str) -> Result<usize> {
    let jobs = store.cronjobs()?.into_iter().filter(|job| job.bot == bot);
    let mut forgotten = 0;
    for job in jobs {
        store.delete_cronjob(&job.id)?;
        forgotten += 1;
    }
    Ok(forgotten)
}

/// Deletes a bot on behalf of the bot that created it, and says what changed,
/// in English for the model. Conversations and memories stay. A room that would
/// be left empty is not a bot's to delete: refused then, with nothing changed.
pub(crate) fn retire_bot(team: &Team, config: &Config, name: &str) -> Result<String> {
    let roots: Vec<PathBuf> = std::iter::once(&team.global)
        .chain(&team.project)
        .cloned()
        .collect();
    let (rooms, unread) = rooms_of(&roots, name);
    let alone: Vec<&str> = rooms
        .iter()
        .filter(|r| r.room.bots.iter().all(|b| b == name))
        .map(|r| r.name.as_str())
        .collect();
    if !alone.is_empty() {
        return Err(format!(
            "{name} is the only bot of these rooms: {}. Retiring it would delete them, which is \
             for the human to decide: nothing was changed, tell the human",
            alone.join(", ")
        ));
    }
    // Its processes go with it.
    let processes = team.processes.as_ref();
    let _removal = processes.map(|p| p.remove(vec![Doomed::Bot(name.to_owned())]));
    // A change being saved would write the file again.
    let _files = bot_files();
    config.remove_bot(name).map_err(show)?;
    let mut said = vec![format!("{name} retired")];
    let after = |e: String| format!("{name} retired, but its traces are not all gone: {e}");
    if let Some(store) = &team.store {
        match forget_jobs(store, name).map_err(after)? {
            0 => {}
            n => said.push(format!("cron jobs deleted: {n}")),
        }
    }
    for left in leave_rooms(&roots, name).map_err(after)? {
        said.push(match left {
            Left::Deleted(room) => format!("room {room} deleted (empty)"),
            Left::Smaller(room) => format!("removed from room {room}"),
            Left::Freed(room) => format!(
                "removed from room {room}, which it led: its mode is now `free`, everyone \
                 speaks there"
            ),
        });
    }
    if !unread.is_empty() {
        said.push(format!(
            "these room files do not read and were left as they are: {}",
            unread.join(", ")
        ));
    }
    Ok(said.join("\n"))
}

/// Deletes a bot, and with `data` its conversations and memories.
pub fn delete_bot(
    global: &Path,
    project: Option<&Path>,
    store: &Store,
    name: &str,
    data: bool,
    attachments: &Attachments,
) -> Result<Vec<String>> {
    let config = Config::load(global, project).map_err(show)?;
    config.bot_file(name).map_err(show)?;
    // The data first: it is the only step that can be refused.
    if data {
        let own: Vec<i64> = store
            .conversations()?
            .into_iter()
            .filter(|c| c.bot == name)
            .map(|c| c.id)
            .collect();
        store.delete_bot_data(name)?;
        own.into_iter().for_each(|id| attachments.forget(id));
    }
    // A change being saved would write the file again.
    let _files = bot_files();
    config.remove_bot(name).map_err(show)?;
    forget_jobs(store, name)?;
    let roots: Vec<PathBuf> = std::iter::once(global)
        .chain(project)
        .map(Path::to_owned)
        .collect();
    let said = |left| match left {
        Left::Deleted(name) => veloce_i18n::t!("core.data.room_deleted", name = name),
        Left::Smaller(name) | Left::Freed(name) => {
            veloce_i18n::t!("core.data.left_room", name = name)
        }
    };
    Ok(leave_rooms(&roots, name)?.into_iter().map(said).collect())
}
