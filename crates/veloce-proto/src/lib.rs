//! Veloce protocol: the contract shared by the core and all interfaces.

use serde::{Deserialize, Serialize};

// TypeScript bindings (`apps/ui/src/lib/proto/`): a type that the UI receives or
// sends must derive `ts_rs::TS` AND be named in `roots!` (module `bindings`, at the
// end of this file); the test fails if the two counts differ. `cargo test -p veloce-proto bindings` fails when a file differs;
// `UPDATE_BINDINGS=1 cargo test -p veloce-proto bindings` rewrites them.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Reasoning {
    pub text: String,
    /// Anthropic signature of the block.
    pub signature: Option<String>,
    /// Encrypted block (`redacted_thinking`).
    pub redacted: Option<String>,
}

/// Description of a tool offered to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// JSON schema of the arguments.
    pub schema: serde_json::Value,
}

/// How hard the model thinks before answering. Absent, the model's own default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Off,
    Low,
    Medium,
    High,
    Max,
}

impl Effort {
    pub const ALL: [Self; 5] = [Self::Off, Self::Low, Self::Medium, Self::High, Self::Max];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }
}

impl std::str::FromStr for Effort {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|e| e.as_str() == s)
            .ok_or_else(|| format!("unknown reasoning level: {s} (off, low, medium, high, max)"))
    }
}

/// Autonomy level of auto mode, from the most restricted to the freest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Strict,
    Auto,
    /// Like `Auto`, but a model judges the requests before the human.
    #[default]
    Smart,
    Yolo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    ToolCall(ToolCall),
    /// Model reasoning, to send back as is to the provider during a turn with tools.
    Reasoning(Reasoning),
    ToolResult {
        call_id: String,
        content: String,
        is_error: bool,
    },
    /// Answer of a bot to an `ask`, or result of a `shell` command, that was
    /// not waited for, given to the bot between two steps. Never something the
    /// user wrote.
    Answer {
        /// The call that did not wait.
        call_id: String,
        /// Its number in the turn, as told to the model.
        ticket: u32,
        /// Empty for a command.
        bot: String,
        content: String,
        is_error: bool,
        /// The command line, for a `shell` call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        command: Option<String>,
    },
    /// Reference to an uploaded image: its content is never kept.
    Image {
        media_type: String,
        /// SHA-256 of the content.
        id: String,
        name: String,
        /// Base64, filled for the time of a request to the model.
        #[serde(skip)]
        #[cfg_attr(test, ts(skip))]
        data: Option<String>,
    },
    /// Reference to another uploaded file, right after the `text` line that
    /// gives its copy to the model. Only interfaces read it.
    File(Attachment),
    /// What the human answered to a series of `ask_user`, in a message of
    /// theirs: one reply per question, in order.
    Replies {
        /// The `ask_user` call that asked.
        call_id: String,
        replies: Vec<Reply>,
        /// What the model reads: each question, then the reply. Written by the
        /// server, which knows the questions.
        #[serde(default)]
        text: String,
    },
    /// The line that starts a turn of a goal, written by the server. Never
    /// something the human wrote.
    GoalNudge(Nudge),
    /// The human said this message out loud: its text was transcribed, and the
    /// reply is read to them. The model reads [`SPOKEN`] in its place.
    Spoken,
}

/// What the model reads of [`ContentPart::Spoken`].
pub const SPOKEN: &str = "[Spoken message, transcribed automatically: a word may be wrong. Your \
    reply is read out loud: answer in the language of the message, in one to three short plain \
    sentences, without list, table, code, link or emoji. Give more only if asked for.]";

/// What a question of `ask_user` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// One option.
    Single,
    /// Several options.
    Multi,
    /// Yes or no.
    Confirm,
    Text,
    Number,
}

/// An option of a `single` or `multi` question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct QuestionOption {
    /// Unique in its question.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub description: Option<String>,
    /// Markdown or code, shown beside the option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub preview: Option<String>,
}

/// A value proposed in a field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(untagged)]
pub enum Preset {
    Number(f64),
    Text(String),
}

/// One question of a series asked by `ask_user`, as the server checked it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Question {
    pub title: String,
    /// Label of the question, 12 characters at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub header: Option<String>,
    /// Markdown, may hold code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub context: Option<String>,
    pub kind: QuestionKind,
    /// 2 to 8 for `single` and `multi`, none for the others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<QuestionOption>>"))]
    pub options: Vec<QuestionOption>,
    /// Highlighted, never selected: the label of an option, or `yes` / `no`
    /// for `confirm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub recommended: Option<String>,
    /// A free answer besides the options (`single` and `multi`).
    #[serde(default)]
    pub other: bool,
    /// `multi`: fewest and most choices; `number`: bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub unit: Option<String>,
    /// `text`: a long answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub long: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub default: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub placeholder: Option<String>,
    /// May be skipped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub optional: bool,
}

/// The human's reply to one question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    /// `single` or `multi`: labels of the options, and the free answer.
    Choices {
        selected: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        other: Option<String>,
    },
    Text {
        text: String,
    },
    Number {
        value: f64,
    },
    Confirm {
        yes: bool,
    },
    /// Only for an optional question.
    Skipped,
    /// "Decide for me", allowed on any question.
    Delegated,
}

/// A file uploaded by an interface, to be given by its id to `message.send`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Attachment {
    /// SHA-256 of the content.
    pub id: String,
    pub name: String,
    /// Told by the content, not by the name.
    pub media_type: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentPart>,
}

