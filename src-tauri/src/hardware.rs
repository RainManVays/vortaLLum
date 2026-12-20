//! Linux hardware inventory and advisory, model-independent memory estimates.
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use vortallum_engine::devices;

fn read(path: impl AsRef<Path>) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim().to_owned())
}

fn property<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(name, val)| {
            (name.trim() == key)
                .then_some(val.trim())
                .filter(|v| !v.is_empty())
        })
}

fn cpulist(s: &str) -> Option<BTreeSet<usize>> {
    let mut ids = BTreeSet::new();
    for span in s.trim().split(',') {
        let (a, b) = span.split_once('-').unwrap_or((span, span));
        let (first, last) = (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?);
        if first > last || last > 1_048_576 {
            return None;
        }
        ids.extend(first..=last);
    }
    (!ids.is_empty()).then_some(ids)
}

pub(crate) fn logical_cpus() -> usize {
    // Includes Linux CPU affinity and the process's cgroup quota.
    std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or_else(|_| {
            read("/proc/thread-self/status")
                .and_then(|s| cpulist(property(&s, "Cpus_allowed_list")?))
                .map_or(1, |ids| ids.len())
        })
}

fn physical(root: &Path, allowed: &BTreeSet<usize>) -> Option<usize> {
    let mut groups = BTreeSet::new();
    for id in allowed {
        let top = root.join(format!("cpu{id}/topology"));
        let socket = read(top.join("physical_package_id"))?.parse::<u32>().ok()?;
        let core = read(top.join("core_id"))?.parse::<u32>().ok()?;
        groups.insert((socket, core));
    }
    (!groups.is_empty()).then_some(groups.len())
}

fn memory(info: &str, cgroup: Option<&Path>) -> (Option<u64>, Option<u64>) {
    let mib = |key| {
        property(info, key)?
            .strip_suffix(" kB")?
            .trim()
            .parse::<u64>()
            .ok()
            .map(|kib| kib / 1024)
    };
    let mut total = mib("MemTotal").filter(|n| *n > 0);
    let mut free = mib("MemAvailable");
    // Consider both the leaf and its enclosing slices when memory.max is set.
    if let Some(dir) = cgroup {
        for parent in dir
            .ancestors()
            .take_while(|d| d.starts_with("/sys/fs/cgroup"))
        {
            if let Some(limit) = read(parent.join("memory.max")).and_then(|s| s.parse::<u64>().ok())
            {
                total = Some(total.unwrap_or(u64::MAX).min(limit >> 20));
                free = read(parent.join("memory.current"))
                    .and_then(|s| s.parse::<u64>().ok())
                    .and_then(|used| free.map(|n| n.min(limit.saturating_sub(used) >> 20)));
            }
        }
    }
    (total, free)
}

fn pci_name(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let list = ids.lines().skip_while(|s| !s.starts_with(vendor)).skip(1);
    let key = format!("\t{device}  ");
    list.take_while(|s| s.starts_with(['\t', '#']))
        .find_map(|line| line.strip_prefix(&key).map(str::to_owned))
}

fn inventory(mut gpus: Vec<Value>, path: &Path) -> Vec<Value> {
    let Ok(items) = fs::read_dir(path) else {
        return gpus;
    };
    let mut ids = String::new();
    for entry in items.flatten() {
        let pci = entry.file_name().to_string_lossy().to_string();
        let card = entry.path();
        if !read(card.join("class")).is_some_and(|s| s.starts_with("0x03"))
            || gpus.iter().any(|g| g["pci"] == pci)
        {
            continue;
        }
        let vendor = read(card.join("vendor")).unwrap_or_default();
        let device = read(card.join("device")).unwrap_or_default();
        let info = if vendor == "0x10de" {
            read(format!("/proc/driver/nvidia/gpus/{pci}/information")).unwrap_or_default()
        } else {
            String::new()
        };
        if ids.is_empty() {
            ids = read("/usr/share/misc/pci.ids").unwrap_or_default();
        }
        let name = property(&info, "Model")
            .map(str::to_owned)
            .or_else(|| read(card.join("product_name")))
            .or_else(|| {
                pci_name(
                    &ids,
                    vendor.trim_start_matches("0x"),
                    device.trim_start_matches("0x"),
                )
            })
            .unwrap_or_else(|| format!("PCI {vendor}:{device}"));
        let id = property(&info, "GPU UUID")
            .filter(|s| devices::valid_id(s))
            .unwrap_or(&pci);
        // Linux reports a carved-out frame buffer on some integrated cards.
        // Leave the memory unknown unless it is positively identified as dedicated.
        let shared = if vendor == "0x8086" && pci.ends_with(":00:02.0") {
            Some(true)
        } else {
            None
        };
        gpus.push(
            json!({"id":id,"pci":pci,"name":name,"shared":shared,"cuda":false,
            "free_mib":null,"total_mib":null}),
        );
    }
    gpus.sort_by(|a, b| a["pci"].as_str().cmp(&b["pci"].as_str()));
    gpus
}

