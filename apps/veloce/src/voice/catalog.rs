//! The local engines that Veloce knows: frozen versions, with the size and the
//! SHA-256 of each file. Nothing of it comes from a client.
//!
//! TinyASR: models of Telegram (Apache 2.0), and Silero VAD (MIT); its program
//! is in Veloce. Whisper: whisper.cpp (MIT) and the `base` model of OpenAI (MIT). Pocket TTS:
//! program (MIT), model and voices (CC BY 4.0) of Kyutai.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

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
    /// The archive itself is then removed.
    pub unpack: Option<Unpack>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unpack {
    /// A `.tar.gz` to unpack in the folder, without its first directory:
    /// patterns of the members to keep.
    Members(Vec<String>),
    /// A single file, `<name>.gz`, which becomes `<name>`.
    Gzip,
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

/// Those that listen, the best one first.
pub const LISTENERS: [VoicePackage; 2] = [VoicePackage::TinyAsr, VoicePackage::Whisper];

/// Who listens to `language`: `chosen`, or else the first of those that are
/// `ready` and hear it. All are on this machine: no voice leaves for another.
pub fn listener(
    chosen: Option<VoicePackage>,
    language: &str,
    ready: impl Fn(VoicePackage) -> bool,
) -> Option<VoicePackage> {
    let hears = |id: &VoicePackage| match id {
        VoicePackage::TinyAsr => super::tinyasr::hears(language),
        id => LISTENERS.contains(id),
    };
    let mut candidates = chosen.into_iter().chain(LISTENERS);
    candidates.find(|id| hears(id) && ready(*id))
}

pub const ALL: [VoicePackage; 4] = [
    VoicePackage::TinyAsr,
    VoicePackage::Whisper,
    VoicePackage::Pocket,
    VoicePackage::PocketEnglish,
];

/// For a human.
pub fn name(id: VoicePackage) -> &'static str {
    match id {
        VoicePackage::TinyAsr => "TinyASR",
        VoicePackage::Whisper => "Whisper base",
        VoicePackage::Pocket => "Pocket TTS",
        VoicePackage::PocketEnglish => "Pocket TTS English",
    }
}

/// Name of its folder, and what `veloce voice install` takes.
pub fn slug(id: VoicePackage) -> &'static str {
    match id {
        VoicePackage::TinyAsr => "tinyasr",
        VoicePackage::Whisper => "whisper",
        VoicePackage::Pocket => "pocket",
        VoicePackage::PocketEnglish => "pocket-english",
    }
}

/// `tinyasr`, `whisper`, `pocket` or `pocket-english`.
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

/// Name, size, then SHA-256 in French and in English of the voices of Pocket
/// TTS, the default one first. Both languages have the same size.
const VOICES: &[(&str, u64, &str, &str)] = &[
    (
        "estelle",
        7_571_256,
        "d9efd55657f74ba9483caec23f9fd1d155e121b058feef86af3760d54ea8aa15",
        "20c008682e0ffff57fc642fa8c61f711b1789bd0f42c50d0d0c5e55ae09fbc67",
    ),
    (
        "jean",
        6_096_696,
        "698dd19a1a4e0ab59f7a82d245caa3130390d1d1d09d49d134c036069b2aceef",
        "61a8e5b72bdffc69d58b6dc070e0b2e46ad9fc70c420916ab19f40fe111287ec",
    ),
    (
        "cosette",
        6_244_152,
        "e3c3d60c8c494592f03b2e9b1e963a90b6953229b78d6f6889898066129ebc89",
        "5f0a7ce2562a9320f026bd0694c8cc18f14e8140795f46e08eddb4f1fd410aed",
    ),
    (
        "marius",
        6_244_152,
        "f2b741148f2bc01f617e0aedfc5767f477b150b36f98490fa49f8ed0a39556fd",
        "05621a1fa88bfe110063dd6fd206d0262891e374a36a04edc309317e961f14c9",
    ),
    (
        "eponine",
        6_932_280,
        "8e216220a7e8a69f7aa01ec85db2e63a445f9af6b907c43640a53a1889e6125b",
        "ea923ff050147966af1c7ebd0978fd16f099ead813dfcd1fd2f927d709307f50",
    ),
    (
        "javert",
        6_145_848,
        "de53da3263a749289bfed884faab4aba87541133828af506412f88becd3adbc1",
        "2bfe465c053195e9650cbdee889de3c941971ced3f2c69f71ad3e91cde202948",
    ),
    (
        "fantine",
        6_440_760,
        "2ebba7baef8586851c589226e58414b21386a20dbac4c45746cd4317e51ff57b",
        "2c3cde0d2324a9bf4d77dc28f9bfb9fe78e8e1f8c29a412f035fb4855b09fda3",
    ),
    (
        "charles",
        6_195_000,
        "956942f32745023f512ca99a45514648c8bbf4a4edc5bb5fdcb7c1a5dd5fbf97",
        "007c66f069aa3a564139974e5d4e1e1902ae95d91e76963bee64f4309a75cf8f",
    ),
];

