//! `[mcp.<name>]` in `config.toml` and `mcp` in a bot file.

use std::path::PathBuf;

use veloce_core::{Config, ConfigError};

fn home(test: &str, config: &str, bots: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-mcpcfg-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bots")).unwrap();
    std::fs::write(dir.join("config.toml"), config).unwrap();
    for (name, extra) in bots {
        let spec = format!("name='{name}'\nprovider='mock'\nmodel='m'\n{extra}");
        std::fs::write(dir.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    dir
}

/// Why a config is refused, or `None` if it loads.
fn refused(test: &str, mcp: &str) -> Option<String> {
    let dir = home(test, mcp, &[]);
    Config::load(&dir, None).err().map(|e| e.to_string())
}

const FULL: &str = r#"
[mcp.github]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
env_from = ["GITHUB_TOKEN"]
env = { LOG_LEVEL = "warn" }
cwd = "global"
timeout_s = 600
max_output = 100000
allow_tools = ["get_*"]
deny_tools = ["delete_*"]

[mcp.docs]
url = "https://mcp.example.com/mcp"
bearer_env = "DOCS_TOKEN"

[mcp.notion]
url = "https://mcp.notion.com/mcp"
auth = "oauth"
client_id = "abc"
client_secret_env = "NOTION_MCP_SECRET"
scopes = ["read", "write"]

[mcp.plain]
url = "http://localhost:8080/mcp"
"#;

#[test]
fn a_valid_declaration_is_read() {
    let config = Config::load(&home("valid", FULL, &[]), None).unwrap();
    assert_eq!(config.mcp.len(), 4);
    let github = &config.mcp["github"];
    assert_eq!(github.command.as_deref(), Some("npx"));
    assert_eq!(github.args.len(), 2);
    assert_eq!(github.env["LOG_LEVEL"], "warn");
    assert_eq!(github.timeout_s(), 600);
    assert_eq!(github.max_output(), 100_000);
    assert_eq!(github.deny_tools, ["delete_*"]);
    // Defaults.
    assert_eq!(config.mcp["docs"].timeout_s(), 120);
    assert_eq!(config.mcp["docs"].max_output(), 16_000);
    assert_eq!(config.mcp["notion"].scopes, ["read", "write"]);
}

#[test]
fn an_invalid_declaration_is_refused() {
    let cases = [
        ("both", "[mcp.a]\ncommand='x'\nurl='https://h/mcp'\n"),
        ("neither", "[mcp.a]\nargs=['x']\n"),
        ("empty-command", "[mcp.a]\ncommand=' '\n"),
        (
            "bearer-oauth",
            "[mcp.a]\nurl='https://h'\nbearer_env='T'\nauth='oauth'\n",
        ),
        ("auth-kind", "[mcp.a]\nurl='https://h'\nauth='basic'\n"),
        ("unknown-field", "[mcp.a]\ncommand='x'\ncolour='red'\n"),
        ("upper-name", "[mcp.Git]\ncommand='x'\n"),
        ("underscore-name", "[mcp.my_git]\ncommand='x'\n"),
        (
            "long-name",
            "[mcp.abcdefghijklmnopqrstuvwxy]\ncommand='x'\n",
        ),
        ("timeout-zero", "[mcp.a]\ncommand='x'\ntimeout_s=0\n"),
        ("timeout-high", "[mcp.a]\ncommand='x'\ntimeout_s=601\n"),
        ("output-high", "[mcp.a]\ncommand='x'\nmax_output=100001\n"),
        ("output-negative", "[mcp.a]\ncommand='x'\nmax_output=-1\n"),
        (
            "stdio-with-bearer",
            "[mcp.a]\ncommand='x'\nbearer_env='T'\n",
        ),
        ("http-with-args", "[mcp.a]\nurl='https://h'\nargs=['x']\n"),
        ("http-with-env", "[mcp.a]\nurl='https://h'\nenv={A='b'}\n"),
        (
            "client-without-oauth",
            "[mcp.a]\nurl='https://h'\nclient_id='c'\n",
        ),
        ("scheme", "[mcp.a]\nurl='ftp://h'\n"),
        ("space-in-url", "[mcp.a]\nurl='https://h/a b'\n"),
        ("variable-name", "[mcp.a]\ncommand='x'\nenv_from=['a b']\n"),
        (
            "secret-as-name",
            "[mcp.a]\nurl='https://h'\nbearer_env='sk-123;x'\n",
        ),
    ];
    for (test, text) in cases {
        let why = refused(test, text);
        assert!(why.is_some(), "{test} was accepted");
    }
}

#[test]
fn the_reason_names_the_server_and_the_field() {
    let why = refused("reason", "[mcp.a]\nurl='https://h'\nargs=['x']\n").unwrap();
    assert!(why.contains("[mcp.a]") && why.contains("args"), "{why}");
}

#[test]
fn a_name_of_24_characters_is_the_longest() {
    let name = "a".repeat(24);
    assert!(refused("name24", &format!("[mcp.{name}]\ncommand='x'\n")).is_none());
}

#[test]
fn a_bot_names_its_servers() {
    let dir = home("bot", FULL, &[("a", "mcp=['github','docs']\n"), ("b", "")]);
    let config = Config::load(&dir, None).unwrap();
    assert_eq!(config.bot("a").unwrap().mcp, ["github", "docs"]);
    assert!(config.bot("b").unwrap().mcp.is_empty());
}

#[test]
fn a_bot_citing_a_deleted_server_can_still_be_read_but_not_edited() {
    let dir = home(
        "unknown",
        FULL,
        &[("a", "mcp=['github','nope']\n"), ("b", "")],
    );
    let config = Config::load(&dir, None).unwrap();
    let bot = config.bot("a").unwrap();
    assert_eq!(bot.mcp, ["github", "nope"]);
    let error = config.check_mcp(bot).unwrap_err();
    assert!(
        matches!(&error, ConfigError::UnknownMcp { bot, server } if bot == "a" && server == "nope")
    );
    let text = error.to_string();
    assert!(text.contains("nope") && text.contains("a"), "{text}");
    assert!(matches!(
        config.update_bot(&bot.clone(), None),
        Err(ConfigError::UnknownMcp { .. })
    ));
}

#[test]
fn a_bot_cannot_be_written_with_an_unknown_server() {
    let dir = home("write", FULL, &[("a", "mcp=['github']\n")]);
    let config = Config::load(&dir, None).unwrap();
    let mut bot = config.bot("a").unwrap().clone();
    bot.mcp = vec!["nope".into()];
    assert!(matches!(
        config.update_bot(&bot, None),
        Err(ConfigError::UnknownMcp { .. })
    ));
    bot.name = "c".into();
    assert!(matches!(
        config.create_bot(&dir, &bot, ""),
        Err(ConfigError::UnknownMcp { .. })
    ));
    assert!(!dir.join("bots/c.toml").exists());
    bot.mcp = vec!["docs".into()];
    config
        .update_bot(
            &{
                let mut b = bot.clone();
                b.name = "a".into();
                b
            },
            None,
        )
        .unwrap();
    let again = Config::load(&dir, None).unwrap();
    assert_eq!(again.bot("a").unwrap().mcp, ["docs"]);
}

#[test]
fn a_config_without_mcp_is_unchanged() {
    let dir = home(
        "none",
        "[providers.s]\nkind='mock'\n",
        &[("a", "tools=['read']\n")],
    );
    let config = Config::load(&dir, None).unwrap();
    assert!(config.mcp.is_empty());
    let bot = config.bot("a").unwrap();
    assert!(bot.mcp.is_empty());
    // A bot without servers is written as before: no `mcp` line.
    let text = veloce_core::config::bot_text(bot).unwrap();
    assert!(!text.contains("mcp"), "{text}");
}

#[test]
fn a_bot_file_with_servers_round_trips() {
    let dir = home("round", FULL, &[("a", "mcp=['docs']\n")]);
    let config = Config::load(&dir, None).unwrap();
    let text = veloce_core::config::bot_text(config.bot("a").unwrap()).unwrap();
    assert!(text.contains("mcp = [\"docs\"]"), "{text}");
}

/// The TOML of the documents that declares MCP servers loads as written.
#[test]
fn the_toml_examples_of_the_documents_load() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/llm");
    let mut seen = 0;
    for name in ["veloce-mcp.md", "veloce-config.md"] {
        let text = std::fs::read_to_string(docs.join(name)).unwrap();
        for block in text.split("```toml\n").skip(1) {
            let block = block.split("```").next().unwrap();
            if !block.lines().any(|l| l.starts_with("[mcp.")) {
                continue;
            }
            seen += 1;
            let path = std::path::Path::new("config.toml");
            veloce_core::config::check_global_text(path, block)
                .unwrap_or_else(|e| panic!("{name}: {e}\n{block}"));
        }
    }
    // Three in the MCP page, one in the configuration page.
    assert!(seen >= 4, "{seen} examples found");
}
