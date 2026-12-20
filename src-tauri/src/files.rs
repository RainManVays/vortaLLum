//! Local file picks are proposals. Re-open each file without following symlinks
//! and verify its digest when the user confirms the preview.
use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    os::unix::{fs::MetadataExt, io::AsRawFd},
    path::{Component, Path, PathBuf},
    process::Command,
};
use url::Url;

type Reply<T = Value> = Result<T, String>;
const MIB: usize = 1024 * 1024;
const MAX_FILES: usize = 500;
const MAX_HISTORY: usize = 32 * MIB;
type Upload = (String, String, Vec<u8>);

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn local(raw: &str) -> Reply<PathBuf> {
    let p = if raw.starts_with("file:") {
        let url = Url::parse(raw).map_err(|_| "invalid_path")?;
        if url.query().is_some() || url.fragment().is_some() {
            return Err("invalid_path".into());
        }
        url.to_file_path().map_err(|_| "invalid_path")?
    } else {
        PathBuf::from(raw)
    };
    let s = p.to_str().ok_or("invalid_path")?;
    if !p.is_absolute()
        || p.parent().is_none()
        || s.len() > 4096
        || s.chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        || p.components().any(|c| c == Component::ParentDir)
        || ["/dev", "/proc", "/sys"].iter().any(|d| p.starts_with(d))
    {
        return Err("invalid_path".into());
    }
    Ok(p.components().collect())
}
fn visible(p: &Path) -> Reply<()> {
    for part in p.iter() {
        let name = part.to_str().ok_or("invalid_path")?.to_ascii_lowercase();
        if name.starts_with('.') || matches!(&*name, "node_modules" | "target" | "__pycache__") {
            return Err("hidden".into());
        }
        if [
            "id_rsa",
            "id_ed25519",
            "id_ecdsa",
            "credentials",
            "secrets",
            "secret.",
            "token.",
            "private_key",
            "shadow",
        ]
        .iter()
        .any(|s| name.starts_with(s))
            || [
                ".pem", ".key", ".p12", ".pfx", ".env", ".kdbx", ".sqlite", ".sqlite3", ".db",
            ]
            .iter()
            .any(|s| name.ends_with(s))
        {
            return Err("secret".into());
        }
    }
    Ok(())
}
fn open(p: &Path) -> Reply<File> {
    openat2(
        CWD,
        p,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .map(File::from)
    .map_err(|e| {
        if e == rustix::io::Errno::LOOP {
            "symlink".into()
        } else {
            "unreadable".into()
        }
    })
}
fn content(f: File, limit: usize) -> Reply<Vec<u8>> {
    let meta = f.metadata().map_err(|_| "unreadable")?;
    if !meta.is_file() {
        return Err("unsupported".into());
    }
    if meta.len() > limit as u64 {
        return Err("too_large".into());
    }
    let mut bytes = Vec::new();
    f.take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "unreadable")?;
    if bytes.len() > limit {
        return Err("too_large".into());
    }
    Ok(bytes)
}
fn mime(bytes: &[u8]) -> Reply<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok("image/png");
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Ok("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok("image/gif");
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Ok("image/webp");
    }
    if bytes.is_empty() || bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
        return Err("unsupported".into());
    }
    if bytes.len() > MIB {
        return Err("too_large".into());
    }
    Ok("text/plain")
}

fn video(p: &Path) -> bool {
    p.extension().and_then(|v| v.to_str()).is_some_and(|ext| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "mp4" | "m4v" | "mov" | "mkv" | "avi" | "webm"
        )
    })
}

// Pin the file by inode and change time. Reading a multi-hour recording in
// full merely to offer a frame picker would block the preview.
fn video_stamp(meta: &fs::Metadata) -> String {
    digest(
        format!(
            "{}:{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.ctime(),
            meta.ctime_nsec()
        )
        .as_bytes(),
    )
}