/// The voice of that name, if Veloce has it.
pub fn voice(name: &str) -> Option<&'static str> {
    VOICES.iter().map(|v| v.0).find(|known| *known == name)
}

/// The voice an engine is started with.
pub fn default_voice() -> &'static str {
    VOICES[0].0
}

/// Where a voice is in the folder of a package of Pocket TTS.
pub fn voice_file(name: &str) -> String {
    format!("voices/{name}.safetensors")
}

/// Home of Pocket TTS, in the folder of its package: only its cache is there.
pub const CACHE_HOME: &str = "cache";

/// The models of TinyASR, at a commit.
const TINYASR: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239";
const HUB: &str = "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve";
/// Commit, then size and SHA-256 of a file of a language.
type Frozen = (&'static str, u64, &'static str);

/// Model, tokenizer and voices of a language of Pocket TTS.
fn language(
    language: &str,
    model: Frozen,
    tokenizer: Frozen,
    voices: &str,
    sha256: impl Fn(&(&str, u64, &'static str, &'static str)) -> &'static str,
) -> Vec<Piece> {
    let url = |commit: &str, file: &str| format!("{HUB}/{commit}/languages/{language}/{file}");
    let mut pieces: Vec<Piece> = [("model.safetensors", model), ("tokenizer.json", tokenizer)]
        .into_iter()
        .map(|(file, (commit, size, sum))| piece(file, &url(commit, file), size, sum))
        .collect();
    pieces.extend(VOICES.iter().map(|v| {
        let file = format!("embeddings/{}.safetensors", v.0);
        piece(&voice_file(v.0), &url(voices, &file), v.1, sha256(v))
    }));
    pieces
}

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

/// The program of Pocket TTS: each language has its own, to need no other.
fn pocket_program() -> Piece {
    Piece {
        unpack: Some(Unpack::Members(vec![
            "*/LICENSE".into(),
            "*/pocket-tts".into(),
        ])),
        ..piece(
            "program.tar.gz",
            "https://github.com/kyutai-labs/pocket-tts/releases/download/v4.0.1/pocket-tts-3.3.0-x86_64-unknown-linux-gnu.tar.gz",
            8_641_335,
            "9abff0aa138a804e44052952d8c3bdaae247fb267ca8f4b83fe178897d1a0559",
        )
    }
}

/// Name of the program of Pocket TTS, in the folder of a language.
pub const PROGRAM: &str = "pocket-tts";

/// Where the program is for the language installed in `dir`. The first
/// English packages came without it, and run that of French, beside.
pub fn program(dir: &Path) -> PathBuf {
    let own = dir.join(PROGRAM);
    if own.exists() {
        return own;
    }
    dir.with_file_name(slug(VoicePackage::Pocket)).join(PROGRAM)
}

