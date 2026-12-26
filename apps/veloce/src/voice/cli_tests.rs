use veloce_core::config::VoiceConfig;
use veloce_proto::{VoiceEngine, VoicePackage, VoiceSide};

use super::*;
use crate::voice::catalog;

#[test]
fn sizes_are_rounded_for_a_human() {
    assert_eq!(megabytes(0), 1);
    assert_eq!(megabytes(1_400_000), 1);
    assert_eq!(megabytes(1_500_000), 2);
    assert_eq!(megabytes(92_182_293), 92);
}

#[test]
fn the_status_names_what_can_be_installed() {
    let root = std::env::temp_dir().join(format!("veloce-voice-cli-{}", std::process::id()));
    let voice = VoiceConfig {
        input: VoiceSide {
            engine: VoiceEngine::Openai,
            url: Some("https://api.example.org/v1".into()),
            api_key_env: Some("SOME_KEY".into()),
            model: Some("whisper-x".into()),
            ..VoiceSide::default()
        },
        output: VoiceSide {
            voice: Some("jean".into()),
            ..VoiceSide::default()
        },
    };
    let text = describe(&root, &voice, true);
    for id in catalog::ALL {
        let size = megabytes(catalog::package(id).size()).to_string();
        let line = text
            .lines()
            .find(|l| l.split_whitespace().any(|w| w == catalog::slug(id)))
            .unwrap_or_else(|| panic!("{} is missing in:\n{text}", catalog::slug(id)));
        assert!(line.contains(catalog::name(id)), "{line}");
        assert!(line.contains(&size), "{line}");
        assert!(line.contains(&veloce_i18n::t!("voice.absent")), "{line}");
    }
    assert!(text.contains("https://api.example.org/v1") && text.contains("whisper-x"));
    assert!(text.contains("jean"));
    // Nothing is created by looking.
    assert!(!root.exists());
    let text = describe(&root, &voice, false);
    assert!(
        text.contains(&veloce_i18n::t!("voice.unsupported")),
        "{text}"
    );
}

#[test]
fn an_unknown_package_is_refused_by_name() {
    for refused in [install("vosk"), remove("vosk")] {
        let error = format!("{:#}", refused.unwrap_err());
        assert!(error.contains("vosk"), "{error}");
        for id in catalog::ALL {
            assert!(error.contains(catalog::slug(id)), "{error}");
        }
    }
    assert_eq!(catalog::from_slug("pocket"), Some(VoicePackage::Pocket));
}
