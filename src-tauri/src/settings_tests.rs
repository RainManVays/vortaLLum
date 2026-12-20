use super::*;
use std::sync::mpsc;

fn call(s: &Arc<Service>, op: &str, args: Value) -> Reply {
    s.api(op, args, Arc::new(|_| {}))
}

fn init(dir: &tempfile::TempDir) -> (Arc<Service>, Value) {
    let service = Service::open(dir.path().into(), dir.path().into()).unwrap();
    let data = call(&service, "bootstrap", json!({})).unwrap();
    (service, data)
}

fn request(data: &Value) -> Value {
    json!({"id":data["chat"]["id"],"profiles":data["profiles"],"settings":data["chat"]["settings"]})
}

#[test]
fn round_limit_migrates_and_keeps_model_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let (s, first) = init(&dir);
    let id = first["chat"]["id"].as_str().unwrap();
    let mut old = request(&first);
    old["profiles"]["common"]
        .as_object_mut()
        .unwrap()
        .remove("round_limit");
    old["settings"]
        .as_object_mut()
        .unwrap()
        .remove("round_limit");
    s.store
        .save_profiles(id, old["settings"].take(), old["profiles"].take())
        .unwrap();
    drop(s);
    let (s, data) = init(&dir);
    assert_eq!(data["profiles"]["common"]["round_limit"], 24);
    let mut args = request(&data);
    let preset = data["chat"]["settings"]["preset"].as_str().unwrap();
    args["profiles"]["common"]["round_limit"] = json!(48);
    args["profiles"]["overrides"][preset]["round_limit"] = json!(128);
    let saved = call(&s, "save_profiles", args).unwrap();
    assert_eq!(saved["chat"]["settings"]["round_limit"], 128);
    drop(s);
    let (s, data) = init(&dir);
    assert_eq!(data["chat"]["settings"]["round_limit"], 128);
    for value in [json!(0), json!(129), json!(2.5), Value::Null] {
        let mut args = request(&data);
        args["profiles"]["overrides"][preset]["round_limit"] = value;
        assert!(call(&s, "save_profiles", args).is_err());
    }
    let mut args = request(&data);
    args["profiles"]["overrides"] = json!({});
    let saved = call(&s, "save_profiles", args).unwrap();
    assert_eq!(saved["chat"]["settings"]["round_limit"], 48);
}

