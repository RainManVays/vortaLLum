//! Native vortaLLum transcripts. Import restores inert messages and their attachments.
use crate::{Api, Result, Store};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, Transaction};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

const LIMIT: usize = 32 * 1024 * 1024;

// Dense arrays of tiny JSON values can allocate hundreds of MiB despite the
// input byte limit. Count structure only, ignoring quoted message contents.
pub(super) fn within_structure_limit(source: &str) -> bool {
    let (mut quoted, mut escape, mut parts) = (false, false, 0usize);
    for b in source.bytes() {
        if escape {
            escape = false;
        } else if b == b'"' {
            quoted = !quoted;
        } else if quoted {
            escape = b == b'\\';
        } else if matches!(b, b'[' | b'{' | b',') {
            parts += 1;
            if parts > 524288 {
                return false;
            }
        }
    }
    true
}

fn parse(source: &str) -> Api<Value> {
    if source.len() > LIMIT || !within_structure_limit(source) {
        return Err("history_too_large".into());
    }
    serde_json::from_str(source.trim_start_matches('\u{feff}')).map_err(|_| "invalid_json".into())
}

fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// Only numeric measurements are portable. Exclude unknown fields even when
// the transcript came from an older local database.
fn usage(value: &Value) -> Value {
    let sample = |v: &Value| {
        let mut data = json!({});
        for key in [
            "prompt_tokens",
            "cache_n",
            "processed",
            "prompt_n",
            "completion_tokens",
            "total_tokens",
            "prompt_ms",
            "predicted_ms",
            "prompt_per_second",
            "predicted_per_second",
            "prompt_per_token_ms",
            "predicted_per_token_ms",
            "ttft_ms",
        ] {
            if v[key].as_f64().is_some_and(|x| x >= 0.0) {
                data[key] = v[key].clone();
            }
        }
        let mut budget = json!({});
        for key in ["window", "reserve", "input", "omitted", "remaining"] {
            if v["budget"][key].is_number() {
                budget[key] = v["budget"][key].clone();
            }
        }
        if budget != json!({}) {
            data["budget"] = budget
        }
        data
    };
    let mut data = sample(value);
    if let Some(calls) = value["calls"].as_array() {
        data["calls"] = Value::Array(calls.iter().take(24).map(sample).collect());
    }
    data
}

