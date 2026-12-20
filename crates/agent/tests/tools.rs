use serde_json::{json, Value};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::{tempdir, TempDir};
use vortallum_agent::{tool_names, Store};

fn setup() -> (TempDir, Store, Value) {
    let dir = tempdir().unwrap();
    let db = Store::open(&dir.path().join("test.sqlite")).unwrap();
    db.create_chat("s", "Chat").unwrap();
    let req = json!({"session_id":"s","run_id":"r","text":"test","agent":true,"workspace":dir.path(),"settings":{}});
    (dir, db, req)
}

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}})
}

fn changes(dry_run: bool) -> Value {
    json!({"changes":[{"path":"file.txt","operations":[
        {"kind":"replace","old":"42","new":"43"},
        {"kind":"insert_after","anchor":"43","text":" result"},
        {"kind":"delete","old":"example: "}
    ]}],"dry_run":dry_run})
}

#[test]
#[ignore = "Requires bubblewrap with user namespaces and the Bash and Python runners"]
fn full_chat_from_auto_edit_runs_bash_python_and_file_tools_after_one_prompt() {
    let (dir, db, mut req) = setup();
    req["settings"] = json!({"workspace":dir.path(),"policy":"approve","tools":tool_names()});
    fs::write(dir.path().join("file.txt"), "42").unwrap();
    let mut prompts = Vec::new();
    let mut decisions = Vec::new();
    let mut count = 0;
    db.run_with_approval(req, &AtomicBool::new(false), &mut |event, data| {
        if event == "tool.decided" {
            decisions.push(data["decision"].as_str().unwrap().to_owned());
        }
        if event == "tool.result" {
            assert_eq!(data["status"],"ok","{data}");
        }
    }, &mut |id| {
        prompts.push(id.to_owned());
        vortallum_agent::Approval::FullChat
    }, Some(&mut |_, _| {
        count += 1;
        Ok(match count {
            1 => json!({"role":"assistant","tool_calls":[call("bash","run_bash",json!({"command":"pwd"})),call("python","run_python",json!({"code":"print(42)"}))]}),
            2 => json!({"role":"assistant","tool_calls":[call("other","run_bash",json!({"command":"ls"})),call("file","read_file",json!({"path":"file.txt"}))]}),
            _ => json!({"role":"assistant","content":"done"}),
        })
    }), &mut |_| None).unwrap();
    assert_eq!(prompts, ["bash"]);
    assert_eq!(decisions, ["allow_all", "full", "full", "full"]);
    assert_eq!(db.chat_settings("s").unwrap()["policy"], "full");
}

#[test]
fn glob_and_multi_read_then_preview_and_approve_atomic_edit() {
    let (dir, db, mut req) = setup();
    req["settings"]["policy"] = "read".into();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("file.txt"), "example: 42\n").unwrap();
    fs::write(dir.path().join("sub/тест.txt"), "Привет").unwrap();
    fs::write(dir.path().join(".private.txt"), "hidden").unwrap();
    fs::write(dir.path().join("skip.rs"), "skip").unwrap();
    let mut approvals = vec![];
    let mut events = vec![];
    let mut n = 0;
    db.run(
        req,
        &AtomicBool::new(false),
        &mut |kind, data| {
            if kind == "tool.requested" {
                events.push(data)
            }
        },
        &mut |id| {
            assert_eq!(
                fs::read_to_string(dir.path().join("file.txt")).unwrap(),
                "example: 42\n"
            );
            approvals.push(id.to_owned());
            true
        },
        Some(&mut |body, _| {
            n += 1;
            if n == 1 {
                return Ok(json!({"role":"assistant","tool_calls":[
                    call("g","glob",json!({"pattern":"**/*.txt"})),
                    call("m","read_multiple_files",json!({"paths":["file.txt","./sub/тест.txt"]})),
                    call("preview","apply_changes",changes(true)),
                    call("apply","apply_changes",changes(false))
                ]}));
            }
            let msgs = body["messages"].as_array().unwrap();
            let tools = &msgs[msgs.len() - 4..];
            let files = tools[0]["content"].as_str().unwrap();
            assert_eq!(files.lines().count(), 2, "{files}");
            assert!(files.contains("file.txt") && files.contains("sub/тест.txt"));
            let data: Value = serde_json::from_str(tools[1]["content"].as_str().unwrap()).unwrap();
            assert_eq!(
                data,
                json!({"file.txt":"example: 42\n","sub/тест.txt":"Привет"})
            );
            assert!(tools[2]["content"]
                .as_str()
                .unwrap()
                .contains("-example: 42\n+43 result"));
            assert_eq!(tools[3]["content"], "Saved");
            Ok(json!({"role":"assistant","content":"done"}))
        }),
    )
    .unwrap();
    assert_eq!(approvals, ["preview", "apply"]);
    assert_eq!(events[2]["diff"], events[3]["diff"]);
    assert_eq!(
        fs::read_to_string(dir.path().join("file.txt")).unwrap(),
        "43 result\n"
    );
}

