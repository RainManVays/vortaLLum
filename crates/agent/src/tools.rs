//! Linux-only, descriptor-relative workspace operations. No shell or network access.
use crate::{check_cancel, Result};
use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
use rustix::io::Errno;
use serde_json::{json, Value};
use similar::TextDiff;
use std::collections::HashMap;
use std::fs::{File, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempDir};

pub(crate) const MAX_TEXT: usize = 65536;
pub(crate) const MAX_FILE: usize = 8 * 1024 * 1024;
pub(crate) const PAGE: usize = 8192;

pub fn validate_path(field: &mut Value) -> Result<()> {
    let path = field.as_str().ok_or("invalid_path")?;
    if path.is_empty()
        || path.len() > 4096
        || !Path::new(path).components().all(|p| match p {
            Component::CurDir => true,
            Component::Normal(name) => visible(&name.to_string_lossy()),
            _ => false,
        })
    {
        return Err("permission_denied".into());
    }
    // Equivalent spellings share one path for access checks and denied-action tracking.
    let normalized: PathBuf = Path::new(path)
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();
    *field = if normalized.as_os_str().is_empty() {
        ".".into()
    } else {
        json!(normalized)
    };
    Ok(())
}

pub fn file_pattern(pattern: &str) -> Result<glob::Pattern> {
    // Bound recursive wildcard matching. The pattern is never used for filesystem traversal.
    if pattern.len() > 256
        || pattern.starts_with('/')
        || pattern.split('/').any(|p| p == "..")
        || pattern.split('/').filter(|&p| p == "**").count() > 1
        || pattern.replace("**/", "").matches('*').count() > 2
    {
        return Err("invalid_glob".into());
    }
    Ok(glob::Pattern::new(pattern)?)
}

pub(super) fn path_arg<'a>(name: &str, args: &'a Value) -> Result<&'a Path> {
    let obj = if name == "apply_changes" {
        &args["changes"][0]
    } else {
        args
    };
    Ok(Path::new(obj["path"].as_str().ok_or("invalid_path")?))
}

// Iterator::matches skips overlapping occurrences. A replacement must
// reject both "aba" matches in "ababa", including multibyte equivalents.
fn unique(text: &str, needle: &str) -> bool {
    let (Some(first), Some(c)) = (text.find(needle), needle.chars().next()) else {
        return false;
    };
    !text[first + c.len_utf8()..].contains(needle)
}

fn apply_ops(old: &str, args: &Value) -> Result<String> {
    let mut after = old.to_owned();
    for op in args["changes"][0]["operations"].as_array().unwrap() {
        let (needle, replacement) = match op["kind"].as_str() {
            Some("insert_after") => {
                let anchor = op["anchor"].as_str().unwrap();
                (
                    anchor,
                    format!("{}{}", anchor, op["text"].as_str().unwrap()),
                )
            }
            Some("replace") => (
                op["old"].as_str().unwrap(),
                op["new"].as_str().unwrap().to_owned(),
            ),
            Some("delete") => (op["old"].as_str().unwrap(), String::new()),
            _ => return Err("invalid_edit".into()),
        };
        if !unique(&after, needle) {
            return Err("expected_unique_match".into());
        }
        after = after.replacen(needle, &replacement, 1);
        if after.len() > MAX_TEXT {
            return Err("invalid_edit".into());
        }
    }
    Ok(after)
}

fn visible(component: &str) -> bool {
    if component
        .chars()
        .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return false;
    }
    let s = component.to_ascii_lowercase();
    !(s.starts_with('.')
        || matches!(
            s.as_str(),
            "target"
                | "node_modules"
                | "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "credentials"
                | "secrets"
                | "shadow"
        )
        || [
            "credentials.",
            "secrets.",
            "secret.",
            "token.",
            "private_key",
        ]
        .iter()
        .any(|p| s.starts_with(p))
        || [
            ".pem", ".key", ".p12", ".pfx", ".env", ".kdbx", ".sqlite", ".sqlite3", ".db",
        ]
        .iter()
        .any(|p| s.ends_with(p)))
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

// Open without dereferencing any symlink or crossing mounts. Inspect the pinned
// object before asking for read access so a device/FIFO cannot be read by mistake.
fn resolve(root: &File, path: &Path) -> std::io::Result<File> {
    openat2(
        root,
        path,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
    .map(File::from)
    .map_err(|e| match e {
        Errno::LOOP | Errno::XDEV => std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "permission_denied: symlinks and mount points are excluded",
        ),
        Errno::ACCESS | Errno::PERM => {
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission_denied")
        }
        _ => e.into(),
    })
}