fn snapshot(tx: &Transaction, id: &str, include_content: bool) -> Result<Value> {
    let (title, updated): (String, i64) = tx.query_row(
        "SELECT title,updated_at FROM chats WHERE id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // Check the aggregate size before materializing base64 blobs.
    let size: i64 = tx.query_row(
        "SELECT COALESCE(SUM(length(CAST(json_remove(m.body,'$.tool_diagnostics','$.runner','$.code') AS BLOB))+
        CASE WHEN ?2 THEN (SELECT COALESCE(SUM(4*((length(a.content)+2)/3)),0) FROM message_attachments ma
        JOIN attachments a ON ma.attachment_id=a.id WHERE ma.message_seq=m.seq) ELSE 0 END),0)
        FROM messages m JOIN runs r ON r.id=m.run_id WHERE r.chat_id=?1",
        params![id,include_content],
        |row| row.get(0),
    )?;
    if size > LIMIT as i64 {
        return Err("history_too_large".into());
    }
    let mut turns = vec![];
    let mut runs = tx.prepare(
        "SELECT id,status,created_at,finished_at,usage FROM runs WHERE chat_id=?1 ORDER BY rowid",
    )?;
    let mut rows = runs.query([id])?;
    let mut msgs =
        tx.prepare("SELECT seq,body,created_at FROM messages WHERE run_id=?1 ORDER BY seq")?;
    let mut blobs = tx.prepare(
        "SELECT name,mime,sha256,CASE WHEN ?2 THEN content END,a.chat_id FROM message_attachments ma
        JOIN attachments a ON a.id=ma.attachment_id WHERE ma.message_seq=?1 ORDER BY ma.position",
    )?;
    while let Some(row) = rows.next()? {
        let run: String = row.get(0)?;
        let status: String = row.get(1)?;
        if status == "active" {
            return Err("busy".into());
        }
        let mut items = msgs.query([run])?;
        let mut messages = vec![];
        while let Some(item) = items.next()? {
            let mut raw: Value = serde_json::from_str(item.get_ref(1)?.as_str()?)?;
            let mut msg = json!({"created_at":item.get::<_,i64>(2)?});
            for key in [
                "role",
                "content",
                "tool_calls",
                "tool_call_id",
                "partial",
                "status",
                "diff",
            ] {
                if !raw[key].is_null() {
                    msg[key] = raw[key].take()
                }
            }
            let mut files = blobs.query(params![item.get::<_, i64>(0)?, include_content])?;
            let mut attachments = vec![];
            while let Some(file) = files.next()? {
                if file.get_ref(4)?.as_str()? != id {
                    return Err("invalid_attachment".into());
                }
                let mut attachment =
                    json!({"name":file.get_ref(0)?.as_str()?,"mime":file.get_ref(1)?.as_str()?});
                if include_content {
                    let content = file.get_ref(3)?.as_blob()?;
                    let digest = file.get_ref(2)?.as_str()?;
                    if hash(content) != digest {
                        return Err("attachment_changed".into());
                    }
                    attachment["sha256"] = digest.into();
                    attachment["base64"] = STANDARD.encode(content).into();
                }
                attachments.push(attachment);
            }
            if !attachments.is_empty() {
                msg["attachments"] = Value::Array(attachments)
            }
            messages.push(msg);
        }
        let mut item = json!({"status":status,"created_at":row.get::<_,i64>(2)?,"finished_at":row.get::<_,Option<i64>>(3)?,
            "usage":usage(&serde_json::from_str(row.get_ref(4)?.as_str()?)?)});
        item["messages"] = Value::Array(messages);
        turns.push(item);
    }
    let mut chat = json!({"id":id,"title":title,"updated_at":updated});
    chat["turns"] = Value::Array(turns);
    Ok(chat)
}

