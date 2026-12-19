//! What a tool call gives back to the model.

use rmcp::model::{CallToolResult, ContentBlock};
use veloce_tools::truncate_to;

/// Stands for anything that is not text.
pub const OMITTED: &str = "[image omise]";

/// Text blocks joined, then the result of the call: `isError` makes it an
/// error. Without any text, `structuredContent` is given as JSON. Images,
/// audio and resources are left out. Cut to `max_output` bytes.
pub fn render(result: CallToolResult, max_output: usize) -> Result<String, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut has_text = false;
    for block in &result.content {
        match block {
            ContentBlock::Text(t) => {
                has_text = true;
                parts.push(t.text.clone());
            }
            _ => parts.push(OMITTED.to_string()),
        }
    }
    let mut text = parts.join("\n");
    if !has_text {
        if let Some(value) = &result.structured_content {
            text = value.to_string();
        }
    }
    let text = truncate_to(text, max_output);
    if result.is_error == Some(true) {
        return Err(if text.is_empty() {
            "the tool reported an error".to_string()
        } else {
            text
        });
    }
    Ok(text)
}
