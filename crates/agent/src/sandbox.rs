//! Commands always run inside a fresh, read-only, network-isolated Linux namespace.
use crate::{check_cancel, Result};
use serde_json::{json, Value};
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const BWRAP: &str = "/usr/bin/bwrap";
const LIMIT: &str = "/usr/bin/prlimit";
const BASH: &str = "/usr/bin/bash";
const PYTHON: &str = "/usr/bin/python3";

fn executable(path: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn installed() -> bool {
    executable(BWRAP) && executable(LIMIT)
}

pub fn runner_installed(name: &str) -> bool {
    match name {
        "run_bash" => executable(BASH),
        "run_python" => executable(PYTHON),
        _ => false,
    }
}

pub fn available(name: &str) -> bool {
    installed() && runner_installed(name)
}

// Drain the whole stream even after the output cap so neither pipe can stall the child.
fn capture(mut stream: impl Read) -> std::io::Result<(String, u64)> {
    const KEEP: usize = 4800;
    let mut buffer = [0; 8192];
    let mut head = Vec::new();
    let mut tail = std::collections::VecDeque::<u8>::with_capacity(KEEP);
    let mut count = 0u64;
    loop {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        let split = (KEEP / 2 - head.len()).min(n);
        head.extend_from_slice(&buffer[..split]);
        tail.extend(&buffer[split..n]);
        if tail.len() > KEEP / 2 {
            tail.drain(..tail.len() - KEEP / 2);
        }
    }
    let omitted = count.saturating_sub(KEEP as u64);
    if omitted > 0 {
        head.extend_from_slice(format!("\n[... {omitted} bytes omitted ...]\n").as_bytes());
    }
    head.extend(tail);
    Ok((String::from_utf8_lossy(&head).into_owned(), omitted))
}

pub fn run(root: &File, name: &str, args: &Value, cancel: &AtomicBool) -> Result<String> {
    execute(root, name, args, cancel, Duration::from_secs(30))
}

fn execute(
    root: &File,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<String> {
    check_cancel(cancel)?;
    if !available(name) {
        return Err("sandbox_unavailable".into());
    }
    let mut command = Command::new(BWRAP);
    // fd 0 pins the approved project across directory renames. bwrap consumes it
    // while mounting /work. Neither interpreter receives an interactive console.
    command
        .env_clear()
        .stdin(Stdio::from(root.try_clone()?))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--size",
            "16777216",
            "--tmpfs",
            "/tmp",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--ro-bind-fd",
            "0",
            "/work",
            "--chdir",
            "/work",
            "--remount-ro",
            "/",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--",
            LIMIT,
            "--as=536870912",
            "--cpu=30",
            "--fsize=16777216",
            "--nproc=64",
            "--nofile=256",
            "--core=0",
            "--",
        ]);
    match name {
        "run_bash" => command.args([
            BASH,
            "--noprofile",
            "--norc",
            "-c",
            args["command"].as_str().ok_or("invalid_command")?,
        ]),
        "run_python" => command.args([
            PYTHON,
            "-I",
            "-B",
            "-c",
            args["code"].as_str().ok_or("invalid_command")?,
        ]),
        _ => return Err("unsupported_tool".into()),
    };
    let start = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|e| format!("sandbox_unavailable: {e}"))?;
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let stdout = thread::spawn(move || capture(out));
    let stderr = thread::spawn(move || capture(err));
    let stopped = loop {
        if let Some(exit) = child.try_wait()? {
            break Ok(exit);
        }
        let cancelled = cancel.load(Ordering::Acquire);
        if cancelled || start.elapsed() >= timeout {
            // --die-with-parent tears down PID 1 and all nested descendants.
            let _ = child.kill();
            let _ = child.wait();
            break Err(if cancelled { "cancelled" } else { "timeout" });
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (stdout, out_skipped) = stdout.join().map_err(|_| "stdout_failed")??;
    let (stderr, err_skipped) = stderr.join().map_err(|_| "stderr_failed")??;
    let exit = stopped?;
    if !exit.success() && (stderr.starts_with("bwrap:") || stderr.starts_with("prlimit:")) {
        return Err(format!("sandbox_unavailable: {}", stderr.trim()).into());
    }
    Ok(
        json!({"stdout":stdout,"stderr":stderr,"exit_code":exit.code(),
        "duration_ms":start.elapsed().as_millis(),"stdout_omitted_bytes":out_skipped,
        "stderr_omitted_bytes":err_skipped})
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_stream_keeps_both_ends() {
        let text = format!("start{}end", "x".repeat(18000));
        let (actual, n) = capture(text.as_bytes()).unwrap();
        assert!(actual.starts_with("start") && actual.ends_with("end"));
        assert_eq!(n, text.len() as u64 - 4800);
    }

    #[test]
    #[ignore = "requires Linux with bubblewrap and user namespaces enabled"]
    fn isolated_interpreters() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("file.txt"), "42").unwrap();
        let root = File::open(dir.path()).unwrap();
        let cancel = AtomicBool::new(false);
        for (name, args) in [
            (
                "run_bash",
                json!({"command":"cat file.txt; echo test >&2; echo unsafe > file.txt; exit 7"}),
            ),
            (
                "run_python",
                json!({"code":"import os,sys\nassert 'HOME' not in os.environ\nassert os.getcwd()=='/work'\nprint(open('file.txt').read())\nprint('test',file=sys.stderr)\nsys.exit(7)"}),
            ),
        ] {
            let text = run(&root, name, &args, &cancel).unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(value["stdout"].as_str().unwrap().trim(), "42", "{value}");
            assert!(
                value["stderr"].as_str().unwrap().contains("test"),
                "{value}"
            );
            assert_eq!(value["exit_code"], 7);
            assert_eq!(
                std::fs::read_to_string(dir.path().join("file.txt")).unwrap(),
                "42"
            );
        }
        let args = json!({"command":"sleep 10 & wait"});
        let start = Instant::now();
        let err = execute(
            &root,
            "run_bash",
            &args,
            &cancel,
            Duration::from_millis(250),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "timeout");
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(250));
                cancel.store(true, Ordering::Release);
            });
            let err = run(&root, "run_bash", &args, &cancel).unwrap_err();
            assert_eq!(err.to_string(), "cancelled");
        });
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
