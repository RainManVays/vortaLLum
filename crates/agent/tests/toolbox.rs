use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use vortallum_agent::{tool_diagnostics, validate_tool_catalog, validate_tool_names, Store};

fn profile() -> Value {
    json!({
        "common":{"tools":["custom_cpu"]},
        "overrides":{},
        "tools_catalog":[{"name":"custom_cpu","runner":"run_bash","description":"Count processors","code":"nproc # PRIVATE"}]
    })
}

fn request() -> Value {
    json!({"agent":true,"session_id":"chat","run_id":"turn","text":"nproc","workspace":null,
        "settings":{"engine":"native","policy":"read","system":"System text"},"skill_instructions":"Local skills"})
}

fn chat() -> Store {
    let store = Store::open(":memory:".as_ref()).unwrap();
    store.create_chat("chat", "test").unwrap();
    store
}

#[test]
fn validate_catalog_before_use_in_common_or_preset_selection() {
    let p = profile();
    validate_tool_catalog(&p).unwrap();
    assert!(validate_tool_names(&json!({"tools":["run_python","run_python"]})).is_err());
    let mut bad = p.clone();
    bad["overrides"]["other"] = json!({"tools":["custom_deleted"]});
    assert!(validate_tool_catalog(&bad).is_err());
    for (field, invalid) in [
        ("runner", json!("run_command")),
        ("code", json!("\u{202e}nproc")),
        ("code", json!("")),
        ("name", json!("run_bash")),
        ("name", json!("custom_1bad")),
        ("name", json!("custom_Host")),
        ("description", json!("x".repeat(513))),
        ("code", json!("x".repeat(16385))),
        ("extra", json!(true)),
    ] {
        let mut bad = p.clone();
        bad["tools_catalog"][0][field] = invalid;
        assert!(validate_tool_catalog(&bad).is_err(), "{field}");
    }
    for n in [2, 33] {
        let mut bad = p.clone();
        bad["tools_catalog"] = json!(vec![p["tools_catalog"][0].clone(); n]);
        assert!(validate_tool_catalog(&bad).is_err());
    }
}

