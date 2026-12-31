//! Columns added to an existing database, and what an export keeps of them.

use std::path::PathBuf;

use veloce_memory::Store;
use veloce_proto::Effort;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-conv-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_older_database_gains_the_reasoning_column() {
    let path = scratch("migrate").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    let old = store.conversation(1).unwrap().unwrap();
    assert_eq!(
        (old.reasoning, old.updated_at, old.preview),
        (None, None, None)
    );
    assert_eq!((old.provider, old.model), (None, None));
    // Plan mode: a column of an older database too, off, and kept once set.
    assert!(!old.plan);
    store.set_plan(1, true).unwrap();
    assert!(store.set_plan(2, true).is_err());
    store.set_reasoning(1, Some(Effort::Max)).unwrap();
    assert!(store.chosen_providers().unwrap().is_empty());
    store.set_model(1, Some(("p", "m"))).unwrap();
    assert_eq!(store.chosen_providers().unwrap(), ["p"]);
    drop(store);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.conversations().unwrap()[0].reasoning,
        Some(Effort::Max)
    );
    assert!(reopened.conversation(1).unwrap().unwrap().plan);
    assert!(reopened.conversations().unwrap()[0].plan);
    reopened.set_plan(1, false).unwrap();
    assert!(!reopened.conversation(1).unwrap().unwrap().plan);
    let chosen = |s: &Store| {
        let c = s.conversation(1).unwrap().unwrap();
        c.provider.zip(c.model)
    };
    assert_eq!(chosen(&reopened), Some(("p".into(), "m".into())));
    reopened.set_model(1, None).unwrap();
    assert!(reopened.chosen_providers().unwrap().is_empty());
    assert_eq!(chosen(&reopened), None);
    assert!(reopened.set_model(2, None).is_err());
}

#[test]
fn export_and_import_keep_the_choices() {
    let dir = scratch("export");
    let source = Store::open(&dir.join("source.db")).unwrap();
    source.create_conversation("a", None).unwrap();
    let id = source.create_conversation("a", None).unwrap().id;
    source.set_reasoning(id, Some(Effort::High)).unwrap();
    source.set_model(id, Some(("p", "m"))).unwrap();
    let dump = source.dump().unwrap();

    let restored = Store::open(&dir.join("restored.db")).unwrap();
    restored.restore(&dump).unwrap();
    let level = |s: &Store, id| s.conversation(id).unwrap().unwrap().reasoning;
    assert_eq!(level(&restored, id), Some(Effort::High));
    assert_eq!(level(&restored, 1), None);
    let model = |s: &Store, id| s.conversation(id).unwrap().unwrap().model;
    assert_eq!(model(&restored, id).as_deref(), Some("m"));
    assert_eq!(model(&restored, 1), None);

    let merged = Store::open(&dir.join("merged.db")).unwrap();
    for _ in 0..3 {
        merged.create_conversation("z", None).unwrap();
    }
    merged.merge(&dump).unwrap();
    let levels: Vec<_> = merged
        .conversations()
        .unwrap()
        .into_iter()
        .filter_map(|c| c.reasoning.map(|r| (c.id, r)))
        .collect();
    assert_eq!(levels, [(5, Effort::High)]);
    assert_eq!(model(&merged, 5).as_deref(), Some("m"));
}

fn trace(call: &str, bot: &str, from: u64, to: u64, text: &str) -> veloce_proto::Trace {
    use veloce_proto::{Event, Trace};
    let inner = Event::Delta {
        id: 1,
        text: text.into(),
    };
    // A call within the call: nesting goes through unchanged.
    let nested = Event::Delegated {
        id: 1,
        call_id: Some("inner".into()),
        bot: "deep".into(),
        event: Box::new(inner),
    };
    Trace {
        call_id: call.into(),
        bot: bot.into(),
        appearance: None,
        started_ms: from,
        ended_ms: to,
        events: vec![Event::Delegated {
            id: 1,
            call_id: Some(call.into()),
            bot: bot.into(),
            event: Box::new(nested),
        }],
    }
}

