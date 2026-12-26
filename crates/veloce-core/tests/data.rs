//! Deletion, reset, export and import.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use veloce_core::data::{self, Export, Import, Level};
use veloce_core::hub::Hub;
use veloce_core::{Attachments, MemoryStore, Store, Team};
use veloce_proto::{ContentPart, Message, Role};

fn temp(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-data-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn put(home: &Path, file: &str, content: &str) {
    let path = home.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// The attached files of a test, in its own folder.
fn files(home: &Path) -> Attachments {
    Attachments::new(home.join("cache"))
}

/// Two bots, a room, a persona.
fn install(home: &Path) -> Arc<Store> {
    put(home, "config.toml", "[providers.m]\nkind='mock'\n");
    put(home, "serve.token", "VERY-SECRET-TOKEN");
    for name in ["a", "b"] {
        let spec = format!("name='{name}'\nprovider='m'\nmodel='x'\npersona='{name}'\n");
        put(home, &format!("bots/{name}.toml"), &spec);
        put(home, &format!("personas/{name}.md"), name);
    }
    put(home, "rooms/r.toml", "bots=['a','b']\n");
    Arc::new(Store::open(&home.join("veloce.db")).unwrap())
}

fn say(store: &Store, key: &str, text: &str) {
    store.append(key, &Message::text(Role::User, text)).unwrap();
}

/// Is the text still somewhere in the database files?
fn on_disk(home: &Path, needle: &str) -> bool {
    ["veloce.db", "veloce.db-wal"].iter().any(|f| {
        std::fs::read(home.join(f))
            .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
    })
}

#[test]
fn a_deleted_conversation_leaves_no_trace() {
    let home = temp("conv");
    let store = install(&home);
    let doomed = store.create_conversation("a", None).unwrap().id;
    let kept = store.create_conversation("a", None).unwrap().id;
    let key = format!("chat#{doomed}");
    say(&store, &key, "xylophone");
    say(&store, &format!("{key}/b"), "marimba");
    store.summarize(&key, "glockenspiel", 1).unwrap();
    say(&store, &format!("chat#{kept}"), "drum");

    let held = store.claim(&key).unwrap();
    assert!(store.delete_conversation(doomed).is_err());
    drop(held);
    store.delete_conversation(doomed).unwrap();

    for gone in ["xylophone", "marimba", "glockenspiel"] {
        assert!(!on_disk(&home, gone), "{gone}");
    }
    assert!(store.conversation(doomed).unwrap().is_none());
    assert_eq!(store.load(&format!("chat#{kept}")).unwrap().1.len(), 1);
}

#[test]
fn deleting_a_bot_can_take_its_data_with_it() {
    let home = temp("bot");
    let store = install(&home);
    let own = store.create_conversation("b", None).unwrap().id;
    let other = store.create_conversation("a", None).unwrap().id;
    say(&store, &format!("chat#{own}"), "own");
    say(&store, &format!("chat#{other}"), "other");
    say(&store, &format!("chat#{other}/b"), "consulted");
    say(&store, "room:r:/x/y:b", "in room");
    say(&store, "room:r:/x/y:a", "neighbor");
    store.put("bot:b", "memory-b", false).unwrap();
    store.put("global", "shared", false).unwrap();

    let cache = files(&home);
    let (gone, stays) = (cache.conversation_dir(own), cache.conversation_dir(other));
    std::fs::create_dir_all(&gone).unwrap();
    std::fs::create_dir_all(&stays).unwrap();

    let changes = data::delete_bot(&home, None, &store, "b", true, &cache).unwrap();
    assert!(!gone.exists() && stays.exists());
    assert_eq!(changes, ["removed from room r"]);
    assert!(!home.join("bots/b.toml").exists() && !home.join("personas/b.md").exists());
    let left: Vec<String> = store
        .dump()
        .unwrap()
        .messages
        .into_iter()
        .map(|m| m.1)
        .collect();
    assert_eq!(left, [format!("chat#{other}"), "room:r:/x/y:a".into()]);
    assert_eq!(store.dump().unwrap().memories.len(), 1);
}

#[test]
fn backup_clean_and_restore_give_the_same_install() {
    let home = temp("backup");
    let store = install(&home);
    let id = store.create_conversation("a", Some("/project")).unwrap().id;
    let key = format!("chat#{id}");
    say(&store, &key, "the code is ZX-4471");
    store.summarize(&key, "summary #1", 0).unwrap();
    store.put("global", "a memory", true).unwrap();
    let skill = home.join("skills/s/SKILL.md");
    put(&home, "skills/s/SKILL.md", "v1");
    store
        .add_skill_version(&skill.display().to_string(), "a", "v1")
        .unwrap();
    let file = temp("backup-file").join("backup.json");
    Export::backup(&home, &store, &files(&home))
        .unwrap()
        .write(&file)
        .unwrap();
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("VERY-SECRET-TOKEN")
    );
    assert!(
        Export::backup(&home, &store, &files(&home))
            .unwrap()
            .write(&file)
            .is_err()
    );

    let refused = Import::prepare(&home, &store, Export::read(&file).unwrap(), None);
    assert!(refused.is_err(), "restore onto a non-empty database");

    put(&home, "prices/p.json", "{}");
    let attached = format!("cache/{}.txt", "a".repeat(64));
    put(&home, &attached, "attached");
    put(&home, &format!("cache/conv-{id}/a.txt"), "attached");
    data::clean(&home, &store, &files(&home)).unwrap();
    assert!(store.is_empty().unwrap() && !home.join("bots").exists());
    assert!(!home.join("prices").exists());
    assert_eq!(std::fs::read_dir(home.join("cache")).unwrap().count(), 0);
    assert!(home.join("config.toml").exists() && home.join("serve.token").exists());
    assert!(!on_disk(&home, "ZX-4471"));

    // To another installation: skill paths follow.
    let other = temp("backup-other");
    let fresh = Store::open(&other.join("veloce.db")).unwrap();
    Import::prepare(&other, &fresh, Export::read(&file).unwrap(), None)
        .unwrap()
        .apply(&other, &fresh, &files(&other))
        .unwrap();
    assert_eq!(
        fresh.recall(&key, 1).unwrap().unwrap(),
        "the code is ZX-4471"
    );
    assert_eq!(fresh.latest("a", Some("/project")).unwrap().unwrap().id, id);
    assert_eq!(fresh.load(&key).unwrap().0.unwrap(), "summary #1");
    let moved = other.join("skills/s/SKILL.md").display().to_string();
    assert_eq!(fresh.skill_versions(&moved).unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(other.join("bots/a.toml"))
            .unwrap()
            .lines()
            .next(),
        Some("name='a'")
    );
}

#[test]
fn a_hostile_pack_is_refused_or_disarmed() {
    let source = temp("pack-source");
    install(&source);
    put(
        &source,
        "bots/a.toml",
        "name='a'\nprovider='m'\nmodel='x'\npersona='a'\ntools=['shell']\npolicy='yolo'\ncan_create_bots=true\n",
    );
    let file = temp("pack-file").join("pack.json");
    let empty = Store::open(&source.join("veloce.db")).unwrap();
    Export::pack(&source, &empty, &["a".into()], &[], Level::Bot)
        .unwrap()
        .write(&file)
        .unwrap();

    let home = temp("pack-target");
    let store = Store::open(&home.join("veloce.db")).unwrap();
    let import = Import::prepare(&home, &store, Export::read(&file).unwrap(), None).unwrap();
    let paths: Vec<&String> = import.files.keys().collect();
    assert_eq!(paths, ["bots/a.toml", "personas/a.md"]);
    import.apply(&home, &store, &files(&home)).unwrap();
    let installed = std::fs::read_to_string(home.join("bots/a.toml")).unwrap();
    assert!(installed.contains("policy = \"auto\""));
    assert!(installed.contains("can_create_bots = false"));

    let good = std::fs::read_to_string(&file).unwrap();
    for path in ["../evil", "config.toml", "policy.toml", "bots/../../x.toml"] {
        let bad = good.replace("\"personas/a.md\"", &format!("\"{path}\""));
        std::fs::write(&file, bad).unwrap();
        assert!(Export::read(&file).is_err(), "{path}");
    }
}

/// What a bot of a pack has cut stays cut, and one with no tool gains none.
#[test]
fn a_pack_keeps_what_its_bots_have_cut() {
    let source = temp("cut-source");
    install(&source);
    for (name, tools) in [("a", "['all','-shell']"), ("b", "[]")] {
        let spec = format!("name='{name}'\nprovider='m'\nmodel='x'\ntools={tools}\n");
        put(&source, &format!("bots/{name}.toml"), &spec);
    }
    let file = temp("cut-file").join("pack.json");
    let empty = Store::open(&source.join("veloce.db")).unwrap();
    let bots = ["a".into(), "b".into()];
    Export::pack(&source, &empty, &bots, &[], Level::Bot)
        .unwrap()
        .write(&file)
        .unwrap();

    let home = temp("cut-target");
    let store = Store::open(&home.join("veloce.db")).unwrap();
    let import = Import::prepare(&home, &store, Export::read(&file).unwrap(), None).unwrap();
    import.apply(&home, &store, &files(&home)).unwrap();
    let config = veloce_core::Config::load(&home, None).unwrap();
    let had = &config.bot("a").unwrap().tools;
    assert!(had.iter().any(|t| t == "read") && !had.iter().any(|t| t == "shell"));
    assert!(config.bot("b").unwrap().tools.is_empty());
    let written = std::fs::read_to_string(home.join("bots/a.toml")).unwrap();
    assert!(written.contains("-shell"), "{written}");
}

#[tokio::test]
async fn the_hub_closes_a_conversation_before_deleting_it() {
    let home = temp("hub");
    let store = install(&home);
    let cache = files(&home);
    let mut team = Team::new(home, None, None);
    team.attachments = cache;
    team.store = Some(store.clone());
    let hub = Hub::new(team);
    let id = hub.create("a", None).unwrap().id;
    let mut opened = hub.open(id).unwrap();
    let copies = hub.team().attachments.conversation_dir(id);
    std::fs::create_dir_all(&copies).unwrap();
    hub.delete_conversation(id).await.unwrap();
    assert!(!copies.exists());
    assert!(store.conversation(id).unwrap().is_none());
    assert!(opened.events.recv().await.is_err());
}

#[tokio::test]
async fn deleting_a_bot_closes_conversations_that_consulted_it() {
    let home = temp("hub-bot");
    let store = install(&home);
    let cache = files(&home);
    let mut team = Team::new(home, None, None);
    team.attachments = cache;
    team.store = Some(store.clone());
    let hub = Hub::new(team);
    let id = hub.create("a", None).unwrap().id;
    say(&store, &format!("chat#{id}/b"), "consulted");
    let mut opened = hub.open(id).unwrap();
    hub.delete_bot("b", true).await.unwrap();
    assert!(opened.events.recv().await.is_err());
    assert!(store.conversation(id).unwrap().is_some());
    assert!(store.dump().unwrap().messages.is_empty());
}

#[test]
fn pack_levels_join_an_install_already_in_use() {
    let source = temp("level-source");
    let store = install(&source);
    let id = store
        .create_conversation("a", Some("/elsewhere"))
        .unwrap()
        .id;
    let key = format!("chat#{id}");
    say(&store, &key, "the code is ZX-4471");
    let cited = store.dump().unwrap().messages[0].0;
    store
        .summarize(
            &key,
            &format!("code in message #{cited}, see ticket #999"),
            cited,
        )
        .unwrap();
    say(&store, &key, "next");
    say(&store, &format!("{key}/b"), "opinion of b");
    store.put("bot:a", "prefers Rust", true).unwrap();
    store.put("bot:b", "secret of b", false).unwrap();
    store.put("global", "confidential", false).unwrap();

    for (level, conversations, memories) in [
        (Level::Bot, 0, 0),
        (Level::Memory, 0, 1),
        (Level::Full, 1, 1),
    ] {
        let file = temp("level-file").join("pack.json");
        Export::pack(&source, &store, &["a".into()], &[], level)
            .unwrap()
            .write(&file)
            .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("secret of b") && !text.contains("confidential"));

        // An installation that already has its own numbers.
        let home = temp("level-target");
        let target = Store::open(&home.join("veloce.db")).unwrap();
        let mine = target.create_conversation("z", None).unwrap().id;
        for _ in 0..3 {
            say(&target, &format!("chat#{mine}"), "mine");
        }
        Import::prepare(&home, &target, Export::read(&file).unwrap(), None)
            .unwrap()
            .apply(&home, &target, &files(&home))
            .unwrap();
        assert!(home.join("bots/a.toml").exists());
        assert_eq!(target.conversations().unwrap().len(), 1 + conversations);
        assert_eq!(target.dump().unwrap().memories.len(), memories);
        assert_eq!(target.load(&format!("chat#{mine}")).unwrap().1.len(), 3);
        if level == Level::Full {
            let new = target.latest("a", None).unwrap().unwrap().id;
            assert_ne!(new, mine);
            let (summary, rest) = target.load(&format!("chat#{new}")).unwrap();
            assert_eq!(rest.len(), 1);
            let summary = summary.unwrap();
            assert!(summary.ends_with("see ticket #999"));
            let at: i64 = summary.split(['#', ',']).nth(1).unwrap().parse().unwrap();
            assert_ne!(at, cited);
            let found = target.recall(&format!("chat#{new}"), at).unwrap().unwrap();
            assert_eq!(found, "the code is ZX-4471");
        }
    }
}