// Indented Markdown code blocks keep raw HTML, external image links and
// arbitrary code fences in user/model text inert.
fn markdown(tx: &Transaction, chat: &Value) -> Result<String> {
    let mut out = String::from("# vortaLLum\n\n");
    let mut timestamp = tx.prepare_cached("SELECT datetime(?1,'unixepoch')")?;
    fn block(out: &mut String, text: &str) {
        for line in text.split(['\n', '\r']) {
            out.push_str("    ");
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }
    block(&mut out, chat["title"].as_str().ok_or("invalid_title")?);
    for turn in chat["turns"].as_array().ok_or("invalid_turns")? {
        for msg in turn["messages"].as_array().ok_or("invalid_messages")? {
            let role = match msg["role"].as_str() {
                Some("user") => "User",
                Some("assistant") => "Assistant",
                Some("tool") => "Tool",
                _ => "Message",
            };
            let date: String = timestamp.query_row([msg["created_at"].as_i64()], |r| r.get(0))?;
            out.push_str(&format!("## {role} · {date} UTC\n\n"));
            if turn["status"] != "completed" {
                block(&mut out, turn["status"].as_str().unwrap_or_default());
            }
            if let Some(id) = msg["tool_call_id"].as_str() {
                block(&mut out, id)
            }
            if let Some(text) = msg["content"].as_str() {
                block(&mut out, text)
            }
            if let Some(diff) = msg["diff"].as_str() {
                block(&mut out, diff)
            }
            if let Some(calls) = msg["tool_calls"].as_array() {
                for call in calls {
                    block(&mut out, &serde_json::to_string_pretty(call)?);
                }
            }
            if let Some(files) = msg["attachments"].as_array() {
                for file in files {
                    block(
                        &mut out,
                        &format!(
                            "Attachment: {} ({})",
                            file["name"].as_str().ok_or("invalid_attachment")?,
                            file["mime"].as_str().ok_or("invalid_attachment")?
                        ),
                    );
                }
            }
        }
    }
    Ok(out)
}

type File = (String, String, Vec<u8>);
struct Message {
    at: i64,
    body: Value,
    files: Vec<File>,
}
struct Turn {
    start: i64,
    end: i64,
    status: String,
    messages: Vec<Message>,
    usage: Value,
}
struct Chat {
    title: String,
    updated: i64,
    turns: Vec<Turn>,
}

fn stamp(v: &Value) -> Result<i64> {
    v.as_i64()
        .filter(|n| (0..=253402300799).contains(n))
        .ok_or_else(|| "invalid_timestamp".into())
}

fn text(v: &Value, limit: usize) -> Result<&str> {
    v.as_str()
        .filter(|s| s.len() <= limit && !s.contains('\0'))
        .ok_or_else(|| "invalid_text".into())
}

fn ident(v: &Value) -> Result<&str> {
    let s = text(v, 256)?;
    if s.trim().is_empty() || s.chars().any(char::is_control) {
        return Err("invalid_id".into());
    }
    Ok(s)
}

fn files(v: &Value) -> Result<Vec<File>> {
    if v.is_null() {
        return Ok(vec![]);
    }
    let incoming = v.as_array().ok_or("invalid_attachments")?;
    if incoming.len() > 16 {
        return Err("invalid_attachments".into());
    }
    let mut result = vec![];
    for file in incoming {
        let name = text(&file["name"], 255)?;
        let mime = text(&file["mime"], 128)?;
        let data = STANDARD
            .decode(text(&file["base64"], LIMIT)?)
            .map_err(|_| "attachment_base64")?;
        if file["sha256"] != hash(&data) {
            return Err("attachment_checksum".into());
        }
        result.push((name.to_owned(), mime.to_owned(), data));
    }
    crate::attachments::validate(&result)?;
    Ok(result)
}

fn turn(meta: &Value) -> Result<Turn> {
    let msgs = meta["messages"].as_array().ok_or("invalid_messages")?;
    let mut messages = vec![];
    let mut pending = HashSet::new();
    let mut seen = HashSet::new();
    let mut done = false;
    for (i, msg) in msgs.iter().enumerate() {
        let role = msg["role"].as_str().ok_or("invalid_role")?;
        let expects_tool = !pending.is_empty();
        if (role == "user") != (i == 0)
            || (role == "tool") != expects_tool
            || done
            || !matches!(role, "user" | "assistant" | "tool")
        {
            return Err("invalid_turn_order".into());
        }
        let at = stamp(&msg["created_at"])?;
        let attachments = files(&msg["attachments"])?;
        let value = text(&msg["content"], LIMIT)?;
        if !attachments.is_empty() && role != "user" {
            return Err("invalid_attachment_role".into());
        }
        let mut body = json!({"role":role,"content":value});
        if role == "tool" {
            let id = ident(&msg["tool_call_id"])?;
            if !pending.remove(id) {
                return Err("unmatched_tool_result".into());
            }
            body["tool_call_id"] = json!(id);
            if let Some(diff) = msg["diff"].as_str() {
                body["diff"] = json!(diff)
            }
        } else if !msg["tool_call_id"].is_null() {
            return Err("unexpected_tool_id".into());
        }
        if let Some(status) = msg["status"].as_str() {
            // Imported results are inert. In-progress states could leave
            // an apparently live spinner or approval in historical messages.
            if status.len() > 64
                || status.chars().any(char::is_control)
                || matches!(status, "pending" | "executing" | "active")
            {
                return Err("invalid_status".into());
            }
            body["status"] = json!(status);
        }
        if msg["partial"] == true {
            body["partial"] = json!(true);
        }
        if !msg["tool_calls"].is_null() {
            let calls = msg["tool_calls"].as_array().ok_or("invalid_tool_calls")?;
            if !calls.is_empty() && role != "assistant" {
                return Err("invalid_tool_role".into());
            }
            let mut clean = vec![];
            for call in calls {
                let id = ident(&call["id"])?;
                let func = &call["function"];
                let name = ident(&func["name"])?;
                let args = text(&func["arguments"], LIMIT)?;
                if call["type"] != "function"
                    || !seen.insert(id)
                    || !within_structure_limit(args)
                    || !serde_json::from_str::<Value>(args).is_ok_and(|v| v.is_object())
                {
                    return Err("invalid_tool_call".into());
                }
                pending.insert(id);
                clean.push(
                    json!({"type":"function","id":id,"function":{"name":name,"arguments":args}}),
                );
            }
            if !clean.is_empty() {
                body["tool_calls"] = Value::Array(clean)
            }
        }
        done = role == "assistant" && pending.is_empty();
        messages.push(Message {
            at,
            body,
            files: attachments,
        });
    }
    if !pending.is_empty() || messages.is_empty() {
        return Err("incomplete_tool_group".into());
    }
    let status = match meta["status"].as_str() {
        Some(s @ ("completed" | "interrupted" | "failed" | "cancelled")) => s,
        _ => return Err("invalid_run_status".into()),
    };
    if status == "completed" && (!done || messages.iter().any(|m| m.body["partial"] == true)) {
        return Err("incomplete_turn".into());
    }
    let start = stamp(&meta["created_at"])?;
    let end = stamp(&meta["finished_at"])?;
    Ok(Turn {
        start,
        end,
        status: status.to_owned(),
        messages,
        usage: usage(&meta["usage"]),
    })
}

fn normalize(raw: &Value) -> Result<Chat> {
    ident(&raw["id"])?;
    let title = text(&raw["title"], 1024)?.to_owned();
    let updated = stamp(&raw["updated_at"])?;
    let turns = raw["turns"]
        .as_array()
        .ok_or("invalid_turns")?
        .iter()
        .map(turn)
        .collect::<Result<Vec<_>>>()?;
    Ok(Chat {
        title,
        updated,
        turns,
    })
}

fn save(tx: &Transaction, id: &str, chat: Chat, settings: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO chats(id,title,updated_at,settings) VALUES(?1,?2,?3,?4)",
        params![id, chat.title, chat.updated, settings],
    )?;
    for (i, t) in chat.turns.into_iter().enumerate() {
        let run = format!("{id}-{i}");
        tx.execute(
            "INSERT INTO runs(id,chat_id,request_hash,settings,status,usage,created_at,finished_at)
            VALUES(?1,?2,?1,'{}',?3,?4,?5,?6)",
            params![run, id, t.status, t.usage.to_string(), t.start, t.end],
        )?;
        for msg in t.messages {
            let m = msg.body;
            tx.execute(
                "INSERT INTO messages(run_id,body,created_at) VALUES(?1,?2,?3)",
                params![run, m.to_string(), msg.at],
            )?;
            let seq = tx.last_insert_rowid();
            if !msg.files.is_empty() {
                crate::attachments::import(tx, id, seq, msg.files)?
            }
            for call in m["tool_calls"].as_array().into_iter().flatten() {
                tx.execute("INSERT INTO tool_calls(run_id,call_id,fingerprint,status) VALUES(?1,?2,?3,'imported')",
                    params![run,call["id"].as_str(),hash(call["function"].to_string())])?;
            }
            if m["role"] == "tool" {
                let changed = tx.execute(
                    "UPDATE tool_calls SET status=?3, message_seq=?4, diff=?5
                     WHERE run_id=?1 AND call_id=?2 AND message_seq IS NULL",
                    params![
                        run,
                        m["tool_call_id"].as_str(),
                        m["status"].as_str().unwrap_or("imported"),
                        seq,
                        m["diff"].as_str()
                    ],
                )?;
                if changed != 1 {
                    return Err("unmatched_tool_result".into());
                }
            }
        }
    }
    Ok(())
}

