//! The stand owns its input, history, event stream and one pending pair.
//! Only the model catalog and the runtime slot are shared with normal chat.
#[path = "stand_agent.rs"]
mod agent;
use super::*;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::os::unix::fs::MetadataExt;
use vortallum_agent::stand::StandStore;

pub(super) struct Stand {
    db: StandStore,
    queue: Mutex<Queue>,
}

#[derive(Default)]
struct Queue {
    pending: Option<Pending>,
    // Cancellation IPC can overtake a start still resolving a model or hashing a server.
    cancelled: VecDeque<String>,
}

struct Pending {
    id: String,
    run: Arc<Run>,
}

const OPTIONS: &[&str] = &[
    "preset",
    "engine",
    "mode",
    "threads",
    "threads_auto",
    "context",
    "max_tokens",
    "temperature",
    "seed",
    "system",
    "thinking",
    "gpu_id",
    "gpu_layers",
    "vram_target_mib",
    "reserve_mib",
    "ram_limit_mib",
    "gpu_expert_mib",
    "ram_expert_mib",
    "moe_stream",
    "top_p",
    "min_p",
    "top_k",
    "presence_penalty",
    "repeat_penalty",
];
const MODES: &[&str] = &["execution", "skill_aliases", "tool_names", "round_limit"];
const IDS: &[&str] = &["weights_id", "build_id", "device_id", "template_id"];

fn check_keys(value: &Value, allowed: &[&str]) -> Result<(), String> {
    if !value
        .as_object()
        .is_some_and(|obj| obj.keys().all(|k| allowed.contains(&k.as_str())))
    {
        return Err("invalid_comparison".into());
    }
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// Identify every shard without reading gigabytes on each form edit. This is a
// local file revision, not a cryptographic integrity check on the model.
fn revision(files: &[PathBuf]) -> Result<String, String> {
    let mut sha = Sha256::new();
    for file in files {
        let m = file.metadata().map_err(|_| "missing_part")?;
        sha.update(file.as_os_str().as_encoded_bytes());
        for v in [
            m.dev(),
            m.ino(),
            m.len(),
            m.ctime() as u64,
            m.ctime_nsec() as u64,
        ] {
            sha.update(v.to_le_bytes());
        }
    }
    Ok(format!("{:x}", sha.finalize()))
}

fn identifiers(engine: &Value) -> Reply {
    let model = Path::new(field(engine, "model")?);
    let weights = revision(&catalog::parts(model).ok_or("missing_part")?)?;
    let template = if let Some(path) = engine["template"].as_str() {
        revision(&[path.into()])?
    } else if engine["engine"] == "native"
        && model
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("qwen2.5-coder-14b-instruct-q6_k.gguf"))
    {
        digest(include_bytes!("../../crates/engine/src/qwen25-coder.jinja"))
    } else {
        format!("gguf:{weights}")
    };
    let device = if engine["mode"] == "cpu" {
        "cpu"
    } else {
        engine["gpu_id"].as_str().unwrap_or("auto")
    };
    Ok(
        json!({"weights_id":weights, "template_id":template, "device_id":device,
        "build_id":revision(&[field(engine,"server")?.into()])?}),
    )
}

fn snapshot_files(job: &Value) -> Reply {
    let prompt = field(job, "prompt")?;
    let files = job["files"].as_array().ok_or("invalid_files")?;
    let mut bytes = prompt.len();
    if prompt.trim().is_empty() || prompt.contains('\0') || bytes > 1024 * 1024 || files.len() > 8 {
        return Err("invalid_comparison".into());
    }
    let mut result = vec![];
    for file in files {
        check_keys(file, &["name", "text", "sha256"])?;
        let name = field(file, "name")?;
        let text = field(file, "text")?;
        bytes += text.len();
        if bytes > 1024 * 1024
            || text.contains('\0')
            || name.trim().is_empty()
            || name.len() > 255
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\'))
        {
            return Err("invalid_files".into());
        }
        let hash = digest(text.as_bytes());
        if file.get("sha256").is_some_and(|h| h != &hash) {
            return Err("file_changed".into());
        }
        result.push(json!({"name":name,"text":text,"sha256":hash}));
    }
    Ok(Value::Array(result))
}

