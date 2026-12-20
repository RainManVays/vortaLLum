use super::*;
use std::sync::mpsc;
use tempfile::tempdir;

fn input() -> Value {
    serde_json::from_str(include_str!("../../fixtures/comparison.json")).unwrap()
}

fn call(s: &Arc<Service>, op: &str, args: Value) -> Reply {
    s.api(op, args, Arc::new(|_| {}))
}

fn start(s: &Arc<Service>, args: Value, cancel_b: bool) -> (Value, Vec<Value>) {
    let (tx, rx) = mpsc::channel();
    let service = s.clone();
    let request = args["request_id"].clone();
    let receipt = s
        .api(
            "start_comparison",
            args,
            Arc::new(move |event| {
                if cancel_b && event["variant"] == "B" && event["kind"] == "text" {
                    call(
                        &service,
                        "cancel_comparison",
                        json!({"comparison_id":event["comparison_id"],"request_id":request}),
                    )
                    .unwrap();
                }
                tx.send(event).unwrap();
            }),
        )
        .unwrap();
    let mut trace = vec![];
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(90)) {
        assert_eq!(event["comparison_id"], receipt["comparison_id"]);
        assert!(event.get("session_id").is_none());
        trace.push(event);
    }
    let record = call(
        s,
        "read_comparison",
        json!({"comparison_id":receipt["comparison_id"]}),
    )
    .unwrap();
    assert!(!trace.is_empty());
    (record, trace)
}

#[test]
#[ignore = "local Qwen 2.5 1.5B Q8 and both CPU servers required"]
fn live_comparison_cpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let dir = tempdir().unwrap();
    let s = Service::open(root.clone(), dir.path().to_owned()).unwrap();
    let init = call(&s, "bootstrap", json!({})).unwrap();
    let mut settings = init["chat"]["settings"].clone();
    settings["system"] = json!("PRIVATE_CHAT_MARKER");
    settings["policy"] = json!("full");
    let chat_id = json!({"id":init["chat"]["id"]});
    call(
        &s,
        "edit_chat",
        json!({"id":chat_id["id"],"patch":{"settings":settings,"draft":"PRIVATE_CHAT_DRAFT"}}),
    )
    .unwrap();
    let before = s.store.read_chat(field(&chat_id, "id").unwrap()).unwrap();
    assert_eq!(before["settings"]["policy"], "full");
    let mut job = input();
    for variant in ["A", "B"] {
        assert_eq!(job[variant]["mode"], "cpu");
        assert_eq!(job[variant]["preset"], "qwen2.5-1.5b-instruct-q8");
        job[variant]["threads"] = json!(crate::hardware::logical_cpus().min(6));
    }
    let preview = call(&s, "preview_comparison", json!({"job":job})).unwrap();
    assert!(!dir.path().join("stand.sqlite").exists());
    let args = json!({"request_id":"first","job":job,"plan_hash":preview["plan_hash"]});
    let (pair, events) = start(&s, args.clone(), true);
    assert!(!pair.to_string().contains("PRIVATE_CHAT"));
    assert!(!json!(events).to_string().contains("PRIVATE_CHAT"));
    assert_eq!(pair["runs"][0]["status"], "completed", "{pair}");
    assert_eq!(pair["runs"][1]["status"], "cancelled", "{pair}");
    assert_eq!(call(&s, "start_comparison", args).unwrap(), pair);
    assert_eq!(
        s.store.read_chat(field(&chat_id, "id").unwrap()).unwrap(),
        before
    );
    drop(s);
    let s = Service::open(root, dir.path().to_owned()).unwrap();
    assert_eq!(
        call(&s, "bootstrap", json!({})).unwrap()["chat"]["id"],
        chat_id["id"]
    );
    let (again, _) = start(
        &s,
        json!({"request_id":"retry","job":pair["job"],"comparison_id":pair["comparison_id"],"only_b":true,"plan_hash":preview["plan_hash"]}),
        false,
    );
    assert_eq!(again["runs"][0], pair["runs"][0]);
    assert_ne!(again["runs"][1]["run_id"], again["runs"][2]["run_id"]);
    for i in [0, 2] {
        let run = &again["runs"][i];
        assert_eq!(run["status"], "completed", "{run}");
        assert!(!run["text"].as_str().unwrap().trim().is_empty());
        eprintln!("{} {} {}", run["variant"], run["text"], run["usage"]);
        assert!(run["usage"]["prompt_tokens"].is_number());
        assert!(run["usage"]["completion_tokens"].is_number());
        assert!(run["usage"]["total_ms"].is_number());
    }
    let id = json!({"comparison_id":pair["comparison_id"]});
    let winner = &again["runs"][2]["run_id"];
    call(
        &s,
        "select_comparison_result",
        json!({"comparison_id":pair["comparison_id"],"run_id":winner}),
    )
    .unwrap();
    assert_eq!(
        call(&s, "read_comparison", id.clone()).unwrap()["selected_run_id"],
        *winner
    );
    assert_eq!(
        s.store.read_chat(field(&chat_id, "id").unwrap()).unwrap(),
        before
    );
    assert_eq!(s.status()["state"], "empty");
    call(&s, "delete_comparison", id).unwrap();
    assert_eq!(call(&s, "list_comparisons", json!({})).unwrap(), json!([]));
}

