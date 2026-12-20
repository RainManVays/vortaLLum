use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use tempfile::tempdir;
use vortallum_agent::Store;

fn db() -> Store {
    Store::open(std::path::Path::new(":memory:")).unwrap()
}

fn transcript() -> Value {
    json!({"format":"vortaLLum","version":1,"chat":{
        "id":"source1","title":"Старая переписка","updated_at":1577836860,
        "turns":[{"status":"completed","created_at":1577836801,"finished_at":1577836860,"usage":{},
        "messages":[
            {"role":"user","created_at":1577836801,"content":"Посмотри файлы"},
            {"role":"assistant","created_at":1577836810,"content":"","tool_calls":[
                {"type":"function","id":"a","function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}},
                {"type":"function","id":"b","function":{"name":"read_file","arguments":"{\"path\":\"b\"}"}}]},
            {"role":"tool","created_at":1577836820,"content":"42","tool_call_id":"b"},
            {"role":"tool","created_at":1577836830,"content":"43","tool_call_id":"a"},
            {"role":"assistant","created_at":1577836860,"content":"Сорок два"}
        ]}]
    }})
}

#[test]
fn preview_and_reimport_are_idempotent() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let store = Store::open(&path).unwrap();
    let raw = format!("\u{feff}{}", transcript());
    let settings = json!({"agent":true,"policy":"read","workspace":"private-root","theme":"light"});
    for commit in [false, true] {
        let reply = store.import_history(&raw, &settings, commit).unwrap();
        assert_eq!(reply["total"], 1);
        assert_eq!(reply["imported"], 1, "{reply}");
        assert_eq!(reply["duplicates"], 0);
        assert_eq!(reply["ids"].as_array().unwrap().len(), commit as usize);
        assert_eq!(
            store.list_chats("").unwrap().as_array().unwrap().len(),
            commit as usize
        );
    }
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store
            .import_history(&transcript().to_string(), &settings, true)
            .unwrap()["duplicates"],
        1
    );
    let list = store.list_chats("СОРОК").unwrap();
    let id = list[0]["id"].as_str().unwrap();
    let chat = store.read_chat(id).unwrap();
    assert_eq!(
        chat["settings"],
        json!({"theme":"light","policy":"ask_each","workspace":null,"agent":false})
    );
    assert_eq!(chat["updated_at"], 1577836860);
    let source = store.export_chat(id, "json").unwrap();
    assert!(!source.contains("private-root"));
    let export: Value = serde_json::from_str(&source).unwrap();
    assert_eq!(
        export["chat"]["turns"][0]["messages"][0]["created_at"],
        1577836801
    );
    let sql = rusqlite::Connection::open(path).unwrap();
    assert_eq!(sql.query_row("SELECT count(*) FROM tool_calls t JOIN messages m ON m.seq=t.message_seq WHERE decision IS NULL AND json_extract(m.body,'$.tool_call_id')=t.call_id",[],|row|row.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(
        store.import_history(&source, &settings, true).unwrap()["duplicates"],
        1
    );
    let copy = db();
    let imported = copy.import_history(&source, &json!({}), true).unwrap();
    let copied = copy
        .read_chat(imported["ids"][0].as_str().unwrap())
        .unwrap();
    assert_eq!(copied["messages"][2]["tool_call_id"], "b");
    assert_eq!(copied["messages"][3]["content"], "43");
    assert_eq!(
        copy.import_history(&source, &json!({}), true).unwrap()["duplicates"],
        1
    );
}

#[test]
fn invalid_pairs_and_versions_are_not_imported() {
    let store = db();
    for i in 0..7 {
        let mut doc = transcript();
        let bad = &mut doc["chat"]["turns"][0];
        match i {
            0 => bad["messages"][2]["tool_call_id"] = json!("a"),
            1 => bad["messages"][1]["tool_calls"][1]["id"] = json!("a"),
            2 => bad["messages"][1]["tool_calls"][0]["function"]["arguments"] = json!("incomplete"),
            3 => {
                bad["messages"].as_array_mut().unwrap().truncate(3);
            }
            4 => bad["messages"][0]["role"] = json!("tool"),
            5 => bad["messages"][0]["role"] = json!("system"),
            _ => bad["messages"][4]["partial"] = json!(true),
        };
        let report = store
            .import_history(&doc.to_string(), &json!({}), true)
            .unwrap();
        assert_eq!(report["skipped"], 1, "{report}");
        assert_eq!(report["imported"], 0);
        assert!(!report["unsupported"].as_array().unwrap().is_empty());
    }
    assert_eq!(store.list_chats("").unwrap(), json!([]));
}

#[test]
fn rejects_other_formats_and_versions() {
    let store = db();
    let mut foreign = transcript();
    foreign["format"] = json!("other");
    let mut wrong_version = transcript();
    wrong_version["version"] = json!(2);
    for source in [
        foreign.to_string(),
        wrong_version.to_string(),
        transcript()["chat"].to_string(),
        json!([transcript()]).to_string(),
        json!({"id":"other","messages":[]}).to_string(),
        json!({"settings":{"theme":"dark"}}).to_string(),
        "{}".into(),
        "broken".into(),
    ] {
        for commit in [false, true] {
            assert!(store.import_history(&source, &json!({}), commit).is_err());
        }
    }
    assert_eq!(store.list_chats("").unwrap(), json!([]));
}

#[test]
fn incomplete_groups_stay_out_of_context() {
    let mut doc = transcript();
    doc["chat"]["turns"] = json!([
        {"status":"interrupted","created_at":1,"finished_at":2,"messages":[
            {"role":"user","content":"missing","created_at":1},
            {"role":"assistant","content":"partial","partial":true,"created_at":2}]},
        {"status":"completed","created_at":3,"finished_at":4,"messages":[
            {"role":"user","content":"old question","created_at":3},
            {"role":"assistant","content":"old answer","created_at":4}]},
        {"status":"cancelled","created_at":5,"finished_at":6,"messages":[
            {"role":"user","content":"dangling","created_at":5}]}
    ]);
    let store = db();
    let reply = store
        .import_history(&doc.to_string(), &json!({}), true)
        .unwrap();
    let id = reply["ids"][0].as_str().unwrap();
    let before = store.read_chat(id).unwrap();
    assert_eq!(before["messages"][0]["run_status"], "interrupted");
    let request = json!({"session_id":id,"run_id":"new","text":"new question","settings":{}});
    store
        .run(
            request,
            &AtomicBool::new(false),
            &mut |_, _| {},
            &mut |_| panic!(),
            Some(&mut |body, _| {
                let messages = body["messages"].as_array().unwrap();
                assert_eq!(messages[0]["role"], "system");
                assert_eq!(
                    &messages[1..],
                    &[
                        json!({"role":"user","content":"old question"}),
                        json!({"role":"assistant","content":"old answer"}),
                        json!({"role":"user","content":"new question"}),
                    ]
                );
                Ok(json!({"role":"assistant","content":"new answer"}))
            }),
        )
        .unwrap();
}

#[test]
fn json_roundtrip_checks_attached_bytes_and_markdown_keeps_text_inert() {
    let store = db();
    store.create_chat("a", "Chat").unwrap();
    let files = store
        .stage_attachments(
            "a",
            vec![("пример.txt".into(), "text/plain".into(), b"hello".to_vec())],
        )
        .unwrap();
    let request = json!({"session_id":"a","run_id":"r1","text":"![label](https://example.org)",
        "settings":{"secret":"must-hide"},"attachment_ids":[files[0]["id"]]});
    store
        .run(
            request,
            &AtomicBool::new(false),
            &mut |_, _| {},
            &mut |_| panic!(),
            Some(&mut |_, emit| {
                emit(
                    "usage.updated",
                    json!({"prompt_tokens":42,"cache_n":11,"secret":"must-hide",
                        "ttft_ms":0.1172351349213123,
                        "budget":{"window":8192,"reserve":1024,"input":42,
                            "omitted":8,"remaining":7126,"private":"must-hide"}}),
                );
                Ok(json!({"role":"assistant","content":"answer"}))
            }),
        )
        .unwrap();
    let md = store.export_chat("a", "markdown").unwrap();
    assert!(md.contains("\n    ![label]") && md.contains("пример.txt"));
    let source = store.export_chat("a", "json").unwrap();
    assert!(!source.contains("must-hide"));
    assert_eq!(store.export_chat("a", "json").unwrap(), source);
    assert_eq!(store.export_chat("a", "markdown").unwrap(), md);
    let same = store.import_history(&source, &json!({}), true).unwrap();
    assert_eq!(same["duplicates"], 1);
    assert_eq!(same["imported"], 0);
    let copy = db();
    let report = copy.import_history(&source, &json!({}), true).unwrap();
    let id = report["ids"][0].as_str().unwrap();
    let chat = copy.read_chat(id).unwrap();
    assert_eq!(chat["messages"][0]["attachments"][0]["name"], "пример.txt");
    assert_eq!(chat["messages"][1]["usage"]["cache_n"], 11);
    assert_eq!(
        chat["messages"][1]["usage"]["calls"][0]["budget"],
        json!({"window":8192,"reserve":1024,"input":42,"omitted":8,"remaining":7126})
    );
    let mut bad: Value = serde_json::from_str(&source).unwrap();
    bad["chat"]["turns"][0]["messages"][0]["attachments"][0]["base64"] = json!("ZmFrZQ==");
    let report = copy
        .import_history(&bad.to_string(), &json!({}), true)
        .unwrap();
    assert_eq!(report["skipped"], 1);
    assert!(report["unsupported"]
        .to_string()
        .contains("attachment_checksum"));
}

#[test]
fn rejects_active_tool_states_and_dense_json_before_import() {
    let store = db();
    for state in ["executing", "pending", "active"] {
        let mut source = transcript();
        source["chat"]["turns"][0]["messages"][2]["status"] = json!(state);
        let report = store
            .import_history(&source.to_string(), &json!({}), true)
            .unwrap();
        assert_eq!(report["skipped"], 1);
    }
    let dense = format!("[{}0]", "0,".repeat(530000));
    assert_eq!(
        store.import_history(&dense, &json!({}), true).unwrap_err(),
        "history_too_large"
    );
    assert_eq!(store.list_chats("").unwrap(), json!([]));
    let mut quoted = transcript();
    quoted["chat"]["turns"][0]["messages"][0]["content"] = json!(",[{".repeat(180000));
    let report = store
        .import_history(&quoted.to_string(), &json!({}), true)
        .unwrap();
    assert_eq!(report["imported"], 1);
}

#[test]
fn matches_and_deletion_follow_the_same_chat_across_restarts() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let store = Store::open(&path).unwrap();
    store.create_chat("other", "Соседний").unwrap();
    let mut raw = transcript();
    raw["chat"]["turns"][0]["messages"][0]["content"] = json!("Встреча, завтра в 15:00");
    raw["chat"]["turns"][0]["messages"][4]["content"] = json!("ВСТРЕЧА\nЗАВТРА");
    let source = raw.to_string();
    let result = store.import_history(&source, &json!({}), true).unwrap();
    let id = result["ids"][0].as_str().unwrap();
    assert_eq!(
        result["preview"],
        json!({"title":"Старая переписка","messages":5,"files":0,"bytes":source.len(),"first":1577836801,"last":1577836860})
    );
    assert_eq!(
        store.import_history(&source, &json!({}), false).unwrap()["existing_id"],
        id
    );
    let list = store.list_chats("встреча завтра").unwrap();
    let chat = store.read_chat(id).unwrap();
    assert_eq!(
        list[0]["matches"],
        json!([chat["messages"][0]["seq"], chat["messages"][4]["seq"]])
    );
    assert_eq!(list[0]["snippet"], "Встреча, завтра в 15:00");
    assert_eq!(
        store.list_chats("переписка").unwrap()[0]["title_match"],
        true
    );
    for flag in ["pinned", "archived"] {
        store.flag_chat(id, flag, true).unwrap();
    }
    let file = ("log.txt".into(), "text/plain".into(), b"shared".to_vec());
    for owner in [id, "other"] {
        store.stage_attachments(owner, vec![file.clone()]).unwrap();
    }
    let preview = store.preview_delete(id).unwrap();
    assert_eq!(preview["messages"], 5);
    assert_eq!(preview["files"], 1);
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.list_chats("").unwrap()[0]["id"], id);
    assert_eq!(store.read_chat(id).unwrap()["archived"], true);
    store.edit_chat(id, json!({"draft":"new text"})).unwrap();
    assert_eq!(
        store
            .delete_chat(id, preview["token"].as_str().unwrap())
            .unwrap_err(),
        "chat_changed"
    );
    let token = store.preview_delete(id).unwrap();
    store
        .delete_chat(id, token["token"].as_str().unwrap())
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(store.read_chat(id).is_err());
    assert_eq!(store.list_chats("встреча").unwrap(), json!([]));
    assert_eq!(store.list_chats("").unwrap().as_array().unwrap().len(), 1);
    assert_eq!(
        store.read_chat("other").unwrap()["attachments"][0]["name"],
        "log.txt"
    );
    assert_eq!(
        store.import_history(&source, &json!({}), true).unwrap()["imported"],
        1
    );
}