fn body(job: &Value, variant: &str, skills: &str) -> Value {
    let mut messages = vec![];
    let system = job[variant]["system"].as_str().unwrap_or_default();
    if !system.is_empty() || !skills.is_empty() {
        messages.push(json!({"role":"system","content":format!("{system}{skills}")}));
    }
    let mut text = job["prompt"].as_str().unwrap().to_owned();
    for file in job["files"].as_array().unwrap() {
        text.push_str("\n\n--- ");
        text.push_str(file["name"].as_str().unwrap());
        text.push_str(" ---\n");
        text.push_str(file["text"].as_str().unwrap());
    }
    messages.push(json!({"role":"user","content":text}));
    json!({"messages":messages})
}

impl Service {
    fn stand_defaults(&self) -> Reply {
        let mut defaults = catalog::defaults(&self.root);
        // Only the global model directory is shared. In particular do not merge
        // common prompts, tool permissions or a chat's overrides here.
        if let Some(root) = self.store.profiles()?["common"]["models_root"].as_str() {
            defaults["models_root"] = json!(root);
        }
        defaults["seed"] = json!(42);
        Ok(defaults)
    }

    fn stand_profile(
        &self,
        defaults: &Value,
        input: &Value,
    ) -> Result<(Value, Value, agent::Resources), String> {
        let mut settings = defaults.clone();
        let preset = field(input, "preset")?;
        if !matches!(field(input, "engine")?, "native" | "bigmoe") {
            return Err("invalid_config: engine".into());
        }
        if let Some(rec) = catalog::presets(&self.root)[preset]["recommended"].as_object() {
            settings.as_object_mut().unwrap().extend(rec.clone());
        }
        for (key, value) in input.as_object().unwrap() {
            if OPTIONS.contains(&key.as_str()) {
                settings[key] = value.clone();
            } else if !IDS.contains(&key.as_str())
                && !MODES.contains(&key.as_str())
                && key != "resource_hash"
            {
                return Err("invalid_comparison".into());
            }
        }
        // JS does not preserve the difference between e.g. 1.0 and 1 on replay.
        for key in [
            "temperature",
            "top_p",
            "min_p",
            "presence_penalty",
            "repeat_penalty",
        ] {
            if let Some(n) = settings[key].as_f64() {
                settings[key] = json!(n);
            }
        }
        if input.get("threads").is_some() && input.get("threads_auto").is_none() {
            settings["threads_auto"] = json!(false);
        }
        if settings["threads_auto"] == true {
            settings["threads"] = defaults["threads"].clone();
        }
        let server = crate::setup::server(
            &self.dir,
            field(&settings, "engine")?,
            field(&settings, "mode")?,
        )?;
        // Comparison prompts carry text only.
        settings["vision_mode"] = json!("off");
        let engine = catalog::profile(&self.root, &settings, server)?;
        let mut profile = identifiers(&engine)?;
        for &key in OPTIONS {
            profile[key] = settings[key].clone();
        }
        let resources = self.resolve_resources(input, &mut profile)?;
        Ok((profile, engine, resources))
    }

    fn plan(&self, input: &Value) -> Reply {
        check_keys(input, &["prompt", "files", "A", "B"])?;
        let files = snapshot_files(input)?;
        let defaults = self.stand_defaults()?;
        let (a, _, _) = self.stand_profile(&defaults, &input["A"])?;
        let (b, _, _) = self.stand_profile(&defaults, &input["B"])?;
        if a["execution"] == "agent" || b["execution"] == "agent" {
            let mut names = std::collections::HashSet::new();
            for f in files.as_array().unwrap() {
                let name = field(f, "name")?;
                if name.starts_with('.') || !names.insert(name) {
                    return Err("invalid_agent_filename".into());
                }
            }
        }
        let differences: Vec<_> = OPTIONS
            .iter()
            .chain(IDS)
            .chain(MODES)
            .filter(|&&key| a[key] != b[key])
            .collect();
        let job = json!({"prompt":input["prompt"],"files":files,"A":a,"B":b});
        let hash = digest(job.to_string().as_bytes());
        let busy = self.active.lock().unwrap().is_some() || self.help.load(Ordering::Acquire);
        Ok(json!({"job":job,"plan_hash":hash,"differences":differences,"busy":busy}))
    }

    fn open_stand(&self) -> Result<Arc<Stand>, String> {
        let mut slot = self.stand.lock().unwrap();
        if let Some(stand) = slot.as_ref() {
            return Ok(stand.clone());
        }
        let stand = Arc::new(Stand {
            db: StandStore::open(&self.dir.join("stand.sqlite"))?,
            queue: Mutex::default(),
        });
        *slot = Some(stand.clone());
        Ok(stand)
    }