fn fake(root: &Path) -> Arc<Service> {
    // Metadata only. No executable is created, so these tests cannot launch a model.
    let models = root.join("models");
    let bin = root.join("runtime/native-cpu");
    fs::create_dir_all(&models).unwrap();
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir(root.join("seed")).unwrap();
    fs::write(models.join("example.gguf"), b"GGUF\x03\0\0\0").unwrap();
    fs::write(bin.join("llama-server"), b"").unwrap();
    fs::write(
        root.join("seed/catalog.json"),
        json!({
            "root":models, "models":[{"id":"test","parts":[{"path":"example.gguf"}]}],
            "presets":[{"model_id":"test","id":"qwen2.5-1.5b-instruct-q8","sampling":{"top-p":1.0}}]
        })
        .to_string(),
    )
    .unwrap();
    Service::open(root.to_owned(), root.to_owned()).unwrap()
}

fn fixture_job() -> Value {
    let mut job = input();
    job["B"]["engine"] = json!("native");
    job
}

#[test]
fn preview_is_standalone_and_pins_input_and_artifact_versions() {
    let dir = tempdir().unwrap();
    let s = fake(dir.path());
    assert_eq!(s.store.list_chats("").unwrap(), json!([]));
    let job = fixture_job();
    let plan = s.plan(&job).unwrap();
    let saved = &plan["job"];
    assert_eq!(plan["differences"], json!([]));
    assert_eq!(saved["files"][0]["sha256"], digest(b"42"));
    assert_eq!(body(saved, "A", ""), body(saved, "B", ""));
    assert_eq!(
        body(saved, "A", ""),
        json!({"messages":[
            {"role":"system","content":"Reply with digits only."},
            {"role":"user","content":"Return just the number from example.txt.\n\n--- example.txt ---\n42"}
        ]})
    );
    assert!(!dir.path().join("stand.sqlite").exists());
    let mut replay = saved.clone();
    replay["A"]["top_p"] = json!(1);
    assert_eq!(s.plan(&replay).unwrap(), plan);
    for key in [
        "agent",
        "tools",
        "policy",
        "chat_id",
        "workspace",
        "models_root",
    ] {
        let mut bad = job.clone();
        bad["A"][key] = json!("private");
        assert!(s.plan(&bad).is_err());
    }
    let mut bad = saved.clone();
    bad["files"][0]["text"] = json!("modified");
    assert_eq!(s.plan(&bad).unwrap_err(), "file_changed");
    fs::write(
        dir.path().join("runtime/native-cpu/llama-server"),
        b"upgrade",
    )
    .unwrap();
    let args = json!({"request_id":"stale","job":job,"plan_hash":plan["plan_hash"]});
    assert_eq!(
        call(&s, "start_comparison", args).unwrap_err(),
        "stale_plan"
    );
    assert_eq!(s.store.list_chats("").unwrap(), json!([]));
    assert_eq!(call(&s, "list_comparisons", json!({})).unwrap(), json!([]));
}

