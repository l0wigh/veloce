//! Built-in skills and tool documentation.

use std::path::PathBuf;
use std::sync::Arc;

use veloce_core::{Room, RoomSpec, Session, Skills, Store, Team};
use veloce_proto::{Command, Event};
use veloce_providers::{MockProvider, Request};

const NAMES: [&str; 4] = [
    "veloce-basics",
    "veloce-team",
    "veloce-memory",
    "veloce-docs",
];

fn team(test: &str, tools: &str) -> (Team, Arc<MockProvider>, PathBuf) {
    let root = std::env::temp_dir().join(format!("veloce-core-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(home.join("bots")).unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::write(home.join("config.toml"), "[providers.s]\nkind='mock'\n").unwrap();
    for name in ["a", "b"] {
        let spec = format!("name='{name}'\nprovider='s'\nmodel='m'\n{tools}");
        std::fs::write(home.join(format!("bots/{name}.toml")), spec).unwrap();
    }
    let mock = Arc::new(MockProvider::default());
    let shared = mock.clone();
    let folder = root.join("ws").canonicalize().unwrap();
    let mut team = Team::new(home.clone(), None, Some(folder));
    team.attachments = veloce_core::Attachments::new(home.join("cache"));
    team.providers = Arc::new(move |_, _| Ok(shared.clone()));
    team.open_store().unwrap();
    (team, mock, home)
}

async fn first_request(team: Team, mock: &MockProvider) -> Request {
    let mut handle = Session::from_team(team, "a").unwrap().spawn();
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: "hi".into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    while !handle.events.recv().await.unwrap().ends_turn() {}
    mock.requests().remove(0)
}

fn user_skill(home: &std::path::Path, name: &str, description: &str) {
    let dir = home.join("skills").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let text = format!("---\nname: {name}\ndescription: {description}\n---\ncontent of {name}\n");
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
}

#[tokio::test]
async fn a_bot_without_any_tool_still_gets_the_built_in_skills_only() {
    let (team, mock, home) = team("bare", "");
    user_skill(&home, "custom-skill", "Private");
    let request = first_request(team, &mock).await;
    for name in NAMES {
        assert!(request.system.contains(&format!("- {name}: ")), "{name}");
    }
    assert!(!request.system.contains("custom-skill"));
    let tools: Vec<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
    // `ask_user` changes nothing: the bot of a conversation always has it.
    // `cron` is offered to every bot, whether its file declares jobs or not.
    assert_eq!(tools, ["doc_read", "skill_load", "cron", "ask_user"]);
}

#[test]
fn built_in_skills_cannot_be_replaced_and_are_never_cut_from_the_index() {
    let (_, _, home) = team("reserved", "");
    user_skill(&home, "veloce-basics", "Fake");
    for i in 0..40 {
        user_skill(&home, &format!("a{i}"), &"x".repeat(120));
    }
    let skills = Skills {
        global: home.clone(),
        project: None,
    };
    let index = skills.index();
    for name in NAMES {
        assert!(index.contains(&format!("- {name}: ")), "{name}");
    }
    assert!(index.len() <= 2_000 && !index.contains("Fake"));
    assert!(
        skills
            .load("veloce-basics")
            .unwrap()
            .contains("Permissions")
    );

    let store = Store::open(&home.join("veloce.db")).unwrap();
    for name in ["veloce-basics", "Veloce-x"] {
        let refused = skills.write(&store, "a", name, "d", "body", true);
        assert!(refused.is_err(), "{name}");
    }
    assert!(skills.diff(&store, "veloce-team").is_err());
    assert!(skills.rollback(&store, "veloce-team", None).is_err());
}

/// A tool added without being documented makes the tests fail.
#[tokio::test]
async fn every_tool_is_documented() {
    let tools = "tools=['all']\ncan_create_bots=true\n";
    let (team, mock, _) = team("docs", tools);
    let spec = RoomSpec {
        bots: vec!["a".into(), "b".into()],
        mode: Default::default(),
        lead: None,
    };
    // The mock repeats what it reads: without a cap, the bots would answer each
    // other forever and each request kept in memory would be bigger than the last.
    let room = Room::new(team, spec).unwrap().max_turns(Some(1));
    let mut handle = room.spawn();
    let command = Command::SendMessage {
        attachments: Vec::new(),
        text: "go".into(),
        reasoning: None,
    };
    handle.commands.send(command).await.unwrap();
    while handle.events.recv().await.unwrap() != Event::Idle {}

    let skills: String = NAMES
        .iter()
        .map(|n| veloce_core::skills::load_core(n).unwrap())
        .collect();
    let docs = veloce_core::docs::reference();
    let mut names: Vec<String> = mock.requests()[0]
        .tools
        .iter()
        .map(|t| t.name.clone())
        .collect();
    assert!(names.len() >= 18, "{names:?}");
    names.push("recall".into());
    for name in names {
        // `read`, `write`…: between backticks, so as not to count prose.
        let cited = |text: &str| {
            [format!("`{name}`"), format!("`{name}(")]
                .iter()
                .any(|c| text.contains(c.as_str()))
        };
        assert!(cited(&skills), "{name} missing from the built-in skills");
        assert!(cited(&docs), "{name} missing from the bot documents");
    }
}

/// Without a folder: the bot reads the documents, and nothing else.
#[tokio::test]
async fn documents_are_readable_without_a_folder() {
    let (mut team, mock, home) = team("shared", "");
    team.folder = None;
    std::fs::create_dir_all(home.join("docs/notes")).unwrap();
    std::fs::write(home.join("docs/notes/a.md"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(home.join("docs/.env"), "KEY=1").unwrap();
    std::os::unix::fs::symlink(home.join("config.toml"), home.join("docs/link")).unwrap();
    let request = first_request(team, &mock).await;
    assert!(request.tools.iter().any(|t| t.name == "doc_read"));
    let reference = std::fs::read_to_string(home.join("docs/veloce.md")).unwrap();
    assert!(reference.contains("## The other documents"));
    let commands = std::fs::read_to_string(home.join("docs/veloce-cli.md")).unwrap();
    assert!(commands.contains("## Commands"));
}

/// The text of a built-in skill, without what the YAML header says.
fn header_description(text: &str) -> &str {
    let header = text.split("\n---").next().unwrap();
    header
        .lines()
        .find_map(|l| l.strip_prefix("description: "))
        .unwrap()
}

#[test]
fn every_reference_document_is_cited_by_the_docs_skill() {
    let skill = veloce_core::skills::load_core("veloce-docs").unwrap();
    for (name, _) in veloce_core::docs::REFERENCE {
        assert!(skill.contains(&format!("`{name}`")), "{name}");
    }
}

#[test]
fn built_in_skills_stay_short() {
    for name in NAMES {
        let text = veloce_core::skills::load_core(name).unwrap();
        let most = if name == "veloce-basics" {
            5_000
        } else {
            4_000
        };
        assert!(text.len() <= most, "{name}: {} bytes", text.len());
        let description = header_description(&text).chars().count();
        assert!(description <= 120, "{name}: {description} characters");
    }
}

#[test]
fn an_index_that_is_cut_says_how_many_skills_it_leaves_out() {
    let (_, _, home) = team("index", "");
    let skills = Skills {
        global: home.clone(),
        project: None,
    };
    user_skill(&home, "a0", "short");
    assert!(!skills.index().contains("not listed"));
    for i in 1..40 {
        user_skill(&home, &format!("a{i}"), &"x".repeat(100));
    }
    let index = skills.index();
    assert!(index.len() <= 2_000, "{}", index.len());
    let listed = index
        .lines()
        .filter(|l| l.contains(": x") || l.contains(": short"))
        .count();
    let last = index.lines().last().unwrap();
    assert_eq!(
        last,
        format!(
            "- ({} more skills not listed: `skill_load` reads them by name)",
            40 - listed
        )
    );
}

#[tokio::test]
async fn the_prompt_names_the_default_folder_as_such() {
    let (team, mock, _) = team("folder-own", "tools=['read']\n");
    let system = first_request(team, &mock).await.system;
    assert!(system.contains("\nProject folder: "), "{system}");

    let (mut team, mock, home) = team_with_default_folder("folder-default");
    team.folder = None;
    let system = first_request(team, &mock).await.system;
    let wanted = home.parent().unwrap().join("default");
    assert!(
        system.contains(&format!(
            "\nDefault folder: {}",
            wanted.canonicalize().unwrap().display()
        )),
        "{system}"
    );
    assert!(!system.contains("Project folder"), "{system}");
}

/// As `team`, with a default folder that is not in the home of who runs it.
fn team_with_default_folder(test: &str) -> (Team, Arc<MockProvider>, PathBuf) {
    let (team, mock, home) = team(test, "tools=['read']\n");
    let wanted = home.parent().unwrap().join("default");
    let config = format!(
        "default_folder='{}'\n[providers.s]\nkind='mock'\n",
        wanted.display()
    );
    std::fs::write(home.join("config.toml"), config).unwrap();
    (team, mock, home)
}

#[tokio::test]
async fn a_call_not_waited_for_says_when_its_answer_comes() {
    let (team, mock, _) = team("later", "tools=['ask','subagent']\n");
    let request = first_request(team, &mock).await;
    let said = "the answer comes later, in this turn or at the start of your next one.";
    for name in ["ask", "subagent"] {
        let tool = request.tools.iter().find(|t| t.name == name).unwrap();
        let description = tool.description.split_whitespace().collect::<Vec<_>>();
        assert!(description.join(" ").contains(said), "{}", tool.description);
    }
}