impl Message {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            content: vec![ContentPart::Text { text: text.into() }],
        }
    }

    /// Concatenation of the text parts.
    pub fn plain_text(&self) -> String {
        self.content
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// What a consulted bot did for one `ask` (or sub-agent) call, kept when the
/// turn ends so that a reopened conversation shows the exchange as it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Trace {
    /// The first-level call, in the history of the conversation.
    pub call_id: String,
    pub bot: String,
    /// How the bot looked then: it may be deleted later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub appearance: Option<Appearance>,
    /// Server time of the first and the last event, in milliseconds.
    #[cfg_attr(test, ts(type = "number"))]
    pub started_ms: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub ended_ms: u64,
    /// The `Delegated` events of the call, nested ones included.
    pub events: Vec<Event>,
}

/// A file of the working folder that a call changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FileChange {
    /// Relative to the working folder, with `/`.
    pub path: String,
    pub kind: ChangeKind,
    /// Lines; 0 without a diff.
    pub added: u32,
    pub removed: u32,
    /// Unified diff with its `@@` headers, three lines of context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub diff: Option<String>,
    /// Why there is no diff; `large` beside a diff: only its beginning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why_no_diff: Option<NoDiff>,
}

/// A renaming is a deletion and a creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Created,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum NoDiff {
    Binary,
    Large,
    /// Likely to hold a secret: neither copied nor sent.
    Sensitive,
    /// What it was before is not known.
    Unknown,
}

/// What a finished turn showed besides its messages, kept so that a reopened
/// conversation shows it again: the usage line (`message_end`) and what the
/// bot learned (`learned`). Replayed without celebration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Note {
    /// Position in the history sent along: the last message of the turn.
    #[cfg_attr(test, ts(type = "number"))]
    pub message: usize,
    pub event: Event,
}

/// Where the update of the server stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum UpdatePhase {
    /// Nothing newer is known.
    #[default]
    Idle,
    Available,
    /// Will install once no bot is working.
    Waiting,
    Installing,
    Restarting,
    Failed,
}

/// Who can install it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum UpdateHow {
    /// The server itself: it is the installed service.
    Service,
    /// The user, with `veloce update`.
    #[default]
    Manual,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UpdateStatus {
    pub state: UpdatePhase,
    /// Version of the server.
    pub current: String,
    pub offered: Option<String>,
    /// Why the last installation failed.
    pub error: Option<String>,
    pub how: UpdateHow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct BotSpec {
    pub name: String,
    /// Name of a provider declared in `config.toml`.
    pub provider: String,
    pub model: String,
    /// Name of a file in `personas/`, without the `.md` extension.
    #[serde(default)]
    pub persona: Option<String>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Allowed tools. None by default. A bot file writes `all`, then `-name`
    /// for each tool cut, or nothing: everywhere else this is the list itself.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub policy: Profile,
    #[serde(default)]
    pub can_create_bots: bool,
    /// Creator bot, the only one allowed to modify or remove this one.
    #[serde(default)]
    pub parent: Option<String>,
    /// Model window in tokens; compaction starts at 70%.
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub context_window: Option<u64>,
    /// Cheaper model of the same provider, for summaries.
    #[serde(default)]
    pub light_model: Option<String>,
    /// Reflection every N messages (10 by default, 0 for none). No effect
    /// without the `skills` or `memory` tool.
    #[serde(default)]
    pub reflect_every: Option<u32>,
    /// Model of the same provider that judges calls in the `smart` profile;
    /// falls back to `light_model`, then `model`.
    #[serde(default)]
    pub judge_model: Option<String>,
    /// MCP servers of `config.toml` (`[mcp.<name>]`) this bot may use. None by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<String>>"))]
    pub mcp: Vec<String>,
    /// How hard the model thinks; absent, the model's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reasoning: Option<Effort>,
    /// What the bot is for, in a few words ("Lead Dev"): shown after its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub role: Option<String>,
    /// Voice of the bot during a call, with the local engine; absent, the
    /// general one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub voice: Option<String>,
    /// Cron jobs of the bot file, declared as `[[cron]]` tables.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<CronSpec>>"))]
    pub cron: Vec<CronSpec>,
    /// Pixel companion drawn by the user; absent, the interface computes one
    /// from the name. Kept last: in a bot file it is a table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub appearance: Option<Appearance>,
}

/// What a cron job does when its previous run is still in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Overlap {
    /// The occurrence is skipped while the previous run is still running.
    #[default]
    Skip,
    /// Each occurrence starts a run, even if the previous one is still running.
    Allow,
}

/// A `[[cron]]` table of a bot file: a schedule that asks the bot something.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct CronSpec {
    /// Unique name within the bot; the job id is `<bot>/<name>`.
    pub name: String,
    /// Cron expression of 5 fields, in the server timezone.
    pub schedule: String,
    /// What the bot is asked at each run.
    pub prompt: String,
    /// Id or title of the conversation to write in; absent, a dedicated
    /// `cron: <name>` one is created at the first run and reused after. The
    /// bot may set one with the human through the `cron` tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub conversation: Option<String>,
    /// Each run opens a new conversation with this title, where `{date}` is
    /// the day of the run (`2026-12-31`). Not with `conversation`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    /// Whether the job runs; true by default.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Whether an occurrence missed while the server was down runs once when
    /// it is back (once, however many were missed); false by default.
    #[serde(default)]
    pub catch_up: bool,
    /// What to do when the previous run is still in progress; `skip` by default.
    #[serde(default)]
    pub on_overlap: Overlap,
}

fn default_true() -> bool {
    true
}

