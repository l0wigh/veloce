//! Two windows change the same bot: what each one changed is kept, told from
//! what it only sent back as it had read it.

use veloce_i18n::t;
use veloce_proto::BotSpec;

/// Settings changed on both sides, each its own way. Nothing was written.
#[derive(Debug, PartialEq)]
pub struct Conflict(pub Vec<&'static str>);

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&t!("setup.web.conflict", fields = self.0.join(", ")))
    }
}

impl std::error::Error for Conflict {}

/// The value to keep; `None` when both sides changed it, differently.
pub fn pick<T: PartialEq>(base: T, mine: T, now: T) -> Option<T> {
    if mine == base || mine == now {
        Some(now)
    } else if now == base {
        Some(mine)
    } else {
        None
    }
}

/// Item by item: what one side added or removed holds, whatever the other did.
fn list(base: &[String], mine: &[String], now: &[String]) -> Vec<String> {
    let kept = now.iter().filter(|x| mine.contains(x) || !base.contains(x));
    let added = mine
        .iter()
        .filter(|x| !base.contains(x) && !now.contains(x));
    kept.chain(added).cloned().collect()
}

/// `now` with what `mine` changed since `base`, and the settings in conflict,
/// left as in `now`. The name, the parent and the cron jobs are those of `now`.
pub fn merge(base: &BotSpec, mine: &BotSpec, now: &BotSpec) -> (BotSpec, Vec<&'static str>) {
    let mut merged = now.clone();
    let mut conflicts = Vec::new();
    // These have no meaning apart from their provider.
    let ai = |s: &BotSpec| {
        (
            s.provider.clone(),
            s.model.clone(),
            s.light_model.clone(),
            s.judge_model.clone(),
            s.context_window,
        )
    };
    match pick(ai(base), ai(mine), ai(now)) {
        Some(ai) => {
            (
                merged.provider,
                merged.model,
                merged.light_model,
                merged.judge_model,
                merged.context_window,
            ) = ai;
        }
        None => conflicts.push("model"),
    }
    macro_rules! each {
        ($($field:ident),*) => {$(
            match pick(&base.$field, &mine.$field, &now.$field) {
                Some(value) => merged.$field = value.clone(),
                None => conflicts.push(stringify!($field)),
            }
        )*};
    }
    each!(
        persona,
        max_tokens,
        policy,
        can_create_bots,
        reflect_every,
        reasoning,
        role,
        voice,
        appearance
    );
    merged.tools = list(&base.tools, &mine.tools, &now.tools);
    merged.mcp = list(&base.mcp, &mine.mcp, &now.mcp);
    (merged, conflicts)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn bot() -> BotSpec {
        serde_json::from_value(json!({
            "name": "a", "provider": "p", "model": "m",
            "tools": ["read", "shell"], "policy": "auto", "mcp": ["one"],
        }))
        .unwrap()
    }

    fn with(change: impl FnOnce(&mut BotSpec)) -> BotSpec {
        let mut bot = bot();
        change(&mut bot);
        bot
    }

    #[test]
    fn each_side_keeps_what_it_changed() {
        let mine = with(|b| {
            b.role = Some("Dev".into());
            b.tools = vec!["read".into(), "shell".into(), "grep".into()];
        });
        let now = with(|b| {
            b.max_tokens = Some(9);
            b.tools = vec!["read".into(), "glob".into()];
            b.mcp = Vec::new();
        });
        let (merged, conflicts) = merge(&bot(), &mine, &now);
        assert!(conflicts.is_empty());
        let expected = with(|b| {
            b.role = Some("Dev".into());
            b.max_tokens = Some(9);
            // `shell` and the server, removed elsewhere, do not come back.
            b.tools = vec!["read".into(), "glob".into(), "grep".into()];
            b.mcp = Vec::new();
        });
        assert_eq!(merged, expected);
    }

    #[test]
    fn the_same_change_on_both_sides_is_no_conflict() {
        let both = with(|b| {
            b.model = "n".into();
            b.tools.clear();
        });
        assert_eq!(merge(&bot(), &both, &both), (both.clone(), Vec::new()));
        assert_eq!(merge(&bot(), &bot(), &both), (both.clone(), Vec::new()));
        assert_eq!(merge(&bot(), &both, &bot()), (both, Vec::new()));
    }

    #[test]
    fn a_setting_changed_two_ways_is_a_conflict_and_the_models_are_one() {
        let mine = with(|b| {
            b.model = "n".into();
            b.role = Some("Dev".into());
        });
        let now = with(|b| {
            b.light_model = Some("small".into());
            b.role = Some("Cook".into());
        });
        let (merged, conflicts) = merge(&bot(), &mine, &now);
        assert_eq!(conflicts, ["model", "role"]);
        assert_eq!(merged, now);
    }
}
