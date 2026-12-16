use serde_json::{json, Value};
use tempfile::tempdir;
use vortallum_agent::Store;

#[test]
fn profiles_migrate_and_commit_in_one_transaction() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let db = Store::open(&path).unwrap();
    db.create_chat("a", "Chat").unwrap();
    let draft = db.edit_chat("a", json!({"draft":"work"})).unwrap();
    assert!(draft.get("messages").is_none());
    drop(db);
    // Simulate an existing pre-profile installation.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("DROP TABLE profiles", [])
        .unwrap();
    let db = Store::open(&path).unwrap();
    let backup = rusqlite::Connection::open(path.with_extension("before-profiles.sqlite")).unwrap();
    assert!(!backup
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='profiles' AND type='table')",
            [],
            |row| row.get::<_, bool>(0)
        )
        .unwrap());
    assert_eq!(
        backup
            .query_row("SELECT draft FROM chats WHERE id='a'", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "work"
    );
    assert_eq!(db.profiles().unwrap(), Value::Null);
    let initial = json!({"revision":0,"profiles":[{"id":"test"}]});
    let settings = json!({"profile":"test"});
    let stored = db
        .save_profiles("a", settings.clone(), initial.clone())
        .unwrap();
    assert_eq!(stored["profiles"]["revision"], 1);
    assert_eq!(stored["chat"]["settings"], settings);
    assert_eq!(stored["chat"]["messages"], json!([]));
    assert_eq!(stored["chat"]["draft"], "work");
    assert_eq!(
        db.save_profiles("a", json!({}), initial).unwrap_err(),
        "settings_conflict"
    );
    assert_eq!(
        db.save_profiles("missing", json!({}), stored["profiles"].clone())
            .unwrap_err(),
        "chat_not_found"
    );
    drop(db);
    let db = Store::open(&path).unwrap();
    assert_eq!(db.profiles().unwrap(), stored["profiles"]);
    assert_eq!(db.read_chat("a").unwrap()["settings"], settings);
    let next = db
        .save_profiles("a", json!({}), stored["profiles"].clone())
        .unwrap();
    assert_eq!(next["profiles"]["revision"], 2);
}
