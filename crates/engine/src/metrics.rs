use serde_json::{json, Value};
use std::{
    fs,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn ram(pid: u32) -> Option<u64> {
    fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()?
        .lines()
        .find_map(|s| s.strip_prefix("VmRSS:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .map(|k| k / 1024)
}

// RSS also includes shared mmap pages charged to other cgroups. Compare
// memory.current to memory.max only after systemd has placed the server.
fn charged_ram(pid: u32, limit: u64) -> Option<u64> {
    let membership = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let group = membership.lines().find_map(|s| s.strip_prefix("0::/"))?;
    if group.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return None;
    }
    let dir = std::path::Path::new("/sys/fs/cgroup").join(group);
    let read = |key| {
        fs::read_to_string(dir.join(key))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
    };
    if read("memory.max")? != limit << 20 {
        return None;
    }
    Some(read("memory.current")? >> 20)
}

#[derive(Default)]
struct Sample {
    vram: Option<u64>,
    free: Option<u64>,
    peak: Option<u64>,
    taken: Option<u128>,
}
impl Sample {
    fn sample(state: &Mutex<Self>, pid: u32, gpu: &str, cancel: &AtomicBool) {
        let taken = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis());
        let vram = crate::devices::process_memory(pid, gpu, cancel);
        let free = crate::devices::cuda_devices_cancel(cancel).and_then(|devices| {
            let g = devices.iter().find(|g| g["id"] == gpu)?;
            g["free_mib"]
                .as_u64()
                .filter(|n| Some(*n) <= g["total_mib"].as_u64())
        });
        if let Ok(mut data) = state.lock() {
            data.peak = data.peak.max(vram);
            if taken >= data.taken {
                data.vram = vram;
                data.free = free;
                data.taken = taken;
            }
        }
    }
}

pub struct Metrics {
    data: Arc<Mutex<Sample>>,
    stop: mpsc::Sender<()>,
    cancelled: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    pid: u32,
    gpu: Option<String>,
}
impl Metrics {
    pub fn new(pid: u32, gpu: Option<&str>) -> Self {
        let (tx, rx) = mpsc::channel();
        let data = Arc::new(Mutex::new(Sample::default()));
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker = gpu.map(|id| {
            let id = id.to_owned();
            let cancel = cancelled.clone();
            let state = data.clone();
            thread::spawn(move || {
                while matches!(
                    rx.recv_timeout(Duration::from_millis(800)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    Sample::sample(&state, pid, &id, &cancel);
                }
            })
        });
        Self {
            data,
            stop: tx,
            cancelled,
            worker,
            pid,
            gpu: gpu.map(str::to_owned),
        }
    }
    pub fn record(&self, obj: &mut Value, refresh: Option<&AtomicBool>) {
        obj["ram_mib"] = json!(ram(self.pid));
        if let Some(limit) = obj["ram_limit_mib"].as_u64() {
            obj["ram_charged_mib"] = json!(charged_ram(self.pid, limit));
        }
        if let (Some(id), Some(cancel)) = (self.gpu.as_ref(), refresh) {
            Sample::sample(&self.data, self.pid, id, cancel);
        }
        if let Ok(data) = self.data.lock() {
            if self.gpu.is_some() {
                obj["vram_free_mib"] = json!(data.free);
                obj["gpu_sample_ms"] = json!(data.taken);
            }
            obj["vram_mib"] = json!(data.vram);
            obj["peak_vram_mib"] = json!(data.peak);
        }
    }
}

impl Drop for Metrics {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
