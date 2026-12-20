use crate::{catalog, service::Service};
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    sync::{mpsc, Arc},
    time::Duration,
};
use tempfile::tempdir;
fn call(s: &Arc<Service>, op: &str, args: Value) -> Value {
    s.api(op, args, Arc::new(|_| {})).unwrap()
}
fn turn(s: &Arc<Service>, chat: &Value, settings: Value, text: &str, action: &str) -> Vec<Value> {
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::channel();
    s.api(
        "send_message",
        json!({"run_id":id,"id":chat["id"],"settings":settings,"text":text}),
        Arc::new(move |v| tx.send(v).unwrap()),
    )
    .unwrap();
    let mut trace = vec![];
    loop {
        let e = rx.recv_timeout(Duration::from_secs(90)).unwrap();
        assert_eq!(e["run_id"], id);
        assert_eq!(e["seq"], trace.len() + 1);
        let kind = e["kind"].as_str().unwrap();
        if kind == "question.requested" {
            let mut response = json!({"run_id":id,"call_id":e["payload"]["call_id"],"answer":"Второй","allow":true});
            assert!(s
                .api("decide_tool", response.clone(), Arc::new(|_| {}))
                .is_err());
            if action == "cancel" {
                call(s, "cancel_run", json!({"run_id":id}));
            } else {
                if action == "skip" {
                    response["answer"] = Value::Null;
                }
                call(s, "answer_question", response.clone());
                assert!(s
                    .api("answer_question", response, Arc::new(|_| {}))
                    .is_err());
            }
        }
        if kind == "tool.requested" && e["payload"]["auto"] != true {
            let p = &e["payload"];
            assert!(s.api("unload_model", json!({}), Arc::new(|_| {})).is_err());
            if action == "cancel" {
                call(s, "cancel_run", json!({"run_id":id}));
            } else {
                if p["name"] == "replace_in_file" || p["name"] == "write_file" {
                    assert!(p["diff"].is_string());
                }
                let mut a = json!({"run_id":id,"call_id":p["call_id"],"allow":action=="allow"});
                if action == "full_chat" {
                    a["full_chat"] = true.into();
                    assert!(s.api("decide_tool", a.clone(), Arc::new(|_| {})).is_err());
                    a["allow"] = true.into();
                    a["always"] = true.into();
                    assert!(s.api("decide_tool", a.clone(), Arc::new(|_| {})).is_err());
                    a["always"] = false.into();
                }
                if action == "always" {
                    a["always"] = true.into();
                    assert!(s.api("decide_tool", a.clone(), Arc::new(|_| {})).is_err());
                    a["allow"] = true.into();
                }
                call(s, "decide_tool", a.clone());
                assert!(s.api("decide_tool", a, Arc::new(|_| {})).is_err());
            }
        }
        let done = kind == "run.finished";
        trace.push(e);
        if done {
            break;
        }
    }
    let end = &trace.last().unwrap()["payload"];
    if action == "cancel" {
        assert_eq!(end["status"], "cancelled")
    } else {
        assert_eq!(end["status"], "completed", "{trace:?}")
    }
    trace
}

