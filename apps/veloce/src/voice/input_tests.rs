use std::time::Duration;

use super::super::fake::{Fake, serve};
use super::*;

async fn says(status: &str, body: &str) -> Fake {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json");
    serve(
        &head,
        vec![body.as_bytes().to_vec()],
        Duration::from_millis(1),
    )
    .await
}

fn to(fake: &Fake, key: Option<&str>, model: Option<&str>) -> Remote {
    Remote {
        url: format!("{}/v1", fake.url),
        key: key.map(str::to_owned),
        model: model.map(str::to_owned),
    }
}

/// A WAV of `seconds` at 16 kHz.
fn wav(seconds: usize) -> Vec<u8> {
    let mut wav = super::super::fake::wav_header(16_000, 1, 16);
    wav.resize(44 + seconds * 32_000, 0);
    wav
}

/// The value of a field of a multipart form.
fn field(body: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(body).into_owned();
    let after = text.split(&format!("name=\"{name}\"")).nth(1)?.to_owned();
    let value = after.split("\r\n\r\n").nth(1)?;
    Some(value.split("\r\n--").next()?.to_owned())
}

#[tokio::test]
async fn sends_the_audio_and_reads_the_text() {
    let fake = says(
        "200 OK",
        r#"{"text":" Bonjour Thomas,\n comment vas-tu ? \n"}"#,
    )
    .await;
    let http = reqwest::Client::new();
    let remote = to(&fake, Some("secret"), Some("whisper-large-v3-turbo"));
    let audio = wav(1);
    let text = transcribe(&http, &remote, audio.clone(), Some("fr"), false)
        .await
        .unwrap();
    // One line, without the spaces around the pieces.
    assert_eq!(text, "Bonjour Thomas, comment vas-tu ?");
    let asked = fake.asked.lock().unwrap()[0].clone();
    assert!(
        asked.head.starts_with("POST /v1/audio/transcriptions "),
        "{}",
        asked.head
    );
    let head = asked.head.to_ascii_lowercase();
    assert!(head.contains("authorization: bearer secret"));
    assert!(head.contains("content-type: multipart/form-data; boundary="));
    assert_eq!(
        field(&asked.body, "model").unwrap(),
        "whisper-large-v3-turbo"
    );
    assert_eq!(field(&asked.body, "language").unwrap(), "fr");
    assert_eq!(field(&asked.body, "response_format").unwrap(), "json");
    assert!(field(&asked.body, "audio_ctx").is_none(), "only for ours");
    let body = String::from_utf8_lossy(&asked.body);
    assert!(
        body.contains("name=\"file\"; filename=\"speech.wav\""),
        "{body}"
    );
    assert!(body.contains("Content-Type: audio/wav"));
    assert!(asked.body.windows(audio.len()).any(|w| w == audio));
}

#[tokio::test]
async fn our_engine_reads_no_more_than_was_said() {
    let fake = says("200 OK", r#"{"text":"oui"}"#).await;
    let http = reqwest::Client::new();
    let remote = to(&fake, None, None);
    for seconds in [1, 12, 29, 60] {
        transcribe(&http, &remote, wav(seconds), None, true)
            .await
            .unwrap();
    }
    let asked = fake.asked.lock().unwrap().clone();
    assert!(!asked[0].head.to_ascii_lowercase().contains("authorization"));
    assert!(field(&asked[0].body, "language").is_none());
    assert!(field(&asked[0].body, "model").is_none());
    let context = |i: usize| {
        field(&asked[i].body, "audio_ctx")
            .unwrap()
            .parse::<u32>()
            .unwrap()
    };
    // 50 units per second of audio, with a margin; the model has 1500.
    assert_eq!(context(0), 512);
    assert!(
        (12 * 50 + 64..=12 * 50 + 256).contains(&context(1)),
        "{}",
        context(1)
    );
    assert_eq!(context(2), 1500);
    // More than one window: the whole context.
    assert_eq!(context(3), 1500);
}

#[tokio::test]
async fn silence_says_nothing() {
    // What Whisper makes up when nobody speaks.
    for heard in [
        "",
        " [BLANK_AUDIO]",
        "[Musique]",
        "(musique douce)",
        "*bruit de fond*",
        "...",
        "…",
        "♪♪",
        " Sous-titres réalisés par la communauté d'Amara.org",
        "Sous-titrage Société Radio-Canada",
        "Sous-titrage ST' 501",
        "Merci d'avoir regardé cette vidéo !",
        "[BLANK_AUDIO] (silence)",
    ] {
        let body = serde_json::json!({ "text": heard }).to_string();
        let fake = says("200 OK", &body).await;
        let text = transcribe(
            &reqwest::Client::new(),
            &to(&fake, None, None),
            wav(1),
            None,
            true,
        )
        .await
        .unwrap();
        assert_eq!(text, "", "{heard}");
    }
    // But not what a human may say.
    for said in [
        "Merci.",
        "Oui",
        "Ajoute les sous-titres à la vidéo.",
        "Lance le test (le grand) puis [x].",
    ] {
        let body = serde_json::json!({ "text": said }).to_string();
        let fake = says("200 OK", &body).await;
        let text = transcribe(
            &reqwest::Client::new(),
            &to(&fake, None, None),
            wav(1),
            None,
            true,
        )
        .await
        .unwrap();
        assert_eq!(text, said);
    }
}

#[tokio::test]
async fn a_refusal_is_told_without_the_key() {
    let fake = says(
        "401 Unauthorized",
        r#"{"error":{"message":"Invalid API key"}}"#,
    )
    .await;
    let remote = to(&fake, Some("sk-very-secret"), None);
    let error = transcribe(&reqwest::Client::new(), &remote, wav(1), None, false)
        .await
        .unwrap_err();
    let error = format!("{error:#}");
    assert!(
        error.contains("401") && error.contains("Invalid API key"),
        "{error}"
    );
    assert!(!error.contains("sk-very-secret"), "{error}");
    let fake = says("200 OK", "<html>").await;
    assert!(
        transcribe(
            &reqwest::Client::new(),
            &to(&fake, None, None),
            wav(1),
            None,
            false
        )
        .await
        .is_err()
    );
    let nobody = Remote {
        url: "http://127.0.0.1:9/v1".into(),
        key: None,
        model: None,
    };
    assert!(
        transcribe(&reqwest::Client::new(), &nobody, wav(1), None, false)
            .await
            .is_err()
    );
}
