//! Opened on demand by the comparison workspace. No chat handle or agent state.
use crate::{open_private_database, Api, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;

pub struct StandStore(Mutex<Connection>);

fn snapshot_hash(job: &Value) -> String {
    format!("{:x}", Sha256::digest(job.to_string()))
}

fn runs(tx: &Transaction, id: &str, generation: Option<i64>) -> Result<Vec<Value>> {
    let mut q = tx.prepare(
        "SELECT id,variant,generation,status,profile,result FROM comparison_runs
         WHERE comparison_id=?1 AND (?2 IS NULL OR generation=?2) ORDER BY generation,variant",
    )?;
    let mut rows = q.query(params![id, generation])?;
    let mut attempts = Vec::new();
    while let Some(row) = rows.next()? {
        let profile: Value = serde_json::from_str(row.get_ref(4)?.as_str()?)?;
        let result: Value = serde_json::from_str(row.get_ref(5)?.as_str()?)?;
        attempts.push(json!({
            "run_id":row.get::<_, String>(0)?,
            "variant":row.get::<_, String>(1)?,
            "generation":row.get::<_, i64>(2)?,
            "status":row.get::<_, String>(3)?,
            "profile":profile,
            "text":result["text"].as_str().unwrap_or_default(),
            "reasoning":result["reasoning"].as_str().unwrap_or_default(),
            "usage":result["usage"],
            "error":result["error"],
        }));
    }
    Ok(attempts)
}

// Read the fixed input with the most recent A and B. B may belong to a
// later generation than A. Retrying never needs to load past output text.
fn snapshot(tx: &Transaction, id: &str) -> Result<Value> {
    let (prompt, files, selected, created) = tx
        .query_row(
            "SELECT prompt,files,selected_run_id,created_at FROM comparisons WHERE id=?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or("comparison_not_found")?;
    let mut job = json!({});
    job["prompt"] = prompt.into();
    job["files"] = serde_json::from_str(&files)?;
    for key in ["A", "B"] {
        let profile: String = tx.query_row(
            "SELECT profile FROM comparison_runs WHERE comparison_id=?1 AND variant=?2
             ORDER BY generation DESC LIMIT 1",
            [id, key],
            |r| r.get(0),
        )?;
        job[key] = serde_json::from_str(&profile)?;
    }
    let hash: String = tx.query_row(
        "SELECT snapshot_hash FROM comparison_runs WHERE comparison_id=?1 ORDER BY generation DESC LIMIT 1",
        [id], |r| r.get(0),
    )?;
    if snapshot_hash(&job) != hash {
        return Err("invalid_snapshot".into());
    }
    let mut value = json!({"comparison_id":id,"selected_run_id":selected,"created_at":created});
    value["job"] = job;
    Ok(value)
}

fn retry_generation(tx: &Transaction, id: &str, job: &Value, only_b: bool) -> Result<i64> {
    let saved = snapshot(tx, id)?;
    let previous = &saved["job"];
    if job["prompt"] != previous["prompt"]
        || job["files"] != previous["files"]
        || (only_b && job["A"] != previous["A"])
    {
        return Err("stale_plan".into());
    }
    let (last, busy) = tx.query_row(
        "SELECT max(generation),max(status IN ('queued','running')) FROM comparison_runs
         WHERE comparison_id=?1",
        [id],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
    )?;
    if busy {
        return Err("busy".into());
    }
    if only_b {
        let completed: bool = tx.query_row(
            "SELECT status='completed' FROM comparison_runs WHERE comparison_id=?1 AND variant='A'
             ORDER BY generation DESC LIMIT 1",
            [id],
            |r| r.get(0),
        )?;
        if !completed {
            return Err("missing_completed_a".into());
        }
    }
    Ok(last + 1)
}

impl StandStore {
    pub fn open(path: &Path) -> Api<Self> {
        Self::init(path).map_err(|e| e.to_string())
    }

    fn init(path: &Path) -> Result<Self> {
        let mut conn = open_private_database(path)?;
        // A second process must never recover a live generation as interrupted.
        conn.execute_batch("PRAGMA locking_mode=EXCLUSIVE; PRAGMA trusted_schema=OFF; PRAGMA journal_size_limit=0;")?;
        let tx = conn.transaction()?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let app: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        match (app, version) {
            (0, 0)
                if !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                    r.get::<_, bool>(0)
                })? =>
            {
                tx.execute_batch(include_str!("schema.sql"))?
            }
            (0x56535444, 1) => (),
            _ => return Err("unsupported_stand_storage".into()),
        }
        tx.execute(
            "UPDATE comparison_runs SET status='interrupted' WHERE status IN ('queued','running')",
            [],
        )?;
        tx.commit()?;
        Ok(Self(Mutex::new(conn)))
    }

    fn transaction(&self, work: impl FnOnce(&Transaction) -> Result<Value>) -> Api<Value> {
        let mut conn = self.0.lock().map_err(|_| "stand_store_poisoned")?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let value = work(&tx).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(value)
    }

    pub fn list(&self) -> Api<Value> {
        self.transaction(|tx| {
            let mut q = tx.prepare(
                "SELECT id,substr(prompt,1,160),selected_run_id,created_at,
                 (SELECT status FROM comparison_runs r WHERE r.comparison_id=c.id
                    ORDER BY generation DESC,
                    CASE status WHEN 'running' THEN 0 WHEN 'queued' THEN 1 WHEN 'completed' THEN 3 ELSE 2 END,
                    variant LIMIT 1)
                 FROM comparisons c ORDER BY c.rowid DESC",
            )?;
            let items = q.query_map([], |r| {
                Ok(json!({
                    "comparison_id":r.get::<_,String>(0)?,
                    "prompt":r.get::<_,String>(1)?,
                    "selected_run_id":r.get::<_,Option<String>>(2)?,
                    "created_at":r.get::<_,i64>(3)?,
                    "status":r.get::<_,String>(4)?,
                }))
            })?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Value::Array(items))
        })
    }

    pub fn read(&self, id: &str) -> Api<Value> {
        self.transaction(|tx| {
            let mut receipt = snapshot(tx, id)?;
            receipt["runs"] = Value::Array(runs(tx, id, None)?);
            Ok(receipt)
        })
    }

    pub fn enqueue(
        &self,
        request_id: &str,
        comparison_id: Option<&str>,
        job: &Value,
        only_b: bool,
    ) -> Api<Value> {
        if request_id.is_empty()
            || request_id.len() > 128
            || job.as_object().map(|j| j.len()) != Some(4)
            || !job["prompt"].is_string()
            || !job["files"].is_array()
            || !job["A"].is_object()
            || !job["B"].is_object()
        {
            return Err("invalid_comparison".into());
        }
        let hash = snapshot_hash(job);
        self.transaction(|tx| {
            // Look up a replay before checking the state of subsequent runs.
            let previous = tx.query_row(
                "SELECT comparison_id,generation,snapshot_hash,count(*) FROM comparison_runs
                 WHERE request_id=?1 GROUP BY comparison_id,generation,snapshot_hash",
                [request_id],
                |r| Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                )),
            ).optional()?;
            if let Some((id, generation, saved_hash, count)) = previous {
                if hash != saved_hash || only_b != (count == 1)
                    || comparison_id != (generation > 1).then_some(id.as_str()) {
                    return Err("request_conflict".into());
                }
                let attempts = runs(tx, &id, Some(generation))?;
                return Ok(json!({"comparison_id":id,"created":false,"runs":attempts}));
            }
            let (id, generation) = if let Some(id) = comparison_id {
                (id.to_owned(), retry_generation(tx, id, job, only_b)?)
            } else {
                if only_b {
                    return Err("missing_completed_a".into());
                }
                let id = tx.query_row(
                    "INSERT INTO comparisons(prompt,files) VALUES(?1,?2) RETURNING id",
                    params![job["prompt"].as_str(), job["files"].to_string()],
                    |r| r.get::<_, String>(0),
                )?;
                (id, 1)
            };
            for variant in ["A", "B"] {
                if only_b && variant == "A" {
                    continue;
                }
                tx.execute(
                    "INSERT INTO comparison_runs(comparison_id,generation,variant,request_id,snapshot_hash,profile)
                     VALUES(?1,?2,?3,?4,?5,?6)",
                    params![id, generation, variant, request_id, hash, job[variant].to_string()],
                )?;
            }
            let attempts = runs(tx, &id, Some(generation))?;
            Ok(json!({"comparison_id":id,"created":true,"runs":attempts}))
        })
    }

    pub fn update(&self, run_id: &str, status: &str, result: &Value) -> Api<Value> {
        self.transaction(|tx| {
            let (old, saved) = tx
                .query_row(
                    "SELECT status,result FROM comparison_runs WHERE id=?1",
                    [run_id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
                .ok_or("attempt_not_found")?;
            let data = result.to_string();
            if old == status && saved == data {
                return Ok(Value::Null);
            }
            match (old.as_str(), status) {
                ("queued", "running")
                | ("running", "completed")
                | ("running" | "queued", "failed" | "cancelled" | "interrupted") => (),
                _ => return Err("invalid_attempt_transition".into()),
            }
            tx.execute(
                "UPDATE comparison_runs SET status=?2,result=?3 WHERE id=?1",
                params![run_id, status, data],
            )?;
            Ok(Value::Null)
        })
    }

    pub fn select(&self, comparison_id: &str, run_id: &str) -> Api<Value> {
        self.transaction(|tx| {
            if tx.execute(
                "UPDATE comparisons SET selected_run_id=?2 WHERE id=?1 AND EXISTS(
                 SELECT 1 FROM comparison_runs WHERE comparison_id=?1 AND id=?2 AND status='completed')",
                params![comparison_id, run_id],
            )? == 0 {
                return Err("invalid_selection".into());
            }
            Ok(Value::Null)
        })
    }

    pub fn delete(&self, comparison_id: &str) -> Api<Value> {
        self.transaction(|tx| {
            if tx.execute(
                "DELETE FROM comparisons WHERE id=?1 AND NOT EXISTS(
                 SELECT 1 FROM comparison_runs WHERE comparison_id=?1 AND status IN ('queued','running'))",
                [comparison_id]
            )? == 0 {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM comparisons WHERE id=?1)",
                    [comparison_id], |r| r.get(0),
                )?;
                return Err(if exists { "busy" } else { "comparison_not_found" }.into());
            }
            Ok(Value::Null)
        })
    }
}