fn shown(store: &Store, key: &str, result: &str) {
    let message = Message {
        role: Role::Tool,
        content: vec![ContentPart::ToolResult {
            call_id: "c".into(),
            content: result.into(),
            is_error: false,
        }],
    };
    store.append(key, &message).unwrap();
}

#[test]
fn shown_images_and_artifacts_travel_with_a_backup_and_are_served_again() {
    let home = temp("shown-source");
    let store = install(&home);
    let cache = files(&home);
    let id = store.create_conversation("a", None).unwrap().id;
    let key = format!("chat#{id}");

    let png = b"\x89PNG\r\n\x1a\nrest";
    let mut upload = cache.upload(1024).unwrap();
    upload.write(png).unwrap();
    let image = upload.finish("shot.png").unwrap();
    let page = veloce_core::images::keep_html(&cache, "chart", b"<p>hi</p>").unwrap();
    let artifact = page
        .split("(artifact ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')');
    // Cited by a result but gone from the cache: ignored, no error.
    let lost = "c".repeat(64);
    // Not cited by any result: not exported.
    let mut upload = cache.upload(1024).unwrap();
    upload.write(b"\x89PNG\r\n\x1a\nother").unwrap();
    let other = upload.finish("other.png").unwrap();

    shown(
        &store,
        &key,
        &format!("Shown to the user: shot.png (image {})", image.id),
    );
    shown(&store, &key, &page);
    shown(
        &store,
        &key,
        &format!("Shown to the user: gone.png (image {lost})"),
    );
    shown(&store, &key, "Shown to the user: x.png (image not-an-id)");

    let file = temp("shown-file").join("backup.json");
    let export = Export::backup(&home, &store, &cache).unwrap();
    let dump = export.data.as_ref().unwrap();
    let mut ids: Vec<&str> = dump.files.iter().map(|f| f.id.as_str()).collect();
    ids.sort();
    let mut expected = vec![image.id.as_str(), artifact];
    expected.sort();
    assert_eq!(ids, expected);
    assert!(dump.files.iter().all(|f| f.id != other.id));
    export.write(&file).unwrap();

    // Another installation, empty, with an empty cache.
    let target = temp("shown-target");
    let fresh = Store::open(&target.join("veloce.db")).unwrap();
    let new_cache = files(&target);
    assert!(new_cache.get(&image.id).is_none());
    Import::prepare(&target, &fresh, Export::read(&file).unwrap(), None)
        .unwrap()
        .apply(&target, &fresh, &new_cache)
        .unwrap();
    let (kept, path) = new_cache.get(&image.id).expect("the image is back");
    assert_eq!(
        (kept.media_type.as_str(), kept.name.as_str()),
        ("image/png", "shot.png")
    );
    assert_eq!(std::fs::read(path).unwrap(), png);
    let (kept, path) = new_cache.artifact(artifact).expect("the artifact is back");
    assert_eq!(kept.name, "chart");
    assert_eq!(std::fs::read(path).unwrap(), b"<p>hi</p>");
    assert!(new_cache.get(&other.id).is_none());
    assert!(new_cache.get(&lost).is_none());
}

#[test]
fn a_file_that_is_not_what_its_id_says_is_not_put_back_and_packs_carry_none() {
    let home = temp("shown-hostile");
    let store = install(&home);
    let id = store.create_conversation("a", None).unwrap().id;
    let cache = files(&home);
    let page = veloce_core::images::keep_html(&cache, "p", b"<b>x</b>").unwrap();
    shown(&store, &format!("chat#{id}"), &page);

    // A pack, even a full one, has no file.
    let pack = Export::pack(&home, &store, &["a".into()], &[], Level::Full).unwrap();
    assert!(pack.data.as_ref().unwrap().files.is_empty());
    let text = serde_json::to_string(&pack).unwrap();
    assert!(!text.contains("\"files\":[{"), "no files in a pack");

    // A crafted pack that carries a file anyway: not put back.
    let mut crafted = serde_json::to_value(&pack).unwrap();
    let mut real_file = serde_json::to_value(
        Export::backup(&home, &store, &cache)
            .unwrap()
            .data
            .unwrap()
            .files,
    )
    .unwrap();
    crafted["data"]["files"] = real_file.take();
    let lent = temp("shown-crafted");
    let path = lent.join("p.json");
    std::fs::write(&path, crafted.to_string()).unwrap();
    let fresh_store = Store::open(&lent.join("veloce.db")).unwrap();
    let lent_cache = files(&lent);
    Import::prepare(&lent, &fresh_store, Export::read(&path).unwrap(), None)
        .unwrap()
        .apply(&lent, &fresh_store, &lent_cache)
        .unwrap();
    assert!(
        !lent.join("cache").exists() || std::fs::read_dir(lent.join("cache")).unwrap().count() == 0
    );

    // A backup whose file lies about its id.
    let mut backup = serde_json::to_value(Export::backup(&home, &store, &cache).unwrap()).unwrap();
    let files_value = &mut backup["data"]["files"][0];
    let real = files_value["id"].as_str().unwrap().to_owned();
    files_value["data"] = serde_json::json!("PHNjcmlwdD48L3NjcmlwdD4=");
    let target = temp("shown-hostile-target");
    let file = target.join("b.json");
    std::fs::write(&file, backup.to_string()).unwrap();
    let fresh = Store::open(&target.join("veloce.db")).unwrap();
    let new_cache = files(&target);
    Import::prepare(&target, &fresh, Export::read(&file).unwrap(), None)
        .unwrap()
        .apply(&target, &fresh, &new_cache)
        .unwrap();
    assert!(new_cache.get(&real).is_none());
}

/// What a real restore lost on 23/12/2026: unread marks, background tickets,
/// cron jobs, the human's documents and the files they sent.
#[test]
fn tickets_cron_jobs_documents_and_sent_files_come_back() {
    let home = temp("whole-source");
    let store = install(&home);
    let cache = files(&home);
    let id = store.create_conversation("a", None).unwrap().id;
    let png = b"\x89PNG\r\n\x1a\nsent";
    let send = |name: &str, content: &[u8]| {
        let mut upload = cache.upload(1024).unwrap();
        upload.write(content).unwrap();
        upload.finish(name).unwrap()
    };
    let (image, pdf) = (send("photo.png", png), send("a.pdf", b"%PDF-1.4 x"));
    let message = Message {
        role: Role::User,
        content: vec![
            ContentPart::Image {
                media_type: image.media_type.clone(),
                id: image.id.clone(),
                name: image.name.clone(),
                data: None,
            },
            ContentPart::File(pdf.clone()),
        ],
    };
    store.append(&format!("chat#{id}"), &message).unwrap();
    put(&home, "docs/notes/mine.md", "my document");
    put(&home, "docs/veloce.md", "the reference");
    put(&home, "docs/.env", "SECRET=1");
    let db = rusqlite::Connection::open(home.join("veloce.db")).unwrap();
    db.execute_batch(&format!(
        "UPDATE conversations SET read_at = 5, turn_ended_at = 9;
         INSERT INTO tasks(id, conversation, caller, target, kind, input, state, result, is_error,
                 created, ended) VALUES (7, {id}, 'a', 'b', 'ask', 'q', 'done', 'r', 0, 1, 2),
                                  (8, {id}, 'a', 'a', 'cron', 'p', 'running', NULL, NULL, 3, NULL);
         INSERT INTO cronjobs VALUES
             ('a/j', 'a', 'j', '0 9 * * *', 'p', {id}, 0, 1, 'allow', 3, 4, 8, 1, 'R ({{date}})', 2, 'why');"
    ))
    .unwrap();

    let file = temp("whole-file").join("backup.json");
    Export::backup(&home, &store, &cache)
        .unwrap()
        .write(&file)
        .unwrap();
    let export = Export::read(&file).unwrap();
    let docs: Vec<_> = export
        .files
        .keys()
        .filter(|f| f.starts_with("docs/"))
        .collect();
    assert_eq!(docs, ["docs/notes/mine.md"]);

    let target = temp("whole-target");
    let fresh = Store::open(&target.join("veloce.db")).unwrap();
    let new_cache = files(&target);
    Import::prepare(&target, &fresh, export, None)
        .unwrap()
        .apply(&target, &fresh, &new_cache)
        .unwrap();
    let (before, after) = (store.dump().unwrap(), fresh.dump().unwrap());
    assert_eq!(after.reads, [(id, Some(5), Some(9))]);
    assert_eq!(after.tasks.len(), 2);
    assert_eq!(after.tasks, before.tasks);
    assert_eq!(after.cronjobs.len(), 1);
    assert_eq!(after.cronjobs, before.cronjobs);
    assert_eq!(
        std::fs::read_to_string(target.join("docs/notes/mine.md")).unwrap(),
        "my document"
    );
    for (sent, content) in [(&image, &png[..]), (&pdf, b"%PDF-1.4 x")] {
        let (kept, path) = new_cache.get(&sent.id).expect("the sent file is back");
        assert_eq!(
            (&kept.name, &kept.media_type),
            (&sent.name, &sent.media_type)
        );
        assert_eq!(std::fs::read(path).unwrap(), content);
    }

    // Shared, a pack carries nothing of this.
    let pack = Export::pack(&home, &store, &["a".into()], &[], Level::Full).unwrap();
    let data = pack.data.unwrap();
    assert!(data.reads.is_empty() && data.files.is_empty());
    assert!(data.tasks.is_empty() && data.cronjobs.is_empty());
}

#[test]
fn a_backup_writes_no_document_outside_its_folder() {
    let home = temp("docs-hostile");
    let store = install(&home);
    let export = Export::backup(&home, &store, &files(&home)).unwrap();
    let file = home.join("bad.json");
    for path in [
        "docs/../serve.token",
        "docs//x",
        "docs/./x",
        "docs/",
        "docs/.env",
        "docs/veloce.md",
        "docs/a\\b",
        "docs/1/2/3/4/5/6",
    ] {
        let mut json = serde_json::to_value(&export).unwrap();
        json["files"][path] = "x".into();
        std::fs::write(&file, json.to_string()).unwrap();
        assert!(Export::read(&file).is_err(), "{path}");
    }
}