#[test]
fn fonts_are_global_independent_and_backfilled_for_old_chats() {
    let dir = tempfile::tempdir().unwrap();
    let (s, first) = init(&dir);
    let id = first["chat"]["id"].as_str().unwrap();
    let mut old = request(&first);
    for key in ["ui_font_size", "chat_font_size"] {
        old["profiles"]["common"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        old["settings"].as_object_mut().unwrap().remove(key);
    }
    s.store
        .save_profiles(id, old["settings"].take(), old["profiles"].take())
        .unwrap();
    drop(s);
    let (s, data) = init(&dir);
    assert_eq!(data["profiles"]["common"]["ui_font_size"], 14);
    assert_eq!(data["profiles"]["common"]["chat_font_size"], 15);
    let mut change = request(&data);
    change["profiles"]["common"]["chat_font_size"] = json!(26);
    let saved = call(&s, "save_profiles", change).unwrap();
    assert_eq!(saved["chat"]["settings"]["ui_font_size"], 14);
    let other = call(&s, "create_chat", json!({"settings":first["defaults"]})).unwrap();
    assert_eq!(other["settings"]["chat_font_size"], 26);
    let mut change = request(&saved);
    change["profiles"]["common"]["ui_font_size"] = json!(12);
    call(&s, "save_profiles", change).unwrap();
    drop(s);
    let (s, data) = init(&dir);
    assert_eq!(data["chat"]["id"], other["id"]);
    for chat in [
        data["chat"].clone(),
        call(&s, "read_chat", json!({"id":id})).unwrap(),
    ] {
        assert_eq!(chat["settings"]["chat_font_size"], 26);
        assert_eq!(chat["settings"]["ui_font_size"], 12);
    }
}

#[test]
fn font_bounds_and_global_scope_are_checked_before_commit() {
    let dir = tempfile::tempdir().unwrap();
    let (s, data) = init(&dir);
    for (key, max) in [("chat_font_size", 26), ("ui_font_size", 20)] {
        for bad in [
            json!(11),
            json!(max + 1),
            json!(14.5),
            json!(null),
            json!("15"),
        ] {
            let mut args = request(&data);
            args["profiles"]["common"][key] = bad;
            assert!(call(&s, "save_profiles", args).unwrap_err().contains(key));
        }
        let mut args = request(&data);
        args["profiles"]["overrides"]["other"] = json!({key:15});
        assert!(call(&s, "save_profiles", args)
            .unwrap_err()
            .contains("overrides"));
    }
    assert_eq!(s.store.profiles().unwrap(), data["profiles"]);
}

#[test]
fn deferred_save_has_one_result_before_finish_and_cancels_with_turn() {
    for cancel in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (s, data) = init(&dir);
        let mut args = request(&data);
        args["settings"]["engine"] = json!("demo");
        args["settings"]["agent"] = json!(true);
        args["profiles"]["common"]["engine"] = json!("demo");
        args["profiles"]["common"]["theme"] = json!("dark");
        args["profiles"]["common"]["context"] = json!(4096);
        args["profiles"]["common"]["chat_font_size"] = json!(20);
        let (tx, rx) = mpsc::channel();
        s.api("send_message", json!({"id":args["id"], "run_id":"turn", "text":"Задай вопрос","settings":args["settings"]}),
            Arc::new(move |v| tx.send(v).unwrap())).unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let question = loop {
            let e = next();
            assert_ne!(e["kind"], "run.finished", "{e}");
            if e["kind"] == "question.requested" {
                break e["payload"]["call_id"].clone();
            }
        };
        let save = |args| call(&s, "save_profiles", args);
        assert_eq!(save(args.clone()).unwrap_err(), "busy");
        args["after_run_id"] = json!("old");
        assert_eq!(save(args.clone()).unwrap_err(), "stale_decision");
        args["after_run_id"] = json!("turn");
        let mut invalid = args.clone();
        invalid["id"] = json!("other-chat");
        assert_eq!(save(invalid).unwrap_err(), "stale_decision");
        let mut stale = args.clone();
        stale["profiles"]["revision"] = json!(0);
        assert_eq!(save(stale).unwrap_err(), "settings_conflict");
        assert_eq!(
            save(args.clone()).unwrap(),
            json!({"deferred":true,"run_id":"turn","revision":1})
        );
        assert_eq!(save(args.clone()).unwrap_err(), "busy");
        assert_eq!(s.store.profiles().unwrap(), data["profiles"]);
        if cancel {
            call(&s, "cancel_run", json!({"run_id":"turn"})).unwrap();
        } else {
            call(
                &s,
                "answer_question",
                json!({"run_id":"turn","call_id":question,"answer":"yes"}),
            )
            .unwrap();
        }
        let mut decision = None;
        let done = loop {
            let e = next();
            match e["kind"].as_str().unwrap() {
                "run.finished" => break e,
                "settings.applied" | "settings.failed" => assert!(decision.replace(e).is_none()),
                "model.state" => panic!("demo reloaded: {e}"),
                _ => {}
            }
        };
        let decision = decision.unwrap();
        assert_eq!(decision["seq"].as_u64().unwrap() + 1, done["seq"]);
        let saved = s.store.profiles().unwrap();
        if cancel {
            assert_eq!(decision["kind"], "settings.failed");
            assert_eq!(decision["payload"]["error"], "cancelled");
            assert_eq!(saved, data["profiles"]);
            assert_eq!(done["payload"]["status"], "cancelled");
        } else {
            assert_eq!(decision["kind"], "settings.applied");
            assert_eq!(decision["payload"]["profiles"], saved);
            assert_eq!(saved["revision"], 2);
            let settings = &decision["payload"]["chat"]["settings"];
            assert_eq!(settings["chat_font_size"], 20);
            assert_eq!(settings["context"], 4096);
            assert_eq!(settings["theme"], "dark");
            assert_eq!(done["payload"]["status"], "completed");
        }
        assert_eq!(save(args).unwrap_err(), "stale_decision");
    }
}

