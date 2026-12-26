use std::time::{Duration, Instant};

use futures::StreamExt;

use super::super::fake::{Fake, serve, wav_header};
use super::*;

const WAV: &str = "HTTP/1.1 200 OK\r\nContent-Type: audio/wav";

fn samples(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn pocket(fake: &Fake) -> Speaker {
    Speaker::Pocket {
        url: fake.url.clone(),
        voice_url: None,
    }
}

async fn all(speech: Speech) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pcm = speech.pcm;
    while let Some(piece) = pcm.next().await {
        let piece = piece.unwrap();
        assert!(piece.len() % 2 == 0, "whole samples only");
        out.extend_from_slice(&piece);
    }
    out
}

#[tokio::test]
async fn pocket_gets_a_form_and_its_header_is_taken_off() {
    let sound = samples(&[1, -2, 300, -400, 5, 6]);
    let mut wav = wav_header(24_000, 1, 16);
    wav.extend_from_slice(&sound);
    // Cut anywhere: in the header, and in the middle of a sample.
    let pieces = vec![wav[..10].to_vec(), wav[10..47].to_vec(), wav[47..].to_vec()];
    let fake = serve(WAV, pieces, Duration::from_millis(5)).await;
    let text = "Ça va ? 100 % & plus";
    let speech = speak(&reqwest::Client::new(), &pocket(&fake), text)
        .await
        .unwrap();
    assert_eq!(speech.rate, 24_000);
    assert_eq!(all(speech).await, sound);
    let asked = fake.asked.lock().unwrap()[0].clone();
    assert!(asked.head.starts_with("POST /tts "), "{}", asked.head);
    let head = asked.head.to_ascii_lowercase();
    assert!(head.contains("application/x-www-form-urlencoded"), "{head}");
    let body = String::from_utf8(asked.body).unwrap();
    assert!(body.starts_with("text="), "{body}");
    assert!(
        body.contains("%C3%87a+va+%3F") || body.contains("%C3%87a%20va%20%3F"),
        "{body}"
    );
    assert!(body.contains("100+%25+%26+plus") || body.contains("100%20%25%20%26%20plus"));
}

#[tokio::test]
async fn openai_gets_json() {
    let mut wav = wav_header(48_000, 2, 16);
    // Two channels: their mean.
    wav.extend_from_slice(&samples(&[100, 300, -10, -30, 32_767, 32_767]));
    let fake = serve(WAV, vec![wav], Duration::from_millis(1)).await;
    let by = Speaker::Openai {
        to: Remote {
            url: format!("{}/v1", fake.url),
            key: Some("secret".into()),
            model: Some("tts-1".into()),
        },
        voice: Some("nova".into()),
    };
    let speech = speak(&reqwest::Client::new(), &by, "Bonjour")
        .await
        .unwrap();
    assert_eq!(speech.rate, 48_000);
    assert_eq!(all(speech).await, samples(&[200, -20, 32_767]));
    let asked = fake.asked.lock().unwrap()[0].clone();
    assert!(asked.head.starts_with("POST /v1/audio/speech "));
    assert!(
        asked
            .head
            .to_ascii_lowercase()
            .contains("authorization: bearer secret")
    );
    let body: serde_json::Value = serde_json::from_slice(&asked.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "input": "Bonjour", "model": "tts-1", "voice": "nova", "response_format": "wav"
        })
    );
}

#[tokio::test]
async fn other_chunks_of_a_wav_are_skipped() {
    let plain = wav_header(22_050, 1, 16);
    let mut wav = plain[..36].to_vec();
    wav.extend_from_slice(b"LIST\x05\x00\x00\x00INFO!\x00"); // Odd: padded.
    wav.extend_from_slice(b"data\x04\x00\x00\x00");
    wav.extend_from_slice(&samples(&[7, 8]));
    // After the sound, of a known length: not sound.
    wav.extend_from_slice(b"LIST\x04\x00\x00\x00abcd");
    let fake = serve(WAV, vec![wav], Duration::from_millis(1)).await;
    let speech = speak(&reqwest::Client::new(), &pocket(&fake), "a")
        .await
        .unwrap();
    assert_eq!(speech.rate, 22_050);
    assert_eq!(all(speech).await, samples(&[7, 8]));
}

