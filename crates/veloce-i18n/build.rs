//! Lists every `locales/<lang>/*.toml`, so adding a file needs no code change.

use std::fmt::Write;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("locales");
    println!("cargo::rerun-if-changed=locales");
    let mut files = Vec::new();
    for lang in std::fs::read_dir(&root).unwrap().flatten() {
        let Ok(entries) = std::fs::read_dir(lang.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "toml") {
                println!("cargo::rerun-if-changed={}", path.display());
                files.push((lang.file_name().to_string_lossy().into_owned(), path));
            }
        }
    }
    files.sort();
    let mut code = String::from("pub(crate) const EMBEDDED: &[(&str, &str, &str)] = &[\n");
    for (lang, path) in files {
        let name = path.file_name().unwrap().to_string_lossy();
        writeln!(code, "    ({lang:?}, {name:?}, include_str!({path:?})),").unwrap();
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("embedded.rs"), code).unwrap();
}
