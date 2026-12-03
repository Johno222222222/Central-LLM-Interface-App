//! Ollama model lists, Hugging Face GGUF search, and the image/video/LoRA folders.
//!
//! Chat GGUF downloads stay in the app models folder. ComfyUI's folders are only
//! listed, never written.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::{CatalogModel, ProviderId};

const USABLE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
const TIGHT_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightFile {
    pub kind: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HfFile {
    pub name: String,
    pub size_bytes: u64,
    pub quant: String,
    pub vision: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HfRepo {
    pub id: String,
    pub downloads: u64,
    pub pipeline: String,
    pub categories: Vec<String>,
    pub files: Vec<HfFile>,
    pub default_file: String,
}

pub fn ollama_model_count(body: &str) -> usize {
    ollama_models(ProviderId::Ollama, body).len()
}

pub fn ollama_models(provider: ProviderId, body: &str) -> Vec<CatalogModel> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(models) = value.get("models").and_then(|item| item.as_array()) else {
        return Vec::new();
    };
    let source = if provider == ProviderId::OllamaCloud {
        "Ollama Cloud"
    } else {
        "Ollama"
    };
    models
        .iter()
        .filter_map(|item| {
            let name = item
                .get("name")
                .or_else(|| item.get("model"))
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                return None;
            }
            let family = item
                .pointer("/details/family")
                .and_then(|value| value.as_str())
                .filter(|value| !value.is_empty())
                .map(|value| crate::family_from_filename(value))
                .unwrap_or_else(|| crate::family_for_model_id(provider, name));
            let size = item.get("size").and_then(|value| value.as_u64()).unwrap_or(0);
            Some(CatalogModel {
                id: name.to_string(),
                name: name.to_string(),
                provider,
                family,
                context_limit: crate::default_context_limit(provider, name),
                installed: true,
                path: None,
                loaded: false,
                key_saved: provider == ProviderId::Ollama,
                source_label: source.to_string(),
                context_max: crate::default_context_limit(provider, name),
                context_auto: crate::default_context_limit(provider, name),
                mmproj_path: None,
                size_bytes: size,
                tags: crate::model_tags(name, size, &[], false),
                chat_capable: crate::is_chat_gguf(None, name, false),
                kv_quant: String::new(),
                context_q8_max: 0,
                pinned: false,
                display_name: String::new(),
            })
        })
        .collect()
}

pub fn media_dir(comfy_path: &str, configured: &str, folder: &str) -> String {
    let configured = configured.trim();
    if !configured.is_empty() {
        return configured.to_string();
    }
    let root = comfy_path.trim().trim_end_matches(['\\', '/']);
    if root.is_empty() {
        return String::new();
    }
    format!("{root}\\models\\{folder}")
}

pub fn scan_weight_dir(kind: &str, dir: &Path) -> Vec<WeightFile> {
    let mut files = Vec::new();
    walk_weights(kind, dir, 6, &mut files);
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    files
}

fn walk_weights(kind: &str, dir: &Path, depth: u32, files: &mut Vec<WeightFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                walk_weights(kind, &path, depth - 1, files);
            }
            continue;
        }
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".safetensors")
            && !lower.ends_with(".ckpt")
            && !lower.ends_with(".pt")
            && !lower.ends_with(".pth")
            && !lower.ends_with(".bin")
            && !lower.ends_with(".gguf")
        {
            continue;
        }
        let size_bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        if crate::is_placeholder_weight(name, size_bytes) {
            continue;
        }
        files.push(WeightFile {
            kind: kind.to_string(),
            name: name.to_string(),
            path: path.display().to_string(),
            size_bytes,
        });
    }
}

/// Extra Hugging Face queries for a Models filter chip. The chip's own words are included
/// so a chip never searches less than typing that label.
pub fn chip_search_terms(category: &str) -> Vec<String> {
    let mut terms = vec![category.to_string()];
    let extra: &[&str] = match category {
        "Agent/tools" => &["tool", "agent", "function-calling", "instruct"],
        "Sees images" => &["vl", "vision", "llava", "image-text-to-text"],
        "Coding" => &["coder", "code", "coding"],
        "Reasoning" => &["reasoning", "thinking", "r1"],
        "Small and fast" => &["1B", "3B", "4B"],
        _ => &[],
    };
    for term in extra {
        if !terms.iter().any(|item| item.eq_ignore_ascii_case(term)) {
            terms.push((*term).to_string());
        }
    }
    terms
}