#[derive(Clone, PartialEq)]
struct Snapshot {
    identity: (u64, u64),
    mode: u32,
    text: String,
}

fn identity(file: &File) -> Result<(u64, u64)> {
    let m = file.metadata()?;
    Ok((m.dev(), m.ino()))
}

fn read_bytes(file: &File, limit: usize) -> Result<Vec<u8>> {
    let m = file.metadata()?;
    if !m.is_file() || m.nlink() != 1 {
        return Err("unsupported_file: expected a regular file with one link".into());
    }
    if m.len() > limit as u64 {
        return Err(format!("file_too_large: {} bytes, limit {limit} bytes", m.len()).into());
    }
    let mut bytes = Vec::with_capacity(m.len() as usize + 1);
    File::open(fd_path(file))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("file_too_large".into());
    }
    let observed = file.metadata()?;
    if bytes.len() as u64 != m.len()
        || observed.len() != m.len()
        || observed.nlink() != 1
        || observed.ctime() != m.ctime()
        || observed.ctime_nsec() != m.ctime_nsec()
    {
        return Err("file_changed".into());
    }
    Ok(bytes)
}

fn read_text(file: &File, limit: usize) -> Result<Snapshot> {
    let m = file.metadata()?;
    let bytes = read_bytes(file, limit)?;
    let text = String::from_utf8(bytes)
        .ok()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| format!("unsupported_file: binary or non-UTF-8, {} bytes", m.len()))?;
    Ok(Snapshot {
        identity: identity(file)?,
        mode: m.mode() & 0o777,
        text,
    })
}

fn document(root: &File, path: &Path) -> Result<Snapshot> {
    let file = resolve(root, path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "file_not_found".to_owned(),
        _ => e.to_string(),
    })?;
    read_text(&file, MAX_FILE)
}

impl Snapshot {
    // None means the entire text can be returned verbatim and used for edits.
    // Continuations are byte-exact, including CRLF and exceptionally long lines.
    fn excerpt(&self, args: &Value) -> Result<Option<String>> {
        let text = &self.text;
        let size = text.len();
        let mut start = args["offset"].as_u64().unwrap_or(0) as usize;
        let mut stop = size;
        if args.get("start_line").is_some() || args.get("end_line").is_some() {
            let first = args["start_line"].as_u64().unwrap_or(1);
            let last = args["end_line"].as_u64().unwrap_or(u64::MAX);
            if first == 0 || last < first || args.get("offset").is_some() {
                return Err(
                    "invalid_line_range: use 1-based inclusive lines or offset alone".into(),
                );
            }
            if first > 1 {
                start = text
                    .match_indices('\n')
                    .nth((first - 2) as usize)
                    .map(|(i, _)| i + 1)
                    .filter(|&i| i < size)
                    .ok_or("invalid_line_range: start_line is past EOF")?;
            }
            if last < size as u64 {
                if let Some((i, _)) = text[start..]
                    .match_indices('\n')
                    .nth((last - first) as usize)
                {
                    stop = start + i + 1;
                }
            }
        } else if (start > 0 && start >= size) || !text.is_char_boundary(start) {
            return Err(
                "invalid_offset: use the exact next_offset from the previous excerpt".into(),
            );
        }
        if start == 0 && stop == size && size <= MAX_TEXT {
            return Ok(None);
        }
        Ok(Some(excerpt_text(text, size, start, stop, PAGE)))
    }
}

fn excerpt_text(text: &str, size: usize, start: usize, stop: usize, cap: usize) -> String {
    let mut end = text.floor_char_boundary(stop.min(start + cap));
    if end < stop {
        if let Some(i) = text[start..end].rfind('\n').filter(|i| *i >= cap / 2) {
            end = start + i + 1;
        }
    }
    let next = if end < size {
        format!("next_offset={end}")
    } else {
        "EOF".to_owned()
    };
    format!(
        "[File excerpt: offset={start}, size={size} bytes, {next}]\n{}",
        &text[start..end]
    )
}

pub struct Edit {
    before: Option<Snapshot>,
    after: String,
    parent: (u64, u64),
    pub diff: String,
}

impl Edit {
    pub(super) fn destructive(&self, runner: &str) -> bool {
        self.before.as_ref().is_some_and(|old| {
            runner == "write_file"
                || self.after.trim().is_empty()
                || self.after.len() * 2 < old.text.len()
        })
    }
}

pub struct Workspace {
    root: File,
    path: PathBuf,
    reads: HashMap<PathBuf, Snapshot>,
    _scratch: Option<TempDir>,
}

