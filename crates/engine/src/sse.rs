//! OpenAI chat chunks. A call is returned only after a complete, validated stream.
use std::{collections::BTreeMap, io::BufRead, sync::atomic::AtomicBool};

use serde_json::{json, Value};

use super::{Emit, Result};

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

#[derive(Default)]
struct Chat {
    started: bool,
    text: String,
    inline: Inline,
    reasoning: String,
    calls: BTreeMap<u64, Call>,
    finish: Option<String>,
}

// Some templates put the reasoning prefix in content, including across SSE
// boundaries. Keep it out of the stored reply and the next request.
#[derive(Default)]
enum Inline {
    #[default]
    Start,
    Prefix(String),
    Thinking(String),
    Answer,
}
impl Inline {
    fn split(&mut self, text: &str) -> (String, String) {
        const OPEN: &str = "<think>";
        const CLOSE: &str = "</think>";
        let mut buf = match self {
            Self::Answer => return (text.into(), String::new()),
            Self::Start => String::new(),
            Self::Prefix(s) | Self::Thinking(s) => std::mem::take(s),
        };
        buf.push_str(text);
        if !matches!(self, Self::Thinking(_)) {
            let probe = buf.trim_start();
            if probe.len() < OPEN.len() && OPEN.starts_with(probe) {
                *self = Self::Prefix(buf);
                return Default::default();
            }
            let Some(remainder) = probe.strip_prefix(OPEN) else {
                *self = Self::Answer;
                return (buf, String::new());
            };
            buf = remainder.into();
        }
        if let Some((reason, answer)) = buf.split_once(CLOSE) {
            *self = Self::Answer;
            return (answer.to_owned(), reason.to_owned());
        }
        let count = (1..CLOSE.len())
            .rev()
            .find(|&n| buf.ends_with(&CLOSE[..n]))
            .unwrap_or(0);
        *self = Self::Thinking(buf.split_off(buf.len() - count));
        (String::new(), buf)
    }
}

fn invalid() -> String {
    "malformed_stream".into()
}

