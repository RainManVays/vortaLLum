use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::{tempdir, TempDir};
use vortallum_agent::Store;

fn setup() -> (TempDir, Store, Value) {
    let dir = tempdir().unwrap();
    let db = Store::open(&dir.path().join("store.sqlite")).unwrap();
    db.create_chat("s1", "Новый диалог").unwrap();
    let request = json!({"run_id":"r1","session_id":"s1","agent":true,"text":"Прочитай пример.txt",
                         "settings":{"locale":"ru","policy":"ask_each"}});
    (dir, db, request)
}

fn demo(db: &Store, request: Value, decide: &mut dyn FnMut(&str) -> bool) -> Vec<(String, Value)> {
    let mut events = vec![];
    db.run(
        request,
        &AtomicBool::new(false),
        &mut |kind, data| events.push((kind.to_owned(), data)),
        decide,
        None,
    )
    .unwrap();
    events
}

#[test]
fn fixture_and_reopen() {
    let (dir, db, request) = setup();
    let log = demo(&db, request, &mut |_| true);
    assert_eq!(log[0].0, "tool.requested");
    assert_eq!(
        log[0].1,
        json!({"name":"read_file","arguments":{"path":"пример.txt"},"call_id":"call_1"})
    );
    assert_eq!(log[1].1["decision"], "allow_once");
    assert_eq!(log[2].1["text"], "42\n");
    let answer: String = log
        .iter()
        .skip(3)
        .map(|(_, data)| data["text"].as_str().unwrap())
        .collect();
    assert_eq!(answer, "В файле 42.");
    db.edit_chat("s1", json!({"draft":"later"})).unwrap();
    drop(db);
    let db = Store::open(&dir.path().join("store.sqlite")).unwrap();
    let chat = db.read_chat("s1").unwrap();
    assert_eq!(chat["draft"], "later");
    assert_eq!(
        chat["messages"][1]["tool_calls"][0]["id"],
        chat["messages"][2]["tool_call_id"]
    );
    assert_eq!(chat["messages"][3]["content"], answer);
    assert_eq!(chat["messages"][3]["run_status"], "completed");
    assert_eq!(db.list_chats("ФАЙЛЕ").unwrap()[0]["id"], "s1");
    assert_eq!(db.list_chats("不存在").unwrap(), json!([]));
    assert_eq!(db.list_chats("42").unwrap()[0]["id"], "s1");
}

#[test]
fn rejection_and_stop_during_confirmation() {
    let (_dir, db, mut request) = setup();
    let log = demo(&db, request.clone(), &mut |_| false);
    assert_eq!(log[2].1["status"], "denied");
    request["run_id"] = "r2".into();
    let cancel = AtomicBool::new(false);
    let err = db
        .run(
            request,
            &cancel,
            &mut |_, _| (),
            &mut |_| {
                db.edit_chat("s1", json!({"draft":"следующее сообщение"}))
                    .unwrap();
                cancel.store(true, Ordering::Release);
                true
            },
            None,
        )
        .unwrap_err();
    assert_eq!(err, "cancelled");
    let chat = db.read_chat("s1").unwrap();
    assert_eq!(chat["messages"][6]["status"], "cancelled");
    assert_eq!(chat["draft"], "следующее сообщение");
}

fn real_file(root: &Path, request: &mut Value) {
    fs::write(root.join("пример.txt"), "42\n").unwrap();
    request["workspace"] = json!(root);
    request["text"] = "Замени 42 на 43 в пример.txt".into();
}

