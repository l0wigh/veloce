//! Plan mode: the bot reads and proposes, and the server, not the bot, keeps it
//! from changing anything. Two protections: the tools offered, and the check of
//! each call, which comes before every rule of permission.

use std::sync::Arc;

use serde_json::json;
use veloce_memory::Store;
use veloce_policy::{Access, Policy};
use veloce_proto::{PlanState, ToolDef};

pub(crate) const PRESENT: &str = "present_plan";
pub(crate) const DONE: &str = "plan_done";

/// Where the plan of the conversation is kept. Only the bot of a conversation
/// has one: the bots it calls on and its copies do not.
#[derive(Clone)]
pub(crate) struct Slot {
    store: Arc<Store>,
    conversation: i64,
}

impl Slot {
    pub fn new(store: Arc<Store>, conversation: i64) -> Self {
        Self {
            store,
            conversation,
        }
    }

    /// Read again each time: the human changes it from outside the turn.
    pub fn get(&self) -> Option<PlanState> {
        self.store.plan_state(self.conversation).ok().flatten()
    }

    pub fn change(
        &self,
        change: impl FnOnce(Option<PlanState>) -> Result<Option<PlanState>, String>,
    ) -> Result<Option<PlanState>, String> {
        self.store.change_plan_state(self.conversation, change)
    }
}

/// `present_plan`, offered in plan mode only.
pub(crate) fn present_def() -> ToolDef {
    ToolDef {
        name: PRESENT.into(),
        description: "Present your plan to the user, once, when you have explored enough. It \
                      is saved in a file of the project and shown to the user, who can approve \
                      it or ask for changes. Your turn ends here."
            .into(),
        schema: json!({"type": "object", "properties": {
            "title": {"type": "string", "description": "short title"},
            "plan": {"type": "string", "description": "the plan, in Markdown (20000 characters at most)"},
        }, "required": ["title", "plan"]}),
    }
}

/// `plan_done`, offered while an approved plan is in progress.
pub(crate) fn done_def() -> ToolDef {
    ToolDef {
        name: DONE.into(),
        description: "Report on the approved plan: what is done, what is not, how it was \
                      checked, what remains. It closes nothing: the user decides whether the \
                      plan is finished. Your turn ends here."
            .into(),
        schema: json!({"type": "object", "properties": {
            "report": {"type": "string", "description": "the report, in Markdown (20000 characters at most)"},
        }, "required": ["report"]}),
    }
}

/// Said to the model with each message while a plan is approved or reported;
/// never kept in the history. Only the path: never the content of the plan.
pub(crate) fn progress_note(path: &str) -> String {
    format!(
        "An approved plan is in progress: {path}. Read it again if you need it. When you think \
         every point is done, call `plan_done` with a report; the user decides whether it is \
         finished. If the user wants to stop or abandon the plan, call `plan_done` with a \
         report that says so."
    )
}

/// The only tools offered in plan mode. (`recall` is added by the agent itself.)
pub(crate) const TOOLS: &[&str] = &[
    "read",
    "glob",
    "grep",
    "http_fetch",
    "doc_read",
    "skill_load",
    "memory_search",
    "recall",
    "show_image",
    "shell",
    "job",
    "ask",
    "subagent",
    // Handled by the agent itself, for the bot of the conversation only.
    PRESENT,
];

/// Given back to the model, as written in the spec.
pub(crate) const REFUSED: &str =
    "Refused: plan mode is on, nothing can be changed. Put it in the plan instead.";

/// Said to the model with the message of the human; never kept in the history.
pub(crate) const NOTE: &str = "Plan mode is on: you can read and search but not change anything; \
such calls are refused. Explore first, then call `present_plan` once with a plan the user can \
approve as is: goal, what changes in which files, how it will be checked, risks, and the points \
you need the user to settle. Keep it short. Do not ask \"should I proceed?\". If the message is \
only a question, just answer it.";

/// Whether a tool is offered in plan mode.
pub(crate) fn offered(name: &str) -> bool {
    TOOLS.contains(&name)
}

/// Whether a call may go on in plan mode: a tool of the list, and an access
/// that changes nothing. A shell command must be one that only reads.
pub(crate) fn allows(name: &str, access: &Access, policy: &Policy) -> bool {
    offered(name)
        && match access {
            Access::Read(_) | Access::Network(_) | Access::Talk(_) => true,
            Access::Shell(line) => policy.reads_only(line),
            Access::Write(_)
            | Access::Keep(_)
            | Access::Manage(_)
            | Access::Remember(_)
            | Access::Learn(_) => false,
        }
}
