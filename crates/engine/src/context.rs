//! Fit whole completed turns to the actual model window. Only the outgoing
//! request changes. The transcript and any tool results stay in SQLite.
use super::{check, http::Api, Result};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

fn count(api: &Api, body: &Value, cancel: &AtomicBool) -> Result<usize> {
    check(cancel)?;
    let template = api.json("POST /apply-template", body.clone(), cancel)?;
    let prompt = template["prompt"].as_str().ok_or("malformed_template")?;
    check(cancel)?;
    let result = api.json(
        "POST /tokenize",
        json!({"content":prompt,"add_special":true,"parse_special":true}),
        cancel,
    )?;
    result["tokens"]
        .as_array()
        .map(Vec::len)
        .ok_or_else(|| "malformed_token_count".into())
}

pub(super) fn budget(
    api: &Api,
    body: &mut Value,
    window: usize,
    reserve: usize,
    cancel: &AtomicBool,
) -> Result<Value> {
    fit(body, window, reserve, |candidate| {
        count(api, candidate, cancel)
    })
}

fn fit(
    body: &mut Value,
    window: usize,
    reserve: usize,
    mut measure: impl FnMut(&Value) -> Result<usize>,
) -> Result<Value> {
    let messages = body["messages"].take();
    let all = messages.as_array().ok_or("invalid_messages")?;
    let turns = all
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (m["role"] == "user").then_some(i))
        .collect::<Vec<_>>();
    let prefix = *turns.first().ok_or("invalid_messages")?;
    let limit = window.saturating_sub(reserve);
    // Keep the most recent user request with all assistant/tool pairs generated
    // since it. Search for the longest suffix that leaves room for the reply.
    let mut lo = 0;
    let mut hi = turns.len() - 1;
    let mut best = None;
    let mut index = 0;
    loop {
        let start = turns[index];
        body["messages"] =
            Value::Array(all[..prefix].iter().chain(&all[start..]).cloned().collect());
        let n = measure(body)?;
        if n <= limit {
            best = Some((index, n));
            if index == lo {
                break;
            }
            hi = index - 1;
        } else {
            if index == turns.len() - 1 {
                return Err(format!("context_full: {n} + {reserve} > {window}"));
            }
            lo = index + 1;
        }
        if lo > hi {
            break;
        }
        index = lo + (hi - lo) / 2;
    }
    let (dropped, n) = best.ok_or("context_full")?;
    if index != dropped {
        body["messages"] = Value::Array(
            all[..prefix]
                .iter()
                .chain(&all[turns[dropped]..])
                .cloned()
                .collect(),
        );
    }
    Ok(json!({"window":window,"reserve":reserve,"input":n,"omitted":dropped,"remaining":limit-n}))
}

#[cfg(test)]
mod tests {
    use super::*;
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
