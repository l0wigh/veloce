//! Suppression, remise à zéro, export et import.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use veloce_core::data::{self, Export, Import, Level};
use veloce_core::hub::Hub;
use veloce_core::{MemoryStore, Store, Team};
use veloce_proto::{Message, Role};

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

/// Deux bots, un salon, une persona.
fn install(home: &Path) -> Arc<Store> {
    put(home, "config.toml", "[providers.m]\nkind='mock'\n");
    put(home, "serve.token", "JETON-TRES-SECRET");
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

/// Le texte est-il encore quelque part dans les fichiers de la base ?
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
    say(&store, &format!("chat#{kept}"), "tambour");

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
    say(&store, &format!("chat#{own}"), "propre");
    say(&store, &format!("chat#{other}"), "autre");
    say(&store, &format!("chat#{other}/b"), "sollicite");
    say(&store, "room:r:/x/y:b", "salon");
    say(&store, "room:r:/x/y:a", "voisin");
    store.put("bot:b", "souvenir-b", false).unwrap();
    store.put("global", "commun", false).unwrap();

    let changes = data::delete_bot(&home, None, &store, "b", true).unwrap();
    assert_eq!(changes, ["retiré du salon r"]);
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
    let id = store.create_conversation("a", Some("/projet")).unwrap().id;
    let key = format!("chat#{id}");
    say(&store, &key, "le code est ZX-4471");
    store.summarize(&key, "résumé #1", 0).unwrap();
    store.put("global", "souvenir", true).unwrap();
    let skill = home.join("skills/s/SKILL.md");
    put(&home, "skills/s/SKILL.md", "v1");
    store
        .add_skill_version(&skill.display().to_string(), "a", "v1")
        .unwrap();
    let file = temp("backup-file").join("sauvegarde.json");
    Export::backup(&home, &store).unwrap().write(&file).unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("JETON"));
    assert!(Export::backup(&home, &store).unwrap().write(&file).is_err());

    let refused = Import::prepare(&home, &store, Export::read(&file).unwrap(), None);
    assert!(refused.is_err(), "restauration sur une base non vide");

    data::clean(&home, &store).unwrap();
    assert!(store.is_empty().unwrap() && !home.join("bots").exists());
    assert!(home.join("config.toml").exists() && home.join("serve.token").exists());
    assert!(!on_disk(&home, "ZX-4471"));

    // Vers une autre installation : les chemins des skills suivent.
    let other = temp("backup-other");
    let fresh = Store::open(&other.join("veloce.db")).unwrap();
    Import::prepare(&other, &fresh, Export::read(&file).unwrap(), None)
        .unwrap()
        .apply(&other, &fresh)
        .unwrap();
    assert_eq!(
        fresh.recall(&key, 1).unwrap().unwrap(),
        "le code est ZX-4471"
    );
    assert_eq!(fresh.latest("a", Some("/projet")).unwrap().unwrap().id, id);
    assert_eq!(fresh.load(&key).unwrap().0.unwrap(), "résumé #1");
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
    import.apply(&home, &store).unwrap();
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

#[tokio::test]
async fn the_hub_closes_a_conversation_before_deleting_it() {
    let home = temp("hub");
    let store = install(&home);
    let mut team = Team::new(home, None, None);
    team.store = Some(store.clone());
    let hub = Hub::new(team);
    let id = hub.create("a", None).unwrap().id;
    let mut opened = hub.open(id).unwrap();
    hub.delete_conversation(id).await.unwrap();
    assert!(store.conversation(id).unwrap().is_none());
    assert!(opened.events.recv().await.is_err());
}

#[tokio::test]
async fn deleting_a_bot_closes_conversations_that_consulted_it() {
    let home = temp("hub-bot");
    let store = install(&home);
    let mut team = Team::new(home, None, None);
    team.store = Some(store.clone());
    let hub = Hub::new(team);
    let id = hub.create("a", None).unwrap().id;
    say(&store, &format!("chat#{id}/b"), "consulte");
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
        .create_conversation("a", Some("/ailleurs"))
        .unwrap()
        .id;
    let key = format!("chat#{id}");
    say(&store, &key, "le code est ZX-4471");
    let cited = store.dump().unwrap().messages[0].0;
    store
        .summarize(
            &key,
            &format!("code au message #{cited}, voir ticket #999"),
            cited,
        )
        .unwrap();
    say(&store, &key, "suite");
    say(&store, &format!("{key}/b"), "avis de b");
    store.put("bot:a", "préfère Rust", true).unwrap();
    store.put("bot:b", "secret de b", false).unwrap();
    store.put("global", "privé", false).unwrap();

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
        assert!(!text.contains("secret de b") && !text.contains("privé"));

        // Une installation qui a déjà ses propres numéros.
        let home = temp("level-target");
        let target = Store::open(&home.join("veloce.db")).unwrap();
        let mine = target.create_conversation("z", None).unwrap().id;
        for _ in 0..3 {
            say(&target, &format!("chat#{mine}"), "à moi");
        }
        Import::prepare(&home, &target, Export::read(&file).unwrap(), None)
            .unwrap()
            .apply(&home, &target)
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
            assert!(summary.ends_with("voir ticket #999"));
            let at: i64 = summary.split(['#', ',']).nth(1).unwrap().parse().unwrap();
            assert_ne!(at, cited);
            let found = target.recall(&format!("chat#{new}"), at).unwrap().unwrap();
            assert_eq!(found, "le code est ZX-4471");
        }
    }
}
