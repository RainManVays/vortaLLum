//! Local JSON Lines journal. The application's profile is single-instance.
//! Serialize append and rotation across the inference and IPC threads.
use rustix::fs::{openat, renameat_with, unlinkat, AtFlags, Mode, OFlags, RenameFlags};
use serde_json::{json, Value};
use std::fs::{DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];
const MAX_FILES: usize = 30;

#[derive(Clone, Copy, PartialEq)]
struct Config {
    level: usize,
    bytes: usize,
    files: usize,
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(u128::MAX)
}

fn trace_active_at(config: &Value, now: u128) -> bool {
    config["level"] == "trace"
        && (config["trace_until"].is_null()
            || config["trace_until"]
                .as_u64()
                .is_some_and(|until| now < u128::from(until)))
}

pub(super) fn trace_active(config: &Value) -> bool {
    trace_active_at(config, now_ms())
}

fn parse(config: &Value) -> Result<Option<Config>, String> {
    if config.is_null() {
        return Ok(None);
    }
    let level = LEVELS
        .iter()
        .position(|v| config["level"] == *v)
        .ok_or("invalid_config: logging.level")?;
    let size = config["size_mib"]
        .as_u64()
        .filter(|n| (1..=128).contains(n))
        .ok_or("invalid_config: logging.size_mib")?;
    let files = config["files"]
        .as_u64()
        .filter(|n| (1..=MAX_FILES as u64).contains(n))
        .ok_or("invalid_config: logging.files")?;
    if level == 5 && !config["trace_until"].is_null() {
        config["trace_until"]
            .as_u64()
            .ok_or("invalid_config: logging.trace_until")?;
        if !trace_active(config) {
            return Ok(None);
        }
    }
    Ok((level > 0).then_some(Config {
        level,
        bytes: size as usize * 1024 * 1024,
        files: files as usize,
    }))
}

pub fn defaults() -> Value {
    json!({"level":"info","size_mib":5,"files":3})
}

pub fn validate(config: &Value) -> Result<(), String> {
    parse(config).map(drop)
}

fn private(meta: Metadata, folder: bool) -> io::Result<Metadata> {
    let kind_ok = if folder {
        meta.is_dir()
    } else {
        meta.is_file() && meta.nlink() == 1
    };
    if !kind_ok || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe_log_permissions",
        ));
    }
    Ok(meta)
}

fn open_dir(path: &Path) -> io::Result<File> {
    if let Err(e) = DirBuilder::new().mode(0o700).create(path) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e);
        }
    }
    let folder = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)?;
    private(folder.metadata()?, true)?;
    Ok(folder)
}

