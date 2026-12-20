//! Model-free Linux process and HTTP regression. The Python fixture only
//! exchanges protocol messages on loopback. Run in an isolated network/PID
//! namespace when available, especially on a machine also running the app.
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use vortallum_engine::Engine;

// Keep process-wide FD/thread accounting isolated across lifecycle checks.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

const STUB: &str = r#"#!/usr/bin/python3 -I
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json, os, pathlib, signal, subprocess, sys, time
args = sys.argv
if "--version" in args:
    print("0.57.1")
    sys.exit(0)
def get(flag): return args[args.index(flag)+1]
native = "--model" in args
root = pathlib.Path(__file__).parent
scenario=(root/"scenario").read_text() if (root/"scenario").exists() else ""
key = pathlib.Path(get("--api-key-file")).read_text()
assert get("--host")=="127.0.0.1" and len(key)==64
if not native:
    assert "--models-only" in args and "--no-auto" in args and "--autoload" not in args
    assert "-m" not in args and int(get("--parent-pid"))==os.getppid()
    assert get("--data-dir")==os.getcwd() and pathlib.Path(get("--scan-dir")).is_dir()
    assert not list(pathlib.Path.cwd().glob("*.json"))
    (root/"runtime").write_text(os.getcwd())
pending = ["planning","loading"] if scenario=="stages" else []
unavailable=scenario=="stages"
cfg = {}
ready = False
# Simulate a planner subprocess that doesn't follow its parent's termination.
helper = subprocess.Popen([sys.executable, "-I", "-c",
    "import time, signal; signal.signal(signal.SIGTERM,signal.SIG_IGN); time.sleep(120)"])
(root/"helper").write_text(str(helper.pid))
class API(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *args): pass
    def reply(self, body, status=200):
        raw=json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)
    def do_GET(self):
        global ready,cfg,unavailable
        if self.headers.get("Authorization")!="Bearer "+key:
            if unavailable:
                unavailable=False
                return self.reply({},503)
            return self.reply({},401)
        body=json.loads(self.rfile.read(int(self.headers["Content-Length"])) or b"{}")
        if self.path=="/props":
            return self.reply({"model_alias":get("--alias"),"model_path":get("--model"),"build_info":"b13017 "+key,
                "default_generation_settings":{"n_ctx":int(get("--ctx-size"))}})
        if self.path=="/api/params":
            return self.reply([{"key":k} for k in ("model","threads","ctx-size","gpu-layers","moe-stream")])
        if self.path=="/api/info":
            if ready and pending:
                return self.reply({"state":pending.pop(0)})
            return self.reply({"state":"ready","model":{"path":"other" if scenario=="wrong" else cfg["values"]["model"],
                "streaming":scenario=="stages","n_ctx":cfg["values"]["ctx-size"]}} if ready else {"state":"empty"})
        if self.path=="/api/config":
            if self.command=="PUT":
                cfg=dict(body,valid=True)
                if scenario=="rejected":
                    cfg["rejected"]={"threads":"simulated refusal "+key}
                if scenario=="mismatch":
                    cfg["values"]["threads"]=99
            return self.reply(cfg)
        if self.path=="/api/session/load":
            if scenario in ("rejected","mismatch"):
                (root/"unexpected-load").touch()
            if scenario=="stopped":
                return self.reply({"code":"stopped","error":"load stopped"},400)
            ready=True
            return self.reply({},202)
        if self.path=="/api/cancel":return self.reply({})
        if self.path=="/apply-template":return self.reply({"prompt":body["messages"][-1]["content"]})
        if self.path=="/tokenize":return self.reply({"tokens":[1,2,3]})
        assert self.path=="/v1/chat/completions"
        text=body["messages"][-1]["content"]
        if text=="context":return self.reply({"code":"context_full","error":"Bearer "+key},400)
        if text=="hang":time.sleep(60)
        if text=="broken":
            self.send_response(200)
            self.send_header("Content-Type","application/json")
            self.send_header("Content-Length","500")
            self.end_headers()
            self.wfile.write(b'{"choices":[{"message":{"content":"false success"},"finish_reason":"stop"}]}')
            return
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.send_header("Transfer-Encoding","chunked")
        self.end_headers()
        events = [b'{"choices":[{"delta":{"content":"OK"},"finish_reason":"stop"}]}',b'[DONE]']
        if text in ("compare", "cut"):
            assert body["messages"]==[{"role":"system","content":"instruction"},{"role":"user","content":text}]
            assert "tools" not in body and "tool_choice" not in body and body["seed"]==42
            events.insert(0,b'{"choices":[{"delta":{"reasoning_content":"think"}}]}')
            if text=="cut":
                events.pop()
            else:
                events.insert(2,b'{"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}')
        for event in events:
            data=b"data: "+event+b"\n\n"
            self.wfile.write(b"%x\r\n" % len(data)+data+b"\r\n")
        self.wfile.write(b"0\r\n\r\n")
    do_POST = do_PUT = do_GET

