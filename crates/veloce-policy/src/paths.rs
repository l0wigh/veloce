use std::path::{Component, Path, PathBuf};

/// Chemin absolu réel : les liens symboliques sont suivis avant toute décision.
pub fn resolve(workspace: &Path, raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("chemin vide".into());
    }
    let mut path = workspace.to_path_buf();
    for component in Path::new(raw).components() {
        match component {
            Component::CurDir => continue,
            Component::ParentDir => {
                path.pop();
            }
            other => path.push(other),
        }
        if path.symlink_metadata().is_ok() {
            path = path.canonicalize().map_err(|e| format!("{raw} : {e}"))?;
        }
    }
    Ok(path)
}

/// Fichiers qu'aucun outil ne doit lire ni écrire.
pub fn is_secret(path: &Path) -> bool {
    path.components().any(|c| {
        let name = c.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(
            name.as_str(),
            ".ssh" | ".gnupg" | ".aws" | ".netrc" | ".npmrc" | ".git-credentials" | "auth.json"
        ) || name == ".env"
            || (name.starts_with(".env.") && !name.ends_with(".example"))
            || name.starts_with("id_rsa")
            || name.starts_with("id_ed25519")
            || name.starts_with("credentials")
            || name.ends_with(".pem")
            || name.ends_with(".key")
    })
}