impl Workspace {
    pub fn open(path: Option<&str>, demo: bool) -> Result<Self> {
        let mut scratch = None;
        let path = if let Some(p) = path.filter(|s| !s.is_empty()) {
            PathBuf::from(p)
        } else if demo {
            let dir = tempfile::tempdir()?;
            std::fs::write(dir.path().join("пример.txt"), "42\n")?;
            let path = dir.path().to_owned();
            scratch = Some(dir);
            path
        } else {
            return Err("workspace_required".into());
        };
        if !path.is_absolute()
            || path.parent().is_none()
            || path.components().any(|c| c == Component::ParentDir)
        {
            return Err("invalid_workspace".into());
        }
        // Pin the workspace in a single lookup. A separate canonicalize/open
        // sequence would allow swapping an ancestor between the two calls.
        let root = File::from(
            openat2(
                CWD,
                &path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
                ResolveFlags::NO_SYMLINKS,
            )
            .map_err(|_| "invalid_workspace")?,
        );
        Ok(Self {
            root,
            path,
            reads: HashMap::new(),
            _scratch: scratch,
        })
    }

    pub(super) fn host_command(
        &self,
        runner: &str,
        args: &Value,
        cancel: &AtomicBool,
    ) -> Result<String> {
        self.verify_root()?;
        crate::sandbox::host(&self.root, runner, args, cancel)
    }

    pub(super) fn list_names(&self, args: &Value, cancel: &AtomicBool) -> Result<String> {
        self.verify_root()?;
        let path = path_arg("directory_tree", args)?;
        let dir = resolve(&self.root, path)?;
        let mut names = vec![];
        let mut bytes = 0;
        let mut truncated = false;
        for (i, item) in std::fs::read_dir(fd_path(&dir))?.enumerate() {
            if i >= 1000 {
                truncated = true;
                break;
            }
            check_cancel(cancel)?;
            let Ok(name) = item?.file_name().into_string() else {
                continue;
            };
            if !visible(&name) {
                continue;
            }
            let Ok(file) = resolve(&self.root, &path.join(&name)) else {
                continue;
            };
            let m = file.metadata()?;
            if m.is_dir() || m.is_file() && m.nlink() == 1 {
                bytes += name.len() + 1;
                if bytes > PAGE {
                    truncated = true;
                    break;
                }
                names.push(name);
            }
        }
        names.sort();
        if truncated {
            names.push("[truncated]".into());
        }
        Ok(names.join("\n"))
    }

    pub fn read_image(&self, args: &Value) -> Result<(&'static str, Vec<u8>)> {
        self.verify_root()?;
        let file = resolve(&self.root, path_arg("read_image", args)?)?;
        let bytes = read_bytes(&file, MAX_FILE)?;
        let mime = crate::attachments::image_mime(&bytes).ok_or("unsupported_image")?;
        Ok((mime, bytes))
    }