pub fn preview(paths: &Value) -> Reply {
    let mut todo = VecDeque::new();
    let mut seen = HashSet::new();
    let mut files = vec![];
    let mut skipped = vec![];
    let mut truncated = false;
    let mut count = 0;
    for raw in paths.as_array().ok_or("invalid_path")? {
        if todo.len() + skipped.len() >= MAX_FILES {
            truncated = true;
            break;
        }
        let raw = raw.as_str().ok_or("invalid_path")?;
        match local(raw) {
            Ok(p) => todo.push_back((p, 0)),
            Err(e) => skipped.push(json!({"path":raw,"reason":e})),
        }
    }
    let mut visited = todo.len();
    while let Some((p, depth)) = todo.pop_front() {
        if count >= MAX_FILES {
            truncated = true;
            break;
        }
        let result = (|| -> Reply<()> {
            visible(&p)?;
            let fd = open(&p)?;
            let meta = fd.metadata().map_err(|_| "unreadable")?;
            if !seen.insert((meta.dev(), meta.ino())) {
                return Err("duplicate".into());
            }
            if meta.is_dir() {
                if depth >= 24 {
                    truncated = true;
                    return Err("too_large".into());
                }
                let entries = fs::read_dir(format!("/proc/self/fd/{}", fd.as_raw_fd()))
                    .map_err(|_| "unreadable")?;
                let mut children = vec![];
                for item in entries {
                    if visited >= 5000 {
                        truncated = true;
                        break;
                    }
                    visited += 1;
                    let name = item.map_err(|_| "unreadable")?.file_name();
                    let child = p.join(name);
                    if child.to_str().is_none_or(|s| local(s).is_err()) {
                        skipped
                            .push(json!({"path":child.to_string_lossy(),"reason":"invalid_path"}));
                    } else {
                        children.push((child, depth + 1))
                    }
                }
                children.sort_unstable();
                todo.extend(children);
            } else {
                count += 1;
                if video(&p) && meta.is_file() {
                    files.push(json!({"path":p,"from_folder":depth>0,"name":p.file_name().unwrap().to_str(),"bytes":meta.len(),"mime":"video/frames","hash":video_stamp(&meta)}));
                    return Ok(());
                }
                let bytes = content(fd, 8 * MIB)?;
                let kind = mime(&bytes)?;
                files.push(json!({"path":p,"from_folder":depth>0,"name":p.file_name().unwrap().to_str(),"bytes":bytes.len(),"mime":kind,"hash":digest(&bytes)}));
            }
            Ok(())
        })();
        if let Err(reason) = result {
            skipped.push(json!({"path":p,"reason":reason}))
        }
    }
    Ok(json!({"files":files,"skipped":skipped,"truncated":truncated}))
}

pub fn uploads(list: &Value) -> Reply<Vec<Upload>> {
    let files = list
        .as_array()
        .filter(|v| (1..=16).contains(&v.len()))
        .ok_or("attachment_limit")?;
    let mut total = 0;
    let mut out = vec![];
    for file in files {
        let p = local(file["path"].as_str().ok_or("invalid_path")?)?;
        visible(&p)?;
        if video(&p) {
            let fd = open(&p)?;
            let stamp = || -> Reply<String> {
                let m = fd.metadata().map_err(|_| "unreadable")?;
                if !m.is_file() {
                    return Err("unsupported".into());
                }
                Ok(video_stamp(&m))
            };
            if file["hash"] != stamp()? {
                return Err("file_changed".into());
            }
            let timestamps = file["frames_ms"]
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= 8)
                .ok_or("video_times")?;
            let mut last = None;
            for t in timestamps {
                let ms = t
                    .as_u64()
                    .filter(|v| *v <= 604800000 && last.is_none_or(|n| n < *v))
                    .ok_or("video_times")?;
                last = Some(ms);
                if out.len() >= 16
                    || out
                        .iter()
                        .filter(|f: &&Upload| f.1.starts_with("image/"))
                        .count()
                        >= 8
                {
                    return Err("image_limit".into());
                }
                let bytes = vortallum_agent::video_frame(&fd, ms).map_err(|e| {
                    match e.to_string().as_str() {
                        "video_unavailable" => "video_unavailable",
                        "timeout" => "video_timeout",
                        _ => "video_frame_failed",
                    }
                })?;
                total += bytes.len();
                if total > 16 * MIB {
                    return Err("attachment_limit".into());
                }
                let name = p
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .chars()
                    .take(55)
                    .collect::<String>();
                out.push((
                    format!("{name} @ {}.{:03}s.jpg", ms / 1000, ms % 1000),
                    "image/jpeg".into(),
                    bytes,
                ));
            }
            if file["hash"] != stamp()? {
                return Err("file_changed".into());
            }
            continue;
        }
        let bytes = content(open(&p)?, 8 * MIB)?;
        total += bytes.len();
        if total > 16 * MIB {
            return Err("attachment_limit".into());
        }
        if file["hash"] != digest(&bytes) {
            return Err("file_changed".into());
        }
        out.push((
            p.file_name().unwrap().to_str().unwrap().to_owned(),
            mime(&bytes)?.to_owned(),
            bytes,
        ));
    }
    Ok(out)
}