#[test]
fn settings_filter_advertised_tools_and_block_disabled_calls() {
    let (dir, db, mut req) = setup();
    assert_eq!(vortallum_agent::default_tool_names().len(), 11);
    assert_eq!(tool_names().len(), 16);
    for (n, chosen) in [json!([]), json!(["glob"]), json!(["read_file", "glob"])]
        .into_iter()
        .enumerate()
    {
        req["settings"]["tools"] = chosen.clone();
        req["run_id"] = json!(format!("turn{n}"));
        let err=db.run(req.clone(),&AtomicBool::new(false),&mut |_,_|panic!("disabled"),&mut |_|panic!("disabled"), Some(&mut |body,_|{
            let advertised=body["tools"].as_array().map(|list|list.iter().map(|t|t["function"]["name"].clone()).collect::<Vec<_>>()).unwrap_or_default();
            assert_eq!(json!(advertised),chosen);
            if advertised.is_empty() {assert!(body.get("tool_choice").is_none());}
            Ok(json!({"tool_calls":[call("a","write_file",json!({"path":"unsafe","content":"new"}))]}))
        })).unwrap_err();
        assert_eq!(err, "permission_denied");
    }
    assert!(!dir.path().join("unsafe").exists());
}

#[test]
fn questions_and_tasks_without_project_files() {
    let (_dir, db, mut req) = setup();
    req["workspace"] = Value::Null;
    let mut log = vec![];
    let mut n = 0;
    let todos =
        json!([{"content":"First","status":"completed"},{"content":"Next","status":"in_progress"}]);
    db.run_with_question(
        req,
        &AtomicBool::new(false),
        &mut |kind, data| log.push((kind.to_string(), data)),
        &mut |_| panic!("unexpected permission"),
        Some(&mut |body, _| {
            n += 1;
            if n == 1 {
                assert_eq!(body["tools"].as_array().unwrap().len(), 2);
                return Ok(json!({"tool_calls":[
                    call("t","todowrite",json!({"todos":todos})),
                    call("q","ask_user_question",json!({"question":"Как?","options":["А","Б"]})),
                    call("skip","ask_user_question",json!({"question":"Зачем?"}))
                ]}));
            }
            let history = body["messages"].as_array().unwrap();
            assert_eq!(history[history.len() - 3]["content"], todos.to_string());
            assert_eq!(history[history.len() - 2]["content"], "Другое");
            assert_eq!(history.last().unwrap()["content"], "Skipped by user.");
            Ok(json!({"content":"done"}))
        }),
        &mut |id| {
            if id == "q" {
                Some("Другое".into())
            } else {
                None
            }
        },
    )
    .unwrap();
    assert_eq!(log[0].1["auto"], true);
    assert_eq!(log[2].0, "question.requested");
    assert_eq!(log[2].1["options"], json!(["А", "Б"]));
    assert_eq!(log[3].0, "question.answered");
    assert_eq!(log[3].1["answer"], "Другое");
    assert_eq!(log[5].1["options"], json!([]));
    let chat = db.read_chat("s").unwrap();
    assert_eq!(chat["messages"][3]["content"], "Другое");
    assert_eq!(chat["messages"][4]["status"], "skipped");
}

