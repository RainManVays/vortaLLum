//! Local history actions. Flags stay local and deletion is one transaction.
use crate::{agent::hash, chat_row, chat_summary, Api, Result, Store};
use rusqlite::{params, Transaction};
use serde_json::{json, Value};
use std::collections::HashMap;

pub(super) fn migrate(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_flags(
            chat_id TEXT PRIMARY KEY NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            pinned INTEGER NOT NULL DEFAULT 0,
            archived INTEGER NOT NULL DEFAULT 0
        );",
    )?;
    Ok(())
}

pub(super) fn list(tx: &Transaction, query: &str) -> Result<Value> {
    let query = query.trim().to_lowercase();
    // Use FTS5's own tokenizer for the target as well as for inclusion. Keep only
    // one short plain-text snippet per chat, even for thousands of matches.
    let mut hits = HashMap::<String, (Vec<i64>, String)>::new();
    if !query.is_empty() {
        let expr = format!("\"{}\"*", query.replace('"', "\"\""));
        let mut stmt = tx.prepare(
            "SELECT chat_id,rowid,substr(snippet(messages_fts,1,'','','…',12),1,180)
             FROM messages_fts WHERE messages_fts MATCH ?1 ORDER BY rowid",
        )?;
        let mut rows = stmt.query([expr])?;
        while let Some(row) = rows.next()? {
            let item = hits.entry(row.get(0)?).or_default();
            if item.0.is_empty() {
                item.1 = row.get(2)?;
            }
            item.0.push(row.get(1)?);
        }
    }
    let mut stmt = tx.prepare(
        "SELECT id,title,updated_at,draft,settings,coalesce(pinned,0),coalesce(archived,0)
         FROM chats LEFT JOIN chat_flags ON chat_id=id ORDER BY 6 DESC,updated_at DESC,chats.rowid DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut list = Vec::new();
    while let Some(row) = rows.next()? {
        let title_match = row.get::<_, String>(1)?.to_lowercase().contains(&query);
        let hit = hits.remove(row.get_ref(0)?.as_str()?);
        if !title_match && hit.is_none() {
            continue;
        }
        let mut chat = chat_row(row)?;
        chat["pinned"] = json!(row.get::<_, bool>(5)?);
        chat["archived"] = json!(row.get::<_, bool>(6)?);
        if !query.is_empty() {
            chat["title_match"] = json!(title_match);
            if let Some((ids, snippet)) = hit {
                chat["matches"] = json!(ids);
                chat["snippet"] = json!(snippet);
            }
        }
        list.push(chat);
    }
    Ok(Value::Array(list))
}

fn preview(tx: &Transaction, id: &str) -> Result<Value> {
    if tx
        .prepare("SELECT 1 FROM runs WHERE chat_id=?1 AND status='active'")?
        .exists([id])?
    {
        return Err("busy".into());
    }
    let chat = chat_summary(tx, id)?;
    let (messages, last, files, attachments): (i64, i64, i64, Option<String>) = tx.query_row(
        "SELECT count(*),coalesce(max(seq),0),
            (SELECT count(*) FROM attachments WHERE chat_id=?1),
            (SELECT group_concat(id) FROM attachments WHERE chat_id=?1)
         FROM messages JOIN runs ON runs.id=run_id WHERE chat_id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    Ok(
        json!({"title":chat["title"],"messages":messages,"files":files,
        "token":hash(&json!([chat,messages,last,attachments]))}),
    )
}

impl Store {
    pub fn flag_chat(&self, id: &str, flag: &str, value: bool) -> Api<Value> {
        self.tx(|tx| {
            let field = match flag {
                "pinned" => "pinned",
                "archived" => "archived",
                _ => return Err("invalid_flag".into()),
            };
            tx.execute(
                &format!(
                    "INSERT INTO chat_flags(chat_id,{field}) VALUES(?1,?2)
                ON CONFLICT(chat_id) DO UPDATE SET {field}=excluded.{field}"
                ),
                params![id, value],
            )?;
            Ok(Value::Null)
        })
        .map_err(|e| e.to_string())
    }

    pub fn preview_delete(&self, id: &str) -> Api<Value> {
        self.tx(|tx| preview(tx, id)).map_err(|e| e.to_string())
    }

    pub fn delete_chat(&self, id: &str, token: &str) -> Api<Value> {
        self.tx(|tx| {
            if preview(tx,id)?["token"] != token {
                return Err("chat_changed".into());
            }
            // Delete references before their owners. Foreign keys cascade from
            // messages to links and from chats to files, grants and flags.
            tx.execute("DELETE FROM tool_calls WHERE run_id IN (SELECT id FROM runs WHERE chat_id=?1)",[id])?;
            tx.execute("DELETE FROM messages_fts WHERE rowid IN (SELECT seq FROM messages JOIN runs ON runs.id=run_id WHERE chat_id=?1)",[id])?;
            tx.execute("DELETE FROM messages WHERE run_id IN (SELECT id FROM runs WHERE chat_id=?1)",[id])?;
            tx.execute("DELETE FROM runs WHERE chat_id=?1",[id])?;
            tx.execute("DELETE FROM chats WHERE id=?1",[id])?;
            Ok(Value::Null)
        }).map_err(|e|e.to_string())
    }
}