fn validate_name(name: &str) -> Api<()> {
    if name.is_empty()
        || name.trim() != name
        || name.chars().count() > 128
        || name.chars().any(char::is_control)
    {
        return Err("invalid_profile_name".into());
    }
    Ok(())
}

impl StandStore {
    pub fn save_profile(&self, name: &str, profile: &Value) -> Api<Value> {
        validate_name(name)?;
        if !profile.is_object() {
            return Err("invalid_profile".into());
        }
        self.transaction(|tx| {
            if tx.execute(
                "INSERT INTO comparison_profiles(name,profile) VALUES(?1,?2)
                 ON CONFLICT(name) DO NOTHING",
                params![name, profile.to_string()],
            )? == 0
            {
                return Err("profile_exists".into());
            }
            Ok(Value::Null)
        })
    }

    pub fn list_profiles(&self) -> Api<Value> {
        self.transaction(|tx| {
            let mut q = tx.prepare("SELECT name,profile FROM comparison_profiles ORDER BY name")?;
            let mut rows = q.query([])?;
            let mut profiles = Vec::new();
            while let Some(row) = rows.next()? {
                let name = row.get_ref(0)?.as_str()?;
                let profile: Value = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
                profiles.push(json!({"name":name,"profile":profile}));
            }
            Ok(Value::Array(profiles))
        })
    }

    pub fn delete_profile(&self, name: &str) -> Api<Value> {
        validate_name(name)?;
        self.transaction(|tx| {
            if tx.execute("DELETE FROM comparison_profiles WHERE name=?1", [name])? == 0 {
                return Err("profile_not_found".into());
            }
            Ok(Value::Null)
        })
    }
}
