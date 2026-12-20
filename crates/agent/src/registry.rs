//! Shared schemas for inference, user selection and strict argument validation.
use crate::{tools, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::OnceLock;

fn object(props: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
}

fn array(item: Value, max: usize) -> Value {
    json!({"type":"array","items":item,"minItems":1,"maxItems":max})
}

fn tool(name: &str, description: &str, parameters: Value) -> Value {
    json!({"type":"function","function":{"name":name,"description":description,"parameters":parameters}})
}

fn schemas() -> &'static [Value] {
    static ALL: OnceLock<Vec<Value>> = OnceLock::new();
    ALL.get_or_init(||{
        let text=json!({"type":"string"});
        let path=json!({"type":"string","description":"Relative to the project folder"});
        let operation=object(json!({
            "kind":{"type":"string","enum":["replace","delete","insert_after"]},
            "old":text,"new":text,"anchor":text,"text":text
        }),&["kind"]);
        let change=object(json!({"path":path,"operations":array(operation,16)}),&["path","operations"]);
        let todo=object(json!({
            "content":text,"status":{"type":"string","enum":["pending","in_progress","completed"]}
        }),&["content","status"]);
        vec![
            tool("read_file","Read a relative project path only (UTF-8, up to 8 MiB). System paths are forbidden. Large files return an excerpt. For more, pass next_offset as offset, or request inclusive 1-based lines.",
                object(json!({"path":path,
                    "offset":{"type":"integer","minimum":0,"description":"Byte offset for continuation"},
                    "start_line":{"type":"integer","minimum":1},
                    "end_line":{"type":"integer","minimum":1}
                }),&["path"])),
            tool("read_multiple_files","Read up to 16 UTF-8 files. Large files return opening excerpts. Continue with read_file.",
                object(json!({"paths":array(path.clone(),16)}),&["paths"])),
            tool("read_image","View a PNG, JPEG, GIF or WebP image in the project (up to 8 MiB). Pixels are added to this turn.",
                object(json!({"path":path}),&["path"])),
            tool("directory_tree","List visible files under a directory. Use . for the entire project.",
                object(json!({"path":path}),&["path"])),
            tool("glob","Find matching files relative to path (default .). Example: **/*.rs",
                object(json!({"pattern":text,"path":path}),&["pattern"])),
            tool("search_content","Search for literal text under a directory. Use . for the entire project.",
                object(json!({"path":path,"pattern":text}),&["path","pattern"])),
            tool("write_file","Create a UTF-8 file or overwrite one read this turn.",
                object(json!({"path":path,"content":text}),&["path","content"])),
            tool("replace_in_file","Replace a unique exact string in a file read this turn.",
                object(json!({"path":path,"old_str":text,"new_str":text}),
                    &["path","old_str","new_str"])),
            tool("apply_changes",concat!(
                "Apply sequential unique exact edits to one file read this turn. ",
                "Use replace(old,new), delete(old), or insert_after(anchor,text). ",
                "Set dry_run to true to return a diff without writing."),
                object(json!({"changes":array(change,1),"dry_run":{"type":"boolean"}}),&["changes"])),
            tool("todowrite","Update the full task list. Only one task may be in progress.",
                object(json!({"todos":array(todo,32)}),&["todos"])),
            tool("ask_user_question","Ask the user one question. Optionally suggest choices.",
                object(json!({"question":text,"options":array(text.clone(),8)}),&["question"])),
            tool("run_bash","Run a Bash command on the local Linux computer. CPU model command: grep -m1 'model name' /proc/cpuinfo. Use nproc for thread count. Read-only /work, no /sys or network, 30s timeout.",
                object(json!({"command":text}), &["command"])),
            tool("run_python","Run Python 3 in a sandbox. Read-only /work. No network. 30 second timeout.",
                object(json!({"code":text}), &["code"])),
            tool("fetch_url","Fetch text from a public HTTPS URL with no redirects.",
                object(json!({"url":text}), &["url"])),
            tool("download_file","Download up to 2 MiB over HTTPS to a new project file.",
                object(json!({"url":text,"path":path}), &["url","path"])),
            tool("web_search","Search the public Web via DuckDuckGo.",
                object(json!({"query":text}), &["query"]))
        ]
    })
}

fn name(schema: &Value) -> &str {
    schema["function"]["name"].as_str().unwrap()
}

pub fn tool_names() -> Vec<String> {
    schemas().iter().map(|s| name(s).to_owned()).collect()
}

pub enum GrantScope {
    FolderRead,
    FileEdit,
    Bash,
    Exact,
}

pub fn grant_scope(name: &str) -> GrantScope {
    match name {
        "read_file"
        | "read_image"
        | "read_multiple_files"
        | "glob"
        | "directory_tree"
        | "search_content" => GrantScope::FolderRead,
        "write_file" | "replace_in_file" | "apply_changes" => GrantScope::FileEdit,
        "run_bash" => GrantScope::Bash,
        _ => GrantScope::Exact,
    }
}

