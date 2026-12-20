//! Shared selection for diagnostic previews and inference. Executable
//! definitions never become fields of a model-facing function schema.
use super::{default_tool_names, external, name, object, requires_workspace, schemas, tool};
use crate::{sandbox, tools, Api, Result};
use serde_json::{json, Value};
use std::collections::HashSet;

fn custom_name(key: &str) -> bool {
    key.strip_prefix("custom_").is_some_and(|s| {
        s.len() <= 56
            && s.starts_with(|c: char| c.is_ascii_lowercase())
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    })
}

pub(super) fn valid_source(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn catalog(value: &Value) -> Result<&[Value]> {
    if value.is_null() {
        return Ok(&[]);
    }
    let entries = value
        .as_array()
        .filter(|v| v.len() <= 32)
        .ok_or("invalid_config: tools_catalog")?;
    let mut keys = HashSet::new();
    for entry in entries {
        let key = entry["name"].as_str().ok_or("invalid_config: tool.name")?;
        if !custom_name(key) || !keys.insert(key) {
            return Err("invalid_config: tool.name".into());
        }
        if !matches!(entry["runner"].as_str(), Some("run_bash" | "run_python")) {
            return Err("invalid_config: tool.runner".into());
        }
        for (field, max) in [("description", 512), ("code", 16384)] {
            if !entry[field]
                .as_str()
                .is_some_and(|v| v.len() <= max && valid_source(v))
            {
                return Err(format!("invalid_config: tool.{field}").into());
            }
        }
        if entry.as_object().is_none_or(|obj| obj.len() != 4) {
            return Err("invalid_config: tools_catalog".into());
        }
    }
    Ok(entries)
}

fn check_names(settings: &Value, entries: Option<&[Value]>) -> Api<()> {
    let Some(tools) = settings.get("tools") else {
        return Ok(());
    };
    let mut seen = HashSet::new();
    for tool in tools.as_array().ok_or("invalid_config: tools")? {
        let key = tool.as_str().ok_or("invalid_config: tools")?;
        let known = schemas().iter().any(|s| name(s) == key)
            || custom_name(key)
                && entries.is_none_or(|list| list.iter().any(|item| item["name"] == key));
        if !known || !seen.insert(key) {
            return Err("invalid_config: tools".into());
        }
    }
    Ok(())
}

pub fn validate_tool_names(settings: &Value) -> Api<()> {
    check_names(settings, None)
}

pub fn validate_tool_catalog(profiles: &Value) -> Api<()> {
    let entries = catalog(&profiles["tools_catalog"]).map_err(|e| e.to_string())?;
    check_names(&profiles["common"], Some(entries))?;
    for layer in profiles["overrides"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        check_names(layer, Some(entries))?;
    }
    Ok(())
}

pub fn permission(key: &str, settings: &Value) -> &'static str {
    use super::GrantScope::{FileEdit, FolderRead};
    match (key, settings["policy"].as_str(), super::grant_scope(key)) {
        ("todowrite", _, _) => "auto",
        ("ask_user_question", _, _) => "answer",
        (_, Some("host"), _) => "host",
        (_, Some("full"), _) => "full",
        (_, Some("approve"), FolderRead | FileEdit) => "approve",
        (_, Some("read"), FolderRead) => "read",
        _ => "allow_once",
    }
}

fn limits(key: &str) -> Value {
    match key {
        "run_bash" | "run_python" => {
            json!({"timeout_seconds":30,"read_only":true,"hidden_files":true,"memory_mib":512,"stream_bytes":4800})
        }
        "web_search" | "fetch_url" | "download_file" => {
            json!({"https_port":443,"redirects":false,"response_bytes":2097152,"text_bytes":65536,"new_file_only":key=="download_file"})
        }
        "todowrite" => json!({"items":32,"in_progress":1}),
        "ask_user_question" => json!({"options":8,"question_bytes":4096}),
        "read_image" => json!({"files":1,"file_bytes":tools::MAX_FILE}),
        "read_file" | "read_multiple_files" => json!({
            "files":if key=="read_file" {1} else {16},
            "file_bytes":tools::MAX_FILE, "excerpt_bytes":tools::PAGE,"text_bytes":tools::MAX_TEXT
        }),
        "apply_changes" => json!({"files":1,"operations":16,"text_bytes":65536}),
        _ => json!({"text_bytes":65536}),
    }
}