#[test]
fn reload_is_once_and_only_for_loaded_models_with_load_changes() {
    for scenario in [
        "mixed",
        "generation",
        "empty",
        "to-demo",
        "from-demo",
        "failed",
        "cancel",
        "failed-turn",
        "conflict",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (s, data) = init(&dir);
        let mut settings = data["chat"]["settings"].clone();
        let mut profiles = data["profiles"].clone();
        let mut previous = settings.clone();
        if scenario == "empty" {
            previous = Value::Null;
        }
        if scenario == "from-demo" {
            previous["engine"] = json!("demo");
        }
        s.runtime.lock().unwrap().settings = previous;
        for target in [&mut settings, &mut profiles["common"]] {
            target["temperature"] = json!(0.9);
            target["theme"] = json!("dark");
            target["ui_font_size"] = json!(16);
            if scenario != "generation" {
                target["context"] = json!(4096);
            }
            if scenario == "to-demo" {
                target["engine"] = json!("demo");
            }
        }
        if scenario == "conflict" {
            profiles["revision"] = json!(0);
        }
        let run = Run {
            id: "turn".to_owned(),
            chat: field(&data["chat"], "id").unwrap().to_owned(),
            cancel: AtomicBool::new(false),
            decision: Mutex::default(),
            deferred: Mutex::new(Deferred::Pending {
                settings: settings.clone(),
                profiles,
            }),
            wake: Condvar::new(),
        };
        let mut calls = 0;
        let result = s
            .finish_deferred(&run, scenario != "failed-turn", |target| {
                assert_eq!(target, &settings);
                calls += 1;
                if scenario == "cancel" {
                    run.cancel();
                }
                if scenario == "failed" {
                    return Err("load_failed".to_owned());
                }
                Ok(())
            })
            .unwrap();
        assert!(s.finish_deferred(&run, true, |_| unreachable!()).is_none());
        assert_eq!(
            calls,
            usize::from(matches!(scenario, "mixed" | "failed" | "cancel")),
            "{scenario}"
        );
        let failure = match scenario {
            "cancel" => Some("cancelled"),
            "failed" => Some("load_failed"),
            "failed-turn" => Some("run_failed"),
            "conflict" => Some("settings_conflict"),
            _ => None,
        };
        if let Some(error) = failure {
            assert_eq!(result.unwrap_err(), error);
            assert_eq!(s.store.profiles().unwrap(), data["profiles"]);
        } else {
            assert_eq!(result.unwrap()["chat"]["settings"], settings);
        }
    }
}

#[test]
fn appearance_changes_in_another_chat_preserve_the_resident_model() {
    let dir = tempfile::tempdir().unwrap();
    let (s, data) = init(&dir);
    let loaded = data["chat"]["settings"].clone();
    let mut other = loaded.clone();
    other["preset"] = json!("other-model");
    let chat = call(&s, "create_chat", json!({"settings":other})).unwrap();
    s.runtime.lock().unwrap().settings = loaded.clone();
    let mut change = request(&data);
    change["id"] = chat["id"].clone();
    change["settings"] = other.clone();
    change["profiles"]["common"]["ui_font_size"] = json!(17);
    change["profiles"]["overrides"]["other-model"] = json!({"context":4096});
    let saved = call(&s, "save_profiles", change).unwrap();
    assert_eq!(s.runtime.lock().unwrap().settings, loaded);
    let mut change = request(&saved);
    change["profiles"]["common"]["context"] = json!(2048);
    call(&s, "save_profiles", change).unwrap();
    assert!(s.runtime.lock().unwrap().settings.is_null());
    s.runtime.lock().unwrap().settings = loaded;
    call(
        &s,
        "edit_chat",
        json!({"id":data["chat"]["id"],"patch":{"settings":other}}),
    )
    .unwrap();
    assert!(s.runtime.lock().unwrap().settings.is_null());
}

