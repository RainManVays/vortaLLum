//! Linux, single process, single model. The caller serializes access and owns
//! the cancellation flag until its load or generation has returned.
mod comparison;
mod context;
pub mod devices;
mod probe;
pub use probe::probe_server;
mod http;
mod metrics;
mod process;
mod sse;
mod tokens;

use serde_json::{json, Value};
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use metrics::Metrics;
use process::Server;

type Result<T> = std::result::Result<T, String>;
pub type Trace = Box<dyn Fn(&str, &Value) + Send>;
type Emit<'a> = dyn FnMut(&str, Value) + 'a;

fn engine_error(data: &Value, code: u16) -> String {
    let msg = data["error"]["message"]
        .as_str()
        .or(data["error"].as_str())
        .unwrap_or_default();
    let reason = data["code"]
        .as_str()
        .or(data["error"]["code"].as_str())
        .or(data["error"]["type"].as_str());
    let lower = msg.to_ascii_lowercase();
    let kind = match (code, reason) {
        (_, Some("stopped" | "cancelled")) => return "cancelled".into(),
        (_, Some("context_full" | "exceed_context_size_error")) | (413, _) => "context_full",
        (_, Some("outside_models_dir")) => "outside_models_dir",
        (_, Some("no_model")) => "not_ready",
        (_, Some("out_of_memory")) => "out_of_memory",
        _ if process::allocation_failed(msg) => "out_of_memory",
        (401, _) => "unauthorized",
        (409, _) | (_, Some("busy")) => "busy",
        (503, _) => "not_ready",
        _ if lower.contains("context")
            && [
                "exceed",
                "too long",
                "too large",
                "full",
                "overflow",
                "limit",
            ]
            .iter()
            .any(|needle| lower.contains(needle)) =>
        {
            "context_full"
        }
        _ => "engine_error",
    };
    // Error bodies may reflect request headers. Keep the classification
    // and transport status, and never forward the server's text to history.
    format!("{kind}: HTTP {code}")
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}

// Shared by llama.cpp's server-schema.cpp and BigMoeOnEdge's request_sampling.cpp.
// Null means to inherit the server default. In particular top_k=0, min_p=0
// and seed=0 are explicit settings, not sentinels for an absent value.
const SAMPLING: &[&str] = &[
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "presence_penalty",
    "repeat_penalty",
    "seed",
];

fn validate_sampling(profile: &Value) -> Result<()> {
    for &key in SAMPLING {
        let value = &profile[key];
        if value.is_null() {
            continue;
        }
        let valid = match key {
            "top_k" => value.as_u64().is_some_and(|n| n <= i32::MAX as u64),
            "seed" => value
                .as_i64()
                .is_some_and(|n| (-1..=i64::from(u32::MAX)).contains(&n)),
            "temperature" => value.as_f64().is_some_and(|x| (0.0..=100.0).contains(&x)),
            "top_p" | "min_p" => value.as_f64().is_some_and(|x| (0.0..=1.0).contains(&x)),
            "presence_penalty" => value.as_f64().is_some_and(|x| (-2.0..=2.0).contains(&x)),
            "repeat_penalty" => value.as_f64().is_some_and(|x| (0.001..=100.0).contains(&x)),
            _ => false,
        };
        if !valid {
            return Err(format!("invalid_config: {key}"));
        }
    }
    Ok(())
}

fn apply_sampling(body: &mut Value, profile: &Value) -> Result<()> {
    let fields = body.as_object_mut().ok_or("invalid_config")?;
    for &key in SAMPLING {
        if profile[key].is_null() {
            fields.remove(key);
        } else {
            fields.insert(key.into(), profile[key].clone());
        }
    }
    Ok(())
}

// Request options affect the next completion, not the process or its weights.
// Compare all other fields, including any new load options added in the future.
fn load_changes<'a>(current: &'a Value, requested: &'a Value) -> Vec<&'a str> {
    let (Some(a), Some(b)) = (current.as_object(), requested.as_object()) else {
        return vec!["invalid_config"];
    };
    a.keys()
        .chain(b.keys().filter(|k| !a.contains_key(*k)))
        .map(String::as_str)
        .filter(|&k| {
            !matches!(k, "max_tokens" | "thinking")
                && !SAMPLING.contains(&k)
                && a.get(k) != b.get(k)
        })
        .collect()
}

