//! The `mistral-vibe` provider against a fake `vibe-acp` (`tests/support`). Nothing here ever reaches Mistral.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Once;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Effort, Message, Reasoning, Role, ToolCall, Usage};
use veloce_providers::{
    Chunk, MistralVibe, Provider, ProviderError, Request, TOOL_WAIT, ToolDef, VibeError,
};

static SECRETS: Once = Once::new();

struct Fake(PathBuf);

impl Fake {
    fn new(name: &str, prompts: Value) -> Self {
        // What the provider must keep out of the program.
        SECRETS.call_once(|| {
            // SAFETY: set once, before any test spawns a program.
            unsafe {
                std::env::set_var("MISTRAL_API_KEY", "secret-key");
                std::env::set_var("VIBE_AUTH_MECHANISM", "api_key");
            }
        });
        let dir = std::env::temp_dir().join(format!("veloce-vibe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let example = env!("CARGO_BIN_EXE_fake-vibe-acp");
        std::os::unix::fs::symlink(example, dir.join("vibe-acp")).unwrap();
        std::fs::write(
            dir.join("scenario.json"),
            json!({"prompts": prompts}).to_string(),
        )
        .unwrap();
        // Sign-in files that must stay as they are.
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::write(dir.join("home/oidc_tokens.json"), "tokens").unwrap();
        std::fs::write(dir.join("home/auth_mechanism.json"), "oidc").unwrap();
        Self(dir)
    }

    fn provider(&self) -> MistralVibe {
        let program = self.0.join("vibe-acp");
        MistralVibe::new(program.to_str().unwrap(), self.0.join("work"))
            .with_home(self.0.join("home"))
            .with_bridge(program)
    }

    fn lines(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.0.join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Everything the program received.
    fn received(&self) -> Vec<Value> {
        let lines = self.lines("received.jsonl");
        lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn methods(&self) -> Vec<String> {
        self.received()
            .iter()
            .filter_map(|m| m["method"].as_str().map(str::to_owned))
            .collect()
    }

    /// The `prompt` blocks of the requests `session/prompt`.
    fn prompts(&self) -> Vec<Vec<Value>> {
        self.received()
            .iter()
            .filter(|m| m["method"] == "session/prompt")
            .map(|m| m["params"]["prompt"].as_array().unwrap().clone())
            .collect()
    }

    /// The answers the program got to its permission requests.
    fn permissions(&self) -> Vec<Value> {
        let lines = self.lines("permissions.jsonl");
        lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn starts(&self) -> usize {
        self.lines("starts").len()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_tool() -> ToolDef {
    ToolDef {
        name: "read".into(),
        description: "Reads a file".into(),
        schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    }
}

fn request(messages: Vec<Message>) -> Request {
    Request {
        model: "mistral-5-0-flash".into(),
        system: "sys".into(),
        messages,
        max_tokens: None,
        tools: Vec::new(),
        session: Some("conv".into()),
        reasoning: None,
    }
}

fn user(text: &str) -> Message {
    Message::text(Role::User, text)
}

fn assistant(text: &str) -> Message {
    Message::text(Role::Assistant, text)
}

async fn run(provider: &MistralVibe, request: Request) -> Vec<Result<Chunk, ProviderError>> {
    provider.stream(request).collect().await
}

async fn ok(provider: &MistralVibe, request: Request) -> Vec<Chunk> {
    run(provider, request)
        .await
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn text_of(chunks: &[Chunk]) -> String {
    chunks
        .iter()
        .filter_map(|c| match c {
            Chunk::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn texts(blocks: &[Value]) -> Vec<&str> {
    blocks.iter().filter_map(|b| b["text"].as_str()).collect()
}

#[tokio::test]
async fn text_with_reasoning_and_usage_through_the_whole_setup() {
    let fake = Fake::new(
        "text",
        json!([[{"thought": "hm"}, {"text": "Hel"}, {"text": "lo"}, {"usage": [100, 7, 40]}]]),
    );
    let mut asked = request(vec![user("hi")]);
    asked.reasoning = Some(Effort::Max);
    // Kept: dropping the provider would stop the program and remove its folder.
    let provider = fake.provider();
    let chunks = ok(&provider, asked).await;
    assert_eq!(
        chunks,
        [
            Chunk::ReasoningDelta("hm".into()),
            Chunk::Reasoning(Reasoning {
                text: "hm".into(),
                ..Reasoning::default()
            }),
            Chunk::Text("Hel".into()),
            Chunk::Text("lo".into()),
            Chunk::Done {
                usage: Usage {
                    input_tokens: 100,
                    output_tokens: 7,
                    cache_read_tokens: 40,
                    cache_write_tokens: 0,
                },
                stop_reason: Some("end_turn".into()),
            },
        ]
    );
    // The order of the setup, then the prompt.
    assert_eq!(
        fake.methods(),
        [
            "initialize",
            "session/new",
            "session/set_mode",
            "session/set_config_option",
            "session/set_config_option",
            "session/prompt"
        ]
    );
    let received = fake.received();
    assert_eq!(received[0]["params"]["protocolVersion"], 1);
    assert_eq!(received[0]["params"]["clientInfo"]["name"], "veloce");
    assert_eq!(
        received[0]["params"]["clientCapabilities"]["terminal"],
        false
    );
    assert_eq!(received[1]["params"]["mcpServers"], json!([]));
    assert_eq!(received[2]["params"]["modeId"], "ask");
    assert_eq!(received[3]["params"]["configId"], "model");
    assert_eq!(received[3]["params"]["value"], "mistral-5-0-flash");
    assert_eq!(received[4]["params"]["configId"], "thinking");
    assert_eq!(received[4]["params"]["value"], "max");
    assert_eq!(received[5]["params"]["sessionId"], "fake-session");
    // The system prompt comes first, then the message.
    let prompt = &fake.prompts()[0];
    assert_eq!(
        texts(prompt),
        ["<veloce_:system>\nsys\n</veloce_:system>", "hi"]
    );

    // Neither key reached the program, and its home is the given one.
    let env = fake.lines("env");
    assert!(
        !env.iter().any(|l| l.starts_with("MISTRAL_API_KEY=")),
        "{env:?}"
    );
    assert!(!env.iter().any(|l| l.starts_with("VIBE_AUTH_MECHANISM=")));
    let home = fake.0.join("home");
    assert!(env.contains(&format!("VIBE_HOME={}", home.display())));
    // Its settings, written for it; the sign-in is left alone.
    let config = home.join("config.toml");
    let written = std::fs::read_to_string(&config).unwrap();
    assert!(
        written.starts_with(
            "enable_update_checks = false\nenable_telemetry = false\n\
             enabled_tools = [\"veloce_*\"]\n\n[session_logging]\ngenerate_titles = false\n\n\
             [[mcp_servers]]\n"
        ),
        "{written}"
    );
    assert_eq!(
        std::fs::metadata(&config).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::read_to_string(home.join("oidc_tokens.json")).unwrap(),
        "tokens"
    );
    assert_eq!(
        std::fs::read_to_string(home.join("auth_mechanism.json")).unwrap(),
        "oidc"
    );
    // A private empty folder of its own.
    let cwd = PathBuf::from(&fake.lines("cwd")[0]);
    assert!(cwd.starts_with(fake.0.join("work")), "{}", cwd.display());
    assert_eq!(
        std::fs::metadata(&cwd).unwrap().permissions().mode() & 0o777,
        0o700
    );
    // A bridge program that moved is written again.
    assert!(written.contains(fake.0.join("vibe-acp").to_str().unwrap()));
    let mut alone = request(vec![user("again")]);
    alone.session = None;
    let moved = fake.provider().with_bridge("/moved/veloce".into());
    ok(&moved, alone).await;
    let rewritten = std::fs::read_to_string(&config).unwrap();
    assert!(
        rewritten.contains("command = \"/moved/veloce\""),
        "{rewritten}"
    );
}

#[tokio::test]
async fn a_tool_call_goes_through_the_bridge_and_its_result_back() {
    let fake = Fake::new(
        "tool",
        json!([[
            {"internal": "search_tool_functions"},
            {"text": "Let me read."},
            {"tool": "mcp_veloce.read", "args": {"path": "a.txt"}},
            {"echo": "It says: "},
        ]]),
    );
    let provider = fake.provider();
    let mut asked = request(vec![user("read a.txt")]);
    asked.tools = vec![read_tool()];
    let chunks = ok(&provider, asked.clone()).await;
    let call = ToolCall {
        // The id of the call announced by Vibe.
        id: "effect-2".into(),
        name: "read".into(),
        arguments: json!({"path": "a.txt"}),
    };
    assert_eq!(
        chunks,
        [
            Chunk::Text("Let me read.".into()),
            Chunk::ToolCall(call.clone()),
            Chunk::Done {
                usage: Usage::default(),
                stop_reason: Some("tool_use".into()),
            },
        ]
    );
    // Ours is allowed, once.
    assert_eq!(
        fake.permissions(),
        [json!({"option": "allow_once", "tool": "mcp_veloce.read"})]
    );
    // None given in `session/new`: the tools server is in the config of the
    // home, with a timeout that outlasts the wait for our results, and a
    // socket named relatively, in the folder of the program.
    assert_eq!(fake.received()[1]["params"]["mcpServers"], json!([]));
    let server: Value =
        serde_json::from_str(&std::fs::read_to_string(fake.0.join("server.json")).unwrap())
            .unwrap();
    assert_eq!(server["name"], "veloce");
    assert_eq!(server["transport"], "stdio");
    assert_eq!(server["command"], fake.0.join("vibe-acp").to_str().unwrap());
    // `--tools` gives each tool set its own entry in Vibe's tools cache.
    let args = server["args"].as_array().unwrap();
    assert_eq!(
        args[..4],
        [
            json!("mcp-bridge"),
            json!("--socket"),
            json!("mcp.sock"),
            json!("--tools")
        ]
    );
    assert_eq!(args[4].as_str().unwrap().len(), 16);
    // The model is told the real names of its tools.
    assert!(
        fake.received()
            .iter()
            .any(|m| m.to_string().contains("Your only tools are: veloce_read"))
    );
    assert!(server["tool_timeout_sec"].as_u64().unwrap() >= TOOL_WAIT.as_secs() + 60);
    assert!(server["startup_timeout_sec"].as_u64().unwrap() >= 30);
    let config = std::fs::read_to_string(fake.0.join("home/config.toml")).unwrap();
    assert!(
        config.contains("enabled_tools = [\"veloce_*\"]"),
        "{config}"
    );
    // The program ran in its own folder, where the socket was.
    let cwd = std::fs::read_to_string(fake.0.join("cwd")).unwrap();
    assert!(
        cwd.starts_with(fake.0.join("work").to_str().unwrap()),
        "{cwd}"
    );

    // The next request brings the result, which Vibe gets: no new prompt.
    let mut next = asked.clone();
    next.messages = vec![
        user("read a.txt"),
        Message {
            role: Role::Assistant,
            content: vec![
                ContentPart::Text {
                    text: "Let me read.".into(),
                },
                ContentPart::ToolCall(call.clone()),
            ],
        },
        Message {
            role: Role::Tool,
            content: vec![ContentPart::ToolResult {
                call_id: call.id.clone(),
                content: "hello file".into(),
                is_error: false,
            }],
        },
    ];
    let chunks = ok(&provider, next).await;
    assert_eq!(text_of(&chunks), "It says: hello file");
    assert!(matches!(
        chunks.last(),
        Some(Chunk::Done { stop_reason: Some(s), .. }) if s == "end_turn"
    ));
    assert_eq!(fake.starts(), 1);
    assert_eq!(fake.prompts().len(), 1);
}

#[tokio::test]
async fn a_second_turn_reuses_the_session_and_sends_only_what_is_new() {
    let fake = Fake::new("reuse", json!([[{"text": "one"}], [{"text": "two"}]]));
    let provider = fake.provider();
    ok(&provider, request(vec![user("q1")])).await;
    let chunks = ok(
        &provider,
        request(vec![user("q1"), assistant("one"), user("q2")]),
    )
    .await;
    assert_eq!(text_of(&chunks), "two");
    // One program, one session, two prompts.
    let methods = fake.methods();
    assert_eq!(methods.iter().filter(|m| *m == "initialize").count(), 1);
    assert_eq!(methods.iter().filter(|m| *m == "session/new").count(), 1);
    assert_eq!(fake.starts(), 1);
    let prompts = fake.prompts();
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[1], [json!({"type": "text", "text": "q2"})]);
    // Without a conversation, nothing is kept: one shot.
    let mut alone = request(vec![user("q3")]);
    alone.session = None;
    let fake = Fake::new("oneshot", json!([[{"text": "a"}], [{"text": "b"}]]));
    let provider = fake.provider();
    ok(&provider, alone.clone()).await;
    ok(&provider, alone).await;
    assert_eq!(fake.starts(), 2);
}

/// Said alone to a program that is kept: nothing else tells the model.
#[tokio::test]
async fn the_line_of_a_goal_reaches_a_session_that_is_reused() {
    let fake = Fake::new("nudge", json!([[{"text": "one"}], [{"text": "two"}]]));
    let provider = fake.provider();
    ok(&provider, request(vec![user("q1")])).await;
    let nudge = Message {
        role: Role::User,
        content: vec![ContentPart::GoalNudge(veloce_proto::Nudge {
            turn: 2,
            max_turns: 20,
            spent_microusd: None,
            cap_microusd: None,
            elapsed_minutes: None,
            max_minutes: None,
            reason: None,
            text: "Keep working toward the goal".into(),
        })],
    };
    ok(
        &provider,
        request(vec![user("q1"), assistant("one"), nudge]),
    )
    .await;
    assert_eq!(fake.starts(), 1);
    assert_eq!(
        fake.prompts()[1],
        [json!({"type": "text", "text": "Keep working toward the goal"})]
    );
}

/// The end of the program is then read twice.
#[tokio::test]
async fn a_program_that_dies_while_it_is_set_up_is_an_error() {
    let fake = Fake::new("dies-setup", json!([]));
    std::fs::write(fake.0.join("dies-on-thinking"), "").unwrap();
    let provider = fake.provider();
    let last = run(&provider, request(vec![user("q1")])).await.pop();
    assert!(
        matches!(
            last,
            Some(Err(ProviderError::Vibe(VibeError::Exited { .. })))
        ),
        "{last:?}"
    );
}

#[tokio::test]
async fn another_history_setup_or_a_dead_program_starts_a_new_session_with_everything() {
    type Change = Box<dyn Fn(&mut Request)>;
    let changed: [(&str, Change); 4] = [
        ("history", Box::new(|r| r.messages[0] = user("q1 changed"))),
        ("system", Box::new(|r| r.system = "other".into())),
        ("model", Box::new(|r| r.model = "mistral-large-4-0".into())),
        ("tools", Box::new(|r| r.tools = vec![read_tool()])),
    ];
    for (name, change) in changed {
        let fake = Fake::new(name, json!([[{"text": "one"}], [{"text": "two"}]]));
        let provider = fake.provider();
        ok(&provider, request(vec![user("q1")])).await;
        let mut second = request(vec![user("q1"), assistant("one"), user("q2")]);
        change(&mut second);
        let chunks = ok(&provider, second).await;
        assert_eq!(text_of(&chunks), "two", "{name}");
        assert_eq!(fake.starts(), 2, "{name}");
        let prompts = fake.prompts();
        let all = texts(&prompts[1]).join("\n");
        assert!(all.starts_with("<veloce_:system>"), "{name}: {all}");
        assert!(
            all.contains("The conversation so far follows"),
            "{name}: {all}"
        );
        assert!(
            all.contains("<veloce:assistant>\none\n</veloce:assistant>"),
            "{name}"
        );
        assert!(all.contains("<veloce:user>\nq2\n</veloce:user>"), "{name}");
    }

    // The program is gone between the two.
    let fake = Fake::new(
        "dead",
        json!([[{"text": "one"}, {"exit": true}], [{"text": "two"}]]),
    );
    let provider = fake.provider();
    ok(&provider, request(vec![user("q1")])).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let chunks = ok(
        &provider,
        request(vec![user("q1"), assistant("one"), user("q2")]),
    )
    .await;
    assert_eq!(text_of(&chunks), "two");
    assert_eq!(fake.starts(), 2);
    let prompts = fake.prompts();
    assert!(
        texts(&prompts[1])
            .join("\n")
            .contains("<veloce:user>\nq1\n</veloce:user>")
    );
}

#[tokio::test]
async fn too_many_programs_or_too_long_a_wait_stop_the_oldest() {
    let scenes: Vec<Value> = (0..7).map(|i| json!([{"text": format!("r{i}")}])).collect();
    let fake = Fake::new("many", json!(scenes));
    let provider = fake.provider();
    for i in 0..5 {
        let mut asked = request(vec![user("q")]);
        asked.session = Some(format!("conv-{i}"));
        ok(&provider, asked).await;
    }
    assert_eq!(fake.starts(), 5);
    // The first conversation lost its program: it starts again.
    let mut again = request(vec![user("q"), assistant("r0"), user("more")]);
    again.session = Some("conv-0".into());
    ok(&provider, again).await;
    assert_eq!(fake.starts(), 6);
    // The last one still has its own.
    let mut last = request(vec![user("q"), assistant("r4"), user("more")]);
    last.session = Some("conv-4".into());
    ok(&provider, last).await;
    assert_eq!(fake.starts(), 6);

    let fake = Fake::new("idle", json!([[{"text": "one"}], [{"text": "two"}]]));
    let provider = fake.provider().with_keep(Duration::from_millis(100));
    ok(&provider, request(vec![user("q1")])).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    ok(
        &provider,
        request(vec![user("q1"), assistant("one"), user("q2")]),
    )
    .await;
    assert_eq!(fake.starts(), 2);
}

#[tokio::test]
async fn a_tool_of_vibe_itself_is_refused() {
    let fake = Fake::new(
        "bash",
        json!([[{"tool": "bash", "args": {"command": "ls"}}, {"echo": "result: "}]]),
    );
    let mut asked = request(vec![user("list")]);
    asked.tools = vec![read_tool()];
    let chunks = ok(&fake.provider(), asked).await;
    assert_eq!(
        fake.permissions(),
        [json!({"option": "reject_once", "tool": "bash"})]
    );
    // Nothing of it reaches the bot.
    assert!(!chunks.iter().any(|c| matches!(c, Chunk::ToolCall(_))));
    assert!(text_of(&chunks).starts_with("result: Tool execution denied"));
    assert!(matches!(
        chunks.last(),
        Some(Chunk::Done { stop_reason: Some(s), .. }) if s == "end_turn"
    ));
}

#[tokio::test]
async fn a_refused_sign_in_and_a_used_up_allowance_are_told_apart_and_not_tried_again() {
    let fake = Fake::new(
        "401",
        json!([[{"error": {"code": -32000, "message": "HTTP 401 Unauthorized"}}]]),
    );
    let mut chunks = run(&fake.provider(), request(vec![user("hi")])).await;
    match chunks.pop() {
        Some(Err(ProviderError::Vibe(VibeError::NotSignedIn(detail)))) => {
            assert!(detail.contains("401"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
    let shown = VibeError::NotSignedIn("x".into()).to_string();
    assert!(shown.contains("veloce login mistral-vibe"), "{shown}");

    for message in [
        "402 Payment Required",
        "usage limit reached",
        "Quota exceeded",
    ] {
        let fake = Fake::new(
            "limit",
            json!([
                [{"error": {"code": -32000, "message": message}}],
                [{"text": "must not be asked"}]
            ]),
        );
        let provider = fake.provider();
        let mut chunks = run(&provider, request(vec![user("hi")])).await;
        assert!(
            matches!(
                chunks.pop(),
                Some(Err(ProviderError::Vibe(VibeError::Limit(_))))
            ),
            "{message}"
        );
        // Not tried again, and nothing was left to be reused.
        assert_eq!(fake.prompts().len(), 1, "{message}");
    }
}

#[tokio::test]
async fn a_missing_program_is_told() {
    let provider = MistralVibe::new(
        "/nonexistent/vibe-acp",
        std::env::temp_dir().join("veloce-vibe-none"),
    )
    .with_home(std::env::temp_dir().join("veloce-vibe-none-home"));
    let mut chunks = run(&provider, request(vec![user("hi")])).await;
    match chunks.pop() {
        Some(Err(ProviderError::Vibe(VibeError::Missing(command)))) => {
            assert_eq!(command, "/nonexistent/vibe-acp");
        }
        other => panic!("{other:?}"),
    }
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join("veloce-vibe-none-home"));
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join("veloce-vibe-none"));
}

fn with_notes(text: &str, notes: &[&str]) -> Message {
    let mut message = user(text);
    for note in notes {
        message.content.push(ContentPart::Text {
            text: (*note).into(),
        });
    }
    message
}

#[tokio::test]
async fn notes_added_to_the_last_message_do_not_end_the_session() {
    let fake = Fake::new("notes", json!([[{"text": "one"}], [{"text": "two"}]]));
    let provider = fake.provider();
    // A note of the turn goes with the message sent, not with the history.
    ok(
        &provider,
        request(vec![with_notes("q1", &["[goal] keep going"])]),
    )
    .await;
    let chunks = ok(
        &provider,
        request(vec![
            user("q1"),
            assistant("one"),
            with_notes("q2", &["[plan mode]", "[process 3 died]"]),
        ]),
    )
    .await;
    assert_eq!(text_of(&chunks), "two");
    assert_eq!(fake.starts(), 1);
    assert_eq!(fake.prompts().len(), 2);

    // Anything else that differs is another history.
    let fake = Fake::new("notes-other", json!([[{"text": "one"}], [{"text": "two"}]]));
    let provider = fake.provider();
    ok(&provider, request(vec![with_notes("q1", &["note"])])).await;
    ok(
        &provider,
        request(vec![user("q1 edited"), assistant("one"), user("q2")]),
    )
    .await;
    assert_eq!(fake.starts(), 2);
}

/// The note is on the message of the human, which the calls of the turn follow.
#[tokio::test]
async fn notes_of_a_turn_with_tools_do_not_end_the_session() {
    let fake = Fake::new(
        "notes-turn",
        json!([
            [{"tool": "mcp_veloce.read", "args": {"path": "a.txt"}}, {"text": "one"}],
            [{"text": "two"}],
        ]),
    );
    let provider = fake.provider();
    let mut asked = request(vec![with_notes("q1", &["[memories]"])]);
    asked.tools = vec![read_tool()];
    let chunks = ok(&provider, asked.clone()).await;
    let Some(Chunk::ToolCall(call)) = chunks.iter().find(|c| matches!(c, Chunk::ToolCall(_)))
    else {
        panic!("no call: {chunks:?}");
    };
    let called = Message {
        role: Role::Assistant,
        content: vec![ContentPart::ToolCall(call.clone())],
    };
    let result = |content: &str| Message {
        role: Role::Tool,
        content: vec![ContentPart::ToolResult {
            call_id: call.id.clone(),
            content: content.into(),
            is_error: false,
        }],
    };
    let mut step = asked.clone();
    step.messages.extend([called.clone(), result("hello")]);
    assert_eq!(text_of(&ok(&provider, step).await), "one");

    let mut next = asked.clone();
    next.messages = vec![
        user("q1"),
        called.clone(),
        result("hello"),
        assistant("one"),
        with_notes("q2", &["[memories]"]),
    ];
    // What the tools said is compared as before.
    let mut other = next.clone();
    other.messages[2] = result("changed");
    assert_eq!(text_of(&ok(&provider, next).await), "two");
    assert_eq!(fake.starts(), 1);
    other.messages.extend([assistant("two"), user("q3")]);
    run(&provider, other).await;
    assert_eq!(fake.starts(), 2);
}

#[tokio::test]
async fn tool_results_still_resume_a_program_asked_with_notes() {
    let fake = Fake::new(
        "notes-tool",
        json!([[
            {"tool": "mcp_veloce.read", "args": {"path": "a.txt"}},
            {"echo": "It says: "},
        ]]),
    );
    let provider = fake.provider();
    let mut asked = request(vec![with_notes("read a.txt", &["[plan mode]"])]);
    asked.tools = vec![read_tool()];
    let chunks = ok(&provider, asked.clone()).await;
    let Some(Chunk::ToolCall(call)) = chunks.iter().find(|c| matches!(c, Chunk::ToolCall(_)))
    else {
        panic!("no call: {chunks:?}");
    };
    // The notes are only on the last user message: the next step has none.
    let mut next = asked.clone();
    next.messages = vec![
        user("read a.txt"),
        Message {
            role: Role::Assistant,
            content: vec![ContentPart::ToolCall(call.clone())],
        },
        Message {
            role: Role::Tool,
            content: vec![ContentPart::ToolResult {
                call_id: call.id.clone(),
                content: "hello file".into(),
                is_error: false,
            }],
        },
    ];
    let chunks = ok(&provider, next).await;
    assert_eq!(text_of(&chunks), "It says: hello file");
    assert_eq!(fake.starts(), 1);
    assert_eq!(fake.prompts().len(), 1);
}

#[tokio::test]
async fn another_use_of_the_conversation_leaves_its_session_in_place() {
    let fake = Fake::new(
        "reflection",
        json!([[{"text": "one"}], [{"text": "thought"}], [{"text": "two"}]]),
    );
    let provider = fake.provider();
    ok(&provider, request(vec![user("q1")])).await;
    // A reflection: same conversation, another system prompt.
    let mut reflection = request(vec![user("think")]);
    reflection.system = "reflect".into();
    ok(&provider, reflection).await;
    assert_eq!(fake.starts(), 2);
    // The conversation goes on in its first session: no new `initialize`.
    let chunks = ok(
        &provider,
        request(vec![user("q1"), assistant("one"), user("q2")]),
    )
    .await;
    assert_eq!(text_of(&chunks), "two");
    assert_eq!(fake.starts(), 2);
    let prompts = fake.prompts();
    assert_eq!(prompts.len(), 3);
    assert_eq!(prompts[2], [json!({"type": "text", "text": "q2"})]);
}

fn say_usage(fake: &Fake, text: &str) {
    std::fs::write(fake.0.join("allowance.txt"), text).unwrap();
}

#[tokio::test]
async fn the_allowance_is_read_with_the_usage_command_only() {
    let fake = Fake::new("allowance", json!([]));
    say_usage(
        &fake,
        "Vibe plan: 12% used, resets on 22 Jan 2027. Pay-as-you-go is on: usage past 100% is billed.",
    );
    let allowance = fake.provider().allowance().await.unwrap();
    assert_eq!(
        allowance,
        Some(veloce_providers::Allowance {
            used_percent: 12,
            resets: Some("22 Jan 2027".into()),
            pay_as_you_go: true,
        })
    );
    // Nothing else was said to the program, and no model was asked for.
    assert_eq!(
        fake.methods(),
        ["initialize", "session/new", "session/prompt"]
    );
    assert_eq!(
        fake.prompts(),
        [[json!({"type": "text", "text": "/usage"})]]
    );
    // The program is gone, the sign-in files are as they were.
    assert_eq!(
        std::fs::read_to_string(fake.0.join("home/oidc_tokens.json")).unwrap(),
        "tokens"
    );
    // Neither of the keys of the environment reached it.
    let env = std::fs::read_to_string(fake.0.join("env")).unwrap_or_default();
    assert!(!env.contains("secret-key"), "{env}");
}

#[tokio::test]
async fn other_answers_are_read_or_not() {
    let cases = [
        (
            "Vibe plan: 100% used, resets on 3 Feb 2027. Vibe Code is paused until it resets.",
            Some((100, Some("3 Feb 2027"), false)),
        ),
        ("Vibe plan: 7% used.", Some((7, None, false))),
        ("Sign in to Mistral to see your Vibe plan usage.", None),
        ("Couldn't read your Vibe plan usage. Try again later.", None),
    ];
    for (n, (text, want)) in cases.into_iter().enumerate() {
        let fake = Fake::new(&format!("allowance-{n}"), json!([]));
        say_usage(&fake, text);
        let got = fake.provider().allowance().await.unwrap();
        let want = want.map(
            |(used_percent, resets, pay_as_you_go)| veloce_providers::Allowance {
                used_percent,
                resets: resets.map(str::to_owned),
                pay_as_you_go,
            },
        );
        assert_eq!(got, want, "{text}");
    }
}

#[tokio::test]
async fn a_failing_usage_command_is_an_error() {
    let fake = Fake::new(
        "allowance-error",
        json!([[{"error": {"code": 401, "message": "Not signed in"}}]]),
    );
    let error = fake.provider().allowance().await.unwrap_err();
    assert!(matches!(error, VibeError::NotSignedIn(_)), "{error:?}");
    let missing = MistralVibe::new("/nonexistent/vibe-acp", fake.0.join("work"))
        .with_home(fake.0.join("home"));
    assert!(matches!(
        missing.allowance().await,
        Err(VibeError::Missing(_))
    ));
}

/// Its session still has the call it wrote as text: another one takes over.
#[tokio::test]
async fn an_imitated_call_is_cut_and_ends_the_session() {
    let written = "one\n<veloce:tool_call id=\"a\" name=\"read\">\n{}";
    let fake = Fake::new("imitated", json!([[{"text": written}], [{"text": "two"}]]));
    let provider = fake.provider();
    let chunks = ok(&provider, request(vec![user("q1")])).await;
    assert_eq!(text_of(&chunks), "one\n");
    assert!(chunks.contains(&Chunk::Imitated));
    let next = vec![user("q1"), assistant("one\n"), user("q2")];
    ok(&provider, request(next)).await;
    assert_eq!(fake.starts(), 2);
    let all = texts(&fake.prompts()[1]).join("\n");
    assert!(
        all.contains("one") && !all.contains("tool_call id"),
        "{all}"
    );
}