#[test]
#[ignore = "T16 live isolated Qwen2.5 1.5B Q8 on native CPU only"]
fn live_t16_native_cpu_deferred_reload() {
    const PRESET: &str = "qwen2.5-1.5b-instruct-q8";
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let s = Service::open(root.into(), dir.path().into()).unwrap();
    let data = call(&s, "bootstrap", json!({})).unwrap();
    let mut args = request(&data);
    args["settings"]["preset"] = json!(PRESET);
    args["profiles"]["overrides"][PRESET] = json!({
        "engine":"native","mode":"cpu","context":2048,"max_tokens":32,"temperature":0.0
    });
    let initial = call(&s, "save_profiles", args).unwrap();
    let mut change = request(&initial);
    change["after_run_id"] = json!("first");
    change["profiles"]["overrides"][PRESET]["context"] = json!(4096);
    change["profiles"]["common"]["theme"] = json!("dark");
    change["profiles"]["common"]["chat_font_size"] = json!(17);
    let send = |run: &str, chat: &Value, deferred: Option<Value>| {
        let cfg = &chat["settings"];
        assert_eq!(cfg["engine"], "native");
        assert_eq!(cfg["mode"], "cpu");
        assert_eq!(cfg["preset"], PRESET);
        let (tx, rx) = mpsc::channel();
        let pending = Mutex::new(deferred);
        let service = s.clone();
        let output = Arc::new(move |e: Value| {
            // Queue synchronously on the first token, while the initial
            // model still holds the runtime lock.
            let receipt = if e["kind"] == "message.delta" {
                pending
                    .lock()
                    .unwrap()
                    .take()
                    .map(|args| call(&service, "save_profiles", args))
            } else {
                None
            };
            tx.send((e, receipt)).unwrap();
        });
        s.api(
            "send_message",
            json!({"id":chat["id"], "run_id":run, "settings":cfg,
            "text":"What is two plus two? Answer only with a digit."}),
            output,
        )
        .unwrap();
        let mut events = Vec::new();
        let mut queued = false;
        loop {
            let (event, receipt) = rx.recv_timeout(Duration::from_secs(90)).unwrap();
            if let Some(result) = receipt {
                assert_eq!(result.unwrap()["deferred"], true);
                assert!(!queued);
                queued = true;
            }
            if event["kind"] == "run.finished" {
                assert_eq!(event["payload"]["status"], "completed", "{event}");
                break;
            }
            events.push(event);
        }
        assert_eq!(queued, run == "first");
        events
    };
    let first = send("first", &initial["chat"], Some(change));
    let before = first
        .iter()
        .find(|e| e["kind"] == "model.state" && e["payload"]["state"] == "ready")
        .unwrap();
    assert_eq!(before["payload"]["n_ctx"], 2048);
    let after = s.status();
    assert_eq!(after["state"], "ready");
    assert_eq!(after["n_ctx"], 4096);
    assert_ne!(before["payload"]["pid"], after["pid"]);
    assert_eq!(
        before["payload"]["generation"].as_u64().unwrap() + 1,
        after["generation"]
    );
    let last_delta = first
        .iter()
        .rposition(|e| e["kind"] == "message.delta")
        .unwrap();
    let reload = first
        .iter()
        .position(|e| e["kind"] == "model.state" && e["payload"]["pid"] == after["pid"])
        .unwrap();
    assert!(reload > last_delta);
    let applied = first.last().unwrap();
    assert_eq!(applied["kind"], "settings.applied", "{applied}");
    let chat = call(&s, "read_chat", json!({"id":initial["chat"]["id"]})).unwrap();
    assert_eq!(chat["settings"]["context"], 4096);
    assert_eq!(chat["settings"]["chat_font_size"], 17);
    assert_eq!(chat["settings"]["theme"], "dark");
    assert_eq!(chat["messages"][1]["profile"]["context"], 2048);
    let second = send("second", &chat, None);
    assert!(second.iter().all(|e| e["kind"] != "model.state"
        || e["payload"]["state"] == "ready" && e["payload"]["pid"] == after["pid"]));
    let reused = s.status();
    for key in ["generation", "n_ctx", "pid"] {
        assert_eq!(reused[key], after[key]);
    }
    let chat = call(&s, "read_chat", json!({"id":chat["id"]})).unwrap();
    assert_eq!(chat["messages"][3]["profile"]["context"], 4096);
    eprintln!(
        "T16 native CPU Qwen2.5 1.5B: 2048 pid {} -> 4096 pid {}, next turn 4096 pid {}",
        before["payload"]["pid"], after["pid"], reused["pid"]
    );
    s.reset(true);
}

#[test]
fn threads_and_log_preferences_are_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let (s, data) = init(&dir);
    assert_eq!(data["defaults"]["threads"], crate::hardware::logical_cpus());
    assert_eq!(data["profiles"]["common"]["threads_auto"], true);
    let mut args = request(&data);
    args["profiles"]["common"]
        .as_object_mut()
        .unwrap()
        .remove("threads_auto");
    args["profiles"]["common"]["threads"] = json!(3);
    args["profiles"]["logging"] = json!({"level":"trace","files":0,"size_mib":8});
    assert!(call(&s, "save_profiles", args.clone()).is_err());
    args["profiles"]["logging"] = Value::Null;
    let saved = call(&s, "save_profiles", args).unwrap();
    assert_eq!(saved["chat"]["settings"]["threads"], 3);
    assert_eq!(saved["chat"]["settings"]["threads_auto"], false);
    assert!(!dir.path().join("logs").exists());
}