fn same_load(current: &Value, requested: &Value) -> bool {
    load_changes(current, requested).is_empty()
}

fn check_config(cfg: &Value) -> Result<()> {
    if cfg["valid"] != true
        || (!cfg["rejected"].is_null()
            && !cfg["rejected"].as_object().is_some_and(|o| o.is_empty()))
        || cfg["error"].as_str().is_some_and(|s| !s.is_empty())
    {
        // Only report known setting names. Both the rejection reasons and
        // arbitrary keys are server-provided strings.
        let fields = [
            "model",
            "threads",
            "ctx-size",
            "moe-stream",
            "gpu-layers",
            "device-cache-mb",
            "cache-mb",
            "overlap",
        ]
        .into_iter()
        .filter(|k| cfg["rejected"].get(*k).is_some())
        .collect::<Vec<_>>();
        if fields.is_empty() {
            return Err("invalid_config: server rejected configuration".into());
        }
        return Err(format!("invalid_config: rejected {}", fields.join(", ")));
    }
    Ok(())
}

fn verify_config(applied: &Value, requested: &Value, auto: bool) -> Result<()> {
    check_config(applied)?;
    if applied["auto_plan"] != auto {
        return Err("invalid_config: auto_plan mismatch".into());
    }
    for (key, value) in requested.as_object().ok_or("invalid_config")? {
        if applied["values"][key] != *value {
            return Err(format!("invalid_config: config mismatch: {key}"));
        }
    }
    Ok(())
}

fn bigmoe_ready(data: &Value, path: &Value) -> Result<bool> {
    match data["state"].as_str() {
        Some("loading" | "planning") => return Ok(false),
        Some("ready") => (),
        _ => return Err("load_failed: unexpected server state".into()),
    }
    // The OpenAI model field is ignored by this server. Validate the session,
    // including before each follow-up request after an approval.
    if !path.is_string() || data["model"]["path"] != *path {
        return Err("wrong_model".into());
    }
    if data["generating"] == true {
        return Err("busy".into());
    }
    Ok(true)
}

fn expert_mode(profile: &Value, actual: &Value) -> Result<()> {
    // Auto chooses its own placement. In manual mode a requested streaming
    // session can be the only way this model fits: don't submit a turn on mmap.
    if profile["mode"] != "auto" && profile["moe_stream"] == true {
        match actual.as_bool() {
            Some(true) => (),
            Some(false) => return Err("streaming_declined".into()),
            None => return Err("streaming_unconfirmed".into()),
        }
    }
    Ok(())
}

fn plan_sample(plan: &Value, path: &Value) -> Value {
    if plan["available"] != true {
        return json!({"state":"unavailable"});
    }
    if plan["none"] == true {
        return json!({"state":"none"});
    }
    if !path.is_string()
        || plan["model"] != *path
        || (plan["cached"] != true && plan["from_last_load"] != true)
    {
        return json!({"state":"unconfirmed"});
    }
    let mut sample =
        json!({"state":"cached","streaming_declined":plan["streaming_declined"].as_bool()});
    for key in ["regime", "decline_reason"] {
        if let Some(text) = plan[key].as_str().filter(|s| !s.is_empty()) {
            sample[key] = json!(text.chars().take(400).collect::<String>());
        }
    }
    for (key, name) in [
        ("cache-mb", "ram_expert_mib"),
        ("device-cache-mb", "gpu_expert_mib"),
        ("gpu-layers", "gpu_layers"),
    ] {
        if let Some(n) = plan["values"][key].as_u64() {
            sample[name] = json!(n)
        }
    }
    sample
}

pub fn has_images(body: &Value) -> bool {
    context::images(body) > 0
}

struct Session {
    // Stop polling before releasing the process identity.
    metrics: Metrics,
    server: Server,
    profile: Value,
    details: Value,
}

