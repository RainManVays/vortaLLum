//! Read only the metadata prefix. A tokenizer or a malformed array must not
//! turn catalog scanning into a full model read or an unbounded allocation.
use serde_json::{json, Value};
use std::io::{BufReader, Read};
use std::path::Path;

#[derive(Default)]
struct Header {
    name: String,
    kind: String,
    family: String,
    vision: bool,
    width: u64,
    projection: u64,
}
fn number(r: &mut impl Read, n: usize) -> Option<u64> {
    let mut buf = [0; 8];
    r.read_exact(&mut buf[..n]).ok()?;
    Some(u64::from_le_bytes(buf))
}
fn string(r: &mut impl Read) -> Option<String> {
    let n = number(r, 8)?;
    if n > 4096 {
        return None;
    }
    let mut bytes = vec![0; n as usize];
    r.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}
fn width(t: u64) -> Option<usize> {
    match t {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}
fn header(path: &Path) -> Option<Header> {
    let mut r = BufReader::new(std::fs::File::open(path).ok()?.take(256 * 1024));
    let mut h = Header::default();
    if number(&mut r, 4)? != u32::from_le_bytes(*b"GGUF") as u64
        || !matches!(number(&mut r, 4)?, 2 | 3)
    {
        return None;
    }
    let tensors = number(&mut r, 8)?; // Split models may have a metadata-only first file.
    let count = number(&mut r, 8)?;
    for _ in 0..count.min(1024) {
        let key = string(&mut r)?;
        if key.starts_with("tokenizer.") {
            break;
        }
        let t = number(&mut r, 4)?;
        if t == 8 {
            let Some(v) = string(&mut r) else { break };
            match key.as_str() {
                "general.name" => h.name = v,
                "general.type" => h.kind = v,
                "clip.projector_type" => h.family = v,
                _ => (),
            }
        } else if t == 9 {
            let item = number(&mut r, 4)?;
            let n = number(&mut r, 8)?;
            if n > 1024 {
                break;
            }
            for _ in 0..n {
                if item == 8 {
                    string(&mut r)?;
                } else {
                    number(&mut r, width(item)?)?;
                }
            }
        } else {
            let v = number(&mut r, width(t)?)?;
            match key.as_str() {
                "clip.has_vision_encoder" if t == 7 => h.vision = v == 1,
                "clip.vision.projection_dim" => h.projection = v,
                _ if key.ends_with(".embedding_length") => h.width = v,
                _ => (),
            }
        }
    }
    if tensors == 0 && h.kind == "mmproj" {
        return None;
    }
    Some(h)
}

pub(crate) fn discover(base: &Path, rows: &mut [Value], paths: &[std::path::PathBuf]) {
    let mut choices = Vec::new();
    for path in paths {
        let Some(h) = header(path) else { continue };
        if !h.vision || h.kind != "mmproj" {
            continue;
        }
        let Ok(meta) = path.metadata() else { continue };
        let Ok(rel) = path.strip_prefix(base) else {
            continue;
        };
        let Some(rel) = rel.to_str() else { continue };
        choices.push((path, h, json!({"file":rel,"bytes":meta.len()})));
    }
    for row in rows {
        let mut options = vec![];
        let known = row["bundled_projector"].take();
        row.as_object_mut().unwrap().remove("bundled_projector");
        let path = Path::new(row["path"].as_str().unwrap_or_default());
        if let Some(model) = path
            .canonicalize()
            .ok()
            .filter(|p| p.starts_with(base) && p.is_file())
            .and_then(|p| header(&p))
        {
            for (p, h, opt) in &choices {
                let exact = !model.name.is_empty() && model.name == h.name;
                let bundled = known["path"] == opt["file"] && known["bytes"] == opt["bytes"];
                let alternate = row["id"] == "minicpm-v-4.7-35b-a3b-q6"
                    && h.family == "minicpmv4_7"
                    && p.parent() == path.parent()
                    && p.file_name()
                        .is_some_and(|s| s == "mmproj-model-f16-4x.gguf");
                if !(exact || bundled || alternate)
                    || (model.width > 0 && h.projection > 0 && model.width != h.projection)
                {
                    continue;
                }
                options.push(opt.clone());
            }
        }
        options.sort_by_key(|opt| {
            let f = opt["file"].as_str().unwrap_or_default().to_lowercase();
            (known["path"] != opt["file"], !f.ends_with("-f16.gguf"), f)
        });
        row["projector"] = json!(!options.is_empty());
        row["projectors"] = json!(options);
    }
}

pub(crate) fn chosen<'a>(row: &'a Value, s: &Value) -> Option<&'a Value> {
    if s["vision_mode"] == "off" || s["engine"] == "demo" || row["available"] != true {
        return None;
    }
    let list = row["projectors"].as_array()?;
    match s["projector_file"].as_str().filter(|f| !f.is_empty()) {
        Some(file) => list.iter().find(|p| p["file"] == file),
        None => list.first(),
    }
}

pub(crate) fn available(root: &Path, s: &Value) -> bool {
    if s["vision_mode"] == "off" || s["engine"] == "demo" {
        return false;
    }
    crate::catalog::scan(root, s["models_root"].as_str().unwrap_or_default()).is_ok_and(|rows| {
        rows.iter()
            .any(|r| r["id"] == s["preset"] && chosen(r, s).is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend((value.len() as u64).to_le_bytes());
        bytes.extend(value.as_bytes());
    }

    fn gguf(name: &str, projector: bool, dim: u32) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(1u64.to_le_bytes());
        bytes.extend(if projector { 4u64 } else { 2u64 }.to_le_bytes());
        field(&mut bytes, "general.name");
        bytes.extend(8u32.to_le_bytes());
        field(&mut bytes, name);
        if projector {
            field(&mut bytes, "general.type");
            bytes.extend(8u32.to_le_bytes());
            field(&mut bytes, "mmproj");
            field(&mut bytes, "clip.has_vision_encoder");
            bytes.extend(7u32.to_le_bytes());
            bytes.push(1);
            field(&mut bytes, "clip.vision.projection_dim");
        } else {
            field(&mut bytes, "model.embedding_length");
        }
        bytes.extend(4u32.to_le_bytes());
        bytes.extend(dim.to_le_bytes());
        bytes
    }

    #[test]
    fn only_matching_projectors_are_selectable_across_quantizations() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        for (file, name, dim) in [
            ("model-Q4.gguf", "example", 2048),
            ("model-Q6.gguf", "example", 2048),
            ("mmproj-BF16.gguf", "example", 2048),
            ("mmproj-F16.gguf", "example", 2048),
            ("mmproj-short.gguf", "example", 1024),
            ("mmproj-unrelated.gguf", "different", 2048),
        ] {
            std::fs::write(base.join(file), gguf(name, file.starts_with("mmproj"), dim)).unwrap();
        }
        std::fs::write(base.join("mmproj-truncated.gguf"), b"GGUF").unwrap();
        let rows = crate::catalog::scan(base, base.to_str().unwrap()).unwrap();
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(row["projectors"].as_array().unwrap().len(), 2);
            assert_eq!(chosen(&row, &json!({})).unwrap()["file"], "mmproj-F16.gguf");
            let pick = |file| chosen(&row, &json!({"projector_file":file}));
            assert_eq!(
                pick("mmproj-BF16.gguf").unwrap()["file"],
                "mmproj-BF16.gguf"
            );
            assert!(pick("mmproj-unrelated.gguf").is_none());
            assert!(chosen(&row, &json!({"vision_mode":"off"})).is_none());
        }
    }
}