#[test]
#[ignore = "Live isolated native CPU Qwen2.5 1.5B Q8 only"]
fn live_help_trace_skills() {
    const PRESET: &str = "qwen2.5-1.5b-instruct-q8";
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let s = Service::open(root.into(), dir.path().into()).unwrap();
    let data = call(&s, "bootstrap", json!({})).unwrap();
    let mut args = request(&data);
    let skill = dir.path().join("SKILL.md");
    fs::write(
        &skill,
        "---\nname: qa-marker\ndescription: local test\n---\nRespond briefly.",
    )
    .unwrap();
    args["settings"]["preset"] = json!(PRESET);
    args["settings"]["agent"] = json!(true);
    args["profiles"]["overrides"][PRESET] =
        json!({"engine":"native","mode":"cpu","context":4096,"max_tokens":96,"temperature":0.0});
    args["profiles"]["skills"] = json!({"roots":[dir.path()],"enabled":[skill]});
    args["profiles"]["logging"] = json!({"level":"trace","size_mib":4,"files":2});
    let saved = call(&s, "save_profiles", args).unwrap();
    let help = json!({"question":"Where are the logs?","guide":"Answer in English. Logs are available in Settings under Logs.","section":"logging","engine":"native","preset":PRESET});
    assert_eq!(call(&s, "help_me", help.clone()).unwrap_err(), "not_ready");
    let id = &saved["chat"]["id"];
    let (tx, rx) = mpsc::channel();
    s.api("send_message",json!({"id":id,"run_id":"smoke","settings":saved["chat"]["settings"],"text":"What is two plus two? Answer only with a digit without tools."}),Arc::new(move|e|tx.send(e).unwrap())).unwrap();
    loop {
        let event = rx.recv_timeout(Duration::from_secs(90)).unwrap();
        match event["kind"].as_str().unwrap() {
            "run.finished" => {
                assert_eq!(event["payload"]["status"], "completed", "{event}");
                break;
            }
            "question.requested" | "tool.requested" => {
                s.reset(false);
                panic!("unexpected tool")
            }
            _ => {}
        }
    }
    let before = call(&s, "read_chat", json!({"id":id})).unwrap();
    let answer = call(&s, "help_me", help).unwrap();
    println!("Help Me {}", answer["answer"]);
    assert!(!answer["answer"].as_str().unwrap().is_empty());
    assert_eq!(before, call(&s, "read_chat", json!({"id":id})).unwrap());
    assert_eq!(
        call(&s, "last_working_profile", json!({})).unwrap()["preset"],
        PRESET
    );
    let log = fs::read_to_string(dir.path().join("logs/events.jsonl")).unwrap();
    let records = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    let requests: Vec<_> = records
        .iter()
        .filter(|v| v["event"] == "request")
        .map(|v| &v["data"]["payload"])
        .collect();
    assert_eq!(requests.len(), 2);
    assert!(requests[0]["messages"].to_string().contains("qa-marker"));
    assert_eq!(requests[0]["tools"].as_array().unwrap().len(), 2);
    assert!(requests[1]["tools"].is_null());
    assert!(!requests[1].to_string().contains("qa-marker"));
    assert!(records.iter().any(|v| v["event"] == "response"));
    s.reset(true);
}

