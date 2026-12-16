//! One inference request. Usage and timings can arrive in either order. Timings
//! describe the whole request so far, including when emitted on every token.
use super::Emit;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub struct Tokens {
    native: bool,
    start: Instant,
    last: Option<Instant>,
    data: Value,
}
impl Tokens {
    pub fn new(native: bool) -> Self {
        Self {
            native,
            start: Instant::now(),
            last: None,
            data: json!({}),
        }
    }

    pub fn budget(&mut self, plan: Value, emit: &mut Emit) {
        self.data["prompt_tokens"] = plan["input"].clone();
        self.data["budget"] = plan;
        self.publish(emit);
    }

    pub fn update(&mut self, data: Value, emit: &mut Emit) {
        let v = &mut self.data;
        if data["first"] == true {
            v["ttft_ms"] = json!(self.start.elapsed().as_secs_f64() * 1000.);
        }
        let p = &data["progress"];
        if let (Some(total), Some(cached), Some(done)) = (
            p["total"].as_u64(),
            p["cache"].as_u64(),
            p["processed"].as_u64(),
        ) {
            // llama.cpp includes the cached prefix in processed, BigMoeOnEdge excludes it.
            let fresh = if self.native {
                done.saturating_sub(cached)
            } else {
                done
            };
            v["prompt_tokens"] = json!(total);
            v["cache_n"] = json!(cached);
            let fresh = fresh.min(total.saturating_sub(cached));
            v["processed"] = json!(fresh);
            // BigMoeOnEdge sends elapsed prefill time with each progress event,
            // but no timings object until it has finished its answer.
            if !self.native {
                if let Some(ms) = p["time_ms"].as_f64().filter(|ms| *ms > 0. && fresh > 0) {
                    v["prompt_ms"] = json!(ms);
                    v["prompt_per_token_ms"] = json!(ms / fresh as f64);
                    v["prompt_per_second"] = json!(fresh as f64 * 1000. / ms);
                }
            }
        }
        // Expert-cache counters describe disk/device traffic. Keep these
        // separate from the prompt token cache and ignore sentinel negatives.
        if !self.native && data["summary"].is_object() {
            for field in [
                "prefill_read_mib",
                "read_mib",
                "cache_hit_pct",
                "cache_resident_mib",
                "cache_budget_mib",
                "cache_evictions",
                "cache_rereads",
                "flash_wait_s_tok",
            ] {
                let metric = &data["summary"][field];
                if metric
                    .as_f64()
                    .is_some_and(|n| n >= 0.0 && (field != "cache_hit_pct" || n <= 100.0))
                {
                    v["bmoe"][field] = metric.clone();
                }
            }
        }
        let t = &data["timings"];
        for key in [
            "cache_n",
            "prompt_n",
            "predicted_n",
            "prompt_ms",
            "predicted_ms",
            "prompt_per_second",
            "predicted_per_second",
            "prompt_per_token_ms",
            "predicted_per_token_ms",
        ] {
            if t[key].as_f64().is_some_and(|x| x >= 0.0) {
                v[key] = t[key].clone();
            }
        }
        if let (Some(fresh), Some(cache)) = (t["prompt_n"].as_u64(), t["cache_n"].as_u64()) {
            // Native partial timing counts start at zero even when the full
            // prompt length is already known. Keep that length during prefill.
            if !p["total"].is_u64() && (v["prompt_tokens"].is_null() || v["ttft_ms"].is_number()) {
                v["prompt_tokens"] = json!(fresh.saturating_add(cache));
            }
        }
        if t["predicted_n"].is_u64() {
            v["completion_tokens"] = t["predicted_n"].clone();
        }
        let u = &data["usage"];
        for key in ["prompt_tokens", "completion_tokens", "total_tokens"] {
            if u[key].is_u64() {
                v[key] = u[key].clone();
            }
        }
        if v["cache_n"].is_null() && u["prompt_tokens_details"]["cached_tokens"].is_u64() {
            v["cache_n"] = u["prompt_tokens_details"]["cached_tokens"].clone();
        }
        if v["prompt_n"].is_null() && u["prompt_tokens"].is_u64() {
            if let Some(cache) = v["cache_n"].as_u64() {
                v["prompt_n"] = json!(u["prompt_tokens"].as_u64().unwrap().saturating_sub(cache));
            }
        }
        if self
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
            || u.is_object()
            || data["first"] == true
        {
            self.publish(emit);
        }
    }

