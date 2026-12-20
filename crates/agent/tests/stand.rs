use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::sync::Arc;
use tempfile::tempdir;
use vortallum_agent::{stand::StandStore, Store};

fn job() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/comparison.json")).unwrap()
}

fn run(batch: &Value, index: usize) -> &str {
    batch["runs"][index]["run_id"].as_str().unwrap()
}

fn id(batch: &Value) -> &str {
    batch["comparison_id"].as_str().unwrap()
}

fn complete(db: &StandStore, run_id: &str) {
    db.update(run_id, "running", &json!({})).unwrap();
    let result = json!({"text":"42","reasoning":"Read file","usage":{"completion_tokens":1}});
    db.update(run_id, "completed", &result).unwrap();
    db.update(run_id, "completed", &result).unwrap();
}

#[test]
fn retry_preserves_a_rejects_stale_requests_and_ignores_late_results() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("stand.sqlite");
    let db = StandStore::open(&path).unwrap();
    assert_eq!(db.list().unwrap(), json!([]));
    let pair = db.enqueue("first", None, &job(), false).unwrap();
    assert_eq!(pair["created"], true);
    let id = id(&pair);
    let a = run(&pair, 0);
    let b = run(&pair, 1);
    assert_ne!(a, b);
    assert_eq!(db.list().unwrap()[0]["status"], "queued");
    assert_eq!(
        db.enqueue("second", Some(id), &job(), true).unwrap_err(),
        "busy"
    );
    assert!(db.select(id, b).is_err());
    assert!(db.delete(id).is_err());
    complete(&db, a);
    db.select(id, a).unwrap();
    db.update(b, "running", &json!({})).unwrap();
    assert_eq!(db.list().unwrap()[0]["status"], "running");
    db.update(b, "cancelled", &json!({"text":"partial"}))
        .unwrap();
    assert!(db.update(b, "completed", &json!({"text":"late"})).is_err());
    assert_eq!(db.list().unwrap()[0]["status"], "cancelled");
    drop(db);
    let db = StandStore::open(&path).unwrap();
    let first = db.read(id).unwrap();
    assert_eq!(first["job"], job());
    assert_eq!(first["runs"][0]["text"], "42");
    assert_eq!(first["runs"][0]["usage"]["completion_tokens"], 1);
    assert_eq!(first["runs"][1]["text"], "partial");
    assert_eq!(first["selected_run_id"], a);
    for changed in ["prompt", "files", "A"] {
        let mut stale = job();
        match changed {
            "files" => stale["files"][0]["text"] = json!("tampered"),
            "A" => stale["A"]["seed"] = json!(7),
            _ => stale["prompt"] = json!("different"),
        }
        assert_eq!(
            db.enqueue("second", Some(id), &stale, true).unwrap_err(),
            "stale_plan"
        );
    }
    let mut other = job();
    other["B"]["seed"] = json!(123);
    assert_eq!(
        db.enqueue("first", None, &other, false).unwrap_err(),
        "request_conflict"
    );
    let retry = db.enqueue("second", Some(id), &other, true).unwrap();
    assert_eq!(retry["runs"].as_array().unwrap().len(), 1);
    assert_eq!(retry["runs"][0]["generation"], 2);
    assert_eq!(retry["runs"][0]["variant"], "B");
    let new_b = run(&retry, 0);
    assert_ne!(new_b, b);
    complete(&db, new_b);
    assert_eq!(db.list().unwrap()[0]["status"], "completed");
    db.select(id, new_b).unwrap();
    db.select(id, new_b).unwrap();
    let latest = db.read(id).unwrap();
    assert_eq!(latest["selected_run_id"], new_b);
    assert_eq!(latest["runs"][1]["profile"], job()["B"]);
    assert_eq!(latest["job"], other);
    let replay = db.enqueue("first", None, &job(), false).unwrap();
    assert_eq!(replay["created"], false);
    assert_eq!(replay["runs"], first["runs"]);
    assert_eq!(db.read(id).unwrap(), latest);
}