#[test]
fn desktop_blocks_chat_until_checks_pass_and_skips_existing_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let open = || Service::desktop(base.into(), base.into()).unwrap();
    let s = open();
    let initial = call(&s, "bootstrap", json!({})).unwrap();
    assert_eq!(initial["setup"]["checked"], 0);
    assert!(s.store.list_chats("").unwrap()[0].is_null());
    for op in [
        "list_chats",
        "create_chat",
        "load_model",
        "send_message",
        "help_me",
        "save_profiles",
    ] {
        assert_eq!(call(&s, op, json!({})).unwrap_err(), "setup_incomplete");
    }
    let mut args = json!({"step":1,"settings":{"context":4096}});
    assert_eq!(call(&s, "setup_check", args.clone()).unwrap()["checked"], 1);
    drop(s);
    let s = open();
    assert_eq!(
        call(&s, "bootstrap", json!({})).unwrap()["setup"]["checked"],
        1
    );
    assert!(call(&s, "setup_finish", args.clone()).is_err());
    let path = base.join("llama-server");
    use std::os::unix::fs::PermissionsExt;
    fs::write(&path,"#!/bin/sh\necho 'version: 123'\necho '--api-key-file --offline --no-webui --list-devices --alias'\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    args["server"] = json!(path);
    args["settings"]["models_root"] = json!(base);
    args["step"] = json!(2);
    assert_eq!(call(&s, "setup_check", args.clone()).unwrap()["checked"], 2);
    args["step"] = json!(3);
    assert_eq!(
        call(&s, "setup_check", args.clone()).unwrap()["error"],
        "models_unavailable"
    );
    fs::write(base.join("test.gguf"), b"GGUF\x03\0\0\0").unwrap();
    let rows = call(&s, "setup_check", args.clone()).unwrap();
    args["settings"]["preset"] = rows["models"][0]["id"].clone();
    args["step"] = json!(4);
    assert_eq!(call(&s, "setup_check", args.clone()).unwrap()["checked"], 4);
    assert_eq!(call(&s, "setup_finish", args).unwrap()["complete"], true);
    drop(s);
    let finished = open();
    let ready = call(&finished, "bootstrap", json!({})).unwrap();
    finished.restart_setup().unwrap();
    let new_setup = call(&finished, "bootstrap", json!({})).unwrap();
    assert_eq!(new_setup["setup"]["checked"], 0);
    assert_eq!(new_setup["setup"]["settings"]["context"], 4096);
    assert_eq!(ready["chat"]["settings"]["context"], 4096);
    assert_eq!(ready["chat"]["settings"]["preset"], rows["models"][0]["id"]);
    let old = tempfile::tempdir().unwrap();
    let (previous, profile) = init(&old);
    drop(previous);
    let app = Service::desktop(old.path().into(), old.path().into()).unwrap();
    assert_eq!(
        call(&app, "bootstrap", json!({})).unwrap()["chat"]["id"],
        profile["chat"]["id"]
    );
}

#[test]
#[ignore = "Live isolated native CPU Qwen2.5 1.5B Q8 and sandboxed nproc"]
fn live_setup_then_nproc() {
    const PRESET: &str = "qwen2.5-1.5b-instruct-q8";
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let open = || Service::desktop(root.into(), dir.path().into()).unwrap();
    let svc = open();
    let mut args = json!({"settings":{"engine":"native","preset":PRESET,"mode":"cpu","max_tokens":128,"context":4096}});
    for step in 1..=4 {
        args["step"] = json!(step);
        let state = call(&svc, "setup_check", args.clone()).unwrap();
        assert_eq!(state["error"], Value::Null, "{}", state["error"]);
        assert_eq!(state["checked"], step);
        args["settings"] = state["settings"].clone();
        args["server"] = state["server"].clone();
    }
    call(&svc, "setup_finish", args).unwrap();
    drop(svc);
    let s = open();
    let data = call(&s, "bootstrap", json!({})).unwrap();
    let mut cfg = data["chat"]["settings"].clone();
    assert_eq!(cfg["preset"], PRESET);
    assert_eq!(cfg["mode"], "cpu");
    assert_eq!(cfg["context"], 4096);
    cfg["tools"] = json!(["run_bash"]);
    cfg["agent"] = json!(true);
    cfg["workspace"] = json!(workspace.path());
    cfg["temperature"] = json!(0.0);
    let id = &data["chat"]["id"];
    let (tx, rx) = mpsc::channel();
    s.api("send_message",json!({"id":id,"run_id":"cpu","settings":cfg,"text":"Call run_bash once with command nproc to count the available CPU threads. Then answer with the number."}),Arc::new(move|e|tx.send(e).unwrap())).unwrap();
    let mut authorized = false;
    let mut got_result = false;
    loop {
        let e = rx.recv_timeout(Duration::from_secs(90)).unwrap();
        let p = &e["payload"];
        match e["kind"].as_str().unwrap() {
            "tool.requested" if p["auto"] != true => {
                let allow = !authorized
                    && p["name"] == "run_bash"
                    && p["arguments"] == json!({"command":"nproc"});
                authorized |= allow;
                call(
                    &s,
                    "decide_tool",
                    json!({"run_id":"cpu","call_id":p["call_id"],"allow":allow}),
                )
                .unwrap();
            }
            "tool.result" => {
                println!("result {p}");
                got_result |= p["status"] == "ok";
            }
            "run.finished" => {
                assert_eq!(p["status"], "completed", "{p}");
                break;
            }
            _ => {}
        }
    }
    s.reset(true);
    assert!(authorized && got_result);
    let saved = call(&s, "read_chat", json!({"id":id})).unwrap();
    assert!(saved["messages"].to_string().contains("nproc"));
}

