//! Local SKILL.md files are opt-in instruction text. The application never executes bundled scripts.
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

const BYTES: usize = 128 * 1024;
type Result<T> = std::result::Result<T, String>;

fn paths(v: &Value, max: usize) -> Result<Vec<PathBuf>> {
    if v.is_null() {
        return Ok(vec![]);
    }
    let list = v
        .as_array()
        .filter(|a| a.len() <= max)
        .ok_or("invalid_skills")?;
    let mut result = Vec::new();
    for item in list {
        let p = PathBuf::from(item.as_str().ok_or("invalid_skills")?);
        if !p.is_absolute() || p.parent().is_none() || result.contains(&p) {
            return Err("invalid_skills".into());
        }
        result.push(p)
    }
    Ok(result)
}
fn read(file: &Path) -> Result<String> {
    let mut text = String::new();
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
        .map_err(|_| "skill_unavailable")?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err("skill_unavailable".into());
    }
    f.take((BYTES + 1) as u64)
        .read_to_string(&mut text)
        .map_err(|_| "skill_unavailable")?;
    if text.len() > BYTES || text.trim().is_empty() || text.contains('\0') {
        return Err("invalid_skill_text".into());
    }
    Ok(text)
}
use std::os::unix::fs::OpenOptionsExt;
fn metadata(text: &str, file: &Path) -> (String, String) {
    let mut name = String::new();
    let mut desc = String::new();
    let mut lines = text.lines().peekable();
    if lines.peek().is_some_and(|s| s.trim() == "---") {
        lines.next();
        let mut multiline = false;
        for l in &mut lines {
            if l.trim() == "---" {
                break;
            }
            let clean = |v: &str| v.trim().trim_matches(['"', '\'']).to_owned();
            if let Some(v) = l.strip_prefix("name:") {
                name = clean(v)
            }
            if let Some(v) = l.strip_prefix("description:") {
                desc = clean(v);
                multiline = desc.starts_with(['>', '|']) || desc.is_empty();
                if multiline {
                    desc.clear()
                }
            } else if multiline && l.starts_with(' ') {
                desc.push(' ');
                desc.push_str(l.trim())
            } else if !l.is_empty() {
                multiline = false
            }
        }
    }
    if name.is_empty() {
        name = file
            .parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    }
    if desc.is_empty() {
        desc = lines
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .unwrap_or_default()
            .to_owned()
    }
    (
        name.chars().take(120).collect(),
        desc.trim().chars().take(500).collect(),
    )
}
fn visit(path: &Path, depth: u8, left: &mut usize, found: &mut BTreeSet<PathBuf>) {
    if *left == 0 || depth > 5 || found.len() >= 512 {
        return;
    }
    *left -= 1;
    let file = path.join("SKILL.md");
    if file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        found.insert(file);
        return;
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.take(2048).flatten() {
            if *left == 0 || found.len() >= 512 {
                break;
            }
            if entry.file_type().is_ok_and(|f| f.is_dir())
                && entry.file_name() != ".git"
                && entry.file_name() != "node_modules"
            {
                visit(&entry.path(), depth + 1, left, found)
            }
        }
    }
}
pub fn scan(v: &Value) -> Result<Value> {
    let roots = paths(v, 32)?;
    let mut suggested = BTreeSet::new();
    if let Some(home) = std::env::var_os("HOME") {
        for rel in [
            ".agents/skills",
            ".codex/skills",
            ".claude/skills",
            ".local/share/vortallum/skills",
        ] {
            let folder = PathBuf::from(&home).join(rel);
            if folder.is_dir() && !roots.contains(&folder) {
                suggested.insert(folder);
            }
        }
    }
    let mut items = vec![];
    let mut missing = vec![];
    let mut left = 4096;
    let mut found = BTreeSet::new();
    let mut bytes = 0;
    for root in &roots {
        if !root.is_dir() {
            missing.push(root);
            continue;
        }
        visit(root, 0, &mut left, &mut found);
    }
    for file in &found {
        let raw = read(file);
        let (name, description) = metadata(raw.as_deref().unwrap_or_default(), file);
        bytes += raw.as_ref().map_or(0, String::len);
        items.push(json!({"path":file,"name":name,"description":description,"error":raw.err()}));
        if bytes >= 8 * 1024 * 1024 {
            break;
        }
    }
    Ok(
        json!({"items":items,"suggested":suggested,"missing":missing,"truncated":left==0||found.len()>=512||bytes>=8*1024*1024}),
    )
}
pub fn validate(v: &Value) -> Result<()> {
    if !v.is_null() && !v.is_object() {
        return Err("invalid_skills".into());
    }
    let roots = paths(&v["roots"], 32)?;
    for file in paths(&v["enabled"], 512)? {
        if file.file_name() != Some("SKILL.md".as_ref())
            || !roots.iter().any(|p| file.starts_with(p))
            || file
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            return Err("invalid_skills".into());
        }
    }
    Ok(())
}
// The composer receives only public metadata for files explicitly enabled in
// the saved profile. Text in a chat is never interpreted as a filesystem path.
fn visit_enabled(v: &Value, mut visit: impl FnMut(&str, &str, &str, &str)) -> Result<()> {
    validate(v)?;
    let roots = paths(&v["roots"], 32)?;
    let mut aliases = BTreeSet::new();
    for file in paths(&v["enabled"], 512)? {
        let real = file.canonicalize().map_err(|_| "skill_unavailable")?;
        if !roots
            .iter()
            .any(|r| r.canonicalize().is_ok_and(|p| real.starts_with(p)))
        {
            return Err("skill_unavailable".into());
        }
        let source = read(&file)?;
        let (name, description) = metadata(&source, &file);
        let slug = name
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let base = if slug.is_empty() { "skill" } else { &slug };
        let mut alias = base.to_owned();
        let mut suffix = 1;
        while !aliases.insert(alias.clone()) {
            suffix += 1;
            alias = format!("{base}-{suffix}");
        }
        visit(&alias, &name, &description, &source);
    }
    Ok(())
}

