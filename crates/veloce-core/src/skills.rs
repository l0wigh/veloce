//! Skills : savoir-faire en `SKILL.md`, indexés en une ligne, chargés à la
//! demande, et versionnés à chaque écriture.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use veloce_memory::Store;

const MAX_BODY: usize = 8_000;
const MAX_DESCRIPTION: usize = 120;
/// Taille de l'index injecté dans le prompt système.
const MAX_INDEX: usize = 2_000;

/// Skills intégrés au binaire, lisibles par tous les bots et non modifiables.
const CORE: &[(&str, &str)] = &[
    (
        "veloce-basics",
        include_str!("../skills/veloce-basics/SKILL.md"),
    ),
    (
        "veloce-team",
        include_str!("../skills/veloce-team/SKILL.md"),
    ),
    (
        "veloce-memory",
        include_str!("../skills/veloce-memory/SKILL.md"),
    ),
    (
        "veloce-docs",
        include_str!("../skills/veloce-docs/SKILL.md"),
    ),
];
/// Préfixe réservé aux skills intégrés.
const RESERVED: &str = "veloce-";

fn reserved(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with(RESERVED)
}

fn description(text: &str) -> String {
    field(text, "description")
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_DESCRIPTION)
        .collect()
}

fn core_text(name: &str) -> Option<&'static str> {
    CORE.iter().find(|c| c.0 == name).map(|c| c.1)
}

/// Skill intégré, pour les bots qui n'ont pas accès aux autres.
pub fn load_core(name: &str) -> Result<String, String> {
    core_text(name)
        .map(str::to_owned)
        .ok_or_else(|| format!("unknown skill: {name}"))
}

/// Les skills intégrés seuls, au format de l'index.
pub fn core_index() -> String {
    CORE.iter()
        .map(|(name, text)| format!("\n- {name}: {}", description(text)))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub project: bool,
    /// Intégré au binaire : sans fichier.
    pub core: bool,
}

