use super::*;
use crate::voice::fake::{self, Fake};

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn folder_of(name: &str) -> Folder {
    let path = std::env::temp_dir().join(format!("veloce-voice-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    Folder(path)
}

fn sum(bytes: &[u8]) -> String {
    let sum = digest::digest(&digest::SHA256, bytes);
    sum.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

async fn serves(status: &str, body: Vec<Vec<u8>>, length: usize) -> Fake {
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: {length}");
    fake::serve(&head, body, Duration::from_millis(1)).await
}

fn piece(fake: &Fake, path: &str, whole: &[u8]) -> Piece {
    Piece {
        url: format!("{}/{path}", fake.url),
        size: whole.len() as u64,
        sha256: sum(whole),
        path: path.into(),
        unpack: None,
    }
}

fn package(version: &str, pieces: Vec<Piece>) -> Package {
    Package {
        id: VoicePackage::Whisper,
        version: version.into(),
        pieces,
    }
}

/// `kit/tool` (executable), `kit/lib.so.1`, `kit/lib.so` -> `lib.so.1`, `kit/README`.
fn archive(at: &Path) -> Vec<u8> {
    let kit = at.join("kit");
    fs::create_dir_all(&kit).unwrap();
    fs::write(kit.join("tool"), "#!/bin/sh\necho ok\n").unwrap();
    fs::write(kit.join("lib.so.1"), "lib").unwrap();
    fs::write(kit.join("README"), "no").unwrap();
    std::os::unix::fs::symlink("lib.so.1", kit.join("lib.so")).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(kit.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
    let out = at.join("kit.tgz");
    let done = Command::new("tar")
        .args(["-czf"])
        .arg(&out)
        .arg("-C")
        .arg(at)
        .arg("kit")
        .status()
        .unwrap();
    assert!(done.success());
    fs::read(out).unwrap()
}

#[tokio::test]
async fn installs_what_is_asked_then_removes_it() {
    let dir = folder_of("whole");
    let root = dir.0.join("voice");
    let kit = archive(&dir.0.join("made"));
    let model = vec![7u8; 100_000];
    let program = serves("200 OK", vec![kit.clone()], kit.len()).await;
    let hub = serves("200 OK", vec![model.clone()], model.len()).await;
    let package = package(
        "1",
        vec![
            Piece {
                unpack: Some(Unpack::Members(vec!["*/tool".into(), "*/lib.so*".into()])),
                ..piece(&program, "program.tgz", &kit)
            },
            piece(&hub, "voices/a.bin", &model),
        ],
    );
    assert!(!installed(&root, &package));
    let mut seen = Vec::new();
    install(&root, &package, |n| seen.push(n)).await.unwrap();
    assert!(seen.is_sorted() && seen.last() == Some(&package.size()));
    assert!(installed(&root, &package));
    let home = folder(&root, package.id);
    assert_eq!(fs::read(home.join("voices/a.bin")).unwrap(), model);
    let ran = Command::new(home.join("tool")).output().unwrap();
    assert_eq!(ran.stdout, b"ok\n");
    assert_eq!(fs::read(home.join("lib.so")).unwrap(), b"lib");
    assert!(!home.join("README").exists() && !home.join("program.tgz").exists());
    // Already there: nothing is asked again.
    install(&root, &package, |_| {}).await.unwrap();
    assert_eq!(hub.asked.lock().unwrap().len(), 1);
    // Another version is another package.
    let mut next = package.clone();
    next.version = "2".into();
    assert!(!installed(&root, &next));
    assert!(remove(&root, package.id).unwrap());
    assert!(!home.exists() && !remove(&root, package.id).unwrap());
}

#[tokio::test]
async fn nothing_altered_is_installed() {
    let dir = folder_of("altered");
    let fake = serves("200 OK", vec![b"evil".to_vec()], 4).await;
    let package = package("1", vec![piece(&fake, "model", b"good")]);
    let error = install(&dir.0, &package, |_| {}).await.unwrap_err();
    assert_eq!(error.to_string(), t!("voice.altered", file = "model"));
    assert!(!folder(&dir.0, package.id).exists());
    // Nor kept for the next attempt.
    let staging = staging(&dir.0, package.id);
    assert!(!staging.join("model").exists() && !staging.join("model.part").exists());
    // Longer than it should be: cut there, whatever is announced.
    let fake = serves("200 OK", vec![b"good".to_vec(), b"more".to_vec()], 8).await;
    let package = super::tests::package("1", vec![piece(&fake, "model", b"good")]);
    assert!(install(&dir.0, &package, |_| {}).await.is_err());
    assert!(!folder(&dir.0, package.id).exists());
}

#[tokio::test]
async fn a_download_goes_on_where_it_stopped() {
    let dir = folder_of("resume");
    let whole = b"0123456789";
    let fake = serves("206 Partial Content", vec![b"456789".to_vec()], 6).await;
    let package = package("1", vec![piece(&fake, "model", whole)]);
    let staging = staging(&dir.0, package.id);
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join(VERSION), "1").unwrap();
    fs::write(staging.join("model.part"), b"0123").unwrap();
    install(&dir.0, &package, |_| {}).await.unwrap();
    let head = fake.asked.lock().unwrap()[0].head.to_lowercase();
    assert!(head.contains("range: bytes=4-"), "{head}");
    let model = folder(&dir.0, package.id).join("model");
    assert_eq!(fs::read(model).unwrap(), whole);
}

#[tokio::test]
async fn a_refusal_names_the_file() {
    let dir = folder_of("refused");
    let fake = serves("404 Not Found", vec![], 0).await;
    let package = package("1", vec![piece(&fake, "model", b"good")]);
    let error = install(&dir.0, &package, |_| {}).await.unwrap_err();
    let error = error.to_string();
    assert!(error.contains("model") && error.contains("404"), "{error}");
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn one_at_a_time() {
    let dir = folder_of("busy");
    let fake = serves("200 OK", vec![b"good".to_vec()], 4).await;
    let package = package("1", vec![piece(&fake, "model", b"good")]);
    let held = lock(&dir.0, package.id).unwrap();
    let error = install(&dir.0, &package, |_| {}).await.unwrap_err();
    assert_eq!(error.to_string(), t!("voice.busy"));
    assert!(remove(&dir.0, package.id).is_err());
    drop(held);
    install(&dir.0, &package, |_| {}).await.unwrap();
}

#[test]
fn a_language_goes_without_the_other() {
    let dir = folder_of("languages");
    let root = &dir.0;
    let (french, english) = (VoicePackage::Pocket, VoicePackage::PocketEnglish);
    let has = |id| installed(root, &catalog::package(id));
    for id in [french, english] {
        fs::create_dir_all(folder(root, id)).unwrap();
        fs::write(folder(root, id).join(VERSION), catalog::package(id).version).unwrap();
    }
    // As first installed: only French holds the program.
    assert!(!has(english));
    fs::write(folder(root, french).join("pocket-tts"), "program").unwrap();
    assert!(has(french) && has(english));
    assert!(remove(root, french).unwrap());
    assert!(!has(french) && has(english));
    let own = folder(root, english).join("pocket-tts");
    assert_eq!(catalog::program(&folder(root, english)), own);
    // And each one downloads it.
    for id in [french, english] {
        let pieces = catalog::package(id).pieces;
        assert_eq!(pieces.iter().filter(|p| p.unpack.is_some()).count(), 1);
    }
}

#[tokio::test]
async fn a_file_alone_is_decompressed() {
    let dir = folder_of("gzip");
    let made = dir.0.join("made");
    fs::create_dir_all(&made).unwrap();
    fs::write(made.join("model"), "good").unwrap();
    let gzip = Command::new("gzip").arg(made.join("model")).status();
    assert!(gzip.unwrap().success());
    let packed = fs::read(made.join("model.gz")).unwrap();
    for (name, bytes, works) in [("good", packed, true), ("bad", b"not gzip".to_vec(), false)] {
        let fake = serves("200 OK", vec![bytes.clone()], bytes.len()).await;
        let one = Piece {
            unpack: Some(Unpack::Gzip),
            ..piece(&fake, "model.gz", &bytes)
        };
        let (root, package) = (dir.0.join(name), package("1", vec![one]));
        assert_eq!(
            install(&root, &package, |_| {}).await.is_ok(),
            works,
            "{name}"
        );
        assert_eq!(installed(&root, &package), works, "{name}");
        let home = folder(&root, package.id);
        assert_eq!(
            fs::read(home.join("model")).ok(),
            works.then(|| b"good".to_vec())
        );
        assert!(!home.join("model.gz").exists());
    }
}

#[test]
fn who_listens() {
    use VoicePackage::{Pocket, TinyAsr, Whisper};
    let of = |chosen, language, ready: &[VoicePackage]| {
        catalog::listener(chosen, language, |id| ready.contains(&id))
    };
    let both = [TinyAsr, Whisper, Pocket];
    assert_eq!(of(None, "fr", &both), Some(TinyAsr));
    assert_eq!(of(Some(Whisper), "fr", &both), Some(Whisper));
    // As before TinyASR.
    assert_eq!(of(None, "fr", &[Whisper]), Some(Whisper));
    // The one chosen is gone, or does not hear this language.
    assert_eq!(of(Some(Whisper), "fr", &[TinyAsr]), Some(TinyAsr));
    assert_eq!(of(Some(TinyAsr), "nl", &both), Some(Whisper));
    assert_eq!(of(None, "nl", &[TinyAsr]), None);
    assert_eq!(of(Some(Pocket), "fr", &[Pocket]), None);
}
