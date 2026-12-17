use super::*;
use crate::journal;

#[derive(Clone)]
pub(super) struct Log {
    dir: PathBuf,
    config: Value,
    failed: Arc<AtomicBool>,
    chat: Value,
    run: String,
}
impl Log {
    pub(super) fn write(&self, name: &str, data: &Value) {
        if journal::event(&self.dir, &self.config, name, data).is_err() {
            self.failed.store(true, Ordering::Release);
        }
    }
    pub(super) fn trace(&self) -> bool {
        journal::trace_active(&self.config)
    }
    pub(super) fn record(&self, name: &str, data: &Value) {
        let mut envelope = json!({"session_id":self.chat,"run_id":self.run,"payload":data});
        if name == "response" {
            envelope["reasoning_present"] = json!(data["reasoning_content"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
        }
        self.write(name, &envelope);
    }
    pub(super) fn attach(&self, engine: &mut Engine) {
        if self.trace() {
            let log = self.clone();
            engine.set_trace(Some(Box::new(move |name, data| log.record(name, data))));
        }
    }
}

impl Service {
    pub(super) fn log(&self, chat: Value, run: String) -> Log {
        let mut config = self.store.profiles().unwrap_or_default()["logging"].take();
        if config.is_null() {
            config = journal::defaults();
        }
        Log {
            dir: self.dir.clone(),
            config,
            failed: self.log_error.clone(),
            chat,
            run,
        }
    }
    pub(super) fn help_me(&self, args: &Value) -> Reply {
        let question = field(args, "question")?.trim();
        let guide = field(args, "guide")?.trim();
        if question.is_empty()
            || question.len() > 16384
            || guide.is_empty()
            || guide.len() > 256 * 1024
        {
            return Err("invalid_config: help_me".into());
        }
        let active = self.active.lock().unwrap();
        if active.is_some()
            || self.resetting.load(Ordering::Acquire)
            || self.help.load(Ordering::Acquire)
        {
            return Err("busy".into());
        }
        let mut rt = self.runtime.lock().unwrap();
        if rt.settings["engine"] == "demo"
            || rt.status()["state"] != "ready"
            || rt.settings["engine"] != args["engine"]
            || rt.settings["preset"] != args["preset"]
        {
            return Err("not_ready".into());
        }
        self.help_cancel.store(false, Ordering::Release);
        self.help.store(true, Ordering::Release);
        drop(active);
        let log = self.log(Value::Null, Uuid::new_v4().to_string());
        log.record("run.started", &json!({"source":"help_me"}));
        let start = Instant::now();
        log.attach(&mut rt.engine);
        let messages =
            json!([{"role":"system","content":guide},{"role":"user","content":question}]);
        let result = rt
            .engine
            .generate(
                json!({"messages":messages}),
                &self.help_cancel,
                &mut |name, data| log.record(name, &data),
            )
            .and_then(|v| {
                v["content"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|answer| json!({"answer":answer}))
                    .ok_or_else(|| "empty_response".into())
            });
        rt.engine.set_trace(None);
        rt.last = Instant::now();
        let status = match &result {
            Ok(_) => "completed",
            Err(e) if e == "cancelled" => "cancelled",
            _ => "failed",
        };
        log.record(
            "run.finished",
            &json!({"source":"help_me","status":status,"duration_ms":start.elapsed().as_millis()}),
        );
        self.help.store(false, Ordering::Release);
        result
    }
}