pub fn parse_hf_repos(body: &str) -> Vec<HfRepo> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    if value.get("id").is_some() {
        return repo_from_value(&value).into_iter().collect();
    }
    let items = value.as_array().or_else(|| value.get("models").and_then(|item| item.as_array()));
    let Some(items) = items else {
        return Vec::new();
    };
    items.iter().filter_map(repo_from_value).collect()
}

fn repo_from_value(item: &Value) -> Option<HfRepo> {
    let id = item.get("id").or_else(|| item.get("modelId")).and_then(|value| value.as_str())?;
    if id.trim().is_empty() {
        return None;
    }
    let pipeline = item
        .get("pipeline_tag")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let tags = item
        .get("tags")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(|item| item.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let files = gguf_files(item.get("siblings"));
    let default_file = prefer_quant(&files).unwrap_or_default();
    Some(HfRepo {
        categories: hf_categories(id, &pipeline, &tags, &files),
        id: id.to_string(),
        downloads: item.get("downloads").and_then(|value| value.as_u64()).unwrap_or(0),
        pipeline,
        files,
        default_file,
    })
}

fn gguf_files(siblings: Option<&Value>) -> Vec<HfFile> {
    let Some(items) = siblings.and_then(|value| value.as_array()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item.get("rfilename").and_then(|value| value.as_str())?;
            if !name.to_ascii_lowercase().ends_with(".gguf") {
                return None;
            }
            Some(HfFile {
                name: name.to_string(),
                size_bytes: item.get("size").and_then(|value| value.as_u64()).unwrap_or(0),
                quant: crate::quant_label(name),
                vision: name.to_ascii_lowercase().contains("mmproj"),
            })
        })
        .collect()
}

pub fn prefer_quant(files: &[HfFile]) -> Option<String> {
    const RANK: &[&str] = &["Q4_K_M", "Q5_K_M", "Q6_K", "Q8_0", "Q5_K_S", "Q4_K_S", "Q4_0"];
    let weights: Vec<&HfFile> = files.iter().filter(|file| !file.vision).collect();
    for token in RANK {
        if let Some(file) = weights.iter().find(|file| file.quant == *token) {
            return Some(file.name.clone());
        }
    }
    weights
        .iter()
        .find(|file| file.quant != "IQ2_XXS" && !file.name.to_ascii_uppercase().contains("IQ2"))
        .or_else(|| weights.first())
        .map(|file| file.name.clone())
}

fn hf_categories(id: &str, pipeline: &str, tags: &[String], files: &[HfFile]) -> Vec<String> {
    let blob = format!("{id} {pipeline} {}", tags.join(" ")).to_ascii_lowercase();
    let mut out = Vec::new();
    if blob.contains("tool") || blob.contains("agent") || blob.contains("function") {
        out.push("Agent/tools".into());
    }
    if blob.contains("vision") || blob.contains("-vl") || files.iter().any(|file| file.vision) {
        out.push("Sees images".into());
    }
    if blob.contains("code") {
        out.push("Coding".into());
    }
    if blob.contains("reason") || blob.contains("thinking") || blob.contains("-r1") {
        out.push("Reasoning".into());
    }
    if blob.contains("1b") || blob.contains("3b") || blob.contains("7b") || blob.contains("8b") {
        out.push("Small and fast".into());
    }
    out
}

pub fn fit_for_12gb(size_bytes: u64) -> &'static str {
    if size_bytes == 0 {
        return "";
    }
    if size_bytes <= TIGHT_BYTES {
        "Runs on your PC"
    } else if size_bytes <= USABLE_BYTES {
        "Tight fit"
    } else {
        "Too big for 12 GB"
    }
}

pub fn hf_resolve_url(repo: &str, file: &str) -> Result<String, String> {
    let repo = repo.trim().trim_matches('/');
    let file = file.trim().trim_start_matches('/');
    if repo.is_empty() || file.is_empty() || repo.contains("..") || file.contains("..") {
        return Err("Choose a model file.".into());
    }
    if !repo.contains('/') || repo.contains('\\') || file.contains('\\') {
        return Err("That model name is not a Hugging Face repo.".into());
    }
    let file = file.split('/').map(path_encode).collect::<Vec<_>>().join("/");
    Ok(format!("https://huggingface.co/{repo}/resolve/main/{file}"))
}