pub fn suggestions(v: &Value) -> Result<Value> {
    let mut items = vec![];
    visit_enabled(v, |alias, name, description, _| {
        items.push(json!({"alias":alias,"name":name,"description":description}));
    })?;
    Ok(Value::Array(items))
}

/// Explicit stand selections. Empty means no skills, including when a
/// prompt or an attached file happens to contain a mention.
pub fn selected(v: &Value, aliases: &[String]) -> Result<String> {
    if aliases.is_empty() {
        return Ok(String::new());
    }
    let mut remaining = aliases.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let mut text = String::new();
    visit_enabled(v, |alias, name, _, source| {
        if remaining.remove(alias) && text.len() <= BYTES {
            text.push_str(&format!("\n## Skill: {name}\n{source}\n"));
        }
    })?;
    if !remaining.is_empty() {
        return Err("skill_unavailable".into());
    }
    if text.len() > BYTES {
        return Err("skills_too_large".into());
    }
    Ok(text)
}

pub fn instructions(v: &Value, message: &str) -> Result<String> {
    if v["enabled"].is_null() || v["enabled"].as_array().is_some_and(Vec::is_empty) {
        validate(v)?;
        return Ok(String::new());
    }
    let mentions = message
        .split_whitespace()
        .filter_map(|word| word.strip_prefix(['/', '@']))
        .map(|s| {
            s.trim_end_matches(['.', ',', '!', '?', ':', ';', ')', ']', '»'])
                .to_lowercase()
        })
        .collect::<BTreeSet<_>>();
    let mut text = String::new();
    let mut selected = false;
    visit_enabled(v, |alias, name, _, source| {
        let explicit = mentions.contains(alias);
        if explicit && !selected {
            text.clear();
            selected = true;
        }
        if (!selected || explicit) && text.len() <= BYTES {
            text.push_str(&format!("\n## Skill: {name}\n{source}\n"));
        }
    })?;
    if text.len() > BYTES {
        return Err("skills_too_large".into());
    }
    Ok(text)
}

