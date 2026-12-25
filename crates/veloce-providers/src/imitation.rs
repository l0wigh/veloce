//! Models that read the history as text (`claude_code::content`) sometimes
//! write its elements themselves: a tool call that nothing runs, or even its
//! result. Such text neither reaches the interfaces nor the history.

use async_stream::try_stream;
use futures::StreamExt;

use crate::{Chunk, ChunkStream};

/// The names of the elements, as written in the history and as
/// `claude_code::escape` leaves them.
const PREFIXES: [&str; 2] = ["veloce:", "veloce_:"];
const BREAKS: [&str; 3] = ["<br>", "<br/>", "<br />"];

/// What to do with a `<` outside code.
#[derive(Debug, PartialEq)]
enum Found {
    /// Not decided before more text comes.
    More,
    /// This many bytes are ordinary text.
    Keep(usize),
    /// This many bytes are left out, and the text goes on.
    Skip(usize),
    /// Nothing is kept from here.
    Cut { call: bool },
}

/// Cuts a text, given in pieces, at the first element of the history it
/// imitates. Elements quoted as Markdown code are kept.
#[derive(Default)]
struct Filter {
    held: String,
    code: Code,
    /// Something visible was kept.
    kept: bool,
    /// After the opening of the answer itself: its first line break goes too.
    opened: bool,
    cut: bool,
    /// What was cut is a call or its result.
    call: bool,
}

impl Filter {
    fn push(&mut self, text: &str) -> String {
        if self.cut {
            return String::new();
        }
        self.held.push_str(text);
        self.scan(false)
    }

    /// The end of a text: what was held back is decided.
    fn flush(&mut self) -> String {
        let out = self.scan(true);
        self.code = Code::default();
        out
    }

    fn scan(&mut self, end: bool) -> String {
        let held = std::mem::take(&mut self.held);
        let mut out = String::new();
        let mut at = 0;
        while let Some(c) = held[at..].chars().next() {
            let mut taken = c.len_utf8();
            if c == '<' && !self.code.inside() {
                match find(&held[at..], end, !self.kept) {
                    Found::More => {
                        self.held = held[at..].to_owned();
                        break;
                    }
                    Found::Keep(bytes) => taken = bytes,
                    Found::Skip(bytes) => {
                        at += bytes;
                        self.opened = !self.kept;
                        continue;
                    }
                    Found::Cut { call } => {
                        (self.cut, self.call) = (true, call);
                        break;
                    }
                }
            }
            for c in held[at..at + taken].chars() {
                if self.opened && c.is_whitespace() {
                    continue;
                }
                self.opened = false;
                self.kept |= !c.is_whitespace();
                self.code.read(c);
                out.push(c);
            }
            at += taken;
        }
        out
    }
}

/// `text` starts with `<`; `first`: nothing was kept before it.
fn find(text: &str, end: bool, first: bool) -> Found {
    let breaks = line_breaks(text);
    if breaks > 0 {
        let rest = &text[breaks..];
        // Models leave some before a call: none is kept at the end of a text.
        return match rest.starts_with('<').then(|| find(rest, end, first)) {
            None if !rest.is_empty() => Found::Keep(breaks),
            None if end => Found::Skip(breaks),
            None | Some(Found::More) => Found::More,
            Some(Found::Cut { call }) => Found::Cut { call },
            // The answer itself starts after them.
            Some(Found::Skip(bytes)) => Found::Skip(breaks + bytes),
            Some(Found::Keep(_)) => Found::Keep(breaks),
        };
    }
    let starts = |whole: &str| !end && whole.starts_with(text);
    if BREAKS.iter().any(|b| starts(b)) {
        return Found::More;
    }
    let inner = &text[1..];
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let Some(name) = PREFIXES.iter().find_map(|p| inner.strip_prefix(p)) else {
        let more = !end && PREFIXES.iter().any(|p| p.starts_with(inner));
        return if more { Found::More } else { Found::Keep(1) };
    };
    let length = name
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(name.len());
    if length == name.len() && !end {
        return Found::More;
    }
    // The whole answer in its element: only the tag is too much.
    if first && !closing && &name[..length] == "assistant" {
        return match name.find('>') {
            Some(close) => Found::Skip(text.len() - name.len() + close + 1),
            None if end => Found::Cut { call: false },
            None => Found::More,
        };
    }
    Found::Cut {
        call: name[..length].starts_with("tool"),
    }
}

/// The length of the `<br>` that `text` starts with, spaces between and after
/// them included.
fn line_breaks(text: &str) -> usize {
    let mut rest = text;
    while let Some(after) = BREAKS.iter().find_map(|b| rest.strip_prefix(b)) {
        rest = after.trim_start();
    }
    text.len() - rest.len()
}

