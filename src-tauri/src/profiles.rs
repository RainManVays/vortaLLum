use crate::catalog;
use serde_json::{json, Value};
use std::collections::HashSet;

const CHAT: &[&str] = &["preset", "agent", "workspace", "policy"];
const GLOBAL: &[&str] = &[
    "locale",
    "theme",
    "models_root",
    "idle_seconds",
    "chat_font_size",
    "ui_font_size",
];

// Keep the reload boundary aligned with profileChanged in src/backend.ts.
// Generation options are picked up when preparing the next request.
pub fn reload_changed(applied: &Value, desired: &Value) -> bool {
    [
        "preset",
        "mode",
        "engine",
        "threads",
        "context",
        "vram_target_mib",
        "reserve_mib",
        "ram_limit_mib",
        "gpu_id",
        "gpu_layers",
        "ram_expert_mib",
        "gpu_expert_mib",
        "moe_stream",
        "models_root",
        "vision_mode",
        "projector_file",
    ]
    .iter()
    .any(|key| applied[*key] != desired[*key])
}

pub fn with_defaults(mut profiles: Value, defaults: &Value) -> Value {
    if profiles.is_object() && profiles["logging"].is_null() {
        profiles["logging"] = crate::journal::defaults();
    }
    if let Some(common) = profiles.get_mut("common").and_then(Value::as_object_mut) {
        common.entry("ram_limit_mib").or_insert(Value::Null);
        common.entry("threads_auto").or_insert(json!(false));
        if common["threads_auto"] == true {
            common.insert("threads".into(), defaults["threads"].clone());
        }
        for key in ["chat_font_size", "ui_font_size", "round_limit"] {
            common.entry(key).or_insert_with(|| defaults[key].clone());
        }
    }
    if let Some(overrides) = profiles.get_mut("overrides").and_then(Value::as_object_mut) {
        for layer in overrides
            .values_mut()
            .filter(|v| v.get("threads").is_some())
        {
            if layer.get("threads_auto").is_none() {
                layer["threads_auto"] = json!(false);
            }
            if layer["threads_auto"] == true {
                layer["threads"] = defaults["threads"].clone();
            }
        }
    }
    profiles
}

fn merge(dest: &mut Value, src: &Value) {
    if let Some(map) = src.as_object() {
        dest.as_object_mut().unwrap().extend(map.clone());
    }
}

// One-time import of the most recently used settings per preset. Never
// silently apply an old chat's private instruction to a different chat.
pub fn initial(defaults: &Value, active: &Value, chats: &Value, presets: &Value) -> Value {
    let mut common = defaults.clone();
    for key in CHAT {
        common.as_object_mut().unwrap().remove(*key);
    }
    for key in GLOBAL {
        if let Some(v) = active.get(*key) {
            common[*key] = v.clone()
        }
    }
    let mut overrides = json!({});
    let mut prompts = vec![];
    let mut seen = HashSet::new();
    for chat in chats.as_array().into_iter().flatten() {
        let old = &chat["settings"];
        let Some(id) = old["preset"].as_str() else {
            continue;
        };
        if let Some(text) = old["system"].as_str().filter(|v| !v.is_empty()) {
            if !prompts.iter().any(|p: &Value| p["text"] == text) {
                prompts.push(json!({"id":chat["id"],"name":format!("{} · {}",id,prompts.len()+1),"text":text}));
            }
        }
        if !seen.insert(id) || catalog::validate(old).is_err() {
            continue;
        }
        let mut layer = json!({});
        for (k, v) in common.as_object().unwrap() {
            if k == "system" || GLOBAL.contains(&k.as_str()) {
                continue;
            }
            if let Some(prior) = old.get(k) {
                if prior != v
                    || (k == "context"
                        && presets[id]["recommended"][k].is_number()
                        && prior != &presets[id]["recommended"][k])
                {
                    layer[k] = prior.clone();
                }
            }
        }
        if layer != json!({}) {
            overrides[id] = layer;
        }
    }
    json!({"revision":0,"common":common,"overrides":overrides,"prompts":prompts,"logging":crate::journal::defaults()})
}

pub fn effective(defaults: &Value, base: &Value, profiles: &Value, presets: &Value) -> Value {
    let mut result = defaults.clone();
    for k in CHAT {
        if let Some(v) = base.get(*k) {
            result[*k] = v.clone();
        }
    }
    let id = result["preset"].as_str().unwrap_or_default().to_owned();
    merge(&mut result, &profiles["common"]);
    merge(&mut result, &presets[&id]["recommended"]);
    merge(&mut result, &profiles["overrides"][&id]);
    let custom = &profiles["overrides"][&id];
    let layer = if custom.get("threads").is_some() {
        custom
    } else {
        &profiles["common"]
    };
    result["threads_auto"] = json!(layer["threads_auto"] == true || layer.get("threads").is_none());
    if result["threads_auto"] == true {
        result["threads"] = defaults["threads"].clone();
    }
    result
}

pub fn validate(defaults: &Value, profiles: &Value, presets: &Value) -> Result<(), String> {
    crate::toolbox::validate(profiles)?;
    crate::journal::validate(&profiles["logging"])?;
    crate::skills::validate(&profiles["skills"])?;
    let valid_key = |k: &str| defaults.get(k).is_some() && !CHAT.contains(&k);
    if !profiles["common"]
        .as_object()
        .is_some_and(|m| m.keys().all(|k| valid_key(k)))
    {
        return Err("invalid_config: common".into());
    }
    let mut common = defaults.clone();
    merge(&mut common, &profiles["common"]);
    catalog::validate(&common)?;
    let overrides = profiles["overrides"]
        .as_object()
        .ok_or("invalid_config: overrides")?;
    for (id, layer) in overrides {
        if id.is_empty()
            || id.len() > 256
            || !layer.as_object().is_some_and(|m| {
                m.keys()
                    .all(|k| valid_key(k) && !GLOBAL.contains(&k.as_str()))
            })
        {
            return Err(format!("invalid_config: overrides {id}"));
        }
    }
    let ids = overrides
        .keys()
        .chain(presets.as_object().unwrap().keys())
        .collect::<HashSet<_>>();
    for id in ids {
        let s = effective(defaults, &json!({"preset":id}), profiles, presets);
        catalog::validate(&s).map_err(|e| format!("{e} ({id})"))?;
        if presets[id]["context_train"]
            .as_u64()
            .is_some_and(|n| s["context"].as_u64().unwrap() > n)
        {
            return Err(format!("invalid_config: context ({id})"));
        }
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for prompt in profiles["prompts"]
        .as_array()
        .ok_or("invalid_config: prompts")?
    {
        let text = |key: &str, max: usize| {
            prompt[key]
                .as_str()
                .filter(|v| !v.trim().is_empty() && v.len() <= max && !v.contains('\0'))
                .ok_or("invalid_config: prompt")
        };
        text("text", 65536)?;
        if !ids.insert(text("id", 256)?) || !names.insert(text("name", 512)?.trim().to_lowercase())
        {
            return Err("invalid_config: duplicate prompt".into());
        }
    }
    Ok(())
}
