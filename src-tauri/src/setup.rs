//! Private, resumable first-run state. The IPC caller supplies draft inputs
//! only. Passed steps, device capabilities and engine checksums belong here.
use crate::{catalog, hardware};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

type Reply = Result<Value, String>;
const FILE: &str = "setup.json";
const MAX_STATE: u64 = 32 << 20;
static SETUP: Mutex<()> = Mutex::new(());

fn paths(root: &Path) -> Value {
    let mut paths = json!({"native":{},"bigmoe":{}});
    for (mode, sub) in [
        ("cpu", "native-cpu"),
        ("hybrid", "native-budget"),
        ("auto", "native-cuda"),
    ] {
        paths["native"][mode] = json!(root.join("runtime").join(sub).join("llama-server"));
    }
    let installed = fs::read(root.join("seed/installed.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .unwrap_or_default();
    for mode in ["cpu", "auto", "hybrid"] {
        let key = if mode == "cpu" { "cpu" } else { "cuda" };
        let path = installed["root"]
            .as_str()
            .zip(installed["servers"][key].as_str())
            .map(|(base, file)| Path::new(base).join(file))
            .unwrap_or_else(|| root.join(format!("runtime/bigmoe-{key}/bin/bmoe-server")));
        paths["bigmoe"][mode] = json!(path);
    }
    paths
}

fn read(dir: &Path) -> Reply {
    let path = dir.join(FILE);
    let bytes = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(mut f) => {
            use std::io::Read;
            let mut b = Vec::new();
            if !f
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= MAX_STATE)
            {
                return Err("setup_invalid".into());
            }
            (&mut f)
                .take(MAX_STATE + 1)
                .read_to_end(&mut b)
                .map_err(|e| e.to_string())?;
            if b.len() as u64 > MAX_STATE {
                return Err("setup_invalid".into());
            }
            b
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(e) => return Err(format!("setup_read: {e}")),
    };
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(|v| {
            v["version"] == 1
                && v["complete"].is_boolean()
                && v["settings"].is_object()
                && (v["servers"].is_null()
                    || v["servers"]
                        .as_object()
                        .is_some_and(|map| map.values().all(Value::is_object)))
                && v["checked"].as_u64().is_some_and(|s| s <= 4)
        })
        .ok_or_else(|| "setup_invalid".into())
}

fn write(dir: &Path, value: &Value) -> Result<(), String> {
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    // Never commit a state that the next launch would reject. Buffering
    // also avoids issuing a write syscall for each field of the catalog.
    {
        let mut writer = std::io::BufWriter::new(&mut tmp);
        serde_json::to_writer(&mut writer, value).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    if tmp.as_file().metadata().map_err(|e| e.to_string())?.len() > MAX_STATE {
        return Err("setup_invalid".into());
    }
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(dir.join(FILE)).map_err(|e| e.to_string())?;
    Ok(())
}

fn draft(root: &Path, dir: &Path) -> Reply {
    let mut state = read(dir)?;
    if state.is_null() {
        let mut defaults = catalog::defaults(root);
        defaults["threads"] = json!(hardware::logical_cpus());
        state = json!({"version":1,"complete":false,"checked":0,"settings":defaults,
            "server":null,"hw":null,"probe":null,"models":[],"estimate":null,"error":null});
    }
    state["paths"] = paths(root);
    for engine in ["native", "bigmoe"] {
        for mode in ["cpu", "auto", "hybrid"] {
            if let Some(path) = state["servers"][engine][mode]["server"].as_str() {
                state["paths"][engine][mode] = json!(path);
            }
        }
    }
    Ok(state)
}

/// Explicit --setup for a previously configured desktop, e.g. after a server upgrade.
pub(crate) fn restart(root: &Path, dir: &Path, current: &Value) -> Result<(), String> {
    let _guard = SETUP.lock().map_err(|_| "setup_busy")?;
    let mut previous = draft(root, dir)?;
    if previous["complete"] == true {
        remember_server(&mut previous);
    }
    let mut clean = catalog::defaults(root);
    for key in [
        "locale",
        "theme",
        "engine",
        "mode",
        "preset",
        "models_root",
        "threads",
        "threads_auto",
        "context",
        "max_tokens",
        "gpu_id",
        "vram_target_mib",
        "reserve_mib",
        "ram_limit_mib",
    ] {
        if let Some(value) = current.get(key) {
            clean[key] = value.clone();
        }
    }
    if clean["engine"] == "demo" {
        clean["engine"] = json!("native");
        clean["mode"] = json!("cpu");
    }
    if clean["engine"] != previous["settings"]["engine"] {
        previous["server"] = Value::Null;
    }
    previous["settings"] = clean;
    previous["complete"] = json!(false);
    previous["error"] = Value::Null;
    back_to(&mut previous, 0);
    write(dir, &previous)
}

fn server_file(s: &Value) -> Option<&str> {
    let engine = s["settings"]["engine"].as_str()?;
    let mode = s["settings"]["mode"].as_str().unwrap_or("cpu");
    s["server"]
        .as_str()
        .or_else(|| s["paths"][engine][mode].as_str())
}

// Passive hints only. These observations neither advance the wizard nor
// persist as verification results. Step two still hashes and probes the file.
fn with_path_hints(mut state: Value) -> Value {
    if state["complete"] != true {
        let found = |path: &str, check: fn(&Path) -> bool| {
            let path = Path::new(path);
            path.is_absolute() && check(path)
        };
        state["found"] = json!({
            "server": server_file(&state).filter(|path| found(path, Path::is_file)),
            "folder": state["settings"]["models_root"].as_str().filter(|path| found(path, Path::is_dir)),
        });
    }
    state
}

pub(crate) fn state(root: &Path, dir: &Path) -> Reply {
    let _guard = SETUP.lock().map_err(|_| "setup_busy")?;
    draft(root, dir).map(with_path_hints)
}

fn digest(path: &Path) -> Result<String, String> {
    if !path.is_absolute() || !path.is_file() {
        return Err("runtime_missing".into());
    }
    let mut sha = Sha256::new();
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    std::io::copy(&mut f, &mut sha).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", sha.finalize()))
}

fn verified_path(s: &Value) -> Result<PathBuf, String> {
    let path = PathBuf::from(s["server"].as_str().ok_or("runtime_missing")?);
    if digest(&path)? != s["sha256"] {
        return Err("runtime_changed".into());
    }
    Ok(path)
}

pub(crate) fn server(dir: &Path, engine: &str, mode: &str) -> Result<Option<PathBuf>, String> {
    let s = read(dir)?;
    if s["complete"] == true && s["servers"][engine][mode].is_object() {
        return verified_path(&s["servers"][engine][mode]).map(Some);
    }
    if s["complete"] == true
        && s["settings"]["engine"] == engine
        && s["probe"][mode] == true
        && engine != "demo"
    {
        return verified_path(&s).map(Some);
    }
    Ok(None)
}

// Standalone installations have no development catalog. Re-running the
// wizard for a second engine must preserve previous verified executables.
fn remember_server(s: &mut Value) {
    let Some(engine) = s["settings"]["engine"].as_str().map(str::to_owned) else {
        return;
    };
    if !matches!(engine.as_str(), "native" | "bigmoe") {
        return;
    }
    let selected = s["settings"]["mode"].clone();
    let verified = json!({"server":s["server"],"sha256":s["sha256"]});
    for mode in ["cpu", "auto", "hybrid"] {
        if s["probe"][mode] == true && (selected == mode || s["servers"][&engine][mode].is_null()) {
            s["servers"][&engine][mode] = verified.clone();
        }
    }
}

fn back_to(s: &mut Value, passed: u64) {
    if passed < 4 {
        s["estimate"] = Value::Null;
    }
    if passed < 3 {
        s["models"] = json!([]);
    }
    if passed < 2 {
        s["probe"] = Value::Null;
        s["sha256"] = Value::Null;
    }
    if passed < 1 {
        s["hw"] = Value::Null;
    }
    s["checked"] = json!(passed);
}

fn update(root: &Path, dir: &Path, args: &Value) -> Reply {
    let mut s = draft(root, dir)?;
    if s["complete"] == true {
        return Err("setup_complete".into());
    }
    let mut checked = s["checked"].as_u64().unwrap_or(0);
    let settings = &args["settings"];
    if !settings.is_object() {
        return Err("invalid_config: settings".into());
    }
    // Avoid inheriting tool permissions, arbitrary executable paths, prompts,
    // workspace grants or any unchecked fields from the caller.
    for key in [
        "engine",
        "mode",
        "preset",
        "models_root",
        "gpu_id",
        "vram_target_mib",
        "reserve_mib",
        "ram_limit_mib",
        "threads",
        "threads_auto",
        "context",
        "max_tokens",
        "locale",
        "theme",
    ] {
        if let Some(value) = settings.get(key) {
            if !value.is_null() && !value.is_string() && !value.is_u64() && !value.is_boolean()
                || value
                    .as_str()
                    .is_some_and(|t| t.len() > 65536 || t.contains('\0'))
            {
                return Err(format!("invalid_config: {key}"));
            }
            if s["settings"][key] != *value {
                checked = checked.min(match key {
                    "engine" => 1,
                    "models_root" => 2,
                    "locale" | "theme" => 4,
                    _ => 3,
                });
                s["settings"][key] = value.clone();
            }
        }
    }
    if let Some(server) = args.get("server") {
        if !server.is_null()
            && !server
                .as_str()
                .is_some_and(|p| p.len() <= 4096 && !p.contains('\0'))
        {
            return Err("invalid_config: server".into());
        }
        if *server != s["server"] {
            s["server"] = server.clone();
            checked = checked.min(1);
        }
    }
    if !matches!(s["settings"]["engine"].as_str(), Some("native" | "bigmoe")) {
        return Err("invalid_config: engine".into());
    }
    back_to(&mut s, checked);
    s["error"] = Value::Null;
    Ok(s)
}

pub(crate) fn save(root: &Path, dir: &Path, args: &Value) -> Reply {
    let _guard = SETUP.lock().map_err(|_| "setup_busy")?;
    let s = update(root, dir, args)?;
    write(dir, &s)?;
    Ok(s)
}

fn check_engine(s: &mut Value) -> Result<(), String> {
    let engine = s["settings"]["engine"]
        .as_str()
        .ok_or("invalid_config: engine")?
        .to_owned();
    let file = server_file(s).ok_or("runtime_missing")?.to_owned();
    let path = Path::new(&file);
    let hash = digest(path)?;
    let probe = hardware::probe(&engine, &file)?;
    if digest(path)? != hash {
        return Err("runtime_changed".into());
    }
    s["sha256"] = json!(hash);
    s["server"] = json!(file);
    s["probe"] = probe;
    Ok(())
}

fn check_models(root: &Path, s: &mut Value) -> Result<(), String> {
    let path = s["settings"]["models_root"]
        .as_str()
        .ok_or("invalid_config: models_root")?;
    if !Path::new(path).is_absolute() || fs::read_dir(path).is_err() {
        return Err("models_root_unreadable".into());
    }
    let rows = catalog::scan(root, path)?;
    let usable = rows.iter().any(|r| r["available"] == true);
    s["models"] = Value::Array(rows);
    if !usable {
        return Err("models_unavailable".into());
    }
    Ok(())
}

fn check_plan(root: &Path, s: &mut Value) -> Result<(), String> {
    if s["settings"]["threads_auto"] == true {
        s["settings"]["threads"] = json!(hardware::logical_cpus());
    }
    let settings = &s["settings"];
    let row = s["models"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|r| r["id"] == settings["preset"] && r["available"] == true)
        })
        .ok_or("missing_part: preset")?;
    if row["context_train"]
        .as_u64()
        .is_some_and(|n| settings["context"].as_u64().unwrap_or(0) > n)
    {
        return Err("invalid_config: context exceeds context_train".into());
    }
    let size = row["bytes"].as_u64().ok_or("missing_part")?;
    let projector_bytes = crate::vision::chosen(row, settings)
        .and_then(|p| p["bytes"].as_u64())
        .unwrap_or(0);
    {
        let mut values = catalog::defaults(root);
        if let Some(recommendation) = row["recommended"].as_object() {
            values
                .as_object_mut()
                .unwrap()
                .extend(recommendation.clone());
        }
        // Context and response length are explicitly editable in the wizard.
        for key in [
            "thinking",
            "temperature",
            "top_p",
            "top_k",
            "min_p",
            "presence_penalty",
            "repeat_penalty",
            "seed",
        ] {
            s["settings"][key] = values[key].clone();
        }
    }
    let settings = &s["settings"];
    catalog::validate(settings)?;
    let mode = settings["mode"].as_str().ok_or("invalid_config: mode")?;
    if s["probe"][mode] != true {
        return Err("unsupported_capability: mode".into());
    }
    if mode != "cpu" {
        let ids = s["probe"]["gpu_ids"].as_array().ok_or("gpu_unavailable")?;
        if settings["gpu_id"].is_null() {
            if ids.len() != 1 {
                return Err("gpu_selection_required".into());
            }
            s["settings"]["gpu_id"] = ids[0].clone();
        } else if !ids.contains(&settings["gpu_id"]) {
            return Err("gpu_unavailable".into());
        }
    }
    s["hw"] = hardware::snapshot();
    s["estimate"] = hardware::estimate(size, projector_bytes, &s["settings"], &s["hw"]);
    if let Some(error) = s["estimate"]["errors"][0].as_str() {
        return Err(error.to_string());
    }
    Ok(())
}

