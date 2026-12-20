use serde_json::{json, Value};
use std::{
    fs,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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

fn system_used() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let kib = |key| {
        text.lines()
            .find_map(|s| s.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    Some(kib("MemTotal:")?.checked_sub(kib("MemAvailable:")?)? / 1024)
}

// Poll through long blocking load/prefill phases too. VmHWM describes the
// entire process lifetime, which may include earlier comparisons and chats.
#[derive(Default)]
struct Peaks {
    rss: Option<u64>,
    charged: Option<u64>,
    system: Option<u64>,
}

pub(super) struct RamMonitor {
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<Peaks>>,
    boundaries: Peaks,
}

impl RamMonitor {
    pub fn start(pid: u32, limit: Option<u64>) -> Self {
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .spawn(move || {
                let mut peaks = Peaks::default();
                loop {
                    peaks.rss = peaks.rss.max(ram(pid));
                    peaks.charged = peaks
                        .charged
                        .max(limit.and_then(|mib| charged_ram(pid, mib)));
                    peaks.system = peaks.system.max(system_used());
                    if !matches!(
                        rx.recv_timeout(Duration::from_millis(200)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        return peaks;
                    }
                }
            })
            .ok();
        Self {
            stop,
            worker,
            boundaries: Peaks::default(),
        }
    }

    pub fn record(&mut self, status: &Value) {
        self.boundaries.rss = self.boundaries.rss.max(status["ram_mib"].as_u64());
        self.boundaries.charged = self
            .boundaries
            .charged
            .max(status["ram_charged_mib"].as_u64());
    }

    fn finish(&mut self) -> Option<Peaks> {
        let worker = self.worker.take()?;
        let _ = self.stop.send(());
        worker.join().ok()
    }

    pub fn publish(mut self, usage: &mut Value) {
        let peaks = self.finish().unwrap_or_default();
        usage["peak_rss_mib"] = json!(peaks.rss.max(self.boundaries.rss));
        usage["peak_charged_mib"] = json!(peaks.charged.max(self.boundaries.charged));
        usage["peak_system_used_mib"] = json!(peaks.system);
    }
}

impl Drop for RamMonitor {
    fn drop(&mut self) {
        self.finish();
    }
}

#[derive(Default)]
struct Sample {
    vram: Option<u64>,
    free: Option<u64>,
    peak: Option<u64>,
    interval_start: Option<Instant>,
    interval_peak: Option<u64>,
    taken: Option<u128>,
}
impl Sample {
    fn update_peak(&mut self, start: Instant, vram: Option<u64>) {
        self.peak = self.peak.max(vram);
        if self.interval_start.is_none_or(|t| start >= t) {
            self.interval_peak = self.interval_peak.max(vram);
        }
    }

    fn sample(state: &Mutex<Self>, pid: u32, gpu: &str, cancel: &AtomicBool) {
        let start = Instant::now();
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
            data.update_peak(start, vram);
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
    pub fn start_interval(&self) {
        if let Ok(mut data) = self.data.lock() {
            data.interval_start = Some(Instant::now());
            data.interval_peak = None;
        }
    }

    pub fn interval_peak(&self) -> Option<u64> {
        self.data.lock().ok()?.interval_peak
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_attempt_does_not_inherit_gpu_peaks_or_late_samples() {
        let metrics = Metrics::new(0, None);
        let now = Instant::now();
        let previous = now - Duration::from_millis(1);
        metrics
            .data
            .lock()
            .unwrap()
            .update_peak(previous, Some(10_240));
        metrics.start_interval();
        metrics
            .data
            .lock()
            .unwrap()
            .update_peak(previous, Some(9_000));
        assert_eq!(metrics.interval_peak(), None);
        for value in [Some(6000), Some(4096), None] {
            metrics
                .data
                .lock()
                .unwrap()
                .update_peak(Instant::now(), value);
        }
        assert_eq!(metrics.interval_peak(), Some(6000));
        assert_eq!(metrics.data.lock().unwrap().peak, Some(10_240));
    }
}
