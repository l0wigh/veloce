//! Mode auto : chaque appel d'outil est autorisé, soumis à validation ou refusé.

mod checkpoint;
mod paths;
pub mod sandbox;

pub use checkpoint::{Checkpoints, Undone, turn_id};
pub use paths::{is_secret, resolve};

use std::path::{Path, PathBuf};

use globset::{Glob, GlobMatcher};
use serde::Deserialize;
use veloce_proto::Profile;

/// Ce qu'un appel d'outil veut faire. Les chemins sont déjà résolus.
#[derive(Debug, Clone, PartialEq)]
pub enum Access {
    Read(PathBuf),
    Write(PathBuf),
    Shell(String),
    Network(String),
    /// Parler à un autre bot.
    Talk(String),
    /// Créer, modifier ou retirer un bot.
    Manage(String),
    /// Écrire un souvenir ; la portée `global` touche tous les projets.
    Remember(String),
    /// Écrire un skill, qui guidera les tours suivants.
    Learn(String),
}

/// Droits d'une commande shell dans le sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Workspace en lecture seule, sans réseau.
    ReadOnly,
    /// Workspace modifiable, sans réseau.
    Write,
    /// Workspace modifiable et réseau.
    Full,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Allow(Mode),
    Ask(String),
    Deny(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    tool: String,
    /// Motif glob sur la commande, l'URL ou le chemin relatif au workspace.
    pattern: String,
    action: Action,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    #[serde(default)]
    rules: Vec<RawRule>,
}

#[derive(Debug, Clone)]
struct Rule {
    tool: String,
    matcher: GlobMatcher,
    action: Action,
}

#[derive(Debug, Clone)]
pub struct Policy {
    profile: Profile,
    workspace: PathBuf,
    /// Dossier de Veloce : jamais accessible aux outils.
    private: PathBuf,
    rules: Vec<Rule>,
    sandboxed: bool,
}

/// Caractères qui permettent d'enchaîner, rediriger ou substituer des commandes.
const SHELL_META: &[char] = &[
    ';', '&', '|', '<', '>', '`', '$', '(', ')', '{', '}', '\n', '\r', '\\',
];

/// Commandes lancées sans demander, en lecture seule dans le sandbox.
const READ_ONLY: &[&str] = &[
    "ls",
    "pwd",
    "cat",
    "head",
    "tail",
    "wc",
    "stat",
    "grep",
    "rg",
    "git status",
    "git log",
    "git diff",
];

