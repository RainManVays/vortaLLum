//! Single-writer chat store and transport-independent local agent.
#![forbid(unsafe_code)]
mod agent;
mod attachments;
mod child_io;
mod demo;
mod history;
mod registry;
mod sandbox;
mod tools;
mod web;

pub use agent::Generate;
pub use registry::{
    default_tool_names, tool_diagnostics, tool_names, validate_tool_catalog, validate_tool_names,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Api<T> = std::result::Result<T, String>;

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}

#[derive(Clone)]
pub struct Store(Arc<Mutex<Connection>>);

fn message(tx: &Transaction, run: &str, body: &Value) -> Result<i64> {
    tx.execute(
        "INSERT INTO messages(run_id,body) VALUES(?1,?2)",
        params![run, body.to_string()],
    )?;
    Ok(tx.last_insert_rowid())
}

fn tool_result(tx: &Transaction, run: &str, id: &str, status: &str, text: &str) -> Result<()> {
    record_tool_result(tx, run, id, status, text, None)
}

fn record_tool_result(
    tx: &Transaction,
    run: &str,
    id: &str,
    status: &str,
    text: &str,
    custom: Option<&Value>,
) -> Result<()> {
    let diff: Option<String> = tx.query_row(
        "SELECT diff FROM tool_calls WHERE run_id=?1 AND call_id=?2 AND message_seq IS NULL",
        params![run, id],
        |row| row.get(0),
    )?;
    let mut body =
        json!({"role":"tool","content":text,"tool_call_id":id,"status":status,"diff":diff});
    if let Some(source) = custom {
        body["runner"] = source["runner"].clone();
        body["code"] = source["code"].clone();
    }
    let seq = message(tx, run, &body)?;
    tx.execute(
        "UPDATE tool_calls SET status=?3, message_seq=?4 WHERE run_id=?1 AND call_id=?2",
        params![run, id, status, seq],
    )?;
    Ok(())
}

// Closing an interrupted turn completes the protocol pair with an explicit
// unknown outcome. No filesystem operation is replayed during recovery.
fn finish(tx: &Transaction, run: &str, status: &str, answer: Option<&Value>) -> Result<()> {
    let mut pending = tx.prepare("SELECT call_id,status FROM tool_calls WHERE run_id=?1 AND message_seq IS NULL ORDER BY rowid")?;
    let rows = pending
        .query_map([run], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, state) in rows {
        if state == "executing" {
            tool_result(
                tx,
                run,
                &id,
                "unknown",
                "Execution interrupted. Check changes before proceeding.",
            )?;
        } else {
            tool_result(tx, run, &id, "cancelled", "Cancelled before execution.")?;
        }
    }
    let partial: String = tx.query_row(
        "SELECT partial FROM runs WHERE id=?1 AND status='active'",
        [run],
        |row| row.get(0),
    )?;
    if let Some(msg) = answer {
        message(tx, run, msg)?;
    } else if !partial.is_empty() {
        message(
            tx,
            run,
            &json!({"role":"assistant","content":partial,"partial":true,"status":status}),
        )?;
    }
    attachments::finish(tx, run, status)?;
    tx.execute(
        "UPDATE runs SET status=?2,partial='',finished_at=unixepoch() WHERE id=?1",
        params![run, status],
    )?;
    tx.execute(
        "UPDATE chats SET updated_at=unixepoch() WHERE id=(SELECT chat_id FROM runs WHERE id=?1)",
        [run],
    )?;
    Ok(())
}

fn chat_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let settings = row.get::<_, String>(4)?;
    let settings: Value = serde_json::from_str(&settings).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(
        json!({"id":row.get::<_,String>(0)?,"title":row.get::<_,String>(1)?,
        "updated_at":row.get::<_,i64>(2)?,"draft":row.get::<_,String>(3)?,"settings":settings}),
    )
}

fn chat_summary(tx: &Transaction, id: &str) -> Result<Value> {
    Ok(tx
        .query_row(
            "SELECT id,title,updated_at,draft,settings FROM chats WHERE id=?1",
            [id],
            chat_row,
        )
        .optional()?
        .ok_or("chat_not_found")?)
}

