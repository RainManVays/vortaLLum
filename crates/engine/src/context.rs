//! Fit whole completed turns to the actual model window. Only the outgoing
//! request changes. The transcript and any tool results stay in SQLite.
use super::{check, http::Api, Result};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

pub(super) const IMAGE_BUDGET: usize = 1024;

pub(super) fn images(body: &Value) -> usize {
    body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["content"].as_array().into_iter().flatten())
        .filter(|part| part["type"] == "image_url")
        .count()
}

fn count(api: &Api, native: bool, body: &Value, cancel: &AtomicBool) -> Result<usize> {
    check(cancel)?;
    let pictures = images(body);
    if native && pictures > 0 {
        let data = api
            .request(
                "POST /v1/chat/completions/input_tokens",
                body,
                cancel,
                120,
                true,
            )?
            .json()?;
        return data["input_tokens"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|n| n as usize)
            .ok_or("malformed_token_count".into());
    }
    // BigMoe's tokenizer counts text only. Reserve the configured upper bound per image.
    let mut template = api.json("POST /apply-template", body, cancel)?;
    if !template["prompt"].is_string() {
        return Err("malformed_template".into());
    }
    check(cancel)?;
    let mut input = json!({"add_special":true,"parse_special":true});
    input["content"] = template["prompt"].take();
    let result = api.json("POST /tokenize", input, cancel)?;
    result["tokens"]
        .as_array()
        .filter(|tokens| !tokens.is_empty() && tokens.iter().all(Value::is_i64))
        .map(|tokens| tokens.len() + pictures * IMAGE_BUDGET)
        .ok_or_else(|| "malformed_token_count".into())
}

pub(super) fn budget(
    api: &Api,
    native: bool,
    body: &mut Value,
    window: usize,
    reserve: usize,
    cancel: &AtomicBool,
) -> Result<Value> {
    let mut plan = fit(body, window, reserve, |candidate| {
        count(api, native, candidate, cancel)
    })?;
    if !native && images(body) > 0 {
        plan["estimated"] = json!(true);
    }
    Ok(plan)
}

fn fit(
    body: &mut Value,
    window: usize,
    reserve: usize,
    mut measure: impl FnMut(&Value) -> Result<usize>,
) -> Result<Value> {
    if reserve >= window {
        return Err("context_full: no room for input".into());
    }
    let all = body["messages"].as_array().ok_or("invalid_messages")?;
    let turns = all
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (m["role"] == "user").then_some(i))
        .collect::<Vec<_>>();
    let prefix = *turns.first().ok_or("invalid_messages")?;
    let limit = window - reserve;
    // Move whole Value entries while adjusting the boundary. This also keeps
    // large attachments and tool output single-owned throughout the search.
    let mut removed = Vec::new();
    let mut select = |body: &mut Value, index: usize| {
        let messages = body["messages"].as_array_mut().unwrap();
        let wanted = turns[index] - prefix;
        if wanted > removed.len() {
            removed.extend(messages.drain(prefix..prefix + (wanted - removed.len())));
        } else if wanted < removed.len() {
            messages.splice(prefix..prefix, removed.drain(wanted..));
        }
    };
    // Keep the most recent user request with all assistant/tool pairs generated
    // since it. Search for the longest suffix that leaves room for the reply.
    let mut lo = 0;
    let mut hi = turns.len() - 1;
    let mut best = None;
    let mut index = 0;
    loop {
        select(body, index);
        let n = match measure(body) {
            Ok(n) => Some(n),
            Err(e) if e.starts_with("context_full") || e == "response_too_large" => None,
            Err(e) => return Err(e),
        };
        if let Some(n) = n.filter(|n| *n <= limit) {
            best = Some((index, n));
            if index == lo {
                break;
            }
            hi = index - 1;
        } else {
            if index == turns.len() - 1 {
                return Err(n.map_or_else(
                    || "context_full".into(),
                    |n| format!("context_full: {n} + {reserve} > {window}"),
                ));
            }
            lo = index + 1;
        }
        if lo > hi {
            break;
        }
        index = lo + (hi - lo) / 2;
    }
    let (dropped, n) = best.ok_or("context_full")?;
    select(body, dropped);
    Ok(json!({"window":window,"reserve":reserve,"input":n,"omitted":dropped,"remaining":limit-n}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn large_histories_restore_the_longest_suffix_without_copying_tool_output() {
        let mut messages = vec![json!({"role":"system"}), json!({"role":"system"})];
        for i in 0..21 {
            messages.extend([
                json!({"role":"user","i":i}),
                json!({"role":"assistant"}),
                json!({"role":"tool","content":"Z".repeat(8192)}),
            ]);
        }
        let source = json!({"messages":messages});
        for keep in 1..=21 {
            let mut body = source.clone();
            let last = body["messages"][64]["content"].as_str().unwrap().as_ptr();
            let plan = fit(&mut body, 2 + keep * 3 + 100, 100, |b| {
                let len = b["messages"].as_array().unwrap().len();
                if len > 2 + keep * 3 {
                    Err("context_full: tokenization".into())
                } else {
                    Ok(len)
                }
            })
            .unwrap();
            assert_eq!(plan["omitted"], 21 - keep);
            assert_eq!(body["messages"][2]["i"], 21 - keep);
            assert_eq!(
                body["messages"][1 + 3 * keep]["content"]
                    .as_str()
                    .unwrap()
                    .as_ptr(),
                last
            );
        }
        assert!(fit(&mut source.clone(), 100, 100, |_| panic!()).is_err());
        assert_eq!(
            fit(&mut source.clone(), 101, 100, |_| Err("cancelled".into())).unwrap_err(),
            "cancelled"
        );
    }
    #[test]
    fn keeps_only_complete_turns() {
        let all = json!({"tools":[{"name":"test"}],"messages":[
            {"role":"system"},{"role":"user"},{"role":"assistant"},
            {"role":"user"},{"role":"assistant","tool_calls":[{}]},{"role":"tool"},{"role":"assistant"},
            {"role":"user"},{"role":"assistant","tool_calls":[{}]},{"role":"tool"}
        ]});
        for (window, removed) in [(12, 0), (11, 1), (10, 1), (9, 2), (6, 2)] {
            let mut body = all.clone();
            let plan = fit(&mut body, window, 2, |b| {
                Ok(b["messages"].as_array().unwrap().len())
            })
            .unwrap();
            assert_eq!(plan["omitted"], removed);
            let msgs = body["messages"].as_array().unwrap();
            assert_eq!(msgs[0]["role"], "system");
            assert_eq!(msgs[1]["role"], "user");
            assert_eq!(msgs.last().unwrap()["role"], "tool");
            assert_eq!(msgs.len(), [10, 8, 4][removed]);
            assert_eq!(body["tools"], all["tools"]);
        }
        assert!(fit(&mut all.clone(), 5, 2, |b| Ok(b["messages"]
            .as_array()
            .unwrap()
            .len()))
        .unwrap_err()
        .starts_with("context_full"));
    }
}
