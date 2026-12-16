//! Suppression, remise à zéro, export et import.
//!
//! Seul le dossier global est concerné : les `.veloce/` des projets
//! appartiennent à leurs dépôts.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use veloce_memory::{Dump, Store, chat_key};
use veloce_proto::{BotSpec, Profile};

use crate::config::{Config, RoomMode, RoomSpec};

type Result<T> = std::result::Result<T, String>;

const FORMAT: &str = "veloce-export";
const MAX_EXPORT: u64 = 500_000_000;
/// Marque les chemins du dossier global, qui change d'une machine à l'autre.
const GLOBAL: &str = "~global/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Backup,
    Pack,
}

/// Ce qu'un pack emporte en plus des bots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Définitions, personas et skills nommés.
    Bot,
    /// Et les souvenirs personnels des bots.
    Memory,
    /// Et leurs conversations.
    Full,
}

impl std::str::FromStr for Level {
    type Err = String;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "bot" => Ok(Self::Bot),
            "memoire" => Ok(Self::Memory),
            "complet" => Ok(Self::Full),
            _ => Err("niveaux : bot, memoire, complet".into()),
        }
    }
}

/// Ne garde des données que ce qui appartient aux `bots`.
fn owned_by(mut data: Dump, bots: &BTreeSet<String>, level: Level) -> Dump {
    data.conversations
        .retain(|c| level == Level::Full && bots.contains(&c.1));
    let kept: BTreeSet<String> = data.conversations.iter().map(|c| chat_key(c.0)).collect();
    let inside = |key: &str| kept.contains(key.split('/').next().unwrap_or(key));
    data.messages.retain(|m| inside(&m.1));
    data.summaries.retain(|s| inside(&s.0));
    data.memories.retain(|m| {
        level >= Level::Memory && m.1.strip_prefix("bot:").is_some_and(|b| bots.contains(b))
    });
    data.skill_versions.clear();
    data
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    format: String,
    version: u32,
    pub kind: Kind,
    /// Chemin relatif au dossier global → contenu.
    pub files: BTreeMap<String, String>,
    pub data: Option<Dump>,
}

