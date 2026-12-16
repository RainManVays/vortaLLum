use super::{http::Api, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    net::{Ipv4Addr, TcpListener},
    os::fd::AsRawFd,
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::Path,
    process::{self, Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub(super) struct Server {
    pub api: Api,
    pub dir: TempDir,
    stop: mpsc::Sender<()>,
    owner: Option<JoinHandle<()>>,
    fault: Arc<AtomicU8>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}

fn port() -> Result<u16> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 9933))
        .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|_| "port_busy".into())
}

pub(super) fn path<'a>(p: &'a Value, k: &str) -> Result<&'a str> {
    p[k].as_str()
        .filter(|s| Path::new(s).is_absolute())
        .ok_or_else(|| format!("invalid_config: {k}"))
}

const OOM: u8 = 1;
const FIT_FAILED: u8 = 2;
const KILLED: u8 = 3;

pub(super) fn allocation_failed(text: &str) -> bool {
    let line = text.to_ascii_lowercase();
    [
        "out of memory",
        "out_of_memory",
        "cuda_error_out_of_memory",
        "std::bad_alloc",
        "cannot allocate memory",
        "failed to allocate",
        "cudamalloc failed",
        "enomem",
    ]
    .iter()
    .any(|needle| line.contains(needle))
        || line
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|s| s == "oom")
}

// A planner may launch device probes that outlive the server and inherit
// stderr. Use a private process group and keep its leader unreaped until
// after signalling the group, so its PGID cannot be recycled.
struct Group(Child);

impl Group {
    fn spawn(command: &mut Command) -> Result<Self> {
        command
            .process_group(0)
            .spawn()
            .map(Self)
            .map_err(|e| format!("runtime_unavailable: {e}"))
    }

    fn signal(&self, signal: libc::c_int) {
        let pid = self.0.id() as i32;
        if pid > 1 {
            unsafe {
                libc::kill(-pid, signal);
            }
        }
    }