impl Session {
    fn status(&self, refresh: Option<&AtomicBool>) -> Value {
        let mut status = self.details.clone();
        if !self.server.running() {
            status["state"] = json!("error");
            status["error"] = json!(self.server.failure("server_exited"));
            return status;
        }
        status["port"] = json!(self.server.api.port);
        status["pid"] = json!(self.server.api.pid);
        self.metrics.record(&mut status, refresh);
        if status["state"] == "ready" {
            let checked = if self.server.fit_failed() {
                Err("gpu_fit_failed".to_string())
            } else {
                devices::guard(&status, &self.profile)
            };
            if let Err(e) = checked {
                status["state"] = json!("error");
                status["error"] = json!(e);
            }
        }
        status
    }
    fn ready(&self, cancel: &AtomicBool) -> Result<Value> {
        let status = self.status(Some(cancel));
        if status["state"] != "ready" {
            return Err(status["error"].as_str().unwrap_or("not_ready").to_string());
        }
        Ok(status)
    }

    fn native(&self) -> bool {
        self.profile["engine"] == "native"
    }

    fn cancel(&self) {
        // The generation stream has already been dropped. Also request a stop
        // during planning and loading where supported. Server::drop then waits
        // for the process to exit before allowing another load.
        if !self.native() && self.server.api.port != 0 && self.server.running() {
            let _ = self.server.api.request(
                "POST /api/cancel",
                json!({}),
                &AtomicBool::new(false),
                2,
                true,
            );
        }
    }

    fn connect(&mut self, cancel: &AtomicBool) -> Result<()> {
        let start = Instant::now();
        let max_wait = if self.native() { 600 } else { 30 };
        let route = if self.native() {
            "GET /props"
        } else {
            "GET /api/info"
        };
        loop {
            check(cancel)?;
            if !self.server.running() {
                return Err("load_failed: server exited".into());
            }
            if start.elapsed() > Duration::from_secs(max_wait) {
                return Err("timeout".into());
            }
            if self.server.api.port == 0 {
                if let Ok(text) = fs::read_to_string(self.server.dir.path().join("port")) {
                    self.server.api.port = text
                        .trim()
                        .parse()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or("invalid_port")?;
                }
            }
            if self.server.api.port != 0 {
                match self
                    .server
                    .api
                    .request(route, Value::Null, cancel, 5, false)
                {
                    Ok(r) if r.code == 401 => {
                        // The running process already consumed the file.
                        fs::remove_file(self.server.dir.path().join("key"))
                            .map_err(|e| e.to_string())?;
                        return Ok(());
                    }
                    Ok(r) if r.code == 503 => (),
                    Ok(_) => return Err("unauthorized: API key not enforced".into()),
                    Err(e) if e == "not_listening" && start.elapsed() < Duration::from_secs(30) => {
                    }
                    Err(e) => return Err(e),
                }
            }
            thread::sleep(Duration::from_millis(150))
        }
    }
    fn bigmoe_load(&self, cancel: &AtomicBool) -> Result<()> {
        let api = &self.server.api;
        let p = &self.profile;
        let auto = p["mode"] == "auto";
        let info = api.json("GET /api/info", Value::Null, cancel)?;
        if info["state"] != "empty" {
            return Err("busy".into());
        }
        if auto && info["planner_available"] != true {
            return Err("unsupported_capability: planner".into());
        }
        let mut values = json!({"model":p["model"],"threads":p["threads"],"ctx-size":p["context"]});
        if let Some(file) = p["mmproj"].as_str() {
            values["mmproj"] = json!(file);
            values["image-max-tokens"] = json!(context::IMAGE_BUDGET);
        }
        if !auto {
            values["moe-stream"] = json!(p["moe_stream"] == true);
            values["gpu-layers"] = if p["mode"] == "cpu" {
                json!(0)
            } else {
                json!(p["gpu_layers"].as_u64().unwrap_or(1))
            };
        }
        for (src, key) in [
            ("gpu_expert_mib", "device-cache-mb"),
            ("ram_expert_mib", "cache-mb"),
        ] {
            if !p[src].is_null() && (src != "gpu_expert_mib" || p["mode"] != "cpu") {
                values[key] = p[src].clone();
            }
        }
        // A device cache computes experts on the GPU. Overlap I/O requires CPU experts.
        if values["device-cache-mb"].as_u64().unwrap_or(0) > 0 {
            values["overlap"] = json!(false);
        }
        let cfg = api.json(
            "PUT /api/config",
            json!({"values":values,"auto_plan":auto}),
            cancel,
        )?;
        check_config(&cfg)?;
        let applied = api.json("GET /api/config", Value::Null, cancel)?;
        verify_config(&applied, &values, auto)?;
        let response = api.request(
            "POST /api/session/load",
            json!({"model":p["model"]}),
            cancel,
            150,
            true,
        )?;
        let accepted = response.code == 202;
        response.json()?;
        if !accepted {
            return Err("load_failed: unexpected acknowledgement".into());
        }
        Ok(())
    }

