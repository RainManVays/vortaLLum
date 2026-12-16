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
        let text = field(args, "report")?;
        if self.report_preview.lock().unwrap().as_deref() != Some(text) {
            return Err("stale_decision".into());
        }
        let target = files::pick("json", None)?;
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
