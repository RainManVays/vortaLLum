use super::*;

fn allow_project_read(name: &str, args: &Value) -> bool {
    let document = |path: &Value| {
        matches!(
            path.as_str(),
            Some("README.md" | "./README.md" | "SPEC.md" | "./SPEC.md")
        )
    };
    match name {
        "read_file" => document(&args["path"]),
        "read_multiple_files" => args["paths"]
            .as_array()
            .is_some_and(|paths| !paths.is_empty() && paths.iter().all(document)),
        // These are the only two files in the temporary project.
        "directory_tree" | "search_content" | "glob" => {
            matches!(args["path"].as_str(), Some("." | "./"))
                || (name == "glob" && args.get("path").is_none())
        }
        _ => false,
    }
}

#[test]
#[ignore = "Live Qwen2.5 Coder 14B Q6, two turns on isolated copies of README.md and SPEC.md"]
fn live_agent_project_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    for file in ["README.md", "SPEC.md"] {
        let bytes = fs::copy(root.join(file), project.path().join(file)).unwrap();
        eprintln!("{file} bytes={bytes}");
    }

    let s = Service::open(root.into(), dir.path().into()).unwrap();
    let data = call(&s, "bootstrap", json!({})).unwrap();
    let id = &data["chat"]["id"];
    let mut cfg = data["defaults"].clone();
    cfg["engine"] = json!("native");
    cfg["mode"] = if std::env::var("VORTALLUM_TEST_HYBRID").as_deref() == Ok("1") {
        if let Ok(budget) = std::env::var("VORTALLUM_TEST_VRAM_MIB") {
            cfg["vram_target_mib"] = json!(budget.parse::<u64>().unwrap());
        }
        json!("hybrid")
    } else {
        json!("cpu")
    };
    cfg["preset"] = json!("qwen2.5-coder-14b-instruct-q6");
    cfg["context"] = json!(32768);
    cfg["threads"] = json!(crate::hardware::logical_cpus().min(6));
    cfg["threads_auto"] = json!(false);
    cfg["temperature"] = json!(0.0);
    cfg["max_tokens"] = json!(450);
    cfg["seed"] = json!(42);
    cfg["tools"] = json!(vortallum_agent::tool_names());
    cfg["agent"] = json!(true);
    cfg["policy"] = json!("ask_each");
    cfg["workspace"] = json!(project.path());

    let mut read_ok = false;
    let mut answer = String::new();
    for (run, text) in [
        ("project-read", "изучи содержимое проекта"),
        ("project-explain", "в чем суть проекта?"),
    ] {
        let (tx, rx) = mpsc::channel();
        s.api(
            "send_message",
            json!({"id":id,"run_id":run,"settings":cfg,"text":text}),
            Arc::new(move |event| {
                let _ = tx.send(event);
            }),
        )
        .unwrap();
        let mut sent = 0;
        let mut reads = std::collections::HashSet::new();
        answer.clear();
        loop {
            let Ok(event) = rx.recv_timeout(Duration::from_secs(600)) else {
                s.reset(true);
                panic!("{run}: timeout or lost event channel");
            };
            let p = &event["payload"];
            let name = p["name"].as_str().unwrap_or_default();
            match event["kind"].as_str().unwrap() {
                "tools.selected" if p["sent"] == true => {
                    sent = p["tools"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|tool| tool["available"] == true)
                        .count();
                    eprintln!("{run} tools={sent}");
                }
                "tool.requested" if p["auto"] != true => {
                    let args = &p["arguments"];
                    let allow = allow_project_read(name, args);
                    if allow && matches!(name, "read_file" | "read_multiple_files") {
                        reads.insert(p["call_id"].as_str().unwrap().to_owned());
                        let files = if name == "read_file" {
                            &args["path"]
                        } else {
                            &args["paths"]
                        };
                        eprintln!("{run} {name} files={files}");
                    }
                    eprintln!("{run} {name} allow={allow}");
                    call(
                        &s,
                        "decide_tool",
                        json!({"run_id":run,"call_id":p["call_id"],"allow":allow}),
                    )
                    .unwrap();
                }
                "question.requested" => {
                    eprintln!("{run} ask_user_question skipped");
                    call(
                        &s,
                        "answer_question",
                        json!({"run_id":run,"call_id":p["call_id"],"answer":null}),
                    )
                    .unwrap();
                }
                "tool.result" => {
                    let result = p["text"].as_str().unwrap_or_default();
                    eprintln!("{run} {name} status={} bytes={}", p["status"], result.len());
                    if p["status"] == "error" {
                        // Only log the error code. Paths and contents may accompany it.
                        let code = result
                            .trim_start_matches("Error: ")
                            .split([':', ' ', '\n'])
                            .next()
                            .unwrap_or("");
                        if code.len() <= 64
                            && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        {
                            eprintln!("{run} {name} error={code}");
                        }
                    }
                    if matches!(name, "read_file" | "read_multiple_files")
                        && reads.remove(p["call_id"].as_str().unwrap())
                        && p["status"] == "ok"
                        && p["decision"] == "allow_once"
                        && result.contains("vortaLLum")
                    {
                        read_ok = true;
                    }
                    answer.clear();
                }
                "message.delta" => {
                    if p["reset"] == true {
                        answer.clear();
                    }
                    answer.push_str(p["text"].as_str().unwrap_or(""));
                }
                "run.finished" => {
                    assert_eq!(p["status"], "completed", "{run} error={}", p["error"]);
                    eprintln!("{run} answer={answer}");
                    assert_eq!(sent, 15, "{run}");
                    break;
                }
                _ => {}
            }
        }
    }
    s.reset(true);
    assert!(read_ok, "Expected an approved read of README.md or SPEC.md");
    let reply = answer.to_lowercase();
    let mentions = |words: &[&str]| words.iter().any(|w| reply.contains(w));
    assert!(
        mentions(&["локаль", "local", "офлайн", "offline"])
            && mentions(&["модел", "model", "llm", "gguf"])
            && mentions(&[
                "чат",
                "диалог",
                "общени",
                "помощник",
                "ассистент",
                "chat",
                "assistant",
                "convers"
            ]),
        "Expected a description of a chat assistant using local models"
    );
}