fn run(root: &Path, s: &mut Value, step: u64) -> Result<(), String> {
    back_to(s, step - 1);
    match step {
        1 => s["hw"] = hardware::snapshot(),
        2 => check_engine(s)?,
        3 => check_models(root, s)?,
        4 => check_plan(root, s)?,
        _ => return Err("invalid_config: step".into()),
    }
    s["checked"] = json!(step);
    Ok(())
}

pub(crate) fn check(root: &Path, dir: &Path, args: &Value) -> Reply {
    let _guard = SETUP.lock().map_err(|_| "setup_busy")?;
    let mut s = update(root, dir, args)?;
    let step = args["step"]
        .as_u64()
        .filter(|n| (1..=4).contains(n))
        .ok_or("invalid_config: step")?;
    if s["checked"].as_u64().unwrap_or(0) + 1 < step {
        s["error"] = json!("setup_order");
    } else if let Err(e) = run(root, &mut s, step) {
        s["error"] = json!(e);
    }
    write(dir, &s)?;
    Ok(with_path_hints(s))
}

pub(crate) fn finish(
    root: &Path,
    dir: &Path,
    args: &Value,
    commit: impl FnOnce(&Value) -> Result<(), String>,
) -> Reply {
    let _guard = SETUP.lock().map_err(|_| "setup_busy")?;
    let mut s = update(root, dir, args)?;
    if s["checked"] != 4 {
        write(dir, &s)?;
        return Err("setup_incomplete".into());
    }
    if let Err(e) = verified_path(&s) {
        back_to(&mut s, 1);
        s["error"] = json!(e);
        write(dir, &s)?;
        return Err(e);
    }
    for step in 1..=4 {
        if let Err(e) = run(root, &mut s, step) {
            s["error"] = json!(e);
            write(dir, &s)?;
            return Err(e);
        }
    }
    commit(&s["settings"])?;
    remember_server(&mut s);
    s["complete"] = json!(true);
    // Drop the transient catalog and inventory after the first launch.
    s["models"] = json!([]);
    s["hw"] = Value::Null;
    write(dir, &s)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resumes_in_order_with_safe_settings_and_commit_gate() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let path = base.join("llama-server");
        use std::os::unix::fs::PermissionsExt;
        fs::write(&path,"#!/bin/sh\necho 'version: 123'\necho '--api-key-file --offline --no-webui --list-devices --alias'\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(base.join("test.gguf"), b"GGUF\x03\0\0\0").unwrap();
        let preset = catalog::scan(base, base.to_str().unwrap()).unwrap()[0]["id"].clone();
        assert!(save(base, base, &json!({"settings":{"engine":"demo"}})).is_err());
        let mut args = json!({"step":4,"server":path,"settings":{"engine":"native","models_root":base,"preset":preset,"agent":true,"workspace":"/tmp","policy":"read","system":"ignored","threads_auto":true,"threads":0},"checked":4});
        assert_eq!(check(base, base, &args).unwrap()["error"], "setup_order");
        assert!(finish(base, base, &args, |_| panic!()).is_err());
        for step in 1..=4 {
            args["step"] = json!(step);
            let result = check(base, base, &args).unwrap();
            assert_eq!(result["error"], Value::Null);
            assert_eq!(state(base, base).unwrap()["checked"], step);
            args["settings"] = result["settings"].clone();
        }
        assert!(finish(base, base, &args, |_| Err("save_failed".into())).is_err());
        assert_eq!(state(base, base).unwrap()["complete"], false);
        let done = finish(base, base, &args, |s| {
            assert_eq!(s["agent"], false);
            assert!(s["workspace"].is_null());
            assert_eq!(s["system"], "");
            assert_eq!(s["policy"], "ask_each");
            assert_eq!(s["threads"], hardware::logical_cpus());
            Ok(())
        })
        .unwrap();
        assert_eq!(done["complete"], true);
        assert!(save(base, base, &args).is_err());
        assert!(server(base, "demo", "cpu").unwrap().is_none());
    }
    #[test]
    fn setup_hints_report_paths_without_running_or_verifying_files() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let executable = base.join("missing");
        let inputs = json!({"settings":{"models_root": base}, "server": executable});
        save(base, base, &inputs).unwrap();
        let absent = state(base, base).unwrap();
        assert_eq!(absent["found"], json!({"folder":base, "server":null}));
        fs::write(&executable, b"not an executable").unwrap();
        let present = state(base, base).unwrap();
        assert_eq!(present["found"]["server"], json!(executable));
        assert_eq!(present["checked"], 0);
        assert!(present["probe"].is_null());
        assert!(read(base).unwrap().get("found").is_none());
    }
    #[test]
    fn changed_input_invalidates_only_dependent_steps() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut s = state(base, base).unwrap();
        s["checked"] = json!(4);
        s["probe"] = json!({"cpu":true});
        s["estimate"] = json!({"ok":true});
        write(base, &s).unwrap();
        for (settings, expected) in [
            (json!({"context":12345}), 3),
            (json!({"models_root":"/other"}), 2),
            (json!({"engine":"bigmoe"}), 1),
        ] {
            let result = save(base, base, &json!({"settings":settings})).unwrap();
            assert_eq!(result["checked"], expected);
            assert!(result["estimate"].is_null());
            assert_eq!(result["probe"].is_null(), expected == 1);
        }
    }
    #[test]
    fn rejects_corrupt_engine_registry() {
        let dir = tempfile::tempdir().unwrap();
        for servers in [json!("x"), json!({"native":false})] {
            write(
                dir.path(),
                &json!({"version":1,"checked":4,"complete":true,
                "settings":{},"servers":servers}),
            )
            .unwrap();
            assert_eq!(read(dir.path()).unwrap_err(), "setup_invalid");
        }
    }

    #[test]
    fn setup_remembers_each_engine_and_rechecks_its_hash() {
        let dir = tempfile::tempdir().unwrap();
        let native = dir.path().join("llama");
        let other = dir.path().join("bigmoe");
        let mut s = state(dir.path(), dir.path()).unwrap();
        for (engine, path) in [("native", &native), ("bigmoe", &other)] {
            fs::write(path, engine).unwrap();
            s["settings"]["engine"] = json!(engine);
            s["settings"]["mode"] = json!("cpu");
            s["server"] = json!(path);
            s["sha256"] = json!(digest(path).unwrap());
            s["probe"] = json!({"cpu":true});
            remember_server(&mut s);
        }
        s["complete"] = true.into();
        write(dir.path(), &s).unwrap();
        assert_eq!(
            server(dir.path(), "native", "cpu").unwrap(),
            Some(native.clone())
        );
        assert_eq!(server(dir.path(), "bigmoe", "cpu").unwrap(), Some(other));
        fs::write(native, "changed").unwrap();
        assert_eq!(
            server(dir.path(), "native", "cpu").unwrap_err(),
            "runtime_changed"
        );
    }

    #[test]
    fn changed_executable_is_rejected_before_another_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("llama-server");
        fs::write(&path, "original").unwrap();
        let mut s = state(dir.path(), dir.path()).unwrap();
        s["complete"] = json!(true);
        s["server"] = json!(path);
        s["sha256"] = json!(digest(&path).unwrap());
        s["probe"] = json!({"cpu":true,"auto":false});
        write(dir.path(), &s).unwrap();
        assert_eq!(
            server(dir.path(), "native", "cpu").unwrap(),
            Some(path.clone())
        );
        assert!(server(dir.path(), "native", "auto").unwrap().is_none());
        fs::write(path, "changed").unwrap();
        assert_eq!(
            server(dir.path(), "native", "cpu").unwrap_err(),
            "runtime_changed"
        );
    }
}