fn read_chat(tx: &Transaction, id: &str) -> Result<Value> {
    let mut chat = chat_summary(tx, id)?;
    chat["attachments"] = attachments::drafts(tx, id)?;
    let mut q = tx.prepare(
        "SELECT m.body,r.id,r.status,
          CASE WHEN m.seq=(SELECT max(seq) FROM messages WHERE run_id=r.id) THEN r.usage END,
          CASE WHEN json_extract(m.body,'$.role')='assistant' THEN
            json_object('preset',json_extract(r.settings,'$.preset'),
              'engine',json_extract(r.settings,'$.engine'),'context',json_extract(r.settings,'$.context')) END, m.seq,m.created_at,t.decision
          FROM messages m JOIN runs r ON r.id=m.run_id
          LEFT JOIN tool_calls t ON t.message_seq=m.seq
          WHERE m.seq IN (
              SELECT seq FROM messages m2 JOIN runs r2 ON r2.id=m2.run_id WHERE r2.chat_id=?1
          ) ORDER BY m.seq",
    )?;
    let mut rows = q.query([id])?;
    let mut messages = vec![];
    while let Some(row) = rows.next()? {
        let mut msg: Value = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        if !matches!(msg["role"].as_str(), Some("user" | "assistant" | "tool"))
            || !msg["content"].is_string()
        {
            return Err("invalid_message".into());
        }
        msg["run_id"] = row.get::<_, String>(1)?.into();
        msg["run_status"] = row.get::<_, String>(2)?.into();
        msg["created_at"] = row.get::<_, i64>(6)?.into();
        if let Some(raw) = row.get::<_, Option<String>>(3)? {
            let usage: Value = serde_json::from_str(&raw)?;
            if usage["prompt_tokens"].is_number() || usage["calls"].is_array() {
                msg["usage"] = usage;
            }
        }
        if let Some(raw) = row.get::<_, Option<String>>(4)? {
            msg["profile"] = serde_json::from_str(&raw)?;
        }
        if msg["role"] == "tool" {
            if let Some(decision) = row.get::<_, Option<String>>(7)? {
                msg["tool_decision"] = decision.into();
            }
            if msg["status"].is_string() {
                msg["tool_status"] = msg["status"].clone();
            }
            if msg["diff"].is_string() {
                msg["tool_diff"] = msg["diff"].clone();
            }
        }
        msg["attachments"] = if msg["role"] == "user" {
            attachments::message_files(tx, id, row.get(5)?)?
        } else {
            json!([])
        };
        messages.push(msg);
    }
    chat["messages"] = Value::Array(messages);
    Ok(chat)
}