#[test]
fn corrupt_stand_does_not_block_chat() {
    let dir = tempdir().unwrap();
    let s = fake(dir.path());
    let chat = call(&s, "bootstrap", json!({})).unwrap()["chat"].clone();
    assert!(!dir.path().join("stand.sqlite").exists());
    fs::write(dir.path().join("stand.sqlite"), b"broken sqlite").unwrap();
    assert!(call(&s, "list_comparisons", json!({})).is_err());
    assert_eq!(call(&s, "bootstrap", json!({})).unwrap()["chat"], chat);
}

#[test]
fn waiting_pair_never_displaces_or_cancels_chat() {
    let dir = tempdir().unwrap();
    let s = fake(dir.path());
    let chat = Arc::new(Run {
        id: "chat_run".into(),
        chat: "chat".into(),
        cancel: AtomicBool::new(false),
        decision: Mutex::default(),
        deferred: Mutex::new(Deferred::Open),
        wake: Condvar::new(),
    });
    *s.active.lock().unwrap() = Some(chat.clone());
    let job = fixture_job();
    let plan = s.plan(&job).unwrap();
    assert_eq!(plan["busy"], true);
    let mut args = json!({"job":job,"plan_hash":plan["plan_hash"],"request_id":"early"});
    call(&s, "cancel_comparison", json!({"request_id":"early"})).unwrap();
    assert_eq!(
        call(&s, "start_comparison", args.clone()).unwrap_err(),
        "cancelled"
    );
    args["request_id"] = json!("queued");
    let (tx, rx) = mpsc::channel();
    let receipt = s
        .api(
            "start_comparison",
            args.clone(),
            Arc::new(move |e| tx.send(e).unwrap()),
        )
        .unwrap();
    assert_eq!(receipt["runs"][0]["status"], "queued");
    assert_eq!(call(&s, "start_comparison", args).unwrap(), receipt);
    assert!(call(
        &s,
        "cancel_comparison",
        json!({"request_id":"queued","comparison_id":"other"})
    )
    .is_err());
    assert!(call(&s, "cancel_run", json!({"run_id":"queued"})).is_err());
    call(
        &s,
        "cancel_comparison",
        json!({"request_id":"queued","comparison_id":receipt["comparison_id"]}),
    )
    .unwrap();
    for variant in ["A", "B"] {
        let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(event["variant"], variant);
        assert_eq!(event["kind"], "cancelled");
    }
    assert!(Arc::ptr_eq(
        s.active.lock().unwrap().as_ref().unwrap(),
        &chat
    ));
    assert!(!chat.cancel.load(Ordering::Acquire));
    assert_eq!(
        call(&s, "list_comparisons", json!({})).unwrap()[0]["status"],
        "cancelled"
    );
    assert!(s
        .open_stand()
        .unwrap()
        .queue
        .lock()
        .unwrap()
        .pending
        .is_none());
}

fn with_skill(s: &Arc<Service>, dir: &Path) {
    let init = call(s, "bootstrap", json!({})).unwrap();
    let mut profiles = init["profiles"].clone();
    let file = dir.join("SKILL.md");
    fs::write(&file,"---\nname: proof\n---\nFor this exercise, the code is 4739. If asked for the code reply only with 4739.").unwrap();
    profiles["skills"] = json!({"roots":[dir],"enabled":[file]});
    s.store
        .save_profiles(
            field(&init["chat"], "id").unwrap(),
            init["chat"]["settings"].clone(),
            profiles,
        )
        .unwrap();
}

