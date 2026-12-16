//! Linux-only, descriptor-relative workspace operations. No shell or network access.
use crate::{check_cancel, Result};
use rustix::fs::{openat2, Mode, OFlags, ResolveFlags};
use serde_json::{json, Value};
use similar::TextDiff;
use std::collections::HashMap;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempDir};

const MAX_TEXT: usize = 65536;

pub fn validate_path(field: &mut Value) -> Result<()> {
    let path = field.as_str().ok_or("invalid_path")?;
    if path.is_empty()
        || path.len() > 4096
        || path.chars().any(|c| {
            c.is_control() || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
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

fn path_arg<'a>(name: &str, args: &'a Value) -> Result<&'a Path> {
    let obj = if name == "apply_changes" {
        &args["changes"][0]
    } else {
        args
    };
    Ok(Path::new(obj["path"].as_str().ok_or("invalid_path")?))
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
        if after.matches(needle).count() != 1 {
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
    Ok(openat2(
        root,
        path,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )?
    .into())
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

fn read_text(file: &File) -> Result<Snapshot> {
    let m = file.metadata()?;
    if !m.is_file() || m.nlink() != 1 || m.len() > MAX_TEXT as u64 {
        return Err("expected_single_text_file_up_to_64_KiB".into());
    }
    let mut text = String::new();
    File::open(fd_path(file))?
        .take(MAX_TEXT as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > MAX_TEXT || text.contains('\0') {
        return Err("unsupported_file".into());
    }
    Ok(Snapshot {
        identity: identity(file)?,
        mode: m.mode() & 0o777,
        text,
    })
}

pub struct Edit {
    before: Option<Snapshot>,
    after: String,
    parent: (u64, u64),
    pub diff: String,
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
        if !path.is_absolute() || path.parent().is_none() || path.canonicalize()? != path {
            return Err("invalid_workspace".into());
        }
        let root = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::DIRECTORY).bits() as i32)
            .open(&path)?;
        Ok(Self {
            root,
            path,
            reads: HashMap::new(),
            _scratch: scratch,
        })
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

    // Existing file contents only come from a read authorized earlier in this run.
    pub fn preview(&mut self, name: &str, args: &Value) -> Result<Option<Edit>> {
        if !matches!(name, "write_file" | "replace_in_file" | "apply_changes") {
            return Ok(None);
        }
        let path = path_arg(name, args)?;
        let parent = identity(&self.parent(path)?)?;
        let before = self.reads.get(path);
        if before.is_none() {
            match resolve(&self.root, path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && name == "write_file" => (),
                _ => return Err("read_file_required_before_edit".into()),
            }
        }
        let old = before.as_ref().map_or("", |s| s.text.as_str());
        let after = if name == "apply_changes" {
            apply_ops(old, args)?
        } else if name == "write_file" {
            args["content"].as_str().unwrap().to_owned()
        } else {
            let from = args["old_str"].as_str().unwrap();
            if old.matches(from).count() != 1 {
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
        if std::fs::read_link(fd_path(&self.root))? != self.path {
            return Err("workspace_changed".into());
        }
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
            let mut pending = HashMap::new();
            let mut content = serde_json::Map::new();
            for p in args["paths"].as_array().unwrap() {
                check_cancel(cancel)?;
                let path = Path::new(p.as_str().unwrap());
                let snapshot = read_text(&resolve(&self.root, path)?)?;
                content.insert(
                    path.to_string_lossy().into_owned(),
                    snapshot.text.clone().into(),
                );
                pending.insert(path.to_owned(), snapshot);
            }
            let output = Value::Object(content).to_string();
            if output.len() > MAX_TEXT {
                return Err("result_too_large".into());
            }
            self.reads.extend(pending);
            return Ok(output);
        }
        let path = path_arg(name, args)?;
        match name {
            "read_file" => {
                let snapshot = read_text(&resolve(&self.root, path)?)?;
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
        let dir = fd_path(&parent);
        let target = dir.join(path.file_name().ok_or("invalid_path")?);
        let mut stage = NamedTempFile::new_in(&dir)?;
        stage.write_all(&bytes)?;
        stage
            .as_file()
            .set_permissions(Permissions::from_mode(0o600))?;
        stage.as_file().sync_all()?;
        if std::fs::read_link(fd_path(&self.root))? != self.path
            || identity(&parent)? != identity(&self.parent(path)?)?
        {
            return Err("file_changed".into());
        }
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
            let current = current.ok().and_then(|f| read_text(&f).ok());
            if current.as_ref() != Some(original) {
                return Err("file_changed".into());
            }
        }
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
                if !visible(&name) || name.chars().any(char::is_control) {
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
                    let Ok(snapshot) = read_text(&file) else {
                        continue;
                    };
                    let Some((i, line)) = snapshot
                        .text
                        .lines()
                        .enumerate()
                        .find(|(_, l)| l.contains(needle))
                    else {
                        continue;
                    };
                    format!("{}:{}: {}\n", child.display(), i + 1, line)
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