pub fn download_destination(models_dir: &Path, filename: &str) -> Result<PathBuf, String> {
    let name = Path::new(filename)
        .file_name()
        .and_then(|item| item.to_str())
        .filter(|item| !item.is_empty() && !item.contains(".."))
        .ok_or("Choose a file name.")?;
    if !name.to_ascii_lowercase().ends_with(".gguf") {
        return Err("Only GGUF files download into the chat models folder.".into());
    }
    let kind = crate::gguf_kind(name);
    Ok(models_dir.join(kind).join(name))
}

fn path_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coding_chip_searches_at_least_as_much_as_the_word_coding() {
        let terms = chip_search_terms("Coding");
        assert!(terms.iter().any(|term| term.eq_ignore_ascii_case("coding")));
        assert!(terms.iter().any(|term| term == "coder"));
        assert!(terms.len() > 1);
        let images = chip_search_terms("Sees images");
        assert!(images.iter().any(|term| term == "Sees images"));
        assert!(images.iter().any(|term| term == "llava"));
    }

    #[test]
    fn ollama_tags_keep_family_and_empty_list_is_zero() {
        let body = r#"{"models":[{"name":"qwen2.5:7b","size":4700000000,"details":{"family":"qwen2","parameter_size":"7B"}}]}"#;
        let models = ollama_models(ProviderId::Ollama, body);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "qwen2.5:7b");
        assert_eq!(models[0].family, "Qwen");
        assert_eq!(models[0].provider, ProviderId::Ollama);
        assert_eq!(ollama_model_count("{}"), 0);
    }

    #[test]
    fn quant_picker_prefers_q4_over_iq2() {
        let files = vec![
            HfFile {
                name: "model-IQ2_XXS.gguf".into(),
                size_bytes: 2_000_000_000,
                quant: "IQ2_XXS".into(),
                vision: false,
            },
            HfFile {
                name: "model-Q4_K_M.gguf".into(),
                size_bytes: 4_700_000_000,
                quant: "Q4_K_M".into(),
                vision: false,
            },
            HfFile {
                name: "mmproj.gguf".into(),
                size_bytes: 500_000_000,
                quant: "unknown".into(),
                vision: true,
            },
        ];
        assert_eq!(prefer_quant(&files).as_deref(), Some("model-Q4_K_M.gguf"));
        assert_eq!(fit_for_12gb(4_700_000_000), "Runs on your PC");
        assert_eq!(fit_for_12gb(9 * 1024 * 1024 * 1024), "Tight fit");
        assert_eq!(fit_for_12gb(14 * 1024 * 1024 * 1024), "Too big for 12 GB");
    }

    #[test]
    fn media_dirs_follow_comfy_until_set() {
        let root = r"C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Installs\ComfyUI\ComfyUI";
        assert!(media_dir(root, "", "loras").ends_with(r"models\loras"));
        assert_eq!(media_dir(root, r"D:\loras", "loras"), r"D:\loras");
    }

    #[test]
    fn hf_download_stays_inside_the_app_models_folder() {
        let dest = download_destination(Path::new(r"C:\models"), "Qwen/Qwen2.5-7B-Q4_K_M.gguf").unwrap();
        assert_eq!(dest.file_name().unwrap(), "Qwen2.5-7B-Q4_K_M.gguf");
        assert!(dest.parent().unwrap().ends_with("chat"));
        let mm = download_destination(Path::new(r"C:\models"), "mmproj-qwen.gguf").unwrap();
        assert!(mm.parent().unwrap().ends_with("vision"));
        let emb = download_destination(Path::new(r"C:\models"), "nemotron-3-embed-1b-q4_k_m.gguf").unwrap();
        assert!(emb.parent().unwrap().ends_with("embedding"));
        assert!(download_destination(Path::new(r"C:\models"), "../secret.txt").is_err());
        let url = hf_resolve_url("Qwen/Qwen2.5-7B-Instruct-GGUF", "qwen2.5-7b-instruct-q4_k_m.gguf").unwrap();
        assert!(url.starts_with("https://huggingface.co/Qwen/Qwen2.5-7B-Instruct-GGUF/resolve/main/"));
    }
}