pub struct Selection {
    pub schemas: Vec<Value>,
    pub report: Value,
}

impl Selection {
    pub fn snapshot(&self) -> Value {
        let mut report = self.report.clone();
        for row in report["tools"].as_array_mut().unwrap() {
            row.as_object_mut().unwrap().retain(|k, _| {
                matches!(
                    k.as_str(),
                    "name" | "selected" | "available" | "reasons" | "permission"
                )
            });
        }
        report
    }
}

pub fn enabled(request: &Value, demo: bool) -> Result<Selection> {
    let entries = catalog(&request["tools_catalog"])?;
    let settings = &request["settings"];
    check_names(settings, Some(entries))?;
    let agent = request["agent"] == true;
    let selected = settings
        .get("tools")
        .cloned()
        .unwrap_or_else(|| json!(default_tool_names()));
    let workspace = request["workspace"].as_str().filter(|s| !s.is_empty());
    let invalid_workspace =
        workspace.is_some() && tools::Workspace::open(workspace, false).is_err();
    let sandbox = sandbox::installed();
    let host = settings["policy"] == "host" && !demo;
    let mut enabled = vec![];
    let mut rows = vec![];
    let mut register = |mut schema: Value, runner: Option<&str>| {
        if host && runner.is_some() {
            match name(&schema) {
                "run_bash" => schema["function"]["description"]=json!("Run Bash as the current OS user. Real filesystem and network access. 30 second timeout."),
                "run_python" => schema["function"]["description"]=json!("Run Python 3 as the current OS user. Real filesystem and network access. 30 second timeout."),
                _ => ()
            }
        }
        let key = name(&schema);
        let selected = selected.as_array().unwrap().iter().any(|v| v == key);
        let mut reasons = Vec::new();
        if !agent {
            reasons.push("agent_off");
        }
        if key == "read_image" && (demo || request["vision"] != true) {
            reasons.push("vision_unavailable");
        }
        if !selected {
            reasons.push("not_selected");
        }
        if requires_workspace(key) && !(host && runner.is_some() && workspace.is_none()) {
            if invalid_workspace {
                reasons.push("invalid_workspace");
            } else if workspace.is_none() && (!demo || external(key) || runner.is_some()) {
                reasons.push("workspace_required");
            }
        }
        if let Some(program) = runner {
            if !sandbox && !host {
                reasons.push("sandbox_unavailable");
            }
            if !sandbox::runner_installed(program) {
                reasons.push("runner_unavailable");
            }
        }
        let mut row = json!({
            "name":key,"selected":selected,"available":reasons.is_empty(),"reasons":reasons,
            "permission":permission(key,settings),"schema":schema,"workspace":requires_workspace(key),
            "network":matches!(key,"fetch_url"|"download_file"|"web_search"),"limits":limits(runner.unwrap_or(key))
        });
        if let Some(program) = runner {
            row["runner"] = json!(program);
            if host {
                row["workspace"] = false.into();
                row["limits"] = json!({"timeout_seconds":30,"host":true,"network":true,"stream_bytes":4800,"risk_review":true});
            }
        }
        if reasons.is_empty() {
            enabled.push(schema);
        }
        rows.push(row);
    };
    for schema in schemas() {
        let key = name(schema);
        register(
            schema.clone(),
            matches!(key, "run_bash" | "run_python").then_some(key),
        );
    }
    for entry in entries {
        let schema = tool(
            entry["name"].as_str().unwrap(),
            entry["description"].as_str().unwrap(),
            object(json!({}), &[]),
        );
        register(schema, entry["runner"].as_str());
    }
    let report = json!({"tools":rows,"sandbox":sandbox,"agent":agent,"sent":false,"demo":demo});
    Ok(Selection {
        schemas: enabled,
        report,
    })
}

pub fn tool_diagnostics(request: &Value, demo: bool) -> Api<Value> {
    enabled(request, demo)
        .map(|s| s.report)
        .map_err(|e| e.to_string())
}