fn is_read_only(command: &str, workspace: &Path) -> bool {
    !command.contains(SHELL_META)
        && READ_ONLY.iter().any(|allowed| {
            command
                .strip_prefix(allowed)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        && !command.split_whitespace().any(|a| {
            // Un chemin absolu n'est admis que dans le projet.
            (a.starts_with('/') && !Path::new(a).starts_with(workspace))
                || a.starts_with('~')
                || a.contains("..")
                || is_secret(Path::new(a))
        })
}

fn is_config(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str() == ".git" || c.as_os_str() == ".veloce")
}

impl Policy {
    /// `workspace` doit être canonique.
    pub fn new(profile: Profile, workspace: PathBuf, private: PathBuf) -> Self {
        let private = private.canonicalize().unwrap_or(private);
        Self {
            profile,
            workspace,
            private,
            rules: Vec::new(),
            sandboxed: sandbox::available(),
        }
    }

    /// Ajoute les règles d'un `policy.toml`. Un fichier non `trusted` (projet)
    /// ne peut que restreindre : ses règles `allow` sont ignorées.
    pub fn add_rules(&mut self, text: &str, trusted: bool) -> Result<(), String> {
        let file: RuleFile = toml::from_str(text).map_err(|e| e.to_string())?;
        for rule in file.rules {
            if rule.action == Action::Allow && !trusted {
                continue;
            }
            let matcher = Glob::new(&rule.pattern)
                .map_err(|e| e.to_string())?
                .compile_matcher();
            self.rules.push(Rule {
                tool: rule.tool,
                matcher,
                action: rule.action,
            });
        }
        Ok(())
    }

    fn matches(&self, tool: &str, subject: &str, action: Action) -> bool {
        self.rules
            .iter()
            .any(|r| r.action == action && r.tool == tool && r.matcher.is_match(subject))
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Demandes qu'aucun juge ne tranche : une règle `ask` de l'utilisateur, ou
    /// une écriture dans la configuration git ou Veloce.
    pub fn needs_human(&self, tool: &str, access: &Access) -> bool {
        self.matches(tool, &self.subject(access), Action::Ask)
            || matches!(access, Access::Write(p) if is_config(p))
    }

    /// Ce à quoi les motifs des règles sont comparés.
    fn subject(&self, access: &Access) -> String {
        match access {
            Access::Read(p) | Access::Write(p) => p
                .strip_prefix(&self.workspace)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned(),
            Access::Shell(s)
            | Access::Network(s)
            | Access::Talk(s)
            | Access::Manage(s)
            | Access::Remember(s)
            | Access::Learn(s) => s.clone(),
        }
    }

    pub fn evaluate(&self, tool: &str, access: &Access) -> Decision {
        let subject = self.subject(access);
        // Refus d'abord : aucun profil ni règle ne les lève.
        if let Access::Read(p) | Access::Write(p) = access {
            if p.starts_with(&self.private) {
                return Decision::Deny("dossier privé de Veloce".into());
            }
            if is_secret(p) {
                return Decision::Deny("fichier susceptible de contenir un secret".into());
            }
        }
        if self.matches(tool, &subject, Action::Deny) {
            return Decision::Deny("règle `deny`".into());
        }
        if self.matches(tool, &subject, Action::Ask) {
            return Decision::Ask("règle `ask`".into());
        }
        // Une règle `allow` ne couvre pas une commande composée.
        let simple = !matches!(access, Access::Shell(c) if c.contains(SHELL_META));
        if simple && self.matches(tool, &subject, Action::Allow) {
            return Decision::Allow(Mode::Write);
        }
        if self.profile == Profile::Yolo {
            return Decision::Allow(Mode::Full);
        }

        let inside = |p: &Path| p.starts_with(&self.workspace);
        // Dans `$HOME` ou `/`, « dans le workspace » ne protège plus rien.
        let broad = std::env::var_os("HOME")
            .is_some_and(|home| Path::new(&home).starts_with(&self.workspace));
        match access {
            Access::Read(p) if inside(p) && !broad => Decision::Allow(Mode::ReadOnly),
            Access::Read(_) => Decision::Ask("lecture hors du projet".into()),
            Access::Write(p) if !inside(p) || broad => {
                Decision::Ask("écriture hors du projet".into())
            }
            Access::Write(p) if is_config(p) => {
                Decision::Ask("écriture dans la configuration git ou Veloce".into())
            }
            Access::Write(_) if self.profile >= Profile::Auto => Decision::Allow(Mode::Write),
            Access::Write(_) => Decision::Ask("profil strict".into()),
            Access::Shell(c)
                if self.profile >= Profile::Auto
                    && self.sandboxed
                    && !broad
                    && is_read_only(c, &self.workspace) =>
            {
                Decision::Allow(Mode::ReadOnly)
            }
            Access::Shell(_) if self.sandboxed => Decision::Ask("commande shell".into()),
            Access::Shell(_) => Decision::Ask("commande shell SANS sandbox".into()),
            Access::Network(_) => Decision::Ask("accès réseau".into()),
            Access::Talk(_) => Decision::Allow(Mode::ReadOnly),
            Access::Manage(_) if self.profile >= Profile::Auto => Decision::Allow(Mode::Write),
            Access::Manage(_) => Decision::Ask("profil strict".into()),
            Access::Remember(scope) if self.profile >= Profile::Auto && scope != "global" => {
                Decision::Allow(Mode::Write)
            }
            Access::Remember(_) => Decision::Ask("mémoire durable".into()),
            Access::Learn(_) if self.profile >= Profile::Auto => Decision::Allow(Mode::Write),
            Access::Learn(_) => Decision::Ask("profil strict".into()),
        }
    }
}