pub fn folder(dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join("logs");
    open_dir(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

fn filename(n: usize) -> String {
    if n == 0 {
        "events.jsonl".into()
    } else {
        format!("events.{n}.jsonl")
    }
}

fn existing(folder: &File, n: usize) -> io::Result<Option<u64>> {
    match openat(
        folder,
        filename(n),
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => Ok(Some(private(File::from(fd).metadata()?, false)?.len())),
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn retain(folder: &File, config: Config, rotate: bool) -> io::Result<()> {
    for n in (0..MAX_FILES).rev() {
        let Some(size) = existing(folder, n)? else {
            continue;
        };
        if n + usize::from(rotate) >= config.files || size > config.bytes as u64 {
            unlinkat(folder, filename(n), AtFlags::empty())?;
        } else if rotate {
            renameat_with(
                folder,
                filename(n),
                folder,
                filename(n + 1),
                RenameFlags::NOREPLACE,
            )?;
        }
    }
    Ok(())
}

fn append(folder: &File, config: Config, line: &[u8]) -> io::Result<()> {
    if line.len() + 1 > config.bytes {
        return Err(io::Error::other("log_record_too_large"));
    }
    if existing(folder, 0)?.unwrap_or(0) + line.len() as u64 + 1 > config.bytes as u64 {
        retain(folder, config, true)?;
    }
    let fd = openat(
        folder,
        filename(0),
        OFlags::WRONLY
            | OFlags::CREATE
            | OFlags::APPEND
            | OFlags::NOFOLLOW
            | OFlags::NONBLOCK
            | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?;
    let mut file = File::from(fd);
    private(file.metadata()?, false)?;
    file.write_all(line)?;
    file.write_all(b"\n")
}

fn safe_kind(name: &str) -> &str {
    match name {
        "run.started" | "run.finished" | "run.failed" | "engine.error" | "app.error"
        | "model.state" | "tool.requested" | "tool.result" | "tool.decided" | "tools.selected"
        | "question.requested" | "question.answered" | "settings.applied" | "settings.failed"
        | "metrics.sample" | "agent.round" | "usage.updated" | "message.delta"
        | "reasoning.delta" | "request.sent" | "history" | "request" | "response" | "error"
        | "warn" | "info" | "debug" | "trace" => name,
        _ => "event",
    }
}

fn severity(kind: &str, payload: &Value) -> usize {
    if matches!(
        kind,
        "error" | "app.error" | "engine.error" | "run.failed" | "settings.failed"
    ) || payload["state"] == "error"
        || !payload["error"].is_null()
        || matches!(payload["status"].as_str(), Some("error" | "failed"))
    {
        1
    } else if kind == "warn"
        || payload["decision"] == "deny"
        || matches!(
            payload["status"].as_str(),
            Some("denied" | "cancelled" | "interrupted" | "unknown")
        )
    {
        2
    } else if matches!(
        kind,
        "run.started"
            | "run.finished"
            | "model.state"
            | "tool.result"
            | "settings.applied"
            | "info"
    ) {
        3
    } else if matches!(
        kind,
        "history" | "request" | "response" | "trace" | "message.delta" | "reasoning.delta"
    ) {
        5
    } else {
        4
    }
}

// Allowlist the value domain as well as the field names. In particular,
// rejected model output, command arguments and raw error messages are private.
pub(crate) fn summary(data: &Value, payload: &Value) -> Value {
    let mut safe = json!({});
    for key in ["generation", "seq"] {
        if data[key].is_u64() {
            safe[key] = data[key].clone();
        }
    }
    for key in ["session_id", "run_id"] {
        if let Some(id) = data[key]
            .as_str()
            .and_then(|v| uuid::Uuid::parse_str(v).ok())
        {
            safe[key] = json!(id.to_string());
        }
    }
    if let Some(code) = payload["error"].as_str().and_then(|e| e.split(':').next()) {
        safe["error_code"] = json!(match code {
            "runtime_missing"
            | "runtime_changed"
            | "empty_reply"
            | "reasoning_limit"
            | "streaming_declined"
            | "streaming_unconfirmed"
            | "not_ready"
            | "out_of_memory"
            | "gpu_unavailable"
            | "gpu_telemetry_unavailable"
            | "vram_reserve_low"
            | "vram_target_exceeded"
            | "invalid_config"
            | "unsupported_capability"
            | "context_full"
            | "server_killed_possible_oom"
            | "ram_limit_possible_oom"
            | "ram_limit_unavailable"
            | "missing_part"
            | "unauthorized"
            | "engine_error"
            | "load_failed"
            | "busy"
            | "outside_models_dir"
            | "timeout"
            | "cancelled" => code,
            _ => "other",
        });
    }
    for key in ["state", "status", "engine", "mode", "decision"] {
        if matches!(
            payload[key].as_str(),
            Some(
                "ready"
                    | "loading"
                    | "planning"
                    | "empty"
                    | "error"
                    | "failed"
                    | "completed"
                    | "cancelled"
                    | "unknown"
                    | "interrupted"
                    | "denied"
                    | "ok"
                    | "skipped"
                    | "native"
                    | "bigmoe"
                    | "demo"
                    | "cpu"
                    | "hybrid"
                    | "auto"
                    | "allow_once"
                    | "allow_always"
                    | "allow_all"
                    | "saved"
                    | "approve"
                    | "full"
                    | "host"
                    | "deny"
                    | "read"
            )
        ) {
            safe[key] = payload[key].clone();
        }
    }
    for key in [
        "duration_ms",
        "ram_mib",
        "ram_limit_mib",
        "ram_charged_mib",
        "vram_mib",
        "peak_vram_mib",
        "prompt_tokens",
        "completion_tokens",
        "total_tokens",
        "n_ctx",
    ] {
        if payload[key].is_u64() {
            safe[key] = payload[key].clone();
        }
    }
    safe
}

fn sanitize_credentials(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(sanitize_credentials),
        Value::Object(map) => {
            for (k, v) in map {
                match k.to_ascii_lowercase().as_str() {
                    "authorization"
                    | "proxy-authorization"
                    | "api_key"
                    | "x-api-key"
                    | "api-key"
                    | "apikey"
                    | "token"
                    | "private_token"
                    | "private-token"
                    | "x-auth-token"
                    | "password"
                    | "client_secret"
                    | "access_token"
                    | "refresh_token"
                    | "cookie"
                    | "set-cookie" => *v = json!("[redacted]"),
                    _ => sanitize_credentials(v),
                }
            }
        }
        _ => (),
    }
}

struct Writer {
    seq: u64,
    retention: Option<(PathBuf, Config)>,
}

static WRITER: Mutex<Writer> = Mutex::new(Writer {
    seq: 0,
    retention: None,
});

fn write(dir: &Path, config: Config, name: &str, data: &Value, level: usize) -> io::Result<()> {
    let mut writer = WRITER
        .lock()
        .map_err(|_| io::Error::other("journal_unavailable"))?;
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    writer.seq += 1;
    let path = dir.join("logs");
    let folder = open_dir(&path)?;
    if writer
        .retention
        .as_ref()
        .is_none_or(|(last, cfg)| last != &path || cfg != &config)
    {
        retain(&folder, config, false)?;
        writer.retention = Some((path, config));
    }
    let mut record =
        json!({"at_ms":at,"journal_seq":writer.seq,"level":LEVELS[level],"event":name});
    // TRACE opts into conversation content. Diagnostics, including server
    // banners and free-form errors, always use the same restricted summary.
    let trace = config.level == 5
        && matches!(
            name,
            "history"
                | "request"
                | "response"
                | "message.delta"
                | "reasoning.delta"
                | "tool.requested"
                | "tool.result"
                | "tool.decided"
                | "tools.selected"
                | "question.requested"
                | "question.answered"
        );
    record["data"] = if trace {
        let mut value = data.clone();
        sanitize_credentials(&mut value);
        value
    } else {
        summary(data, data.get("payload").unwrap_or(data))
    };
    let line = serde_json::to_string(&record)?;
    if line.len() < config.bytes {
        return append(&folder, config, line.as_bytes());
    }

    // Oversized TRACE records remain JSON Lines. Reassemble the ordered
    // chunks by concatenating text for the same record_id before decoding.
    let id = uuid::Uuid::new_v4().to_string();
    let mut tail = line.as_str();
    let mut index = 0;
    while !tail.is_empty() {
        let mut n = tail.len().min(config.bytes / 2 - 512);
        while !tail.is_char_boundary(n) {
            n -= 1;
        }
        let (chunk, rest) = tail.split_at(n);
        let fragment = json!({"at_ms":at,"journal_seq":writer.seq,"event":"fragment","record_id":id,"index":index,"last":rest.is_empty(),"text":chunk});
        append(&folder, config, &serde_json::to_vec(&fragment)?)?;
        tail = rest;
        index += 1;
    }
    Ok(())
}

pub fn event(dir: &Path, config: &Value, name: &str, data: &Value) -> Result<(), String> {
    let Some(config) = parse(config)? else {
        return Ok(());
    };
    let raw = if name == "event" {
        data["kind"].as_str().unwrap_or(name)
    } else {
        name
    };
    let kind = safe_kind(raw);
    let level = severity(kind, data.get("payload").unwrap_or(data));
    if level > config.level {
        return Ok(());
    }
    write(dir, config, kind, data, level).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn cfg(level: &str, files: usize) -> Value {
        json!({"level":level,"size_mib":1,"files":files})
    }

    fn lines(path: &Path) -> Vec<Value> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn temporary_trace_expires_even_inside_an_open_turn() {
        let mut config = cfg("trace", 1);
        config["trace_until"] = json!(1000);
        assert!(trace_active_at(&config, 999));
        assert!(!trace_active_at(&config, 1000));
        let dir = tempfile::tempdir().unwrap();
        event(dir.path(), &config, "request", &json!({"text":"test"})).unwrap();
        assert!(!dir.path().join("logs").exists());
    }

    #[test]
    fn disabled_and_filtered_logging_create_nothing() {
        let d = tempfile::tempdir().unwrap();
        for config in [Value::Null, cfg("off", 1), cfg("warn", 1)] {
            event(d.path(), &config, "run.started", &json!({})).unwrap();
        }
        assert!(!d.path().join("logs").exists());
        for bad in [
            cfg("trace", 0),
            cfg("trace", 31),
            cfg("verbose", 1),
            json!({"level":"debug","size_mib":1.5,"files":1}),
            json!({"level":"error","size_mib":129,"files":1}),
        ] {
            assert!(validate(&bad).is_err());
        }
    }

    #[test]
    fn safe_levels_copy_only_known_fields_and_known_values() {
        let d = tempfile::tempdir().unwrap();
        let data = json!({"kind":"run.finished","run_id":"credential","session_id":uuid::Uuid::new_v4().to_string(),
           "seq":42,"generation":2,"payload":{"prompt_tokens":12,"state":"credential","status":"failed",
           "error":"credential","text":"credential","workspace":"/credential","arguments":{"api_key":"credential"}}});
        for level in ["error", "warn", "info", "debug"] {
            event(d.path(), &cfg(level, 2), "event", &data).unwrap();
        }
        event(
            d.path(),
            &cfg("debug", 2),
            "credential",
            &json!({"state":"credential"}),
        )
        .unwrap();
        let path = folder(d.path()).unwrap().join(filename(0));
        let records = lines(&path);
        assert_eq!(records.len(), 5);
        assert!(!fs::read_to_string(&path).unwrap().contains("credential"));
        let first = &records[0];
        assert_eq!(first["event"], "run.finished");
        assert_eq!(first["level"], "error");
        assert_eq!(first["data"]["session_id"], data["session_id"]);
        assert_eq!(first["data"]["seq"], 42);
        assert_eq!(first["data"]["prompt_tokens"], 12);
        assert_eq!(first["data"]["status"], "failed");
    }

    #[test]
    fn trace_keeps_private_content_and_removes_transport_credentials() {
        let d = tempfile::tempdir().unwrap();
        let data = json!({"seq":7,"session_id":"chat-id","run_id":"turn-id",
            "messages":[{"role":"system","content":"private prompt"},{"role":"tool","content":"private output"}],
            "headers":{"Authorization":"Bearer secret","X-Api-Key":"secret"},
            "nested":[{"private_token":"secret","token":"secret","ApiKey":"secret"}]});
        event(d.path(), &cfg("trace", 5), "request", &data).unwrap();
        let path = folder(d.path()).unwrap();
        let file = path.join(filename(0));
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let line = &lines(&file)[0];
        assert!(line["at_ms"].is_u64());
        assert_eq!(line["data"]["messages"], data["messages"]);
        assert_eq!(line["data"]["run_id"], "turn-id");
        assert!(!line.to_string().contains("secret"));
    }

    #[test]
    fn rotation_limits_total_files_and_size_including_oversize_unicode_events() {
        let d = tempfile::tempdir().unwrap();
        let value = json!({"text":"русский 🚀".repeat(90000)});
        event(d.path(), &cfg("trace", 8), "request", &value).unwrap();
        let path = folder(d.path()).unwrap();
        let mut chunks = Vec::new();
        for file in fs::read_dir(&path).unwrap() {
            let item = file.unwrap();
            assert!(item.metadata().unwrap().len() <= 1024 * 1024);
            chunks.extend(lines(&item.path()));
        }
        chunks.sort_by_key(|v| v["index"].as_u64().unwrap());
        assert!(chunks.len() > 1);
        assert_eq!(chunks.last().unwrap()["last"], true);
        let text = chunks
            .iter()
            .map(|c| c["text"].as_str().unwrap())
            .collect::<String>();
        let reconstructed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(reconstructed["data"], value);
        for n in 1..=4 {
            event(
                d.path(),
                &cfg("trace", 2),
                "request",
                &json!({"n":n,"text":"x".repeat(600000)}),
            )
            .unwrap();
        }
        assert_eq!(fs::read_dir(&path).unwrap().count(), 2);
        assert_eq!(lines(&path.join(filename(0)))[0]["data"]["n"], 4);
        assert_eq!(lines(&path.join(filename(1)))[0]["data"]["n"], 3);
        event(d.path(), &cfg("trace", 1), "end", &json!({})).unwrap();
        assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
    }

    #[test]
    fn concurrent_callbacks_keep_whole_ordered_json_lines() {
        let d = tempfile::tempdir().unwrap();
        let config = cfg("trace", 2);
        std::thread::scope(|scope| {
            for worker in 0..4 {
                let dir = d.path();
                let config = &config;
                scope.spawn(move || {
                    for seq in 0..20 {
                        event(
                            dir,
                            config,
                            "message.delta",
                            &json!({"run_id":worker,"seq":seq,"text":"часть ответа"}),
                        )
                        .unwrap();
                    }
                });
            }
        });
        let items = lines(&folder(d.path()).unwrap().join(filename(0)));
        assert_eq!(items.len(), 80);
        assert!(items.windows(2).all(|pair| {
            pair[0]["journal_seq"].as_u64().unwrap() < pair[1]["journal_seq"].as_u64().unwrap()
        }));
        for worker in 0..4 {
            let seq: Vec<_> = items
                .iter()
                .filter(|v| v["data"]["run_id"] == worker)
                .map(|v| v["data"]["seq"].as_u64().unwrap())
                .collect();
            assert_eq!(seq, (0..20).collect::<Vec<_>>());
        }
    }

    #[test]
    fn refuse_symlink_hardlink_and_public_directory() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("logs");
        let victim = d.path().join("victim");
        fs::write(&victim, "untouched").unwrap();
        fs::set_permissions(&victim, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(d.path(), &root).unwrap();
        assert!(folder(d.path()).is_err());
        fs::remove_file(&root).unwrap();
        let file = folder(d.path()).unwrap().join(filename(0));
        symlink(&victim, &file).unwrap();
        let log = || {
            event(
                d.path(),
                &cfg("trace", 2),
                "request",
                &json!({"secret":"test"}),
            )
        };
        assert!(log().is_err());
        fs::remove_file(&file).unwrap();
        fs::hard_link(&victim, &file).unwrap();
        assert!(log().is_err());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(folder(d.path()).is_err());
    }
}