#[test]
fn no_folder_matches_the_two_actual_schemas_and_marks_sent() {
    let s = chat();
    let mut req = request();
    req["tools_catalog"] = profile()["tools_catalog"].clone();
    let preview = tool_diagnostics(&req, false).unwrap();
    let rows = preview["tools"].as_array().unwrap();
    let bash = rows.iter().find(|r| r["name"] == "run_bash").unwrap();
    assert_eq!(bash["selected"], false);
    assert!(bash["reasons"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace_required")));
    let actual = rows
        .iter()
        .filter(|r| r["available"] == true)
        .map(|r| r["schema"].clone())
        .collect::<Vec<_>>();
    assert_eq!(actual.len(), 2);
    assert_eq!(actual[0]["function"]["name"], "todowrite");
    assert_eq!(actual[1]["function"]["name"], "ask_user_question");
    let mut snapshots = vec![];
    s.run(
        req,
        &AtomicBool::new(false),
        &mut |kind, data| {
            assert_eq!(kind, "tools.selected");
            snapshots.push(data);
        },
        &mut |_| unreachable!(),
        Some(&mut |body, emit| {
            assert_eq!(body["tools"], json!(actual));
            let system = body["messages"][0]["content"].as_str().unwrap();
            assert!(system.starts_with("System text\n\nLocal skills\n\n"));
            assert!(system.contains("Images stay in drafts"));
            assert!(!body.to_string().contains("PRIVATE"));
            assert!(!body.to_string().contains("tool_diagnostics"));
            emit("request.sent", json!({}));
            Ok(json!({"content":"no calls"}))
        }),
    )
    .unwrap();
    assert_eq!(snapshots.len(), 1);
    let history = s.read_chat("chat").unwrap();
    assert_eq!(history["messages"][0]["tool_diagnostics"], snapshots[0]);
    assert_eq!(snapshots[0]["sent"], true);
    assert_eq!(snapshots[0]["agent"], true);
    assert_eq!(snapshots[0]["demo"], false);
    assert_eq!(history["messages"].as_array().unwrap().len(), 2);
}

#[test]
fn failed_before_server_request_retains_unsent_diagnostics() {
    let s = chat();
    let mut req = request();
    req["agent"] = json!(false);
    s.run(
        req,
        &AtomicBool::new(false),
        &mut |_, _| unreachable!(),
        &mut |_| unreachable!(),
        Some(&mut |body, _| {
            assert!(body.get("tools").is_none());
            Err("no_model".into())
        }),
    )
    .unwrap_err();
    let user = &s.read_chat("chat").unwrap()["messages"][0];
    assert_eq!(user["tool_diagnostics"]["sent"], false);
    assert_eq!(user["tool_diagnostics"]["agent"], false);
    assert_eq!(
        user["tool_diagnostics"]["tools"][0]["reasons"][0],
        "agent_off"
    );
}

fn custom_call(args: &str) -> Value {
    json!({"tool_calls":[{"id":"call","type":"function","function":{"name":"custom_cpu","arguments":args}}]})
}

#[test]
fn fixed_code_visible_only_for_approval_and_local_history() {
    let s = chat();
    let dir = tempfile::tempdir().unwrap();
    let mut req = request();
    req["workspace"] = json!(dir.path());
    req["tools_catalog"] = profile()["tools_catalog"].clone();
    req["settings"]["tools"] = json!(["custom_cpu"]);
    let report = tool_diagnostics(&req, false).unwrap();
    let custom = report["tools"].as_array().unwrap().last().unwrap();
    assert!(!report.to_string().contains("PRIVATE"));
    if custom["available"] != true {
        assert!(custom["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "runner_unavailable" || r == "sandbox_unavailable"));
        return;
    }
    let mut bad = req.clone();
    bad["run_id"] = json!("bad");
    let err = s
        .run(
            bad,
            &AtomicBool::new(false),
            &mut |_, _| unreachable!(),
            &mut |_| unreachable!(),
            Some(&mut |_, _| Ok(custom_call(r#"{"command":"evil"}"#))),
        )
        .unwrap_err();
    assert_eq!(err, "invalid_arguments");
    let mut events = vec![];
    let mut approvals = 0;
    let mut calls = 0;
    s.run(
        req.clone(),
        &AtomicBool::new(false),
        &mut |event, data| events.push((event.to_owned(), data)),
        &mut |_| {
            approvals += 1;
            false
        },
        Some(&mut |body, emit| {
            calls += 1;
            assert_eq!(body["tools"], json!([custom["schema"]]));
            assert!(!body.to_string().contains("PRIVATE"));
            emit("request.sent", json!({}));
            if calls == 1 {
                Ok(custom_call("{}"))
            } else {
                Ok(json!({"content":"declined"}))
            }
        }),
    )
    .unwrap();
    assert_eq!(approvals, 1);
    assert_eq!(
        events.iter().filter(|(k, _)| k == "tools.selected").count(),
        1
    );
    let proposal = &events
        .iter()
        .find(|(k, _)| k == "tool.requested")
        .unwrap()
        .1;
    assert_eq!(proposal["name"], "custom_cpu");
    assert_eq!(proposal["runner"], "run_bash");
    assert_eq!(proposal["code"], "nproc # PRIVATE");
    assert_eq!(proposal["arguments"], json!({}));
    assert_ne!(proposal["auto"], true);
    let history = s.read_chat("chat").unwrap();
    let result = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "tool")
        .unwrap();
    assert_eq!(result["tool_decision"], "deny");
    assert_eq!(result["tool_status"], "denied");
    assert_eq!(result["code"], "nproc # PRIVATE");
    assert!(!s.export_chat("chat", "json").unwrap().contains("PRIVATE"));
    req["run_id"] = json!("next");
    s.run(
        req,
        &AtomicBool::new(false),
        &mut |_, _| unreachable!(),
        &mut |_| unreachable!(),
        Some(&mut |body, _| {
            assert!(!body.to_string().contains("PRIVATE"));
            assert!(!body.to_string().contains("tool_diagnostics"));
            Ok(json!({"content":"done"}))
        }),
    )
    .unwrap();
}

#[test]
#[ignore = "Live isolated bubblewrap, temporary empty workspace and fixed commands only"]
fn custom_and_nproc_in_real_sandbox() {
    let s = chat();
    let dir = tempfile::tempdir().unwrap();
    for (key, runner, code, expected) in [
        ("custom_cpu", "run_bash", "printf 'cpu-test'", "cpu-test"),
        (
            "custom_py",
            "run_python",
            "print('python-test')",
            "python-test",
        ),
        ("nproc", "run_bash", "nproc", ""),
    ] {
        let mut req = request();
        req["settings"]["engine"] = json!("demo");
        req["run_id"] = json!(key);
        req["text"] = json!(key);
        req["workspace"] = json!(dir.path());
        if key == "nproc" {
            req["settings"]["tools"] = json!(["run_bash"]);
        } else {
            req["settings"]["tools"] = json!([key]);
            req["tools_catalog"] =
                json!([{"name":key,"runner":runner,"description":"Test","code":code}]);
        }
        let mut approvals = 0;
        s.run(
            req,
            &AtomicBool::new(false),
            &mut |_, _| {},
            &mut |_| {
                approvals += 1;
                true
            },
            None,
        )
        .unwrap();
        assert_eq!(approvals, 1);
        let history = s.read_chat("chat").unwrap();
        let reply = &history["messages"].as_array().unwrap().last().unwrap()["content"];
        if key == "nproc" {
            assert!(
                reply
                    .as_str()
                    .unwrap()
                    .parse::<usize>()
                    .is_ok_and(|n| n > 0),
                "{reply}"
            );
        } else {
            assert_eq!(reply, expected);
        }
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn commands_printed_as_markdown_or_json_stay_in_the_chat() {
    for text in [
        "```sh\ngrep -m1 'model name' /proc/cpuinfo\n```",
        r#"{"name":"run_bash","arguments":{"command":"nproc"}}"#,
    ] {
        let store = chat();
        let dir = tempfile::tempdir().unwrap();
        let mut req = request();
        req["workspace"] = json!(dir.path());
        req["text"] = json!("узнай какой у меня CPU");
        req["settings"]["tools"] = json!(["run_bash"]);
        store
            .run(
                req,
                &AtomicBool::new(false),
                &mut |event, _| assert!(!matches!(event, "tool.requested" | "tool.result")),
                &mut |_| panic!("plain text must not trigger an approval"),
                Some(&mut |body, emit| {
                    let system = body["messages"][0]["content"].as_str().unwrap();
                    assert!(system.starts_with("System text\n\nLocal skills"));
                    assert!(system.contains("delivers text only"));
                    assert_eq!(
                        system.contains("run_bash"),
                        body["tools"][0]["function"]["name"] == "run_bash"
                    );
                    emit("request.sent", json!({}));
                    Ok(json!({"content":text}))
                }),
            )
            .unwrap();
        let history = store.read_chat("chat").unwrap();
        assert_eq!(history["messages"].as_array().unwrap().len(), 2);
        assert_eq!(history["messages"][1]["content"], text);
    }
}

#[test]
fn distinguishes_exhausted_reasoning_budget_from_an_empty_response() {
    for (finish, expected) in [("length", "reasoning_limit"), ("stop", "empty_reply")] {
        let s = chat();
        let err=s.run(request(),&AtomicBool::new(false),&mut |_,_|{},&mut |_|false,
            Some(&mut |_,_|Ok(json!({"finish_reason":finish, "reasoning_content":"analysis", "content":" "})))).unwrap_err();
        assert_eq!(err, expected);
    }
}
