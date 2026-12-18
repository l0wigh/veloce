//! Plan mode: the bot reads and proposes, and the server, not the bot, keeps it
//! from changing anything. Two protections: the tools offered, and the check of
//! each call, which comes before every rule of permission.

use veloce_policy::{Access, Policy};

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
