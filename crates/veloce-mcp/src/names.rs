//! The names the model sees: `mcp__<server>__<tool>`.

use std::collections::HashSet;
use std::fmt::Write;

use sha2::{Digest, Sha256};

/// Longest tool name the providers accept.
pub const NAME_MAX: usize = 64;
/// Hex digits of the hash that ends a name that was cut.
const HASH_LEN: usize = 6;

/// `mcp__<server>__<tool>`, with the tool name cleaned to `[a-zA-Z0-9_-]`.
/// Beyond [`NAME_MAX`] characters the name is cut and ends with a short hash of
/// the original names, so two long names that begin alike stay apart.
pub fn model_name(server: &str, tool: &str) -> String {
    let clean: String = tool
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = format!("mcp__{server}__{clean}");
    if name.len() <= NAME_MAX {
        return name;
    }
    let digest = Sha256::digest(format!("{server}\0{tool}"));
    let mut hash = String::new();
    for byte in digest.iter().take(HASH_LEN.div_ceil(2)) {
        let _ = write!(hash, "{byte:02x}");
    }
    hash.truncate(HASH_LEN);
    // All characters are ASCII here: cutting by bytes is safe.
    format!("{}_{hash}", &name[..NAME_MAX - HASH_LEN - 1])
}

/// What the server lists, once named: the tools kept and the ones set aside
/// because their name was already taken.
#[derive(Debug, Default, PartialEq)]
pub struct Named {
    /// `(name given to the model, original name)`.
    pub kept: Vec<(String, String)>,
    /// One line per tool set aside.
    pub warnings: Vec<String>,
}

/// Names `originals` (in the server's order). The first tool to take a name
/// keeps it; a later one with the same name is set aside and reported.
pub fn name_all<'a>(server: &str, originals: impl IntoIterator<Item = &'a str>) -> Named {
    let mut named = Named::default();
    let mut taken: HashSet<String> = HashSet::new();
    for original in originals {
        let name = model_name(server, original);
        if taken.insert(name.clone()) {
            named.kept.push((name, original.to_string()));
        } else {
            named.warnings.push(format!(
                "{server}: tool `{original}` ignored, its name `{name}` is already taken"
            ));
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_name_is_prefixed() {
        assert_eq!(
            model_name("github", "create_issue"),
            "mcp__github__create_issue"
        );
    }

    #[test]
    fn odd_characters_become_underscores() {
        assert_eq!(model_name("s", "a.b c/é"), "mcp__s__a_b_c__");
    }

    #[test]
    fn a_long_name_is_cut_to_64_with_a_hash() {
        let a = model_name("github", &"x".repeat(100));
        let b = model_name("github", &format!("{}y", "x".repeat(99)));
        assert_eq!(a.len(), NAME_MAX);
        assert_eq!(b.len(), NAME_MAX);
        assert_ne!(a, b);
        assert!(a.starts_with("mcp__github__xxx"));
        // Stable from one call to the next.
        assert_eq!(a, model_name("github", &"x".repeat(100)));
        // Exactly 64 is left alone.
        let exact = "t".repeat(NAME_MAX - "mcp__github__".len());
        assert_eq!(model_name("github", &exact).len(), NAME_MAX);
        assert!(model_name("github", &exact).ends_with("tttt"));
    }

    #[test]
    fn the_second_tool_of_a_name_is_set_aside() {
        let named = name_all("s", ["a.b", "a_b", "other"]);
        let kept: Vec<&str> = named.kept.iter().map(|(_, o)| o.as_str()).collect();
        assert_eq!(kept, ["a.b", "other"]);
        assert_eq!(named.warnings.len(), 1);
        assert!(named.warnings[0].contains("`a_b`"));
    }
}