#[test]
fn modes_pin_their_own_resources() {
    let dir = tempdir().unwrap();
    let s = fake(dir.path());
    with_skill(&s, dir.path());
    let mut job = fixture_job();
    job["B"]["execution"] = json!("skills");
    job["B"]["skill_aliases"] = json!(["proof"]);
    let plan = s.plan(&job).unwrap();
    assert!(!plan.to_string().contains("4739"));
    let defaults = s.stand_defaults().unwrap();
    for variant in ["A", "B"] {
        let (_, _, r) = s.stand_profile(&defaults, &job[variant]).unwrap();
        let data = body(&job, variant, &r.instructions);
        assert_eq!(data.to_string().contains("4739"), variant == "B");
        assert!(data.get("tools").is_none());
    }
    fs::write(
        dir.path().join("SKILL.md"),
        "---\nname: proof\n---\nchanged",
    )
    .unwrap();
    assert_ne!(s.plan(&job).unwrap()["plan_hash"], plan["plan_hash"]);
    job["B"]["skill_aliases"] = json!(["unknown"]);
    assert_eq!(s.plan(&job).unwrap_err(), "skill_unavailable");
    job["B"]["skill_aliases"] = json!([]);
    job["B"]["tool_names"] = json!(["read_file"]);
    assert!(s.plan(&job).is_err());
    job["B"]["execution"] = json!("agent");
    let old = s.plan(&job).unwrap();
    job["B"]["round_limit"] = json!(24);
    assert_eq!(s.plan(&job).unwrap()["job"], old["job"]);
    job["B"]["round_limit"] = json!(48);
    let updated = s.plan(&job).unwrap();
    assert_eq!(updated["job"]["B"]["round_limit"], 48);
    assert_ne!(updated["plan_hash"], old["plan_hash"]);
    assert_eq!(updated["job"]["A"], old["job"]["A"]);
    job["B"]["round_limit"] = json!(129);
    assert!(s.plan(&job).is_err());
    job["B"]["round_limit"] = json!(1);
    job["B"]["tool_names"] = json!(["custom_forged"]);
    assert!(s.plan(&job).is_err());
}

#[test]
#[ignore = "local CPU Qwen 2.5 1.5B Q8, llama.cpp and BigMoeOnEdge"]
fn live_stand_modes_cpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned();
    let dir = tempdir().unwrap();
    let s = Service::open(root, dir.path().to_owned()).unwrap();
    with_skill(&s, dir.path());
    let mut job = fixture_job();
    job["prompt"]=json!("First call read_file with path example.txt if the function is available. Then give the code from your skill. Reply with digits only.");
    for v in ["A", "B"] {
        assert_eq!(job[v]["preset"], "qwen2.5-1.5b-instruct-q8");
        assert_eq!(job[v]["mode"], "cpu");
        job[v]["system"] = json!("");
        job[v]["max_tokens"] = json!(256);
        job[v]["threads"] = json!(crate::hardware::logical_cpus().min(6));
        job[v]["skill_aliases"] = json!(["proof"]);
    }
    job["A"]["execution"] = json!("skills");
    job["B"]["execution"] = json!("agent");
    job["B"]["tool_names"] = json!(["read_file"]);
    for engine in ["native", "bigmoe"] {
        job["A"]["engine"] = json!(engine);
        job["B"]["engine"] = json!(engine);
        eprintln!("{engine}");
        let plan = s.plan(&job).unwrap();
        let (pair, _) = start(
            &s,
            json!({"job":plan["job"],"plan_hash":plan["plan_hash"],"request_id":engine}),
            false,
        );
        for r in pair["runs"].as_array().unwrap() {
            eprintln!(
                "{} {} text={} err={} tools={} calls={} total_ms={}",
                r["variant"],
                r["status"],
                r["text"],
                r["error"],
                r["usage"]["actions"],
                r["usage"]["calls"].as_array().map_or(1, Vec::len),
                r["usage"]["total_ms"]
            );
            assert_eq!(r["status"], "completed");
        }
        assert!(pair["runs"][0]["text"].as_str().unwrap().contains("4739"));
        assert_eq!(pair["runs"][1]["usage"]["tool_ok"], 1);
    }
    assert_eq!(s.store.list_chats("").unwrap().as_array().unwrap().len(), 1);
}

