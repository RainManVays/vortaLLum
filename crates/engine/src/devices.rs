//! CUDA device identities are UUIDs. The selected card is the only one visible
//! in a server process and therefore has the process-local ordinal CUDA0.
use super::{process, Result};
use serde_json::{json, Value};
use std::{path::Path, sync::atomic::AtomicBool};

pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("GPU-").is_some_and(|s| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
    })
}

fn parse_devices(output: &str) -> Option<Vec<Value>> {
    let mut devices = vec![];
    for line in output.lines().filter(|s| !s.trim().is_empty()) {
        let mut fields = line.rsplitn(4, ',').map(str::trim);
        let pci = fields.next()?.to_ascii_lowercase();
        let free = fields.next()?.parse::<u64>().ok();
        let total = fields.next()?.parse::<u64>().ok().filter(|v| *v > 0);
        let (id, name) = fields.next()?.split_once(',')?;
        let id = id.trim();
        if !valid_id(id) || devices.iter().any(|g: &Value| g["id"] == id) {
            return None;
        }
        let pci = if pci.len() == 16 && pci.starts_with("0000") {
            &pci[4..]
        } else {
            &pci
        };
        devices.push(
            json!({"id":id,"name":name.trim(),"total_mib":total,"free_mib":free,
            "shared":false,"cuda":true,"pci":pci}),
        );
    }
    Some(devices)
}

fn smi(args: &[&str], cancel: &AtomicBool) -> Option<String> {
    process::capture_cancel(Path::new("/usr/bin/nvidia-smi"), args, None, 2, cancel).ok()
}

pub fn cuda_devices() -> Option<Vec<Value>> {
    cuda_devices_cancel(&AtomicBool::new(false))
}
pub(super) fn cuda_devices_cancel(cancel: &AtomicBool) -> Option<Vec<Value>> {
    parse_devices(&smi(
        &[
            "--query-gpu=uuid,name,memory.total,memory.free,pci.bus_id",
            "--format=csv,noheader,nounits",
        ],
        cancel,
    )?)
}

pub(crate) fn process_memory(pid: u32, id: &str, cancel: &AtomicBool) -> Option<u64> {
    let output = smi(
        &[
            "--query-compute-apps=gpu_uuid,pid,used_gpu_memory",
            "--format=csv,noheader,nounits",
        ],
        cancel,
    )?;
    memory_for(&output, pid, id)
}

fn memory_for(output: &str, pid: u32, id: &str) -> Option<u64> {
    let mut sum = None;
    for line in output.lines() {
        let mut cols = line.split(',').map(str::trim);
        if cols.next()? != id || cols.next()?.parse::<u32>().ok()? != pid {
            continue;
        }
        let mib = cols.next()?.parse::<u64>().ok()?;
        sum = Some(mib.checked_add(sum.unwrap_or(0))?);
    }
    sum
}