#[test]
fn an_older_database_gains_the_traces_table_and_keeps_what_it_is_given() {
    let path = scratch("traces").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert!(store.traces("chat#1").unwrap().is_empty());
    let first = trace("c1", "x", 100, 200, "one");
    store.add_trace("chat#1", &first).unwrap();
    store
        .add_trace("chat#1", &trace("c2", "y", 5, 6, "two"))
        .unwrap();
    store
        .add_trace("chat#2", &trace("c1", "z", 1, 2, "other"))
        .unwrap();
    // The ask went on after its turn: joined, the span widened.
    store
        .add_trace("chat#1", &trace("c1", "x", 300, 400, "three"))
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let all = store.traces("chat#1").unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!((all[0].call_id.as_str(), all[0].bot.as_str()), ("c1", "x"));
    assert_eq!((all[0].started_ms, all[0].ended_ms), (100, 400));
    assert_eq!(all[0].events.len(), 2);
    assert_eq!(all[0].events[0], first.events[0]);
    assert_eq!(all[1].call_id, "c2");
    assert_eq!(store.traces("chat#2").unwrap().len(), 1);
}

#[test]
fn notes_of_an_older_database_are_none_and_kept_ones_come_back_in_order() {
    use veloce_proto::Event;
    let path = scratch("notes").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert!(store.notes("chat#1").unwrap().is_empty());
    let learned = Event::Learned {
        id: 1,
        summary: "memory_save x".into(),
        tool: "memory_save".into(),
        subject: "x".into(),
        result: "Saved".into(),
    };
    let ended = Event::Passed { id: 1 };
    store
        .add_notes("chat#1", 7, &[learned.clone(), ended.clone()])
        .unwrap();
    store
        .add_notes("chat#2", 3, std::slice::from_ref(&ended))
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.notes("chat#1").unwrap(),
        [(7, learned), (7, ended.clone())]
    );
    assert_eq!(store.notes("chat#2").unwrap(), [(3, ended)]);
}

#[test]
fn traces_and_notes_follow_an_export_and_the_message_ids_move_on_import() {
    use veloce_proto::{Event, Message, Role};
    let dir = scratch("traces-export");
    let source = Store::open(&dir.join("source.db")).unwrap();
    let conv = source.create_conversation("a", None).unwrap();
    let key = veloce_memory::chat_key(conv.id);
    let mut last = 0;
    for _ in 0..3 {
        last = source
            .append(&key, &Message::text(Role::User, "hi"))
            .unwrap();
    }
    let ended = Event::Passed { id: 1 };
    source
        .add_notes(&key, last, std::slice::from_ref(&ended))
        .unwrap();
    source
        .add_trace(&key, &trace("c1", "x", 1, 2, "one"))
        .unwrap();
    let dump = source.dump().unwrap();
    // Through JSON, as an export file.
    let dump: veloce_memory::Dump =
        serde_json::from_str(&serde_json::to_string(&dump).unwrap()).unwrap();

    let restored = Store::open(&dir.join("restored.db")).unwrap();
    restored.restore(&dump).unwrap();
    assert_eq!(restored.notes(&key).unwrap(), [(last, ended.clone())]);
    assert_eq!(restored.traces(&key).unwrap().len(), 1);

    // Other numbers on import: the note must follow its message.
    let merged = Store::open(&dir.join("merged.db")).unwrap();
    let other = merged.create_conversation("z", None).unwrap();
    for _ in 0..5 {
        merged
            .append(
                &veloce_memory::chat_key(other.id),
                &Message::text(Role::User, "x"),
            )
            .unwrap();
    }
    merged.merge(&dump).unwrap();
    let new = merged
        .conversations()
        .unwrap()
        .into_iter()
        .find(|c| c.id != other.id)
        .unwrap();
    let new_key = veloce_memory::chat_key(new.id);
    let (_, messages) = merged.load(&new_key).unwrap();
    let new_last = messages.last().unwrap().0;
    assert_ne!(new_last, last);
    assert_eq!(merged.notes(&new_key).unwrap(), [(new_last, ended)]);
    assert_eq!(merged.traces(&new_key).unwrap()[0].call_id, "c1");
    assert!(
        merged
            .notes(&veloce_memory::chat_key(other.id))
            .unwrap()
            .is_empty()
    );

    // An export from before these tables existed.
    let mut old = serde_json::to_value(&dump).unwrap();
    old.as_object_mut().unwrap().remove("traces");
    old.as_object_mut().unwrap().remove("notes");
    let old: veloce_memory::Dump = serde_json::from_value(old).unwrap();
    let fresh = Store::open(&dir.join("fresh.db")).unwrap();
    fresh.restore(&old).unwrap();
    assert!(fresh.notes(&key).unwrap().is_empty());
    assert!(fresh.traces(&key).unwrap().is_empty());
}