pub fn package(id: VoicePackage) -> Package {
    let keep = |members: &[&str]| {
        Some(Unpack::Members(
            members.iter().map(|m| (*m).to_owned()).collect(),
        ))
    };
    match id {
        VoicePackage::TinyAsr => {
            let from = |file: &str, size, sha256: &str| {
                let url = format!("{TINYASR}/{file}");
                piece(file.rsplit('/').next().unwrap_or(file), &url, size, sha256)
            };
            let model = |file: &str, size, sha256: &str| Piece {
                unpack: Some(Unpack::Gzip),
                ..from(file, size, sha256)
            };
            Package {
                id,
                version: "tinyasr-0b8ad96c/fr-de+en-es-it-pt".into(),
                pieces: vec![
                    from(
                        "LICENSE",
                        11_357,
                        "58d1e17ffe5109a7ae296caafcadfdbe6a7d176f0bc4ab01e12a689b0499d8bd",
                    ),
                    model(
                        "models/silero_vad.onnx.gz",
                        1_936_861,
                        "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
                    ),
                    model(
                        "models/fr-de.tzf.gz",
                        32_274_593,
                        "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226",
                    ),
                    model(
                        "models/en-es-it-pt.tzf.gz",
                        32_201_841,
                        "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
                    ),
                ],
            }
        }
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
            let mut pieces = vec![pocket_program()];
            pieces.extend(language(
                "french",
                (
                    "1e08e6a23401048648a9fdcfde2f89348215c2a7",
                    219_029_196,
                    "56366cfed6c25bfcd3bf4c61e66e06efaf52e78a5d06e1dcade1c588495bc699",
                ),
                (
                    "8843db76457a91db32077edf8dfcd1c0e3e755fd",
                    246_403,
                    "6211acffe9cb95172f71f0051f18e26ea305b2b32ea00b331ee976551c70887f",
                ),
                "a3055dcb533cf2ec90458008a01e7cef550bae2a",
                |v| v.2,
            ));
            Package {
                id,
                version: "pocket-tts-4.0.1/french".into(),
                pieces,
            }
        }
        VoicePackage::PocketEnglish => {
            let mut pieces = vec![pocket_program()];
            pieces.extend(language(
                "english",
                (
                    "a7056f505a4a8ca72d8b5fb1440071d6f1a35739",
                    219_029_196,
                    "4c56cbd171c63e8a26ea61f5d48b8a0cd8f3c51f4652c0ab9a19bfcced8c931d",
                ),
                (
                    "00eac05ed3d16bdc3f6b5d598874019c34a89214",
                    245_020,
                    "f498428e1eafee50492f7be13dc9bfafcfc12e508cd0eb1b01c92ecd5d8c6687",
                ),
                "a7056f505a4a8ca72d8b5fb1440071d6f1a35739",
                |v| v.3,
            ));
            Package {
                id,
                version: "pocket-tts-4.0.1/english".into(),
                pieces,
            }
        }
    }
}

/// How to run a package installed in `dir`. Neither the language of Whisper
/// nor the voice of Pocket TTS is set here: each request tells them, so that
/// another one does not restart the engine.
pub fn launch(id: VoicePackage, dir: &Path) -> io::Result<Launch> {
    let arg = |text: &str| OsString::from(text);
    match id {
        VoicePackage::TinyAsr => Ok(Launch {
            program: veloce_providers::this_program()?,
            args: vec![
                arg("tinyasr"),
                arg("--dir"),
                dir.into(),
                arg("--port"),
                arg("{port}"),
            ],
            env: Vec::new(),
            ready: "/".into(),
        }),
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
        VoicePackage::Pocket => pocket(
            dir.join(PROGRAM),
            dir,
            "french.yaml",
            include_str!("pocket-french.yaml"),
        ),
        VoicePackage::PocketEnglish => pocket(
            program(dir),
            dir,
            "english.yaml",
            include_str!("pocket-english.yaml"),
        ),
    }
}

fn pocket(program: PathBuf, dir: &Path, file: &str, template: &str) -> io::Result<Launch> {
    let arg = |text: &str| OsString::from(text);
    // The paths are those of today: the folder may have moved.
    let config = dir.join(file);
    let text = template.replace("{dir}", &dir.display().to_string().replace('"', "\\\""));
    if std::fs::read_to_string(&config).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&config, text)?;
    }
    Ok(Launch {
        program,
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
            dir.join(voice_file(default_voice())).into(),
        ],
        env: vec![
            // It keeps each voice got by URL under its home, for ever.
            (arg("HOME"), dir.join(CACHE_HOME).into()),
            (arg("RAYON_NUM_THREADS"), arg("2")),
            (arg("HF_HUB_OFFLINE"), arg("1")),
        ],
        ready: "/health".into(),
    })
}
