//! `config.toml` with a field Veloce does not know: loaded, and a warning.

use std::path::PathBuf;

use veloce_core::Config;

fn load(test: &str, text: &str) -> Result<Config, String> {
    let dir = std::env::temp_dir().join(format!("veloce-tolerant-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), text).unwrap();
    let config = Config::load(&PathBuf::from(&dir), None).map_err(|e| e.to_string());
    let _ = std::fs::remove_dir_all(&dir);
    config
}

#[test]
fn a_valid_config_has_no_warning() {
    let text = "lang='en'\n[web]\npublic_url='https://a.b'\n[shell]\nmax_timeout=60\n\
        [providers.p]\nkind='openai'\n[mcp.a]\ncommand='x'\n";
    let config = load("valid", text).unwrap();
    assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    assert!(load("none", "").unwrap().warnings.is_empty());
}

#[test]
fn an_unknown_field_at_the_root_is_ignored_and_named() {
    let config = load("root", "foo = 1\nlang = 'fr'\n").unwrap();
    assert_eq!(config.lang.as_deref(), Some("fr"));
    assert_eq!(config.warnings.len(), 1);
    assert!(config.warnings[0].contains("foo"), "{:?}", config.warnings);
}

#[test]
fn an_unknown_field_in_a_section_names_the_field_and_the_section() {
    let text = "[web]\npublic_url='https://a.b'\nfoo = true\n\
        [providers.p]\nkind='openai'\ncolour='red'\n\
        [mcp.a]\ncommand='x'\nbar=1\n";
    let config = load("section", text).unwrap();
    assert_eq!(config.web.public_url.as_deref(), Some("https://a.b"));
    assert!(config.providers.contains_key("p"));
    assert!(config.mcp.contains_key("a"));
    let all = config.warnings.join("\n");
    assert_eq!(config.warnings.len(), 3, "{all}");
    for (field, section) in [
        ("foo", "[web]"),
        ("colour", "[providers.p]"),
        ("bar", "[mcp.a]"),
    ] {
        let line = config
            .warnings
            .iter()
            .find(|w| w.contains(field))
            .unwrap_or_else(|| panic!("{field} not named: {all}"));
        assert!(line.contains(section), "{line}");
    }
}

#[test]
fn a_wrong_type_is_still_an_error() {
    assert!(load("type", "lang = 3\n").is_err());
    assert!(load("type-section", "[web]\npublic_url = 3\nfoo = 1\n").is_err());
    assert!(load("syntax", "lang = \n").is_err());
}

#[test]
fn an_invalid_server_is_still_refused_next_to_an_unknown_field() {
    assert!(load("mcp", "[mcp.a]\ncolour='red'\n").is_err());
}