/// Where a Markdown text is inside code, read character by character.
struct Code {
    /// Characters of the run being read, and whether it starts its line.
    run: Option<(char, usize, bool)>,
    /// Only spaces and the marks of lists and quotes since the line started.
    blank: bool,
    fence: Option<(char, usize)>,
    /// The line that opened the fence is not over.
    opening: bool,
    inline: Option<usize>,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            run: None,
            blank: true,
            fence: None,
            opening: false,
            inline: None,
        }
    }
}

impl Code {
    fn inside(&mut self) -> bool {
        self.settle();
        self.fence.is_some() || self.inline.is_some()
    }

    fn read(&mut self, c: char) {
        if matches!(c, '`' | '~') {
            match &mut self.run {
                Some((of, length, _)) if *of == c => *length += 1,
                _ => {
                    self.settle();
                    self.run = Some((c, 1, self.blank));
                }
            }
            self.blank = false;
            return;
        }
        self.settle();
        if c == '\n' {
            (self.blank, self.opening, self.inline) = (true, false, None);
        } else {
            self.blank &=
                c.is_whitespace() || matches!(c, '>' | '-' | '*' | '+' | '.' | ')' | '0'..='9');
        }
    }

    /// The run is over: it opens or closes something.
    fn settle(&mut self) {
        let Some((c, length, first)) = self.run.take() else {
            return;
        };
        match (self.fence, self.inline) {
            // A line such as "```a``` b" has code, and opens no block.
            (Some(('`', open)), _) if self.opening && c == '`' => {
                (self.fence, self.opening) = (None, false);
                self.inline = (open != length).then_some(open);
            }
            (Some((of, open)), _) => {
                if first && c == of && length >= open {
                    self.fence = None;
                }
            }
            (None, _) if first && length >= 3 => {
                (self.fence, self.opening) = (Some((c, length)), true);
            }
            (None, Some(open)) => {
                if c == '`' && length == open {
                    self.inline = None;
                }
            }
            (None, None) => self.inline = (c == '`').then_some(length),
        }
    }
}

/// `text` without what it imitates.
pub(crate) fn clean(text: &str) -> String {
    let mut filter = Filter::default();
    let mut out = filter.push(text);
    out.push_str(&filter.flush());
    out
}

