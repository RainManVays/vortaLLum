use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::tempdir;
use vortallum_agent::Store;

fn request(id: &str) -> Value {
    json!({"run_id":id,"session_id":"c","text":id,"settings":{"locale":"en"}})
}

fn tool(name: &str, args: Value) -> Value {
    json!({"content":"","tool_calls":[{
        "id":"call","type":"function",
        "function":{"name":name,"arguments":args.to_string()}
    }]})
}

#[test]
fn bounded_candidates_keep_recent_whole_turns_and_report_total_omissions() {
    let dir = tempdir().unwrap();
    let db = Store::open(&dir.path().join("store.sqlite")).unwrap();
    db.create_chat("c", "Context").unwrap();
    let cancel = AtomicBool::new(false);
    // Deduplicated blob in SQLite. Expanding every historical copy would
    // materialize 26 MiB for each inference and >32 MiB for Markdown export.
    for i in 0..26 {
        let files = db
            .stage_attachments(
                "c",
                vec![(
                    "notes.txt".into(),
                    "text/plain".into(),
                    vec![b'a'; 1024 * 1024],
                )],
            )
            .unwrap();
        let mut req = request(&format!("old-{i}"));
        req["attachment_ids"] = json!([files[0]["id"]]);
        db.run(req, &cancel, &mut |_, _| {}, &mut |_| unreachable!(), None)
            .unwrap();
    }
    let markdown = db.export_chat("c", "markdown").unwrap();
    assert_eq!(markdown.matches("Attachment: notes.txt").count(), 26);
    assert!(markdown.len() < 10000);
    assert_eq!(
        db.export_chat("c", "json").unwrap_err(),
        "history_too_large"
    );

    let mut req = request("latest");
    req["agent"] = json!(true);
    req["settings"]["tools"] = json!(["todowrite"]);
    let mut round = 0;
    let mut samples = vec![];
    db.run(
        req,
        &cancel,
        &mut |kind, data| {
            if kind == "usage.updated" {
                samples.push(data);
            }
        },
        &mut |_| unreachable!(),
        Some(&mut |body, emit| {
            let msgs = body["messages"].as_array().unwrap();
            assert_eq!(msgs[0]["role"], "system");
            let msgs = &msgs[1..];
            assert_eq!(msgs.len(), 15 + 2 * round);
            for (i, pair) in msgs[..14].as_chunks::<2>().0.iter().enumerate() {
                assert_eq!(pair[0]["role"], "user");
                assert!(pair[0]["content"]
                    .as_str()
                    .unwrap()
                    .starts_with(&format!("old-{}\n", i + 19)));
                assert_eq!(pair[1]["role"], "assistant");
            }
            assert_eq!(msgs[14]["content"], "latest");
            if round == 1 {
                assert_eq!(msgs[15]["tool_calls"][0]["id"], "call");
                assert_eq!(msgs[16]["tool_call_id"], "call");
            }
            let usage = json!({"prompt_tokens":15,"budget":{"omitted":round+2}});
            emit("usage.updated", usage.clone());
            emit("usage.updated", usage);
            round += 1;
            if round == 1 {
                Ok(tool(
                    "todowrite",
                    json!({"todos":[{"status":"completed","content":"done"}]}),
                ))
            } else {
                Ok(json!({"content":"ok"}))
            }
        }),
    )
    .unwrap();
    assert_eq!(samples.len(), 4);
    let chat = db.read_chat("c").unwrap();
    let answer = chat["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(answer["usage"]["calls"][0]["budget"]["omitted"], 21);
    assert_eq!(answer["usage"]["calls"][1]["budget"]["omitted"], 22);
    assert_eq!(chat["messages"][0]["content"], "old-0");
    assert_eq!(chat["messages"][0]["attachments"][0]["bytes"], 1024 * 1024);

    let err = db
        .run(
            request("context-full"),
            &cancel,
            &mut |_, _| unreachable!(),
            &mut |_| unreachable!(),
            Some(&mut |body, _| {
                let msgs = body["messages"].as_array().unwrap();
                assert_eq!(msgs.last().unwrap()["content"], "context-full");
                Err("context_full: 9100 + 500 > 8192".into())
            }),
        )
        .unwrap_err();
    assert!(err.starts_with("context_full"));
    let chat = db.read_chat("c").unwrap();
    assert_eq!(chat["draft"], "context-full");
    let last = chat["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["run_status"], "failed");
    assert_eq!(last["tool_diagnostics"]["sent"], false);
    assert!(last.get("usage").is_none());
}

#[test]
fn cancelled_after_approval_never_reaches_disk_or_reports_unknown() {
    let dir = tempdir().unwrap();
    let db = Store::open(&dir.path().join("store.sqlite")).unwrap();
    db.create_chat("c", "Cancel").unwrap();
    let cancel = AtomicBool::new(false);
    let mut req = request("approve");
    req["agent"] = true.into();
    req["workspace"] = json!(dir.path());
    let mut results = vec![];
    let err = db
        .run(
            req,
            &cancel,
            &mut |event, data| {
                if event == "tool.decided" {
                    cancel.store(true, Ordering::Release);
                }
                if event == "tool.result" {
                    results.push(data);
                }
            },
            &mut |_| true,
            Some(&mut |_, _| {
                Ok(tool(
                    "write_file",
                    json!({"path":"new.txt","content":"new"}),
                ))
            }),
        )
        .unwrap_err();
    assert_eq!(err, "cancelled");
    assert!(!dir.path().join("new.txt").exists());
    assert_eq!(results[0]["status"], "cancelled");
    let chat = db.read_chat("c").unwrap();
    assert_eq!(chat["messages"][2]["status"], "cancelled");
    assert_eq!(chat["messages"][2]["run_status"], "cancelled");
    assert_eq!(chat["draft"], "approve");
}

#[test]
fn private_database_rejects_aliases_and_tightens_legacy_history_before_migration() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("history.sqlite");
    let alias = dir.path().join("alias");
    let db = Store::open(&path).unwrap();
    db.create_chat("c", "old data").unwrap();
    drop(db);
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    symlink(&path, &alias).unwrap();
    assert!(Store::open(&alias).is_err());
    fs::remove_file(&alias).unwrap();
    fs::hard_link(&path, &alias).unwrap();
    assert!(Store::open(&alias).is_err());
    fs::remove_file(&alias).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP TABLE message_attachments; DROP TABLE draft_attachments; DROP TABLE attachments;
         DROP TABLE profiles; PRAGMA user_version=1;",
        )
        .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let migrated = Store::open(&path).unwrap();
    assert_eq!(migrated.read_chat("c").unwrap()["title"], "old data");
    for file in [
        path.clone(),
        path.with_extension("before-profiles.sqlite"),
        path.with_extension("before-attachments.sqlite"),
    ] {
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    let unrelated = dir.path().join("unrelated");
    fs::write(&unrelated, b"This is not a database").unwrap();
    fs::set_permissions(&unrelated, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Store::open(&unrelated).is_err());
    assert_eq!(
        unrelated.metadata().unwrap().permissions().mode() & 0o777,
        0o644
    );
}

fn current_resources() -> (u64, usize) {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let rss = status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (rss, fs::read_dir("/proc/self/fd").unwrap().count())
}

fn cycle(root: &Path) {
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("history.sqlite");
    let db = Store::open(&path).unwrap();
    db.create_chat("c", "Cycle").unwrap();
    fs::write(dir.path().join("file.txt"), "x".repeat(16384)).unwrap();
    for i in 0..4 {
        let mut req = request(&format!("r-{i}"));
        req["agent"] = true.into();
        req["workspace"] = json!(dir.path());
        req["settings"]["policy"] = json!("read");
        let cancel = AtomicBool::new(false);
        let mut pass = 0;
        let result = db.run(
            req,
            &cancel,
            &mut |event, _| {
                if i == 3 && event == "tool.decided" {
                    cancel.store(true, Ordering::Release);
                }
            },
            &mut |_| unreachable!(),
            Some(&mut |_, emit| {
                emit("request.sent", json!({}));
                pass += 1;
                if pass == 1 {
                    Ok(tool("read_file", json!({"path":"file.txt"})))
                } else {
                    Ok(json!({"content":"done"}))
                }
            }),
        );
        if i == 3 {
            assert_eq!(result.unwrap_err(), "cancelled");
        } else {
            result.unwrap();
        }
    }
    let export = db.export_chat("c", "json").unwrap();
    assert!(db
        .export_chat("c", "markdown")
        .unwrap()
        .contains("file.txt"));
    assert_eq!(
        db.import_history(&export, &json!({}), false).unwrap()["duplicates"],
        1
    );
    drop(db);
    let db = Store::open(&path).unwrap();
    assert_eq!(db.list_chats("Cycle").unwrap()[0]["id"], "c");
    assert_eq!(
        db.read_chat("c").unwrap()["messages"]
            .as_array()
            .unwrap()
            .len(),
        15
    );
}

#[test]
#[ignore = "Linux isolated process, run this test alone for stable RSS and descriptor counts"]
fn repeated_cycles_plateau() {
    let dir = tempdir().unwrap();
    let mut samples = Vec::new();
    for i in 1..=144 {
        cycle(dir.path());
        if i % 24 == 0 {
            let (rss, fd) = current_resources();
            eprintln!(
                "cycles={i} turns={} VmRSS={rss} KiB descriptors={fd}",
                i * 4
            );
            samples.push((rss, fd));
        }
    }
    let (warm_rss, warm_fd) = samples[0];
    assert!(samples
        .iter()
        .all(|(rss, fd)| *fd == warm_fd && *rss <= warm_rss + 8192));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
#[ignore = "Linux with bubblewrap, run alone to measure one persistent connection and child cleanup"]
fn persistent_store_and_commands_plateau() {
    let dir = tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    fs::create_dir(&workspace).unwrap();
    let (_, closed_fd) = current_resources();
    let db = Store::open(&dir.path().join("history.sqlite")).unwrap();
    db.create_chat("c", "Long chat").unwrap();
    let cancel = AtomicBool::new(false);
    let mut samples = vec![];
    let mut approvals = 0;
    for i in 1..=192 {
        let mut req = request(&format!("turn-{i}"));
        req["agent"] = true.into();
        req["workspace"] = json!(workspace);
        req["settings"]["tools"] = json!(["run_bash"]);
        let mut round = 0;
        db.run(
            req,
            &cancel,
            &mut |_, _| {},
            &mut |_| {
                approvals += 1;
                true
            },
            Some(&mut |body, _| {
                round += 1;
                if round == 1 && i % 4 == 0 {
                    return Ok(tool("run_bash", json!({"command":"printf 'ok'"})));
                }
                if round == 2 {
                    let result = body["messages"].as_array().unwrap().last().unwrap();
                    assert_eq!(result["role"], "tool");
                    let report: Value = serde_json::from_str(result["content"].as_str().unwrap())
                        .unwrap_or_else(|_| panic!("Unexpected tool result: {result}"));
                    assert_eq!(report["stdout"], "ok");
                    assert_eq!(report["exit_code"], 0);
                }
                Ok(json!({"content":"answer"}))
            }),
        )
        .unwrap();
        assert_eq!(round, if i % 4 == 0 { 2 } else { 1 });
        if i % 32 == 0 {
            let (rss, fd) = current_resources();
            eprintln!("turns={i} commands={approvals} VmRSS={rss} KiB descriptors={fd}");
            samples.push((rss, fd));
        }
    }
    assert_eq!(approvals, 48);
    let (warm_rss, warm_fd) = samples[0];
    assert!(samples
        .iter()
        .all(|(rss, fd)| *fd == warm_fd && *rss <= warm_rss + 8192));
    assert_eq!(
        db.read_chat("c").unwrap()["messages"]
            .as_array()
            .unwrap()
            .len(),
        480
    );
    drop(db);
    let (rss, fd) = current_resources();
    eprintln!("after read and close VmRSS={rss} KiB descriptors={fd}");
    assert_eq!(fd, closed_fd);
    assert_eq!(fs::read_dir(workspace).unwrap().count(), 0);
}