/// A cron job, as persisted and as `cron.list` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CronJob {
    /// `<bot>/<name>`.
    pub id: String,
    /// The bot that owns the job.
    pub bot: String,
    /// The name of the `[[cron]]` table in the bot file.
    pub name: String,
    /// Cron expression of 5 fields, in the server timezone.
    pub schedule: String,
    /// What the bot is asked at each run.
    pub prompt: String,
    /// Id of the resolved conversation; None before the first run or the choice of the bot.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, type = "number | null"))]
    pub conversation: Option<i64>,
    /// The title of the new conversation each run opens, `{date}` being the
    /// day; None when the runs share one conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    /// Whether the conversation is dedicated to this job: at each run, its
    /// messages beyond the last 200 that a summary already covers are purged.
    /// False while the conversation is shared: its messages are all kept.
    #[serde(default)]
    pub dedicated: bool,
    pub enabled: bool,
    pub catch_up: bool,
    pub on_overlap: Overlap,
    /// Unix time, in seconds, of the last run.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, type = "number | null"))]
    pub last_run: Option<i64>,
    /// Unix time, in seconds, of the next run.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, type = "number | null"))]
    pub next_run: Option<i64>,
    /// Id of the ticket of the last run.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, type = "number | null"))]
    pub last_ticket: Option<i64>,
    /// Unix time, in seconds, of the last occurrence that did not start;
    /// None once a later run has started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub missed_run: Option<i64>,
    /// Why it did not start; None when the server was not running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub missed_why: Option<String>,
}

/// Side of the companion grid.
pub const GRID: usize = 12;

/// A bot's pixel companion: a 12×12 grid and three colors. In a row, `.` is
/// empty, `1` the body, `2` the accent and `3` the eyes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    /// `#rrggbb`.
    pub body: String,
    pub accent: String,
    pub eyes: String,
    /// 12 rows of 12 characters.
    pub grid: Vec<String>,
}

impl Appearance {
    /// Why this is not a companion, if it is not.
    pub fn check(&self) -> Result<(), &'static str> {
        let hex = |c: &str| {
            c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
        };
        if ![&self.body, &self.accent, &self.eyes]
            .into_iter()
            .all(|c| hex(c))
        {
            return Err("color");
        }
        if self.grid.len() != GRID {
            return Err("rows");
        }
        for row in &self.grid {
            // Bytes, so that a wide character cannot pass for one cell.
            if row.len() != GRID || !row.bytes().all(|b| b".123".contains(&b)) {
                return Err("cells");
            }
        }
        Ok(())
    }
}

/// Consumed tokens. `input_tokens` includes the tokens read from and written to cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Usage {
    #[cfg_attr(test, ts(type = "number"))]
    pub input_tokens: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub output_tokens: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub cache_read_tokens: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub cache_write_tokens: u64,
}

/// Where the plan of a conversation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PlanPhase {
    /// Shown to the human, who has not approved it.
    Proposed,
    /// Approved: the bot carries it out.
    Approved,
    /// The bot reported that it is done; the human has not closed it.
    Reported,
}

/// The plan of a conversation: only where it is, never its content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PlanState {
    /// The file of the plan, in the folder of the project.
    pub path: String,
    /// 1 for the first proposal; each new one rewrites the file.
    pub version: u32,
    pub phase: PlanPhase,
}

/// Where the goal of a conversation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum GoalPhase {
    /// The server starts a new turn each time one ends.
    Running,
    /// Nothing runs until the human resumes it: see `reason`.
    Paused,
    /// The bot called `goal_done`; the human confirms the end or answers.
    Reported,
    /// Ended by a limit, an error or the human: see `reason`.
    Stopped,
    /// The human confirmed the end.
    Done,
}

/// Why a goal is paused or stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum GoalReason {
    /// Stopped: the turns are used up.
    Turns,
    /// Stopped: the time is used up.
    Time,
    /// Stopped: the spending cap is reached.
    Cap,
    /// Stopped: three errors in a row.
    Errors,
    /// Stopped: two turns in a row without a tool call or `goal_done`.
    NoProgress,
    /// Stopped by the human.
    Stop,
    /// Paused: the quota of the subscription is reached.
    Subscription,
    /// Paused: the server restarted.
    Restart,
    /// Paused: the bot waits for the human or for something outside.
    Waiting,
    /// Paused: the human turned plan mode on.
    Plan,
    /// Paused: the human turned copilot mode on.
    Copilot,
}

/// The goal of a conversation: what was asked, the limits and the count so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct GoalState {
    /// What the human asked; also their first message.
    pub objective: String,
    pub phase: GoalPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<GoalReason>,
    /// Turns begun while the goal ran, this one included.
    pub turn: u32,
    pub max_turns: u32,
    /// Millionths of a dollar; absent, no cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub cap_microusd: Option<u64>,
    /// Millionths of a dollar spent since the start, by the bot, its copies
    /// and the bots it called on. A subscription counts for nothing.
    #[cfg_attr(test, ts(type = "number"))]
    pub spent_microusd: u64,
    /// Model calls with a price, and without: none priced means a subscription.
    #[serde(default)]
    pub priced_calls: u32,
    #[serde(default)]
    pub unpriced_calls: u32,
    /// Some calls had a price and others did not: the latter are not in
    /// `spent_microusd`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub cost_partial: bool,
    /// Working time allowed; absent, no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub max_minutes: Option<u32>,
    /// Unix time in milliseconds of the start.
    #[cfg_attr(test, ts(type = "number"))]
    pub started_ms: u64,
    /// Working time so far, in milliseconds: the time the human takes to
    /// answer does not count.
    #[cfg_attr(test, ts(type = "number"))]
    pub elapsed_ms: u64,
    /// What the bot said with `goal_done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub report: Option<String>,
    /// Errors in a row, and turns in a row without a tool call: the counts
    /// behind two of the stops.
    #[serde(default)]
    pub errors: u32,
    #[serde(default)]
    pub idle_turns: u32,
    /// Started from an approved plan: `plan_done` reports on both, and
    /// `goal_done` is not offered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub from_plan: bool,
    /// What the reviewer last said of the goal, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
    /// Running, but no turn starts before background work of the bot answers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub waiting: bool,
}