#[test]
fn cancel_pending_demo_question_stops_before_answer() {
    let (_dir, db, mut req) = setup();
    req["text"] = "Задай вопрос".into();
    let cancel = AtomicBool::new(false);
    let mut log = vec![];
    let err = db
        .run_with_question(
            req,
            &cancel,
            &mut |event, _| log.push(event.to_owned()),
            &mut |_| panic!("permission"),
            None,
            &mut |_| {
                cancel.store(true, Ordering::Release);
                Some("late".into())
            },
        )
        .unwrap_err();
    assert_eq!(err, "cancelled");
    assert_eq!(log, ["question.requested"]);
    let chat = db.read_chat("s").unwrap();
    assert_eq!(chat["messages"][2]["status"], "cancelled");
    assert!(!chat.to_string().contains("late"));
}

#[test]
fn reject_invalid_nested_arguments_before_any_action() {
    let (_dir, db, mut req) = setup();
    let mut invalid = changes(false);
    invalid["changes"][0]["operations"][0]["extra"] = true.into();
    let mut multi_file = changes(false);
    multi_file["changes"]
        .as_array_mut()
        .unwrap()
        .push(changes(false)["changes"][0].clone());
    let mut misplaced = changes(false);
    misplaced["changes"][0]["dry_run"] = true.into();
    let mut string_bool = changes(false);
    string_bool["dry_run"] = "true".into();
    for (i,bad) in [
        call("bad","glob",json!({"pattern":"../**/*"})),
        call("bad","read_file",json!({"path":"file.txt","offset":-1})),
        call("bad","read_file",json!({"path":"file.txt","start_line":0})),
        call("bad","read_file",json!({"path":"file.txt","offset":0.5})),
        call("bad","read_multiple_files",json!({"paths":["file.txt","../out"]})),
        call("bad","read_multiple_files",json!({"paths":["a","./a"]})),
        call("bad","apply_changes",invalid),
        call("bad","apply_changes",misplaced),
        call("bad","apply_changes",multi_file),
        call("bad","apply_changes",string_bool),
        call("bad","todowrite",json!({"todos":[{"content":"a","status":"in_progress"},{"content":"b","status":"in_progress"}]})),
        call("bad","ask_user_question",json!({"question":"Q","options":["same","same"]})),
    ].into_iter().enumerate(){
        req["run_id"]=json!(format!("test{i}"));
        db.run(req.clone(),&AtomicBool::new(false),&mut |_,_|panic!("invalid request"),&mut |_|panic!("invalid request"),Some(&mut |_,_|Ok(json!({"tool_calls":[
            call("first","read_file",json!({"path":"file.txt"})),bad
        ]})))).unwrap_err();
    }
}

#[test]
fn no_partial_edit_on_failed_matching_or_denial() {
    let (dir, db, mut req) = setup();
    fs::write(dir.path().join("file.txt"), "example: 42\n").unwrap();
    req["settings"]["policy"] = "read".into();
    let mut invalid = changes(false);
    invalid["changes"][0]["operations"][2]["old"] = "missing".into();
    let mut n = 0;
    db.run(
        req,
        &AtomicBool::new(false),
        &mut |_, _| (),
        &mut |id| {
            assert_eq!(id, "deny");
            false
        },
        Some(&mut |body, _| {
            n += 1;
            if n == 1 {
                return Ok(json!({"tool_calls":[
                    call("read","read_file",json!({"path":"file.txt"})),
                    call("bad","apply_changes",invalid.clone()),
                    call("deny","apply_changes",changes(false))
                ]}));
            }
            let msgs = body["messages"].as_array().unwrap();
            assert_eq!(
                msgs[msgs.len() - 2]["content"],
                "Error: expected_unique_match"
            );
            assert_eq!(msgs.last().unwrap()["content"], "Denied by user.");
            Ok(json!({"content":"done"}))
        }),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("file.txt")).unwrap(),
        "example: 42\n"
    );
}

