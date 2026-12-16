//! Commands always run inside a fresh, read-only, network-isolated Linux namespace.
use crate::{check_cancel, Result};
use serde_json::{json, Value};
use std::fs::File;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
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

// Keep the start and end of both streams, with constant memory even for
// commands producing output faster than the user can read it.
const KEEP: usize = 4800;
#[derive(Default)]
struct Capture {
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    count: u64,
}
impl Capture {
    fn add(&mut self, data: &[u8]) -> Result<()> {
        self.count += data.len() as u64;
        let split = (KEEP / 2 - self.head.len()).min(data.len());
        self.head.extend_from_slice(&data[..split]);
        let rest = &data[split..];
        let keep = (KEEP / 2).saturating_sub(rest.len());
        self.tail.drain(..self.tail.len().saturating_sub(keep));
        self.tail
            .extend(&rest[rest.len().saturating_sub(KEEP / 2)..]);
        Ok(())
    }

    fn finish(mut self) -> (String, u64) {
        let omitted = self.count.saturating_sub(KEEP as u64);
        if omitted > 0 {
            self.head
                .extend_from_slice(format!("\n[... {omitted} bytes omitted ...]\n").as_bytes());
        }
        self.head.extend(self.tail);
        (String::from_utf8_lossy(&self.head).into_owned(), omitted)
    }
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
    let child = command
        .spawn()
        .map_err(|e| format!("sandbox_unavailable: {e}"))?;
    let mut stdout = Capture::default();
    let mut stderr = Capture::default();
    let exit = crate::child_io::collect(
        child,
        &[],
        cancel,
        start + timeout,
        |part| stdout.add(part),
        |part| stderr.add(part),
    )?;
    let (stdout, out_skipped) = stdout.finish();
    let (stderr, err_skipped) = stderr.finish();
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
    use std::{sync::atomic::Ordering, thread};
    #[test]
    fn bounded_stream_keeps_both_ends() {
        let text = format!("start{}end", "x".repeat(18000));
        let mut capture = Capture::default();
        for part in text.as_bytes().chunks(777) {
            capture.add(part).unwrap();
        }
        let (actual, n) = capture.finish();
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