#[test]
fn approval_cancel_and_reopen() {
    let data = tempdir().unwrap();
    let dir = data.path().to_owned();
    let s = Service::open(dir.clone(), dir.clone()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let chat = &init["chat"];
    let mut settings = chat["settings"].clone();
    settings["engine"] = json!("demo");
    settings["agent"] = json!(true);
    settings["workspace"] = json!(dir);
    let path = dir.join("пример.txt");
    fs::write(&path, "42\n").unwrap();
    for action in ["cancel", "deny", "allow"] {
        let events = turn(
            &s,
            chat,
            settings.clone(),
            "Замени 42 на 43 в пример.txt",
            action,
        );
        assert!(events.iter().any(|e| e["kind"] == "tool.requested"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            if action == "allow" { "43\n" } else { "42\n" }
        );
    }
    call(
        &s,
        "edit_chat",
        json!({"id":chat["id"],"patch":{"draft":"Продолжим"}}),
    );
    s.reset(true);
    drop(s);
    let s = Service::open(dir.clone(), dir).unwrap();
    let after = call(&s, "bootstrap", json!({}));
    assert_eq!(after["chat"]["id"], chat["id"]);
    assert_eq!(after["chat"]["draft"], "Продолжим");
    assert_eq!(
        after["chat"]["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["content"],
        "Файл пример.txt изменён."
    );
    assert_eq!(
        call(&s, "list_chats", json!({"query":"изменён"}))
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn split_and_deferred() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    for name in [
        "пример-00001-of-00002.gguf",
        "mmproj-test.gguf",
        "Qwen3.8.gguf",
    ] {
        fs::write(base.join(name), b"GGUF\x03\0\0\0").unwrap()
    }
    let scan = || catalog::scan(base, base.to_str().unwrap()).unwrap();
    let list = scan();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["available"], false);
    fs::write(base.join("пример-00002-of-00002.gguf"), b"GGUF\x03\0\0\0").unwrap();
    assert_eq!(scan()[0]["available"], true);
    let mut s = catalog::defaults(base);
    s["reserve_mib"] = s["vram_target_mib"].clone();
    assert!(catalog::validate(&s).is_err());
}

#[test]
#[ignore = "Live isolated 1.5B Q8 on both servers, GPU required"]
fn live_agent() {
    check_agent("hybrid");
}

#[test]
#[ignore = "CPU only, isolated Qwen2.5 1.5B Q8 on both servers"]
fn live_agent_both_cpu() {
    check_agent("cpu");
}

fn check_agent(mode: &str) {
    let dir = tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let s = Service::open(root, dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let models = init["models"].as_array().unwrap();
    eprintln!("Presets: {}", models.len());
    let mut cfg = init["defaults"].clone();
    cfg["agent"] = json!(true);
    cfg["workspace"] = json!(dir.path());
    cfg["temperature"] = json!(0.0);
    cfg["max_tokens"] = json!(256);
    cfg["context"] = json!(4096);
    if mode == "hybrid" {
        cfg["gpu_layers"] = json!(12);
    } else {
        cfg["threads"] = json!(crate::hardware::logical_cpus().min(6));
        cfg["threads_auto"] = json!(false);
        cfg["tools"] = json!(["read_file", "replace_in_file"]);
    }
    cfg["preset"] = json!("qwen2.5-1.5b-instruct-q8");
    let file = dir.path().join("пример.txt");
    for name in ["native", "bigmoe"] {
        cfg["mode"] = json!(mode);
        cfg["engine"] = json!(name);
        let chat = call(&s, "create_chat", json!({"settings":cfg}));
        fs::write(&file, "42\n").unwrap();
        let trace=turn(&s,&chat,cfg.clone(),"First call read_file on пример.txt. Then use replace_in_file on пример.txt with old_str 42 and new_str 43. After successful replacement, respond only with OK.","allow");
        let status = s.api("status", json!({}), Arc::new(|_| {})).unwrap();
        let msgs = call(&s, "read_chat", json!({"id":chat["id"]}));
        eprintln!("{status} {}", msgs["messages"]);
        assert!(
            trace
                .iter()
                .filter(|e| e["kind"] == "tool.result" && e["payload"]["status"] == "ok")
                .count()
                >= 2
        );
        assert_eq!(fs::read_to_string(&file).unwrap().trim(), "43");
        assert_eq!(status["mode"], mode);
        if mode == "hybrid" {
            let peak = status["peak_vram_mib"].as_u64().unwrap();
            assert!((1..=10240).contains(&peak));
        }
    }
    s.reset(true);
}

#[test]
#[ignore = "GPU: explicit Qwen 3.5 REAP 14B and Qwen 2.5 1.5B only"]
fn live_switch() {
    let dir = tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let s = Service::open(root, dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let mut cfg = init["defaults"].clone();
    cfg["mode"] = json!("hybrid");
    cfg["context"] = json!(4096);
    cfg["temperature"] = json!(0.0);
    cfg["max_tokens"] = json!(96);
    cfg["preset"] = json!("qwen3.5-14b-a3b-reap-q4");
    let chat = &init["chat"];
    let mut pid = None;
    for (name, target, question, expected) in [
        ("native", 10240, "2 + 2 = ?", "4"),
        ("native", 6144, "3 + 3 = ?", "6"),
        ("bigmoe", 10240, "4 + 4 = ?", "8"),
        ("native", 10240, "5 + 5 = ?", "10"),
    ] {
        cfg["engine"] = json!(name);
        cfg["vram_target_mib"] = json!(target);
        if name == "bigmoe" {
            cfg["gpu_layers"] = json!(12);
            cfg["moe_stream"] = json!(true);
            cfg["ram_expert_mib"] = json!(2048);
            cfg["gpu_expert_mib"] = json!(1024);
        } else if cfg["moe_stream"] == true {
            cfg["preset"] = json!("qwen2.5-1.5b-instruct-q8");
        }
        let trace = turn(
            &s,
            chat,
            cfg.clone(),
            &format!("Answer only with the number. {question}"),
            "allow",
        );
        let text = trace
            .iter()
            .filter(|e| e["kind"] == "message.delta")
            .map(|e| e["payload"]["text"].as_str().unwrap())
            .collect::<String>();
        let status = call(&s, "status", json!({}));
        eprintln!("{target} {status} {text}");
        assert_eq!(text.trim(), expected);
        if let Some(old) = pid {
            assert!(!Path::new(&format!("/proc/{old}")).exists());
        }
        pid = status["pid"].as_u64();
        assert_eq!(status["engine"], name);
        assert!(status["peak_vram_mib"].as_u64().unwrap() <= target);
        if name == "bigmoe" {
            assert_eq!(status["streaming"], true);
        }
    }
    assert_eq!(
        call(&s, "read_chat", json!({"id":chat["id"]}))["messages"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    s.reset(true);
}

#[test]
fn profiles_across_chats_and_restart() {
    let dir = tempdir().unwrap();
    let base = dir.path();
    fs::create_dir(base.join("seed")).unwrap();
    let catalog = json!({"root":base,"models":[{"id":"a","context_train":32768}],"presets":[
        {"id":"one","model_id":"a","context":16384,"reasoning":"on","sampling":{"temp":0.4,"top-p":0.9,"top-k":8,"min-p":0.05,"presence-penalty":1.5}},
        {"id":"two","model_id":"a","context":32768,"reasoning":"off","sampling":{}}
    ]});
    fs::write(base.join("seed/catalog.json"), catalog.to_string()).unwrap();
    let open = || Service::open(base.into(), base.into()).unwrap();
    let s = open();
    let init = call(&s, "bootstrap", json!({}));
    let mut p = init["profiles"].clone();
    p["common"]["temperature"] = json!(0.3);
    p["common"]["theme"] = json!("light");
    p["overrides"]["one"] = json!({"context":4096,"system":"Привет","tools":["todowrite"]});
    p["prompts"] = json!([{"id":"template","name":"Начало","text":"Привет"}]);
    let chat = &init["chat"];
    let mut local = chat["settings"].clone();
    local["preset"] = json!("one");
    local["agent"] = json!(true);
    let args = json!({"id":chat["id"],"settings":local,"profiles":p});
    let save = call(&s, "save_profiles", args.clone());
    let first = &save["chat"]["settings"];
    assert_eq!(first["context"], 4096);
    assert_eq!(first["thinking"], true);
    assert_eq!(first["top_p"], 0.9);
    assert_eq!(first["temperature"], 0.4);
    assert_eq!(first["tools"], json!(["todowrite"]));
    assert_eq!(first["agent"], true);
    assert_eq!(
        s.api("save_profiles", args, Arc::new(|_| {})).unwrap_err(),
        "settings_conflict"
    );
    local["preset"] = json!("two");
    local["agent"] = json!(false);
    let second = call(&s, "create_chat", json!({"settings":local}));
    assert_eq!(second["settings"]["context"], 32768);
    assert_eq!(second["settings"]["temperature"], 0.3);
    assert_eq!(second["settings"]["system"], "");
    assert_eq!(second["settings"]["thinking"], false);
    assert_eq!(second["settings"]["theme"], "light");
    assert!(second["settings"]["top_p"].is_null());
    let mut p = save["profiles"].clone();
    p["overrides"]["one"] = json!({"context":65536});
    let args = |p: &Value| json!({"id":second["id"],"settings":local,"profiles":p});
    assert!(s.api("save_profiles", args(&p), Arc::new(|_| {})).is_err());
    p["overrides"]["one"] = json!({"tools":["unknown"]});
    assert!(s.api("save_profiles", args(&p), Arc::new(|_| {})).is_err());
    p["overrides"] = json!({});
    call(&s, "save_profiles", args(&p));
    drop(s);
    let s = open();
    let after = call(&s, "bootstrap", json!({}));
    assert_eq!(after["chat"]["id"], second["id"]);
    assert_eq!(after["profiles"]["prompts"], p["prompts"]);
    let old = call(&s, "read_chat", json!({"id":chat["id"]}));
    assert_eq!(old["settings"]["context"], 16384);
    assert_eq!(old["settings"]["agent"], true);
    assert_eq!(old["settings"]["system"], "");
}

#[test]
fn migrate_chat_settings_once() {
    let dir = tempdir().unwrap();
    let s = Service::open(dir.path().into(), dir.path().into()).unwrap();
    let mut settings = catalog::defaults(dir.path());
    settings["system"] = json!("Legacy prompt");
    settings["temperature"] = json!(0.15);
    settings["locale"] = json!("ru");
    settings.as_object_mut().unwrap().remove("tools");
    call(&s, "create_chat", json!({"settings":settings}));
    let init = call(&s, "bootstrap", json!({}));
    assert_eq!(init["chat"]["settings"]["temperature"], 0.15);
    assert_eq!(init["profiles"]["common"]["locale"], "ru");
    assert_eq!(init["profiles"]["prompts"][0]["text"], "Legacy prompt");
    assert_eq!(init["chat"]["settings"]["system"], "");
    assert_eq!(
        call(&s, "bootstrap", json!({}))["profiles"],
        init["profiles"]
    );
}

#[test]
fn interactive_question_uses_own_approval_channel() {
    let dir = tempdir().unwrap();
    let s = Service::open(dir.path().into(), dir.path().into()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let mut cfg = init["defaults"].clone();
    cfg["engine"] = json!("demo");
    cfg["agent"] = json!(true);
    for action in ["allow", "skip", "cancel"] {
        let trace = turn(&s, &init["chat"], cfg.clone(), "Задай вопрос", action);
        assert!(trace.iter().any(|e| e["kind"] == "question.requested"));
        if action != "cancel" {
            let answer = trace
                .iter()
                .find(|e| e["kind"] == "question.answered")
                .unwrap();
            assert_eq!(
                answer["payload"]["answer"],
                if action == "skip" {
                    Value::Null
                } else {
                    json!("Второй")
                }
            );
        }
    }
}

#[test]
fn preview_guards_paths_size_and_replacement() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::Builder::new().prefix("vorta-").tempdir().unwrap();
    let base = dir.path();
    let file = base.join("мой пример.txt");
    let other = base.join("copy");
    fs::write(&file, "Содержимое").unwrap();
    fs::write(base.join(".env"), "secret").unwrap();
    fs::write(base.join("key.pem"), "secret").unwrap();
    fs::write(base.join("raw"), [0, 1, 2]).unwrap();
    symlink(&file, &other).unwrap();
    let uri = url::Url::from_file_path(&file).unwrap().to_string();
    let data = crate::files::preview(&json!([
        uri,
        file,
        base,
        base.join("missing"),
        "file://evil.invalid/etc/passwd"
    ]))
    .unwrap();
    assert_eq!(data["files"].as_array().unwrap().len(), 1, "{data}");
    assert_eq!(data["files"][0]["name"], "мой пример.txt");
    for reason in [
        "duplicate",
        "unreadable",
        "symlink",
        "hidden",
        "secret",
        "unsupported",
        "invalid_path",
    ] {
        assert!(
            data["skipped"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["reason"] == reason),
            "{data}"
        )
    }
    assert_eq!(
        crate::files::uploads(&data["files"]).unwrap()[0].2,
        "Содержимое".as_bytes()
    );
    fs::write(&file, "Подмена").unwrap();
    assert_eq!(
        crate::files::uploads(&data["files"]).unwrap_err(),
        "file_changed"
    );
    let folder = base.join("папка");
    fs::create_dir(&folder).unwrap();
    for i in 0..501 {
        fs::write(folder.join(i.to_string()), "123").unwrap()
    }
    let preview = crate::files::preview(&json!([folder])).unwrap();
    assert_eq!(preview["files"].as_array().unwrap().len(), 500);
    assert_eq!(preview["truncated"], true);
    assert!(preview["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v["from_folder"] == true));
}

#[test]
fn history_preview_is_bound_to_source_and_destination() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let base = dir.path();
    let s = Service::open(base.into(), base.into()).unwrap();
    let path = base.join("старая история.json");
    let old = json!({
        "format":"vortaLLum","version":1,
        "chat":{"id":"sample","title":"Старая история","updated_at":1700000001,
            "turns":[{"status":"completed","created_at":1700000000,"finished_at":1700000001,"usage":{},
                "messages":[
                    {"role":"user","content":"Вопрос","created_at":1700000000},
                    {"role":"assistant","content":"Ответ","created_at":1700000001}
                ]
            }]
        }
    }).to_string();
    fs::write(&path, &old).unwrap();
    let preview = call(&s, "preview_import", json!({"path":path}));
    assert_eq!(preview["imported"], 1, "{preview}");
    let confirm = json!({"path":path,"hash":preview["hash"]});
    fs::write(&path, "[]").unwrap();
    assert_eq!(
        s.api("import_history", confirm.clone(), Arc::new(|_| {}))
            .unwrap_err(),
        "file_changed"
    );
    fs::write(&path, &old).unwrap();
    let done = call(&s, "import_history", confirm.clone());
    assert_eq!(call(&s, "import_history", confirm)["duplicates"], 1);
    let id = &done["ids"][0];
    let target = base.join("история.json");
    let mut args = json!({"path":target,"id":id,"format":"json"});
    args["preview"] = call(&s, "preview_export", args.clone());
    assert!(!target.exists());
    fs::write(&target, "keep").unwrap();
    assert!(s
        .api("export_chat", args.clone(), Arc::new(|_| {}))
        .is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    args["preview"] = call(&s, "preview_export", args.clone());
    call(&s, "export_chat", args);
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        call(&s, "preview_import", json!({"path":target}))["duplicates"],
        1
    );
    let mut args = json!({"path":base,"id":id,"format":"markdown"});
    args["preview"] = call(&s, "preview_export", args.clone());
    call(&s, "export_chat", args);
    assert!(fs::read_to_string(base.join("vortaLLum.md"))
        .unwrap()
        .contains("Ответ"));
    assert_eq!(fs::read_to_string(path).unwrap(), old);
}

#[test]
#[ignore = "Live isolated CPU test with 1.5B on both engines"]
fn live_attachment_roundtrip() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::Builder::new().prefix("vorta-").tempdir().unwrap();
    let s = Service::open(root.into(), dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let mut cfg = init["defaults"].clone();
    cfg["max_tokens"] = json!(48);
    cfg["context"] = json!(2048);
    cfg["temperature"] = json!(0.);
    cfg["mode"] = json!("cpu");
    cfg["preset"] = json!("qwen2.5-1.5b-instruct-q8");
    for mode in ["native", "bigmoe"] {
        cfg["engine"] = json!(mode);
        let chat = call(&s, "create_chat", json!({"settings":cfg}));
        let id = &chat["id"];
        let file = dir.path().join("номер.txt");
        fs::write(&file, "The document number is 4739.").unwrap();
        let data = call(&s, "preview_attachments", json!({"paths":[file]}));
        let staged = call(
            &s,
            "stage_attachment",
            json!({"id":id,"files":data["files"]}),
        );
        fs::write(&file, "The number changed to 9326.").unwrap();
        let (tx, rx) = mpsc::channel();
        s.api("send_message",json!({"id":id,"settings":cfg,"text":"What is the document number? Reply with digits only.","run_id":uuid::Uuid::new_v4().to_string(),"attachment_ids":[staged[0]["id"]]}),Arc::new(move|v|tx.send(v).unwrap())).unwrap();
        loop {
            let event = rx.recv_timeout(Duration::from_secs(60)).unwrap();
            if event["kind"] == "run.finished" {
                assert_eq!(event["payload"]["status"], "completed", "{event}");
                break;
            }
        }
        let chat = call(&s, "read_chat", json!({"id":id}));
        assert_eq!(chat["attachments"], json!([]));
        assert_eq!(chat["messages"][0]["attachments"][0]["name"], "номер.txt");
        let answer = &chat["messages"][1];
        assert!(
            answer["content"].as_str().unwrap().contains("4739"),
            "{answer}"
        );
        let sample = &answer["usage"]["calls"][0];
        assert_eq!(sample["budget"]["input"], sample["prompt_tokens"]);
        eprintln!(
            "{mode} input {}, output {}",
            sample["prompt_tokens"], answer["content"]
        );
    }
    s.reset(true);
}

#[test]
#[ignore = "CPU only, BigMoeOnEdge Qwen3.5 REAP 14B Q4, dense 1.5B Q8 and native idle resume"]
fn live_expert_and_idle_cpu() {
    let dir = tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let app = Service::open(root.into(), dir.path().into()).unwrap();
    let init = call(&app, "bootstrap", json!({}));
    let mut cfg = init["defaults"].clone();
    cfg["threads"] = json!(crate::hardware::logical_cpus().min(4));
    cfg["threads_auto"] = false.into();
    cfg["context"] = 4096.into();
    cfg["temperature"] = json!(0.0);
    cfg["mode"] = "cpu".into();
    cfg["max_tokens"] = 256.into();
    let mut pid = None;
    for (engine, stream, question, expected) in [
        ("bigmoe", true, "2+2", "4"),
        ("bigmoe", false, "3+3", "6"),
        ("native", false, "4+4", "8"),
        ("native", false, "5+5", "10"),
    ] {
        cfg["engine"] = engine.into();
        cfg["preset"] = if stream {
            "qwen3.5-14b-a3b-reap-q4"
        } else {
            "qwen2.5-1.5b-instruct-q8"
        }
        .into();
        cfg["moe_stream"] = stream.into();
        cfg["ram_expert_mib"] = if stream { json!(6144) } else { Value::Null };
        cfg["idle_seconds"] = 1.into();
        let trace = turn(
            &app,
            &init["chat"],
            cfg.clone(),
            &format!("Answer only with the number. {question} = ?"),
            "deny",
        );
        let text = trace
            .iter()
            .filter(|e| e["kind"] == "message.delta")
            .filter_map(|e| e["payload"]["text"].as_str())
            .collect::<String>();
        let status = call(&app, "status", json!({}));
        eprintln!("{engine} {status} {text}");
        for event in trace.iter().filter(|e| e["kind"] == "usage.updated") {
            eprintln!("{}", event["payload"]);
        }
        assert_eq!(text.trim(), expected);
        if let Some(old) = pid {
            assert!(!Path::new(&format!("/proc/{old}")).exists());
        }
        pid = status["pid"].as_u64();
        assert!(pid.is_some());
        assert_eq!(status["mode"], "cpu");
        if engine == "bigmoe" {
            assert_eq!(status["streaming"], stream);
        } else {
            std::thread::sleep(Duration::from_millis(1100));
            app.idle();
            assert_eq!(call(&app, "status", json!({}))["state"], "empty");
            assert!(!Path::new(&format!("/proc/{}", pid.unwrap())).exists());
        }
    }
    app.reset(true);
}

#[test]
#[ignore = "Local catalog fixture only. Inspect file headers without loading any model."]
fn installed_catalog_is_repeatable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let data: Value =
        serde_json::from_slice(&fs::read(root.join("seed/catalog.json")).unwrap()).unwrap();
    let dir = data["root"].as_str().unwrap();
    let first = catalog::scan(root, dir).unwrap();
    assert_eq!(first, catalog::scan(root, dir).unwrap());
    assert_eq!(data["models"].as_array().unwrap().len(), 15);
    let known = catalog::presets(root);
    let expected = known.as_object().unwrap();
    assert_eq!(expected.len(), 16);
    for id in expected.keys() {
        let model = first.iter().find(|r| r["id"] == id.as_str()).unwrap();
        assert_eq!(model["available"], true, "{id}: {}", model["problem"]);
    }
    let projectors = data["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["projector"]["path"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(projectors.len(), 4);
    for path in projectors {
        assert!(Path::new(dir).join(path).is_file());
    }
    assert!(root.join("seed/templates/Qwen3.5-4B.jinja").is_file());
}

#[test]
fn saved_tool_permissions_survive_restart_and_can_be_revoked() {
    let dir = tempdir().unwrap();
    let open = || Service::open(dir.path().into(), dir.path().into()).unwrap();
    let s = open();
    let chat = &call(&s, "bootstrap", json!({}))["chat"];
    let mut cfg = chat["settings"].clone();
    cfg["engine"] = json!("demo");
    cfg["agent"] = true.into();
    cfg["workspace"] = json!(dir.path());
    fs::write(dir.path().join("пример.txt"), "42\n").unwrap();
    let id = json!({"id":chat["id"]});
    let read = |s: &Arc<Service>, action: &str| {
        let events = turn(s, chat, cfg.clone(), "Прочитай пример.txt", action);
        events.iter().find(|e| e["kind"] == "tool.decided").unwrap()["payload"]["decision"].clone()
    };
    assert_eq!(read(&s, "allow"), "allow_once");
    assert_eq!(call(&s, "tool_grants", id.clone()), json!([]));
    assert_eq!(read(&s, "always"), "allow_always");
    s.reset(true);
    drop(s);
    let s = open();
    assert_eq!(read(&s, "deny"), "saved");
    assert_eq!(
        call(&s, "tool_grants", id.clone()),
        json!([{"name":"read_file","count":1,"scopes":[{"kind":"folder"}]}])
    );
    let other = call(&s, "create_chat", json!({"settings":cfg}));
    assert!(turn(&s, &other, cfg.clone(), "Прочитай пример.txt", "deny")
        .iter()
        .any(|e| e["payload"]["decision"] == "deny"));
    call(
        &s,
        "revoke_tool_grants",
        json!({"id":chat["id"],"name":"read_file"}),
    );
    assert_eq!(read(&s, "deny"), "deny");
    assert_eq!(read(&s, "always"), "allow_always");
    cfg["workspace"] = Value::Null;
    call(
        &s,
        "edit_chat",
        json!({"id":chat["id"],"patch":{"settings":cfg}}),
    );
    assert_eq!(call(&s, "tool_grants", id), json!([]));
}

#[test]
fn full_chat_decision_covers_the_current_turn_and_survives_restart() {
    let dir = tempdir().unwrap();
    let open = || Service::open(dir.path().into(), dir.path().into()).unwrap();
    let s = open();
    let chat = &call(&s, "bootstrap", json!({}))["chat"];
    let mut cfg = chat["settings"].clone();
    cfg["engine"] = json!("demo");
    cfg["agent"] = true.into();
    cfg["workspace"] = json!(dir.path());
    let path = dir.path().join("пример.txt");
    fs::write(&path, "42\n").unwrap();
    let events = turn(&s, chat, cfg, "Замени 42 на 43 в пример.txt", "full_chat");
    let decisions: Vec<_> = events
        .iter()
        .filter(|e| e["kind"] == "tool.decided")
        .map(|e| e["payload"]["decision"].as_str().unwrap())
        .collect();
    assert_eq!(decisions, ["allow_all", "full"]);
    assert_eq!(fs::read_to_string(path).unwrap(), "43\n");
    drop(s);
    let s = open();
    let id = json!({"id":chat["id"]});
    let mut saved = call(&s, "read_chat", id.clone())["settings"].clone();
    assert_eq!(saved["policy"], "full");
    saved["engine"] = json!("demo");
    assert_eq!(call(&s, "tool_grants", id), json!([]));
    let events = turn(&s, chat, saved.clone(), "Прочитай пример.txt", "deny");
    assert!(events
        .iter()
        .any(|e| e["kind"] == "tool.decided" && e["payload"]["decision"] == "full"));
    let other = call(&s, "create_chat", json!({"settings":saved}));
    assert_eq!(other["settings"]["policy"], "ask_each");
    saved["policy"] = json!("ask_each");
    call(
        &s,
        "edit_chat",
        json!({"id":chat["id"],"patch":{"settings":saved}}),
    );
    let events = turn(&s, chat, saved, "Прочитай пример.txt", "deny");
    assert!(events
        .iter()
        .any(|e| e["kind"] == "tool.decided" && e["payload"]["decision"] == "deny"));
}

#[test]
fn agent_modes_require_saved_settings_and_keep_questions_interactive() {
    let dir = tempdir().unwrap();
    let s = Service::open(dir.path().into(), dir.path().into()).unwrap();
    let chat = &call(&s, "bootstrap", json!({}))["chat"];
    let mut cfg = chat["settings"].clone();
    cfg["engine"] = json!("demo");
    cfg["agent"] = true.into();
    cfg["workspace"] = json!(dir.path());
    let path = dir.path().join("пример.txt");
    for policy in ["approve", "full", "host"] {
        cfg["policy"] = json!(policy);
        let args = json!({"id":chat["id"],"settings":cfg,"run_id":"forged","text":"read"});
        assert_eq!(
            s.api("send_message", args, Arc::new(|_| {})).unwrap_err(),
            "settings_conflict"
        );
        call(
            &s,
            "edit_chat",
            json!({"id":chat["id"],"patch":{"settings":cfg}}),
        );
        fs::write(&path, "42\n").unwrap();
        let events = turn(
            &s,
            chat,
            cfg.clone(),
            "Замени 42 на 43 в пример.txt",
            "deny",
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "43\n");
        assert_eq!(
            events
                .iter()
                .filter(|e| e["kind"] == "tool.decided" && e["payload"]["decision"] == policy)
                .count(),
            2
        );
        let question = turn(&s, chat, cfg.clone(), "Задай вопрос", "deny");
        assert!(question.iter().any(|e| e["kind"] == "question.requested"));
        let other = call(&s, "create_chat", json!({"settings":cfg}));
        assert_eq!(other["settings"]["policy"], "ask_each");
        assert_eq!(call(&s, "tool_grants", json!({"id":chat["id"]})), json!([]));
    }
}

#[test]
fn delete_last_chat_and_restart_setup_without_running_a_server() {
    let dir = tempdir().unwrap();
    let s = Service::open(dir.path().into(), dir.path().into()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let args = json!({"id":init["chat"]["id"]});
    let preview = call(&s, "preview_delete", args.clone());
    assert!(s
        .api("delete_chat", args.clone(), Arc::new(|_| {}))
        .is_err());
    call(
        &s,
        "delete_chat",
        json!({"id":args["id"],"token":preview["token"]}),
    );
    let fresh = call(&s, "bootstrap", json!({}));
    assert_ne!(fresh["chat"]["id"], args["id"]);
    assert_eq!(fresh["chat"]["messages"], json!([]));
    assert_eq!(fresh["profiles"], init["profiles"]);
    call(&s, "restart_setup", json!({}));
    assert_eq!(call(&s, "bootstrap", json!({}))["setup"]["complete"], false);
    assert_eq!(
        s.api("load_model", json!({}), Arc::new(|_| {}))
            .unwrap_err(),
        "setup_incomplete"
    );
}

#[test]
#[ignore = "CPU only, local Qwen 2.5 1.5B Q8 on both servers with a systemd user session"]
fn live_ram_cap_both_cpu() {
    check_ram_cap("native", false, 4096);
    check_ram_cap("bigmoe", false, 4096);
}

#[test]
#[ignore = "CPU only, Qwen3.5 REAP 14B Q4 stream with 6 GiB memory and 2 GiB expert cache"]
fn live_ram_cap_streaming_cpu() {
    check_ram_cap("bigmoe", true, 6144);
}

fn check_ram_cap(engine: &str, stream: bool, mib: u64) {
    let dir = tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let s = Service::open(root, dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let mut cfg = init["defaults"].clone();
    cfg["engine"] = json!(engine);
    cfg["preset"] = if stream {
        json!("qwen3.5-14b-a3b-reap-q4")
    } else {
        json!("qwen2.5-1.5b-instruct-q8")
    };
    cfg["moe_stream"] = stream.into();
    if stream {
        cfg["ram_expert_mib"] = json!(2048);
    }
    cfg["mode"] = json!("cpu");
    cfg["ram_limit_mib"] = json!(mib);
    cfg["context"] = json!(4096);
    cfg["temperature"] = json!(0.0);
    cfg["max_tokens"] = json!(256);
    cfg["threads"] = json!(crate::hardware::logical_cpus().min(6));
    cfg["threads_auto"] = json!(false);
    let chat = call(&s, "create_chat", json!({"settings":cfg}));
    let trace = turn(
        &s,
        &chat,
        cfg.clone(),
        "Answer only with the number. 2+2 = ?",
        "deny",
    );
    assert!(trace.iter().any(|e| e["kind"] == "message.delta"));
    let status = call(&s, "status", json!({}));
    assert_eq!(status["ram_limit_mib"], mib);
    assert!(status["ram_charged_mib"].is_u64());
    let pid = status["pid"].as_u64().unwrap();
    let data = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap();
    let group = data.lines().find_map(|s| s.strip_prefix("0::")).unwrap();
    let read = |key: &str| {
        fs::read_to_string(format!("/sys/fs/cgroup{group}/{key}"))
            .unwrap()
            .trim()
            .parse::<u64>()
            .unwrap()
    };
    assert_eq!(read("memory.max"), mib << 20);
    assert_eq!(read("memory.swap.max"), 0);
    eprintln!(
        "{engine} CPU, PID {pid}, limit {mib} MiB, measured {} MiB, RSS {} MiB",
        read("memory.current") >> 20,
        status["ram_mib"]
    );
    if stream {
        assert_eq!(status["streaming"], true);
        let usage = trace
            .iter()
            .rev()
            .find(|e| e["kind"] == "usage.updated")
            .unwrap();
        eprintln!("{}", usage["payload"]);
    }
    call(&s, "unload_model", json!({}));
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
}

#[test]
#[ignore = "local Qwen4 35B GGUF and FP16 projector, CPU, ImageMagick, loopback"]
fn live_qwen4_vision() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::Builder::new().prefix("vorta-").tempdir().unwrap();
    let s = Service::open(root.into(), dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    for model in init["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["projector"] == true)
    {
        eprintln!("{} {}", model["id"], model["projectors"]);
    }
    let mut cfg = init["defaults"].clone();
    cfg["max_tokens"] = json!(96);
    cfg["context"] = json!(4096);
    cfg["temperature"] = json!(0.);
    cfg["threads"] = json!(8);
    cfg["preset"] = json!("qwen4-35b-a3b-q6");
    cfg["engine"] = json!(std::env::var("VORTALLUM_VISION_ENGINE").unwrap_or("native".into()));
    assert!(crate::vision::available(root, &cfg));
    let mut pid = Value::Null;
    for color in ["blue", "red"] {
        let chat = call(&s, "create_chat", json!({"settings":cfg}));
        let id = &chat["id"];
        let file = dir.path().join("sample.jpg");
        assert!(std::process::Command::new("/usr/bin/convert")
            .args(["-size", "224x224", &format!("xc:{color}")])
            .arg(&file)
            .status()
            .unwrap()
            .success());
        let data = call(&s, "preview_attachments", json!({"paths":[file]}));
        let staged = call(
            &s,
            "stage_attachment",
            json!({"id":id,"files":data["files"]}),
        );
        let (tx, rx) = mpsc::channel();
        s.api("send_message",json!({"id":id,"settings":cfg,"text":"Identify the dominant color of this image. Answer with a single English color word.","run_id":uuid::Uuid::new_v4().to_string(),"attachment_ids":[staged[0]["id"]]}),Arc::new(move|v|tx.send(v).unwrap())).unwrap();
        loop {
            let event = rx.recv_timeout(Duration::from_secs(300)).unwrap();
            if event["kind"] == "model.state" {
                let v = &event["payload"];
                eprintln!("{v}");
                if v["state"] == "ready" {
                    assert_eq!(v["vision"], true);
                    if !pid.is_null() {
                        assert_eq!(pid, v["pid"]);
                    }
                    pid = v["pid"].clone();
                }
            }
            if event["kind"] == "run.finished" {
                assert_eq!(event["payload"]["status"], "completed", "{event}");
                break;
            }
        }
        let chat = call(&s, "read_chat", json!({"id":id}));
        assert_eq!(chat["attachments"], json!([]));
        assert!(!chat.to_string().contains("base64,"));
        let answer = &chat["messages"][1];
        eprintln!("{answer}");
        assert_eq!(
            answer["content"]
                .as_str()
                .unwrap()
                .trim()
                .trim_end_matches('.')
                .to_lowercase(),
            color
        );
    }
    let file = dir.path().join("sample.mkv");
    assert!(std::process::Command::new("/usr/bin/ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=yellow:s=224x224:r=5:d=1",
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=224x224:r=5:d=1",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0",
            "-c:v",
            "mpeg4"
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    let chat = call(&s, "create_chat", json!({"settings":cfg}));
    let mut files = call(&s, "preview_attachments", json!({"paths":[file]}))["files"].take();
    files[0]["frames_ms"] = json!([0, 1200]);
    let staged = call(
        &s,
        "stage_attachment",
        json!({"id":chat["id"],"files":files}),
    );
    let (tx, rx) = mpsc::channel();
    s.api("send_message",json!({"id":chat["id"],"settings":cfg,"text":"Name the two dominant colors in chronological order. Reply with only the two English color names.","run_id":uuid::Uuid::new_v4().to_string(),"attachment_ids":[staged[0]["id"],staged[1]["id"]]}),Arc::new(move|v|tx.send(v).unwrap())).unwrap();
    loop {
        let event = rx.recv_timeout(Duration::from_secs(90)).unwrap();
        if event["kind"] == "run.finished" {
            assert_eq!(event["payload"]["status"], "completed", "{event}");
            break;
        }
    }
    let data = call(&s, "read_chat", json!({"id":chat["id"]}));
    let text = data["messages"][1]["content"]
        .as_str()
        .unwrap()
        .to_lowercase();
    eprintln!("video: {text}");
    assert!(
        text.contains("yellow") && text.contains("blue") && text.find("yellow") < text.find("blue")
    );
    turn(
        &s,
        &chat,
        cfg.clone(),
        "Which color was first? Reply with one English word.",
        "allow",
    );
    let follow = call(&s, "read_chat", json!({"id":chat["id"]}));
    assert!(follow["messages"][3]["content"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("yellow"));
    cfg["agent"] = json!(true);
    cfg["workspace"] = json!(dir.path());
    cfg["tools"] = json!(["read_image"]);
    let chat = call(&s, "create_chat", json!({"settings":cfg}));
    let trace = turn(
        &s, &chat, cfg.clone(),
        "Use read_image to inspect sample.jpg. What is its dominant color? Reply with one English color name.",
        "allow"
    );
    assert!(trace.iter().any(|e| e["kind"] == "tool.result"
        && e["payload"]["name"] == "read_image"
        && e["payload"]["status"] == "ok"));
    let data = call(&s, "read_chat", json!({"id":chat["id"]}));
    let text = data["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_lowercase();
    eprintln!("read_image: {text}");
    assert!(text.contains("red"));
    assert_eq!(call(&s, "status", json!({}))["pid"], pid);
    call(&s, "unload_model", json!({}));
}

#[test]
#[ignore = "local Qwen4 + projector, CPU, loopback"]
fn live_projector_cost() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut cfg = catalog::defaults(root);
    cfg["max_tokens"] = json!(4);
    cfg["context"] = json!(4096);
    cfg["threads"] = json!(8);
    cfg["preset"] = json!("qwen4-35b-a3b-q6");
    let mut engine = vortallum_engine::Engine::new();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    for backend in ["native", "bigmoe"] {
        cfg["engine"] = json!(backend);
        for mode in ["off", "always", "always"] {
            cfg["vision_mode"] = json!(mode);
            let p = catalog::profile(root, &cfg, None).unwrap();
            let start = std::time::Instant::now();
            engine.load(&p, &cancel, &mut |_, _| {}).unwrap();
            let status = engine.status();
            eprintln!(
                "{backend} {mode} elapsed {:?} pid={} vision={} RSS={} MiB projector={}",
                start.elapsed(),
                status["pid"],
                status["vision"],
                status["ram_mib"],
                status["projector"]
            );
            if backend == "native" {
                assert_eq!(status["vision"], mode == "always");
            }
            let body = json!({"messages":[{"role":"user","content":format!("{} Reply only OK.","hello ".repeat(384))}]});
            let t = std::time::Instant::now();
            let mut usage = Value::Null;
            engine
                .generate(body, &cancel, &mut |k, v| {
                    if k == "usage.updated" {
                        usage = v
                    }
                })
                .unwrap();
            eprintln!(
                "prompt {:?} cache={} processed={} RSS={} MiB",
                t.elapsed(),
                usage["cache_n"],
                usage["processed"],
                engine.status()["ram_mib"]
            );
        }
        engine.stop();
    }
}

#[test]
#[ignore = "requires ffmpeg and Linux Bubblewrap"]
fn selected_video_frames() {
    let dir = tempfile::Builder::new().prefix("vorta-").tempdir().unwrap();
    let file = dir.path().join("sample.mkv");
    assert!(std::process::Command::new("/usr/bin/ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x240:r=5:d=2",
            "-c:v",
            "mpeg4"
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    let mut candidates = crate::files::preview(&json!([file])).unwrap()["files"].take();
    candidates[0]["frames_ms"] = json!([0, 1000]);
    let images = crate::files::uploads(&candidates).unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(images[1].0, "sample.mkv @ 1.000s.jpg");
    assert_ne!(images[0].2, images[1].2);
    candidates[0]["frames_ms"] = json!([3000]);
    assert_eq!(
        crate::files::uploads(&candidates).unwrap_err(),
        "video_frame_failed"
    );
    fs::write(file, b"changed").unwrap();
    assert_eq!(
        crate::files::uploads(&candidates).unwrap_err(),
        "file_changed"
    );
}

#[test]
#[ignore = "local Qwen4 35B GGUF and FP16 projector, CPU, loopback"]
fn live_toggle_vision() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempdir().unwrap();
    let s = Service::open(root.into(), dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let preset = "qwen4-35b-a3b-q6";
    let mut profiles = init["profiles"].clone();
    profiles["overrides"][preset] = json!({"context":4096,"threads":8,"threads_auto":false});
    let id = &init["chat"]["id"];
    let mut last_pid = Value::Null;
    for (generation, mode) in ["always", "off", "always"].into_iter().enumerate() {
        profiles["overrides"][preset]["vision_mode"] = json!(mode);
        let saved = call(
            &s,
            "save_profiles",
            json!({"id":id,"settings":{"preset":preset},"profiles":profiles}),
        );
        profiles = saved["profiles"].clone();
        let cfg = &saved["chat"]["settings"];
        assert_eq!(cfg["vision_mode"], mode);
        let chat = call(&s, "create_chat", json!({"settings":{"preset":preset}}));
        assert_eq!(chat["settings"]["vision_mode"], mode);
        let other = call(&s, "create_chat", json!({"settings":{"preset":"qwen3.6"}}));
        assert_eq!(other["settings"]["vision_mode"], "always");
        let (tx, rx) = mpsc::channel();
        s.api(
            "load_model",
            json!({"id":id,"settings":cfg}),
            Arc::new(move |e| tx.send(e).unwrap()),
        )
        .unwrap();
        loop {
            let e = rx.recv_timeout(Duration::from_secs(90)).unwrap();
            if e["kind"] == "run.finished" {
                assert_eq!(e["payload"]["status"], "completed", "{e}");
                break;
            }
        }
        let status = call(&s, "status", json!({}));
        eprintln!(
            "mode={mode} pid={} generation={} vision={} RSS={}",
            status["pid"], status["generation"], status["vision"], status["ram_mib"]
        );
        assert_eq!(status["vision"], mode == "always");
        assert_ne!(status["pid"], last_pid);
        assert_eq!(status["generation"], generation + 1);
        last_pid = status["pid"].clone();
    }
    call(&s, "unload_model", json!({}));
}

#[test]
#[ignore = "local Qwen4 35B, CPU, loopback and Bubblewrap"]
fn live_folder_read_with_bash_enabled() {
    let dir = tempdir().unwrap();
    let folder = dir.path().join("notes");
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("weekly.txt"),
        "Статус заказа: доставлен. Номер 7843.",
    )
    .unwrap();
    fs::write(folder.join("other.txt"), "Следующая встреча в пятницу.").unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let s = Service::open(root.into(), dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({}));
    let mut cfg = init["defaults"].clone();
    cfg["max_tokens"] = json!(256);
    cfg["context"] = json!(8192);
    cfg["temperature"] = json!(0.);
    cfg["threads"] = json!(8);
    cfg["preset"] = json!("qwen4-35b-a3b-q6");
    cfg["tools"] = json!(vortallum_agent::tool_names());
    cfg["agent"] = json!(true);
    cfg["workspace"] = json!(folder);
    cfg["policy"] = json!("approve");
    let chat = call(&s, "create_chat", json!({"settings":cfg}));
    call(
        &s,
        "edit_chat",
        json!({"id":chat["id"],"patch":{"settings":cfg}}),
    );
    let events = turn(
        &s,
        &chat,
        cfg,
        "Посмотри, какие файлы в папке, и найди номер заказа. Назови файлы и номер.",
        "deny",
    );
    let requested = events
        .iter()
        .filter(|e| e["kind"] == "tool.requested")
        .map(|e| (&e["payload"]["name"], &e["payload"]["auto"]))
        .collect::<Vec<_>>();
    let data = call(&s, "read_chat", json!({"id":chat["id"]}));
    let answer = &data["messages"].as_array().unwrap().last().unwrap()["content"];
    eprintln!("requests={requested:?} answer={answer}");
    assert!(
        !requested.is_empty()
            && requested.iter().all(|(name, auto)| **auto == true
                && **name != "run_bash"
                && **name != "run_python")
    );
    assert!(answer.as_str().unwrap().contains("7843"));
    call(&s, "unload_model", json!({}));
}
