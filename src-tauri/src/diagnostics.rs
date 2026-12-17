//! Support data is constructed from a small allowlist. It never reads the
//! journal, even when TRACE is active. The save operation uses the same
//! immutable bytes that the user reviewed.
use super::*;
use crate::{hardware, journal};

fn numbers(source: &Value, fields: &[&str]) -> Value {
    Value::Object(
        fields
            .iter()
            .filter_map(|k| source[*k].as_u64().map(|n| (k.to_string(), json!(n))))
            .collect(),
    )
}

fn report(status: &Value, settings: &Value, hw: &Value, failure: &Value) -> Value {
    let mut system = numbers(
        hw,
        &[
            "physical_cores",
            "logical_cpus",
            "ram_total_mib",
            "ram_available_mib",
        ],
    );
    system["gpus"] = Value::Array(
        hw["gpus"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|gpu| numbers(gpu, &["total_mib", "free_mib"]))
            .collect(),
    );
    let mut limits = numbers(
        settings,
        &[
            "context",
            "max_tokens",
            "threads",
            "vram_target_mib",
            "reserve_mib",
            "ram_limit_mib",
            "gpu_layers",
            "ram_expert_mib",
            "gpu_expert_mib",
        ],
    );
    for key in ["engine", "mode"] {
        let safe = journal::summary(&Value::Null, &json!({key:&settings[key]}));
        if safe[key].is_string() {
            limits[key] = safe[key].clone();
        }
    }
    let mut runtime = journal::summary(&Value::Null, status);
    // Accept a numeric dotted version or a llama.cpp build number. Server
    // banners and the rest of build_info can contain local paths.
    if let Some(v) = status["version"]
        .as_str()
        .and_then(|v| v.split_whitespace().next())
        .filter(|v| {
            v.len() <= 24
                && v.trim_start_matches('b')
                    .split('.')
                    .all(|n| n.parse::<u32>().is_ok())
        })
    {
        runtime["version"] = json!(v);
    }
    json!({"schema":1,"client":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"hardware":system,"runtime":runtime,
        "limits":limits,"last_run_error":failure})
}

impl Service {
    pub(super) fn diagnostics(&self) -> Reply {
        let status = self.status();
        let settings = self
            .runtime
            .try_lock()
            .ok()
            .filter(|rt| !rt.settings.is_null())
            .map(|rt| rt.settings.clone())
            .unwrap_or_else(|| self.last_good.lock().unwrap().clone());
        let data = report(
            &status,
            &settings,
            &hardware::snapshot(),
            &self.last_failure.lock().unwrap(),
        );
        let body = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
        *self.report_preview.lock().unwrap() = Some(body.clone());
        Ok(json!(body))
    }
    pub(super) fn save_report(&self, args: &Value) -> Reply {
        self.save_report_with(args, || files::pick("json", None))
    }

    fn save_report_with(&self, args: &Value, pick: impl FnOnce() -> Reply) -> Reply {
        let text = field(args, "report")?;
        if self.report_preview.lock().unwrap().as_deref() != Some(text) {
            return Err("stale_decision".into());
        }
        let target = pick()?;
        let Some(path) = target.as_str() else {
            return Ok(Value::Null);
        };
        let plan = files::export(path, "json", text, None)?;
        if plan["exists"] == true {
            return Err("target_exists".into());
        }
        files::export(path, "json", text, Some(&plan))?;
        Ok(plan["path"].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn t18_private_token_stays_out_of_logs_preview_and_export() {
        let dir = tempfile::tempdir().unwrap();
        let app = Service::open(dir.path().into(), dir.path().into()).unwrap();
        let token = Uuid::new_v4().simple().to_string();
        let raw = json!({
            "state":"error", "engine":"native", "mode":"cpu", "n_ctx":2048,
            "version":format!("b13017 /{token}"), "model":token, "context":2048,
            "error":format!("unauthorized: Authorization: Bearer {token}"),
            "headers":{"Authorization":format!("Bearer {token}")},
            "config":{"private_token":token}, "debug":token
        });
        for level in ["error", "warn", "info", "debug", "trace"] {
            let config = json!({"level":level,"size_mib":1,"files":2});
            for name in [
                "model.state",
                "metrics.sample",
                "run.finished",
                "settings.failed",
                "engine.error",
                "app.error",
                "error",
                "unrecognized",
            ] {
                journal::event(dir.path(), &config, name, &json!({"seq":7,"payload":raw})).unwrap();
            }
        }
        let log = fs::read_to_string(dir.path().join("logs/events.jsonl")).unwrap();
        assert_eq!(log.lines().count(), 40);
        assert!(!log.contains(&token));
        assert!(log.contains("unauthorized"));
        // Simulate diagnostics while the engine is busy with a request.
        let _busy = app.runtime.lock().unwrap();
        *app.cached.lock().unwrap() = raw.clone();
        *app.last_good.lock().unwrap() = raw.clone();
        *app.last_failure.lock().unwrap() =
            journal::summary(&Value::Null, &raw)["error_code"].clone();
        let preview = app.diagnostics().unwrap();
        let body = preview.as_str().unwrap();
        assert!(!body.contains(&token));
        let parsed: Value = serde_json::from_str(body).unwrap();
        assert_eq!(parsed["runtime"]["error_code"], "unauthorized");
        assert_eq!(parsed["last_run_error"], "unauthorized");
        assert_eq!(parsed["limits"]["context"], 2048);
        let path = dir.path().join("report.json");
        app.save_report_with(&json!({"report":preview}), || Ok(json!(path)))
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        let altered = json!({"report":format!("{body}{token}")});
        assert_eq!(
            app.save_report_with(&altered, || panic!("forged preview"))
                .unwrap_err(),
            "stale_decision"
        );
    }
    #[test]
    fn report_omits_free_text_and_ids() {
        let data = json!({"state":"ready","engine":"native","mode":"cpu","version":"b13017 /SECRET","error":"missing_part: SECRET",
            "model":"SECRET","session_id":Uuid::new_v4(),"run_id":Uuid::new_v4(),"secret":"SECRET","gpu_layers":"SECRET",
            "context":4096,"system":"SECRET","logical_cpus":8,"gpus":[{"free_mib":1024,"name":"SECRET"}]});
        let v = report(&data, &data, &data, &Value::Null);
        let text = v.to_string();
        assert!(
            !text.contains("SECRET") && !text.contains("session_id") && !text.contains("run_id")
        );
        assert_eq!(v["limits"]["context"], 4096);
        assert_eq!(v["limits"]["mode"], "cpu");
        assert_eq!(v["runtime"]["version"], "b13017");
        assert_eq!(v["runtime"]["error_code"], "missing_part");
        assert_eq!(v["hardware"]["gpus"][0]["free_mib"], 1024);
    }
    #[test]
    fn forged_diagnostic_preview_is_rejected_before_save_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let app = Service::open(dir.path().into(), dir.path().into()).unwrap();
        assert_eq!(
            app.save_report(&json!({"report":"{}"})).unwrap_err(),
            "stale_decision"
        );
    }
}