/// The line that starts a turn of a goal: said to the model, shown to the
/// human as a thin line, never as a message of theirs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Nudge {
    /// The turn it starts, and the turns allowed.
    pub turn: u32,
    pub max_turns: u32,
    /// Spent so far and the cap, in millionths of a dollar, when a cap is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub spent_microusd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub cap_microusd: Option<u64>,
    /// Working time so far and the limit, in minutes, when a limit is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub elapsed_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub max_minutes: Option<u32>,
    /// What is missing, according to the reviewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<String>,
    /// What the model reads.
    #[serde(default)]
    pub text: String,
}

/// Conversation thread with a bot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Conversation {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    pub bot: String,
    /// Working folder; without it, the bot has access to no file.
    pub folder: Option<String>,
    /// Beginning of the first message, or the name given by the user.
    pub title: String,
    /// Unix time in seconds of the last message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub updated_at: Option<i64>,
    /// Beginning of the last message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub preview: Option<String>,
    /// Overrides the bot's `reasoning` for this conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reasoning: Option<Effort>,
    /// Plan mode: the bot reads and proposes, and nothing can be changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub plan: bool,
    /// Copilot mode: the human directs, the bot does what is asked and nothing
    /// more. Never on together with `plan`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub copilot: bool,
    /// The plan proposed, then carried out, until the human closes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub plan_state: Option<PlanState>,
    /// The goal given to the bot, until the human closes its card by starting
    /// another or starting over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub goal_state: Option<GoalState>,
    /// With `model`, overrides the bot's provider and model for this conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub model: Option<String>,
    /// Absent when the conversation is not open on the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub state: Option<ConversationState>,
    /// The last series of `ask_user` waits for the human: no message of theirs
    /// came after it. Read from the history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub awaiting_answer: bool,
    /// A turn of the bot ended after the human last read the conversation
    /// (`conversation.read`). Kept in the database: shared by all devices.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub unread: bool,
}

/// Command or event tied to its conversation: this is what travels
/// when a single transport carries several of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Envelope<T> {
    #[cfg_attr(test, ts(type = "number"))]
    pub conversation: i64,
    #[serde(flatten)]
    pub payload: T,
}

/// Interface → core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SendMessage {
        text: String,
        /// For this turn only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        reasoning: Option<Effort>,
        /// Ids of uploaded files.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(test, ts(optional, as = "Option<Vec<String>>"))]
        attachments: Vec<String>,
    },
    /// Replies to the series of `ask_user` `call_id`, checked by the hub;
    /// `text` is what the model reads of them.
    Replies {
        call_id: String,
        replies: Vec<Reply>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        reasoning: Option<Effort>,
    },
    /// A message that the human said out loud, sent as `SendMessage` is.
    Spoken {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        reasoning: Option<Effort>,
        /// Ids of uploaded files.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(test, ts(optional, as = "Option<Vec<String>>"))]
        attachments: Vec<String>,
    },
    /// Answer to `PermissionAsked`.
    Permission { call_id: String, allow: bool },
    /// Interrupts the current turn; pauses a room.
    Cancel,
    /// The human resumes the goal that was paused: the session starts the
    /// next turn of the goal by itself, with its line.
    GoalResume,
}

/// Core → interface. A turn ends with `MessageEnd`, `Cancelled` or `Error`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    MessageStart {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        bot: String,
    },
    Delta {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        text: String,
    },
    /// Piece of the model's reasoning, as it arrives.
    ReasoningDelta {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        text: String,
    },
    ToolCallRequested {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call: ToolCall,
    },
    PermissionAsked {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call_id: String,
        summary: String,
        reason: String,
        /// Unix time in seconds at which an unanswered request is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional, type = "number"))]
        expires_at: Option<u64>,
    },
    /// Verdict of the judge (`smart` profile). Without approval, `PermissionAsked` follows.
    Judged {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call_id: String,
        allowed: bool,
        reason: String,
    },
    ToolResult {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call_id: String,
        content: String,
        is_error: bool,
    },
    MessageEnd {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        usage: Usage,
        stop_reason: Option<String>,
        /// Dollars spent by the turn, consulted bots included; absent if no
        /// call has a known price.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost_usd: Option<f64>,
        /// Some calls have no known price and are left out of `cost_usd`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cost_partial: bool,
    },
    Cancelled {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
    },
    /// The bot had nothing to add.
    Passed {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
    },
    /// The room is waiting for a new message.
    Idle,
    /// Old messages are being summarized.
    Compacting {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
    },
    /// Old messages have been summarized.
    Compacted {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        messages: usize,
    },
    /// What a consulted bot does during turn `id`.
    Delegated {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        /// The `ask` call being served: several may run at the same time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        call_id: Option<String>,
        bot: String,
        event: Box<Event>,
    },
    /// What the call `call_id` really changed in the working folder. For
    /// `write` and `edit` it is sent even with no file; for the others only
    /// if something changed. The model does not read it.
    FilesChanged {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call_id: String,
        /// Other calls ran meanwhile: changed during this call, maybe not by it.
        shared: bool,
        /// Files changed and not listed.
        more: u32,
        files: Vec<FileChange>,
    },
    /// The `ask` or `shell` call `call_id` goes on in the background: its
    /// result, which follows, is only a ticket. The `delegated` events of an
    /// `ask` go on after it.
    AskSent {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call_id: String,
        ticket: u32,
        /// Empty for a command.
        bot: String,
        /// The command line, for a `shell` call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        command: Option<String>,
    },
    /// The answer to a background ask or command is now part of the history of turn `id`.
    AskAnswered {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        call_id: String,
        ticket: u32,
        bot: String,
        content: String,
        is_error: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        command: Option<String>,
    },
    /// Message sent by another window of the same conversation.
    UserMessage {
        text: String,
        /// The uploaded files that came with it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(test, ts(optional, as = "Option<Vec<Attachment>>"))]
        attachments: Vec<Attachment>,
        /// The series of `ask_user` that `replies` answer: `text` is then
        /// what the model reads of them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        call_id: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(test, ts(optional, as = "Option<Vec<Reply>>"))]
        replies: Vec<Reply>,
        /// Said out loud, during a call.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
        spoken: bool,
    },
    /// `count` messages sent will not have a turn of their own: turn `id`
    /// reads them, between two tool steps or merged with its first message.
    Absorbed {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        count: usize,
    },
    /// Reflection has retained something.
    Learned {
        #[cfg_attr(test, ts(type = "number"))]
        id: u64,
        summary: String,
        /// Name of the tool that wrote it (empty from an older server).
        #[serde(default)]
        tool: String,
        /// What it is about, whole (`summary` cuts it).
        #[serde(default)]
        subject: String,
        /// What the tool answered.
        #[serde(default)]
        result: String,
    },
    /// The plan of the conversation changed (`None`: no plan anymore). Sent
    /// when the bot proposes or reports, and when the human approves or closes.
    Plan {
        plan: Option<PlanState>,
    },
    /// The goal of the conversation changed (`None`: no goal anymore). Sent
    /// when it starts, pauses, resumes, ends, and at each turn.
    Goal {
        goal: Option<GoalState>,
    },
    /// The server starts a turn of the goal by itself, with this line.
    Nudged {
        nudge: Nudge,
    },
    /// The bot asked questions with `ask_user`: the turn ends here, and the
    /// human answers with `question.answer` or with a message.
    Questions {
        call_id: String,
        questions: Vec<Question>,
    },
    /// Problem that does not interrupt the turn.
    Warning {
        message: String,
    },
    Error {
        message: String,
    },
}