server=ThreadingHTTPServer(("127.0.0.1",int(get("--port"))),API)
if not native:
    tmp=pathlib.Path("port.tmp")
    tmp.write_text(str(server.server_port))
    tmp.replace(get("--port-file"))
server.serve_forever()
"#;

fn rss() -> u64 {
    fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|s| s.strip_prefix("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn count(name: &str) -> usize {
    fs::read_dir(format!("/proc/self/{name}")).unwrap().count()
}

fn assert_idle(initial: (usize, usize)) {
    assert_eq!(count("fd"), initial.0);
    // A just-joined task can remain visible in /proc briefly during exit.
    let deadline = Instant::now() + Duration::from_millis(250);
    while count("task") != initial.1 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(count("task"), initial.1);
}

fn check_stopped(root: &Path, pid: u64) {
    let helper = fs::read_to_string(root.join("helper"))
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    for id in [pid, helper] {
        while let Ok(stat) = fs::read_to_string(format!("/proc/{id}/stat")) {
            if stat.contains(") Z ") && id == helper {
                break;
            }
            assert!(Instant::now() < deadline, "process {id} still running");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn body(text: &str) -> Value {
    json!({"messages":[{"role":"user","content":text}]})
}

#[test]
#[ignore = "uses loopback sockets and python3, no models"]
fn repeated_load_stream_cancel_and_stop() {
    let _guard = SERIAL.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let server = root.join("synthetic-server");
    fs::write(&server, STUB).unwrap();
    fs::set_permissions(&server, fs::Permissions::from_mode(0o700)).unwrap();
    let model = root.join("empty");
    fs::write(&model, []).unwrap();
    let mut engine = Engine::new();
    let initial = (count("fd"), count("task"));
    let cycles = std::env::var("VORTALLUM_TEST_CYCLES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(16)
        .clamp(8, 256);
    let mut samples = Vec::with_capacity(cycles);
    for cycle in 0..cycles {
        let kind = if cycle % 2 == 0 { "native" } else { "bigmoe" };
        let cancel = AtomicBool::new(false);
        let mut profile = json!({"engine":kind,"mode":"cpu","server":server,"model":model,
            "threads":1,"context":1024,"preset":"fixture","max_tokens":20});
        engine.load(&profile, &cancel, &mut |_, _| {}).unwrap();
        let pid = engine.status()["pid"].as_u64().unwrap();
        profile["temperature"] = json!(0.1);
        engine.load(&profile, &cancel, &mut |_, _| {}).unwrap();
        assert_eq!(engine.status()["pid"], pid);
        // T18: a diagnostic response reflecting the per-launch credential.
        if kind == "native" {
            assert!(engine.status()["version"].is_null());
        }
        assert_eq!(
            engine
                .generate(body("context"), &cancel, &mut |_, _| {})
                .unwrap_err(),
            "context_full: HTTP 400"
        );
        assert_eq!(engine.status()["state"], "ready");
        let answer = engine
            .generate(body("hello"), &cancel, &mut |_, _| {})
            .unwrap();
        assert_eq!(answer["content"], "OK");
        match cycle / 2 % 4 {
            0 => engine.stop(),
            1 => {
                let before = Instant::now();
                let err = engine
                    .generate(body("hang"), &cancel, &mut |k, _| {
                        if k == "request.sent" {
                            cancel.store(true, Ordering::Release)
                        }
                    })
                    .unwrap_err();
                assert_eq!(err, "cancelled");
                assert!(before.elapsed() < Duration::from_secs(4));
            }
            2 => {
                assert!(engine
                    .generate(body("broken"), &cancel, &mut |_, _| {})
                    .is_err());
                assert_eq!(engine.status()["state"], "error");
            }
            _ => {
                let helper = fs::read_to_string(root.join("helper")).unwrap();
                profile["context"] = json!(2048);
                engine.load(&profile, &cancel, &mut |_, _| {}).unwrap();
                assert_eq!(engine.status()["n_ctx"], 2048);
                let next = engine.status()["pid"].as_u64().unwrap();
                assert_ne!(next, pid);
                engine.stop();
                check_stopped(root, next);
                fs::write(root.join("helper"), helper).unwrap();
            }
        }
        engine.stop();
        check_stopped(root, pid);
        assert_idle(initial);
        let current = rss();
        samples.push(current);
        if cycle == 0 || (cycle + 1) % 16 == 0 || cycle + 1 == cycles {
            eprintln!(
                "cycles={} RSS KiB={current} fd={} tasks={}",
                cycle + 1,
                initial.0,
                initial.1
            );
            #[cfg(target_env = "gnu")]
            eprintln!("glibc allocated bytes={}", unsafe {
                libc::mallinfo2().uordblks
            });
        }
    }
    eprintln!("peak sampled RSS KiB={}", samples.iter().max().unwrap());
    check_bigmoe_recovery(root, &model);
    assert_idle(initial);
}

fn check_bigmoe_recovery(root: &Path, model: &Path) {
    let cancel = AtomicBool::new(false);
    let mut engine = Engine::new();
    let folder = root.join("custom installation");
    fs::create_dir(&folder).unwrap();
    let server = folder.join("bmoe-server");
    fs::write(&server, STUB).unwrap();
    fs::set_permissions(&server, fs::Permissions::from_mode(0o700)).unwrap();
    let probed = vortallum_engine::probe_server("bigmoe", &server, &[]).unwrap();
    assert_eq!(probed["cpu"], true);
    assert_eq!(probed["auto"], false);
    assert_eq!(probed["version"], "0.57.1");
    let profile = json!({"engine":"bigmoe","mode":"cpu","server":server,"model":model,
        "threads":2,"context":1024,"preset":"fixture","max_tokens":20,"moe_stream":true});
    for (scenario, expected) in [
        ("rejected", "invalid_config"),
        ("mismatch", "invalid_config"),
        ("wrong", "wrong_model"),
        ("declined", "streaming_declined"),
        ("stopped", "cancelled"),
        ("stages", ""),
    ] {
        fs::write(folder.join("scenario"), scenario).unwrap();
        let mut states = Vec::new();
        let result = engine.load(&profile, &cancel, &mut |event, data| {
            if event == "model.state" {
                states.push(data["state"].clone())
            }
        });
        if expected.is_empty() {
            result.unwrap();
            assert_eq!(states, ["loading", "planning", "loading", "ready"]);
            assert_eq!(engine.status()["streaming"], true);
            engine.stop();
        } else {
            let err = result.unwrap_err();
            assert!(err.starts_with(expected));
            if scenario == "rejected" {
                assert_eq!(err, "invalid_config: rejected threads");
            }
            assert!(states.iter().all(|v| v != "ready"));
            assert_eq!(
                engine.status()["state"],
                if scenario == "stopped" {
                    "empty"
                } else {
                    "error"
                }
            );
        }
        let private = fs::read_to_string(folder.join("runtime")).unwrap();
        assert!(
            !Path::new(&private).exists(),
            "transient config was retained"
        );
        assert!(!folder.join("unexpected-load").exists());
    }
}

#[test]
#[ignore = "uses loopback sockets and python3, no models"]
fn comparison_attempts() {
    let _guard = SERIAL.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let server = dir.path().join("synthetic-server");
    fs::write(&server, STUB).unwrap();
    fs::set_permissions(&server, fs::Permissions::from_mode(0o700)).unwrap();
    let model = dir.path().join("empty");
    fs::write(&model, []).unwrap();
    let initial = (count("fd"), count("task"));
    let input = |text| {
        json!({"messages":[
            {"role":"system","content":"instruction"},{"role":"user","content":text}
        ]})
    };
    for kind in ["native", "bigmoe"] {
        let mut engine = Engine::new();
        engine.set_trace(Some(Box::new(|_, _| panic!("stand data in chat trace"))));
        let cancel = AtomicBool::new(false);
        let mut profile = json!({"engine":kind,"mode":"cpu","server":server,"model":model,
            "threads":1,"context":1024,"preset":"fixture","max_tokens":20,"seed":42});
        let mut latest = Value::Null;
        let result = engine
            .compare(&profile, input("compare"), &cancel, &mut |event, data| {
                if event == "usage.updated" {
                    latest = data;
                }
            })
            .unwrap();
        assert_eq!(result["text"], "OK");
        assert_eq!(result["reasoning"], "think");
        assert_eq!(result["usage"], latest);
        assert_eq!(latest["reused"], false);
        assert_eq!(latest["n_ctx"], 1024);
        assert_eq!(latest["prompt_tokens"], 3);
        assert_eq!(latest["completion_tokens"], 2);
        assert_eq!(latest["budget"]["omitted"], 0);
        assert!(latest["peak_rss_mib"].as_u64().unwrap() > 0);
        for unknown in [
            "peak_vram_mib",
            "peak_charged_mib",
            "cache_n",
            "predicted_per_second",
        ] {
            assert!(latest[unknown].is_null());
        }
        let ttft = latest["ttft_ms"].as_f64().unwrap();
        let visible = latest["first_text_ms"].as_f64().unwrap();
        let total = latest["total_ms"].as_f64().unwrap();
        assert!(ttft <= visible && visible + latest["load_ms"].as_f64().unwrap() <= total);
        profile["temperature"] = json!(0.1);
        let warm = engine
            .compare(&profile, input("short"), &cancel, &mut |_, _| {})
            .unwrap();
        assert_eq!(warm["usage"]["pid"], latest["pid"]);
        assert_eq!(warm["usage"]["reused"], true);
        assert_eq!(warm["usage"]["reload_reasons"], json!([]));
        assert!(warm["usage"]["completion_tokens"].is_null());
        profile["context"] = json!(2048);
        let cold = engine
            .compare(&profile, input("compare"), &cancel, &mut |_, _| {})
            .unwrap();
        assert_ne!(cold["usage"]["pid"], latest["pid"]);
        assert_eq!(cold["usage"]["reload_reasons"], json!(["context"]));
        assert_eq!(cold["usage"]["reused"], false);
        assert_eq!(
            engine
                .compare(&profile, input("cut"), &cancel, &mut |_, _| {})
                .unwrap_err(),
            "malformed_stream"
        );
        assert_eq!(engine.status()["state"], "error");
        for boundary in ["model.state", "request.sent", "message.delta"] {
            cancel.store(false, Ordering::Release);
            let error = engine
                .compare(&profile, input("compare"), &cancel, &mut |event, _| {
                    if event == boundary {
                        cancel.store(true, Ordering::Release);
                    }
                })
                .unwrap_err();
            assert_eq!(error, "cancelled");
            assert_eq!(engine.status()["state"], "empty");
            assert_idle(initial);
        }
        cancel.store(false, Ordering::Release);
        engine
            .compare(&profile, input("compare"), &cancel, &mut |_, _| {})
            .unwrap();
        engine.stop();
        assert_idle(initial);
    }
}