#[test]
#[ignore = "Live Qwen2.5 3B Q8, all built-in tools and an isolated workspace"]
fn live_agent_cpu_question_3b() {
    cpu_question("qwen2.5-3b-instruct-q8", false);
}

#[test]
#[ignore = "Live Qwen2.5 Coder 14B Q6, all built-in tools and an isolated workspace"]
fn live_agent_cpu_question_14b() {
    cpu_question("qwen2.5-coder-14b-instruct-q6", false);
}

#[test]
#[ignore = "Live Qwen2.5 3B Q8, follow-up after simulated previous refusal"]
fn live_agent_cpu_followup() {
    cpu_question("qwen2.5-3b-instruct-q8", true);
}

fn cpu_question(preset: &str, followup: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let s = Service::open(root.into(), dir.path().into()).unwrap();
    let data = call(&s, "bootstrap", json!({})).unwrap();
    let id = &data["chat"]["id"];
    let mut cfg = data["defaults"].clone();
    cfg["engine"] = json!("native");
    cfg["mode"] = if std::env::var("VORTALLUM_TEST_HYBRID").as_deref() == Ok("1") {
        json!("hybrid")
    } else {
        json!("cpu")
    };
    cfg["preset"] = json!(preset);
    cfg["context"] = json!(32768);
    cfg["threads"] = json!(crate::hardware::logical_cpus().min(6));
    cfg["threads_auto"] = json!(false);
    cfg["max_tokens"] = json!(160);
    cfg["seed"] = json!(42);
    cfg["tools"] = json!(vortallum_agent::tool_names());
    cfg["agent"] = json!(true);
    cfg["workspace"] = json!(project.path());
    let question = "узнай какой у меня CPU";
    let text = if followup {
        s.store.run(json!({"session_id":id,"run_id":"prior","agent":false,"settings":cfg,"text":question}),
            &AtomicBool::new(false), &mut |_,_|{}, &mut |_|false,
            Some(&mut |_,_| Ok(json!({"content":"У меня нет доступа к командной строке. Откройте терминал и введите lscpu."})))
        ).unwrap();
        "сам сделай у тебя есть тулы"
    } else {
        question
    };
    let (tx, rx) = mpsc::channel();
    s.api(
        "send_message",
        json!({"id":id,"run_id":"cpu-question","settings":cfg,"text":text}),
        Arc::new(move |e| tx.send(e).unwrap()),
    )
    .unwrap();
    let mut approved = false;
    let mut found = false;
    let mut sent = 0;
    let mut answer = String::new();
    let expected = crate::hardware::snapshot()["cpu_name"]
        .as_str()
        .unwrap()
        .to_string();
    loop {
        let event = rx.recv_timeout(Duration::from_secs(360)).unwrap();
        let p = &event["payload"];
        match event["kind"].as_str().unwrap() {
            "tools.selected" if p["sent"] == true => {
                sent = p["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v["available"] == true)
                    .count();
                eprintln!("{preset}: sent {sent}");
            }
            "tool.requested" if p["auto"] != true => {
                let cmd = p["arguments"]["command"].as_str().unwrap_or("");
                let allow = !approved
                    && p["name"] == "run_bash"
                    && matches!(
                        cmd,
                        "grep -m1 'model name' /proc/cpuinfo"
                            | "grep -m1 \"model name\" /proc/cpuinfo"
                    );
                eprintln!("{} {cmd:?} allow={allow}", p["name"]);
                approved |= allow;
                call(
                    &s,
                    "decide_tool",
                    json!({"run_id":"cpu-question","call_id":p["call_id"],"allow":allow}),
                )
                .unwrap();
            }
            "question.requested" => {
                call(&s, "cancel_run", json!({"run_id":"cpu-question"})).unwrap();
            }
            "tool.result" => {
                let text = p["text"].as_str().unwrap_or_default();
                eprintln!(
                    "result {} {}",
                    p["status"],
                    text.chars().take(180).collect::<String>()
                );
                found |= p["status"] == "ok" && text.contains(&expected);
                answer.clear();
            }
            "message.delta" => answer.push_str(p["text"].as_str().unwrap_or("")),
            "run.finished" => {
                eprintln!("answer {answer}");
                assert_eq!(p["status"], "completed", "{p}");
                break;
            }
            _ => {}
        }
    }
    s.reset(true);
    assert_eq!(sent, 15);
    assert!(!answer.trim().is_empty());
    if let Some(model) = expected
        .split_whitespace()
        .find(|word| word.chars().filter(char::is_ascii_digit).count() >= 3)
    {
        assert!(
            answer.to_uppercase().contains(&model.to_uppercase()),
            "incorrect model in reply: {answer}"
        );
    }
    assert!(
        approved && found,
        "expected a genuine approved call returning {expected}"
    );
    let saved = call(&s, "read_chat", json!({"id":id})).unwrap();
    assert!(saved["messages"].as_array().unwrap().iter().any(
        |m| m["role"] == "tool" && m["content"].as_str().is_some_and(|t| t.contains(&expected))
    ));
}

#[path = "project_read_tests.rs"]
mod project_read_tests;

#[test]
fn new_chat_starts_with_fresh_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let (svc, first) = init(&dir);
    let mut cfg = first["chat"]["settings"].clone();
    cfg["policy"] = json!("read");
    cfg["agent"] = json!(true);
    cfg["workspace"] = json!(dir.path());
    let chat = call(&svc, "create_chat", json!({"settings":cfg})).unwrap();
    let persisted = call(&svc, "read_chat", json!({"id":chat["id"]})).unwrap();
    assert_eq!(persisted["settings"]["policy"], "ask_each");
    assert_eq!(persisted["settings"]["workspace"], cfg["workspace"]);
    assert_eq!(persisted["settings"]["agent"], true);
}