fn exists(tx: &Transaction, id: &str) -> Result<bool> {
    Ok(tx
        .prepare_cached("SELECT 1 FROM chats WHERE id=?1")?
        .exists([id])?)
}

fn original_matches(tx: &Transaction, raw: &Value) -> Result<bool> {
    let id = ident(&raw["id"])?;
    if !exists(tx, id)? {
        return Ok(false);
    }
    let mut current = snapshot(tx, id, true)?;
    // Round-trip only the floating-point measurements. Re-encoding all
    // message text and base64 blobs would double peak memory on reimport.
    if current != *raw {
        for t in current["turns"].as_array_mut().unwrap() {
            t["usage"] = serde_json::from_str(&t["usage"].to_string())?;
        }
    }
    Ok(current == *raw)
}

impl Store {
    pub fn export_chat(&self, chat_id: &str, format: &str) -> Api<String> {
        let output = self
            .tx(|tx| {
                let chat = snapshot(tx, chat_id, format == "json")?;
                match format {
                    "json" => {
                        let mut doc = json!({"format":"vortaLLum","version":1});
                        doc["chat"] = chat;
                        Ok(serde_json::to_string(&doc)?)
                    }
                    "markdown" => markdown(tx, &chat),
                    _ => Err("unsupported_format".into()),
                }
            })
            .map_err(|e| e.to_string())?;
        if output.len() > LIMIT || (format == "json" && !within_structure_limit(&output)) {
            return Err("history_too_large".into());
        }
        Ok(output)
    }

