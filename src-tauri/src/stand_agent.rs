//! An attempt owns an in-memory turn store and a private copy of its files.
//! Only the selected saved resources are resolved, separately for each side.
use super::*;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

#[derive(Default)]
pub(super) struct Resources {
    pub instructions: String,
    catalog: Value,
}

fn names(input: &Value, key: &str) -> Result<Vec<String>, String> {
    let Some(value) = input.get(key) else {
        return Ok(vec![]);
    };
    let mut list: Vec<String> =
        serde_json::from_value(value.clone()).map_err(|_| "invalid_comparison")?;
    list.sort();
    if list.len() > 512 || list.windows(2).any(|p| p[0] == p[1]) {
        return Err("invalid_comparison".into());
    }
    Ok(list)
}

fn available_tools(profiles: &Value) -> Reply {
    let mut all = vortallum_agent::tool_names();
    for tool in profiles["tools_catalog"].as_array().into_iter().flatten() {
        all.push(field(tool, "name")?.to_owned());
    }
    let dir = tempfile::tempdir().map_err(|_| "invalid_workspace")?;
    let report = vortallum_agent::tool_diagnostics(
        &json!({
            "agent":true,"workspace":dir.path(),"tools_catalog":profiles["tools_catalog"],
            "settings":{"tools":all,"policy":"approve"}
        }),
        false,
    )?;
    Ok(Value::Array(
        report["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                json!({"name":t["name"],"available":t["available"],"network":t["network"],
          "description":t["schema"]["function"]["description"],"runner":t["runner"]})
            })
            .collect(),
    ))
}

impl Service {
    pub(super) fn comparison_resources(&self) -> Reply {
        let profiles = self.store.profiles()?;
        let skills = crate::skills::suggestions(&profiles["skills"]);
        // A missing skill must not disable the other two modes.
        Ok(
            json!({"skills":skills.as_ref().ok(),"skill_error":skills.as_ref().err(),
            "tools":available_tools(&profiles)?}),
        )
    }

    pub(super) fn resolve_resources(
        &self,
        input: &Value,
        profile: &mut Value,
    ) -> Result<Resources, String> {
        let mode = input
            .get("execution")
            .map_or(Ok("model"), |m| m.as_str().ok_or("invalid_comparison"))?;
        let skills = names(input, "skill_aliases")?;
        let tools = names(input, "tool_names")?;
        match mode {
            // Omit empty fields to keep old stand snapshots and pinned A compatible.
            "model" if skills.is_empty() && tools.is_empty() => return Ok(Resources::default()),
            "skills" if !skills.is_empty() && tools.is_empty() => (),
            "agent" if !tools.is_empty() => (),
            _ => return Err("invalid_mode_selection".into()),
        }
        let profiles = self.store.profiles()?;
        let instructions = crate::skills::selected(&profiles["skills"], &skills)?;
        let mut catalog = vec![];
        if mode == "agent" {
            // Keep pinned baselines from older versions byte-compatible.
            let limit = vortallum_agent::round_limit(input)?;
            if limit != vortallum_agent::DEFAULT_ROUND_LIMIT {
                profile["round_limit"] = json!(limit);
            }
            let entries = available_tools(&profiles)?;
            for name in &tools {
                if !entries
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["name"] == *name && e["available"] == true)
                {
                    return Err(format!("tool_unavailable: {name}"));
                }
                if let Some(custom) = profiles["tools_catalog"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|t| t["name"] == *name)
                {
                    catalog.push(custom.clone());
                }
            }
        }
        profile["execution"] = json!(mode);
        profile["skill_aliases"] = json!(skills);
        profile["tool_names"] = json!(tools);
        profile["resource_hash"] = json!(digest(
            json!([instructions, catalog]).to_string().as_bytes()
        ));
        Ok(Resources {
            instructions,
            catalog: Value::Array(catalog),
        })
    }
}