impl Event {
    pub fn ends_turn(&self) -> bool {
        matches!(
            self,
            Self::MessageEnd { .. } | Self::Cancelled { .. } | Self::Error { .. }
        )
    }
}

/// What an open conversation is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ConversationState {
    Idle,
    Running,
    /// Waiting for `permission.answer`.
    Permission,
}

/// `activity` notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Activity {
    #[cfg_attr(test, ts(type = "number"))]
    pub conversation: i64,
    pub state: ConversationState,
    /// Where the goal stands, if the conversation has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub goal: Option<GoalPhase>,
    /// The last turn asked questions (`ask_user`) that wait for the human.
    #[serde(default)]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub awaiting_answer: bool,
}

/// How the last tool call of a conversation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ToolStatus {
    Running,
    Ok,
    Error,
}

/// A tool call, as the overview shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PulseTool {
    pub call_id: String,
    pub name: String,
    /// The arguments on one line, cut short.
    pub summary: String,
    pub status: ToolStatus,
}

/// A bot consulted by the bot of the conversation (`ask`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PulseCall {
    pub bot: String,
    /// The `ask` call being served.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub call_id: Option<String>,
    /// Ticket of an ask that goes on in the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub ticket: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub background: bool,
    /// Milliseconds since the epoch.
    #[cfg_attr(test, ts(type = "number"))]
    pub started_at: u64,
    /// The last tool the consulted bot called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub last_tool: Option<PulseTool>,
}

/// A verdict of the judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PulseJudged {
    pub call_id: String,
    /// Name of the tool, if the server saw the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub tool: Option<String>,
    pub allowed: bool,
    pub reason: String,
    /// Milliseconds since the epoch.
    #[cfg_attr(test, ts(type = "number"))]
    pub at: u64,
}

/// A permission that waits for the human.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PulsePermission {
    pub call_id: String,
    pub summary: String,
    pub reason: String,
    /// Unix time in seconds at which it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub expires_at: Option<u64>,
    /// The bot at work in the background that asks, with what it wants to do:
    /// only for a durable ticket whose turn is over. No event says it then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub bot: Option<String>,
    /// Arguments of the call, with `bot`; absent if they are too long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub arguments: Option<serde_json::Value>,
}

/// What an open conversation is doing, in short: `overview.subscribe` and
/// `pulse` notifications. Kept in memory by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Pulse {
    #[cfg_attr(test, ts(type = "number"))]
    pub conversation: i64,
    pub bot: String,
    pub state: ConversationState,
    /// As [`Activity::awaiting_answer`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub awaiting_answer: bool,
    /// Milliseconds since the epoch at which the work under way began;
    /// absent when idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub turn_started_at: Option<u64>,
    /// The last tool of the bot: it stays after the turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub last_tool: Option<PulseTool>,
    /// The bots consulted and not done yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<PulseCall>>"))]
    pub calls: Vec<PulseCall>,
    /// The durable tickets of the conversation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<TaskInfo>>"))]
    pub tasks: Vec<TaskInfo>,
    /// The last five verdicts of the judge, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<PulseJudged>>"))]
    pub judged: Vec<PulseJudged>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub permission: Option<PulsePermission>,
    /// Number of questions (`ask_user`) of the series that waits for the human.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(test, ts(optional, as = "Option<usize>"))]
    pub questions: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub goal: Option<GoalPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub plan: Option<PlanPhase>,
}

/// How a durable ticket stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Running,
    /// The result arrived.
    Done,
    /// Stopped on request.
    Stopped,
    /// The server stopped while it ran; never replayed.
    Interrupted,
}

/// A durable ticket: an ask or a subagent that outlives the turn which
/// started it, as `task.list` gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TaskInfo {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    #[cfg_attr(test, ts(type = "number"))]
    pub conversation: i64,
    /// The bot that entrusted the work.
    pub caller: String,
    /// The bot called, or `bot#n` for a subagent.
    pub target: String,
    /// The named conversation the bot is called in; absent for the usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub thread: Option<String>,
    /// `ask`, `subagent` or `cron`.
    pub kind: String,
    pub state: TaskState,
    /// Milliseconds since the epoch.
    #[cfg_attr(test, ts(type = "number"))]
    pub created: i64,
    /// Milliseconds since the epoch, once over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub ended: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub is_error: Option<bool>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Where a process started with `keep` stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ProcessState {
    Running,
    /// Ended on its own.
    Exited,
    /// Stopped by a bot, the human, or Veloce as it closed.
    Stopped,
    /// The server went away while it ran: it may still be alive.
    Unknown,
}

