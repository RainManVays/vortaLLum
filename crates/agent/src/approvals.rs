//! Local grants are separate from messages, exported history and model settings.
use crate::{agent::hash, registry, tools, Api, Result, Store};
use rusqlite::{params, Transaction};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Deny,
    Once,
    Always,
    FullChat,
}

pub(super) fn migrate(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS tool_grants (
            chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            description TEXT,
            PRIMARY KEY (chat_id, name, fingerprint)
        );
        CREATE TRIGGER IF NOT EXISTS reset_grants_on_folder_change
        AFTER UPDATE OF settings ON chats
        WHEN json_extract(OLD.settings,'$.workspace') IS NOT json_extract(NEW.settings,'$.workspace')
        BEGIN
            DELETE FROM tool_grants WHERE chat_id=NEW.id;
        END;",
    )?;
    // Earlier rc.3 grants have only a fingerprint. Keep that key intact.
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('tool_grants') WHERE name='description'")?
        .exists([])?
    {
        tx.execute("ALTER TABLE tool_grants ADD COLUMN description TEXT", [])?;
    }
    Ok(())
}

pub(super) struct Grant<'a> {
    chat: &'a str,
    name: &'a str,
    fingerprint: String,
    legacy_exact: Option<String>,
    description: Value,
}

impl<'a> Grant<'a> {
    pub fn new(
        request: &'a Value,
        workspace: Option<&tools::Workspace>,
        name: &'a str,
        runner: &str,
        args: &Value,
    ) -> Result<Self> {
        let root = if registry::requires_workspace(name) {
            workspace.ok_or("workspace_required")?.grant_root()?
        } else {
            Value::Null
        };
        // Bind commands to the actual catalog code and interpreter. The model
        // sends empty arguments for custom tools. Unknown tools default to exact.
        // Descriptions are for display only. Never copy code, file contents,
        // search terms or URL credentials/query strings to the grants table.
        let fingerprint = |scope: &Value| hash(&json!([request["workspace"], root, scope]));
        let mut legacy_exact = None;
        let (scope, description) = match registry::grant_scope(name) {
            registry::GrantScope::Bash => {
                // Old grants must continue to authorize only the original command.
                legacy_exact = Some(fingerprint(&json!([runner, args])));
                (json!(["all_commands", runner]), json!({"kind":"bash"}))
            }
            registry::GrantScope::FolderRead => (Value::Null, json!({"kind":"folder"})),
            registry::GrantScope::FileEdit => {
                let path = tools::path_arg(name, args)?;
                let preview = args["dry_run"] == true;
                (
                    json!([path, preview]),
                    json!({"kind":if preview {"preview"} else {"edit"}, "path":path}),
                )
            }
            registry::GrantScope::Exact => {
                let description = match runner {
                    "run_bash" | "run_python" => json!({"kind":"code","runner":runner}),
                    "web_search" => json!({"kind":"request","host":"html.duckduckgo.com"}),
                    "download_file" | "fetch_url" => {
                        let host = args["url"]
                            .as_str()
                            .and_then(|s| url::Url::parse(s).ok())
                            .and_then(|url| url.host_str().map(str::to_owned));
                        json!({"kind":"request","host":host})
                    }
                    _ => json!({"kind":"exact"}),
                };
                (json!([runner, args]), description)
            }
        };
        Ok(Self {
            chat: request["session_id"].as_str().ok_or("missing_chat")?,
            name,
            fingerprint: fingerprint(&scope),
            legacy_exact,
            description,
        })
    }

    pub fn exists(&self, tx: &Transaction) -> Result<bool> {
        Ok(tx
            .prepare(
                "SELECT 1 FROM tool_grants WHERE chat_id=?1 AND name=?2 AND fingerprint IN (?3,?4)",
            )?
            .exists(params![
                self.chat,
                self.name,
                self.fingerprint,
                self.legacy_exact
            ])?)
    }

    pub fn save(&self, tx: &Transaction) -> Result<()> {
        tx.execute(
            "INSERT OR IGNORE INTO tool_grants(chat_id,name,fingerprint,description) VALUES(?1,?2,?3,?4)",
            params![
                self.chat,
                self.name,
                self.fingerprint,
                self.description.to_string()
            ],
        )?;
        Ok(())
    }
}