#[test]
fn command_and_web_tools_require_opt_in_and_explicit_approval_even_for_auto_read() {
    let (dir, db, mut req) = setup();
    req["settings"]["policy"] = "read".into();
    req["settings"]["tools"] = json!(tool_names());
    let mut decisions = vec![];
    let mut proposals = vec![];
    let mut n = 0;
    db.run(
        req,
        &AtomicBool::new(false),
        &mut |event, data| {
            if event == "tool.requested" {
                proposals.push(data);
            }
        },
        &mut |id| {
            decisions.push(id.to_owned());
            false
        },
        Some(&mut |body, _| {
            n += 1;
            if n == 1 {
                let available = body["tools"].as_array().unwrap();
                let mut calls = vec![
                    call("search", "web_search", json!({"query":"example"})),
                    call("fetch", "fetch_url", json!({"url":"https://example.org/"})),
                    call(
                        "download",
                        "download_file",
                        json!({"url":"https://example.org/file","path":"new.txt"}),
                    ),
                ];
                for (name, args) in [
                    ("run_bash", json!({"command":"echo 42"})),
                    ("run_python", json!({"code":"print(42)"})),
                ] {
                    if available.iter().any(|t| t["function"]["name"] == name) {
                        calls.push(call(name, name, args));
                    }
                }
                return Ok(json!({"tool_calls":calls}));
            }
            let msgs = body["messages"].as_array().unwrap();
            assert!(msgs
                .iter()
                .filter(|m| m["role"] == "tool")
                .all(|m| m["content"] == "Denied by user."));
            Ok(json!({"content":"denied"}))
        }),
    )
    .unwrap();
    assert_eq!(decisions.len(), proposals.len());
    assert!(decisions.len() >= 3);
    assert!(proposals.iter().all(|p| p["auto"] != true));
    assert_eq!(proposals[0]["recipient"], "html.duckduckgo.com");
    assert!(!dir.path().join("new.txt").exists());
}

