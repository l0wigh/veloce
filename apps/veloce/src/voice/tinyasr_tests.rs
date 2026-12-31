use super::*;

/// A WAV of 16 kHz, mono, `bits` bits, with a chunk of an odd size before the sound.
fn wav(bits: u8, sound: &[i16]) -> Vec<u8> {
    let mut wav =
        b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0".to_vec();
    wav.extend([bits, 0]);
    wav.extend(b"LIST\x03\0\0\0abc\0data");
    wav.extend((sound.len() as u32 * 2).to_le_bytes());
    wav.extend(sound.iter().flat_map(|s| s.to_le_bytes()));
    wav
}

#[test]
fn reads_the_sound_of_a_call_and_nothing_else() {
    assert_eq!(
        samples(&wav(16, &[0, -32768, 16384])).unwrap(),
        [0.0, -1.0, 0.5]
    );
    assert!(samples(&wav(16, &[])).unwrap().is_empty());
    let whole = wav(16, &[1, 2, 3]);
    // Cut anywhere: an error or less sound, never a panic.
    for end in 0..whole.len() {
        let _ = samples(&whole[..end]);
    }
    assert!(samples(&wav(8, &[1])).is_err());
    assert!(samples(b"not a sound at all").is_err());
}

#[test]
fn hears_the_languages_of_its_models() {
    for language in ["fr", "en", "de", "es", "it", "pt"] {
        assert!(hears(language), "{language}");
    }
    for language in ["", "nl", "fr-FR", "../fr"] {
        assert!(!hears(language), "{language}");
    }
}

#[tokio::test]
async fn an_error_is_told_and_does_not_end_it() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let dir = std::env::temp_dir().join("veloce-tinyasr-nothing");
    let loaded = Mutex::default();
    tokio::spawn(serve(listener, Arc::new(Ears { dir, loaded })));
    let http = reqwest::Client::new();
    for (path, body, why) in [
        ("/transcribe?language=nl", wav(16, &[0]), "`nl`"),
        ("/transcribe", wav(16, &[0]), "language"),
        ("/transcribe?language=fr", b"noise".to_vec(), "WAV"),
        // Its files are gone.
        ("/transcribe?language=fr", wav(16, &[0]), "fr-de.tzf"),
        ("/load?language=en", Vec::new(), "en-es-it-pt.tzf"),
    ] {
        let answer = http.post(format!("{url}{path}")).body(body).send().await;
        let answer = answer.unwrap();
        assert_eq!(answer.status(), 400, "{path}");
        let json: serde_json::Value = answer.json().await.unwrap();
        assert!(json["error"].as_str().unwrap().contains(why), "{json}");
    }
    let nothing = http.get(format!("{url}/health")).send().await.unwrap();
    assert_eq!(nothing.status(), 404);
}
