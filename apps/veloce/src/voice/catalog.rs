//! The local engines that Veloce knows: frozen versions, with the size and the
//! SHA-256 of each file. Nothing of it comes from a client.
//!
//! Whisper: whisper.cpp (MIT) and the `base` model of OpenAI (MIT). Pocket TTS:
//! program (MIT), model and voices (CC BY 4.0) of Kyutai.

use std::ffi::OsString;
use std::io;
use std::path::Path;

use veloce_proto::VoicePackage;

use super::engine::Launch;

/// A file to download into the folder of its package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Relative to the folder of the package. Of an archive: only its name
    /// while it is downloaded.
    pub path: String,
    /// A `.tar.gz` to unpack in the folder, without its first directory:
    /// patterns of the members to keep. The archive itself is then removed.
    pub unpack: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub id: VoicePackage,
    /// Changes when a file does: a folder of another version is not installed.
    pub version: String,
    pub pieces: Vec<Piece>,
}

impl Package {
    pub fn size(&self) -> u64 {
        self.pieces.iter().map(|p| p.size).sum()
    }
}

pub const ALL: [VoicePackage; 2] = [VoicePackage::Whisper, VoicePackage::Pocket];

/// For a human.
pub fn name(id: VoicePackage) -> &'static str {
    match id {
        VoicePackage::Whisper => "Whisper base",
        VoicePackage::Pocket => "Pocket TTS",
    }
}

/// Name of its folder, and what `veloce voice install` takes.
pub fn slug(id: VoicePackage) -> &'static str {
    match id {
        VoicePackage::Whisper => "whisper",
        VoicePackage::Pocket => "pocket",
    }
}

/// `whisper` or `pocket`.
pub fn from_slug(text: &str) -> Option<VoicePackage> {
    ALL.into_iter().find(|id| slug(*id) == text)
}

/// Linux on x86-64 with AVX2, as the published programs need.
pub fn supported() -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    false
}

/// Name, size and SHA-256 of the voices of Pocket TTS, the default one first.
const VOICES: &[(&str, u64, &str)] = &[
    (
        "estelle",
        7_571_256,
        "d9efd55657f74ba9483caec23f9fd1d155e121b058feef86af3760d54ea8aa15",
    ),
    (
        "jean",
        6_096_696,
        "698dd19a1a4e0ab59f7a82d245caa3130390d1d1d09d49d134c036069b2aceef",
    ),
    (
        "cosette",
        6_244_152,
        "e3c3d60c8c494592f03b2e9b1e963a90b6953229b78d6f6889898066129ebc89",
    ),
    (
        "marius",
        6_244_152,
        "f2b741148f2bc01f617e0aedfc5767f477b150b36f98490fa49f8ed0a39556fd",
    ),
    (
        "eponine",
        6_932_280,
        "8e216220a7e8a69f7aa01ec85db2e63a445f9af6b907c43640a53a1889e6125b",
    ),
    (
        "javert",
        6_145_848,
        "de53da3263a749289bfed884faab4aba87541133828af506412f88becd3adbc1",
    ),
    (
        "fantine",
        6_440_760,
        "2ebba7baef8586851c589226e58414b21386a20dbac4c45746cd4317e51ff57b",
    ),
    (
        "charles",
        6_195_000,
        "956942f32745023f512ca99a45514648c8bbf4a4edc5bb5fdcb7c1a5dd5fbf97",
    ),
];

pub fn voices() -> Vec<String> {
    VOICES.iter().map(|(name, ..)| (*name).to_owned()).collect()
}

fn piece(path: &str, url: &str, size: u64, sha256: &str) -> Piece {
    Piece {
        url: url.to_owned(),
        size,
        sha256: sha256.to_owned(),
        path: path.to_owned(),
        unpack: None,
    }
}