/// A process that outlives the turn which started it, as `process.list` and
/// the `processes` notification give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProcessInfo {
    pub number: u32,
    pub command: String,
    /// Folder it runs in.
    pub project: String,
    pub bot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub conversation: Option<i64>,
    /// Unix time, in seconds.
    #[cfg_attr(test, ts(type = "number"))]
    pub started: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub ended: Option<u64>,
    pub state: ProcessState,
    /// Exit status once over; 128 + the signal if one ended it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub code: Option<i32>,
}

/// A paired browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Device {
    #[cfg_attr(test, ts(type = "number"))]
    pub id: i64,
    pub name: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub created_at: i64,
    #[cfg_attr(test, ts(type = "number"))]
    pub last_seen_at: i64,
    /// The device making the request.
    pub current: bool,
}

/// Result of `pairing.create`: how a new device gets in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Pairing {
    /// `<base>/pair#c=<secret>`
    pub url: String,
    /// Short code, to type instead of scanning.
    pub code: String,
    /// QR code of `url`, as an SVG document.
    pub qr_svg: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub expires_at: i64,
}

/// Result of `server.hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ServerInfo {
    /// Version of the binary.
    pub version: String,
    /// Version of this protocol.
    pub protocol: u32,
    /// Names of the methods the server implements.
    pub capabilities: Vec<String>,
    pub default_folder: String,
    /// Whether `[web] public_url` is an https address: another device can then
    /// reach this server. Absent from an older server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub public_address: Option<bool>,
}

/// Result of `bot.get`, parameter of `bot.create` and `bot.update`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BotDetails {
    pub spec: BotSpec,
    /// Content of `personas/<spec.persona>.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub persona_text: Option<String>,
    /// Declared by the project: read only.
    #[serde(default)]
    pub project: bool,
}

/// One entry of `provider.list`. The key itself is never sent to an interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProviderInfo {
    pub name: String,
    /// As in `config.toml`: `anthropic`, `openai`…
    pub kind: String,
    pub builtin: bool,
    pub base_url: Option<String>,
    /// Environment variable holding the key, if one is needed.
    pub key_env: Option<String>,
    pub has_key: bool,
}

/// Where the connection to a provider stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ProviderState {
    /// Signed in, or its key is there, or none is needed.
    Connected,
    /// The program is there, but not signed in; or the key is missing.
    NotConnected,
    /// The program it needs (`claude`) is not installed.
    ProgramMissing,
    /// The declaration or the program does not work; see `detail`.
    Broken,
}

/// One entry of `providers.status`. It never holds a key, an account or an
/// e-mail address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProviderStatus {
    pub name: String,
    /// As in `config.toml`: `anthropic`, `claude-code`…
    pub kind: String,
    pub state: ProviderState,
    /// The program it needs, if any (`claude-code`): its command.
    pub program: Option<String>,
    /// Whether that program was found.
    pub installed: Option<bool>,
    /// Output of `<program> --version`.
    pub version: Option<String>,
    /// Environment variable holding the key, if one is needed.
    pub key_env: Option<String>,
    /// An installation of its program is running.
    pub installing: bool,
    /// `signin.start` accepts it: a subscription, not turned off by
    /// `[web] claude_sign_in`.
    pub sign_in: bool,
    /// Short reason when `state` is `broken`; never an account.
    pub detail: Option<String>,
    /// The bots that use it.
    pub bots: Vec<String>,
    /// `mistral-vibe`: how much of the Vibe subscription is used. Absent until
    /// the first reading is done, and when it cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub allowance: Option<Allowance>,
}

/// The part of a Vibe subscription already used, as Vibe says it itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Allowance {
    /// 0 to 100 or more.
    pub used_percent: u8,
    /// The day it starts again, as Vibe writes it (`22 Jan 2027`).
    pub resets: Option<String>,
    /// Usage past 100 % is billed.
    pub pay_as_you_go: bool,
}

/// The kind of subscription a quota belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QuotaProviderKind {
    ClaudeCode,
    OpencodeGo,
    MistralVibe,
}

/// One time window of a subscription allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QuotaWindowKind {
    FiveHour,
    Weekly,
    Monthly,
}

/// One measured allowance window. A missing window is unavailable, never zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct QuotaWindow {
    pub kind: QuotaWindowKind,
    /// Percentage already used, as reported by the provider.
    pub used_percent: f64,
    /// Unix time in seconds at which the window resets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub resets_at: Option<i64>,
}

/// The last quotas really reported for one provider. Without `updated_at` and
/// windows, nothing is known yet: the interface says « unavailable ».
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct QuotaStatus {
    /// Name in `config.toml`.
    pub provider: String,
    pub kind: QuotaProviderKind,
    pub windows: Vec<QuotaWindow>,
    /// Unix time in seconds of the last successful reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub updated_at: Option<i64>,
}