pub fn load_history(raw: &str) -> Reply<(String, String)> {
    let p = local(raw)?;
    if p.extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("json"))
    {
        return Err("invalid_history".into());
    }
    let data = content(open(&p)?, MAX_HISTORY)?;
    let hash = digest(&data);
    Ok((
        String::from_utf8(data).map_err(|_| "invalid_history")?,
        hash,
    ))
}
pub fn export(raw: &str, format: &str, body: &str, confirmed: Option<&Value>) -> Reply {
    if body.len() > MAX_HISTORY {
        return Err("too_large".into());
    }
    let mut p = local(raw)?;
    let ext = match format {
        "markdown" => "md",
        "json" => "json",
        _ => return Err("invalid_format".into()),
    };
    if p.is_dir() {
        p.push("vortaLLum");
    }
    if p.extension().is_none() {
        p.set_extension(ext);
    }
    if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) {
        return Err("invalid_format".into());
    }
    let parent = p.parent().ok_or("invalid_path")?;
    let dir = open(parent)?;
    if !dir.metadata().is_ok_and(|m| m.is_dir()) {
        return Err("invalid_path".into());
    }
    let pinned = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
    let dest = pinned.join(p.file_name().unwrap());
    let old = match dest.symlink_metadata() {
        Ok(meta) if meta.is_file() => Some(digest(&content(open(&p)?, MAX_HISTORY)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => return Err("invalid_path".into()),
    };
    let plan = json!({"path":p,"bytes":body.len(),"hash":digest(body.as_bytes()),"previous":old,"exists":old.is_some()});
    if let Some(expected) = confirmed {
        if expected != &plan {
            return Err("file_changed".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&pinned).map_err(|_| "storage_full")?;
        tmp.write_all(body.as_bytes())
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|_| "storage_full")?;
        if old.is_some() {
            if Some(digest(&content(open(&p)?, MAX_HISTORY)?)) != old {
                return Err("file_changed".into());
            }
            tmp.persist(&dest).map_err(|_| "export_failed")?;
        } else {
            tmp.persist_noclobber(&dest).map_err(|_| "file_changed")?;
        }
    }
    Ok(plan)
}
pub fn pick(purpose: &str, last: Option<&str>) -> Reply {
    let mut cmd = Command::new("/usr/bin/zenity");
    cmd.arg("--file-selection");
    match purpose {
        "server" => {}
        "attachments" => {
            cmd.args(["--multiple", "--separator=\u{1f}"]);
        }
        "import" => {
            cmd.arg("--file-filter=JSON | *.json *.JSON");
        }
        "markdown" | "json" => {
            cmd.arg("--save");
        }
        "folder" | "attachment_folder" => {
            cmd.arg("--directory");
        }
        _ => return Err("invalid_path".into()),
    }
    if let Some(dir) = last {
        cmd.arg(format!("--filename={dir}/"));
    }
    let out = cmd.output().map_err(|_| "folder_dialog_failed")?;
    if out.status.code() == Some(1) {
        return Ok(if purpose == "attachments" {
            json!([])
        } else {
            Value::Null
        });
    }
    if !out.status.success() {
        return Err("folder_dialog_failed".into());
    }
    let text = String::from_utf8(out.stdout).map_err(|_| "invalid_path")?;
    let raw = text.strip_suffix('\n').unwrap_or(&text);
    if purpose == "attachments" {
        return Ok(json!(raw.split('\u{1f}').collect::<Vec<_>>()));
    }
    Ok(json!(local(raw)?))
}