impl Stand {
    pub(super) fn respond(&self, args: &Value) -> Reply {
        let queue = self.queue.lock().unwrap();
        let pending = queue
            .pending
            .as_ref()
            .filter(|p| args["comparison_id"] == p.id && args["request_id"] == p.run.id)
            .ok_or("stale_decision")?;
        let token = format!("{}:{}", field(args, "run_id")?, field(args, "call_id")?);
        if let Some(answer) = args.get("answer") {
            if !answer.is_null()
                && !answer
                    .as_str()
                    .is_some_and(|s| s.len() <= 65536 && !s.contains('\0'))
            {
                return Err("invalid_answer".into());
            }
            pending.run.answer(&token, true, answer.clone())
        } else {
            let action = field(args, "decision")?;
            if !matches!(action, "deny" | "once" | "attempt") {
                return Err("invalid_decision".into());
            }
            pending.run.answer(&token, false, json!(action))
        }
    }
}

pub(super) struct Attempt<'a> {
    pub job: &'a Value,
    pub variant: &'a str,
    pub key: &'a str,
    pub run: &'a Run,
    pub resources: Resources,
}

#[derive(Default)]
pub(super) struct Stats {
    usage: Value,
    round: u64,
    actions: Vec<Value>,
    started: Option<Instant>,
    waiting: Option<Instant>,
    wait_ms: u128,
}

impl Stats {
    fn stop_wait(&mut self) {
        if let Some(start) = self.waiting.take() {
            self.wait_ms += start.elapsed().as_millis();
        }
    }

    fn record(&mut self, kind: &str, data: &Value) {
        if kind == "tool.result" {
            if let Some(action) = self
                .actions
                .iter_mut()
                .rev()
                .find(|a| a["call_id"] == data["call_id"])
            {
                action["status"] = data["status"].clone();
            }
        } else {
            self.actions
                .push(json!({"name":data["name"],"call_id":data["call_id"],"status":"pending"}));
            if data["auto"] != true {
                self.waiting = Some(Instant::now());
            }
        }
    }

    fn summary(&self) -> Value {
        let mut usage = if self.usage.is_object() {
            self.usage.clone()
        } else {
            json!({})
        };
        if let Some(calls) = self.usage["calls"].as_array() {
            if let Some(first) = calls.first() {
                for key in [
                    "ttft_ms",
                    "load_ms",
                    "first_text_ms",
                    "reused",
                    "n_ctx",
                    "version",
                    "gpu_id",
                    "pid",
                ] {
                    usage[key] = first[key].clone();
                }
            }
            for key in [
                "peak_rss_mib",
                "peak_charged_mib",
                "peak_vram_mib",
                "peak_system_used_mib",
            ] {
                usage[key] = json!(calls.iter().filter_map(|u| u[key].as_u64()).max());
            }
        }
        let count = |status: &str| {
            self.actions
                .iter()
                .filter(|a| a["status"] == status)
                .count()
        };
        usage["round"] = json!(self.round);
        usage["tool_calls"] = json!(self.actions.len());
        usage["tool_ok"] = json!(count("ok"));
        usage["tool_errors"] = json!(count("error"));
        usage["tool_denied"] = json!(count("denied") + count("skipped"));
        usage["actions"] = json!(self.actions);
        usage["wait_ms"] =
            json!(self.wait_ms + self.waiting.map_or(0, |t| t.elapsed().as_millis()));
        usage["total_ms"] = json!(self.started.map(|s| s.elapsed().as_millis()));
        usage
    }

    pub(super) fn finish(&mut self, payload: &mut Value) {
        for a in &mut self.actions {
            if a["status"] == "pending" {
                a["status"] = json!("interrupted");
            }
        }
        payload["usage"] = self.summary();
    }