    fn verify(&mut self, cancel: &AtomicBool) -> Result<bool> {
        let p = &self.profile;
        let api = &self.server.api;
        if self.native() {
            let props = api.request("GET /props", Value::Null, cancel, 10, true)?;
            if props.code == 503 {
                return Ok(false);
            }
            let data = props.json()?;
            if data["model_alias"] != p["preset"] || data["model_path"] != p["model"] {
                return Err("wrong_model".into());
            }
            self.details["vision"] = json!(data["modalities"]["vision"] == true);
            self.details["projector"] = json!(p["mmproj"]
                .as_str()
                .and_then(|path| std::path::Path::new(path).file_name()?.to_str()));
            self.details["version"] = api.version(&data["build_info"]);
            self.details["n_ctx"] = data["default_generation_settings"]["n_ctx"].clone();
        } else {
            let data = api.json("GET /api/info", Value::Null, cancel)?;
            if !bigmoe_ready(&data, &p["model"])? {
                self.details["state"] = data["state"].clone();
                return Ok(false);
            }
            self.details["vision"] = json!(data["model"]["vision"] == true);
            self.details["projector"] = data["model"]["projector"].clone();
            if let Some(file) = p["mmproj"].as_str() {
                if std::path::Path::new(file)
                    .file_name()
                    .and_then(|n| n.to_str())
                    != data["model"]["projector"].as_str()
                {
                    return Err("wrong_projector".into());
                }
            }
            self.details["streaming"] = json!(data["model"]["streaming"].as_bool());
            self.details["version"] = api.version(&data["version"]);
            self.details["n_ctx"] = data["model"]["n_ctx"].clone();
            expert_mode(p, &self.details["streaming"])?;
        }
        if p["mmproj"].is_string() && self.details["vision"] != true {
            return Err("vision_unavailable".into());
        }
        if !self.details["n_ctx"].as_u64().is_some_and(|n| n > 0) {
            return Err("invalid_context_size".into());
        }
        self.details["state"] = json!("ready");
        Ok(true)
    }

    fn init(&mut self, cancel: &AtomicBool, emit: &mut Emit) -> Result<()> {
        self.connect(cancel)?;
        if !self.native() {
            if self.profile["mode"] == "auto" {
                emit("model.state", json!({"state":"planning"}))
            }
            self.bigmoe_load(cancel)?;
        }
        let deadline = Instant::now() + Duration::from_secs(600);
        while !self.verify(cancel)? {
            check(cancel)?;
            if Instant::now() >= deadline {
                return Err("timeout".into());
            }
            emit("model.state", self.status(None));
            thread::sleep(Duration::from_millis(250))
        }
        // A server that doesn't understand ?cached could perform measurements.
        // Query only documented versions after a confirmed automatic load.
        if !self.native()
            && self.profile["mode"] == "auto"
            && matches!(self.details["version"].as_str(), Some("0.57.1" | "0.51.2"))
        {
            self.details["plan"] = match self.server.api.request(
                "GET /api/plan?cached=1",
                Value::Null,
                cancel,
                2,
                true,
            ) {
                Ok(response) if response.code == 409 => json!({"state":"busy"}),
                Ok(response) => match response.json() {
                    Ok(plan) => plan_sample(&plan, &self.profile["model"]),
                    Err(_) => json!({"state":"unavailable"}),
                },
                Err(_) => json!({"state":"unavailable"}),
            };
            check(cancel)?;
        }
        Ok(())
    }

