use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

struct Store(Attachments, PathBuf);

impl Drop for Store {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.1);
    }
}

fn store(name: &str) -> Store {
    let root = std::env::temp_dir().join(format!("veloce-att-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    Store(Attachments::new(root.clone()), root)
}

fn put(store: &Attachments, name: &str, content: &[u8]) -> Attachment {
    let mut upload = store.upload(MAX_SIZE).unwrap();
    // In pieces, as from the network.
    for chunk in content.chunks(3) {
        upload.write(chunk).unwrap();
    }
    upload.finish(name).unwrap()
}

fn files(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_content_tells_the_type_and_the_same_one_is_kept_once() {
    let store = store("dedup");
    let first = put(&store.0, "a.txt", PNG);
    assert_eq!(first.media_type, "image/png");
    assert_eq!(put(&store.0, "b.jpg", PNG).id, first.id);
    let kept = [format!("{}.meta", first.id), format!("{}.png", first.id)];
    assert_eq!(files(&store.1), kept);
    for (content, expected) in [
        (&b"\xff\xd8\xff0"[..], "image/jpeg"),
        (b"GIF89a..", "image/gif"),
        (b"RIFF0000WEBPxx", "image/webp"),
        (b"<svg/>", "application/octet-stream"),
    ] {
        assert_eq!(put(&store.0, "x", content).media_type, expected);
    }
}

#[test]
fn a_refused_upload_leaves_nothing() {
    let store = store("large");
    let mut upload = store.0.upload(4).unwrap();
    assert!(matches!(upload.write(b"12345"), Err(UploadError::TooLarge)));
    drop(upload);
    assert!(files(&store.1).is_empty());
}

#[test]
fn names_cannot_leave_the_folder_nor_forge_lines() {
    assert_eq!(clean_name("../../etc/passwd"), "passwd");
    assert_eq!(clean_name("a\\..\\..\\b"), "b");
    assert_eq!(clean_name(".."), "file");
    assert_eq!(clean_name("x\n]\u{202e}.txt"), "x].txt");
    let long = clean_name(&format!("{}.pdf", "é".repeat(400)));
    assert!(long.len() <= MAX_NAME && long.ends_with(".pdf"));
    assert_eq!(shell_name("-r my $(x).txt"), "_-r_my___x_.txt");
    let store = store("ids");
    assert!(store.0.get("../../x").is_none());
    let meta = put(&store.0, "x.meta", b"hello");
    assert!(store.0.get(&meta.id).is_some());
}

#[test]
fn copies_do_not_overwrite_each_other() {
    let store = store("copies");
    let (one, two) = (
        put(&store.0, "a.txt", b"one"),
        put(&store.0, "a.txt", b"two"),
    );
    let path = |id: &str| match &store.0.parts(Some(1), &[id.to_owned()])[0] {
        ContentPart::Text { text } => text.clone(),
        other => panic!("{other:?}"),
    };
    let first = path(&one.id);
    assert_ne!(first, path(&two.id));
    assert_eq!(first, path(&one.id));
    // Changed by a bot: its work stays.
    let copy = store.0.conversation_dir(1).join("a.txt");
    fs::write(&copy, "edited").unwrap();
    assert_ne!(first, path(&one.id));
    assert_eq!(fs::read_to_string(copy).unwrap(), "edited");
}

#[test]
fn only_the_images_of_the_last_three_messages_are_sent_and_the_gone_are_said() {
    let store = store("window");
    let image = put(&store.0, "p.png", PNG);
    let file = put(&store.0, "n.txt", b"notes");
    let ids = [image.id.clone(), file.id.clone()];
    let user = || Message {
        role: Role::User,
        content: store.0.parts(Some(7), &ids),
    };
    let history: Vec<Message> = std::iter::repeat_with(user).take(4).collect();
    let saved = serde_json::to_string(&history).unwrap();
    assert!(!saved.contains("data"), "{saved}");

    let mut messages = history.clone();
    store.0.load(&mut messages);
    assert_eq!(messages[0].content[0], text("[image: p.png]".into()));
    for message in &messages[1..] {
        assert!(matches!(
            &message.content[0],
            ContentPart::Image { data: Some(_), .. }
        ));
    }

    // The folder may be deleted at any time.
    fs::remove_dir_all(&store.1).unwrap();
    let mut messages = history.clone();
    store.0.load(&mut messages);
    assert_eq!(
        messages[3].content,
        [
            text("[attachment missing: p.png]".into()),
            text("[attachment missing: n.txt]".into()),
            // Never sent to a model.
            ContentPart::File(file.clone())
        ]
    );
    assert_eq!(
        store.0.parts(Some(7), &ids[..1]),
        [text(format!("[attachment missing: {}]", &image.id[..8]))]
    );
}

#[cfg(unix)]
#[test]
fn removal_stays_in_the_cache_and_follows_no_link() {
    use std::os::unix::fs::symlink;

    let store = store("purge");
    let outside = self::store("purge-outside");
    fs::create_dir_all(&outside.1).unwrap();
    // Names of ours, outside of the cache.
    let victim = format!("{}.txt", "a".repeat(64));
    fs::write(outside.1.join(&victim), "keep").unwrap();
    put(&store.0, "a.txt", b"text");
    for dir in ["conv-1", "conv-2", "conv-x", "other"] {
        fs::create_dir_all(store.1.join(dir)).unwrap();
        fs::write(store.1.join(dir).join("f"), "f").unwrap();
    }
    fs::write(store.1.join("note.txt"), "mine").unwrap();
    fs::write(store.1.join("upload-1-0.part"), "half").unwrap();
    symlink(&outside.1, store.1.join("conv-3")).unwrap();
    symlink(outside.1.join(&victim), store.1.join(&victim)).unwrap();

    store.0.forget(1);
    store.0.forget(3);
    assert!(!store.1.join("conv-1").exists() && store.1.join("conv-2").exists());
    assert!(outside.1.join(&victim).exists());

    store.0.purge().unwrap();
    let mut kept = vec![victim.clone(), "conv-3".into(), "conv-x".into()];
    kept.extend(["note.txt".into(), "other".into()]);
    kept.sort();
    assert_eq!(files(&store.1), kept);
    assert_eq!(files(&outside.1), [victim.as_str()]);

    // A link in place of the whole cache.
    let linked = self::store("purge-linked");
    symlink(&outside.1, &linked.1).unwrap();
    fs::create_dir_all(outside.1.join("conv-1")).unwrap();
    linked.0.forget(1);
    assert!(linked.0.purge().is_err());
    assert_eq!(files(&outside.1), [victim.as_str(), "conv-1"]);
    fs::remove_file(&linked.1).unwrap();

    // Without a root, nothing: not the current folder.
    Attachments::new(PathBuf::new()).purge().unwrap();
    self::store("purge-absent").0.purge().unwrap();
}

#[test]
fn a_file_keeps_its_name_beside_the_line_the_model_reads() {
    let store = store("reference");
    let file = put(&store.0, "mes notes é.txt", b"notes");
    let parts = store.0.parts(Some(7), std::slice::from_ref(&file.id));
    let copy = store.0.conversation_dir(7).join("mes_notes_é.txt");
    let line = text(format!("Attached file: {} (5 bytes)", copy.display()));
    assert_eq!(parts, [line.clone(), ContentPart::File(file.clone())]);

    let history = vec![Message {
        role: Role::User,
        content: parts,
    }];
    // The copy gone, the upload is still there to download.
    fs::remove_file(&copy).unwrap();
    let mut shown = history.clone();
    store.0.show(&mut shown);
    assert_eq!(
        shown[0].content,
        [
            text("[attachment missing: mes_notes_é.txt]".into()),
            ContentPart::File(file.clone())
        ]
    );
    // The upload gone, the line takes the original name and no reference stays.
    fs::remove_dir_all(&store.1).unwrap();
    let mut shown = history.clone();
    store.0.show(&mut shown);
    assert_eq!(
        shown[0].content,
        [text("[attachment missing: mes notes é.txt]".into())]
    );
    // To the model, as before references: named after its copy.
    let mut sent = history;
    store.0.load(&mut sent);
    assert_eq!(
        sent[0].content[0],
        text("[attachment missing: mes_notes_é.txt]".into())
    );
}