/// The same stream without what its text imitates; [`Chunk::Imitated`] comes
/// before the end if that was a call.
pub(crate) fn guard(mut stream: ChunkStream) -> ChunkStream {
    Box::pin(try_stream! {
        let mut filter = Filter::default();
        while let Some(chunk) = stream.next().await {
            let text = match &chunk {
                Ok(Chunk::Text(text)) => filter.push(text),
                Ok(Chunk::ReasoningDelta(_) | Chunk::Warning(_)) => String::new(),
                _ => filter.flush(),
            };
            if !text.is_empty() {
                yield Chunk::Text(text);
            }
            match chunk? {
                Chunk::Text(_) => {}
                done @ Chunk::Done { .. } => {
                    if filter.call {
                        yield Chunk::Imitated;
                    }
                    yield done;
                }
                other => yield other,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is kept of `text`, and whether a call was cut: the same however
    /// the text is cut in pieces.
    fn kept(text: &str) -> (String, bool) {
        let read = |pieces: &[&str]| {
            let mut filter = Filter::default();
            let mut out: String = pieces.iter().map(|p| filter.push(p)).collect();
            out.push_str(&filter.flush());
            (out, filter.call)
        };
        let whole = read(&[text]);
        for (at, _) in text.char_indices() {
            let (a, b) = text.split_at(at);
            assert_eq!(read(&[a, b]), whole, "cut at {at}");
        }
        let each: Vec<&str> = text.split_inclusive(|_| true).collect();
        assert_eq!(read(&each), whole, "character by character");
        assert_eq!(clean(text), whole.0);
        whole
    }

    fn cut(text: &str) -> (String, bool) {
        (text.into(), true)
    }

    fn whole(text: &str) {
        assert_eq!(kept(text), (text.into(), false));
    }

    #[test]
    fn the_cases_seen_are_cut() {
        assert_eq!(
            kept(
                "Je lis.\n<br>\n<veloce:tool_call id=\"toolu_placeholder\" name=\"noop\">\n</veloce:tool_call>"
            ),
            cut("Je lis.\n")
        );
        // A call, the end of the answer, then a result that was made up.
        assert_eq!(
            kept(
                "Je regarde ✓\n<veloce:tool_call id=\"e\" name=\"shell\">\n{\"command\":\"ls\"}\n</veloce:tool_call>\n</veloce:assistant><veloce:tool_result call_id=\"e\">\nfound\n</veloce:tool_result>\nDone."
            ),
            cut("Je regarde ✓\n")
        );
        // As the history shows one that was already there.
        assert_eq!(kept("<veloce_:tool_call id=\"e\">{}"), cut(""));
        assert_eq!(kept("Sure.\n<br>"), ("Sure.\n".into(), false));
        assert_eq!(kept("Sure.<br/>\n<br />\n"), ("Sure.".into(), false));
    }

    #[test]
    fn a_block_of_code_in_a_numbered_list_is_kept() {
        whole("1. ```xml\n   <veloce:tool_call id=\"a\">\n   ```\nDone");
        whole("2) ~~~\n   <veloce:tool_call id=\"a\">\n   ~~~\nDone");
        whole("3 ```a``` b\nDone");
    }

    #[test]
    fn an_answer_in_its_element_after_a_line_break_is_kept() {
        assert_eq!(
            kept("<br>\n<veloce:assistant>\nHello"),
            ("Hello".into(), false)
        );
    }

    #[test]
    fn an_answer_in_its_element_is_kept_and_what_follows_is_not() {
        let answer =
            "<veloce:assistant>\nHello\n</veloce:assistant>\n<veloce:user>\nThanks\n</veloce:user>";
        assert_eq!(kept(answer), ("Hello\n".into(), false));
        assert_eq!(
            kept("<veloce:assistant>\n<veloce:tool_call id=\"a\">"),
            cut("")
        );
    }

    #[test]
    fn quoted_as_code_it_is_kept() {
        whole("The tag `<veloce:tool_call>` and ``a ` <veloce:user>`` are text.");
        whole("```xml\n<veloce:tool_call id=\"a\">\n</veloce:tool_call>\n<br>\n```\nEnd");
        whole("- one:\n  ~~~\n  ```\n  <veloce:user>\n  ~~~\n");
        whole("> ```\n> <veloce:user>\n> ```");
        whole("```a``` then `<veloce:user>`");
        // Closed, or on another line, code protects nothing.
        assert_eq!(
            kept("```\na\n```\n<veloce:tool_call>"),
            cut("```\na\n```\n")
        );
        assert_eq!(kept("```a``` b\n<veloce:tool_call>"), cut("```a``` b\n"));
        assert_eq!(
            kept("one ` alone\n<veloce:tool_call>"),
            cut("one ` alone\n")
        );
    }

    #[test]
    fn ordinary_text_is_untouched() {
        whole("");
        whole("a < b, <veloce dir>/env, <vel, </p>, Vec<String> and x<");
        whole("one<br>two\n<br>\n\nthree <b>four</b>");
        whole("one<br> <i>two</i><");
        whole("  \n indented ~ `");
    }

    #[tokio::test]
    async fn a_stream_says_that_a_call_was_imitated() {
        let done = || Chunk::Done {
            usage: Default::default(),
            stop_reason: None,
        };
        let through = async |chunks: Vec<Chunk>| -> Vec<Chunk> {
            let stream = futures::stream::iter(chunks.into_iter().map(Ok));
            guard(Box::pin(stream)).map(Result::unwrap).collect().await
        };
        let text = |t: &str| Chunk::Text(t.into());
        // Cut for the rest of the message, after a thought too.
        let thought = Chunk::Reasoning(Default::default());
        assert_eq!(
            through(vec![
                text("Yes <velo"),
                text("ce:tool_call id=\"a\">"),
                thought.clone(),
                text("made up"),
                done()
            ])
            .await,
            [text("Yes "), thought, Chunk::Imitated, done()]
        );
        // What was held back is not lost, and comes before what follows it.
        let call = Chunk::ToolCall(veloce_proto::ToolCall {
            id: "a".into(),
            name: "read".into(),
            arguments: serde_json::json!({}),
        });
        assert_eq!(
            through(vec![text("a <"), call.clone(), done()]).await,
            [text("a "), text("<"), call, done()]
        );
        // Nor by an error.
        let failed = futures::stream::iter([
            Ok(text("a <")),
            Err(crate::ProviderError::Stream("broken".into())),
        ]);
        let seen: Vec<_> = guard(Box::pin(failed)).collect().await;
        assert!(matches!(&seen[1], Ok(Chunk::Text(t)) if t == "<"));
        assert!(seen[2].is_err() && seen.len() == 3);
    }
}
