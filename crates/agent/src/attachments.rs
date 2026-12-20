//! A snapshot has one owner chat. Draft references and historical message
//! references are independent. There is no filesystem path in the snapshot.
use crate::{Api, Result, Store};
use rusqlite::{params, Transaction};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

type File = (String, String, Vec<u8>);
const MIB: usize = 1024 * 1024;

pub(super) fn migrate(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS attachments (
            id TEXT PRIMARY KEY NOT NULL DEFAULT (lower(hex(randomblob(16)))),
            chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            mime TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            content BLOB NOT NULL,
            UNIQUE(chat_id,name,sha256)
        );
        CREATE TABLE IF NOT EXISTS draft_attachments (
            chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            attachment_id TEXT NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
            PRIMARY KEY(chat_id,attachment_id)
        );
        CREATE TABLE IF NOT EXISTS message_attachments (
            message_seq INTEGER NOT NULL REFERENCES messages(seq) ON DELETE CASCADE,
            attachment_id TEXT NOT NULL REFERENCES attachments(id),
            position INTEGER NOT NULL,
            PRIMARY KEY(message_seq,attachment_id),
            UNIQUE(message_seq,position)
        );
        CREATE INDEX IF NOT EXISTS by_attachment ON message_attachments(attachment_id);
        PRAGMA user_version=2;",
    )?;
    Ok(())
}

#[derive(Default)]
struct Limits {
    count: usize,
    text: usize,
    total: usize,
}

impl Limits {
    fn add(&mut self, mime: &str, size: usize) -> Result<()> {
        self.count += 1;
        self.total += size;
        if mime.starts_with("image/") {
            if size > 8 * MIB {
                return Err("attachment_too_large".into());
            }
        } else {
            self.text += size;
        }
        if self.count > 16 || self.total > 16 * MIB || self.text > MIB {
            return Err("attachment_limit".into());
        }
        Ok(())
    }
}

fn validate_file((name, mime, bytes): &File) -> Result<()> {
    if name.is_empty()
        || name.len() > 255
        || name == "."
        || name == ".."
        || name.chars().any(|c| {
            c.is_control() || matches!(c,'/'|'\\'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return Err("invalid_attachment_name".into());
    }
    let valid = match mime.as_str() {
        kind if kind.starts_with("image/") => image_mime(bytes) == Some(kind),
        "application/json"
        | "application/toml"
        | "application/xml"
        | "application/yaml"
        | "application/javascript" => is_text(bytes),
        other
            if other.starts_with("text/")
                && other.len() > 5
                && other.len() <= 96
                && other[5..].bytes().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b'+')
                }) =>
        {
            is_text(bytes)
        }
        _ => false,
    };
    if !valid {
        return Err("unsupported_attachment".into());
    }
    Ok(())
}