    pub fn publish(&mut self, emit: &mut Emit) {
        if self.data.as_object().is_some_and(|v| !v.is_empty()) {
            self.last = Some(Instant::now());
            emit("usage.updated", self.data.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expert_counters_are_distinct_from_cached_prompt_tokens() {
        let mut tokens = Tokens::new(false);
        let mut value = Value::Null;
        tokens.update(json!({"timings":{"cache_n":45},"summary":{"cache_hit_pct":0,"read_mib":17.5,"prefill_read_mib":-1,"text":"private"}}),
            &mut |_,v|value=v);
        assert_eq!(value["cache_n"], 45);
        assert_eq!(value["bmoe"], json!({"cache_hit_pct":0,"read_mib":17.5}));
    }
    #[test]
    fn cached_prefix_progress_and_final_counts() {
        for native in [true, false] {
            let mut tokens = Tokens::new(native);
            let mut seen = Value::Null;
            tokens.update(
                json!({"progress":{"total":100,"cache":60,"processed":if native{75}else{15}}}),
                &mut |_, v| seen = v,
            );
            assert_eq!(seen["processed"], 15);
            tokens.update(json!({"timings":{"cache_n":60,"prompt_n":40,"prompt_ms":20,"prompt_per_second":2000.0,"predicted_n":8,"predicted_per_second":70.0}}),&mut |_,_|{});
            tokens.update(
                json!({"usage":{"prompt_tokens":100,"completion_tokens":8,"total_tokens":108}}),
                &mut |_, v| seen = v,
            );
            assert_eq!(seen["prompt_tokens"], 100);
            assert_eq!(seen["prompt_n"], 40);
            assert_eq!(seen["predicted_per_second"], 70.0);
            assert_eq!(seen["prompt_per_second"], 2000.0);
        }
    }

    #[test]
    fn native_partial_counts_do_not_shrink_prompt() {
        let mut tokens = Tokens::new(true);
        tokens.update(
            json!({"progress":{"total":54,"cache":40,"processed":40},
            "timings":{"cache_n":40,"prompt_n":0,"predicted_n":0}}),
            &mut |_, v| {
                assert_eq!(v["prompt_tokens"], 54);
                assert_eq!(v["processed"], 0);
            },
        );
        tokens.update(
            json!({"timings":{"cache_n":40,"prompt_n":6,"predicted_n":0}}),
            &mut |_, _| {},
        );
        assert_eq!(tokens.data["prompt_tokens"], 54);
    }

    #[test]
    fn bigmoe_reports_prefill_speed_until_authoritative_timings() {
        let mut tokens = Tokens::new(false);
        tokens.update(
            json!({"progress":{"total":54,"cache":40,"processed":10,"time_ms":100.0}}),
            &mut |_, v| {
                assert_eq!(v["processed"], 10);
                assert_eq!(v["prompt_ms"], 100.0);
                assert_eq!(v["prompt_per_token_ms"], 10.0);
                assert_eq!(v["prompt_per_second"], 100.0);
                assert!(v["completion_tokens"].is_null());
            },
        );
        tokens.update(
            json!({"timings":{"cache_n":40,"prompt_n":14,"prompt_ms":200.0,
            "prompt_per_token_ms":200.0/14.0,"prompt_per_second":70.0}}),
            &mut |_, _| {},
        );
        assert_eq!(tokens.data["prompt_n"], 14);
        assert_eq!(tokens.data["prompt_per_second"], 70.0);
    }
}