impl Store {
    pub fn tool_grants(&self, chat: &str) -> Api<Value> {
        self.tx(|tx| {
            let mut query = tx.prepare(
                "SELECT name, description FROM tool_grants
                 WHERE chat_id=?1 ORDER BY name, description",
            )?;
            let rows = query.query_map([chat], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?;
            let mut groups = std::collections::BTreeMap::<String, Vec<Value>>::new();
            for entry in rows {
                let (name, description) = entry?;
                let scope = description
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .filter(Value::is_object)
                    .unwrap_or_else(|| match registry::grant_scope(&name) {
                        registry::GrantScope::FolderRead => json!({"kind":"folder"}),
                        _ => json!({"kind":"legacy"}),
                    });
                groups.entry(name).or_default().push(scope);
            }
            let rows = groups
                .into_iter()
                .map(|(name, scopes)| json!({"name":name, "count":scopes.len(), "scopes":scopes}));
            Ok(Value::Array(rows.collect()))
        })
        .map_err(|e| e.to_string())
    }

    pub fn revoke_tool_grants(&self, chat: &str, name: &str) -> Api<()> {
        self.tx(|tx| {
            if tx
                .prepare("SELECT 1 FROM runs WHERE chat_id=?1 AND status='active'")?
                .exists([chat])?
            {
                return Err("busy".into());
            }
            tx.execute(
                "DELETE FROM tool_grants WHERE chat_id=?1 AND name=?2",
                params![chat, name],
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_edit_remembers_bash_for_the_chat_and_workspace_only() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let folder = tools::Workspace::open(dir.path().to_str(), false).unwrap();
        let other_folder = tools::Workspace::open(other.path().to_str(), false).unwrap();
        let req =
            json!({"session_id":"one","workspace":dir.path(),"settings":{"policy":"approve"}});
        let other_chat = json!({"session_id":"two","workspace":dir.path()});
        assert_eq!(
            registry::permission("run_bash", &req["settings"]),
            "allow_once"
        );
        let bash = |cmd: &str| json!({"command":cmd});
        let first = Grant::new(&req, Some(&folder), "run_bash", "run_bash", &bash("pwd")).unwrap();
        let next = Grant::new(&req, Some(&folder), "run_bash", "run_bash", &bash("ls")).unwrap();
        let db_path = dir.path().join("grants.db");
        {
            let mut db = rusqlite::Connection::open(&db_path).unwrap();
            let tx = db.transaction().unwrap();
            tx.execute_batch(
                "CREATE TABLE chats(id TEXT PRIMARY KEY, settings TEXT);
                INSERT INTO chats VALUES('one','{}'), ('two','{}')",
            )
            .unwrap();
            migrate(&tx).unwrap();
            let old = hash(&json!([
                req["workspace"],
                folder.grant_root().unwrap(),
                ["run_bash", bash("pwd")]
            ]));
            tx.execute(
                "INSERT INTO tool_grants(chat_id,name,fingerprint) VALUES('one','run_bash',?1)",
                [old],
            )
            .unwrap();
            assert!(first.exists(&tx).unwrap());
            assert!(!next.exists(&tx).unwrap());
            tx.execute("DELETE FROM tool_grants", []).unwrap();
            first.save(&tx).unwrap();
            assert!(next.exists(&tx).unwrap());
            tx.commit().unwrap();
        }
        let mut db = rusqlite::Connection::open(&db_path).unwrap();
        let tx = db.transaction().unwrap();
        assert!(next.exists(&tx).unwrap());
        for grant in [
            Grant::new(
                &other_chat,
                Some(&folder),
                "run_bash",
                "run_bash",
                &bash("ls"),
            ),
            Grant::new(
                &req,
                Some(&other_folder),
                "run_bash",
                "run_bash",
                &bash("ls"),
            ),
            Grant::new(&req, Some(&folder), "custom_cmd", "run_bash", &bash("ls")),
            Grant::new(
                &req,
                Some(&folder),
                "run_python",
                "run_python",
                &json!({"code":"print(1)"}),
            ),
        ] {
            assert!(!grant.unwrap().exists(&tx).unwrap());
        }
        tx.execute(
            "UPDATE chats SET settings=?1 WHERE id='one'",
            [json!({"workspace":"changed"}).to_string()],
        )
        .unwrap();
        assert!(!next.exists(&tx).unwrap());
    }

    #[test]
    fn existing_grants_survive_description_migration() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        let tx = db.transaction().unwrap();
        tx.execute_batch(
            "CREATE TABLE chats(id TEXT PRIMARY KEY, settings TEXT);
             CREATE TABLE tool_grants(chat_id TEXT,name TEXT,fingerprint TEXT,
                 PRIMARY KEY(chat_id,name,fingerprint));
             INSERT INTO chats VALUES('one','{}')",
        )
        .unwrap();
        let req = json!({"session_id":"one"});
        let args = json!({"query":"sensitive"});
        let grant = Grant::new(&req, None, "web_search", "web_search", &args).unwrap();
        tx.execute(
            "INSERT INTO tool_grants VALUES('one','web_search',?1)",
            [&grant.fingerprint],
        )
        .unwrap();
        migrate(&tx).unwrap();
        migrate(&tx).unwrap();
        assert!(grant.exists(&tx).unwrap());
        grant.save(&tx).unwrap();
        let row: (i64, Option<String>) = tx
            .query_row("SELECT count(*),description FROM tool_grants", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(row, (1, None));
    }

    #[test]
    fn descriptions_include_target_but_exclude_content() {
        let root = tempfile::tempdir().unwrap();
        let req = json!({"session_id":"one","workspace":root.path()});
        let folder = tools::Workspace::open(root.path().to_str(), false).unwrap();
        let describe = |name: &str, runner: &str, args: Value| {
            Grant::new(&req, Some(&folder), name, runner, &args)
                .unwrap()
                .description
        };
        assert_eq!(
            describe(
                "write_file",
                "write_file",
                json!({"path":"src/a","content":"sensitive"})
            ),
            json!({"kind":"edit","path":"src/a"})
        );
        assert_eq!(
            describe(
                "apply_changes",
                "apply_changes",
                json!({"changes":[{"path":"b"}],"dry_run":true})
            ),
            json!({"kind":"preview","path":"b"})
        );
        assert_eq!(
            describe(
                "fetch_url",
                "fetch_url",
                json!({"url":"https://example.org/path?key=secret"})
            ),
            json!({"kind":"request","host":"example.org"})
        );
        assert_eq!(
            describe("custom_example", "run_python", json!({"code":"sensitive"})),
            json!({"kind":"code","runner":"run_python"})
        );
    }

    #[test]
    fn permission_boundaries() {
        for name in [
            "read_file",
            "read_multiple_files",
            "directory_tree",
            "glob",
            "search_content",
            "write_file",
            "apply_changes",
            "replace_in_file",
            "run_bash",
            "run_python",
            "custom_foo",
            "web_search",
            "fetch_url",
            "download_file",
        ] {
            let permission = |policy: &str| registry::permission(name, &json!({"policy":policy}));
            assert_eq!(permission("ask_each"), "allow_once");
            assert_eq!(permission("full"), "full");
            assert_eq!(
                permission("approve"),
                if registry::external(name) || name.starts_with("custom_") {
                    "allow_once"
                } else {
                    "approve"
                }
            );
        }
    }

    #[test]
    fn grants_bind_to_effective_code_query_and_edit_target() {
        let root = tempfile::tempdir().unwrap();
        let req = json!({"session_id":"one","workspace":root.path()});
        let folder = tools::Workspace::open(root.path().to_str(), false).unwrap();
        let key = |name: &str, runner: &str, args: Value| {
            Grant::new(&req, Some(&folder), name, runner, &args)
                .unwrap()
                .fingerprint
        };
        let code = key("custom_cpu", "run_bash", json!({"command":"nproc"}));
        assert_ne!(
            code,
            key("custom_cpu", "run_bash", json!({"command":"pwd"}))
        );
        assert_ne!(
            code,
            key("custom_cpu", "run_python", json!({"command":"nproc"}))
        );
        let query = |q: &str| key("web_search", "web_search", json!({"query":q}));
        assert_ne!(query("a"), query("b"));
        let edit = |path: &str, dry: bool| {
            key(
                "apply_changes",
                "apply_changes",
                json!({"changes":[{"path":path}],"dry_run":dry}),
            )
        };
        assert_ne!(edit("a", true), edit("a", false));
        assert_ne!(edit("a", false), edit("b", false));
        let read = |path: &str| key("read_file", "read_file", json!({"path":path}));
        assert_eq!(read("a"), read("b"));
    }
}