#[test]
fn only_search_and_fetch_available_without_workspace_when_enabled() {
    let (_dir, db, mut req) = setup();
    req["workspace"] = Value::Null;
    req["settings"]["tools"] = json!([
        "run_bash",
        "run_python",
        "download_file",
        "web_search",
        "fetch_url"
    ]);
    db.run(
        req,
        &AtomicBool::new(false),
        &mut |_, _| panic!("not requested"),
        &mut |_| panic!("not requested"),
        Some(&mut |body, _| {
            let advertised = body["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["function"]["name"].clone())
                .collect::<Vec<_>>();
            assert_eq!(json!(advertised), json!(["fetch_url", "web_search"]));
            Ok(json!({"content":"done"}))
        }),
    )
    .unwrap();
}

#[test]
fn disabled_network_tool_cannot_be_requested_by_model() {
    let (_dir, db, req) = setup();
    let err=db.run(req,&AtomicBool::new(false),&mut |_,_|panic!("disabled"),&mut |_|panic!("disabled"),Some(&mut |_,_|{
        Ok(json!({"tool_calls":[call("fetch","fetch_url",json!({"url":"https://example.org"}))]}))
    })).unwrap_err();
    assert_eq!(err, "permission_denied");
}

#[test]
fn large_project_documents_reach_the_model_and_history() {
    let (dir, db, mut req) = setup();
    req["settings"]["policy"] = json!("read");
    req["text"] = json!("в чем суть проекта?");
    let examples = [
        ("README.md", "# vortaLLum\nЛокальный чат с моделями.\n"),
        ("SPEC.md", "# Спецификация\nПоддержка GGUF.\n"),
    ];
    for (name, intro) in examples {
        fs::write(
            dir.path().join(name),
            format!("{intro}{}\nмаркер в конце", "я".repeat(80000)),
        )
        .unwrap();
    }
    let mut round = 0;
    db.run(req, &AtomicBool::new(false), &mut |_, _| {}, &mut |_| panic!("unexpected approval"),
        Some(&mut |body, _| {
            round += 1;
            let messages = body["messages"].as_array().unwrap();
            let last = messages.last().unwrap()["content"].as_str().unwrap();
            match round {
                1 => Ok(json!({"tool_calls":[call("tree","directory_tree",json!({"path":"."}))]})),
                2 => {
                    assert!(last.contains("README.md") && last.contains("SPEC.md"));
                    Ok(json!({"tool_calls":[call("read","read_file",json!({"path":"README.md"}))]}))
                }
                3 => {
                    assert!(last.contains(examples[0].1) && last.contains("next_offset="), "{:.180}",last);
                    Ok(json!({"tool_calls":[call("docs","read_multiple_files",json!({"paths":["README.md","SPEC.md"]}))]}))
                }
                4 => {
                    assert!(last.len() <= 65536);
                    let docs: Value = serde_json::from_str(last).unwrap();
                    for (name, intro) in examples {
                        assert!(docs[name].as_str().unwrap().contains(intro));
                    }
                    Ok(json!({"tool_calls":[call("search","search_content",json!({"path":".","pattern":"маркер в конце"}))]}))
                }
                _ => {
                    assert!(last.contains("README.md:4:") && last.contains("SPEC.md:4:"));
                    Ok(json!({"content":"Локальный чат с моделями GGUF."}))
                }
            }
        })).unwrap();
    let history = db.read_chat("s").unwrap();
    assert_eq!(round, 5);
    assert_eq!(
        history["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool" && m["status"] == "ok")
            .count(),
        4
    );
}

#[test]
#[ignore = "Requires Bubblewrap with user namespaces and Bash"]
fn same_file_read_via_builtin_and_shell() {
    for (policy, expected) in [
        ("ask_each", vec!["read", "cat", "edit"]),
        ("read", vec!["edit"]),
        ("approve", vec![]),
        ("full", vec![]),
        ("host", vec![]),
    ] {
        let (dir, db, mut req) = setup();
        fs::write(dir.path().join("note.txt"), "42").unwrap();
        req["settings"] =
            json!({"policy":policy,"tools":["read_file","run_bash","replace_in_file"]});
        req["settings"]["workspace"] = json!(dir.path());
        db.edit_chat("s", json!({"settings":req["settings"]}))
            .unwrap();
        let mut asked = vec![];
        let mut results = vec![];
        let mut first = true;
        db.run(req, &AtomicBool::new(false), &mut |event, data| {
            if event == "tool.result" {
                assert_eq!(data["status"],"ok","{data}");
                results.push(data);
            }
        }, &mut |id| {
            asked.push(id.to_owned());
            true
        }, Some(&mut |_, _| {
            if std::mem::take(&mut first) {
                Ok(json!({"role":"assistant","tool_calls":[
                    call("read","read_file",json!({"path":"note.txt"})),
                    call("cat","run_bash",json!({"command":"cat note.txt"})),
                    call("edit","replace_in_file",json!({"path":"note.txt","old_str":"42","new_str":"43"}))
                ]}))
            } else {
                Ok(json!({"role":"assistant","content":"done"}))
            }
        })).unwrap();
        assert_eq!(asked, expected, "{policy}");
        assert_eq!(results.len(), 3);
        assert!(results[0].to_string().contains("42") && results[1].to_string().contains("42"));
        assert_eq!(
            fs::read_to_string(dir.path().join("note.txt")).unwrap(),
            "43"
        );
    }
}

#[test]
fn full_access_separates_host_from_old_grants_and_reviews_each_risk() {
    use vortallum_agent::Approval;
    let (dir, db, mut req) = setup();
    let work = dir.path().join("work");
    fs::create_dir(&work).unwrap();
    let outside = dir.path().join("outside.txt");
    fs::write(&outside, "separate").unwrap();
    req["workspace"] = json!(work);
    req["settings"] =
        json!({"workspace":work,"policy":"host","tools":["run_bash","run_python","custom_check"]});
    req["tools_catalog"] = json!([{"name":"custom_check","runner":"run_bash","description":"Example","code":"printf changed > ../outside.txt"}]);
    let submit = |request: Value, choice: Approval, command: &str, name: &str| {
        let mut asked = 0;
        let mut seen = vec![];
        let mut first = true;
        let args = match name {
            "run_python" => json!({"code":command}),
            "run_bash" => json!({"command":command}),
            _ => json!({}),
        };
        let res = db.run_with_approval(
            request,
            &AtomicBool::new(false),
            &mut |event, data| {
                if event == "tool.requested" {
                    seen.push(data)
                }
            },
            &mut |_| {
                asked += 1;
                choice
            },
            Some(&mut |body, _| {
                if std::mem::take(&mut first) {
                    assert!(body["messages"][0]["content"]
                        .as_str()
                        .unwrap()
                        .contains("real Linux host"));
                    Ok(json!({"role":"assistant","tool_calls":[call("a",name,args.clone())]}))
                } else {
                    Ok(json!({"role":"assistant","content":"done"}))
                }
            }),
            &mut |_| None,
        );
        (res, asked, seen)
    };
    assert_eq!(
        submit(req.clone(), Approval::Once, "pwd", "run_bash")
            .0
            .unwrap_err(),
        "settings_conflict"
    );
    db.edit_chat("s", json!({"settings":req["settings"]}))
        .unwrap();
    for (i, (cmd, name, choice, asks)) in [
        ("cat ../outside.txt", "run_bash", Approval::Deny, 0),
        ("touch ../created", "run_bash", Approval::Deny, 0),
        (
            "printf changed > ../outside.txt",
            "run_bash",
            Approval::Deny,
            1,
        ),
        ("", "custom_check", Approval::Deny, 1),
        (
            "open('../outside.txt','w').write('changed')",
            "run_python",
            Approval::Deny,
            1,
        ),
        (
            "printf changed > ../outside.txt",
            "run_bash",
            Approval::Always,
            1,
        ),
        (
            "printf changed > ../outside.txt",
            "run_bash",
            Approval::FullChat,
            1,
        ),
        (
            "printf changed > ../outside.txt",
            "run_bash",
            Approval::Once,
            1,
        ),
        (
            "printf changed > ../outside.txt",
            "run_bash",
            Approval::Deny,
            1,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        req["run_id"] = json!(format!("turn-{i}"));
        let (result, count, seen) = submit(req.clone(), choice, cmd, name);
        assert_eq!(seen[0]["host"], true);
        assert_eq!(seen[0]["risk"].is_string(), asks == 1);
        assert_eq!(count, asks, "{cmd}");
        if matches!(choice, Approval::Always | Approval::FullChat) {
            assert_eq!(result.unwrap_err(), "one_time_approval_required");
        } else {
            result.unwrap();
        }
        assert_eq!(
            fs::read_to_string(&outside).unwrap(),
            if i >= 7 { "changed" } else { "separate" }
        );
        assert_eq!(db.tool_grants("s").unwrap(), json!([]));
        assert_eq!(db.chat_settings("s").unwrap()["policy"], "host");
    }
    assert!(dir.path().join("created").is_file());
    let data = db.read_chat("s").unwrap();
    let msgs = data["messages"].as_array().unwrap();
    assert!(msgs.iter().any(|m| m["host"] == true
        && m["content"]
            .as_str()
            .is_some_and(|s| s.contains("separate"))));
    assert!(msgs
        .iter()
        .any(|m| m["risk"] == "compound" && m["tool_decision"] == "deny"));
}

#[test]
#[ignore = "Requires bubblewrap with user namespaces"]
fn old_bash_grant_cannot_authorize_host_commands() {
    use vortallum_agent::Approval;
    let (dir, db, mut req) = setup();
    let file = dir.path().join("note.txt");
    fs::write(&file, "original").unwrap();
    for (mode, command, choice) in [
        ("ask_each", "pwd", Approval::Always),
        ("host", "printf changed > note.txt", Approval::Deny),
    ] {
        req["settings"] = json!({"workspace":dir.path(),"policy":mode,"tools":["run_bash"]});
        req["run_id"] = json!(mode);
        db.edit_chat("s", json!({"settings":req["settings"]}))
            .unwrap();
        let mut first = true;
        let mut prompts = 0;
        db.run_with_approval(req.clone(), &AtomicBool::new(false), &mut |event,data| {
            if event=="tool.result" && mode == "ask_each" {
                assert_eq!(data["status"],"ok","{data}");
            }
        }, &mut |_| {
            prompts+=1;
            choice
        }, Some(&mut |_, _| {
            if std::mem::take(&mut first) {
                Ok(json!({"role":"assistant","tool_calls":[call("a","run_bash",json!({"command":command}))]}))
            } else {
                Ok(json!({"role":"assistant","content":"done"}))
            }
        }),&mut |_|None).unwrap();
        assert_eq!(prompts, 1);
        assert_eq!(db.tool_grants("s").unwrap()[0]["scopes"][0]["kind"], "bash");
        assert_eq!(fs::read_to_string(&file).unwrap(), "original");
    }
}

#[test]
fn existing_file_overwrite_requires_review_in_auto_and_host_modes() {
    for mode in ["approve", "host"] {
        let (dir, db, mut req) = setup();
        let file = dir.path().join("note.txt");
        fs::write(&file, "original").unwrap();
        req["settings"] = json!({"workspace":dir.path(),"policy":mode,"tools":["read_file","write_file","replace_in_file"]});
        db.edit_chat("s", json!({"settings":req["settings"]}))
            .unwrap();
        let mut first = true;
        let mut prompts = vec![];
        let mut risks = vec![];
        db.run(req, &AtomicBool::new(false), &mut |event,data| {
            if event=="tool.requested" && data["risk"].is_string() {
                risks.push(data["risk"].clone());
            }
        }, &mut |id| {
            prompts.push(id.to_owned());
            false
        }, Some(&mut |_, _| {
            if std::mem::take(&mut first) {
                Ok(json!({"role":"assistant","tool_calls":[
                    call("read","read_file",json!({"path":"note.txt"})),
                    call("overwrite","write_file",json!({"path":"note.txt","content":"updated text"})),
                    call("shrink","replace_in_file",json!({"path":"note.txt","old_str":"original","new_str":"x"}))
                ]}))
            } else {
                Ok(json!({"role":"assistant","content":"done"}))
            }
        })).unwrap();
        assert_eq!(prompts, ["overwrite", "shrink"]);
        assert_eq!(risks, ["overwrite", "overwrite"]);
        assert_eq!(fs::read_to_string(&file).unwrap(), "original");
    }
}

#[test]
fn full_access_without_folder_runs_pwd_in_home_and_keeps_file_tools_scoped() {
    let (_dir, db, mut req) = setup();
    req["workspace"] = Value::Null;
    req["settings"] = json!({"workspace":null,"policy":"host","tools":["run_bash","read_file"]});
    db.edit_chat("s", json!({"settings":req["settings"]}))
        .unwrap();
    let mut first = true;
    let mut observed = false;
    db.run(req,&AtomicBool::new(false), &mut |event,data| {
        if event == "tool.requested" {
            assert_eq!(data["workspace"], json!(std::env::home_dir()));
            assert_eq!(data["host"],true);
        }
        if event=="tool.result" {
            let result:Value = serde_json::from_str(data["text"].as_str().unwrap()).unwrap();
            assert_eq!(result["stdout"].as_str().unwrap().trim_end(),std::env::home_dir().unwrap().to_str().unwrap());
            observed = true;
        }
    }, &mut |_|panic!("pwd should run automatically"),Some(&mut |body,_| {
        assert_eq!(body["tools"].as_array().unwrap().len(),1);
        assert_eq!(body["tools"][0]["function"]["name"],"run_bash");
        if std::mem::take(&mut first) {
            Ok(json!({"role":"assistant","tool_calls":[call("a","run_bash",json!({"command":"pwd"}))]}))
        } else {
            Ok(json!({"role":"assistant","content":"done"}))
        }
    })).unwrap();
    assert!(observed);
}