impl Chat {
    fn chunk(&mut self, value: &Value, emit: &mut Emit) -> Result<()> {
        if !value.is_object() {
            return Err(invalid());
        }
        if !value["error"].is_null() {
            return Err(super::engine_error(value, 200));
        }
        let delta = &value["choices"][0]["delta"];
        let first = !self.started
            && (delta["content"].as_str().is_some_and(|s| !s.is_empty())
                || delta["reasoning_content"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                || delta["tool_calls"]
                    .as_array()
                    .is_some_and(|c| !c.is_empty())
                || value["timings"]["predicted_n"]
                    .as_u64()
                    .is_some_and(|n| n > 0));
        self.started |= first;
        let summary = &value["bmoe"]["summary"];
        if summary["cancelled"] == true {
            return Err("cancelled".into());
        }
        if first
            || summary.is_object()
            || value["timings"].is_object()
            || value["usage"].is_object()
            || value["prompt_progress"].is_object()
        {
            emit(
                "inference.stats",
                json!({"first":first,"usage":value["usage"],"timings":value["timings"],"progress":value["prompt_progress"],"summary":summary}),
            );
        }
        let Some(choices) = value["choices"].as_array() else {
            if value["usage"].is_object()
                || value["timings"].is_object()
                || value["progress"].is_object()
                || value["prompt_progress"].is_object()
            {
                return Ok(());
            }
            return Err(invalid());
        };
        if choices.is_empty() {
            return Ok(());
        }
        let choice = &choices[0];
        if choices.len() != 1
            || !choice.is_object()
            || self.finish.is_some()
            || (!choice["index"].is_null() && choice["index"] != 0)
            || (!choice["finish_reason"].is_null() && !choice["finish_reason"].is_string())
        {
            return Err(invalid());
        }
        let full = choice["message"].is_object();
        let delta = if full {
            &choice["message"]
        } else {
            &choice["delta"]
        };
        if !delta.is_object() && choice["finish_reason"].is_null() {
            return Err(invalid());
        }
        if !delta["role"].is_null() && delta["role"] != "assistant" {
            return Err(invalid());
        }
        let reset = value["bmoe"]["reset"] == true;
        for field in ["content", "reasoning_content"] {
            if !delta[field].is_null() && !delta[field].is_string() {
                return Err(invalid());
            }
        }
        if reset {
            // BigMoe's reset replaces visible/reasoning text. The tool-call
            // protocol stays incremental by index even during a reset.
            self.inline = Inline::Start;
        }
        let (mut text, mut reasoning) = self
            .inline
            .split(delta["content"].as_str().unwrap_or_default());
        if !choice["finish_reason"].is_null() {
            match &self.inline {
                Inline::Prefix(prefix) => text.push_str(prefix),
                Inline::Thinking(suffix) => reasoning.push_str(suffix),
                _ => (),
            }
        }
        reasoning.push_str(delta["reasoning_content"].as_str().unwrap_or_default());
        for (chunk, dst, kind) in [
            (text, &mut self.text, "message.delta"),
            (reasoning, &mut self.reasoning, "reasoning.delta"),
        ] {
            if reset {
                dst.clear()
            }
            if reset || !chunk.is_empty() {
                dst.push_str(&chunk);
                emit(kind, json!({"text":chunk,"reset":reset}));
            }
        }
        if !delta["tool_calls"].is_null() {
            for (i, tool) in delta["tool_calls"]
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .enumerate()
            {
                let index = if full {
                    i as u64
                } else {
                    tool["index"].as_u64().ok_or_else(invalid)?
                };
                if index > 63
                    || (!tool["type"].is_null() && tool["type"] != "function")
                    || (!tool["id"].is_null() && !tool["id"].is_string())
                    || !tool["function"].is_object()
                    || ["name", "arguments"].iter().any(|k| {
                        !tool["function"][*k].is_null() && !tool["function"][*k].is_string()
                    })
                {
                    return Err(invalid());
                }
                let call = self.calls.entry(index).or_default();
                if let Some(id) = tool["id"].as_str().filter(|s| !s.is_empty()) {
                    if !call.id.is_empty() && call.id != id {
                        return Err(invalid());
                    }
                    call.id = id.into();
                }
                if let Some(name) = tool["function"]["name"].as_str() {
                    call.name.push_str(name);
                }
                if let Some(args) = tool["function"]["arguments"].as_str() {
                    call.args.push_str(args);
                }
            }
        }
        self.finish = choice["finish_reason"].as_str().map(str::to_owned);
        Ok(())
    }

    fn finish(self) -> Result<Value> {
        let mut msg = json!({"role":"assistant","content":self.text});
        if !self.reasoning.is_empty() {
            msg["reasoning_content"] = json!(self.reasoning)
        }
        match self.finish.as_deref() {
            Some("length") if self.calls.is_empty() => {
                msg["finish_reason"] = json!("length");
            }
            Some("stop") if self.calls.is_empty() => (),
            Some("cancelled") => return Err("cancelled".into()),
            Some("tool_calls") if !self.calls.is_empty() => {
                let mut calls = vec![];
                for (idx, call) in self.calls {
                    let args: Value = serde_json::from_str(&call.args).map_err(|_| invalid())?;
                    if !args.is_object()
                        || idx as usize != calls.len()
                        || call.id.is_empty()
                        || call.name.is_empty()
                        || calls.iter().any(|c: &Value| c["id"] == call.id)
                    {
                        return Err(invalid());
                    }
                    calls.push(json!({"id": call.id,"type":"function",
                        "function":{"name":call.name,"arguments":call.args}}));
                }
                msg["tool_calls"] = Value::Array(calls);
            }
            _ => return Err(invalid()),
        }
        Ok(msg)
    }
}

pub(super) fn decode(
    mut input: impl BufRead,
    stream: bool,
    cancel: &AtomicBool,
    emit: &mut Emit,
) -> Result<Value> {
    let mut chat = Chat::default();
    if !stream {
        let value: Value = serde_json::from_reader(input).map_err(|_| invalid())?;
        super::check(cancel)?;
        chat.chunk(&value, emit)?;
        super::check(cancel)?;
        return chat.finish();
    }
    let mut line = String::new();
    loop {
        super::check(cancel)?;
        line.clear();
        let n = input.read_line(&mut line).map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => invalid(),
            _ => e.to_string(),
        })?;
        // Never execute a call from a truncated, unterminated SSE record.
        if n == 0 || !line.ends_with('\n') {
            return Err(invalid());
        }
        super::check(cancel)?;
        if line
            .strip_prefix("event:")
            .is_some_and(|s| s.trim() == "error")
        {
            return Err("engine_error".into());
        }
        if let Some(raw) = line.strip_prefix("data:") {
            match raw.trim() {
                "[DONE]" => return chat.finish(),
                "" => (),
                s => chat.chunk(&serde_json::from_str(s).map_err(|_| invalid())?, emit)?,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    const TOOLS: &str = include_str!("../../../fixtures/tool.sse");
    static RUNNING: AtomicBool = AtomicBool::new(false);

    #[test]
    fn preserves_output_limit_for_reasoning_only_replies() {
        let data = json!({"choices":[{"message":{"role":"assistant","content":"","reasoning_content":"pending"},"finish_reason":"length"}]});
        let msg = decode(data.to_string().as_bytes(), false, &RUNNING, &mut |_, _| {}).unwrap();
        assert_eq!(msg["finish_reason"], "length");
        assert_eq!(msg["reasoning_content"], "pending");
    }

    #[test]
    fn fragmented_tools() {
        for size in 1..=TOOLS.len() {
            let buf = BufReader::with_capacity(size, TOOLS.as_bytes());
            let msg = decode(buf, true, &RUNNING, &mut |_, _| {}).unwrap();
            let call = &msg["tool_calls"][0];
            assert_eq!(call["id"], "call_1");
            assert_eq!(call["function"]["name"], "read_file");
            assert_eq!(call["function"]["arguments"], r#"{"path":"пример.txt"}"#)
        }
    }

    #[test]
    fn refuses_damaged_tools_and_errors() {
        for raw in [
            TOOLS.replace("[DONE]", ""),
            TOOLS.trim_end().to_owned(),
            TOOLS.replace("txt\\\"}", "txt\\\""),
            TOOLS.replace("finish_reason\":\"tool_calls", "finish_reason\":\"stop"),
            TOOLS.replace("[DONE]", r#"{"error":{"message":"failed"}}"#),
        ] {
            assert!(decode(raw.as_bytes(), true, &RUNNING, &mut |_, _| {}).is_err());
        }
    }

    #[test]
    fn bmoe_resets_and_keepalive() {
        let s=": ping\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\r\ndata: {\"bmoe\":{\"reset\":true},\"choices\":[{\"finish_reason\":\"stop\",\"delta\":{\"content\":\"b\"}}]}\ndata: [DONE]\n";
        let msg = decode(s.as_bytes(), true, &RUNNING, &mut |_, _| {}).unwrap();
        assert_eq!(msg["content"], "b");
    }

    #[test]
    fn reset_replaces_content_but_preserves_partial_tool_call() {
        let chunks = TOOLS.replacen(
            "\n\n",
            r#"

data: {"bmoe":{"reset":true},"choices":[{"delta":{"content":"new","reasoning_content":"reason"}}]}

"#,
            1,
        );
        let message = decode(chunks.as_bytes(), true, &RUNNING, &mut |_, _| {}).unwrap();
        assert_eq!(message["content"], "new");
        assert_eq!(message["reasoning_content"], "reason");
        assert_eq!(message["tool_calls"][0]["function"]["name"], "read_file");
    }

    #[test]
    fn stopped_and_context_full_errors_use_the_bigmoe_protocol_code() {
        for (code, expected) in [("stopped", "cancelled"), ("context_full", "context_full")] {
            let data = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"error":{"code":code,"message":"failure"}})
            );
            let err = decode(data.as_bytes(), true, &RUNNING, &mut |_, _| panic!()).unwrap_err();
            assert!(err.starts_with(expected));
        }
    }

    #[test]
    fn cancellation_discards_buffered_actions() {
        let raw =
            format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"hello\"}}}}]}}\n{TOOLS}");
        let cancel = AtomicBool::new(false);
        let err = decode(raw.as_bytes(), true, &cancel, &mut |_, _| {
            cancel.store(true, std::sync::atomic::Ordering::Release)
        })
        .unwrap_err();
        assert_eq!(err, "cancelled");
    }

