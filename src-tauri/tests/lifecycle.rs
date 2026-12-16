//! Run each ignored test separately with --test-threads=1. These counters
//! measure the whole test process. No inherited profile or GPU mode is used.
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    sync::{mpsc, Arc},
    time::Duration,
};
use vortallum::service::Service;

fn api(app: &Arc<Service>, op: &str, data: Value) -> Value {
    app.api(op, data, Arc::new(|_| {})).unwrap()
}

fn sample(label: &str) -> (usize, usize, usize) {
    let mem = fs::read_to_string("/proc/self/smaps_rollup").unwrap();
    let kb = |key: &str| {
        mem.lines()
            .find(|line| line.starts_with(key))
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    let count = |p| fs::read_dir(p).unwrap().count();
    let fd = count("/proc/self/fd");
    let threads = count("/proc/self/task");
    eprintln!(
        "{label} rss_kib={} pss_kib={} fd={fd} threads={threads}",
        kb("Rss:"),
        kb("Pss:")
    );
    (kb("Pss:"), fd, threads)
}

fn check_after_warmup(samples: &[(usize, usize, usize)]) {
    // Tolerate allocator arenas and short-lived worker teardown. A leaked fd
    // or thread per turn will still exceed the allowed spread.
    let first = samples[0];
    let last = samples.last().unwrap();
    assert!(
        last.0 <= first.0 + 16 * 1024,
        "client PSS grew by >16 MiB: {samples:?}"
    );
    assert!(
        last.1 <= first.1 + 2 && last.2 <= first.2 + 1,
        "descriptor or thread growth: {samples:?}"
    );
}

#[test]
#[ignore = "Repeated real CPU inference, switching, unload and cancellation on Qwen2.5 1.5B Q8"]
fn cpu_lifecycle() {
    let profile = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let app = Service::open(root.into(), profile.path().into()).unwrap();
    let initial = api(&app, "bootstrap", json!({}));
    let id = &initial["chat"]["id"];
    let mut cfg = initial["defaults"].clone();
    cfg["preset"] = json!("qwen2.5-1.5b-instruct-q8");
    cfg["threads"] = json!(std::thread::available_parallelism().unwrap().get().min(6));
    cfg["threads_auto"] = false.into();
    cfg["temperature"] = json!(0.0);
    cfg["context"] = 2048.into();
    cfg["mode"] = "cpu".into();
    let mut samples = Vec::new();
    let rounds = std::env::var("VORTALLUM_SOAK_ROUNDS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(12)
        .clamp(6, 100);
    let mut last_pid = None;
    for i in 0..rounds {
        let engine = if i % 2 == 0 { "native" } else { "bigmoe" };
        cfg["engine"] = json!(engine);
        // Keep a live server across alternating engine changes, then cancel
        // during generation and exercise the explicit unload path.
        for cancel in [false, true] {
            if cancel && i % 4 < 2 {
                continue;
            }
            let (tx, rx) = mpsc::channel();
            let prompt = if cancel {
                "List all integers from one to one hundred, one per line."
            } else {
                "2+2? Reply with just the digit."
            };
            let run = format!("cycle-{i}-{cancel}");
            cfg["max_tokens"] = json!(if cancel { 128 } else { 12 });
            app.api(
                "send_message",
                json!({"id":id,"run_id":run,"settings":cfg,"text":prompt}),
                Arc::new(move |e| {
                    let _ = tx.send(e);
                }),
            )
            .unwrap();
            let mut answer = String::new();
            let mut stopped = false;
            loop {
                let event = rx.recv_timeout(Duration::from_secs(120)).unwrap();
                let data = &event["payload"];
                match event["kind"].as_str().unwrap() {
                    "message.delta" => {
                        answer.push_str(data["text"].as_str().unwrap());
                        if cancel && !stopped {
                            api(&app, "cancel_run", json!({"run_id":run}));
                            stopped = true;
                        }
                    }
                    "run.finished" => {
                        assert_eq!(
                            data["status"],
                            if cancel { "cancelled" } else { "completed" },
                            "{data}"
                        );
                        assert!(
                            if cancel {
                                stopped
                            } else {
                                answer.contains('4')
                            },
                            "{engine}: {answer}"
                        );
                        break;
                    }
                    _ => {}
                }
            }
            if !cancel {
                let status = api(&app, "status", json!({}));
                assert_eq!(status["mode"], "cpu");
                assert_eq!(status["engine"], engine);
                if let Some(pid) = last_pid {
                    assert!(
                        !Path::new(&format!("/proc/{pid}")).exists(),
                        "previous server is still running"
                    );
                }
                last_pid = status["pid"].as_u64();
                assert!(last_pid.is_some());
            }
        }
        if i % 4 == 3 {
            api(&app, "unload_model", json!({}));
            assert_eq!(api(&app, "status", json!({}))["state"], "empty");
            assert!(!Path::new(&format!("/proc/{}", last_pid.unwrap())).exists());
        }
        std::thread::sleep(Duration::from_millis(100));
        let m = sample(&format!("round={} engine={engine}", i + 1));
        if i % 2 == 1 {
            samples.push(m);
        }
    }
    app.reset(true);
    check_after_warmup(&samples);
}

#[test]
#[ignore = "Repeated profile, chat, history and file preview operations without a model"]
fn service_soak() {
    let profile = tempfile::tempdir().unwrap();
    let project = tempfile::Builder::new()
        .prefix("project-")
        .tempdir()
        .unwrap();
    let path = project.path().join("readme.txt");
    fs::write(&path, "abc🙂\n".repeat(9000)).unwrap();
    let app = Service::open(project.path().into(), profile.path().into()).unwrap();
    let initial = api(&app, "bootstrap", json!({}));
    let mut settings = initial["defaults"].clone();
    settings["engine"] = "demo".into();
    let chats = (0..12)
        .map(|_| api(&app, "create_chat", json!({"settings":settings}))["id"].clone())
        .collect::<Vec<_>>();
    let mut samples = vec![];
    for i in 1..=600 {
        let id = &chats[i % chats.len()];
        let preview = api(&app, "preview_attachments", json!({"paths":[path]}));
        let staged = api(
            &app,
            "stage_attachment",
            json!({"id":id,"files":preview["files"]}),
        );
        api(
            &app,
            "edit_chat",
            json!({"id":id,"patch":{"draft":format!("draft {i}")}}),
        );
        api(&app, "read_chat", json!({"id":id}));
        api(
            &app,
            "remove_attachment",
            json!({"id":id,"attachment_id":staged[0]["id"]}),
        );
        api(&app, "list_chats", json!({"query":"draft"}));
        api(&app, "bootstrap", json!({}));
        if i % 100 == 0 {
            samples.push(sample(&format!("cycles={i}")));
        }
    }
    check_after_warmup(&samples);
}