    pub fn import_history(&self, source: &str, settings: &Value, commit: bool) -> Api<Value> {
        let mut doc = parse(source)?;
        doc.sort_all_objects();
        if doc["format"] != "vortaLLum" || doc["version"] != 1 {
            return Err("unsupported_history_version".into());
        }
        let raw = &doc["chat"];
        if !raw["turns"].is_array() {
            return Err("invalid_history".into());
        }
        if !settings.is_object() {
            return Err("invalid_config".into());
        }
        let mut safe = settings.clone();
        safe["workspace"] = Value::Null;
        safe["agent"] = json!(false);
        safe["policy"] = json!("ask_each");
        let id = format!("import-{}", hash(raw.to_string()));
        let mut summary = json!({
            "total":1,"imported":0,"duplicates":0,"skipped":0,
            "unsupported":[],"ids":[]
        });
        let chat = match normalize(raw) {
            Ok(chat) => chat,
            Err(error) => {
                summary["skipped"] = json!(1);
                summary["unsupported"] = json!([error.to_string()]);
                return Ok(summary);
            }
        };
        let times = chat
            .turns
            .iter()
            .flat_map(|t| t.messages.iter().map(|m| m.at));
        let first = times.clone().min().unwrap_or(chat.updated);
        let last = times.clone().max().unwrap_or(chat.updated);
        let files: usize = chat
            .turns
            .iter()
            .flat_map(|t| &t.messages)
            .map(|m| m.files.len())
            .sum();
        summary["preview"] = json!({"title":chat.title, "first":first, "last":last,
            "messages":times.count(), "files":files, "bytes":source.len()});
        self.tx(|tx| {
            let imported = exists(tx, &id)?;
            if imported || original_matches(tx, raw)? {
                summary["existing_id"] = if imported {
                    json!(id)
                } else {
                    raw["id"].clone()
                };
                summary["duplicates"] = json!(1);
            } else {
                if commit {
                    save(tx, &id, chat, &safe.to_string())?;
                    summary["ids"] = json!([id]);
                }
                summary["imported"] = json!(1);
            }
            Ok(summary)
        })
        .map_err(|e| e.to_string())
    }
}
