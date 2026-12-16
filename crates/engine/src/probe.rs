use crate::{
    process::{self, Server},
    Metrics, Result, Session,
};
use serde_json::{json, Value};
use std::{path::Path, sync::atomic::AtomicBool};

fn bmoe_devices(file: &Path, gpu: Option<&str>) -> Result<(bool, bool)> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    // The isolated, empty scan directory is mandatory for a capability probe.
    let p = json!({"server":file,"engine":"bigmoe","model":dir.path().join("unused"),"models_root":dir.path()});
    let server = Server::start(&p, gpu)?;
    let metrics = Metrics::new(server.api.pid, None);
    let mut session = Session {
        server,
        metrics,
        profile: p,
        details: Value::Null,
    };
    let cancel = AtomicBool::new(false);
    session.connect(&cancel)?;
    let api = &session.server.api;
    let info = api.json("GET /api/info", Value::Null, &cancel)?;
    if info["state"] != "empty" {
        return Err("probe_failed".into());
    }
    let params = api.json("GET /api/params", Value::Null, &cancel)?;
    let items = params.as_array().ok_or("probe_failed")?;
    for required in ["model", "threads", "ctx-size", "gpu-layers", "moe-stream"] {
        if !items.iter().any(|row| row["key"] == required) {
            return Err(format!("unsupported_capability: {required}"));
        }
    }
    let cuda = items
        .iter()
        .filter(|row| row["key"] == "devices" || row["key"] == "prefill-device")
        .flat_map(|row| row["choices"].as_array().into_iter().flatten())
        .any(|choice| choice["value"] == "CUDA0");
    Ok((cuda, info["planner_available"] == true))
}

pub fn probe_server(engine: &str, path: &Path, devices: &[Value]) -> Result<Value> {
    use std::os::unix::fs::PermissionsExt;
    let native = match engine {
        "native" => true,
        "bigmoe" => false,
        _ => return Err("invalid_config: engine".into()),
    };
    let expected = if native {
        "llama-server"
    } else {
        "bmoe-server"
    };
    if !path.is_absolute() || !path.is_file() || path.file_name() != Some(expected.as_ref()) {
        return Err(format!("runtime_missing: {expected}"));
    }
    let metadata = path.metadata().map_err(|e| e.to_string())?;
    if metadata.permissions().mode() & 0o111 == 0 {
        return Err("runtime_not_executable".into());
    }
    let output = process::capture(path, &["--version"], Some(""), 5)?;
    let version = output
        .lines()
        .find_map(|line| {
            let v = if native {
                line.trim().strip_prefix("version:")?.trim()
            } else {
                line.trim()
            };
            (v.starts_with(|c: char| c.is_ascii_digit()) && v.len() <= 150).then_some(v)
        })
        .ok_or("runtime_version_unavailable")?;
    let patched = if native {
        let help = process::capture(path, &["--help"], Some(""), 5)?;
        if ![
            "--api-key-file",
            "--offline",
            "--no-webui",
            "--list-devices",
            "--alias",
        ]
        .iter()
        .all(|arg| help.contains(arg))
        {
            return Err("unsupported_capability: server".into());
        }
        process::budget_build(path)?
    } else {
        bmoe_devices(path, None)?;
        false
    };
    let mut compatible = Vec::new();
    let mut auto = !patched;
    for gpu in devices.iter().filter(|g| g["cuda"] == true) {
        let Some(id) = gpu["id"].as_str().filter(|id| crate::devices::valid_id(id)) else {
            continue;
        };
        let available = if native {
            process::capture(path, &["--list-devices"], Some(id), 8)
                .is_ok_and(|s| s.lines().any(|l| l.trim().starts_with("CUDA0:")))
        } else {
            let (cuda, planner) = bmoe_devices(path, Some(id)).unwrap_or_default();
            if cuda {
                auto &= planner;
            }
            cuda
        };
        if available {
            compatible.push(id);
        }
    }
    Ok(json!({"version":version,"cpu":true,"gpu_ids":compatible,
        "hybrid":!compatible.is_empty() && (!native||patched),"auto":!compatible.is_empty() && auto}))
}