#[test]
fn approve_only_once_and_preserve_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, db, mut request) = setup();
    real_file(dir.path(), &mut request);
    let path = dir.path().join("пример.txt");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let log = demo(&db, request.clone(), &mut |_| true);
    assert!(log[3].1["diff"].as_str().unwrap().contains("-42\n+43\n"));
    assert_eq!(log[5].1["status"], "ok");
    assert_eq!(fs::read_to_string(&path).unwrap(), "43\n");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert!(demo(&db, request.clone(), &mut |_| panic!("repeat")).is_empty());
    assert_eq!(
        db.read_chat("s1").unwrap()["messages"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    request["text"] = "another".into();
    assert_eq!(
        db.run(
            request,
            &AtomicBool::new(false),
            &mut |_, _| (),
            &mut |_| true,
            None
        )
        .unwrap_err(),
        "duplicate_run"
    );
}

#[test]
fn deny_write_with_auto_read() {
    let (dir, db, mut request) = setup();
    real_file(dir.path(), &mut request);
    request["settings"]["policy"] = "read".into();
    let log = demo(&db, request, &mut |id| {
        assert_eq!(id, "call_2");
        false
    });
    assert_eq!(log[0].1["auto"], true);
    assert_eq!(log[5].1["status"], "denied");
    assert_eq!(
        fs::read_to_string(dir.path().join("пример.txt")).unwrap(),
        "42\n"
    );
}

#[test]
fn reject_file_changed_after_preview() {
    let (dir, db, mut request) = setup();
    real_file(dir.path(), &mut request);
    let path = dir.path().join("пример.txt");
    let log = demo(&db, request, &mut |id| {
        if id == "call_2" {
            fs::write(&path, "external").unwrap();
        }
        true
    });
    assert_eq!(log[5].1["status"], "error");
    assert_eq!(log[5].1["text"], "Error: file_changed");
    assert_eq!(fs::read_to_string(path).unwrap(), "external");
}

#[test]
fn rejects_symlink_escape() {
    let (dir, db, mut request) = setup();
    let other = tempdir().unwrap();
    let target = other.path().join("private");
    fs::write(&target, "secret").unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("пример.txt")).unwrap();
    request["workspace"] = json!(dir.path());
    let log = demo(&db, request, &mut |_| true);
    assert_eq!(log[2].1["status"], "error");
    assert!(!db.read_chat("s1").unwrap().to_string().contains("secret"));
}

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({"type":"function","id":id,"function":{"name":name,"arguments":args.to_string()}})
}

#[test]
fn transport_validates_whole_array_before_first_action() {
    let (dir, db, mut request) = setup();
    request["workspace"] = json!(dir.path());
    let first = call("a", "write_file", json!({"path":"unsafe","content":"x"}));
    for (i, bad) in [
        first.clone(),
        call("b", "unknown", json!({})),
        call("b", "read_file", json!({"path":"./../other"})),
        call("b", "read_file", json!({"path":".env"})),
        call("b", "read_file", json!({"path":"foo","extra":true})),
    ]
    .into_iter()
    .enumerate()
    {
        request["run_id"] = format!("r{i}").into();
        let err = db
            .run(
                request.clone(),
                &AtomicBool::new(false),
                &mut |_, _| (),
                &mut |_| panic!("invalid request"),
                Some(&mut |_, _| Ok(json!({"role":"assistant","tool_calls":[first,bad]}))),
            )
            .unwrap_err();
        assert!(matches!(
            err.as_str(),
            "duplicate_call_id" | "invalid_arguments" | "permission_denied" | "unsupported_tool"
        ));
    }
    assert!(!dir.path().join("unsafe").exists());
}