pub(crate) fn snapshot() -> Value {
    let cpus = read("/proc/cpuinfo").unwrap_or_default();
    let name = ["model name", "Hardware", "Processor"]
        .into_iter()
        .find_map(|k| property(&cpus, k));
    let physical = read("/proc/thread-self/status")
        .and_then(|s| cpulist(property(&s, "Cpus_allowed_list")?))
        .and_then(|ids| physical(Path::new("/sys/devices/system/cpu"), &ids));
    let cgroup = read("/proc/self/cgroup").and_then(|s| {
        s.lines()
            .find_map(|l| l.strip_prefix("0::/"))
            .filter(|s| !s.contains(".."))
            .map(|p| PathBuf::from("/sys/fs/cgroup").join(p))
    });
    let (total, free) = memory(
        &read("/proc/meminfo").unwrap_or_default(),
        cgroup.as_deref(),
    );
    let devices = devices::cuda_devices().unwrap_or_default();
    let telemetry = devices
        .iter()
        .any(|g| g["total_mib"].is_u64() && g["free_mib"].is_u64());
    let gpus = inventory(devices, Path::new("/sys/bus/pci/devices"));
    json!({"cpu_name":name,"logical_cpus":logical_cpus(),"physical_cores":physical,
        "ram_total_mib":total,"ram_available_mib":free,"gpus":gpus,"gpu_telemetry":telemetry})
}

pub(crate) fn probe(engine: &str, server: &str) -> Result<Value, String> {
    let devices = devices::cuda_devices().unwrap_or_default();
    vortallum_engine::probe_server(engine, Path::new(server), &devices)
}