#[test]
fn failed_worker_releases_active_slot_for_shutdown_and_retry() {
    let dir = tempfile::tempdir().unwrap();
    let (svc, first) = init(&dir);
    let mut args = request(&first);
    args["text"] = "Hello".into();
    args["run_id"] = "broken".into();
    args["settings"]["engine"] = "demo".into();
    svc.api(
        "send_message",
        args.clone(),
        Arc::new(|_| panic!("dropped event receiver")),
    )
    .unwrap();
    let active = svc.active.lock().unwrap();
    let (active, _) = svc
        .finished
        .wait_timeout_while(active, Duration::from_secs(3), |run| run.is_some())
        .unwrap();
    assert!(active.is_none());
    drop(active);
    svc.reset(false);
    args["run_id"] = "retry".into();
    call(&svc, "send_message", args).unwrap();
    svc.reset(true);
}

#[test]
fn checking_folders_does_not_change_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (s, first) = init(&dir);
    let folder = dir.path().canonicalize().unwrap().join("empty");
    std::fs::create_dir(&folder).unwrap();
    let missing = folder.join("missing");
    assert!(call(&s, "check_workspace", json!({"workspace":folder})).is_ok());
    assert!(call(&s, "check_workspace", json!({"workspace":missing})).is_err());
    assert!(call(&s, "check_workspace", json!({})).is_err());
    assert!(call(&s, "scan_models", json!({"root":missing})).is_err());
    assert_eq!(
        call(&s, "scan_models", json!({"root":folder})).unwrap(),
        json!([])
    );
    let next = call(&s, "bootstrap", json!({})).unwrap();
    assert_eq!(request(&first), request(&next));
}

#[test]
fn risky_decision_accepts_only_a_single_use_answer() {
    let run = Run {
        id: "turn".into(),
        chat: "chat".into(),
        cancel: AtomicBool::new(false),
        decision: Mutex::new(Decision {
            pending: Some("review".into()),
            once_only: true,
            ..Default::default()
        }),
        deferred: Mutex::new(Deferred::Closed),
        wake: Condvar::new(),
    };
    for choice in ["always", "full_chat"] {
        assert!(run.answer("review", false, json!(choice)).is_err());
    }
    run.answer("review", false, json!(true)).unwrap();
    assert!(run.answer("review", false, json!(true)).is_err());
    assert_eq!(run.wait("review"), json!(true));
    assert!(run.answer("review", false, json!(true)).is_err());
}