    pub(super) fn cancel_stand(&self) {
        if let Some(stand) = self.stand.lock().unwrap().as_ref() {
            if let Some(pending) = &stand.queue.lock().unwrap().pending {
                pending.run.cancel();
            }
        }
    }

    pub(super) fn stand_api(self: &Arc<Self>, op: &str, args: &Value, output: Output) -> Reply {
        if op == "comparison_resources" {
            return self.comparison_resources();
        }
        if op == "preview_comparison" {
            check_keys(args, &["job"])?;
            return self.plan(&args["job"]);
        }
        let stand = self.open_stand()?;
        let db = &stand.db;
        let id = || field(args, "comparison_id");
        match op {
            "respond_comparison" => stand.respond(args),
            "list_comparisons" => db.list(),
            "read_comparison" => db.read(id()?),
            "delete_comparison" => db.delete(id()?),
            "select_comparison_result" => db.select(id()?, field(args, "run_id")?),
            "list_comparison_profiles" => db.list_profiles(),
            "delete_comparison_profile" => db.delete_profile(field(args, "name")?),
            "save_comparison_profile" => {
                let (mut profile, _, _) =
                    self.stand_profile(&self.stand_defaults()?, &args["profile"])?;
                for &k in IDS {
                    profile.as_object_mut().unwrap().remove(k);
                }
                profile.as_object_mut().unwrap().remove("resource_hash");
                db.save_profile(field(args, "name")?, &profile)
            }
            "start_comparison" => self.start_pair(stand, args, output),
            "cancel_comparison" => {
                let request = request_id(args)?;
                let mut queue = stand.queue.lock().unwrap();
                if let Some(p) = queue.pending.as_ref().filter(|p| p.run.id == request) {
                    if !args["comparison_id"].is_null() && args["comparison_id"] != p.id {
                        return Err("stale_decision".into());
                    }
                    p.run.cancel();
                    self.finished.notify_all();
                } else if args["comparison_id"].is_null() {
                    queue.cancelled.push_back(request.to_owned());
                    if queue.cancelled.len() > 64 {
                        queue.cancelled.pop_front();
                    }
                }
                Ok(Value::Null)
            }
            _ => Err("unsupported_capability".into()),
        }
    }

