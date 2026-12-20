//! One isolated attempt using the same server lifecycle and tokenizer as chat.
use super::{check, load_changes, metrics::RamMonitor, Emit, Engine, Result};
use serde_json::{json, Value};
use std::{sync::atomic::AtomicBool, time::Instant};

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

// Keep the entire prompt or return context_full. Giving the fitter a chat
// history would allow it to trim the input differently for each model.
fn validate_input(body: &Value) -> Result<()> {
    let messages = body["messages"].as_array().ok_or("invalid_messages")?;
    let valid_roles = match messages.as_slice() {
        [user] => user["role"] == "user",
        [system, user] => system["role"] == "system" && user["role"] == "user",
        _ => false,
    };
    if body.as_object().is_none_or(|obj| obj.len() != 1)
        || !valid_roles
        || messages
            .iter()
            .any(|m| !m["content"].is_string() || m.as_object().is_none_or(|obj| obj.len() != 2))
    {
        return Err("invalid_messages".into());
    }
    Ok(())
}

impl Engine {
    /// Execute exactly one attempt without a chat trace or follow-up calls.
    /// Input is a single user message with an optional system instruction.
    /// Durations are client wall times in ms. Load includes readiness checks
    /// on reuse. Both latencies start as soon as the HTTP body is sent.
    pub fn compare(
        &mut self,
        profile: &Value,
        body: Value,
        cancel: &AtomicBool,
        emit: &mut Emit,
    ) -> Result<Value> {
        check(cancel)?;
        validate_input(&body)?;
        self.compare_step(profile, body, cancel, emit)
    }

    /// One model call in a stand agent's tool loop. Only the agent constructs
    /// the history and schemas. Never pass an IPC body directly to this method.
    pub fn compare_step(
        &mut self,
        profile: &Value,
        body: Value,
        cancel: &AtomicBool,
        emit: &mut Emit,
    ) -> Result<Value> {
        check(cancel)?;
        let started = Instant::now();
        let before = self.generation;
        let reload = match &self.session {
            None => json!(["empty"]),
            Some(session) => {
                session.metrics.start_interval();
                if session.server.running() {
                    json!(load_changes(&session.profile, profile))
                } else {
                    json!(["server_exited"])
                }
            }
        };
        let mut monitor = None;
        let mut status = Value::Null;
        let mut report = |kind: &str, mut data: Value| {
            if matches!(kind, "model.state" | "metrics.sample") {
                if let Some(fields) = data.as_object_mut() {
                    // Session peaks can include data from outside the stand.
                    fields.remove("peak_vram_mib");
                    fields.remove("model");
                    fields.remove("port");
                }
                if let Some(pid) = data["pid"].as_u64() {
                    monitor
                        .get_or_insert_with(|| {
                            RamMonitor::start(pid as u32, profile["ram_limit_mib"].as_u64())
                        })
                        .record(&data);
                    status = data.clone();
                }
            }
            emit(kind, data);
        };
        self.load(profile, cancel, &mut report)?;
        let load = elapsed_ms(started);
        let mut usage = json!({});
        let mut request = None;
        let mut first_token = None;
        let mut first_text = None;
        let mut answer = self.generate_inner(
            body,
            cancel,
            &mut |kind, mut data| {
                match kind {
                    "request.sent" => request = Some(Instant::now()),
                    "usage.updated" => {
                        if first_token.is_none() && data["ttft_ms"].is_number() {
                            first_token = request.map(elapsed_ms);
                        }
                        if let Some(ttft) = first_token {
                            data["ttft_ms"] = json!(ttft);
                        }
                        usage = data.clone();
                    }
                    "message.delta" | "reasoning.delta" if first_text.is_none() => {
                        if let Some(text) = data["text"].as_str().filter(|s| !s.is_empty()) {
                            let elapsed = request.map(elapsed_ms);
                            first_token = first_token.or(elapsed);
                            if kind == "message.delta" && !text.trim().is_empty() {
                                first_text = elapsed;
                            }
                        }
                    }
                    _ => (),
                }
                report(kind, data);
            },
            false,
        )?;
        let session = self.session.as_ref().ok_or("not_ready")?;
        usage["total_ms"] = json!(elapsed_ms(started));
        usage["load_ms"] = json!(load);
        usage["first_text_ms"] = json!(first_text);
        usage["reused"] = json!(self.generation == before);
        usage["reload_reasons"] = reload;
        usage["peak_vram_mib"] = json!(session.metrics.interval_peak());
        for key in ["pid", "gpu_id", "n_ctx", "version", "streaming"] {
            usage[key] = status[key].clone();
        }
        if let Some(monitor) = monitor {
            monitor.publish(&mut usage);
        }
        let mut result = json!({
            "text": answer["content"].take(),
            "reasoning": answer["reasoning_content"].as_str().unwrap_or_default(),
            "finish_reason": answer["finish_reason"].as_str().unwrap_or("stop"),
        });
        if answer["tool_calls"].is_array() {
            result["tool_calls"] = answer["tool_calls"].take();
            result["finish_reason"] = json!("tool_calls");
        }
        check(cancel)?;
        emit("usage.updated", usage.clone());
        result["usage"] = usage;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_chat_state_before_loading_a_server() {
        let user = json!({"role":"user","content":"test"});
        validate_input(&json!({"messages":[{"role":"system","content":"instruction"},user]}))
            .unwrap();
        for body in [
            json!({"messages":[user,user]}),
            json!({"messages":[{"role":"assistant","content":"secret"},user]}),
            json!({"messages":[{"role":"user","content":"test","tool_calls":[]}]}),
            json!({"messages":[user],"tools":[{}]}),
            json!({"messages":[user],"chat_id":"secret"}),
        ] {
            let error = Engine::new()
                .compare(
                    &Value::Null,
                    body,
                    &AtomicBool::new(false),
                    &mut |_, _| panic!(),
                )
                .unwrap_err();
            assert_eq!(error, "invalid_messages");
        }
    }

    #[test]
    fn load_differences_do_not_expose_values() {
        let profile = json!({"model":"private path","context":1024,"top_k":20});
        let changed =
            json!({"model":"different path","context":2048,"ram_limit_mib":1024,"top_k":30});
        assert_eq!(
            load_changes(&profile, &changed),
            ["context", "model", "ram_limit_mib"]
        );
    }
}