    fn generate(
        &mut self,
        mut body: Value,
        cancel: &AtomicBool,
        emit: &mut Emit,
        trace: Option<&Trace>,
    ) -> Result<Value> {
        if !self.server.running() || !self.verify(cancel)? {
            return Err("not_ready".into());
        }
        let p = &self.profile;
        self.ready(cancel)?;
        check(cancel)?;
        apply_sampling(&mut body, p)?;
        body["model"] = p["preset"].clone();
        body["stream"] = json!(true);
        body["stream_options"] = json!({"include_usage":true});
        body["return_progress"] = json!(true);
        if self.native() {
            body["timings_per_token"] = json!(true);
        }
        body["max_tokens"] = p["max_tokens"].clone();
        body["chat_template_kwargs"] = json!({"enable_thinking":p["thinking"]==true});
        if !self.native() {
            body["think"] = json!(p["thinking"] == true);
        }
        if body["tools"].as_array().is_some_and(|t| !t.is_empty()) {
            body["tool_choice"] = json!("auto");
            body["parallel_tool_calls"] = json!(false);
        }
        let window = self.details["n_ctx"]
            .as_u64()
            .filter(|n| *n > 0)
            .or_else(|| p["context"].as_u64())
            .ok_or("invalid_config: context")?;
        let media = has_images(&body);
        if media && (self.details["vision"] != true || !p["mmproj"].is_string()) {
            return Err("vision_unavailable".into());
        }
        let plan = context::budget(
            &self.server.api,
            self.native(),
            &mut body,
            window as usize,
            p["max_tokens"]
                .as_u64()
                .ok_or("invalid_config: max_tokens")? as usize,
            cancel,
        )?;
        let mut tokens = tokens::Tokens::new(self.native());
        tokens.budget(plan, emit);
        if let Some(record) = trace {
            if media {
                record("request", &json!({"media_redacted":true}));
            } else {
                record("request", &body);
            }
        }
        let response = self.server.api.request_sent(
            "POST /v1/chat/completions",
            body,
            cancel,
            3600,
            true,
            || emit("request.sent", json!({})),
        )?;
        if response.code != 200 {
            return response.json().and(Err("malformed_response".into()));
        }
        let mut clock = Instant::now();
        let answer = sse::decode(response.body, response.stream, cancel, &mut |kind, data| {
            if kind == "inference.stats" {
                tokens.update(data, emit)
            } else {
                emit(kind, data)
            }
            if clock.elapsed().as_secs() >= 1 {
                emit("metrics.sample", self.status(None));
                clock = Instant::now();
            }
        });
        tokens.publish(emit);
        let answer = answer?;
        check(cancel)?;
        if let Some(record) = trace {
            record("response", &answer);
        }
        emit("metrics.sample", self.status(Some(cancel)));
        check(cancel)?;
        Ok(answer)
    }
}

#[derive(Default)]
pub struct Engine {
    session: Option<Session>,
    generation: u64,
    failure: Option<Value>,
    trace: Option<Trace>,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_trace(&mut self, trace: Option<Trace>) {
        self.trace = trace;
    }

    fn failed(&mut self, cause: &str, mut status: Value, emit: &mut Emit) {
        self.stop();
        status["state"] = json!("error");
        status["error"] = json!(cause);
        status["generation"] = json!(self.generation);
        if let Some(map) = status.as_object_mut() {
            map.remove("pid");
            map.remove("port");
        }
        self.failure = Some(status.clone());
        emit("model.state", status);
    }

