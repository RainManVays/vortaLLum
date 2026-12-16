use serde_json::{json, Value};
use std::{
    fs,
    sync::{mpsc, Arc, Mutex},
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

#[derive(Default)]
struct Sample {
    vram: Option<u64>,
    free: Option<u64>,
    peak: Option<u64>,
    taken: Option<u128>,
}
impl Sample {
    fn sample(state: &Mutex<Self>, pid: u32, gpu: &str) {
        let taken = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis());
        let vram = crate::devices::process_memory(pid, gpu);
        let free = crate::devices::cuda_devices().and_then(|devices| {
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
    _stop: mpsc::Sender<()>,
    pid: u32,
    gpu: Option<String>,
}
impl Metrics {
    pub fn new(pid: u32, gpu: Option<&str>) -> Self {
        let (tx, rx) = mpsc::channel();
        let data = Arc::new(Mutex::new(Sample::default()));
        if let Some(id) = gpu.map(str::to_owned) {
            let state = data.clone();
            thread::spawn(move || {
                while matches!(
                    rx.recv_timeout(Duration::from_millis(800)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    Sample::sample(&state, pid, &id);
                }
            });
        }
        Self {
            data,
            _stop: tx,
            pid,
            gpu: gpu.map(str::to_owned),
        }
    }
    pub fn record(&self, obj: &mut Value, refresh: bool) {
        obj["ram_mib"] = json!(ram(self.pid));
        if let Some(id) = self.gpu.as_ref().filter(|_| refresh) {
            Sample::sample(&self.data, self.pid, id);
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