pub fn package(id: VoicePackage) -> Package {
    let keep = |members: &[&str]| Some(members.iter().map(|m| (*m).to_owned()).collect());
    match id {
        VoicePackage::Whisper => Package {
            id,
            version: "whisper.cpp-b5907/base-q8_0".into(),
            pieces: vec![
                Piece {
                    unpack: keep(&[
                        "*/LICENSE",
                        "*/whisper-server",
                        "*/libwhisper.so*",
                        "*/libggml*.so*",
                    ]),
                    ..piece(
                        "program.tar.gz",
                        "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-ubuntu-x64.tar.gz",
                        10_413_708,
                        "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
                    )
                },
                piece(
                    "model.bin",
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base-q8_0.bin",
                    81_768_585,
                    "c577b9a86e7e048a0b7eada054f4dd79a56bbfa911fbdacf900ac5b567cbb7d9",
                ),
            ],
        },
        VoicePackage::Pocket => {
            const HUB: &str =
                "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve";
            let mut pieces = vec![
                Piece {
                    unpack: keep(&["*/LICENSE", "*/pocket-tts"]),
                    ..piece(
                        "program.tar.gz",
                        "https://github.com/kyutai-labs/pocket-tts/releases/download/v4.0.1/pocket-tts-3.3.0-x86_64-unknown-linux-gnu.tar.gz",
                        8_641_335,
                        "9abff0aa138a804e44052952d8c3bdaae247fb267ca8f4b83fe178897d1a0559",
                    )
                },
                piece(
                    "model.safetensors",
                    &format!(
                        "{HUB}/1e08e6a23401048648a9fdcfde2f89348215c2a7/languages/french/model.safetensors"
                    ),
                    219_029_196,
                    "56366cfed6c25bfcd3bf4c61e66e06efaf52e78a5d06e1dcade1c588495bc699",
                ),
                piece(
                    "tokenizer.json",
                    &format!(
                        "{HUB}/8843db76457a91db32077edf8dfcd1c0e3e755fd/languages/french/tokenizer.json"
                    ),
                    246_403,
                    "6211acffe9cb95172f71f0051f18e26ea305b2b32ea00b331ee976551c70887f",
                ),
            ];
            pieces.extend(VOICES.iter().map(|(name, size, sha256)| {
                piece(
                    &format!("voices/{name}.safetensors"),
                    &format!(
                        "{HUB}/a3055dcb533cf2ec90458008a01e7cef550bae2a/languages/french/embeddings/{name}.safetensors"
                    ),
                    *size,
                    sha256,
                )
            }));
            Package {
                id,
                version: "pocket-tts-4.0.1/french".into(),
                pieces,
            }
        }
    }
}

/// How to run a package installed in `dir`. `voice`: of Pocket TTS, the
/// default one if it is unknown. Whisper is told the language by each request.
pub fn launch(id: VoicePackage, dir: &Path, voice: Option<&str>) -> io::Result<Launch> {
    let arg = |text: &str| OsString::from(text);
    match id {
        VoicePackage::Whisper => Ok(Launch {
            program: dir.join("whisper-server"),
            args: vec![
                arg("--host"),
                arg("127.0.0.1"),
                arg("--port"),
                arg("{port}"),
                arg("--threads"),
                arg("4"),
                arg("--inference-path"),
                arg("/v1/audio/transcriptions"),
                arg("--model"),
                dir.join("model.bin").into(),
            ],
            env: vec![(arg("LD_LIBRARY_PATH"), dir.into())],
            ready: "/".into(),
        }),
        VoicePackage::Pocket => {
            let voice = VOICES
                .iter()
                .map(|(name, ..)| *name)
                .find(|name| Some(*name) == voice)
                .unwrap_or(VOICES[0].0);
            // The paths are those of today: the folder may have moved.
            let config = dir.join("french.yaml");
            let text = include_str!("pocket-french.yaml")
                .replace("{dir}", &dir.display().to_string().replace('"', "\\\""));
            if std::fs::read_to_string(&config).ok().as_deref() != Some(text.as_str()) {
                std::fs::write(&config, text)?;
            }
            Ok(Launch {
                program: dir.join("pocket-tts"),
                args: vec![
                    arg("serve"),
                    arg("--host"),
                    arg("127.0.0.1"),
                    arg("--port"),
                    arg("{port}"),
                    arg("--quantize"),
                    arg("--config"),
                    config.into(),
                    arg("--default-voice"),
                    dir.join(format!("voices/{voice}.safetensors")).into(),
                ],
                env: vec![
                    (arg("RAYON_NUM_THREADS"), arg("2")),
                    (arg("HF_HUB_OFFLINE"), arg("1")),
                ],
                ready: "/health".into(),
            })
        }
    }
}