    pub fn load(&mut self, profile: &Value, cancel: &AtomicBool, emit: &mut Emit) -> Result<()> {
        check(cancel)?;
        validate_sampling(profile)?;
        if let Some(session) = &mut self.session {
            if session.server.running() && same_load(&session.profile, profile) {
                let ready = session.verify(cancel).and_then(|ok| {
                    if ok {
                        session.ready(cancel)
                    } else {
                        Err("not_ready".into())
                    }
                });
                check(cancel)?;
                match ready {
                    Ok(status) => {
                        session.profile = profile.clone();
                        emit("model.state", status);
                        return Ok(());
                    }
                    Err(e) => {
                        let status = session.status(None);
                        self.failed(&e, status, emit);
                        return Err(e);
                    }
                }
            }
        }
        process::validate(profile)?;
        check(cancel)?;
        self.stop();
        self.generation += 1;
        let mut details = json!({"state":"loading","generation":self.generation,"engine":profile["engine"],"preset":profile["preset"],"mode":profile["mode"],"model":profile["model"]});
        if profile["ram_limit_mib"].is_u64() {
            details["ram_limit_mib"] = profile["ram_limit_mib"].clone();
        }
        let launched = (|| {
            if profile["mode"] != "cpu" {
                let cards =
                    devices::cuda_devices_cancel(cancel).ok_or("gpu_telemetry_unavailable")?;
                let plan = devices::budget(profile, &cards)?;
                details
                    .as_object_mut()
                    .unwrap()
                    .extend(plan.as_object().unwrap().clone());
            }
            check(cancel)?;
            Server::start(profile, details["gpu_id"].as_str())
        })();
        let server = match launched {
            Ok(server) => server,
            Err(e) => {
                check(cancel)?;
                self.failed(&e, details, emit);
                return Err(e);
            }
        };
        let metrics = Metrics::new(server.api.pid, details["gpu_id"].as_str());
        let mut session = Session {
            server,
            metrics,
            profile: profile.clone(),
            details,
        };
        emit("model.state", session.status(None));
        let initialized = session
            .init(cancel, emit)
            .and_then(|_| session.ready(cancel));
        if cancel.load(Ordering::Acquire) || matches!(&initialized,Err(e) if e=="cancelled") {
            session.cancel();
            drop(session);
            emit("model.state", self.status());
            return Err("cancelled".into());
        }
        match initialized {
            Ok(ready) => {
                self.session = Some(session);
                emit("model.state", ready);
                Ok(())
            }
            Err(e) => {
                let error = session.server.failure(&e);
                let status = session.status(None);
                drop(session);
                self.failed(&error, status, emit);
                Err(error)
            }
        }
    }

    pub fn generate(&mut self, body: Value, cancel: &AtomicBool, emit: &mut Emit) -> Result<Value> {
        self.generate_inner(body, cancel, emit, true)
    }