fn is_text(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && !bytes.contains(&0)
        && !bytes.starts_with(b"GIF87a")
        && !bytes.starts_with(b"GIF89a")
        && !(bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        && std::str::from_utf8(bytes).is_ok()
}

pub(crate) fn validate(files: &[File]) -> Result<()> {
    let mut limits = Limits::default();
    for file in files {
        limits.add(&file.1, file.2.len())?;
        validate_file(file)?;
    }
    Ok(())
}

fn snapshot(tx: &Transaction, chat: &str, (name, mime, bytes): &File) -> Result<String> {
    let sha256 = format!("{:x}", Sha256::digest(bytes));
    tx.execute(
        "INSERT INTO attachments(chat_id,name,mime,sha256,content) VALUES(?1,?2,?3,?4,?5)
                ON CONFLICT(chat_id,name,sha256) DO NOTHING",
        params![chat, name, mime, sha256, bytes],
    )?;
    Ok(tx.query_row(
        "SELECT id FROM attachments WHERE chat_id=?1 AND name=?2 AND sha256=?3",
        params![chat, name, sha256],
        |r| r.get(0),
    )?)
}

fn link(tx: &Transaction, chat: &str, seq: i64, id: &str, position: usize) -> Result<()> {
    let n = tx.execute(
        "INSERT INTO message_attachments(message_seq,attachment_id,position)
         SELECT m.seq,a.id,?4 FROM messages m JOIN runs r ON r.id=m.run_id
         JOIN attachments a ON a.chat_id=r.chat_id
         WHERE r.chat_id=?1 AND m.seq=?2 AND a.id=?3 AND json_extract(m.body,'$.role')='user'",
        params![chat, seq, id, i64::try_from(position)?],
    )?;
    if n != 1 {
        return Err("invalid_attachment".into());
    }
    Ok(())
}

pub(crate) fn import(tx: &Transaction, chat: &str, seq: i64, files: Vec<File>) -> Result<()> {
    validate(&files)?;
    let mut seen = HashSet::new();
    for (index, file) in files.iter().enumerate() {
        let id = snapshot(tx, chat, file)?;
        if seen.insert(id.clone()) {
            link(tx, chat, seq, &id, index)?;
        }
    }
    Ok(())
}

fn metadata(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(
        json!({"id":row.get::<_,String>(0)?,"name":row.get::<_,String>(1)?,
        "mime":row.get::<_,String>(2)?,"bytes":row.get::<_,u32>(3)?}),
    )
}

pub(super) fn drafts(tx: &Transaction, chat: &str) -> Result<Value> {
    let mut query = tx.prepare_cached(
        "SELECT a.id,a.name,a.mime,length(a.content) FROM attachments a
         JOIN draft_attachments d ON d.attachment_id=a.id AND d.chat_id=a.chat_id
         WHERE a.chat_id=?1 ORDER BY d.rowid",
    )?;
    let rows = query
        .query_map([chat], metadata)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut limits = Limits::default();
    for row in &rows {
        limits.add(
            row["mime"].as_str().unwrap(),
            row["bytes"].as_u64().unwrap() as usize,
        )?;
    }
    Ok(Value::Array(rows))
}

pub(super) fn message_files(tx: &Transaction, chat: &str, seq: i64) -> Result<Value> {
    let mut query = tx.prepare_cached(
        "SELECT a.id,a.name,a.mime,length(a.content) FROM attachments a
         JOIN message_attachments ma ON ma.attachment_id=a.id
         WHERE ma.message_seq=?1 AND a.chat_id=?2 ORDER BY ma.position",
    )?;
    let rows = query
        .query_map(params![seq, chat], metadata)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

impl Store {
    pub fn stage_attachments(&self, chat: &str, files: Vec<File>) -> Api<Value> {
        self.tx(|tx| {
            if !tx
                .prepare("SELECT 1 FROM chats WHERE id=?1")?
                .exists([chat])?
            {
                return Err("chat_not_found".into());
            }
            for file in files {
                Limits::default().add(&file.1, file.2.len())?;
                validate_file(&file)?;
                let id = snapshot(tx, chat, &file)?;
                tx.execute(
                    "INSERT INTO draft_attachments(chat_id,attachment_id) VALUES(?1,?2)
                     ON CONFLICT(chat_id,attachment_id) DO NOTHING",
                    params![chat, id],
                )?;
            }
            drafts(tx, chat)
        })
        .map_err(|e| e.to_string())
    }

    pub fn remove_attachment(&self, chat: &str, id: &str) -> Api<Value> {
        self.tx(|tx| {
            if tx.execute(
                "DELETE FROM draft_attachments WHERE chat_id=?1 AND attachment_id=?2",
                params![chat, id],
            )? != 1
            {
                return Err("invalid_attachment".into());
            }
            tx.execute(
                "DELETE FROM attachments WHERE chat_id=?1 AND id=?2 AND NOT EXISTS
                    (SELECT 1 FROM message_attachments WHERE attachment_id=?2)",
                params![chat, id],
            )?;
            drafts(tx, chat)
        })
        .map_err(|e| e.to_string())
    }
}

pub(super) fn attach(tx: &Transaction, chat: &str, seq: i64, request: &Value) -> Result<()> {
    let Some(value) = request.get("attachment_ids") else {
        return Ok(());
    };
    let ids = value.as_array().ok_or("invalid_attachment")?;
    if ids.len() > 16 {
        return Err("attachment_limit".into());
    }
    let mut seen = HashSet::new();
    let mut query =
        tx.prepare_cached("SELECT 1 FROM draft_attachments WHERE chat_id=?1 AND attachment_id=?2")?;
    for (index, id) in ids.iter().enumerate() {
        let id = id.as_str().ok_or("invalid_attachment")?;
        if !seen.insert(id) || !query.exists(params![chat, id])? {
            return Err("invalid_attachment".into());
        }
        link(tx, chat, seq, id, index)?;
    }
    Ok(())
}

pub(super) fn image_part(mime: &str, bytes: &[u8]) -> Value {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut url = format!("data:{mime};base64,");
    STANDARD.encode_string(bytes, &mut url);
    json!({"type":"image_url","image_url":{"url":url}})
}

pub(super) fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

// Keep the user role even for images returned by a tool. Both engines require it.
// Only the model-facing copy receives pixels. Tool results stay small in the journal.
pub(super) fn add_image(msg: &mut Value, label: &str, image: Value) -> Result<()> {
    let content = &mut msg["content"];
    if let Value::String(text) = content {
        *content = json!([{"type":"text","text":text}]);
    }
    let parts = content.as_array_mut().ok_or("invalid_message")?;
    if parts.iter().filter(|v| v["type"] == "image_url").count() >= 8 {
        return Err("image_limit".into());
    }
    parts.push(json!({"type":"text","text":format!("\n[Image {}]\n",json!(label))}));
    parts.push(image);
    Ok(())
}

// Enrich only the model-facing copy. UI history and FTS keep the exact user text.
pub(super) fn expand(
    tx: &Transaction,
    chat: &str,
    seq: i64,
    msg: &mut Value,
    current: bool,
    vision: bool,
) -> Result<()> {
    if msg["role"] != "user" {
        return Ok(());
    }
    let mut query = tx.prepare_cached(
        "SELECT a.name,a.mime,CASE WHEN ?3 OR a.mime NOT LIKE 'image/%' THEN a.content END,a.sha256
         FROM attachments a JOIN message_attachments ma ON ma.attachment_id=a.id
         WHERE ma.message_seq=?1 AND a.chat_id=?2 ORDER BY ma.position",
    )?;
    let mut rows = query.query(params![seq, chat, vision])?;
    let Value::String(text) = &mut msg["content"] else {
        return Err("invalid_message".into());
    };
    let mut images = vec![];
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let mime: String = row.get(1)?;
        let image = mime.starts_with("image/");
        if image && (!vision || images.len() >= 8) {
            if current {
                return Err(if vision {
                    "image_limit"
                } else {
                    "unsupported_capability: vision"
                }
                .into());
            }
            text.push_str("\n\n[Earlier image omitted]");
            continue;
        }
        let bytes = row.get_ref(2)?.as_blob()?;
        let hash = row.get_ref(3)?.as_str()?;
        if hash != format!("{:x}", Sha256::digest(bytes)) {
            return Err("attachment_changed".into());
        }
        if image {
            images.push((name, image_part(&mime, bytes)));
        } else {
            let header = json!({"name":name,"mime":mime,"bytes":bytes.len()});
            text.push_str(&format!("\n\n[Attachment {header}]\n"));
            text.push_str(std::str::from_utf8(bytes)?);
            text.push_str("\n[/Attachment]");
        }
    }
    for (name, image) in images {
        add_image(msg, &name, image)?;
    }
    Ok(())
}

pub(super) fn finish(tx: &Transaction, run: &str, status: &str) -> Result<()> {
    if status == "completed" {
        tx.execute(
            "DELETE FROM draft_attachments WHERE chat_id=(SELECT chat_id FROM runs WHERE id=?1)
             AND attachment_id IN (
                 SELECT attachment_id FROM message_attachments ma JOIN messages m
                 ON m.seq=ma.message_seq WHERE m.run_id=?1
             )",
            [run],
        )?;
    } else {
        tx.execute(
            "UPDATE chats SET draft=COALESCE((
                SELECT json_extract(body,'$.content') FROM messages
                WHERE run_id=?1 AND json_extract(body,'$.role')='user' ORDER BY seq LIMIT 1
             ),'') WHERE draft='' AND id=(SELECT chat_id FROM runs WHERE id=?1)",
            [run],
        )?;
    }
    Ok(())
}
