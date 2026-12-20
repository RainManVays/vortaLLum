use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub fn defaults(root: &Path) -> Value {
    let dir = metadata(root)["root"].as_str().unwrap_or("").to_string();
    json!({"engine":"native","preset":"qwen2.5-1.5b-instruct-q8","mode":"cpu",
    "vram_target_mib":10240,"reserve_mib":384,"ram_limit_mib":null,"threads":crate::hardware::logical_cpus(),"threads_auto":true,"gpu_id":null,
    "vision_mode":"always","projector_file":"",
    "round_limit":vortallum_agent::DEFAULT_ROUND_LIMIT,
    "tools":vortallum_agent::default_tool_names(),"top_p":null,"top_k":null,"min_p":null,
    "presence_penalty":null,"repeat_penalty":null,"seed":null,
    "chat_font_size":15,"ui_font_size":14,
    "context":8192,"max_tokens":1024,"thinking":false,"temperature":0.7,
    "system":"","agent":false,"workspace":null,"locale":"system","theme":"system","policy":"ask_each",
    "gpu_layers":null,"gpu_expert_mib":null,"ram_expert_mib":null,"moe_stream":false,"models_root":dir,"idle_seconds":900})
}

fn metadata(root: &Path) -> Value {
    fs::read(root.join("seed/catalog.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn validate(s: &Value) -> Result<(), String> {
    if s.get("vision_mode")
        .is_some_and(|v| !matches!(v.as_str(), Some("always" | "off")))
        || s.get("projector_file").is_some_and(|v| {
            v.as_str().is_none_or(|f| {
                f.len() > 4096
                    || f.chars().any(char::is_control)
                    || Path::new(f)
                        .components()
                        .any(|c| !matches!(c, std::path::Component::Normal(_)))
            })
        })
    {
        return Err("invalid_config: projector".into());
    }
    for (field, options) in [
        ("engine", &["demo", "native", "bigmoe"][..]),
        ("mode", &["cpu", "hybrid", "auto"]),
        ("locale", &["system", "ru", "en"]),
        ("theme", &["system", "light", "dark"]),
        ("policy", &["ask_each", "read", "approve", "full", "host"]),
    ] {
        if !options.iter().any(|v| s[field] == *v) {
            return Err(format!("invalid_config: {field}"));
        }
    }
    for key in ["agent", "moe_stream", "thinking"] {
        if !s[key].is_boolean() {
            return Err(format!("invalid_config: {key}"));
        }
    }
    for key in ["preset", "system", "models_root", "workspace"] {
        if key == "workspace" && s[key].is_null() {
            continue;
        }
        if !s[key]
            .as_str()
            .is_some_and(|x| x.len() <= 65536 && !x.contains('\0'))
        {
            return Err(format!("invalid_config: {key}"));
        }
    }
    let num = |key: &str, min: u64, max: u64| {
        s[key]
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("invalid_config: {key} ({min}…{max})"))
    };
    // Older per-chat snapshots lack font sizes. New effective settings always
    // have both, and supplying a non-integer or null must not erase a choice.
    for (field, max) in [("chat_font_size", 26), ("ui_font_size", 20)] {
        if s.get(field).is_some() {
            num(field, 12, max)?;
        }
    }
    let ctx = num("context", 512, 262144)?;
    num("max_tokens", 1, ctx - 1)?;
    vortallum_agent::round_limit(s)?;
    num("idle_seconds", 0, 86400)?;
    num("threads", 1, crate::hardware::logical_cpus() as u64)?;
    if s.get("threads_auto").is_some_and(|v| !v.is_boolean())
        || !s["gpu_id"].is_null()
            && !s["gpu_id"]
                .as_str()
                .is_some_and(vortallum_engine::devices::valid_id)
    {
        return Err("invalid_config: device".into());
    }
    if !s["ram_limit_mib"].is_null() {
        let limit = num("ram_limit_mib", 1, 1_048_576)?;
        if s["engine"] == "bigmoe"
            && s["ram_expert_mib"]
                .as_u64()
                .is_some_and(|cache| cache >= limit)
        {
            return Err("invalid_config: ram_expert_mib must be below ram_limit_mib".into());
        }
    }
    let vram = num("vram_target_mib", 1, 1_048_576)?;
    let reserve = num("reserve_mib", 0, vram - 1)?;
    for (key, max) in [
        ("gpu_layers", 1000),
        ("ram_expert_mib", 131072),
        ("gpu_expert_mib", vram - reserve),
    ] {
        if !s[key].is_null() {
            num(key, 0, max)?;
        }
    }
    if !s["temperature"]
        .as_f64()
        .is_some_and(|n| (0.0..=2.0).contains(&n))
    {
        return Err("invalid_config: temperature".into());
    }
    for (key, min, max, integer) in [
        ("top_p", 0., 1., false),
        ("min_p", 0., 1., false),
        ("top_k", 0., i32::MAX as f64, true),
        ("presence_penalty", -2., 2., false),
        ("repeat_penalty", 0.001, 100., false),
        ("seed", -1., u32::MAX as f64, true),
    ] {
        if !s[key].is_null()
            && (!s[key].as_f64().is_some_and(|v| (min..=max).contains(&v))
                || (integer && !s[key].is_i64()))
        {
            return Err(format!("invalid_config: {key}"));
        }
    }
    crate::toolbox::validate_names(s)
}

pub fn recommendation(preset: &Value) -> Value {
    let mut result = json!({});
    if preset["context"].is_u64() {
        result["context"] = preset["context"].clone();
    }
    match preset["reasoning"].as_str() {
        Some("on") => result["thinking"] = json!(true),
        Some("off") => result["thinking"] = json!(false),
        _ => (),
    }
    for (src, key) in [
        ("temp", "temperature"),
        ("top-p", "top_p"),
        ("min-p", "min_p"),
        ("top-k", "top_k"),
        ("presence-penalty", "presence_penalty"),
        ("repeat-penalty", "repeat_penalty"),
        ("seed", "seed"),
    ] {
        if preset["sampling"][src].is_number() {
            result[key] = preset["sampling"][src].clone();
        }
    }
    result
}

pub fn presets(root: &Path) -> Value {
    let cat = metadata(root);
    let mut map = json!({});
    for p in cat["presets"].as_array().into_iter().flatten() {
        if let Some(id) = p["id"].as_str() {
            let model = cat["models"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|m| m["id"] == p["model_id"]);
            map[id] = json!({"recommended":recommendation(p),"context_train":model.map(|m|&m["context_train"])});
        }
    }
    map
}

fn gguf(path: &Path, base: &Path) -> Option<u64> {
    let real = path.canonicalize().ok()?;
    if !real.starts_with(base) || !real.is_file() {
        return None;
    }
    let mut f = fs::File::open(real).ok()?;
    let mut header = [0u8; 8];
    f.read_exact(&mut header).ok()?;
    if &header[..4] != b"GGUF"
        || !(2..=3).contains(&u32::from_le_bytes(header[4..].try_into().ok()?))
    {
        return None;
    }
    Some(f.metadata().ok()?.len())
}

fn collect(
    dir: &Path,
    depth: u8,
    limit: &mut usize,
    out: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    if depth == 0 {
        return Ok(());
    }
    for item in fs::read_dir(dir)?.flatten() {
        if *limit == 0 {
            return Ok(());
        }
        *limit -= 1;
        let name = item.file_name();
        let name = name.to_string_lossy().to_ascii_lowercase();
        if name.starts_with('.')
            || name.contains("qwen3.8")
            || name.contains("qwen_38")
            || name.contains("qwen3_8")
        {
            continue;
        }
        let Ok(kind) = item.file_type() else { continue };
        if kind.is_dir() {
            if !matches!(
                name.as_str(),
                "node_modules" | "target" | "bigmoeonedge" | "whisper_models"
            ) && !name.starts_with("llama_cpp_")
                && !name.starts_with("cuda-")
            {
                // Skip unreadable subfolders, but report failure to open the chosen root.
                let _ = collect(&item.path(), depth - 1, limit, out);
            }
        } else if kind.is_file()
            && name.ends_with(".gguf")
            && !["adapter", "ggml-vocab", "lora", "mtp-"]
                .iter()
                .any(|x| name.contains(x))
        {
            out.push(item.path());
        }
    }
    Ok(())
}

pub(crate) fn parts(p: &Path) -> Option<Vec<PathBuf>> {
    let stem = p.file_stem()?.to_str()?;
    if let Some((head, count)) = stem.rsplit_once("-of-") {
        if let Some((name, index)) = head.rsplit_once('-') {
            if count.len() == 5 && index.len() == 5 {
                let n = count.parse::<usize>().ok()?;
                if index != "00001" || !(1..=512).contains(&n) {
                    return None;
                }
                return Some(
                    (1..=n)
                        .map(|i| p.with_file_name(format!("{name}-{i:05}-of-{count}.gguf")))
                        .collect(),
                );
            }
        }
    }
    Some(vec![p.into()])
}

pub fn scan(root: &Path, dir: &str) -> Result<Vec<Value>, String> {
    if dir.is_empty() {
        return Ok(vec![]);
    }
    let base = fs::canonicalize(dir).map_err(|e| format!("models_root: {e}"))?;
    if !base.is_dir() || base.parent().is_none() {
        return Err("invalid_config: models_root".into());
    }
    let cat = metadata(root);
    let mut known = HashSet::new();
    let mut rows = BTreeMap::new();
    for model in cat["models"].as_array().into_iter().flatten() {
        let mut files = vec![];
        for part in model["parts"].as_array().into_iter().flatten() {
            let rel = part["path"].as_str().ok_or("invalid catalog")?;
            let path = base.join(rel);
            known.insert(path.clone());
            files.push((path, part["bytes"].as_u64()));
        }
        if files.is_empty() || (!files.iter().any(|(p, _)| p.exists()) && cat["root"] != dir) {
            continue;
        }
        for preset in cat["presets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["model_id"] == model["id"])
        {
            let id = preset["id"].as_str().ok_or("invalid preset")?;
            let mut row = row(&base, id, &files);
            row["architecture"] = model["architecture"].clone();
            row["experts"] = model["experts"].clone();
            row["recommended"] = recommendation(preset);
            row["context_train"] = model["context_train"].clone();
            row["context"] = preset["context"].clone();
            // The original catalog predates separate projector discovery.
            // These source models also publish vision weights.
            row["vision_capable"] = json!(
                model["projector"].is_object()
                    || matches!(
                        model["id"].as_str(),
                        Some(
                            "qwen4-35b-a3b-q6"
                                | "qwen3.6-27b-q4"
                                | "qwen3.5-2b-q8"
                                | "qwen3.5-0.8b-q8"
                                | "ministral-3-14b-instruct-q8"
                        )
                    )
            );
            row["bundled_projector"] = model["projector"].clone();
            rows.insert(id.to_owned(), row);
        }
    }
    let mut extra = vec![];
    collect(&base, 6, &mut 20000, &mut extra).map_err(|e| format!("models_root: {e}"))?;
    let mut projectors = Vec::new();
    for p in extra {
        let lower = p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();
        if lower.contains("mmproj") || lower.contains("projector") {
            projectors.push(p);
            continue;
        }
        if known.contains(&p) {
            continue;
        }
        let Some(list) = parts(&p) else { continue };
        let files = list.into_iter().map(|p| (p, None)).collect::<Vec<_>>();
        let name = p.strip_prefix(&base).unwrap().to_string_lossy().to_string();
        use sha2::Digest;
        let hash = format!("{:x}", sha2::Sha256::digest(name.as_bytes()));
        let id = format!("local-{}", &hash[..24]);
        let mut entry = row(&base, &id, &files);
        entry["name"] = json!(p.file_stem().unwrap().to_string_lossy());
        rows.insert(id, entry);
    }
    let mut rows: Vec<_> = rows.into_values().collect();
    crate::vision::discover(&base, &mut rows, &projectors);
    Ok(rows)
}

fn row(base: &Path, id: &str, files: &[(PathBuf, Option<u64>)]) -> Value {
    let mut problems = Vec::new();
    let mut bytes = 0u64;
    for (p, size) in files {
        let n = gguf(p, base);
        if n.is_none() || size.is_some() && *size != n {
            problems.push(format!("missing_part / invalid GGUF: {}", p.display()));
        }
        bytes = bytes.saturating_add(n.unwrap_or_default());
    }
    json!({"id":id,"name":id,"architecture":"GGUF","bytes":bytes,"parts":files.len(),"available":problems.is_empty(),"problem":problems.first(),"problems":problems,"path":files[0].0,"experts":null,"projector":false,"context":8192,"context_train":null,"recommended":{}})
}

pub fn profile(root: &Path, s: &Value, custom: Option<PathBuf>) -> Result<Value, String> {
    validate(s)?;
    let entry = scan(root, s["models_root"].as_str().unwrap())?
        .into_iter()
        .find(|r| r["id"] == s["preset"])
        .ok_or("missing_part: preset")?;
    if let Some(problem) = entry["problem"].as_str() {
        return Err(problem.to_owned());
    }
    if entry["context_train"]
        .as_u64()
        .is_some_and(|limit| s["context"].as_u64().unwrap() > limit)
    {
        return Err("invalid_config: context exceeds context_train".into());
    }
    let mode = s["mode"].as_str().unwrap();
    let native = s["engine"] == "native";
    let server = if let Some(path) = custom {
        path
    } else if native {
        let runtime = match mode {
            "cpu" => "native-cpu",
            "hybrid" => "native-budget",
            _ => "native-cuda",
        };
        root.join("runtime").join(runtime).join("llama-server")
    } else {
        let install: Value = serde_json::from_slice(
            &fs::read(root.join("seed/installed.json"))
                .map_err(|_| "runtime_missing: seed/installed.json")?,
        )
        .map_err(|_| "invalid_config: installed.json")?;
        let key = if mode == "cpu" { "cpu" } else { "cuda" };
        Path::new(install["root"].as_str().ok_or("runtime_missing")?)
            .join(install["servers"][key].as_str().ok_or("runtime_missing")?)
    };
    if !server.is_file() {
        return Err(format!("runtime_missing: {}", server.display()));
    }
    let mut result = json!({"model":entry["path"],"server":server,"template":null});
    if let Some(choice) = crate::vision::chosen(&entry, s) {
        let dir = Path::new(s["models_root"].as_str().unwrap())
            .canonicalize()
            .map_err(|_| "models_root")?;
        let file = dir.join(choice["file"].as_str().unwrap());
        if file.canonicalize().ok().as_ref() != Some(&file) {
            return Err("invalid_projector".into());
        }
        result["mmproj"] = json!(file);
    }
    for k in [
        "engine",
        "preset",
        "mode",
        "models_root",
        "context",
        "threads",
        "vram_target_mib",
        "reserve_mib",
        "ram_limit_mib",
        "top_p",
        "min_p",
        "top_k",
        "presence_penalty",
        "repeat_penalty",
        "seed",
        "temperature",
        "max_tokens",
        "thinking",
        "moe_stream",
        "gpu_id",
        "gpu_layers",
        "ram_expert_mib",
        "gpu_expert_mib",
    ] {
        result[k] = s[k].clone();
    }
    if native && s["preset"] == "qwen3.5-14b-a3b-reap-q4" {
        let template = root.join("seed/templates/Qwen3.5-4B.jinja");
        if !template.is_file() {
            return Err("missing_part: Jinja".into());
        }
        result["template"] = json!(template);
    }
    Ok(result)
}