#[test]
fn survives_interrupted_pair_and_never_chooses_across_experiments() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("stand.sqlite");
    let db = StandStore::open(&path).unwrap();
    let first = db.enqueue("1", None, &job(), false).unwrap();
    db.update(run(&first, 0), "running", &json!({})).unwrap();
    drop(db);
    let db = StandStore::open(&path).unwrap();
    let interrupted = db.read(id(&first)).unwrap();
    for index in 0..2 {
        assert_eq!(interrupted["runs"][index]["status"], "interrupted");
    }
    assert!(db.enqueue("2", Some(id(&first)), &job(), true).is_err());
    let next = db.enqueue("2", Some(id(&first)), &job(), false).unwrap();
    assert_eq!(next["runs"][0]["generation"], 2);
    complete(&db, run(&next, 0));
    db.update(run(&next, 1), "failed", &json!({"error":"context_full"}))
        .unwrap();
    assert_eq!(db.list().unwrap()[0]["status"], "failed");
    let second = db.enqueue("3", None, &job(), false).unwrap();
    assert_ne!(id(&first), id(&second));
    assert_eq!(db.list().unwrap()[0]["comparison_id"], id(&second));
    assert!(db.select(id(&second), run(&next, 0)).is_err());
    db.delete(id(&first)).unwrap();
    assert!(db.read(id(&first)).is_err());
    assert_eq!(db.list().unwrap().as_array().unwrap().len(), 1);
    drop(db);
    let raw = Connection::open(path).unwrap();
    let n: i64 = raw
        .query_row("SELECT count(*) FROM comparison_runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn refuses_other_databases_and_fails_closed_without_touching_chat() {
    let dir = tempdir().unwrap();
    let history = dir.path().join("history.sqlite");
    let path = dir.path().join("stand.sqlite");
    let chat = Store::open(&history).unwrap();
    chat.create_chat("c", "Test").unwrap();
    chat.edit_chat(
        "c",
        json!({"settings":{"policy":"full"},"draft":"CHAT_PRIVATE"}),
    )
    .unwrap();
    chat.stage_attachments(
        "c",
        vec![("info.txt".into(), "text/plain".into(), b"secret".to_vec())],
    )
    .unwrap();
    let before = chat.read_chat("c").unwrap();
    assert!(!path.exists());
    assert!(StandStore::open(&history).is_err());
    assert!(StandStore::open(dir.path()).is_err());
    symlink(&history, dir.path().join("alias")).unwrap();
    assert!(StandStore::open(&dir.path().join("alias")).is_err());
    fs::write(&path, b"broken").unwrap();
    assert!(StandStore::open(&path).is_err());
    assert_eq!(chat.read_chat("c").unwrap(), before);
    fs::remove_file(&path).unwrap();
    let db = StandStore::open(&path).unwrap();
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let mut invalid = job();
    invalid["chat_id"] = json!("c");
    assert!(db.enqueue("1", None, &invalid, false).is_err());
    let pair = db.enqueue("1", None, &job(), false).unwrap();
    complete(&db, run(&pair, 0));
    complete(&db, run(&pair, 1));
    db.select(id(&pair), run(&pair, 1)).unwrap();
    assert!(!db
        .read(id(&pair))
        .unwrap()
        .to_string()
        .contains("CHAT_PRIVATE"));
    db.save_profile("модель", &job()["A"]).unwrap();
    assert_eq!(chat.list_chats("example.txt").unwrap(), json!([]));
    assert_eq!(chat.read_chat("c").unwrap(), before);
    db.delete(id(&pair)).unwrap();
    assert_eq!(chat.read_chat("c").unwrap(), before);
}

#[test]
fn profile_library_is_persistent_and_names_are_validated() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("stand.sqlite");
    let db = StandStore::open(&path).unwrap();
    for bad in ["", "  ", " tabs", "x\ny", &"a".repeat(129)] {
        assert!(db.save_profile(bad, &job()["A"]).is_err());
    }
    db.save_profile("Код", &job()["A"]).unwrap();
    assert_eq!(
        db.save_profile("Код", &job()["B"]).unwrap_err(),
        "profile_exists"
    );
    drop(db);
    let db = StandStore::open(&path).unwrap();
    assert_eq!(
        db.list_profiles().unwrap(),
        json!([{"name":"Код","profile":job()["A"]}])
    );
    db.delete_profile("Код").unwrap();
    assert_eq!(db.list_profiles().unwrap(), json!([]));
    let journal = path.with_extension("sqlite-journal");
    assert!(!journal.exists() || journal.metadata().unwrap().len() == 0);
}

#[test]
fn concurrent_delivery_creates_one_pair_and_partial_insertion_rolls_back() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("stand.sqlite");
    drop(StandStore::open(&path).unwrap());
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER fail_second BEFORE INSERT ON comparison_runs WHEN NEW.variant='B'
         BEGIN SELECT RAISE(FAIL,'simulate failure'); END;",
    )
    .unwrap();
    drop(raw);
    let db = StandStore::open(&path).unwrap();
    assert!(db.enqueue("r", None, &job(), false).is_err());
    assert_eq!(db.list().unwrap(), json!([]));
    drop(db);
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("DROP TRIGGER fail_second").unwrap();
    drop(raw);
    let db = Arc::new(StandStore::open(&path).unwrap());
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let db = db.clone();
            std::thread::spawn(move || db.enqueue("r", None, &job(), false).unwrap())
        })
        .collect();
    let responses: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(responses.iter().filter(|r| r["created"] == true).count(), 1);
    assert!(responses.iter().all(|r| r["runs"] == responses[0]["runs"]));
    assert_eq!(db.list().unwrap().as_array().unwrap().len(), 1);
    drop(db);
    let raw = Connection::open(&path).unwrap();
    raw.execute("UPDATE comparisons SET files='[]'", [])
        .unwrap();
    drop(raw);
    let db = StandStore::open(&path).unwrap();
    assert_eq!(db.read(id(&responses[0])).unwrap_err(), "invalid_snapshot");
}
