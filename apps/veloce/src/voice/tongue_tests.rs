use super::Tongue::{English, French};
use super::*;

fn parts(text: &str) -> Vec<(Tongue, String)> {
    split(text)
}

#[test]
fn one_language_keeps_the_text_as_it_is() {
    for (text, tongue) in [
        ("Bonjour Thomas, les tests sont verts.", French),
        ("The tests are green. I will push them.", English),
        ("Il a dit « oui ».", French),
    ] {
        assert_eq!(parts(text), [(tongue, text.to_owned())]);
    }
}

#[test]
fn in_doubt_french() {
    for text in ["OK.", "Paris 2026", "Veloce", "", "…"] {
        assert!(parts(text).iter().all(|(t, _)| *t == French), "{text}");
    }
}

#[test]
fn an_english_quote_is_cut_out_of_a_french_sentence() {
    assert_eq!(
        parts("Le message dit « the file is not here » et c'est tout."),
        [
            (French, "Le message dit".to_owned()),
            (English, "the file is not here".to_owned()),
            (French, "et c'est tout.".to_owned()),
        ]
    );
}

#[test]
fn sentences_of_one_language_go_together() {
    assert_eq!(
        parts("Voici le texte. Il est court. This is the end. We are done."),
        [
            (French, "Voici le texte. Il est court.".to_owned()),
            (English, "This is the end. We are done.".to_owned()),
        ]
    );
}

#[test]
fn a_typographic_apostrophe_reads_like_a_straight_one() {
    assert_eq!(parts("It’s what you’ve got.")[0].0, English);
    assert_eq!(parts("J’ai l’idée.")[0].0, French);
}
