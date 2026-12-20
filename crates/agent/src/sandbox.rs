//! By default commands run in an isolated namespace. Only explicitly selected host mode uses the real OS.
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

// On Debian derivatives ffprobe links to BLAS and LAPACK via /etc/alternatives.
// Recreate just these links to libraries already visible under read-only /usr.
fn library_links(command: &mut Command) {
    for lib in ["libblas.so.3", "liblapack.so.3"] {
        let link = format!("/etc/alternatives/{lib}-x86_64-linux-gnu");
        if let Ok(target) = std::fs::canonicalize(&link) {
            if target.starts_with("/usr/lib") && target.is_file() {
                command.arg("--symlink").arg(target).arg(link);
            }
        }
    }
}

fn isolated(root: &File, video: bool) -> Result<Command> {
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
        ]);
    library_links(&mut command);
    command.args([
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
        if video { "/input" } else { "/work" },
        "--chdir",
        if video { "/" } else { "/work" },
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
        if video {
            "--as=1073741824"
        } else {
            "--as=536870912"
        },
        "--cpu=30",
        "--fsize=16777216",
        "--nproc=64",
        "--nofile=256",
        "--core=0",
        "--",
    ]);
    Ok(command)
}

// Mount only the selected descriptor. Never give the decoder access to the project,
// network or a path supplied by a container playlist.
pub fn video_frame(file: &File, millis: u64) -> Result<Vec<u8>> {
    if !installed() || !executable("/usr/bin/ffmpeg") {
        return Err("video_unavailable".into());
    }
    let mut command = isolated(file, true)?;
    let timestamp = format!("{}.{:03}", millis / 1000, millis % 1000);
    command.args([
        "/usr/bin/ffmpeg",
        "-v",
        "error",
        "-nostdin",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi",
        "-ss",
        &timestamp,
        "-i",
        "/input",
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        "1",
        "-vf",
        "scale=w='min(iw,1280)':h='min(ih,1280)':force_original_aspect_ratio=decrease",
        "-c:v",
        "mjpeg",
        "-threads",
        "1",
        "-q:v",
        "3",
        "-f",
        "image2pipe",
        "pipe:1",
    ]);
    let mut frame = vec![];
    let exit = crate::child_io::collect(
        command.spawn()?,
        &[],
        &AtomicBool::new(false),
        Instant::now() + Duration::from_secs(15),
        |bytes| {
            if frame.len() + bytes.len() > 8 * 1024 * 1024 {
                return Err("attachment_too_large".into());
            }
            frame.extend_from_slice(bytes);
            Ok(())
        },
        |_| Ok(()),
    )?;
    if !exit.success() || !frame.starts_with(b"\xff\xd8\xff") {
        return Err("video_frame_failed".into());
    }
    Ok(frame)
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
    invoke(isolated(root, false)?, name, args, cancel, timeout, false)
}

// A separate process group lets cancellation stop the foreground pipeline.
// No interactive stdin or inherited application environment.
pub(super) fn host(root: &File, name: &str, args: &Value, cancel: &AtomicBool) -> Result<String> {
    use std::os::unix::process::CommandExt;
    check_cancel(cancel)?;
    let mut cmd = Command::new(match name {
        "run_bash" => BASH,
        "run_python" => PYTHON,
        _ => return Err("unsupported_tool".into()),
    });
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/local/bin")
        .env("LANG", "C.UTF-8")
        .current_dir(format!(
            "/proc/self/fd/{}",
            std::os::fd::AsRawFd::as_raw_fd(root)
        ))
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for key in ["HOME", "USER", "LOGNAME"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    invoke(cmd, name, args, cancel, Duration::from_secs(30), true)
}

struct Group(rustix::process::Pid);
impl Drop for Group {
    fn drop(&mut self) {
        use rustix::process::{kill_process_group, Signal};
        let _ = kill_process_group(self.0, Signal::KILL);
    }
}

fn invoke(
    mut command: Command,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
    timeout: Duration,
    host: bool,
) -> Result<String> {
    if !host {
        command.arg(if name == "run_bash" { BASH } else { PYTHON });
    }
    match name {
        "run_bash" => command.args([
            "--noprofile",
            "--norc",
            "-c",
            args["command"].as_str().ok_or("invalid_command")?,
        ]),
        "run_python" => command.args([
            "-I",
            "-B",
            "-c",
            args["code"].as_str().ok_or("invalid_command")?,
        ]),
        _ => return Err("unsupported_tool".into()),
    };
    let start = Instant::now();
    let child = command.spawn().map_err(|e| {
        if host {
            format!("host_command_failed: {e}")
        } else {
            format!("sandbox_unavailable: {e}")
        }
    })?;
    let _group = host.then(|| Group(rustix::process::Pid::from_child(&child)));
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
    if !host && !exit.success() && (stderr.starts_with("bwrap:") || stderr.starts_with("prlimit:"))
    {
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
    #[ignore = "requires Linux with bubblewrap, user namespaces and ffprobe"]
    fn ffprobe_reads_metadata_in_isolation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sample.ppm"), b"P6\n2 1\n255\nabcdef").unwrap();
        let root = File::open(dir.path()).unwrap();
        let args = json!({"command":concat!(
            "test ! -e /etc/passwd && test ! -e /etc/alternatives/editor && ",
            "ffprobe -v error -show_entries stream=width,height -of csv=p=0 sample.ppm"
        )});
        let text = run(&root, "run_bash", &args, &AtomicBool::new(false)).unwrap();
        let result: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(result["exit_code"], 0, "{result}");
        assert_eq!(result["stdout"], "2,1\n");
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

#[cfg(test)]
mod host_tests {
    use super::*;
    #[test]
    #[ignore = "loopback listener for host commands"]
    fn host_can_reach_a_loopback_service_and_sandbox_cannot() {
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let tmp = tempfile::tempdir().unwrap();
        let root = File::open(tmp.path()).unwrap();
        let cancel = AtomicBool::new(false);
        let args = json!({"code":format!("import socket; socket.create_connection(('127.0.0.1', {port}), timeout=1).close(); print('local')")});
        let result: Value =
            serde_json::from_str(&host(&root, "run_python", &args, &cancel).unwrap()).unwrap();
        assert_eq!(result["stdout"], "local\n");
        server.set_nonblocking(true).unwrap();
        server.accept().unwrap();
        let blocked: Value =
            serde_json::from_str(&run(&root, "run_python", &args, &cancel).unwrap()).unwrap();
        assert_ne!(blocked["exit_code"], 0);
        assert!(server.accept().is_err());
    }

    #[test]
    fn host_cancel_stops_child_before_late_write() {
        use std::sync::atomic::Ordering;
        let tmp = tempfile::tempdir().unwrap();
        let root = File::open(tmp.path()).unwrap();
        let cancel = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                cancel.store(true, Ordering::Release);
            });
            let args = json!({"command":"(sleep 0.4; touch late) & wait"});
            assert_eq!(
                host(&root, "run_bash", &args, &cancel)
                    .unwrap_err()
                    .to_string(),
                "cancelled"
            );
        });
        std::thread::sleep(Duration::from_millis(480));
        assert!(!tmp.path().join("late").exists());
    }
}