fn show(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Les seuls chemins qu'un export peut contenir.
fn allowed(path: &str, kind: Kind) -> bool {
    let named = |file: &str, ext: &str| file.strip_suffix(ext).is_some_and(valid_name);
    let backup = kind == Kind::Backup;
    match path.split('/').collect::<Vec<_>>()[..] {
        ["config.toml" | "policy.toml"] => backup,
        ["rooms", file] => backup && named(file, ".toml"),
        ["bots", file] => named(file, ".toml"),
        ["personas", file] => named(file, ".md"),
        ["skills", name, "SKILL.md"] => valid_name(name),
        _ => false,
    }
}

/// Un fichier du dossier global, sans suivre de lien.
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

    /// Sauvegarde complète, hors jeton et points d'undo.
    pub fn backup(global: &Path, store: &Store) -> Result<Self> {
        let mut export = Self::new(Kind::Backup);
        export.add(global, "config.toml".into());
        export.add(global, "policy.toml".into());
        for dir in ["bots", "personas", "rooms"] {
            for name in names(&global.join(dir)) {
                export.add(global, format!("{dir}/{name}"));
            }
        }
        for name in names(&global.join("skills")) {
            export.add(global, format!("skills/{name}/SKILL.md"));
        }
        let mut data = store.dump()?;
        let prefix = format!("{}/", global.display());
        for version in &mut data.skill_versions {
            if let Some(rest) = version.1.strip_prefix(&prefix) {
                version.1 = format!("{GLOBAL}{rest}");
            }
        }
        export.data = Some(data);
        Ok(export)
    }

    /// Bots globaux, leurs personas, les skills nommés, et selon `level` leurs
    /// souvenirs et conversations.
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
                return Err(format!("{name} : le fichier doit s'appeler {name}.toml"));
            }
            if let Some(persona) = &bot.persona {
                export.add(global, format!("personas/{persona}.md"));
            }
        }
        for name in skills {
            if !export.add(global, format!("skills/{name}/SKILL.md")) {
                return Err(format!("skill global introuvable : {name}"));
            }
        }
        if level > Level::Bot {
            let bots = bots.iter().cloned().collect();
            export.data = Some(owned_by(store.dump()?, &bots, level));
        }
        Ok(export)
    }

    /// Écrit dans un fichier neuf, lisible par son seul propriétaire.
    pub fn write(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_vec(self).map_err(show)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(path)
            .and_then(|mut file| file.write_all(&json))
            .map_err(|e| format!("{} : {e}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Self> {
        let fail = |e: &dyn std::fmt::Display| format!("{} : {e}", path.display());
        let meta = std::fs::metadata(path).map_err(|e| fail(&e))?;
        if meta.len() > MAX_EXPORT {
            return Err(fail(&"trop gros"));
        }
        let export: Export = serde_json::from_slice(&std::fs::read(path).map_err(|e| fail(&e))?)
            .map_err(|e| fail(&e))?;
        if export.format != FORMAT || export.version != 1 {
            return Err(fail(&"format d'export inconnu"));
        }
        if let Some(bad) = export.files.keys().find(|p| !allowed(p, export.kind)) {
            return Err(fail(&format!("chemin refusé : {bad:?}")));
        }
        if export.kind == Kind::Backup && export.data.is_none() {
            return Err(fail(&"contenu incohérent"));
        }
        Ok(export)
    }
}

/// Import préparé : à montrer à l'humain avant `apply`.
#[derive(Debug)]
pub struct Import {
    /// Fichiers qui seront créés ; aucun n'existe déjà.
    pub files: BTreeMap<String, String>,
    /// Ce que l'import change ou laisse de côté.
    pub notes: Vec<String>,
    kind: Kind,
    data: Option<Dump>,
}

impl Import {
    /// `folder` : dossier donné aux conversations d'un pack.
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
            self.notes.push(format!("conservé tel quel : {path}"));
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
            return Err(
                "une sauvegarde se restaure sur une installation sans conversation ni \
                        souvenir : lancer `veloce clean` d'abord"
                    .into(),
            );
        }
        for (path, content) in files {
            self.keep(global, path, content);
        }
        // Ces deux fichiers décident où partent les clés et ce qui est permis.
        for name in ["config.toml", "policy.toml"] {
            if let Some(content) = self.files.get(name) {
                self.notes
                    .push(format!("{name} sera installé :\n{content}"));
            }
        }
        let data = self.data.as_mut().ok_or("sauvegarde sans données")?;
        for version in &mut data.skill_versions {
            if let Some(rest) = version.1.strip_prefix(GLOBAL) {
                version.1 = global.join(rest).display().to_string();
            }
        }
        self.notes.push(format!(
            "{} conversations, {} messages, {} souvenirs",
            data.conversations.len(),
            data.messages.len(),
            data.memories.len()
        ));
        Ok(())
    }

    /// Un pack vient d'un tiers : ses bots n'obtiennent aucun privilège.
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
            let mut bot: BotSpec = toml::from_str(&text).map_err(|e| format!("{path} : {e}"))?;
            if path != format!("bots/{}.toml", bot.name) {
                return Err(format!("{path} : le nom du bot ne correspond pas"));
            }
            if bot.persona.as_deref().is_some_and(|p| !valid_name(p)) {
                return Err(format!("{path} : persona invalide"));
            }
            if config.bots.contains_key(&bot.name) {
                self.notes
                    .push(format!("bot {} déjà présent : ignoré", bot.name));
                continue;
            }
            if bot.policy > Profile::Auto {
                bot.policy = Profile::Auto;
                self.notes
                    .push(format!("{} : yolo ou smart ramené à auto", bot.name));
            }
            if bot.can_create_bots {
                bot.can_create_bots = false;
                self.notes
                    .push(format!("{} : création de bots désactivée", bot.name));
            }
            bot.parent = None;
            let tools = if bot.tools.is_empty() {
                "aucun".into()
            } else {
                bot.tools.join(", ")
            };
            self.notes.push(format!(
                "bot {} ({}/{}) ; outils : {tools}",
                bot.name, bot.provider, bot.model
            ));
            if !config.providers.contains_key(&bot.provider) {
                self.notes.push(format!(
                    "{} : provider {} absent de ta config",
                    bot.name, bot.provider
                ));
            }
            personas.extend(bot.persona.clone());
            installed.insert(bot.name.clone());
            let text = toml::to_string(&bot).map_err(show)?;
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
                    .push(format!("skill global, suivi par tous tes bots : {path}"));
                self.keep(global, path, content);
            }
        }
        Ok(installed)
    }

    /// Souvenirs et conversations des seuls bots installés. Ils seront relus par
    /// le modèle : les souvenirs sont montrés en entier avant confirmation.
    fn pack_data(&mut self, installed: &BTreeSet<String>, folder: Option<&Path>) -> Result<()> {
        let Some(data) = self.data.take() else {
            return Ok(());
        };
        let mut data = owned_by(data, installed, Level::Full);
        let folder = folder
            .map(|f| {
                let path = f.canonicalize().ok().filter(|p| p.is_dir());
                path.ok_or_else(|| format!("dossier {} introuvable", f.display()))
            })
            .transpose()?;
        // Le dossier d'origine ouvrirait des fichiers d'ici à des bots d'ailleurs.
        for conversation in &mut data.conversations {
            conversation.2 = folder.as_ref().map(|f| f.display().to_string());
        }
        for (_, scope, text, pinned, _) in &data.memories {
            let pin = if *pinned { ", épinglé" } else { "" };
            self.notes.push(format!(
                "souvenir ({scope}{pin}) : {}",
                text.replace('\n', " ")
            ));
        }
        for (_, bot, _, title, _) in &data.conversations {
            self.notes.push(format!("conversation ({bot}) : {title}"));
        }
        self.data = Some(data);
        Ok(())
    }

    pub fn apply(self, global: &Path, store: &Store) -> Result<()> {
        // La base d'abord : en cas d'échec, aucun fichier n'a été écrit.
        if let Some(data) = &self.data {
            match self.kind {
                Kind::Backup => {
                    let _locks = store.claim_all()?;
                    store.restore(data)?;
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
                .map_err(|e| format!("{} : {e}", target.display()))?;
            if self.kind == Kind::Pack && path.starts_with("skills/") {
                store.add_skill_version(&target.display().to_string(), "(import)", content)?;
            }
        }
        Ok(())
    }
}

/// Efface tout sauf la config, la policy et le jeton du serveur.
pub fn clean(global: &Path, store: &Store) -> Result<()> {
    let _locks = store.claim_all()?;
    store.wipe()?;
    for dir in ["bots", "personas", "rooms", "skills", "checkpoints"] {
        match std::fs::remove_dir_all(global.join(dir)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{dir} : {e}"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Retire `bot` des salons ; renvoie ce qui a changé.
fn leave_rooms(roots: &[PathBuf], bot: &str) -> Result<Vec<String>> {
    let mut changes = Vec::new();
    for dir in roots.iter().map(|r| r.join("rooms")) {
        for file in names(&dir) {
            let path = dir.join(&file);
            let Some(mut room) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| toml::from_str::<RoomSpec>(&t).ok())
            else {
                continue;
            };
            if !room.bots.iter().any(|b| b == bot) {
                continue;
            }
            room.bots.retain(|b| b != bot);
            let name = file.trim_end_matches(".toml");
            if room.bots.is_empty() {
                std::fs::remove_file(&path).map_err(show)?;
                changes.push(format!("salon {name} supprimé (vide)"));
                continue;
            }
            if room.lead.as_deref() == Some(bot) {
                room.lead = None;
                if room.mode == RoomMode::Orchestrated {
                    room.mode = RoomMode::Free;
                }
            }
            std::fs::write(&path, toml::to_string(&room).map_err(show)?).map_err(show)?;
            changes.push(format!("retiré du salon {name}"));
        }
    }
    Ok(changes)
}

/// Supprime un bot, et avec `data` ses conversations et souvenirs.
pub fn delete_bot(
    global: &Path,
    project: Option<&Path>,
    store: &Store,
    name: &str,
    data: bool,
) -> Result<Vec<String>> {
    let config = Config::load(global, project).map_err(show)?;
    config.bot_file(name).map_err(show)?;
    // Les données d'abord : c'est la seule étape qui peut être refusée.
    if data {
        store.delete_bot_data(name)?;
    }
    config.remove_bot(name).map_err(show)?;
    let roots: Vec<PathBuf> = std::iter::once(global)
        .chain(project)
        .map(Path::to_owned)
        .collect();
    leave_rooms(&roots, name)
}