    pub(super) fn execute(
        &mut self,
        attempt: Attempt<'_>,
        send: &mut dyn FnMut(&str, Value),
        generate: &mut vortallum_agent::Generate<'_>,
    ) -> Reply {
        let Attempt {
            job,
            variant,
            key,
            run,
            resources,
        } = attempt;
        self.started = Some(Instant::now());
        let scratch = tempfile::Builder::new()
            .prefix("vortallum-stand-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|_| "invalid_workspace")?;
        for file in job["files"].as_array().ok_or("invalid_files")? {
            let name = field(file, "name")?;
            if name.starts_with('.') || name.contains(['/', '\\']) {
                return Err("invalid_agent_filename".into());
            }
            fs::File::create_new(scratch.path().join(name))
                .and_then(|mut f| f.write_all(file["text"].as_str().unwrap().as_bytes()))
                .map_err(|_| "invalid_agent_filename")?;
        }
        let store = Store::open(Path::new(":memory:"))?;
        store.create_chat(key, "stand")?;
        let messages = body(job, variant, "");
        let text = &messages["messages"].as_array().unwrap().last().unwrap()["content"];
        let profile = &job[variant];
        let request = json!({"scratch":true,"report_rounds":true,"session_id":key,"run_id":key,"text":text,"agent":true,
            "settings":{"agent":true,"policy":"approve","round_limit":vortallum_agent::round_limit(profile)?,
                "tools":profile["tool_names"],"system":profile["system"],"workspace":scratch.path()},
            "tools_catalog":resources.catalog,"skill_instructions":resources.instructions,"workspace":scratch.path()});
        let mut answer = Value::Null;
        let mut reasoning = String::new();
        let token = |id: &str| format!("{key}:{id}");
        let mut report = |event: &str, data: Value| {
            match event {
                "agent.round" => {
                    self.round = data["round"].as_u64().unwrap_or_default();
                    send("usage.updated", json!({"usage":self.summary()}));
                }
                "message.delta" => send("text", data),
                "reasoning.delta" => send("reasoning", data),
                "model.state" => send(event, json!({"state":data["state"]})),
                "usage.updated" => {
                    self.usage = data;
                    send(event, json!({"usage":self.summary()}));
                }
                "tool.decided" | "question.answered" => self.stop_wait(),
                "tool.requested" | "question.requested" | "tool.result" => {
                    self.record(event, &data);
                    if event != "tool.result" && data["auto"] != true {
                        *run.decision.lock().unwrap() = Decision {
                            pending: Some(token(data["call_id"].as_str().unwrap())),
                            question: event == "question.requested",
                            once_only: false,
                            answer: None,
                        };
                        // Never send the scratch path. Arguments and command text
                        // are needed only while the user is making a decision.
                        let mut decision = json!({});
                        for field in [
                            "call_id",
                            "name",
                            "arguments",
                            "question",
                            "options",
                            "code",
                            "runner",
                            "recipient",
                        ] {
                            if let Some(v) = data.get(field) {
                                decision[field] = v.clone();
                            }
                        }
                        send("decision", decision);
                    }
                    send("usage.updated", json!({"usage":self.summary()}));
                }
                _ => (),
            }
        };
        let mut infer = |input: Value, emit: &mut dyn FnMut(&str, Value)| {
            if !answer.is_null() {
                emit("message.delta", json!({"reset":true,"text":""}));
            }
            let mut step = generate(input, emit)?;
            answer = step["text"].take();
            reasoning.push_str(step["reasoning"].as_str().unwrap_or_default());
            Ok(json!({
                "content":answer,"finish_reason":step["finish_reason"],
                "tool_calls":step["tool_calls"],"reasoning_content":step["reasoning"]
            }))
        };
        store.run_with_approval(
            request,
            &run.cancel,
            &mut report,
            &mut |id| match run.wait(&token(id)).as_str() {
                Some("once") => Approval::Once,
                Some("attempt") => Approval::FullChat,
                _ => Approval::Deny,
            },
            Some(&mut infer),
            &mut |id| run.wait(&token(id)).as_str().map(str::to_owned),
        )?;
        Ok(json!({"text":answer,"reasoning":reasoning}))
    }
}
