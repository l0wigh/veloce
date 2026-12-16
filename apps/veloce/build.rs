//! Chooses the web interface to embed: `apps/ui/dist` once built, otherwise a
//! placeholder page, so that the binary builds without bun.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

const PLACEHOLDER: &str = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>veloce</title>\n\
<h1>veloce</h1>\n<p>The web interface is not part of this build.</p>\n\
<p>Build it with <code>bun install &amp;&amp; bun run build</code> in <code>apps/ui</code>, \
then build veloce again.</p>\n</html>\n";

/// `include_dir!` does not track the files: their names, sizes and dates go into
/// the environment of the crate, so that a new interface recompiles it.
fn stamp(folder: &Path, hasher: &mut DefaultHasher) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    for path in paths {
        path.hash(hasher);
        if path.is_dir() {
            stamp(&path, hasher);
        } else if let Ok(meta) = path.metadata() {
            meta.len().hash(hasher);
            meta.modified().ok().hash(hasher);
        }
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let ui = manifest.join("../ui");
    let dist = ui.join("dist");
    println!("cargo::rerun-if-changed=build.rs");
    let embedded = if dist.join("index.html").is_file() {
        println!("cargo::rerun-if-changed={}", dist.display());
        dist
    } else {
        // Watching a missing folder would rebuild every time.
        if ui.is_dir() {
            println!("cargo::rerun-if-changed={}", ui.display());
        }
        let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo"));
        let folder = out.join("ui-placeholder");
        let page = folder.join("index.html");
        if std::fs::read_to_string(&page).ok().as_deref() != Some(PLACEHOLDER) {
            std::fs::create_dir_all(&folder).expect("cannot write in OUT_DIR");
            std::fs::write(&page, PLACEHOLDER).expect("cannot write in OUT_DIR");
        }
        folder
    };
    let mut hasher = DefaultHasher::new();
    stamp(&embedded, &mut hasher);
    println!("cargo::rustc-env=VELOCE_UI_DIR={}", embedded.display());
    println!("cargo::rustc-env=VELOCE_UI_STAMP={:x}", hasher.finish());
}