    fn generate_inner(
        &mut self,
        body: Value,
        cancel: &AtomicBool,
        emit: &mut Emit,
        trace: bool,
    ) -> Result<Value> {
        check(cancel)?;
        let session = self.session.as_mut().ok_or("not_ready")?;
        let result = session.generate(body, cancel, emit, self.trace.as_ref().filter(|_| trace));
        if cancel.load(Ordering::Acquire) || matches!(&result,Err(e) if e=="cancelled") {
            session.cancel();
            self.stop();
            emit("model.state", self.status());
            return Err("cancelled".into());
        }
        if let Err(e) = &result {
            if !e.starts_with("context_full") {
                let error = session.server.failure(e);
                let status = session.status(None);
                self.failed(&error, status, emit);
                return Err(error);
            }
        }
        result
    }
    pub fn stop(&mut self) {
        self.session = None;
        self.failure = None;
    }
    pub fn status(&self) -> Value {
        self.session
            .as_ref()
            .map(|s| s.status(None))
            .or_else(|| self.failure.clone())
            .unwrap_or_else(|| json!({"state":"empty","generation":self.generation}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t18_server_diagnostics_do_not_echo_credentials() {
        let api = http::Api {
            pid: 0,
            port: 0,
            key: "synthetic-credential".to_owned(),
        };
        let diagnostic = format!("Authorization: Bearer {}", api.key);
        assert!(api.version(&json!(diagnostic)).is_null());
        assert_eq!(api.version(&json!("b13017")), "b13017");
        let data = json!({"error":{"message":diagnostic},"rejected":{"threads":diagnostic, (diagnostic.clone()):"bad"}});
        assert_eq!(engine_error(&data, 401), "unauthorized: HTTP 401");
        assert_eq!(
            check_config(&data).unwrap_err(),
            "invalid_config: rejected threads"
        );
        assert_eq!(
            bigmoe_ready(&data, &Value::Null).unwrap_err(),
            "load_failed: unexpected server state"
        );
    }

    #[test]
    fn failed_launch_has_no_ready_state_and_can_retry() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let server = temp.path().join("bmoe-server");
        let fixture = temp.path().join("empty");
        fs::write(&fixture, []).unwrap();
        fs::write(
            &server,
            "#!/bin/sh\necho 'CUDA error: OUT OF MEMORY' >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&server, fs::Permissions::from_mode(0o700)).unwrap();
        let profile = json!({"engine":"bigmoe","mode":"cpu","server":server,"model":fixture,"preset":"fixture","threads":1,"context":1024});
        let mut engine = Engine::new();
        let cancel = AtomicBool::new(false);
        for generation in 1..=2 {
            let error = engine
                .load(&profile, &cancel, &mut |_, v| {
                    assert_ne!(v["state"], "ready")
                })
                .unwrap_err();
            assert_eq!(error, "out_of_memory");
            let status = engine.status();
            assert_eq!(status["state"], "error");
            assert_eq!(status["error"], "out_of_memory");
            assert_eq!(status["generation"], generation);
            assert!(status["pid"].is_null());
        }
        engine.stop();
        assert_eq!(engine.status()["state"], "empty");
        assert!(engine_error(
            &json!({"error":{"message":"context allocation: out of memory"}}),
            503
        )
        .starts_with("out_of_memory"));
    }

    #[test]
    fn only_request_options_reuse_process() {
        let original = json!({"model":"a","preset":"b","context":1024,"temperature":1});
        let mut next = original.clone();
        next["temperature"] = json!(0.1);
        next["thinking"] = json!(true);
        next["max_tokens"] = json!(200);
        for &key in SAMPLING {
            next[key] = json!(1);
        }
        assert!(same_load(&original, &next));
        for field in [
            "engine",
            "mode",
            "model",
            "server",
            "context",
            "preset",
            "template",
            "threads",
            "gpu_layers",
            "moe_stream",
            "future_option",
        ] {
            let mut changed = next.clone();
            changed[field] = json!("changed");
            assert!(!same_load(&original, &changed), "{field}");
            assert!(!same_load(&changed, &original), "{field}");
        }
    }

    #[test]
    fn sampling_preserves_zeros_and_omits_defaults() {
        let profile = json!({"temperature":0.4,"top_k":0,"min_p":0,"top_p":null,"repeat_penalty":1.1,"presence_penalty":-1.0,"seed":0});
        validate_sampling(&profile).unwrap();
        let mut body = json!({"top_p":0.7,"messages":[]});
        apply_sampling(&mut body, &profile).unwrap();
        assert!(body.get("top_p").is_none());
        assert_eq!(body["messages"], json!([]));
        for &key in SAMPLING {
            assert_eq!(body[key], profile[key], "{key}");
        }
        apply_sampling(&mut body, &json!({})).unwrap();
        assert_eq!(body, json!({"messages":[]}));
    }

    #[test]
    fn sampling_bounds_are_validated_before_starting_a_server() {
        for (key, lower, upper, invalid) in [
            (
                "top_k",
                json!(0),
                json!(i32::MAX),
                json!([-1, 1.5, 2147483648u64]),
            ),
            (
                "seed",
                json!(-1),
                json!(u32::MAX),
                json!([-2, 42.5, 4294967296u64]),
            ),
            ("top_p", json!(0), json!(1), json!([-0.1, 1.1])),
            ("min_p", json!(0), json!(1), json!([-0.1, 1.1])),
            ("presence_penalty", json!(-2), json!(2), json!([-2.1, 2.1])),
            ("repeat_penalty", json!(0.001), json!(100), json!([0, 101])),
        ] {
            for value in [lower, upper, Value::Null] {
                validate_sampling(&json!({(key):value})).unwrap();
            }
            for value in invalid
                .as_array()
                .unwrap()
                .iter()
                .chain([&json!("1"), &json!(true)])
            {
                let err = Engine::new()
                    .load(
                        &json!({(key):value}),
                        &AtomicBool::new(false),
                        &mut |_, _| panic!(),
                    )
                    .unwrap_err();
                assert_eq!(err, format!("invalid_config: {key}"))
            }
        }
    }

    #[test]
    fn pre_cancelled_load_does_not_start_or_emit() {
        let mut engine = Engine::new();
        let result = engine.load(&Value::Null, &AtomicBool::new(true), &mut |_, _| panic!());
        assert_eq!(result.unwrap_err(), "cancelled");
        assert_eq!(engine.status(), json!({"state":"empty","generation":0}));
    }

    #[test]
    fn manual_expert_streaming_requires_confirmation_auto_observes_the_actual_mode() {
        for mode in ["cpu", "hybrid"] {
            let profile = json!({"mode":mode,"moe_stream":true});
            assert_eq!(
                expert_mode(&profile, &json!(false)).unwrap_err(),
                "streaming_declined"
            );
            assert_eq!(
                expert_mode(&profile, &Value::Null).unwrap_err(),
                "streaming_unconfirmed"
            );
            expert_mode(&profile, &json!(true)).unwrap();
        }
        expert_mode(&json!({"mode":"auto","moe_stream":true}), &json!(false)).unwrap();
        expert_mode(&json!({"mode":"cpu","moe_stream":false}), &json!(false)).unwrap();
    }

    #[test]
    fn cached_plan_must_belong_to_the_active_model_and_stays_separate_from_actual_mode() {
        let path = json!("/test/model");
        let plan = json!({"available":true,"model":path,"from_last_load":true,"regime":"fits","streaming_declined":true,
            "decline_reason":"fits in memory","args":["private"],"values":{"cache-mb":128,"device-cache-mb":0,"gpu-layers":5}});
        let sample = plan_sample(&plan, &path);
        assert_eq!(sample["state"], "cached");
        assert_eq!(sample["streaming_declined"], true);
        assert_eq!(sample["ram_expert_mib"], 128);
        assert_eq!(sample["gpu_expert_mib"], 0);
        assert!(sample.get("streaming").is_none());
        assert!(sample.get("args").is_none());
        assert_eq!(plan_sample(&plan, &json!("/other"))["state"], "unconfirmed");
        assert_eq!(
            plan_sample(&json!({"available":true,"none":true}), &path)["state"],
            "none"
        );
        assert_eq!(
            plan_sample(&json!({"available":false}), &path)["state"],
            "unavailable"
        );
    }

    #[test]
    fn bigmoe_lifecycle_and_failures() {
        let fixtures: Value =
            serde_json::from_str(include_str!("../../../fixtures/engine.json")).unwrap();
        let events = fixtures["bigmoe"].as_array().unwrap();
        let ready = &events.last().unwrap()[2];
        let path = &ready["model"]["path"];
        assert!(bigmoe_ready(ready, path).unwrap());
        for event in events
            .iter()
            .filter(|e| e[3] == "loading" || e[3] == "planning")
        {
            if event[0] == "GET /api/info" {
                assert!(!bigmoe_ready(&event[2], path).unwrap());
            }
        }
        for event in fixtures["negative"].as_array().unwrap() {
            let err = if event[0] == "PUT /api/config" {
                check_config(&event[2]).unwrap_err()
            } else {
                bigmoe_ready(&event[2], path).unwrap_err()
            };
            assert!(err.starts_with(event[3].as_str().unwrap()));
        }
    }
}
