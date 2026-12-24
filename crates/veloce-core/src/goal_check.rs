//! The reviewer of a goal: a model that reads what was asked and what was done,
//! and says whether the goal is reached, or what is missing.

// Until the turns call it.
#![allow(dead_code)]

/// What the reviewer found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Every part of the goal is done and shown.
    Done,
    /// Something is missing: `Check::reason` names it.
    Continue,
    /// Nothing can go on without the human or something outside.
    Wait,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    pub outcome: Outcome,
    /// One sentence, in the language of the human.
    pub reason: String,
}
