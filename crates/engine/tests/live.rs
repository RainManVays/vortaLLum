//! Explicit opt-in local CPU smoke test. Never discover or select larger models.
use serde_json::json;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use vortallum_engine::Engine;

#[test]
#[ignore = "requires local CPU servers, 1.5B weights and loopback"]
fn cpu_roundtrip() {
    let root = std::env::var("VORTALLUM_MODELS").expect("VORTALLUM_MODELS");
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let mut engine = Engine::new();
    for (name, server) in [
        ("native", base.join("runtime/native-cpu/llama-server")),
        (
            "bigmoe",
            Path::new(&root).join("BigMoeOnEdge/build-bmoe-cpu/bin/bmoe-server"),
        ),
    ] {
        let cancel = AtomicBool::new(false);
        let profile = json!({"engine":name,"mode":"cpu","server":server,
            "model":Path::new(&root).join("qwen2.5-1.5b-instruct-q8_0.gguf"),"models_root":root,
            "context":4096,"threads":4,"preset":"qwen2.5-1.5b-instruct-q8","max_tokens":128,
            "temperature":0.0,"thinking":false});
        engine
            .load(&profile, &cancel, &mut |_, v| eprintln!("{v}"))
            .unwrap();
        let pid = engine.status()["pid"].as_u64().unwrap();
        assert_eq!(engine.status()["state"], "ready");
        assert_eq!(engine.status()["n_ctx"], 4096);
        let body = json!({"messages":[{"role":"user","content":"2+2?"}]});
        let mut buf = String::new();
        let mut stats = json!({});
        let answer = engine
            .generate(body.clone(), &cancel, &mut |k, v| {
                if k == "message.delta" {
                    buf.push_str(v["text"].as_str().unwrap())
                } else if k == "usage.updated" {
                    stats = v;
                }
            })
            .unwrap();
        eprintln!("{answer}");
        eprintln!("{name} {stats}");
        for key in [
            "prompt_tokens",
            "prompt_n",
            "cache_n",
            "completion_tokens",
            "prompt_per_second",
            "predicted_per_second",
            "prompt_ms",
            "predicted_ms",
            "ttft_ms",
        ] {
            assert!(stats[key].is_number(), "{name}: {key}");
        }
        assert_eq!(
            stats["prompt_tokens"].as_u64().unwrap(),
            stats["cache_n"].as_u64().unwrap() + stats["prompt_n"].as_u64().unwrap()
        );
        assert_eq!(stats["budget"]["input"], stats["prompt_tokens"], "{name}");
        assert_eq!(stats["budget"]["window"], 4096);
        assert_eq!(answer["content"], buf);
        assert!(buf.contains('4'));

        // Change sampling for the same conversation, retaining its prefix.
        let mut next = profile.clone();
        let options = json!({"temperature":0.1,"top_k":20,"top_p":0.95,"min_p":0.0,
            "presence_penalty":0.1,"repeat_penalty":1.05,"seed":42,"max_tokens":64});
        next.as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        engine.load(&next, &cancel, &mut |_, _| {}).unwrap();
        assert_eq!(engine.status()["pid"], pid);
        assert_eq!(engine.status()["n_ctx"], 4096);
        let followup =
            json!({"messages":[body["messages"][0],answer,{"role":"user","content":"3+3?"}]});
        let mut samples = vec![];
        let reply = engine
            .generate(followup, &cancel, &mut |k, v| {
                if k == "usage.updated" {
                    samples.push(v)
                }
            })
            .unwrap();
        let second = samples.last().unwrap();
        eprintln!(
            "{name} followup {reply}, first {}, final {second}",
            samples[0]
        );
        assert!(samples
            .iter()
            .all(|v| v["prompt_tokens"] == second["prompt_tokens"]));
        assert!(samples
            .iter()
            .any(|v| v["processed"].is_u64() && v["ttft_ms"].is_null()));
        assert!(samples
            .iter()
            .any(|v| v["processed"].as_u64().is_some_and(|n| n > 0)
                && v["prompt_ms"].as_f64().is_some_and(|ms| ms > 0.)
                && v["total_tokens"].is_null()));
        assert!(second["cache_n"].as_u64().unwrap() > 0);
        assert_eq!(
            second["prompt_tokens"].as_u64().unwrap(),
            second["cache_n"].as_u64().unwrap() + second["prompt_n"].as_u64().unwrap()
        );
        for key in [
            "prompt_ms",
            "predicted_ms",
            "prompt_per_second",
            "predicted_per_second",
            "ttft_ms",
        ] {
            assert!(second[key].as_f64().unwrap() > 0.0, "{name}: {key}");
        }
        assert!(reply["content"].as_str().unwrap().contains('6'));
        engine.load(&profile, &cancel, &mut |_, _| {}).unwrap();
        assert_eq!(engine.status()["pid"], pid);
        let large = " word".repeat(4500);
        let too_much = json!({"messages":[{"role":"user","content":large}]});
        assert!(engine
            .generate(too_much, &cancel, &mut |_, _| {})
            .unwrap_err()
            .starts_with("context_full"));
        assert_eq!(engine.status()["pid"], pid);
        let over = json!({"messages":[{"role":"system","content":"Reply with one digit."},{"role":"user","content":large},{"role":"assistant","content":"OK"},{"role":"user","content":"2+2?"}]});
        let mut budget = json!({});
        let trimmed = engine
            .generate(over, &cancel, &mut |k, v| {
                if k == "usage.updated" {
                    budget = v["budget"].clone()
                }
            })
            .unwrap();
        assert_eq!(budget["omitted"], 1);
        assert!(trimmed["content"].as_str().unwrap().contains('4'));
        let tools = json!({"messages":[{"role":"system","content":"Use the provided tools."},
            {"role":"user","content":"Call read_file for the path example.txt now."}],
            "tools":[{"type":"function","function":{"name":"read_file","description":"Read a file.",
            "parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}]});
        let answer = engine.generate(tools, &cancel, &mut |_, _| {}).unwrap();
        eprintln!("{answer}");
        assert_eq!(answer["tool_calls"][0]["function"]["name"], "read_file");
        let err = engine
            .generate(body, &cancel, &mut |k, _| {
                if k == "message.delta" {
                    cancel.store(true, Ordering::Release)
                }
            })
            .unwrap_err();
        assert_eq!(err, "cancelled");
        assert_eq!(engine.status()["state"], "empty");
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }
}