#[test]
fn a_summary_takes_the_notes_of_the_messages_it_covers() {
    use veloce_proto::{Event, Message, Role};
    let store = Store::open(&scratch("notes-summary").join("veloce.db")).unwrap();
    let conv = store.create_conversation("a", None).unwrap();
    let key = veloce_memory::chat_key(conv.id);
    let first = store.append(&key, &Message::text(Role::User, "a")).unwrap();
    let second = store.append(&key, &Message::text(Role::User, "b")).unwrap();
    let ended = Event::Passed { id: 1 };
    store
        .add_notes(&key, first, std::slice::from_ref(&ended))
        .unwrap();
    store
        .add_notes(&key, second, std::slice::from_ref(&ended))
        .unwrap();
    store.summarize(&key, "s", first).unwrap();
    assert_eq!(store.notes(&key).unwrap(), [(second, ended)]);
}

#[test]
fn deleting_a_conversation_deletes_its_traces() {
    let path = scratch("traces-delete").join("veloce.db");
    let store = Store::open(&path).unwrap();
    let kept = store.create_conversation("a", None).unwrap();
    let doomed = store.create_conversation("a", None).unwrap();
    for c in [&kept, &doomed] {
        store
            .add_trace(&veloce_memory::chat_key(c.id), &trace("c", "x", 1, 2, "t"))
            .unwrap();
    }
    store.delete_conversation(doomed.id).unwrap();
    assert!(
        store
            .traces(&veloce_memory::chat_key(doomed.id))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .traces(&veloce_memory::chat_key(kept.id))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_plan_state_is_kept_changed_in_one_step_and_exported() {
    use veloce_memory::Dump;
    use veloce_proto::{PlanPhase, PlanState};
    let dir = scratch("plan-state");
    let path = dir.join("source.db");
    // A database from before the plan: it gains the column.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');",
        )
        .unwrap();
    let source = Store::open(&path).unwrap();
    let state = |version, phase| PlanState {
        path: "/p/.veloce/plans/x.md".into(),
        version,
        phase,
    };
    assert_eq!(source.plan_state(1).unwrap(), None);
    assert!(source.plan_state(9).unwrap().is_none());
    assert!(source.change_plan_state(9, Ok).is_err());
    // The change sees the state it replaces, and a refusal leaves it alone.
    let first = state(1, PlanPhase::Proposed);
    let set = source.change_plan_state(1, |old| {
        assert!(old.is_none());
        Ok(Some(first.clone()))
    });
    assert_eq!(set.unwrap(), Some(first.clone()));
    assert!(
        source
            .change_plan_state(1, |_| Err("no".to_owned()))
            .is_err()
    );
    assert_eq!(source.plan_state(1).unwrap(), Some(first.clone()));
    assert_eq!(
        source.conversation(1).unwrap().unwrap().plan_state,
        Some(first.clone())
    );
    assert_eq!(
        source.conversations().unwrap()[0].plan_state,
        Some(first.clone())
    );
    // Turning the mode on when it was off erases the plan; on again, not.
    source.set_plan(1, false).unwrap();
    assert_eq!(source.plan_state(1).unwrap(), Some(first.clone()));
    source.set_plan(1, true).unwrap();
    assert_eq!(source.plan_state(1).unwrap(), None);
    let approved = state(2, PlanPhase::Approved);
    source
        .change_plan_state(1, |_| Ok(Some(approved.clone())))
        .unwrap();
    source.set_plan(1, true).unwrap();
    assert_eq!(source.plan_state(1).unwrap(), Some(approved.clone()));
    // A preview and the other columns are still read right after it.
    assert_eq!(source.conversation(1).unwrap().unwrap().title, "old");
    source.create_conversation("b", None).unwrap();
    source.set_plan(2, true).unwrap();
    source.set_plan(2, false).unwrap();

    // Export: mode and state, for the conversations that have either.
    let dump = source.dump().unwrap();
    assert_eq!(dump.plans.len(), 1);
    let json = serde_json::to_string(&dump).unwrap();
    let dump: Dump = serde_json::from_str(&json).unwrap();
    let restored = Store::open(&dir.join("restored.db")).unwrap();
    restored.restore(&dump).unwrap();
    let c = restored.conversation(1).unwrap().unwrap();
    assert!(c.plan && c.plan_state == Some(approved.clone()));
    assert!(!restored.conversation(2).unwrap().unwrap().plan);
    let merged = Store::open(&dir.join("merged.db")).unwrap();
    merged.create_conversation("z", None).unwrap();
    merged.merge(&dump).unwrap();
    let c = merged.conversation(2).unwrap().unwrap();
    assert!(c.plan && c.plan_state == Some(approved));
    assert!(
        merged
            .conversation(1)
            .unwrap()
            .unwrap()
            .plan_state
            .is_none()
    );
    // An older export has no `plans`.
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    old.as_object_mut().unwrap().remove("plans");
    let old: Dump = serde_json::from_value(old).unwrap();
    assert!(old.plans.is_empty());
}

#[test]
fn the_goal_state_is_kept_and_a_restart_pauses_the_running_ones() {
    use veloce_proto::{GoalPhase, GoalReason, GoalState};
    let dir = scratch("goal-state");
    let path = dir.join("source.db");
    // A database from before the goal: it gains the column.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'one'), ('a', 'two'), ('a', 'three');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    let goal = |phase| GoalState {
        objective: "Move the tests".into(),
        phase,
        reason: None,
        turn: 3,
        max_turns: 20,
        cap_microusd: Some(5_000_000),
        spent_microusd: 380_000,
        priced_calls: 4,
        unpriced_calls: 0,
        cost_partial: false,
        max_minutes: None,
        started_ms: 1,
        elapsed_ms: 2,
        report: None,
        errors: 0,
        idle_turns: 0,
        from_plan: false,
        note: None,
        waiting: false,
    };
    assert_eq!(store.goal_state(1).unwrap(), None);
    assert!(store.goal_state(9).unwrap().is_none());
    assert!(store.change_goal_state(9, Ok).is_err());
    // A refusal leaves it alone.
    store
        .change_goal_state(1, |_| Ok(Some(goal(GoalPhase::Running))))
        .unwrap();
    assert!(
        store
            .change_goal_state(1, |_| Err("no".to_owned()))
            .is_err()
    );
    assert_eq!(store.goal_state(1).unwrap(), Some(goal(GoalPhase::Running)));
    store
        .change_goal_state(2, |_| Ok(Some(goal(GoalPhase::Reported))))
        .unwrap();
    // The conversation carries it, in the list too.
    let listed = store.conversations().unwrap();
    let of = |id| {
        listed
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .goal_state
            .clone()
    };
    assert_eq!(of(1), Some(goal(GoalPhase::Running)));
    assert_eq!(of(3), None);

    // Only the running one is paused, with its count intact.
    assert_eq!(store.pause_running_goals().unwrap(), [1]);
    let paused = store.goal_state(1).unwrap().unwrap();
    assert_eq!(
        (paused.phase, paused.reason),
        (GoalPhase::Paused, Some(GoalReason::Restart))
    );
    assert_eq!((paused.turn, paused.spent_microusd), (3, 380_000));
    assert_eq!(
        store.goal_state(2).unwrap(),
        Some(goal(GoalPhase::Reported))
    );
    assert!(store.pause_running_goals().unwrap().is_empty());
    // Not exported with the conversation: an imported goal is no goal.
    let dump = store.dump().unwrap();
    assert!(
        !serde_json::to_string(&dump)
            .unwrap()
            .contains("Move the tests")
    );
    // A state this version cannot read is no goal.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE conversations SET goal_state = '{\"phase\":\"later\"}' WHERE id = 3",
            [],
        )
        .unwrap();
    assert_eq!(store.goal_state(3).unwrap(), None);
    assert!(store.pause_running_goals().unwrap().is_empty());
}