    fn exited(&self) -> std::io::Result<Option<libc::siginfo_t>> {
        // Child::try_wait reaps on success. WNOWAIT keeps our group identity.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            if libc::waitid(
                libc::P_PID,
                self.0.id(),
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            ) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok((info.si_pid() != 0).then_some(info))
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // Never send signals after a wait/reap by an external SIGCHLD handler.
        loop {
            match self.exited() {
                Ok(_) => {
                    self.signal(libc::SIGKILL);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct Diagnostics {
    tail: Vec<u8>,
}
impl Diagnostics {
    // Limit both work per tick and retained data. Reading a nonblocking pipe in
    // the owner avoids detaching a reader thread on every failed/repeated load.
    fn drain(&mut self, stream: &mut impl Read, fault: &AtomicU8) {
        let mut bytes = [0; 4096];
        for _ in 0..32 {
            let Ok(n) = stream.read(&mut bytes) else {
                break;
            };
            if n == 0 {
                break;
            }
            self.tail.extend_from_slice(&bytes[..n]);
            let text = String::from_utf8_lossy(&self.tail);
            if text.contains("fit failed, keeping model layers on CPU") {
                fault.store(FIT_FAILED, Ordering::Release);
            } else if allocation_failed(&text) {
                let _ = fault.compare_exchange(0, OOM, Ordering::AcqRel, Ordering::Acquire);
            }
            let keep = self.tail.len().saturating_sub(96);
            self.tail.drain(..keep);
        }
    }
}

fn supervise(
    mut child: Group,
    rx: mpsc::Receiver<()>,
    report: mpsc::Sender<Result<u32>>,
    status: Arc<AtomicU8>,
) {
    let mut pipe = child.0.stderr.take().unwrap();
    let mut nonblocking = 1;
    if unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONBIO, &mut nonblocking) } != 0 {
        let _ = report.send(Err(std::io::Error::last_os_error().to_string()));
        return;
    }
    let mut diagnostics = Diagnostics::default();
    if report.send(Ok(child.0.id())).is_err() {
        return;
    }
    let mut deadline = None;
    loop {
        diagnostics.drain(&mut pipe, &status);
        match child.exited() {
            Ok(Some(info)) => {
                diagnostics.drain(&mut pipe, &status);
                if info.si_code == libc::CLD_KILLED && unsafe { info.si_status() } == libc::SIGKILL
                {
                    let _ = status.compare_exchange(0, KILLED, Ordering::AcqRel, Ordering::Acquire);
                }
                return;
            }
            Ok(None) => (),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        let tick = Duration::from_millis(25);
        if let Some(end) = deadline {
            if Instant::now() >= end {
                return;
            }
            thread::sleep(tick);
        } else if !matches!(rx.recv_timeout(tick), Err(mpsc::RecvTimeoutError::Timeout)) {
            child.signal(libc::SIGTERM);
            deadline = Some(Instant::now() + Duration::from_secs(3));
        }
    }
}

pub(super) fn capture(
    file: &Path,
    args: &[&str],
    gpu: Option<&str>,
    seconds: u64,
) -> Result<String> {
    capture_cancel(file, args, gpu, seconds, &AtomicBool::new(false))
}

pub(super) fn capture_cancel(
    file: &Path,
    args: &[&str],
    gpu: Option<&str>,
    seconds: u64,
    cancel: &AtomicBool,
) -> Result<String> {
    super::check(cancel)?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut output = tempfile::tempfile_in(dir.path()).map_err(|e| e.to_string())?;
    let mut command = Command::new(file);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", dir.path())
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|e| e.to_string())?)
        .stderr(output.try_clone().map_err(|e| e.to_string())?)
        .args(args);
    if let Some(id) = gpu {
        command.env("CUDA_VISIBLE_DEVICES", id);
    }
    unsafe {
        command.pre_exec(|| {
            let limit = libc::rlimit {
                rlim_cur: 1 << 20,
                rlim_max: 1 << 20,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = Group::spawn(&mut command)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        super::check(cancel)?;
        if let Some(info) = child.exited().map_err(|e| e.to_string())? {
            let code = unsafe { info.si_status() };
            if info.si_code != libc::CLD_EXITED || code != 0 {
                return Err(format!("probe_failed: {code}"));
            }
            break;
        }
        if Instant::now() >= deadline {
            return Err("probe_timeout".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    drop(child);
    let mut value = String::new();
    output
        .rewind()
        .and_then(|_| output.take(1 << 20).read_to_string(&mut value))
        .map_err(|e| e.to_string())?;
    Ok(value)
}

pub(super) fn budget_build(path: &Path) -> Result<bool> {
    let mut sha = Sha256::new();
    std::io::copy(&mut File::open(path).map_err(|e| e.to_string())?, &mut sha)
        .map_err(|e| e.to_string())?;
    Ok(format!("{:x}", sha.finalize())
        == "df89899cd0fba75c6cd12373e7beef4645deb364bfaa945b2d0f7a1f97069a95")
}

pub(super) fn validate(p: &Value) -> Result<()> {
    for k in ["model", "server"] {
        let file = Path::new(path(p, k)?);
        if !file.is_file() {
            return Err(format!("runtime_missing: {}", file.display()));
        }
    }
    let model = Path::new(path(p, "model")?)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if let Some(root) = p["models_root"].as_str() {
        if !model.starts_with(Path::new(root).canonicalize().map_err(|e| e.to_string())?) {
            return Err("outside_models_dir".into());
        }
    }
    if !matches!(p["mode"].as_str(), Some("cpu" | "hybrid" | "auto"))
        || !matches!(p["engine"].as_str(), Some("native" | "bigmoe"))
        || !p["preset"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && !s.contains([',', '\n', '\r']))
        || !p["threads"]
            .as_u64()
            .is_some_and(|n| (1..=1024).contains(&n))
        || !p["context"]
            .as_u64()
            .is_some_and(|n| (1..=1_048_576).contains(&n))
    {
        return Err("invalid_config".into());
    }
    if p["mode"] == "hybrid" {
        let target = p["vram_target_mib"].as_u64().ok_or("invalid_config")?;
        let reserve = p["reserve_mib"].as_u64().ok_or("invalid_config")?;
        if target <= reserve
            || target > 1_048_576
            || p["gpu_expert_mib"].as_u64().unwrap_or(0) > target - reserve
        {
            return Err("invalid_config: vram_target_mib".into());
        }
        if p["engine"] == "native" && !budget_build(Path::new(path(p, "server")?))? {
            return Err("unsupported_capability: native-budget".into());
        }
    }
    Ok(())
}

// Match both the development catalog and standalone installations, where
// presets have hashed IDs. Leave other models and explicit templates intact.
fn coder_template(model: &str) -> bool {
    Path::new(model)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("qwen2.5-coder-14b-instruct-q6_k.gguf"))
}

impl Server {
    pub fn running(&self) -> bool {
        self.owner.as_ref().is_some_and(|h| !h.is_finished())
    }

    pub fn failure(&self, cause: &str) -> String {
        match self.fault.load(Ordering::Acquire) {
            OOM => "out_of_memory".into(),
            FIT_FAILED => "gpu_fit_failed".into(),
            KILLED => "server_killed_possible_oom".into(),
            _ if allocation_failed(cause) => "out_of_memory".into(),
            _ => cause.into(),
        }
    }

    pub fn fit_failed(&self) -> bool {
        self.fault.load(Ordering::Acquire) == FIT_FAILED
    }

    pub fn start(p: &Value, gpu: Option<&str>) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("vortallum-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|e| e.to_string())?;
        let keyfile = dir.path().join("key");
        let mut bytes = [0u8; 32];
        File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&keyfile)
            .and_then(|mut f| f.write_all(key.as_bytes()))
            .map_err(|e| e.to_string())?;
        let model = path(p, "model")?;
        let native = p["engine"] == "native";
        let port = if native { port()? } else { 0 };
        let mut cmd = Command::new(path(p, "server")?);
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HOME", dir.path())
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .env("CUDA_VISIBLE_DEVICES", gpu.unwrap_or(""))
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--api-key-file",
            ])
            .arg(&keyfile);
        if native {
            cmd.args([
                "--offline",
                "--no-webui",
                "--jinja",
                "--parallel",
                "1",
                "--alias",
                p["preset"].as_str().unwrap(),
                "--model",
                model,
                "--ctx-size",
                &p["context"].to_string(),
                "--threads",
                &p["threads"].to_string(),
            ]);
            if let Some(t) = p["template"].as_str() {
                cmd.args(["--chat-template-file", t]);
            } else if coder_template(model) {
                let template = dir.path().join("qwen25-coder.jinja");
                fs::write(&template, include_str!("qwen25-coder.jinja"))
                    .map_err(|e| e.to_string())?;
                cmd.arg("--chat-template-file").arg(template);
            }
            if p["mode"] == "cpu" {
                cmd.args(["--n-gpu-layers", "0"]);
            } else {
                cmd.args([
                    "--device",
                    "CUDA0",
                    "--fit",
                    "on",
                    "--fit-target",
                    &p["reserve_mib"].to_string(),
                    "--n-gpu-layers",
                    "auto",
                ]);
                if p["mode"] == "hybrid" {
                    cmd.env(
                        "PENGYR_GPU_BYTES",
                        (p["vram_target_mib"].as_u64().unwrap() * 1048576).to_string(),
                    );
                }
            }
        } else {
            let root = p["models_root"]
                .as_str()
                .map(Path::new)
                .or_else(|| Path::new(model).parent())
                .ok_or("invalid_config")?;
            cmd.arg("--port-file")
                .arg(dir.path().join("port"))
                .arg("--data-dir")
                .arg(dir.path())
                .arg("--scan-dir")
                .arg(root)
                .args([
                    "--models-only",
                    "--parent-pid",
                    &process::id().to_string(),
                    "--no-auto",
                ]);
        }
        // Keep the spawning thread alive while the child is in use. Linux ties
        // PR_SET_PDEATHSIG to this thread, not to the app's whole process.
        let parent = process::id() as i32;
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0
                    || libc::getppid() != parent
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let (report, started) = mpsc::channel();
        let (stop, rx) = mpsc::channel();
        let fault = Arc::new(AtomicU8::new(0));
        let status = fault.clone();
        let owner = thread::Builder::new()
            .name("vortallum-server".into())
            .spawn(move || match Group::spawn(&mut cmd) {
                Ok(child) => supervise(child, rx, report, status),
                Err(e) => {
                    let _ = report.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let pid = started.recv().map_err(|e| e.to_string())??;
        Ok(Self {
            api: Api { pid, key, port },
            dir,
            stop,
            owner: Some(owner),
            fault,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coder_template_only_for_verified_model() {
        assert!(coder_template(
            "/models/Qwen2.5-Coder-14B-Instruct-Q6_K.gguf"
        ));
        assert!(!coder_template("/models/qwen2.5-3b-instruct-q8_0.gguf"));
        assert!(!coder_template(
            "qwen2.5-coder-14b-instruct-q6_k.gguf/other.gguf"
        ));
    }

    #[test]
    fn recognize_failures_with_split_stderr() {
        let flags = AtomicU8::new(0);
        let mut monitor = Diagnostics::default();
        monitor.drain(
            &mut format!("{}CUDA error: OUT OF MEMORY", "a".repeat(4080)).as_bytes(),
            &flags,
        );
        assert_eq!(flags.load(Ordering::Acquire), OOM);
        monitor.drain(
            &mut "fit failed, keeping model layers on CPU".as_bytes(),
            &flags,
        );
        assert_eq!(flags.load(Ordering::Acquire), FIT_FAILED);
        assert!(!allocation_failed("room for more"));
    }
}