/// Answer of `signin.start`, `signin.code` and `signin.get`: where the sign-in to
/// a subscription stands. Only the client that started it knows its `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SignIn {
    pub id: String,
    /// Name in `config.toml`.
    pub provider: String,
    pub step: SignInStep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum SignInStep {
    /// The program is starting: no link yet.
    Starting,
    /// The human signs in at `url`, an https page of the provider.
    Waiting {
        url: String,
        /// The code to type or to compare on that page (Mistral).
        user_code: Option<String>,
        /// The page gives a code that `signin.code` must bring back (Claude).
        wants_code: bool,
        /// Unix time in seconds after which the link is worth nothing.
        #[cfg_attr(test, ts(type = "number | null"))]
        expires_at: Option<i64>,
    },
    /// The code was given, or the page was validated: being checked.
    Checking,
    /// Signed in: the provider can be used.
    Done,
    Failed {
        reason: SignInFailure,
        /// What the program said, without any link nor code.
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SignInFailure {
    /// The program is not installed: see `providers.install`.
    ProgramMissing,
    /// The code was refused: a new link is needed.
    CodeRefused,
    Expired,
    /// Given up, or replaced by a newer sign-in.
    Cancelled,
    /// The provider could not be reached.
    Unreachable,
    /// Anything else: see `detail`.
    Broken,
}

/// What `provider.check_key` found. The key is neither stored nor sent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct KeyCheck {
    pub verdict: KeyVerdict,
    /// Short reason, without the key.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum KeyVerdict {
    Valid,
    Refused,
    Unreachable,
    /// The provider answered, without telling whether the key is good.
    Unknown,
}

/// One entry of `provider.local`: a local provider that runs, with its models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LocalProvider {
    pub provider: String,
    /// Never empty.
    pub models: Vec<String>,
}

/// Where an installation stands, sent by the `providers.install` notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum InstallProgress {
    /// One line of the output of the installer.
    Line { provider: String, text: String },
    /// Done; `text` says where, and which version.
    Done { provider: String, text: String },
    /// Failed; `text` says why.
    Failed { provider: String, text: String },
}

/// Which program listens or speaks during a call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum VoiceEngine {
    /// Installed by Veloce on this server: see [`VoicePackage`].
    #[default]
    Local,
    /// A server that speaks the audio API of OpenAI.
    Openai,
    /// The browser of the device.
    Browser,
}

/// One side of the voice: `[voice.input]` (listening) or `[voice.output]`
/// (speaking) of the global config. Each is chosen without the other.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VoiceSide {
    #[serde(default)]
    pub engine: VoiceEngine,
    /// Language of the speech, such as `fr`; without it, that of the interface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub language: Option<String>,
    /// `local`, `input` only: who listens, of those installed. Without it, or if
    /// it cannot, TinyASR, then Whisper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub package: Option<VoicePackage>,
    /// Name of the voice (`output` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub voice: Option<String>,
    /// `openai`: the base address, `/v1` included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub url: Option<String>,
    /// `openai`: name of the environment variable that holds the key. Never the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub api_key_env: Option<String>,
    /// `openai`: the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub model: Option<String>,
}

/// A local engine that Veloce knows how to install.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum VoicePackage {
    /// Listens: TinyASR of Telegram, in six languages.
    #[serde(rename = "tinyasr")]
    TinyAsr,
    /// Listens: whisper.cpp with the `base` model.
    Whisper,
    /// Speaks: Pocket TTS of Kyutai, in French.
    Pocket,
    /// Speaks: Pocket TTS, in English.
    PocketEnglish,
}

/// Where a local engine stands on this server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum VoiceInstall {
    /// This machine cannot run it.
    Unsupported,
    Absent,
    /// Bytes received, of the `size` of the package.
    Installing {
        #[cfg_attr(test, ts(type = "number"))]
        received: u64,
    },
    Installed,
    /// The last installation failed; nothing is installed.
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VoicePackageStatus {
    pub package: VoicePackage,
    /// For a human, such as `Whisper base`.
    pub name: String,
    /// Bytes to download.
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
    pub install: VoiceInstall,
}

/// Result of `voice.status`, and the `voice` notification at each change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct VoiceStatus {
    pub input: VoiceSide,
    pub output: VoiceSide,
    /// What listens, then what speaks.
    pub packages: Vec<VoicePackageStatus>,
    /// The local engine that listens when `input` is `local`, if one can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub listens: Option<VoicePackage>,
    /// The voices of Pocket TTS, the default one first.
    pub voices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FsEntry {
    pub name: String,
    pub path: String,
}

/// Result of `fs.list`: folders only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FsListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<FsEntry>,
}

/// One suggestion of `fs.complete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Completion {
    /// Relative to the root, with `/` separators; a folder ends with `/`.
    pub path: String,
    pub dir: bool,
}

/// One skill of `skill.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    /// Built into the binary.
    pub builtin: bool,
}

/// Result of `turn.undo`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Undone {
    pub restored: Vec<String>,
    /// Modified since by someone else: left as they are.
    pub skipped: Vec<String>,
}

#[cfg(test)]
mod appearance_tests {
    use super::*;

    fn look() -> Appearance {
        Appearance {
            body: "#10B981".into(),
            accent: "#f59e0b".into(),
            eyes: "#ffffff".into(),
            grid: vec![".1.2.3.1.2.3".into(); GRID],
        }
    }