#[tokio::test]
async fn the_sound_comes_as_it_is_made() {
    let mut pieces = vec![wav_header(24_000, 1, 16)];
    pieces.extend((0..20).map(|_| vec![0u8; 960]));
    let fake = serve(WAV, pieces, Duration::from_millis(50)).await;
    let start = Instant::now();
    let mut speech = speak(&reqwest::Client::new(), &pocket(&fake), "a")
        .await
        .unwrap();
    speech.pcm.next().await.unwrap().unwrap();
    assert!(
        start.elapsed() < Duration::from_millis(600),
        "{:?}",
        start.elapsed()
    );
    // Nobody listens any more: the engine is told by the closed connection.
    drop(speech);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(*fake.dropped.lock().unwrap(), 1);
}

#[tokio::test]
async fn failures_are_told() {
    let http = reqwest::Client::new();
    let refused = "HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain";
    let fake = serve(
        refused,
        vec![b"out of memory".to_vec()],
        Duration::from_millis(1),
    )
    .await;
    let error = speak(&http, &pocket(&fake), "a").await.err().unwrap();
    let error = format!("{error:#}");
    assert!(
        error.contains("500") && error.contains("out of memory"),
        "{error}"
    );
    // Not a WAV, a format nobody plays, or a header cut short.
    let mut floats = wav_header(24_000, 1, 32);
    floats.extend_from_slice(&[0; 8]);
    for body in [
        b"<html>not a sound, really not</html>________".to_vec(),
        floats,
        b"RIFF".to_vec(),
    ] {
        let fake = serve(WAV, vec![body], Duration::from_millis(1)).await;
        assert!(speak(&http, &pocket(&fake), "a").await.is_err());
    }
}

#[tokio::test]
async fn a_voice_is_told_by_its_address() {
    let mut wav = wav_header(24_000, 1, 16);
    wav.extend_from_slice(&samples(&[1]));
    let fake = serve(WAV, vec![wav], Duration::from_millis(1)).await;
    let by = Speaker::Pocket {
        url: fake.url.clone(),
        voice_url: Some("http://127.0.0.1:1/pocket/jean.safetensors".into()),
    };
    let speech = speak(&reqwest::Client::new(), &by, "a").await.unwrap();
    all(speech).await;
    let body = String::from_utf8(fake.asked.lock().unwrap()[0].body.clone()).unwrap();
    assert_eq!(
        body,
        "text=a&voice_url=http%3A%2F%2F127.0.0.1%3A1%2Fpocket%2Fjean.safetensors"
    );
}

#[tokio::test]
async fn parts_follow_each_other_in_one_sound() {
    let mut parts = Vec::new();
    let mut fakes = Vec::new();
    for value in [1i16, 2, 3] {
        // The header comes alone: what follows is still awaited.
        let pieces = vec![wav_header(24_000, 1, 16), samples(&[value, value])];
        let fake = serve(WAV, pieces, Duration::from_millis(20)).await;
        parts.push((pocket(&fake), format!("part {value}")));
        fakes.push(fake);
    }
    let speech = speak_all(&reqwest::Client::new(), parts).await.unwrap();
    assert_eq!(speech.rate, 24_000);
    assert_eq!(all(speech).await, samples(&[1, 1, 2, 2, 3, 3]));
}

#[tokio::test]
async fn a_later_part_that_fails_ends_the_sound_with_an_error() {
    let mut wav = wav_header(24_000, 1, 16);
    wav.extend_from_slice(&samples(&[1]));
    let good = serve(WAV, vec![wav], Duration::from_millis(1)).await;
    let mut other = wav_header(16_000, 1, 16);
    other.extend_from_slice(&samples(&[2]));
    let other = serve(WAV, vec![other], Duration::from_millis(1)).await;
    let parts = vec![(pocket(&good), "a".into()), (pocket(&other), "b".into())];
    let mut pcm = speak_all(&reqwest::Client::new(), parts).await.unwrap().pcm;
    assert_eq!(pcm.next().await.unwrap().unwrap(), samples(&[1]));
    assert!(pcm.next().await.unwrap().is_err(), "another rate");
    assert!(pcm.next().await.is_none());
}