pub fn open(raw: &str) -> Result<Value> {
    let path = Path::new(raw);
    if !path.is_absolute() || !path.is_dir() {
        return Err("invalid_path".into());
    }
    let status = Command::new("/usr/bin/xdg-open")
        .arg(path)
        .status()
        .map_err(|_| "folder_dialog_failed")?;
    if !status.success() {
        return Err("folder_dialog_failed".into());
    }
    Ok(Value::Null)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chat_mentions_select_only_enabled_skills_for_this_message() {
        let dir = tempfile::tempdir().unwrap();
        let make = |folder: &str, name: &str, body: &str| {
            let path = dir.path().join(folder);
            fs::create_dir(&path).unwrap();
            let file = path.join("SKILL.md");
            fs::write(
                &file,
                format!("---\nname: {name}\ndescription: Some useful text\n---\n{body}"),
            )
            .unwrap();
            file
        };
        let a = make("one", "appimage-packaging", "Package it");
        let b = make("two", "Russian Text", "Write it");
        let c = make("three", "Russian Text", "Other instructions");
        let _disabled = make("four", "hidden", "Disabled");
        let config = json!({"roots":[dir.path()],"enabled":[a,b,c]});
        let menu = suggestions(&config).unwrap();
        assert_eq!(menu.as_array().unwrap().len(), 3);
        assert_eq!(menu[1]["alias"], "russian-text");
        assert_eq!(menu[2]["alias"], "russian-text-2");
        assert!(!menu.to_string().contains("Write it"));
        let selected = instructions(&config, "текст @Russian-Text, /russian-text @hidden").unwrap();
        assert_eq!(selected.matches("## Skill").count(), 1);
        assert!(selected.contains("Write it"));
        assert!(!selected.contains("Disabled"));
        let both = instructions(&config, "/appimage-packaging @russian-text-2!").unwrap();
        assert!(both.contains("Package it") && both.contains("Other instructions"));
        assert!(!both.contains("Write it"));
        let normal = instructions(
            &config,
            "mail@russian-text /appimage-packaging/docs https://example.com",
        )
        .unwrap();
        assert_eq!(normal.matches("## Skill").count(), 3);
    }

    #[test]
    fn selected_skills_share_a_per_request_budget() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = vec![];
        for name in ["first", "second"] {
            let folder = dir.path().join(name);
            fs::create_dir(&folder).unwrap();
            let path = folder.join("SKILL.md");
            fs::write(&path, "x".repeat(80 * 1024)).unwrap();
            files.push(path);
        }
        let skills = json!({"roots":[dir.path()],"enabled":files});
        assert_eq!(
            instructions(&skills, "no specific skill").unwrap_err(),
            "skills_too_large"
        );
        assert!(instructions(&skills, "/second")
            .unwrap()
            .contains("Skill: second"));
        assert_eq!(
            instructions(&skills, "/first @second").unwrap_err(),
            "skills_too_large"
        );
    }

    #[test]
    fn only_enabled_skills_enter_system() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("group/проверка");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("SKILL.md");
        fs::write(
            &file,
            "---\nname: Greeting\ndescription: >\n  A local\n  rule\n---\nSay hello",
        )
        .unwrap();
        let mut config = json!({"roots":[dir.path()],"enabled":[]});
        let data = scan(&config["roots"]).unwrap();
        assert_eq!(data["items"][0]["description"], "A local rule");
        assert!(instructions(&config, "").unwrap().is_empty());
        config["enabled"] = json!([file]);
        assert!(instructions(&config, "").unwrap().contains("Say hello"));
        fs::write(&file, "a".repeat(BYTES + 1)).unwrap();
        assert!(instructions(&config, "").is_err());
        config["enabled"] = json!([dir.path().join("../SKILL.md")]);
        assert!(validate(&config).is_err());
    }
}