    #[test]
    fn compatible_response_and_duplicate_calls() {
        let tool = json!({"id":"a","function":{"name":"read_file","arguments":"{}"}});
        for n in 1..=2 {
            let raw=json!({"choices":[{"message":{"role":"assistant","tool_calls":vec![tool.clone();n]},"finish_reason":"tool_calls"}]}).to_string();
            assert_eq!(
                decode(raw.as_bytes(), false, &RUNNING, &mut |_, _| {}).is_ok(),
                n == 1
            );
        }
    }

    #[test]
    fn malformations_do_not_return_tool_calls() {
        for raw in [
            TOOLS.replace("data: [DONE]", "event: error\ndata: [DONE]"),
            TOOLS.replace("data: [DONE]", "data: true\ndata: [DONE]"),
            TOOLS.replace("tool_calls\":[{\"index\":0", "tool_calls\":[{\"index\":1"),
            TOOLS.replace("\"id\":\"call_1\"", "\"id\":true"),
            TOOLS.replace("\"role\":\"assistant\"", "\"role\":\"user\""),
            TOOLS.replace("finish_reason\":\"tool_calls", "finish_reason\":\"length"),
        ] {
            assert!(decode(raw.as_bytes(), true, &RUNNING, &mut |_, _| {}).is_err());
        }
    }
}

#[test]
fn inline_reasoning_across_chunks() {
    let mut state = Inline::default();
    let mut answer = String::new();
    let mut reasoning = String::new();
    for piece in ["<th", "ink>один", " два</thi", "nk>4", "!"] {
        let (a, b) = state.split(piece);
        answer += &a;
        reasoning += &b;
    }
    assert_eq!(answer, "4!");
    assert_eq!(reasoning, "один два");
    assert_eq!(
        Inline::default().split("some <think>literal").0,
        "some <think>literal"
    );
}