    fn start_pair(self: &Arc<Self>, stand: Arc<Stand>, args: &Value, output: Output) -> Reply {
        check_keys(
            args,
            &["request_id", "job", "plan_hash", "comparison_id", "only_b"],
        )?;
        let request = request_id(args)?;
        let id = match &args["comparison_id"] {
            Value::Null => None,
            Value::String(s) => Some(s.as_str()),
            _ => return Err("invalid_comparison".into()),
        };
        let only_b = match args.get("only_b") {
            Some(Value::Bool(v)) => *v,
            None => false,
            _ => return Err("invalid_comparison".into()),
        };
        let mut plan = self.plan(&args["job"])?;
        if plan["plan_hash"] != args["plan_hash"] {
            return Err("stale_plan".into());
        }
        let job = plan["job"].take();
        let mut queue = stand.queue.lock().unwrap();
        if self.resetting.load(Ordering::Acquire)
            || self.setup_required.load(Ordering::Acquire)
            || queue.cancelled.iter().any(|key| key == request)
        {
            return Err("cancelled".into());
        }
        if queue.pending.as_ref().is_some_and(|p| p.run.id != request) {
            return Err("busy".into());
        }
        let batch = stand.db.enqueue(request, id, &job, only_b)?;
        let comparison = field(&batch, "comparison_id")?.to_owned();
        let receipt = stand.db.read(&comparison)?;
        if batch["created"] != true {
            return Ok(receipt);
        }
        let run = Arc::new(Run {
            id: request.to_owned(),
            chat: String::new(),
            cancel: AtomicBool::new(false),
            decision: Mutex::default(),
            deferred: Mutex::new(Deferred::Closed),
            wake: Condvar::new(),
        });
        queue.pending = Some(Pending {
            id: comparison.clone(),
            run: run.clone(),
        });
        let owner = self.clone();
        let worker = stand.clone();
        let attempts = batch["runs"].as_array().unwrap().clone();
        let spawn = thread::Builder::new().name("stand".into()).spawn(move || {
            // Recover the runtime slot through ActiveTurn before releasing the queue.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                owner.execute_pair(&worker, &run, &job, &attempts, &comparison, &output);
            }));
            if outcome.is_err() {
                for attempt in &attempts {
                    let _ = worker.db.update(
                        attempt["run_id"].as_str().unwrap(),
                        "interrupted",
                        &json!({}),
                    );
                }
                worker.queue.lock().unwrap().pending = None;
            }
        });
        if spawn.is_err() {
            queue.pending = None;
            for a in batch["runs"].as_array().unwrap() {
                stand.db.update(
                    field(a, "run_id")?,
                    "failed",
                    &json!({"error":"worker_unavailable"}),
                )?;
            }
            return Err("worker_unavailable".into());
        }
        Ok(receipt)
    }

    fn reserve_stand(&self, run: &Arc<Run>) -> Option<ActiveTurn<'_>> {
        let mut active = self.active.lock().unwrap();
        loop {
            if run.cancel.load(Ordering::Acquire)
                || self.resetting.load(Ordering::Acquire)
                || self.setup_required.load(Ordering::Acquire)
            {
                return None;
            }
            if active.is_none() && !self.help.load(Ordering::Acquire) {
                *active = Some(run.clone());
                return Some(ActiveTurn(self));
            }
            active = self
                .finished
                .wait_timeout(active, Duration::from_millis(100))
                .unwrap()
                .0;
        }
    }

    fn execute_pair(
        &self,
        stand: &Stand,
        run: &Arc<Run>,
        job: &Value,
        attempts: &[Value],
        id: &str,
        output: &Output,
    ) {
        let mut slot = self.reserve_stand(run);
        let mut used = false;
        for (index, attempt) in attempts.iter().enumerate() {
            let key = attempt["run_id"].as_str().unwrap();
            let variant = attempt["variant"].as_str().unwrap();
            let mut seq = 0u64;
            let mut send = |kind: &str, payload: Value| {
                seq += 1;
                output(
                    json!({"v":1,"comparison_id":id,"run_id":key,"variant":variant,
                    "generation":attempt["generation"],"seq":seq,"kind":kind,"payload":payload}),
                );
            };
            let mut stats = agent::Stats::default();
            let result = if slot.is_none() || run.cancel.load(Ordering::Acquire) {
                Err("cancelled".into())
            } else {
                stand.db.update(key, "running", &json!({})).and_then(|_| {
                    send("running", json!({}));
                    let (profile, engine, resources) =
                        self.stand_profile(&self.stand_defaults()?, &job[variant])?;
                    if profile != job[variant] {
                        return Err("stale_plan".into());
                    }
                    if run.cancel.load(Ordering::Acquire) {
                        return Err("cancelled".into());
                    }
                    let mut rt = self.runtime.lock().unwrap();
                    if !used {
                        // Never carry the chat's prefix cache or trace across the boundary.
                        rt.stop();
                        used = true;
                    }
                    if profile["execution"] == "agent" {
                        return stats.execute(
                            agent::Attempt {
                                job,
                                variant,
                                key,
                                run,
                                resources,
                            },
                            &mut send,
                            &mut |body, emit| {
                                rt.engine.compare_step(&engine, body, &run.cancel, emit)
                            },
                        );
                    }
                    rt.engine.compare(
                        &engine,
                        body(job, variant, &resources.instructions),
                        &run.cancel,
                        &mut |kind, payload| match kind {
                            "model.state" => send(kind, json!({"state":payload["state"]})),
                            "message.delta" => send("text", payload),
                            "reasoning.delta" => send("reasoning", payload),
                            "usage.updated" => send(kind, json!({"usage":payload})),
                            _ => (),
                        },
                    )
                })
            };
            let (mut status, mut payload) = match result {
                Err(ref e) if e == "cancelled" => ("cancelled", json!({})),
                _ if run.cancel.load(Ordering::Acquire) => ("cancelled", json!({})),
                Err(error) => ("failed", json!({"error":error})),
                Ok(answer) => ("completed", answer),
            };
            if job[variant]["execution"] == "agent" {
                stats.finish(&mut payload);
            }
            if let Err(e) = stand.db.update(key, status, &payload) {
                status = "failed";
                payload = json!({"error":e});
                run.cancel();
            }
            if index + 1 == attempts.len() {
                if used {
                    self.runtime.lock().unwrap().stop();
                    *self.cached.lock().unwrap() = json!({"state":"empty"});
                }
                drop(slot.take());
                stand.queue.lock().unwrap().pending = None;
            }
            send(status, payload);
        }
    }
}

fn request_id(args: &Value) -> Result<&str, String> {
    let request = field(args, "request_id")?;
    if request.is_empty() || request.len() > 128 {
        return Err("invalid_request_id".into());
    }
    Ok(request)
}

#[cfg(test)]
#[path = "stand_tests.rs"]
mod tests;