// Early releases could leave a 0644 SQLite file in a private directory.
// Restrict permissions on the verified descriptor, never through an alias.
fn protect_database(path: &Path) -> Result<()> {
    let before = path.symlink_metadata()?;
    if !before.is_file() || before.nlink() != 1 {
        return Err("unsafe_database_permissions".into());
    }
    if before.mode() & 0o077 == 0 {
        return Ok(());
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || before.dev() != meta.dev()
        || before.ino() != meta.ino()
        || meta.mode() & 0o600 != 0o600
    {
        return Err("unsafe_database_permissions".into());
    }
    if meta.len() != 0 {
        let mut header = [0u8; 16];
        file.read_exact_at(&mut header, 0)?;
        if &header != b"SQLite format 3\0" {
            return Err("invalid_database".into());
        }
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

fn snapshot_before_migration(conn: &Connection, path: &Path, extension: &str) -> Result<()> {
    let dir = path.parent().ok_or("missing_parent")?;
    let tmp = tempfile::Builder::new()
        .prefix("history-")
        .suffix(extension)
        .tempfile_in(dir)?;
    conn.execute(
        "VACUUM INTO ?1",
        [tmp.path().to_str().ok_or("invalid_backup_path")?],
    )?;
    tmp.as_file().sync_all()?;
    let backup = path.with_extension(extension);
    if backup.exists() {
        tmp.keep()?;
    } else {
        tmp.persist_noclobber(backup)?;
    }
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Api<Self> {
        Self::init(path).map_err(|e| e.to_string())
    }

    fn init(path: &Path) -> Result<Self> {
        if path != Path::new(":memory:") {
            match std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(path)
            {
                Ok(_) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => protect_database(path)?,
                Err(e) => return Err(e.into()),
            }
        }
        // Treat the supplied path literally. SQLite URI parameters must not
        // change the flags or redirect a private history into another file.
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
            | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(path, flags)?;
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;",
        )?;
        let version = conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?;
        if matches!(version, 1 | 2) {
            let has_profiles = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='profiles' AND type='table')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if !has_profiles {
                snapshot_before_migration(&conn, path, "before-profiles.sqlite")?;
            }
            if version == 1 {
                snapshot_before_migration(&conn, path, "before-attachments.sqlite")?;
            }
        }
        let tx = conn.transaction()?;
        match version {
            0 => tx.execute_batch(include_str!("schema.sql"))?,
            1 | 2 => (),
            _ => return Err("unsupported_storage_version".into()),
        }
        // Additive migration for early MVP histories, including pre-profile version 1.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS profiles (
                singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
                revision INTEGER NOT NULL,
                body TEXT NOT NULL
            )",
        )?;
        if version < 2 {
            attachments::migrate(&tx)?;
        }
        if let Some(run) = tx
            .query_row("SELECT id FROM runs WHERE status='active'", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
        {
            finish(&tx, &run, "interrupted", None)?;
        }
        tx.commit()?;
        Ok(Self(Arc::new(Mutex::new(conn))))
    }

    // Never hold the writer while waiting for inference or a human decision.
    fn tx<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.0.lock().map_err(|_| "storage_unavailable")?;
        let tx = conn.transaction()?;
        let result = f(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn list_chats(&self, query: &str) -> Api<Value> {
        self.tx(|tx| {
            let query = query.trim().to_lowercase();
            let expr = format!("\"{}\"*", query.replace('"', "\"\""));
            let mut rows = tx.prepare(
                "SELECT id,title,updated_at,draft,settings,
                CASE WHEN ?1='' THEN 1 ELSE id IN (
                    SELECT chat_id FROM messages_fts WHERE messages_fts MATCH ?2
                ) END
                FROM chats ORDER BY updated_at DESC,rowid DESC",
            )?;
            let mut list = vec![];
            let mut chats = rows.query(params![query, expr])?;
            while let Some(row) = chats.next()? {
                if row.get::<_, bool>(5)?
                    || row.get::<_, String>(1)?.to_lowercase().contains(&query)
                {
                    list.push(chat_row(row)?);
                }
            }
            Ok(Value::Array(list))
        })
        .map_err(|e| e.to_string())
    }

    pub fn create_chat(&self, id: &str, title: &str) -> Api<Value> {
        self.tx(|tx| {
            if id.is_empty() || id.len() > 128 || title.len() > 1024 {
                return Err("invalid_chat".into());
            }
            tx.execute(
                "INSERT INTO chats(id,title) VALUES(?1,?2)",
                params![id, title],
            )?;
            read_chat(tx, id)
        })
        .map_err(|e| e.to_string())
    }

    pub fn read_chat(&self, id: &str) -> Api<Value> {
        self.tx(|tx| read_chat(tx, id)).map_err(|e| e.to_string())
    }

    pub fn chat_settings(&self, id: &str) -> Api<Value> {
        self.tx(|tx| {
            let raw = tx
                .query_row("SELECT settings FROM chats WHERE id=?1", [id], |row| {
                    row.get::<_, String>(0)
                })
                .optional()?
                .ok_or("chat_not_found")?;
            Ok(serde_json::from_str(&raw)?)
        })
        .map_err(|e| e.to_string())
    }

    pub fn profiles(&self) -> Api<Value> {
        self.tx(|tx| {
            let body = tx
                .query_row("SELECT body FROM profiles WHERE singleton=1", [], |row| {
                    row.get::<_, String>(0)
                })
                .optional()?;
            Ok(match body {
                Some(json) => serde_json::from_str(&json)?,
                None => Value::Null,
            })
        })
        .map_err(|e| e.to_string())
    }

    pub fn save_profiles(&self, id: &str, settings: Value, mut profiles: Value) -> Api<Value> {
        self.tx(|tx| {
            if !settings.is_object(){return Err("invalid_config".into());}
            let current = tx.query_row("SELECT revision FROM profiles WHERE singleton=1", [],
                |row| row.get::<_,i64>(0)).optional()?.unwrap_or(0);
            if profiles["revision"].as_i64() != Some(current) {
                return Err("settings_conflict".into());
            }
            let revision = current.checked_add(1).ok_or("settings_conflict")?;
            profiles["revision"]=revision.into();
            tx.execute(
                "INSERT INTO profiles(singleton,revision,body) VALUES(1,?1,?2)
                 ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,body=excluded.body",
                params![revision,profiles.to_string()]
            )?;
            tx.execute("UPDATE chats SET settings=?2 WHERE id=?1", params![id,settings.to_string()])?;
            let chat = read_chat(tx,id)?;
            Ok(json!({"chat":chat,"profiles":profiles}))
        }).map_err(|e|e.to_string())
    }

    pub fn edit_chat(&self, id: &str, patch: Value) -> Api<Value> {
        self.tx(|tx| {
            let fields = patch.as_object().ok_or("invalid_patch")?;
            for (key, value) in fields {
                match key.as_str() {
                    "title" if value.as_str().is_some_and(|s| s.len() <= 1024) => tx.execute(
                        "UPDATE chats SET title=?2,updated_at=unixepoch() WHERE id=?1",
                        params![id, value.as_str()],
                    )?,
                    "draft" if value.as_str().is_some_and(|s| s.len() <= 1048576) => tx.execute(
                        "UPDATE chats SET draft=?2 WHERE id=?1",
                        params![id, value.as_str()],
                    )?,
                    "settings" if value.is_object() => tx.execute(
                        "UPDATE chats SET settings=?2 WHERE id=?1",
                        params![id, value.to_string()],
                    )?,
                    _ => return Err("invalid_patch".into()),
                };
            }
            if fields.len() == 1 && fields.contains_key("draft") {
                chat_summary(tx, id)
            } else {
                read_chat(tx, id)
            }
        })
        .map_err(|e| e.to_string())
    }
}