    fn parent(&self, path: &Path) -> Result<File> {
        let parent = path.parent().ok_or("invalid_path")?;
        Ok(resolve(
            &self.root,
            if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            },
        )?)
    }

    pub fn grant_root(&self) -> Result<Value> {
        if self._scratch.is_some() {
            return Ok(json!("demo"));
        }
        Ok(json!([self.path, identity(&self.root)?]))
    }

    fn verify_root(&self) -> Result<()> {
        if std::fs::read_link(fd_path(&self.root))? != self.path {
            return Err("workspace_changed".into());
        }
        Ok(())
    }

    fn verify_parent(&self, path: &Path, expected: (u64, u64)) -> Result<()> {
        self.verify_root()?;
        if identity(&self.parent(path)?)? != expected {
            return Err("file_changed".into());
        }
        Ok(())
    }

    // Existing file contents only come from a read authorized earlier in this run.
    pub fn preview(&mut self, name: &str, args: &Value) -> Result<Option<Edit>> {
        if !matches!(name, "write_file" | "replace_in_file" | "apply_changes") {
            return Ok(None);
        }
        self.verify_root()?;
        let path = path_arg(name, args)?;
        let parent = identity(&self.parent(path)?)?;
        let before = self.reads.get(path);
        match (before, resolve(&self.root, path)) {
            (_, Err(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => return Err(e.into()),
            (Some(snapshot), Ok(file)) if identity(&file)? == snapshot.identity => (),
            (Some(_), _) => return Err("file_changed".into()),
            (None, Err(e)) if e.kind() == std::io::ErrorKind::NotFound && name == "write_file" => (),
            _ => return Err("full_read_required_before_edit: read the entire file first. Editing is limited to 64 KiB.".into()),
        }
        let old = before.as_ref().map_or("", |s| s.text.as_str());
        let after = if name == "apply_changes" {
            apply_ops(old, args)?
        } else if name == "write_file" {
            args["content"].as_str().unwrap().to_owned()
        } else {
            let from = args["old_str"].as_str().unwrap();
            if !unique(old, from) {
                return Err("expected_unique_match".into());
            }
            old.replacen(from, args["new_str"].as_str().unwrap(), 1)
        };
        if after.len() > MAX_TEXT || (before.is_some() && old == after) {
            return Err("invalid_edit".into());
        }
        let label = path.to_str().unwrap();
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(250))
            .diff_lines(old, &after)
            .unified_diff()
            .header(if before.is_some() { label } else { "/dev/null" }, label)
            .to_string();
        if args["dry_run"] == true && diff.len() > MAX_TEXT {
            return Err("result_too_large".into());
        }
        Ok(Some(Edit {
            before: before.cloned(),
            after,
            parent,
            diff,
        }))
    }

    pub fn execute(
        &mut self,
        name: &str,
        args: &Value,
        edit: Option<Edit>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        check_cancel(cancel)?;
        self.verify_root()?;
        if matches!(name, "run_bash" | "run_python") {
            if std::env::home_dir().is_some_and(|home| home.starts_with(&self.path)) {
                return Err("select_project_subdirectory".into());
            }
            return crate::sandbox::run(&self.root, name, args, cancel);
        }
        if name == "download_file" {
            return self.download(path_arg(name, args)?, cancel, || {
                crate::web::fetch(name, args, cancel)
            });
        }
        if name == "read_multiple_files" {
            return self.read_batch(args["paths"].as_array().unwrap(), cancel);
        }
        let path = path_arg(name, args)?;
        match name {
            "read_file" => {
                let snapshot = document(&self.root, path)?;
                if let Some(part) = snapshot.excerpt(args)? {
                    return Ok(part);
                }
                let text = snapshot.text.clone();
                self.reads.insert(path.to_owned(), snapshot);
                Ok(text)
            }
            "write_file" | "replace_in_file" | "apply_changes" => {
                let edit = edit.ok_or("preview_required")?;
                if args["dry_run"] == true {
                    return Ok(edit.diff);
                }
                self.commit(path, edit, cancel)?;
                self.reads.remove(path);
                Ok("Saved".into())
            }
            "directory_tree" | "search_content" => {
                self.walk(path, args["pattern"].as_str(), None, cancel)
            }
            "glob" => self.walk(
                path,
                None,
                Some(file_pattern(args["pattern"].as_str().unwrap())?),
                cancel,
            ),
            _ => Err("unsupported_tool".into()),
        }
    }

    fn read_batch(&mut self, paths: &[Value], cancel: &AtomicBool) -> Result<String> {
        let mut files = Vec::new();
        for path in paths {
            check_cancel(cancel)?;
            let path = path.as_str().unwrap();
            let mut snapshot =
                document(&self.root, Path::new(path)).map_err(|e| format!("{e} ({path})"))?;
            let size = snapshot.text.len();
            // Only keep the opening page of a large file while reading the rest.
            if size > MAX_TEXT {
                snapshot
                    .text
                    .truncate(snapshot.text.floor_char_boundary(PAGE));
                snapshot.text.shrink_to_fit();
            }
            files.push((path, size, snapshot));
        }
        // Account for paths, quotes and JSON escaping. Shrink excerpts only
        // when needed, without re-opening files or authorizing partial edits.
        let mut limit = MAX_TEXT;
        loop {
            check_cancel(cancel)?;
            let mut content = serde_json::Map::new();
            for (path, size, snapshot) in &files {
                let text = if *size <= limit {
                    snapshot.text.clone()
                } else {
                    excerpt_text(&snapshot.text, *size, 0, *size, PAGE.min(limit))
                };
                content.insert((*path).to_owned(), text.into());
            }
            let output = Value::Object(content).to_string();
            if output.len() <= MAX_TEXT {
                for (path, size, snapshot) in files {
                    if size <= limit {
                        self.reads.insert(path.into(), snapshot);
                    }
                }
                return Ok(output);
            }
            if limit <= 256 {
                return Err("result_too_large: use read_file for each path separately".into());
            }
            limit = PAGE.min(limit / 2);
        }
    }

    fn download(
        &self,
        path: &Path,
        cancel: &AtomicBool,
        fetch: impl FnOnce() -> std::result::Result<Vec<u8>, String>,
    ) -> Result<String> {
        let parent = self.parent(path)?;
        if !parent.metadata()?.is_dir() {
            return Err("invalid_path".into());
        }
        match resolve(&self.root, path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("target_exists".into()),
        }
        check_cancel(cancel)?;
        let bytes = fetch()?;
        check_cancel(cancel)?;
        if bytes.len() > 2 * 1024 * 1024 {
            return Err("download_too_large".into());
        }
        // The pinned directory may have moved outside the workspace while
        // waiting for the network. Check before writing even temporary bytes.
        let expected = identity(&parent)?;
        self.verify_parent(path, expected)?;
        let dir = fd_path(&parent);
        let target = dir.join(path.file_name().ok_or("invalid_path")?);
        let mut stage = NamedTempFile::new_in(&dir)?;
        stage.write_all(&bytes)?;
        stage
            .as_file()
            .set_permissions(Permissions::from_mode(0o600))?;
        stage.as_file().sync_all()?;
        self.verify_parent(path, expected)?;
        check_cancel(cancel)?;
        stage
            .persist_noclobber(&target)
            .map_err(|_| "target_exists")?;
        Ok(json!({"path":path,"bytes":bytes.len()}).to_string())
    }

    fn commit(&self, path: &Path, edit: Edit, cancel: &AtomicBool) -> Result<()> {
        let parent = self.parent(path)?;
        if identity(&parent)? != edit.parent {
            return Err("file_changed".into());
        }
        let dir = fd_path(&parent);
        let target = dir.join(path.file_name().ok_or("invalid_path")?);
        let mut stage = NamedTempFile::new_in(&dir)?;
        stage.write_all(edit.after.as_bytes())?;
        if let Some(original) = &edit.before {
            stage
                .as_file()
                .set_permissions(Permissions::from_mode(original.mode))?;
        }
        stage.as_file().sync_all()?;
        if let Some(original) = &edit.before {
            let current = resolve(&self.root, path);
            let current = current.ok().and_then(|f| read_text(&f, MAX_TEXT).ok());
            if current.as_ref() != Some(original) {
                return Err("file_changed".into());
            }
        }
        // The parent could have been replaced while staging or syncing.
        self.verify_parent(path, edit.parent)?;
        check_cancel(cancel)?;
        if edit.before.is_some() {
            stage.persist(&target)?;
        } else {
            stage
                .persist_noclobber(&target)
                .map_err(|_| "file_changed")?;
        }
        Ok(())
    }

    fn walk(
        &self,
        root: &Path,
        pattern: Option<&str>,
        filter: Option<glob::Pattern>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        let mut result = String::new();
        let mut stack = vec![(root.to_owned(), 0)];
        let mut visited = 0;
        let mut hits = 0;
        let mut search_remaining = 64 * 1024 * 1024u64;
        let deadline = Instant::now() + Duration::from_secs(10);
        'walk: while let Some((path, depth)) = stack.pop() {
            let dir = resolve(&self.root, &path)?;
            for item in std::fs::read_dir(fd_path(&dir))? {
                check_cancel(cancel)?;
                visited += 1;
                if visited > 1000 || hits >= 100 || Instant::now() > deadline {
                    result.push_str("[truncated]");
                    break 'walk;
                }
                let Ok(item) = item else { continue };
                let Ok(name) = item.file_name().into_string() else {
                    continue;
                };
                if !visible(&name) {
                    continue;
                }
                let child = path.join(name);
                let Ok(file) = resolve(&self.root, &child) else {
                    continue;
                };
                let metadata = file.metadata()?;
                if metadata.is_dir() && depth < 5 {
                    stack.push((child.clone(), depth + 1));
                }
                if !metadata.is_file() || metadata.nlink() != 1 {
                    continue;
                }
                if let Some(filter) = &filter {
                    let opts = glob::MatchOptions {
                        case_sensitive: true,
                        require_literal_separator: true,
                        require_literal_leading_dot: true,
                    };
                    if !filter.matches_path_with(child.strip_prefix(root)?, opts) {
                        continue;
                    }
                }
                let line = if let Some(needle) = pattern {
                    if metadata.len() > MAX_FILE as u64 {
                        continue;
                    }
                    if metadata.len() > search_remaining {
                        result.push_str("[truncated]");
                        break 'walk;
                    }
                    search_remaining -= metadata.len();
                    let Ok(snapshot) = read_text(&file, MAX_FILE) else {
                        continue;
                    };
                    let mut found = None;
                    for (i, line) in snapshot.text.lines().enumerate() {
                        if i % 1024 == 0 {
                            check_cancel(cancel)?;
                            if Instant::now() > deadline {
                                result.push_str("[truncated]");
                                break 'walk;
                            }
                        }
                        if let Some(at) = line.find(needle) {
                            // A single minified line can be the entire 8 MiB
                            // file. Keep the hit visible without copying it all.
                            let start = if line.len() > MAX_TEXT / 2 {
                                line.floor_char_boundary(at.saturating_sub(PAGE / 2))
                            } else {
                                0
                            };
                            let end = if line.len() > MAX_TEXT / 2 {
                                line.floor_char_boundary(
                                    (at + needle.len() + PAGE / 2).min(start + MAX_TEXT / 2),
                                )
                            } else {
                                line.len()
                            };
                            let left = if start > 0 { "[…] " } else { "" };
                            let right = if end < line.len() { " […]" } else { "" };
                            found = Some(format!(
                                "{}:{}: {left}{}{right}\n",
                                child.display(),
                                i + 1,
                                &line[start..end]
                            ));
                            break;
                        }
                    }
                    let Some(line) = found else {
                        continue;
                    };
                    line
                } else {
                    format!("{}\n", child.display())
                };
                if result.len() + line.len() > MAX_TEXT - 32 {
                    result.push_str("[truncated]");
                    break 'walk;
                }
                result.push_str(&line);
                hits += 1;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    fn read(workspace: &mut Workspace, args: Value) -> Result<String> {
        workspace.execute("read_file", &args, None, &AtomicBool::new(false))
    }

    #[test]
    fn t18_symlinks_are_excluded_from_all_workspace_reads_and_creates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let outside = dir.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(root.join("local.txt"), "needle local").unwrap();
        fs::write(outside.join("other.txt"), "needle private").unwrap();
        symlink(outside.join("other.txt"), root.join("alias.txt")).unwrap();
        symlink("../outside", root.join("linked")).unwrap();
        symlink("../outside/new.txt", root.join("dangling.txt")).unwrap();
        let mut w = Workspace::open(root.to_str(), false).unwrap();
        let cancel = AtomicBool::new(false);
        for path in [
            "alias.txt",
            "linked/other.txt",
            "dangling.txt",
            "linked/new.txt",
        ] {
            let err = read(&mut w, json!({"path":path})).unwrap_err();
            assert!(err.to_string().starts_with("permission_denied"), "{err}");
            let args = json!({"paths":["local.txt", path]});
            assert!(w
                .execute("read_multiple_files", &args, None, &cancel)
                .is_err());
            assert!(w.reads.is_empty());
            let write = json!({"path":path, "content":"new"});
            assert!(w.preview("write_file", &write).is_err());
            assert!(w
                .download(Path::new(path), &cancel, || panic!("unexpected fetch"))
                .is_err());
        }
        for (name, pattern) in [
            ("directory_tree", ""),
            ("glob", "**/*.txt"),
            ("search_content", "needle"),
        ] {
            let mut args = json!({"path":".","pattern":pattern});
            let out = w.execute(name, &args, None, &cancel).unwrap();
            assert_eq!(out.lines().count(), 1, "{out}");
            assert!(
                out.contains("local.txt") && !out.contains("private"),
                "{out}"
            );
            args["path"] = json!("linked");
            assert!(w.execute(name, &args, None, &cancel).is_err());
        }
        assert_eq!(
            fs::read_to_string(outside.join("other.txt")).unwrap(),
            "needle private"
        );
        assert!(!outside.join("new.txt").exists());
    }

    #[test]
    fn t18_symlink_swap_invalidates_cached_read_and_pending_edit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let old = sub.join("file");
        let outside = dir.path().join("outside");
        fs::write(&outside, "unchanged").unwrap();
        fs::write(&old, "original").unwrap();
        let mut w = Workspace::open(root.to_str(), false).unwrap();
        let cancel = AtomicBool::new(false);
        read(&mut w, json!({"path":"sub/file"})).unwrap();
        let args = json!({"path":"sub/file","old_str":"original","new_str":"changed"});
        let edit = w.preview("replace_in_file", &args).unwrap();
        fs::rename(&old, sub.join("saved")).unwrap();
        symlink(&outside, &old).unwrap();
        assert!(w.preview("replace_in_file", &args).is_err());
        assert!(w.execute("replace_in_file", &args, edit, &cancel).is_err());
        assert!(old.is_symlink());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "unchanged");
        let create = json!({"path":"sub/new","content":"new"});
        let edit = w.preview("write_file", &create).unwrap();
        fs::rename(&sub, root.join("saved")).unwrap();
        symlink(dir.path(), &sub).unwrap();
        assert!(w.execute("write_file", &create, edit, &cancel).is_err());
        assert!(!dir.path().join("new").exists());
        assert!(!root.join("saved/new").exists());
    }

    #[test]
    fn t18_symlink_in_workspace_root_or_ancestor_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("sub")).unwrap();
        let mut w = Workspace::open(root.to_str(), false).unwrap();
        let moved = dir.path().join("moved");
        fs::rename(&root, &moved).unwrap();
        symlink(&moved, &root).unwrap();
        assert!(Workspace::open(root.to_str(), false).is_err());
        assert!(Workspace::open(root.join("sub").to_str(), false).is_err());
        let err = read(&mut w, json!({"path":"missing"})).unwrap_err();
        assert_eq!(err.to_string(), "workspace_changed");
        let args = json!({"path":"new","content":"new"});
        assert!(w.preview("write_file", &args).is_err());
    }

    #[test]
    fn t18_download_rechecks_directory_before_staging_after_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let sub = root.join("sub");
        let moved = dir.path().join("outside");
        fs::create_dir_all(&sub).unwrap();
        let w = Workspace::open(root.to_str(), false).unwrap();
        let cancel = AtomicBool::new(false);
        let result = w.download(Path::new("sub/new"), &cancel, || {
            fs::rename(&sub, &moved).unwrap();
            symlink(&moved, &sub).unwrap();
            File::open(&moved)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH)
                .unwrap();
            Ok(vec![42])
        });
        assert!(result.is_err());
        assert_eq!(fs::read_dir(&moved).unwrap().count(), 0);
        // Creating then removing a temporary file would change the mtime.
        assert_eq!(
            moved.metadata().unwrap().modified().unwrap(),
            std::time::UNIX_EPOCH
        );
    }

    #[test]
    #[ignore = "Local acceptance with the full project README and private SPEC"]
    fn project_documents_match_disk() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let mut workspace = Workspace::open(root.to_str(), false).unwrap();
        let files = [json!("README.md"), json!("SPEC.md")];
        let batch = workspace
            .read_batch(&files, &AtomicBool::new(false))
            .unwrap();
        let batch: Value = serde_json::from_str(&batch).unwrap();
        for file in files {
            let path = file.as_str().unwrap();
            let expected = std::fs::read_to_string(root.join(path)).unwrap();
            let mut actual = String::new();
            let mut pages = 0;
            while actual.len() < expected.len() {
                let part =
                    read(&mut workspace, json!({"path":path,"offset":actual.len()})).unwrap();
                if pages == 0 {
                    assert_eq!(batch[path].as_str().unwrap(), part);
                }
                let body = if expected.len() <= MAX_TEXT {
                    part.as_str()
                } else {
                    assert!(part.starts_with("[File excerpt:"));
                    part.split_once('\n').unwrap().1
                };
                assert!(!body.is_empty());
                actual.push_str(body);
                pages += 1;
            }
            assert!(actual == expected, "mismatch in {path}");
            eprintln!("{path}: {pages} pages, {} bytes verified", actual.len());
        }
    }

    #[test]
    fn continuations_round_trip_utf8_crlf_and_very_long_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::open(dir.path().to_str(), false).unwrap();
        let original = format!(
            "{}я🚀\r\n{}\n{}",
            "a".repeat(PAGE - 1),
            "🤝я".repeat(24000),
            "конец"
        );
        std::fs::write(dir.path().join("large"), &original).unwrap();
        let mut text = String::new();
        loop {
            let page = read(&mut w, json!({"path":"large","offset":text.len()})).unwrap();
            let (header, content) = page.split_once('\n').unwrap();
            assert!(header.starts_with("[File excerpt:"));
            assert!(!content.is_empty() && content.len() <= PAGE);
            text.push_str(content);
            if header.ends_with("EOF]") {
                break;
            }
            assert!(header.ends_with(&format!("next_offset={}]", text.len())));
        }
        assert_eq!(text, original);
        assert!(w.reads.is_empty());
        for offset in [PAGE, original.len(), usize::MAX] {
            let err = read(&mut w, json!({"path":"large","offset":offset})).unwrap_err();
            assert!(err.to_string().starts_with("invalid_offset"));
        }
    }

    #[test]
    fn partial_reads_do_not_enable_edits_and_full_reads_do() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::open(dir.path().to_str(), false).unwrap();
        std::fs::write(dir.path().join("f"), "один\r\nдва\r\nтри").unwrap();
        let part = read(&mut w, json!({"path":"f","start_line":2,"end_line":2})).unwrap();
        assert_eq!(part.split_once('\n').unwrap().1, "два\r\n");
        let args = json!({"path":"f","content":"new"});
        assert!(w.preview("write_file", &args).is_err());
        for bad in [
            json!({"path":"f","start_line":4}),
            json!({"path":"f","start_line":3,"end_line":1}),
            json!({"path":"f","start_line":2,"offset":1}),
        ] {
            assert!(read(&mut w, bad)
                .unwrap_err()
                .to_string()
                .starts_with("invalid_line_range"));
        }
        assert_eq!(
            read(&mut w, json!({"path":"f"})).unwrap(),
            "один\r\nдва\r\nтри"
        );
        assert!(w.preview("write_file", &args).unwrap().is_some());
    }

    #[test]
    fn large_batch_fits_including_json_escapes_and_preserves_edit_guards() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::open(dir.path().to_str(), false).unwrap();
        let paths: Vec<_> = (0..16).map(|i| json!(format!("file{i}"))).collect();
        for path in &paths {
            std::fs::write(
                dir.path().join(path.as_str().unwrap()),
                "я\n\t\"".repeat(14000),
            )
            .unwrap();
        }
        let output = w.read_batch(&paths, &AtomicBool::new(false)).unwrap();
        assert!(output.len() <= MAX_TEXT);
        let files: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(files.as_object().unwrap().len(), 16);
        assert!(files
            .as_object()
            .unwrap()
            .values()
            .all(|v| v.as_str().unwrap().contains("next_offset=")));
        assert!(w.reads.is_empty());
        assert!(w
            .preview("write_file", &json!({"path":"file0","content":"unsafe"}))
            .is_err());
    }

    #[test]
    fn file_errors_distinguish_missing_binary_and_excess_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::open(dir.path().to_str(), false).unwrap();
        let path = dir.path().join("f");
        let mut failure = || read(&mut w, json!({"path":"f"})).unwrap_err().to_string();
        assert_eq!(failure(), "file_not_found");
        std::fs::write(&path, [0xff]).unwrap();
        assert!(failure().starts_with("unsupported_file"));
        std::fs::write(&path, format!("{}\0", "a".repeat(MAX_TEXT + 1))).unwrap();
        assert!(failure().starts_with("unsupported_file"));
        File::create(&path)
            .unwrap()
            .set_len(MAX_FILE as u64 + 1)
            .unwrap();
        assert!(failure().starts_with("file_too_large"));
    }

    #[test]
    fn ambiguous_overlapping_edits_require_a_more_specific_anchor() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), "яяяя").unwrap();
        let mut w = Workspace::open(dir.path().to_str(), false).unwrap();
        read(&mut w, json!({"path":"f"})).unwrap();
        let replacement = json!({"path":"f","old_str":"яяя","new_str":"x"});
        assert!(w.preview("replace_in_file", &replacement).is_err());
        let patch = json!({"changes":[{"path":"f","operations":[{"kind":"insert_after","anchor":"яяя","text":"x"}]}]});
        assert!(w.preview("apply_changes", &patch).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("f")).unwrap(),
            "яяяя"
        );
    }

    #[test]
    fn search_keeps_a_match_in_a_large_line_and_omits_unsafe_names() {
        let dir = tempfile::tempdir().unwrap();
        let line = format!("{}target-word{}", "я".repeat(90000), "📘".repeat(90000));
        std::fs::write(dir.path().join("large"), line).unwrap();
        std::fs::write(dir.path().join("misleading\u{202e}.txt"), "target-word").unwrap();
        let w = Workspace::open(dir.path().to_str(), false).unwrap();
        let out = w
            .walk(
                Path::new("."),
                Some("target-word"),
                None,
                &AtomicBool::new(false),
            )
            .unwrap();
        assert!(out.contains("large:1:") && out.contains("target-word"));
        assert!(!out.contains("misleading"));
        assert!(out.len() < MAX_TEXT);
    }

    #[test]
    fn download_binary_no_overwrite_cancel_and_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().to_str(), false).unwrap();
        let cancel = AtomicBool::new(false);
        let file = Path::new("bytes.bin");
        let target = dir.path().join(file);
        workspace
            .download(file, &cancel, || Ok(vec![0, 255, 42]))
            .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), [0, 255, 42]);
        assert_eq!(target.metadata().unwrap().mode() & 0o777, 0o600);
        let err = workspace
            .download(file, &cancel, || panic!("pre-existing target"))
            .unwrap_err();
        assert_eq!(err.to_string(), "target_exists");
        let race = Path::new("race");
        let err = workspace
            .download(race, &cancel, || {
                std::fs::write(dir.path().join(race), "external").unwrap();
                Ok(vec![42])
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "target_exists");
        assert_eq!(std::fs::read(dir.path().join(race)).unwrap(), b"external");
        let path = Path::new("large.bin");
        assert!(workspace
            .download(path, &cancel, || Ok(vec![0; 2 * 1024 * 1024 + 1]))
            .is_err());
        assert!(!dir.path().join(path).exists());
        assert!(workspace
            .download(path, &cancel, || {
                cancel.store(true, std::sync::atomic::Ordering::Release);
                Ok(vec![7])
            })
            .is_err());
        assert!(!dir.path().join(path).exists());
    }
}