pub fn external(name: &str) -> bool {
    matches!(
        name,
        "run_bash" | "run_python" | "fetch_url" | "download_file" | "web_search"
    )
}

pub fn default_tool_names() -> Vec<String> {
    tool_names().into_iter().filter(|n| !external(n)).collect()
}

pub fn requires_workspace(name: &str) -> bool {
    !matches!(
        name,
        "todowrite" | "ask_user_question" | "fetch_url" | "web_search"
    )
}

#[path = "selection.rs"]
mod selection;
pub use selection::{
    enabled, permission, tool_diagnostics, validate_tool_catalog, validate_tool_names,
};

fn conforms(data: &Value, schema: &Value) -> bool {
    match schema["type"].as_str() {
        Some("object") => data.as_object().is_some_and(|fields| {
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .all(|k| fields.contains_key(k.as_str().unwrap()))
                && fields
                    .iter()
                    .all(|(k, v)| conforms(v, &schema["properties"][k]))
        }),
        Some("array") => data.as_array().is_some_and(|a| {
            !a.is_empty()
                && a.len() <= schema["maxItems"].as_u64().unwrap() as usize
                && a.iter().all(|item| conforms(item, &schema["items"]))
        }),
        Some("string") => data.as_str().is_some_and(|s| {
            !s.contains('\0')
                && s.len() <= 65536
                && schema["enum"]
                    .as_array()
                    .is_none_or(|choices| choices.contains(data))
        }),
        Some("boolean") => data.is_boolean(),
        Some("integer") => data
            .as_u64()
            .is_some_and(|n| n >= schema["minimum"].as_u64().unwrap_or(0)),
        _ => false,
    }
}

pub fn validate(tool: &str, args: &mut Value, enabled: &[Value]) -> Result<()> {
    let schema = enabled.iter().find(|s| name(s) == tool).ok_or_else(|| {
        if schemas().iter().any(|s| name(s) == tool) || tool.starts_with("custom_") {
            "permission_denied"
        } else {
            "unsupported_tool"
        }
    })?;
    if !conforms(args, &schema["function"]["parameters"])
        || args["pattern"] == ""
        || args["old_str"] == ""
    {
        return Err("invalid_arguments".into());
    }
    match tool {
        "run_bash" | "run_python" => {
            let code = args[if tool == "run_bash" {
                "command"
            } else {
                "code"
            }]
            .as_str()
            .unwrap();
            if !selection::valid_source(code) {
                return Err("invalid_command".into());
            }
        }
        "web_search" | "fetch_url" | "download_file" => {
            crate::web::validate(tool, args)?;
            if tool == "download_file" {
                tools::validate_path(&mut args["path"])?;
            }
        }
        "read_multiple_files" => {
            let mut seen = HashSet::new();
            for p in args["paths"].as_array_mut().unwrap() {
                tools::validate_path(p)?;
                if !seen.insert(p.as_str().unwrap().to_owned()) {
                    return Err("duplicate_path".into());
                }
            }
        }
        "glob" => {
            if args.get("path").is_none() {
                args["path"] = ".".into();
            }
            tools::validate_path(&mut args["path"])?;
            tools::file_pattern(args["pattern"].as_str().unwrap())?;
        }
        "apply_changes" => {
            let change = &mut args["changes"][0];
            tools::validate_path(&mut change["path"])?;
            for op in change["operations"].as_array().unwrap() {
                let fields = match op["kind"].as_str() {
                    Some("replace") => &["old", "new"][..],
                    Some("insert_after") => &["anchor", "text"][..],
                    _ => &["old"][..],
                };
                if op.as_object().unwrap().len() != fields.len() + 1
                    || fields.iter().any(|&field| op.get(field).is_none())
                    || op[fields[0]] == ""
                {
                    return Err("invalid_edit".into());
                }
            }
        }
        "ask_user_question" => {
            let question = args["question"].as_str().unwrap();
            if question.trim().is_empty() || question.len() > 4096 {
                return Err("invalid_question".into());
            }
            if let Some(options) = args["options"].as_array() {
                let mut seen = HashSet::new();
                for opt in options {
                    let s = opt.as_str().unwrap().trim();
                    if s.is_empty() || s.len() > 512 || !seen.insert(s) {
                        return Err("invalid_question".into());
                    }
                }
            }
        }
        "todowrite" => {
            let tasks = args["todos"].as_array().unwrap();
            if tasks
                .iter()
                .filter(|t| t["status"] == "in_progress")
                .count()
                > 1
                || tasks.iter().any(|t| {
                    let s = t["content"].as_str().unwrap();
                    s.trim().is_empty() || s.len() > 1024
                })
            {
                return Err("invalid_todos".into());
            }
        }
        key if key.starts_with("custom_") => (),
        _ => tools::validate_path(&mut args["path"])?,
    }
    Ok(())
}