pub(crate) fn estimate(
    model_bytes: u64,
    projector_bytes: u64,
    settings: &Value,
    hw: &Value,
) -> Value {
    let mut warnings = vec![];
    let mut errors = Vec::new();
    let demo = settings["engine"] == "demo";
    let weights = if demo {
        0
    } else {
        model_bytes.div_ceil(1 << 20)
    };
    // A planning scenario: KV at 128 KiB per token, 512 MiB fixed buffers.
    // GGUF byte size cannot identify cache layout, actual mmap residency or
    // planner decisions. Keep estimates advisory and report the assumptions.
    let context = if demo {
        0
    } else {
        settings["context"].as_u64().unwrap_or(0).div_ceil(8)
    };
    let buffers = if demo { 0 } else { 512 };
    let ram_reserve = if demo { 0 } else { 1024 };
    let projector = if demo {
        0
    } else {
        projector_bytes.div_ceil(1 << 20)
    };
    let total = weights
        .saturating_add(context)
        .saturating_add(buffers)
        .saturating_add(projector);
    let gpu_eligible = if settings["engine"] == "native" {
        total.saturating_sub(projector)
    } else {
        total
    };
    let gpu = !demo && settings["mode"] != "cpu";
    let mut budget = Some(0_u64);
    if gpu {
        let cards = hw["gpus"].as_array().map(Vec::as_slice).unwrap_or_default();
        match devices::budget(settings, cards) {
            Ok(plan) => {
                budget = plan["vram_budget_mib"].as_u64();
                if settings["mode"] == "hybrid"
                    && plan["vram_free_mib"].as_u64() < settings["vram_target_mib"].as_u64()
                {
                    warnings.push("vram_reduced");
                }
                if budget.is_some_and(|n| n < context + buffers) {
                    warnings.push("vram_low");
                }
            }
            Err(e) => {
                budget = None;
                errors.push(
                    if e == "gpu_unavailable"
                        && cards.iter().any(|g| {
                            (settings["gpu_id"].is_null() || settings["gpu_id"] == g["id"])
                                && g["id"].as_str().is_some_and(devices::valid_id)
                        })
                    {
                        "gpu_telemetry_unavailable".into()
                    } else {
                        e
                    },
                );
            }
        }
    }
    let vram = budget.map(|n| n.min(gpu_eligible));
    // Full-residency estimate. The expert cache holds a subset of the weights.
    let ram = vram.map(|used| total.saturating_sub(used));
    let available = hw["ram_available_mib"].as_u64();
    let limit = settings["ram_limit_mib"].as_u64();
    let ram_budget = available.map(|free| {
        free.saturating_sub(ram_reserve)
            .min(limit.unwrap_or(u64::MAX))
    });
    let combined = ram_budget
        .zip(budget)
        .map(|(free, gpu)| free.saturating_add(gpu));
    let deficit = ram
        .zip(ram_budget)
        .map(|(required, free)| required.saturating_sub(free));
    if !demo {
        if available.is_none() {
            warnings.push("ram_telemetry_unavailable");
        }
        if deficit.is_some_and(|n| n > 0) || available.is_some_and(|free| free < ram_reserve) {
            warnings.push("ram_low");
        }
    }
    json!({"ok":errors.is_empty(),"approximate":true,"weights_mib":weights.saturating_add(projector),"projector_mib":projector,
        "budget_mib":combined,"ram_budget_mib":ram_budget,"deficit_mib":deficit,
        "context_mib":context,"buffers_mib":buffers,"ram_mib":ram,"ram_reserve_mib":ram_reserve,
        "vram_mib":vram,"vram_budget_mib":budget,"reserve_mib":if gpu{settings["reserve_mib"].as_u64()}else{Some(0)},
        "warnings":warnings,"errors":errors})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn smt_affinity_and_sockets() {
        let folder = tempfile::tempdir().unwrap();
        for (cpu, socket, core) in [(0, 0, 1), (3, 0, 1), (5, 1, 1)] {
            let path = folder.path().join(format!("cpu{cpu}/topology"));
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("physical_package_id"), socket.to_string()).unwrap();
            fs::write(path.join("core_id"), core.to_string()).unwrap();
        }
        let list = cpulist("0,3,5").unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(physical(folder.path(), &list), Some(2));
        assert_eq!(cpulist("2-4,6-9").unwrap().len(), 7);
        assert_eq!(physical(folder.path(), &cpulist("10").unwrap()), None);
    }
    #[test]
    fn absent_ram_or_gpu_telemetry_is_not_zero() {
        assert_eq!(memory("MemTotal: 1048576 kB", None), (Some(1024), None));
        let p = json!({"engine":"native","mode":"hybrid","reserve_mib":384,"vram_target_mib":10240,"context":4096});
        let data = estimate(2048 << 20, 0, &p, &json!({"gpus":[]}));
        assert_eq!(data["ok"], false);
        assert_eq!(data["errors"][0], "gpu_unavailable");
        assert!(data["vram_mib"].is_null());
        let cpu = estimate(
            2048 << 20,
            0,
            &json!({"engine":"native","mode":"cpu","context":4096}),
            &json!({"ram_available_mib":1024}),
        );
        assert_eq!(cpu["ram_mib"], 3072);
        assert_eq!(cpu["deficit_mib"], 3072);
        assert_eq!(cpu["budget_mib"], 0);
        assert!(data["deficit_mib"].is_null());
        assert_eq!(cpu["warnings"][0], "ram_low");
    }

    #[test]
    fn server_cap_bounds_estimate_without_double_counting_the_expert_cache() {
        let settings = json!({"engine":"bigmoe","mode":"cpu","ram_limit_mib":2048,"context":4096,"ram_expert_mib":1024});
        let data = estimate(2048 << 20, 0, &settings, &json!({"ram_available_mib":8192}));
        assert_eq!(data["ram_mib"], 3072);
        assert_eq!(data["ram_budget_mib"], 2048);
        assert_eq!(data["deficit_mib"], 1024);
        assert_eq!(
            estimate(2048 << 20, 0, &settings, &json!({"ram_available_mib":2048}))["budget_mib"],
            1024
        );
    }

    #[test]
    fn hybrid_uses_free_memory_and_both_reserves_once() {
        let settings = json!({"engine":"native","mode":"hybrid","reserve_mib":512,"vram_target_mib":4096,"context":4096});
        let hw = json!({"ram_available_mib":4096,"gpus":[{
            "id":"GPU-01234567-89ab-cdef-0123-456789abcdef","cuda":true,"total_mib":8192,"free_mib":3072
        }]});
        let small = estimate(512 << 20, 899283200, &settings, &hw);
        assert_eq!(small["ram_mib"], 858);
        assert_eq!(small["vram_mib"], 1536);
        let exact = estimate(4608 << 20, 0, &settings, &hw);
        assert_eq!(exact["budget_mib"], 5632, "{exact}");
        assert_eq!(exact["deficit_mib"], 0);
        assert_eq!(estimate(5120 << 20, 0, &settings, &hw)["deficit_mib"], 512);
        let mut capped = settings.clone();
        capped["ram_limit_mib"] = json!(2048);
        let plan = estimate(4608 << 20, 0, &capped, &hw);
        assert_eq!(plan["budget_mib"], 4608);
        assert_eq!(plan["deficit_mib"], 1024);
        let mut shared = hw;
        shared["gpus"][0]["shared"] = true.into();
        assert!(estimate(5120 << 20, 0, &settings, &shared)["budget_mib"].is_null());
    }
}
