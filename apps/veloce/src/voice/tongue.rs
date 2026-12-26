//! Which language a text is in, to give each part to the engine that says it.
//! A guess from the common words: French when in doubt.

/// A language of Pocket TTS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tongue {
    French,
    English,
}

const ENGLISH: &str = "the is are was were be been and or of to in for with you your i'm i've \
    i'll it's that's don't can't my we they he she his her this that these those what when where \
    who how why have has had will would could should can not hello hi good morning thanks thank \
    please today tomorrow let's there here from about just some more very well yes know think want \
    need going out up by at if do does did it i";
const FRENCH: &str = "le la les un une des du de et est sont était je tu il elle nous vous ils \
    elles ce cette ces que qui quoi dans pour avec sur pas ne plus mon ma mes ton ta tes son sa \
    ses au aux en se si mais ou où donc car bonjour salut merci oui non très bien c'est j'ai \
    d'accord être avoir fait faire tout quand comme voici on y à a";

fn guess(text: &str) -> Tongue {
    let text = text.to_lowercase().replace('’', "'");
    let (mut english, mut french) = (0usize, 0usize);
    for word in text.split(|c: char| !c.is_alphabetic() && c != '\'') {
        if ENGLISH.split_whitespace().any(|w| w == word) {
            english += 1;
        }
        // `l'idée`, `qu'il`: elisions English does not have.
        let elided = word.split_once('\'').is_some_and(|(head, tail)| {
            (matches!(head, "c" | "d" | "j" | "l" | "m" | "n" | "s" | "t" | "qu"))
                && !tail.is_empty()
        });
        if elided || FRENCH.split_whitespace().any(|w| w == word) {
            french += 1;
        }
    }
    french += text
        .chars()
        .filter(|c| "àâçéèêëîïôùûœ".contains(*c))
        .count();
    if english > french {
        Tongue::English
    } else {
        Tongue::French
    }
}

/// The parts of a text, in order, each in one language. It is cut at the quotes
/// and at the ends of sentences; in one language only, it is left as it is.
pub fn split(text: &str) -> Vec<(Tongue, String)> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut end_of_sentence = false;
    for (at, c) in text.char_indices() {
        let quote = matches!(c, '«' | '»' | '“' | '”' | '"');
        if quote || (end_of_sentence && c.is_whitespace()) {
            pieces.push(&text[start..at]);
            start = if quote { at + c.len_utf8() } else { at };
        }
        end_of_sentence = matches!(c, '.' | '!' | '?' | ':' | ';');
    }
    pieces.push(&text[start..]);
    let mut parts: Vec<(Tongue, String)> = Vec::new();
    for piece in pieces {
        let piece = piece.trim();
        if !piece.chars().any(char::is_alphanumeric) {
            continue;
        }
        let tongue = guess(piece);
        match parts.last_mut() {
            Some((last, joined)) if *last == tongue => {
                joined.push(' ');
                joined.push_str(piece);
            }
            _ => parts.push((tongue, piece.to_owned())),
        }
    }
    match parts.as_slice() {
        [] => vec![(Tongue::French, text.to_owned())],
        [(tongue, _)] => vec![(*tongue, text.to_owned())],
        _ => parts,
    }
}

#[cfg(test)]
#[path = "tongue_tests.rs"]
mod tests;