#[test]
fn real_transport_pairs_tools_and_retains_partial_on_error() {
    let (dir, db, mut request) = setup();
    request["workspace"] = json!(dir.path());
    let mut round = 0;
    db.run(
        request.clone(),
        &AtomicBool::new(false),
        &mut |_, _| (),
        &mut |_| true,
        Some(&mut |body, emit| {
            round += 1;
            if round == 1 {
                assert_eq!(body["tools"].as_array().unwrap().len(), 10);
                return Ok(json!({"role":"assistant","tool_calls":[
                    call("a","write_file",json!({"path":"notes.txt","content":"Привет"})),
                    call("b","search_content",json!({"path":".","pattern":"ивет"}))
                ]}));
            }
            let history = body["messages"].as_array().unwrap();
            assert_eq!(history[history.len() - 2]["tool_call_id"], "a");
            assert_eq!(history.last().unwrap()["tool_call_id"], "b");
            assert!(history.last().unwrap()["content"]
                .as_str()
                .unwrap()
                .contains("notes.txt:1: Привет"));
            emit("message.delta", json!({"text":"answer"}));
            Ok(json!({"role":"assistant","content":"answer"}))
        }),
    )
    .unwrap();
    request["run_id"] = "r2".into();
    request["agent"] = false.into();
    db.run(
        request,
        &AtomicBool::new(false),
        &mut |_, _| (),
        &mut |_| panic!("no tools"),
        Some(&mut |body, emit| {
            assert!(body.get("tools").is_none());
            emit("message.delta", json!({"text":"old"}));
            emit("message.delta", json!({"text":"partial","reset":true}));
            Err("malformed_stream".into())
        }),
    )
    .unwrap_err();
    let chat = db.read_chat("s1").unwrap();
    let last = chat["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["content"], "partial");
    assert_eq!(last["run_status"], "failed");
}

#[test]
fn crash_after_write_before_recording_does_not_repeat() {
    let (dir, db, mut request) = setup();
    real_file(dir.path(), &mut request);
    let path = dir.path().join("пример.txt");
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        db.run(
            request.clone(),
            &AtomicBool::new(false),
            &mut |kind, payload| {
                if kind == "tool.decided" && payload["call_id"] == "call_2" {
                    fs::write(&path, "already updated").unwrap();
                    panic!("simulated crash");
                }
            },
            &mut |_| true,
            None,
        )
        .unwrap();
    }));
    assert!(panic.is_err());
    drop(db);
    let db = Store::open(&dir.path().join("store.sqlite")).unwrap();
    let chat = db.read_chat("s1").unwrap();
    assert_eq!(chat["messages"][4]["status"], "unknown");
    assert_eq!(chat["messages"][4]["run_status"], "interrupted");
    assert!(db
        .run(
            request,
            &AtomicBool::new(false),
            &mut |_, _| (),
            &mut |_| panic!("repeat"),
            None
        )
        .is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "already updated");
}

#[test]
fn denial_blocks_equivalent_paths_and_late_answers() {
    let (dir, db, mut request) = setup();
    request["workspace"] = json!(dir.path());
    let mut decisions = 0;
    let err = db
        .run(
            request,
            &AtomicBool::new(false),
            &mut |_, _| (),
            &mut |_| {
                decisions += 1;
                false
            },
            Some(&mut |_, _| {
                Ok(json!({"role":"assistant","tool_calls":[
                    call("a","read_file",json!({"path":"foo.txt"})),
                    call("b","read_file",json!({"path":"./foo.txt"}))
                ]}))
            }),
        )
        .unwrap_err();
    assert_eq!(err, "repeated_action");
    assert_eq!(decisions, 1);
    let chat = db.read_chat("s1").unwrap();
    assert_eq!(chat["messages"][2]["status"], "denied");
    assert_eq!(chat["messages"][3]["status"], "cancelled");
}

#[test]
fn create_does_not_overwrite_new_arrival_or_swapped_parent() {
    let (dir, db, mut request) = setup();
    request["workspace"] = json!(dir.path());
    let folder = dir.path().join("sub");
    fs::create_dir(&folder).unwrap();
    let mut round = 0;
    db.run(
        request,
        &AtomicBool::new(false),
        &mut |_, _| (),
        &mut |id| {
            if id == "a" {
                fs::write(folder.join("a"), "keep").unwrap();
            } else {
                fs::rename(&folder, dir.path().join("old")).unwrap();
                fs::create_dir(&folder).unwrap();
            }
            true
        },
        Some(&mut |body, _| {
            round += 1;
            if round == 1 {
                return Ok(json!({"role":"assistant","tool_calls":[
                    call("a","write_file",json!({"path":"sub/a","content":"new"})),
                    call("b","write_file",json!({"path":"sub/b","content":"new"}))
                ]}));
            }
            let history = body["messages"].as_array().unwrap();
            for msg in history.iter().rev().take(2) {
                assert_eq!(msg["content"], "Error: file_changed");
            }
            Ok(json!({"role":"assistant","content":"conflict"}))
        }),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("old/a")).unwrap(),
        "keep"
    );
    assert!(!folder.join("b").exists());
    assert!(!dir.path().join("old/b").exists());
}