#[test]
fn an_older_database_gains_read_at_with_every_conversation_read() {
    let path = scratch("unread-migrate").join("veloce.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old'), ('b', 'older');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert!(store.conversations().unwrap().iter().all(|c| !c.unread));
    // The existing ones are marked read, not just left without a date.
    let db = rusqlite::Connection::open(&path).unwrap();
    let marked: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM conversations WHERE read_at > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(marked, 2);
    // A turn that ends is unread, though it began before the migration.
    store.turn_ended(1).unwrap();
    assert!(store.conversation(1).unwrap().unwrap().unread);
    assert!(!store.conversation(2).unwrap().unwrap().unread);
    drop(store);

    // Opened again, nothing is marked read anew.
    let reopened = Store::open(&path).unwrap();
    assert!(reopened.conversation(1).unwrap().unwrap().unread);
}

#[test]
fn a_database_migrated_stays_readable_by_the_code_of_0_10_0() {
    // The statements of 0.10.0, as they were: columns named, none added.
    let path = scratch("unread-0-10").join("veloce.db");
    let store = Store::open(&path).unwrap();
    let id = store.create_conversation("a", None).unwrap().id;
    store.turn_ended(id).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO conversations(bot, folder, updated) VALUES ('b', NULL, unixepoch())",
        [],
    )
    .unwrap();
    let (bot, goal): (String, Option<String>) = db
        .query_row(
            "SELECT c.bot, c.goal_state FROM conversations c WHERE c.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((bot.as_str(), goal), ("a", None));
    db.execute("UPDATE conversations SET title = 'x' WHERE id = ?1", [id])
        .unwrap();
    // And the new code reads the row the old one wrote.
    let reopened = Store::open(&path).unwrap();
    assert!(!reopened.conversation(id + 1).unwrap().unwrap().unread);
}

#[test]
fn a_conversation_is_unread_after_a_turn_until_it_is_read() {
    let store = Store::open(&scratch("unread").join("veloce.db")).unwrap();
    let id = store.create_conversation("a", None).unwrap().id;
    let unread = |s: &Store| s.conversation(id).unwrap().unwrap().unread;
    assert!(!unread(&store), "new, nothing happened");
    store.turn_ended(id).unwrap();
    assert!(unread(&store));
    assert!(store.conversations().unwrap()[0].unread);
    // Read, and said to have been unread; reading again says nothing.
    assert!(store.mark_read(id).unwrap());
    assert!(!unread(&store));
    assert!(!store.mark_read(id).unwrap());
    // Straight after, in the same millisecond: still ordered.
    store.turn_ended(id).unwrap();
    assert!(unread(&store));
    assert!(store.mark_read(id).unwrap());
    assert!(!unread(&store));
    assert!(store.mark_read(99).is_err());
    assert!(store.turn_ended(99).is_err());
}

#[test]
fn copilot_mode_is_kept_excludes_plan_mode_and_is_exported() {
    let dir = scratch("copilot");
    let path = dir.join("veloce.db");
    // A database from before the mode: it gains the column, off.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY, bot TEXT NOT NULL, folder TEXT,
                 title TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL DEFAULT 0);
             INSERT INTO conversations(bot, title) VALUES ('a', 'old');",
        )
        .unwrap();
    let store = Store::open(&path).unwrap();
    assert!(!store.conversation(1).unwrap().unwrap().copilot);
    assert!(store.set_copilot(9, true).is_err());
    store.set_plan(1, true).unwrap();
    store.set_copilot(1, true).unwrap();
    let c = store.conversation(1).unwrap().unwrap();
    assert!(c.copilot && !c.plan);
    store.set_plan(1, true).unwrap();
    let c = store.conversation(1).unwrap().unwrap();
    assert!(c.plan && !c.copilot);
    store.set_plan(1, false).unwrap();
    store.set_copilot(1, true).unwrap();
    store.create_conversation("b", None).unwrap();

    let reopened = Store::open(&path).unwrap();
    assert!(reopened.conversation(1).unwrap().unwrap().copilot);
    assert!(!reopened.conversation(2).unwrap().unwrap().copilot);

    let dump = reopened.dump().unwrap();
    assert_eq!(dump.copilot, [1]);
    let json = serde_json::to_string(&dump).unwrap();
    let dump: veloce_memory::Dump = serde_json::from_str(&json).unwrap();
    let restored = Store::open(&dir.join("restored.db")).unwrap();
    restored.restore(&dump).unwrap();
    assert!(restored.conversation(1).unwrap().unwrap().copilot);
    assert!(!restored.conversation(2).unwrap().unwrap().copilot);
    let merged = Store::open(&dir.join("merged.db")).unwrap();
    merged.create_conversation("z", None).unwrap();
    merged.merge(&dump).unwrap();
    assert!(!merged.conversation(1).unwrap().unwrap().copilot);
    assert!(merged.conversation(2).unwrap().unwrap().copilot);
    // An older export has no `copilot`.
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    old.as_object_mut().unwrap().remove("copilot");
    let old: veloce_memory::Dump = serde_json::from_value(old).unwrap();
    assert!(old.copilot.is_empty());
}