/// Use the same rule for setup estimates and the fresh sample at load time.
pub fn budget(p: &Value, devices: &[Value]) -> Result<Value> {
    let mut cards = devices
        .iter()
        .filter(|g| g["cuda"] == true && g["shared"] != true);
    let g = if p["gpu_id"].is_null() {
        let first = cards.next().ok_or("gpu_unavailable")?;
        if cards.next().is_some() {
            return Err("gpu_selection_required".into());
        }
        first
    } else {
        cards
            .find(|g| g["id"] == p["gpu_id"])
            .ok_or("gpu_unavailable")?
    };
    if !g["id"].as_str().is_some_and(valid_id) {
        return Err("gpu_unavailable".into());
    }
    let total = g["total_mib"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("gpu_telemetry_unavailable")?;
    let free = g["free_mib"]
        .as_u64()
        .filter(|n| *n <= total)
        .ok_or("gpu_telemetry_unavailable")?;
    let reserve = p["reserve_mib"]
        .as_u64()
        .ok_or("invalid_config: reserve_mib")?;
    let target = if p["mode"] == "hybrid" {
        p["vram_target_mib"]
            .as_u64()
            .filter(|n| *n <= total && *n > reserve)
            .ok_or("vram_target_invalid")?
    } else {
        total
    };
    let available = target
        .min(free)
        .checked_sub(reserve)
        .filter(|n| *n > 0)
        .ok_or("vram_reserve_low")?;
    if p["engine"] == "bigmoe" && p["gpu_expert_mib"].as_u64().unwrap_or(0) > available {
        return Err("vram_target_exceeded".into());
    }
    Ok(
        json!({"gpu_id":g["id"],"gpu_name":g["name"],"vram_total_mib":total,
        "vram_free_mib":free,"vram_budget_mib":available,"reserve_mib":reserve}),
    )
}

pub(crate) fn guard(status: &Value, profile: &Value) -> Result<()> {
    if profile["mode"] == "cpu" {
        return Ok(());
    }
    if profile["mode"] == "hybrid"
        && status["peak_vram_mib"].as_u64() > profile["vram_target_mib"].as_u64()
    {
        return Err("vram_target_exceeded".into());
    }
    let free = status["vram_free_mib"]
        .as_u64()
        .ok_or("gpu_telemetry_unavailable")?;
    if free
        < profile["reserve_mib"]
            .as_u64()
            .ok_or("invalid_config: reserve_mib")?
    {
        return Err("vram_reserve_low".into());
    }
    if !status["vram_mib"].is_u64() {
        return Err("gpu_telemetry_unavailable".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const GPU: &str = "GPU-12345678-1111-2222-3333-456789012345";
    const SECOND: &str = "GPU-12345678-0000-2222-3333-456789012345";
    fn profile() -> Value {
        json!({"engine":"native","mode":"hybrid","reserve_mib":384,"vram_target_mib":10240})
    }
    fn cards() -> Vec<Value> {
        parse_devices(&format!("{GPU}, GPU, 24576, 16384, 00000000:08:00.0\n{SECOND}, GPU, 16384, 8192, 00000000:22:00.0")).unwrap()
    }
    #[test]
    fn exact_selected_card_and_pid() {
        let cards = cards();
        let mut p = profile();
        assert_eq!(cards[0]["pci"], "0000:08:00.0");
        assert_eq!(budget(&p, &cards).unwrap_err(), "gpu_selection_required");
        assert_eq!(budget(&p, &cards[..1]).unwrap()["vram_budget_mib"], 9856);
        p["gpu_id"] = json!(SECOND);
        assert_eq!(budget(&p, &cards).unwrap()["vram_budget_mib"], 7808);
        assert_eq!(budget(&p, &cards[..1]).unwrap_err(), "gpu_unavailable");
        let text = format!("{GPU}, 1, 200\n{SECOND}, 1, 500\n{SECOND}, 2, 700");
        assert_eq!(memory_for(&text, 1, SECOND), Some(500));
        assert_eq!(memory_for(&text, 3, SECOND), None);
        assert_eq!(memory_for(&format!("{GPU}, 1, [N/A]"), 1, GPU), None);
    }
    #[test]
    fn telemetry_reserve_capacity_and_peak() {
        let mut cards = cards();
        cards.truncate(1);
        let mut p = profile();
        for (free, error) in [
            (json!(300), "vram_reserve_low"),
            (json!(384), "vram_reserve_low"),
            (Value::Null, "gpu_telemetry_unavailable"),
            (json!(50000), "gpu_telemetry_unavailable"),
        ] {
            cards[0]["free_mib"] = free;
            assert_eq!(budget(&p, &cards).unwrap_err(), error);
        }
        cards[0]["free_mib"] = json!(600);
        p["vram_target_mib"] = json!(24577);
        assert_eq!(budget(&p, &cards).unwrap_err(), "vram_target_invalid");
        p["mode"] = json!("auto");
        assert_eq!(budget(&p, &cards).unwrap()["vram_budget_mib"], 216);
        let mut status = json!({"vram_free_mib":300,"vram_mib":99});
        assert_eq!(guard(&status, &p).unwrap_err(), "vram_reserve_low");
        status["vram_free_mib"] = json!(384);
        guard(&status, &p).unwrap();
        status["vram_mib"] = Value::Null;
        assert_eq!(guard(&status, &p).unwrap_err(), "gpu_telemetry_unavailable");
        status["peak_vram_mib"] = json!(10241);
        assert_eq!(
            guard(&status, &profile()).unwrap_err(),
            "vram_target_exceeded"
        );
        guard(&status, &json!({"mode":"cpu"})).unwrap();
    }
}