#[test]
fn no_file_io_through_plain_chat_or_concurrent_turn() {
    let (dir, db, mut request) = setup();
    request["agent"] = false.into();
    request["workspace"] = json!(dir.path());
    let mut concurrent = request.clone();
    concurrent["run_id"] = "other".into();
    let err = db
        .run(
            request,
            &AtomicBool::new(false),
            &mut |_, _| (),
            &mut |_| panic!("plain chat"),
            Some(&mut |_, _| {
                let busy = db
                    .run(
                        concurrent.clone(),
                        &AtomicBool::new(false),
                        &mut |_, _| (),
                        &mut |_| panic!("busy"),
                        None,
                    )
                    .unwrap_err();
                assert_eq!(busy, "busy");
                Ok(json!({"role":"assistant","tool_calls":[
                    call("blocked","write_file",json!({"path":"test","content":"new"}))
                ]}))
            }),
        )
        .unwrap_err();
    assert_eq!(err, "permission_denied");
    assert!(!dir.path().join("test").exists());
}

#[test]
fn round_limit_counts_model_requests_including_the_final_answer() {
    for limit in [1, 2] {
        let (dir, db, mut request) = setup();
        request["workspace"] = json!(dir.path());
        request["report_rounds"] = json!(true);
        request["settings"]["round_limit"] = json!(limit);
        let mut rounds = vec![];
        let mut turns = 0;
        let mut tools = 0;
        let result = db.run(
            request,
            &AtomicBool::new(false),
            &mut |event, data| match event {
                "agent.round" => rounds.push(data),
                "tool.result" => tools += 1,
                _ => (),
            },
            &mut |_| true,
            Some(&mut |_, _| {
                turns += 1;
                if turns == 1 {
                    Ok(json!({"tool_calls":[
                        call("a", "directory_tree", json!({"path":"."})),
                        call("b", "read_file", json!({"path":"missing.txt"}))
                    ]}))
                } else {
                    Ok(json!({"content":"done"}))
                }
            }),
        );
        assert_eq!(turns, limit);
        assert_eq!(tools, 2);
        assert_eq!(rounds.len(), limit);
        assert_eq!(rounds[0], json!({"round":1,"limit":limit}));
        if limit == 1 {
            assert_eq!(result.unwrap_err(), "round_limit");
        } else {
            result.unwrap();
            assert_eq!(rounds[1], json!({"round":2,"limit":2}));
        }
    }
}

#[test]
fn usage_snapshots_survive_reopen_and_count_each_inference_once() {
    let (dir, db, mut request) = setup();
    request["workspace"] = json!(dir.path());
    let mut round = 0;
    db.run(request,&AtomicBool::new(false),&mut |_,_|{},&mut |_|true,Some(&mut |_,emit|{
        round+=1;
        emit("usage.updated",json!({"prompt_tokens":50,"completion_tokens":1}));
        let sample=json!({"prompt_tokens":50,"cache_n":10,"prompt_n":40,"completion_tokens":5,"total_tokens":55,
          "prompt_ms":20,"prompt_per_second":2000.0,"predicted_ms":100*round,"predicted_per_second":50/round});
        emit("usage.updated",sample.clone());
        emit("usage.updated",sample);
        if round==1{return Ok(json!({"role":"assistant","tool_calls":[call("a","directory_tree",json!({"path":"."}))]}))}
        Ok(json!({"role":"assistant","content":"done"}))
    })).unwrap();
    drop(db);
    let chat = Store::open(&dir.path().join("store.sqlite"))
        .unwrap()
        .read_chat("s1")
        .unwrap();
    let msgs = chat["messages"].as_array().unwrap();
    assert!(msgs[..msgs.len() - 1].iter().all(|m| m["usage"].is_null()));
    let usage = &msgs.last().unwrap()["usage"];
    assert_eq!(usage["calls"].as_array().unwrap().len(), 2);
    assert_eq!(usage["prompt_tokens"], 100);
    assert_eq!(usage["completion_tokens"], 10);
    assert_eq!(usage["total_tokens"], 110);
    assert_eq!(usage["cache_n"], 20);
    assert_eq!(usage["predicted_ms"], 300.0);
    assert_eq!(usage["predicted_per_second"], 100.0 / 3.);
}