#[test]
fn agent_isolates_files_and_decisions_and_counts_actual_outcomes() {
    let dir = tempdir().unwrap();
    let service = fake(dir.path());
    let stand = service.open_stand().unwrap();
    let run = Arc::new(Run {
        id: "job".into(),
        chat: String::new(),
        cancel: AtomicBool::new(false),
        decision: Mutex::default(),
        deferred: Mutex::new(Deferred::Closed),
        wake: Condvar::new(),
    });
    stand.queue.lock().unwrap().pending = Some(Pending {
        id: "pair".into(),
        run: run.clone(),
    });
    let mut job = fixture_job();
    for variant in ["A", "B"] {
        job[variant]["execution"] = json!("agent");
        job[variant]["tool_names"] =
            json!(["read_file", "write_file", "ask_user_question", "web_search"]);
        let mut stats = agent::Stats::default();
        let mut round = 0;
        let mut actions = vec![];
        let attempt = agent::Attempt {
            job: &job,
            variant,
            key: variant,
            run: &run,
            resources: agent::Resources::default(),
        };
        let mut payload=stats.execute(attempt,&mut |event,data|{
            if event!="decision" {return;}
            actions.push(data["name"].clone());
            let mut reply=json!({"request_id":"job","comparison_id":"pair","run_id":"wrong","call_id":data["call_id"]});
            if data["name"]=="web_search" {reply["decision"]=json!("deny")}else{reply["answer"]=json!("choice")};
            assert!(stand.respond(&reply).is_err());
            reply["run_id"]=json!(variant);
            stand.respond(&reply).unwrap();
            assert!(stand.respond(&reply).is_err());
        },&mut |input,emit|{
            round+=1;
            assert_eq!(input["tools"].as_array().unwrap().len(),4);
            emit("request.sent",json!({}));
            emit("usage.updated",json!({"prompt_tokens":3,"completion_tokens":2}));
            let last=&input["messages"].as_array().unwrap().last().unwrap()["content"];
            let (name,args)=match round{
                1=>("read_file",json!({"path":"example.txt"})),
                2=>{assert!(last.as_str().unwrap().contains("42")); ("write_file",json!({"path":"example.txt","content":"changed"}))},
                3=>("read_file",json!({"path":"missing.txt"})),
                4=>("web_search",json!({"query":"local-test"})),
                5=>("ask_user_question",json!({"question":"Choose","options":["choice"]})),
                _=>{assert_eq!(last,"choice"); return Ok(json!({"text":"ok"}))}
            };
            Ok(json!({"text":"","tool_calls":[{"id":format!("call-{round}"),"type":"function","function":{"name":name,"arguments":args.to_string()}}]}))
        }).unwrap();
        stats.finish(&mut payload);
        let u = &payload["usage"];
        assert_eq!(
            actions,
            vec![json!("web_search"), json!("ask_user_question")]
        );
        assert_eq!(u["round"], 6);
        assert_eq!(u["tool_calls"], 5);
        assert_eq!(u["tool_ok"], 3, "{u}");
        assert_eq!(u["tool_denied"], 1);
        assert_eq!(u["tool_errors"], 1);
        assert_eq!(u["prompt_tokens"], 18);
        assert_eq!(u["completion_tokens"], 12);
        assert!(!payload.to_string().contains("local-test"));
    }
    // A one-round retry must stop after the tool result, before another inference.
    job["B"]["round_limit"] = json!(1);
    let mut stats = agent::Stats::default();
    let mut calls = 0;
    let err = stats.execute(
        agent::Attempt {
            job: &job,
            variant: "B",
            key: "retry",
            run: &run,
            resources: agent::Resources::default(),
        },
        &mut |_, _| {},
        &mut |_, _| {
            calls += 1;
            Ok(json!({"text":"","tool_calls":[{"id":"read","type":"function",
                "function":{"name":"read_file","arguments":json!({"path":"example.txt"}).to_string()}}]}))
        },
    ).unwrap_err();
    assert_eq!(err, "round_limit");
    assert_eq!(calls, 1);
    let mut payload = json!({"error":err});
    stats.finish(&mut payload);
    assert_eq!(payload["usage"]["round"], 1);
    assert_eq!(payload["usage"]["tool_ok"], 1);
    assert_eq!(service.store.list_chats("").unwrap(), json!([]));
}