/// Emplacements des skills ; celui du projet l'emporte.
#[derive(Debug, Clone)]
pub struct Skills {
    pub global: PathBuf,
    /// `<dossier>/.veloce`, absent hors projet.
    pub project: Option<PathBuf>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Valeur d'une clé de l'en-tête `---`.
fn field(text: &str, key: &str) -> Option<String> {
    let header = text.strip_prefix("---\n")?.split("\n---").next()?;
    header.lines().find_map(|line| {
        let value = line.strip_prefix(key)?.strip_prefix(':')?;
        Some(value.trim().trim_matches('"').to_owned())
    })
}

/// Lit un skill sans jamais suivre un lien : un dépôt cloné pourrait sinon
/// faire lire un fichier extérieur.
fn read(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let linked = [dir, path]
        .iter()
        .any(|p| p.symlink_metadata().is_ok_and(|m| m.is_symlink()));
    if linked {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

impl Skills {
    fn roots(&self) -> impl Iterator<Item = (PathBuf, bool)> {
        std::iter::once((self.global.join("skills"), false))
            .chain(self.project.iter().map(|p| (p.join("skills"), true)))
    }

    pub fn list(&self) -> Vec<Skill> {
        let mut found = BTreeMap::new();
        for (root, project) in self.roots() {
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path().join("SKILL.md");
                let usable = valid_name(&name) && !reserved(&name);
                let Some(text) = usable.then(|| read(&path)).flatten() else {
                    continue;
                };
                let skill = Skill {
                    name: name.clone(),
                    description: description(&text),
                    path,
                    project,
                    core: false,
                };
                found.insert(name, skill);
            }
        }
        // Les intégrés d'abord : la limite de l'index ne les coupe jamais.
        CORE.iter()
            .map(|(name, text)| Skill {
                name: (*name).to_owned(),
                description: description(text),
                path: PathBuf::new(),
                project: false,
                core: true,
            })
            .chain(found.into_values())
            .collect()
    }

    pub fn find(&self, name: &str) -> Result<Skill, String> {
        self.list()
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| format!("unknown skill: {name}"))
    }

    /// Un skill qui a un fichier et des versions.
    fn editable(&self, name: &str) -> Result<Skill, String> {
        let skill = self.find(name)?;
        if skill.core {
            return Err(format!(
                "{name} est intégré à Veloce : ni versions ni retour"
            ));
        }
        Ok(skill)
    }

    pub fn load(&self, name: &str) -> Result<String, String> {
        if let Some(text) = core_text(name) {
            return Ok(text.to_owned());
        }
        read(&self.find(name)?.path).ok_or_else(|| format!("cannot read skill {name}"))
    }

    /// Une ligne par skill, pour le prompt système.
    pub fn index(&self) -> String {
        let mut index = String::new();
        for skill in self.list() {
            let line = format!("\n- {}: {}", skill.name, skill.description);
            if index.len() + line.len() > MAX_INDEX {
                break;
            }
            index.push_str(&line);
        }
        index
    }

    /// Crée ou remplace un skill. Renvoie son numéro de version.
    pub fn write(
        &self,
        store: &Store,
        author: &str,
        name: &str,
        description: &str,
        body: &str,
        global: bool,
    ) -> Result<usize, String> {
        if !valid_name(name) {
            return Err("name: letters, digits, - and _ only".into());
        }
        if reserved(name) {
            return Err(format!("names starting with {RESERVED} are built in"));
        }
        if body.len() > MAX_BODY {
            return Err(format!("content longer than {MAX_BODY} bytes"));
        }
        let description: String = description
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_DESCRIPTION)
            .collect();
        let root = if global {
            &self.global
        } else {
            self.project.as_ref().ok_or("no project folder here")?
        };
        let path = root.join("skills").join(name).join("SKILL.md");
        for part in [
            root.clone(),
            root.join("skills"),
            root.join("skills").join(name),
            path.clone(),
        ] {
            if part.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
                return Err("refusing to write through a symbolic link".into());
            }
        }
        let scope = if global { "global" } else { "project" };
        let version = self.save(store, &path, author, |version| {
            format!(
                "---\nname: {name}\ndescription: {description}\nscope: {scope}\n\
                 version: {version}\n---\n{}\n",
                body.trim()
            )
        })?;
        Ok(version)
    }

    fn save(
        &self,
        store: &Store,
        path: &Path,
        author: &str,
        content: impl FnOnce(usize) -> String,
    ) -> Result<usize, String> {
        let key = path.display().to_string();
        let mut history = store.skill_versions(&key)?;
        // Une retouche faite à la main devient une version, pour ne pas la perdre.
        if let Some(current) = read(path)
            && history.last().is_none_or(|v| v.content != current)
        {
            store.add_skill_version(&key, "(manual)", &current)?;
            history = store.skill_versions(&key)?;
        }
        let version = history.len() + 1;
        let content = content(version);
        let parent = path.parent().ok_or("invalid path")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        std::fs::write(path, &content).map_err(|e| e.to_string())?;
        store.add_skill_version(&key, author, &content)?;
        Ok(version)
    }

    /// Revient à la version `to`, par défaut la précédente.
    pub fn rollback(&self, store: &Store, name: &str, to: Option<usize>) -> Result<usize, String> {
        let skill = self.editable(name)?;
        let history = store.skill_versions(&skill.path.display().to_string())?;
        let current = read(&skill.path).unwrap_or_default();
        let target = match to {
            Some(n) => n.checked_sub(1).and_then(|i| history.get(i)),
            None => history.iter().rev().find(|v| v.content != current),
        };
        let content = target.ok_or("aucune version à restaurer")?.content.clone();
        self.save(store, &skill.path, "(rollback)", |_| content)
    }

    /// Différences entre la version précédente et l'actuelle.
    pub fn diff(&self, store: &Store, name: &str) -> Result<String, String> {
        let skill = self.editable(name)?;
        let history = store.skill_versions(&skill.path.display().to_string())?;
        let current = read(&skill.path).unwrap_or_default();
        let previous = history
            .iter()
            .rev()
            .find(|v| v.content != current)
            .map_or("", |v| v.content.as_str());
        Ok(diff(previous, &current))
    }
}

/// Différences ligne à ligne (plus longue sous-suite commune).
fn diff(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut common = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, String::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if j >= b.len() || (i < a.len() && common[i + 1][j] >= common[i][j + 1]) {
            out.push_str(&format!("-{}\n", a[i]));
            i += 1;
        } else {
            out.push_str(&format!("+{}\n", b[j]));
            j += 1;
        }
    }
    out
}