    #[test]
    fn a_companion_is_twelve_by_twelve_with_hex_colors() {
        assert_eq!(look().check(), Ok(()));
        type Edit = (&'static str, fn(&mut Appearance));
        let edits: [Edit; 7] = [
            ("rows", |l| drop(l.grid.pop())),
            ("rows", |l| l.grid.push("............".into())),
            ("cells", |l| l.grid[3] = "...........".into()),
            ("cells", |l| l.grid[3] = "...........x".into()),
            ("cells", |l| l.grid[3] = "é...........".into()),
            ("color", |l| l.body = "#12345".into()),
            ("color", |l| l.accent = "#12345g".into()),
        ];
        for (why, edit) in edits {
            let mut l = look();
            edit(&mut l);
            assert_eq!(l.check(), Err(why));
        }
    }

    #[test]
    fn a_bot_without_appearance_reads_and_writes_as_before() {
        let old = r##"{"name":"a","provider":"p","model":"m"}"##;
        let spec: BotSpec = serde_json::from_str(old).unwrap();
        assert!(spec.appearance.is_none());
        assert!(!serde_json::to_string(&spec).unwrap().contains("appearance"));
        let with = r##"{"name":"a","provider":"p","model":"m","appearance":
            {"body":"#000000","accent":"#111111","eyes":"#ffffff","grid":[]}}"##;
        let spec: BotSpec = serde_json::from_str(with).unwrap();
        assert_eq!(spec.appearance.unwrap().check(), Err("rows"));
        let extra = r##"{"name":"a","provider":"p","model":"m","appearance":
            {"body":"#000000","accent":"#111111","eyes":"#ffffff","grid":[],"x":1}}"##;
        assert!(serde_json::from_str::<BotSpec>(extra).is_err());
    }

    #[test]
    fn a_cron_spec_without_conversation_leaves_the_key_out() {
        // As its TypeScript type says: `conversation?: string`, never null.
        let spec: CronSpec =
            serde_json::from_str(r#"{"name":"a","schedule":"* * * * *","prompt":"p"}"#).unwrap();
        assert_eq!(spec.conversation, None);
        assert!(spec.enabled && !spec.catch_up && spec.on_overlap == Overlap::Skip);
        let json = serde_json::to_value(&spec).unwrap();
        assert!(json.get("conversation").is_none(), "{json}");
        let named = CronSpec {
            conversation: Some("news".into()),
            ..spec
        };
        assert_eq!(
            serde_json::to_value(&named).unwrap()["conversation"],
            "news"
        );
    }
}

/// The TypeScript bindings must match `apps/ui/src/lib/proto/`, file for file.
#[cfg(test)]
mod bindings {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use ts_rs::{Config, Dummy, TS};

    /// Every type of the protocol that the UI sees. Their dependencies follow.
    fn export_all(cfg: &Config, found: &mut Vec<String>) {
        macro_rules! roots {
            ($($t:ty),* $(,)?) => {$(
                <$t as TS>::export_all(cfg).unwrap();
                found.push(stringify!($t).to_owned());
            )*};
        }
        roots!(
            Role,
            ToolCall,
            Reasoning,
            ToolDef,
            Effort,
            Profile,
            ContentPart,
            QuestionKind,
            QuestionOption,
            Preset,
            Question,
            Reply,
            Attachment,
            Message,
            Trace,
            Note,
            FileChange,
            ChangeKind,
            NoDiff,
            UpdatePhase,
            UpdateHow,
            UpdateStatus,
            BotSpec,
            Overlap,
            CronSpec,
            CronJob,
            Appearance,
            Usage,
            PlanPhase,
            PlanState,
            GoalPhase,
            GoalReason,
            GoalState,
            Nudge,
            Conversation,
            Envelope<Dummy>,
            Command,
            Event,
            ConversationState,
            Activity,
            ToolStatus,
            PulseTool,
            PulseCall,
            PulseJudged,
            PulsePermission,
            Pulse,
            TaskState,
            TaskInfo,
            ProcessState,
            ProcessInfo,
            Device,
            Pairing,
            ServerInfo,
            BotDetails,
            ProviderInfo,
            ProviderState,
            ProviderStatus,
            Allowance,
            QuotaProviderKind,
            QuotaWindowKind,
            QuotaWindow,
            QuotaStatus,
            SignIn,
            SignInStep,
            SignInFailure,
            KeyCheck,
            KeyVerdict,
            LocalProvider,
            InstallProgress,
            VoiceEngine,
            VoiceSide,
            VoicePackage,
            VoiceInstall,
            VoicePackageStatus,
            VoiceStatus,
            FsEntry,
            FsListing,
            Completion,
            SkillInfo,
            Undone,
        );
    }

    /// Relative path (with `/`) of every `.ts` file under `dir`, with its content.
    fn read_all(dir: &Path) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else if path.extension().is_some_and(|e| e == "ts") {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy();
                    out.insert(name.into_owned(), std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, dir, &mut out);
        out
    }

    #[test]
    fn the_typescript_bindings_are_up_to_date() {
        let target: PathBuf =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/ui/src/lib/proto");
        let scratch = std::env::temp_dir().join(format!("veloce-bindings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        // Not `from_env`: the result must not depend on the environment.
        let cfg = Config::new().with_out_dir(&scratch);
        let mut roots = Vec::new();
        export_all(&cfg, &mut roots);
        let expected = read_all(&scratch);
        let _ = std::fs::remove_dir_all(&scratch);
        let actual = read_all(&target);

        // A type that derives `TS` but is missing from `roots!` would be neither
        // generated nor checked.
        let derived = include_str!("lib.rs")
            .lines()
            .filter(|l| l.trim() == "#[cfg_attr(test, derive(ts_rs::TS))]")
            .count();
        assert_eq!(
            derived,
            roots.len(),
            "every type deriving ts_rs::TS must be named in roots!: {roots:?}"
        );

        if std::env::var_os("UPDATE_BINDINGS").is_some() {
            for name in actual.keys().filter(|n| !expected.contains_key(*n)) {
                std::fs::remove_file(target.join(name)).unwrap();
            }
            for (name, text) in &expected {
                if actual.get(name) != Some(text) {
                    let file = target.join(name);
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    std::fs::write(file, text).unwrap();
                }
            }
            return;
        }

        let mut problems = Vec::new();
        for (name, text) in &expected {
            match actual.get(name) {
                None => problems.push(format!("{name}: missing")),
                Some(have) if have != text => problems.push(format!("{name}: differs")),
                Some(_) => {}
            }
        }
        for name in actual.keys().filter(|n| !expected.contains_key(*n)) {
            problems.push(format!("{name}: generated by no type (orphan)"));
        }
        assert!(
            problems.is_empty(),
            "TypeScript bindings out of date:\n  {}\nrun: UPDATE_BINDINGS=1 cargo test -p veloce-proto bindings",
            problems.join("\n  ")
        );
    }
}
