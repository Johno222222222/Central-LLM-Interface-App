use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::gguf::{gguf_file_is_truncated, read_gguf_meta};

pub const INCOMPLETE_MODEL: &str = "This model file is incomplete or corrupted. Re-download it.";

/// The llama.cpp load error for a GGUF whose tensor data is past the end of the file.
pub fn incomplete_model_error(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("not within the file bounds")
        || lower.contains("corrupted or incomplete")
        || (lower.contains("llama_model_load")
            && (lower.contains("corrupt")
                || lower.contains("incomplete")
                || lower.contains("bounds")))
}

/// Short sentence for the chat bubble. The original text follows a marker the bubble can hide.
pub fn model_error_text(raw: &str) -> String {
    let summary = if incomplete_model_error(raw) {
        INCOMPLETE_MODEL.to_string()
    } else {
        raw.lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("The model failed.")
            .trim()
            .chars()
            .take(240)
            .collect()
    };
    let detail = raw.trim();
    if detail.is_empty() || detail == summary {
        summary
    } else {
        format!("{summary}\n\n<details-log>\n{detail}")
    }
}

pub fn model_error_summary(raw: &str) -> String {
    model_error_text(raw)
        .split("\n\n<details-log>\n")
        .next()
        .unwrap_or(raw)
        .to_string()
}
use crate::{CatalogModel, CoreError, LoadedModel, ProviderId};

const EASY_FIT_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// Tags shared with the Models tab: Agent/tools, Sees images, Coding, Reasoning, Small and fast, Embedding.
pub fn model_tags(
    name: &str,
    size_bytes: u64,
    capabilities: &[String],
    has_vision: bool,
) -> Vec<String> {
    let lower = name.to_ascii_lowercase();
    let caps: Vec<String> = capabilities
        .iter()
        .map(|item| item.to_ascii_lowercase())
        .collect();
    let has = |needle: &str| caps.iter().any(|item| item == needle);
    let mut tags = Vec::new();
    if has("tools") || lower.contains("tool") || lower.contains("agent") {
        tags.push("Agent/tools".into());
    }
    if has("vision") || has_vision || looks_like_vision(name) {
        tags.push("Sees images".into());
    }
    if ["coder", "code", "devstral", "starcoder", "codellama"]
        .iter()
        .any(|token| lower.contains(token))
    {
        tags.push("Coding".into());
    }
    if has("thinking")
        || lower.contains("reason")
        || lower.contains("thinking")
        || lower.contains("-r1")
    {
        tags.push("Reasoning".into());
    }
    let small_params = parameter_billions(&lower).is_some_and(|size| size <= 8.0);
    let small_file = size_bytes > 0 && size_bytes <= EASY_FIT_BYTES;
    if small_file || (small_params && (size_bytes == 0 || small_file)) {
        tags.push("Small and fast".into());
    }
    let embedding_only = has("embedding") && !has("completion") && !has("tools") && !has("vision");
    if embedding_only || (caps.is_empty() && embedding_filename(&lower)) {
        tags.push("Embedding".into());
    }
    tags
}

/// A filename that is an embedding model. `e5-` must be its own token, so
/// `fable5-composer` is not an embedding.
pub fn embedding_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let padded = format!("-{lower}-").replace(['_', '.'], "-");
    padded.contains("-e5-")
        || padded.contains("-bge-")
        || padded.contains("-embed-")
        || padded.contains("-embedding-")
        || lower.contains("nomic-embed")
}

/// Chat GGUFs can be loaded by llama-server. TTS, projectors, and embedding files cannot.
/// Architecture and a chat template decide this. The filename is only a fallback.
pub fn is_chat_gguf(architecture: Option<&str>, name: &str, has_chat_template: bool) -> bool {
    if is_projector_name(name, architecture) {
        return false;
    }
    let arch = architecture.unwrap_or("").to_ascii_lowercase();
    let name_l = name.to_ascii_lowercase();
    if embedding_filename(&name_l) {
        return false;
    }
    const NON_CHAT: &[&str] = &[
        "chatterbox",
        "whisper",
        "tts",
        "bark",
        "parler",
        "encodec",
        "wavtokenizer",
        "bert",
    ];
    if NON_CHAT.iter().any(|token| arch.contains(token)) {
        return false;
    }
    if arch.is_empty() && NON_CHAT.iter().any(|token| name_l.contains(token)) {
        return false;
    }
    const CHAT_ARCH: &[&str] = &[
        "llama", "qwen", "gemma", "phi", "mistral", "mixtral", "deepseek", "command", "glm",
        "intern", "olmo", "granite", "smol", "stablelm", "gpt", "exaone", "falcon", "yi",
        "minicpm", "nemotron",
    ];
    if CHAT_ARCH.iter().any(|token| arch.contains(token)) || has_chat_template {
        return true;
    }
    true
}

pub fn is_projector_name(name: &str, architecture: Option<&str>) -> bool {
    let arch = architecture.unwrap_or("").to_ascii_lowercase();
    name.to_ascii_lowercase().contains("mmproj") || arch == "clip" || arch.contains("clip")
}

fn parameter_billions(name: &str) -> Option<f32> {
    let bytes = name.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit() {
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            if index < bytes.len() && (bytes[index] == b'b' || bytes[index] == b'B') {
                let number = &name[start..index];
                if let Ok(value) = number.parse::<f32>() {
                    return Some(value);
                }
            }
        }
        index += 1;
    }
    None
}

pub fn family_from_filename(name: &str) -> String {
    let n = name.to_lowercase();
    const FAMILIES: &[(&str, &str)] = &[
        ("llama", "Llama"),
        ("qwen", "Qwen"),
        ("mistral", "Mistral"),
        ("mixtral", "Mistral"),
        ("gemma", "Gemma"),
        ("phi-", "Phi"),
        ("phi3", "Phi"),
        ("phi4", "Phi"),
        ("deepseek", "DeepSeek"),
        ("command-r", "Command"),
        ("glm", "GLM"),
        ("yi-", "Yi"),
        ("internlm", "InternLM"),
        ("olmo", "Olmo"),
        ("granite", "Granite"),
        ("smollm", "SmolLM"),
        ("stablelm", "StableLM"),
        ("kimi", "Kimi"),
        ("nemotron", "Nemotron"),
    ];
    for (needle, label) in FAMILIES {
        if n.contains(needle) {
            return (*label).to_string();
        }
    }
    "Other".to_string()
}

pub fn family_for_model_id(provider: ProviderId, model_id: &str) -> String {
    let id = model_id.to_lowercase();
    let bare = id.rsplit('/').next().unwrap_or(&id);
    match provider {
        ProviderId::Local => family_from_filename(model_id),
        ProviderId::Ollama | ProviderId::OllamaCloud => {
            family_from_filename(model_id.split(':').next().unwrap_or(model_id))
        }
        ProviderId::Openrouter => match id.split('/').next() {
            Some("openai") => "OpenAI".into(),
            Some("anthropic") => "Anthropic".into(),
            Some("google") => "Google".into(),
            Some("deepseek") => "DeepSeek".into(),
            Some("meta-llama") => "Llama".into(),
            Some("qwen") => "Qwen".into(),
            Some(other) => title_word(other),
            None => "Other".into(),
        },
        ProviderId::Openai => {
            if bare.starts_with("gpt-5") {
                "GPT-5".into()
            } else if bare.starts_with("gpt-4.1") {
                "GPT-4.1".into()
            } else if bare.starts_with("gpt-4o") {
                "GPT-4o".into()
            } else if bare.starts_with("gpt-4") {
                "GPT-4".into()
            } else if bare.starts_with('o') {
                "Reasoning".into()
            } else {
                "OpenAI".into()
            }
        }
        ProviderId::Anthropic => "Claude".into(),
        ProviderId::Gemini => {
            if bare.contains("flash") {
                "Flash".into()
            } else {
                "Gemini".into()
            }
        }
        ProviderId::Deepseek => {
            if bare.contains("reason") {
                "Reasoner".into()
            } else {
                "Chat".into()
            }
        }
    }
}

fn title_word(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Other".into(),
    }
}

pub fn default_context_limit(provider: ProviderId, model_id: &str) -> u32 {
    let id = model_id.to_lowercase();
    match provider {
        ProviderId::Local | ProviderId::Ollama => 8_192,
        ProviderId::OllamaCloud => 128_000,
        ProviderId::Anthropic => 200_000,
        ProviderId::Gemini => {
            if id.contains("flash") {
                1_000_000
            } else {
                1_000_000
            }
        }
        ProviderId::Openai => 128_000,
        ProviderId::Deepseek => 128_000,
        ProviderId::Openrouter => 128_000,
    }
}

pub fn hosted_catalog() -> Vec<CatalogModel> {
    const SEEDS: &[(ProviderId, &str, &str, u32)] = &[
        (ProviderId::OllamaCloud, "GLM", "glm-5.3-flash", 128_000),
        (ProviderId::Openai, "GPT-4.1", "gpt-4.1", 128_000),
        (ProviderId::Openai, "GPT-4.1", "gpt-4.1-mini", 128_000),
        (ProviderId::Openai, "GPT-4o", "gpt-4o", 128_000),
        (ProviderId::Openai, "GPT-4o", "gpt-4o-mini", 128_000),
        (ProviderId::Openai, "Reasoning", "o4-mini", 200_000),
        (ProviderId::Openai, "Reasoning", "o3", 200_000),
        (
            ProviderId::Anthropic,
            "Claude",
            "claude-sonnet-4-5",
            200_000,
        ),
        (ProviderId::Anthropic, "Claude", "claude-opus-4-5", 200_000),
        (ProviderId::Anthropic, "Claude", "claude-haiku-4-5", 200_000),
        (ProviderId::Gemini, "Gemini", "gemini-2.5-pro", 1_000_000),
        (ProviderId::Gemini, "Flash", "gemini-2.5-flash", 1_000_000),
        (ProviderId::Deepseek, "Chat", "deepseek-chat", 128_000),
        (
            ProviderId::Deepseek,
            "Reasoner",
            "deepseek-reasoner",
            128_000,
        ),
        (ProviderId::Openrouter, "OpenAI", "openai/gpt-4.1", 128_000),
        (
            ProviderId::Openrouter,
            "Anthropic",
            "anthropic/claude-sonnet-4.5",
            200_000,
        ),
        (
            ProviderId::Openrouter,
            "Google",
            "google/gemini-2.5-flash",
            1_000_000,
        ),
        (
            ProviderId::Openrouter,
            "DeepSeek",
            "deepseek/deepseek-chat",
            128_000,
        ),
    ];
    SEEDS
        .iter()
        .map(|(provider, family, id, context)| CatalogModel {
            id: (*id).to_string(),
            name: (*id).to_string(),
            provider: *provider,
            family: (*family).to_string(),
            context_limit: *context,
            installed: true,
            path: None,
            loaded: false,
            key_saved: false,
            source_label: String::new(),
            context_max: *context,
            context_auto: *context,
            mmproj_path: None,
            size_bytes: 0,
            tags: model_tags(id, 0, &[], false),
            chat_capable: true,
            kv_quant: String::new(),
            context_q8_max: 0,
            pinned: false,
            display_name: String::new(),
        })
        .collect()
}

pub fn scan_gguf_dir(dir: &Path) -> Vec<CatalogModel> {
    scan_labeled(dir, "App folder", 4)
}

/// Scan the app folder and any extra folders in place. Files are not copied.
/// Duplicate file names keep the app-folder id and prefix later copies with the folder name.
pub fn scan_all_model_dirs(primary: &Path, extras: &[String]) -> Vec<CatalogModel> {
    let mut models = scan_labeled(primary, "App folder", 4);
    for extra in extras {
        let path = Path::new(extra.trim());
        if path.as_os_str().is_empty() {
            continue;
        }
        let label = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Extra folder");
        models.extend(scan_labeled(path, label, 4));
    }
    dedupe_model_ids(&mut models);
    models.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    models
}

fn scan_labeled(dir: &Path, label: &str, depth: u32) -> Vec<CatalogModel> {
    let mut models = Vec::new();
    walk_gguf(dir, label, depth, &mut models);
    models
}

struct FoundGguf {
    name: String,
    path: std::path::PathBuf,
    size_bytes: u64,
}

fn walk_gguf(dir: &Path, label: &str, depth: u32, models: &mut Vec<CatalogModel>) {
    let mut found = Vec::new();
    collect_gguf(dir, depth, &mut found);
    let mut groups: Vec<Vec<FoundGguf>> = Vec::new();
    for file in found {
        let shard = shard_parts(&file.name);
        let key = shard.as_ref().map(|(stem, _, total)| {
            let parent = file.path.parent().map(|path| path.to_path_buf());
            (parent, stem.clone(), *total)
        });
        if let Some(key) = key {
            if let Some(group) = groups.iter_mut().find(|group| {
                group.first().is_some_and(|first| {
                    shard_parts(&first.name).is_some_and(|(stem, _, total)| {
                        stem == key.1 && total == key.2 && first.path.parent() == key.0.as_deref()
                    })
                })
            }) {
                group.push(file);
                continue;
            }
        }
        groups.push(vec![file]);
    }
    for group in groups {
        if let Some(model) = catalog_from_group(label, &group) {
            models.push(model);
        }
    }
}

fn collect_gguf(dir: &Path, depth: u32, found: &mut Vec<FoundGguf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            collect_gguf(&path, depth - 1, found);
            continue;
        }
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        if !name.to_lowercase().ends_with(".gguf") {
            continue;
        }
        let size_bytes = entry.metadata().map(|item| item.len()).unwrap_or(0);
        found.push(FoundGguf {
            name: name.to_string(),
            path,
            size_bytes,
        });
    }
}

/// `name-00001-of-00005.gguf` → (name, 1, 5).
fn shard_parts(name: &str) -> Option<(String, u32, u32)> {
    let lower = name.to_ascii_lowercase();
    let stem_file = lower.strip_suffix(".gguf")?;
    let of_at = stem_file.rfind("-of-")?;
    let total: u32 = stem_file[of_at + 4..].parse().ok()?;
    let before = &stem_file[..of_at];
    let dash = before.rfind('-')?;
    let index_text = &before[dash + 1..];
    if index_text.is_empty() || !index_text.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let index: u32 = index_text.parse().ok()?;
    if index == 0 || total == 0 || index > total {
        return None;
    }
    let stem = &name[..dash];
    if stem.is_empty() {
        return None;
    }
    Some((stem.to_string(), index, total))
}

fn catalog_from_group(label: &str, group: &[FoundGguf]) -> Option<CatalogModel> {
    let first = group.first()?;
    let shard = shard_parts(&first.name);
    let (display, primary) = if let Some((stem, _, _total)) = &shard {
        let primary = group
            .iter()
            .min_by_key(|file| {
                shard_parts(&file.name)
                    .map(|(_, index, _)| index)
                    .unwrap_or(0)
            })
            .unwrap_or(first);
        (format!("{stem}.gguf"), primary)
    } else {
        (first.name.clone(), first)
    };
    let meta = read_gguf_meta(&primary.path);
    let arch = meta.as_ref().and_then(|item| item.architecture.as_deref());
    let template = meta.as_ref().is_some_and(|item| item.has_chat_template);
    let projector = is_projector_name(&display, arch)
        || group.iter().any(|file| is_projector_name(&file.name, arch));
    let mut chat_capable = !projector && is_chat_gguf(arch, &display, template);
    let size_bytes = group.iter().map(|file| file.size_bytes).sum();
    let mut tags = model_tags(&display, size_bytes, &[], false);
    if projector {
        chat_capable = false;
        tags.retain(|tag| tag != "Embedding");
        tags.push("Vision projector".into());
        tags.push("Not a chat model".into());
    } else if !chat_capable {
        tags.push("Not a chat model".into());
    }
    let mut incomplete = group.iter().any(|file| gguf_file_is_truncated(&file.path));
    if let Some((_, _, total)) = shard {
        let mut seen = std::collections::HashSet::new();
        for file in group {
            if let Some((_, index, _)) = shard_parts(&file.name) {
                seen.insert(index);
            }
        }
        if seen.len() as u32 != total || (1..=total).any(|index| !seen.contains(&index)) {
            incomplete = true;
        }
    }
    if incomplete {
        tags.push("Incomplete file".into());
    }
    let context = meta
        .as_ref()
        .and_then(|item| item.context_length)
        .unwrap_or(8_192);
    Some(CatalogModel {
        id: display.clone(),
        name: display.clone(),
        provider: ProviderId::Local,
        family: family_from_filename(&display),
        context_limit: context,
        installed: true,
        path: Some(primary.path.display().to_string()),
        loaded: false,
        key_saved: true,
        source_label: label.to_string(),
        context_max: context,
        context_auto: 0,
        mmproj_path: None,
        size_bytes,
        tags,
        chat_capable,
        kv_quant: String::new(),
        context_q8_max: 0,
        pinned: false,
        display_name: String::new(),
    })
}

fn dedupe_model_ids(models: &mut [CatalogModel]) {
    let mut seen = std::collections::HashMap::<String, usize>::new();
    for model in models.iter_mut() {
        let count = seen.entry(model.id.clone()).or_insert(0);
        if *count > 0 {
            let parent = model
                .path
                .as_deref()
                .and_then(|path| Path::new(path).parent())
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("extra");
            model.id = format!("{parent}/{}", model.id);
            model.name = model.id.clone();
        }
        *count += 1;
    }
}

/// llama-server preset so extra folders are loaded by absolute path, not copied.
pub fn write_models_preset(
    path: &Path,
    models: &[CatalogModel],
    context: u32,
    gpu_layers: u32,
) -> Result<(), CoreError> {
    let mut text = format!("version = 1\n\n[*]\nn-gpu-layers = {gpu_layers}\nc = {context}\n\n");
    for model in models
        .iter()
        .filter(|model| model.provider == ProviderId::Local && model.chat_capable)
    {
        let Some(file) = &model.path else {
            continue;
        };
        let ctx = model.context_limit.max(512);
        text.push_str(&format!(
            "[{}]\nmodel = {file}\nc = {ctx}\n",
            preset_section(&model.id)
        ));
        if let Some(projector) = &model.mmproj_path {
            text.push_str(&format!("mmproj = {projector}\n"));
        }
        text.push('\n');
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| CoreError::Message(error.to_string()))?;
    }
    fs::write(path, text).map_err(|error| CoreError::Message(error.to_string()))?;
    Ok(())
}

fn preset_section(id: &str) -> String {
    id.chars()
        .map(|ch| {
            if ch == ']' || ch == '\n' || ch == '\r' {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

/// Locally Uncensored's own GGUF folder, or a folder named in its config when that
/// folder already contains a GGUF. Returns nothing when neither is present.
pub fn detect_lu_model_folder(roaming_app_data: &Path) -> Option<String> {
    let config = roaming_app_data
        .join("locally-uncensored")
        .join("config.json");
    if let Ok(text) = fs::read_to_string(&config) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            if let Some(found) = find_configured_gguf_dir(&value) {
                return Some(found);
            }
        }
    }
    let own = roaming_app_data.join("Locally Uncensored").join("models");
    if directory_has_gguf(&own, 4) {
        Some(own.display().to_string())
    } else {
        None
    }
}

fn find_configured_gguf_dir(value: &Value) -> Option<String> {
    let mut preferred = Vec::new();
    let mut others = Vec::new();
    collect_paths(value, "", &mut preferred, &mut others);
    preferred
        .into_iter()
        .chain(others)
        .find(|path| directory_has_gguf(Path::new(path), 4))
}

fn collect_paths(value: &Value, key: &str, preferred: &mut Vec<String>, others: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            if text.contains('\\') || text.contains('/') || text.contains(':') {
                let interesting = key.to_ascii_lowercase();
                if interesting.contains("model")
                    || interesting.contains("engine")
                    || interesting.contains("gguf")
                    || interesting.contains("folder")
                {
                    preferred.push(text.clone());
                } else {
                    others.push(text.clone());
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_paths(item, key, preferred, others);
            }
        }
        Value::Object(map) => {
            for (child_key, child) in map {
                collect_paths(child, child_key, preferred, others);
            }
        }
        _ => {}
    }
}

fn directory_has_gguf(dir: &Path, depth: u32) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        {
            return true;
        }
        if path.is_dir() && depth > 0 && directory_has_gguf(&path, depth - 1) {
            return true;
        }
    }
    false
}

pub fn select_model_ids(provider: ProviderId, mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids.dedup();
    if provider != ProviderId::Openrouter {
        ids.truncate(60);
        return ids;
    }
    let preferred = [
        "anthropic/",
        "openai/",
        "google/",
        "deepseek/",
        "qwen/",
        "meta-llama/",
    ];
    let mut picked = Vec::new();
    for prefix in preferred {
        for id in &ids {
            if id.starts_with(prefix) {
                picked.push(id.clone());
            }
            if picked.len() == 40 {
                return picked;
            }
        }
    }
    if picked.is_empty() {
        ids.truncate(40);
        return ids;
    }
    picked
}

pub fn catalog_from_ids(provider: ProviderId, ids: &[String]) -> Vec<CatalogModel> {
    ids.iter()
        .map(|id| CatalogModel {
            name: id.clone(),
            family: family_for_model_id(provider, id),
            context_limit: default_context_limit(provider, id),
            provider,
            installed: true,
            path: None,
            loaded: false,
            key_saved: true,
            source_label: String::new(),
            context_max: default_context_limit(provider, id),
            context_auto: default_context_limit(provider, id),
            mmproj_path: None,
            size_bytes: 0,
            tags: model_tags(id, 0, &[], false),
            chat_capable: true,
            kv_quant: String::new(),
            context_q8_max: 0,
            pinned: false,
            display_name: String::new(),
            id: id.clone(),
        })
        .collect()
}

pub fn parse_model_list(provider: ProviderId, body: &Value) -> Vec<String> {
    let raw = if provider == ProviderId::Gemini {
        body.get("models")
            .and_then(|item| item.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("name").and_then(|name| name.as_str()))
                    .map(|name| name.trim_start_matches("models/").to_string())
                    .filter(|name| name.contains("gemini"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    } else {
        body.get("data")
            .and_then(|item| item.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("id").and_then(|id| id.as_str()))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    select_model_ids(provider, raw)
}

/// Models the router currently has in memory. `GET /models` on llama-server.
pub fn parse_router_models(body: &Value) -> Vec<LoadedModel> {
    let Some(data) = body.get("data").and_then(|item| item.as_array()) else {
        return Vec::new();
    };
    data.iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(|id| id.as_str())?.to_string();
            let status = item
                .pointer("/status/value")
                .and_then(|value| value.as_str())
                .unwrap_or("unloaded")
                .to_string();
            let context_limit = item
                .pointer("/memory/effective/n_ctx")
                .or_else(|| item.pointer("/memory/max/n_ctx"))
                .and_then(|value| value.as_u64())
                .map(|value| value as u32);
            Some(LoadedModel {
                id,
                status,
                context_limit,
            })
        })
        .collect()
}

pub const CONTEXT_STEPS: [u32; 7] = [2_048, 4_096, 8_192, 16_384, 32_768, 65_536, 131_072];
pub const DEFAULT_VRAM_BYTES: u64 = 12 * 1024 * 1024 * 1024;

pub fn suggest_context(file_bytes: u64, meta: &crate::gguf::GgufMeta, vram_bytes: u64) -> u32 {
    let reserve = 1536 * 1024 * 1024;
    let scratch = 256 * 1024 * 1024;
    let usable = vram_bytes.saturating_sub(reserve);
    let weights = file_bytes.saturating_mul(105) / 100;
    let leftover = usable.saturating_sub(weights).saturating_sub(scratch);
    let kv = kv_bytes_per_token(file_bytes, meta).max(1);
    let mut tokens = (leftover / kv) as u32;
    if let Some(train) = meta.context_length {
        tokens = tokens.min(train);
    }
    snap_down(tokens)
}

pub fn context_ceiling(train: Option<u32>) -> u32 {
    snap_down(train.unwrap_or(131_072).clamp(2_048, 131_072)).max(2_048)
}

pub fn clamp_context_step(value: u32, ceiling: u32) -> u32 {
    let ceiling = ceiling.max(2_048);
    snap_down(value.min(ceiling)).max(2_048)
}

fn snap_down(tokens: u32) -> u32 {
    let mut best = 2_048u32;
    for step in CONTEXT_STEPS {
        if step <= tokens {
            best = step;
        }
    }
    best
}

pub(crate) fn kv_bytes_per_token(file_bytes: u64, meta: &crate::gguf::GgufMeta) -> u64 {
    if let (Some(layers), Some(emb), Some(heads)) =
        (meta.block_count, meta.embedding_length, meta.head_count)
    {
        if layers > 0 && emb > 0 && heads > 0 {
            let kv_heads = meta.head_count_kv.unwrap_or(heads).max(1);
            let head_dim = (emb / heads).max(1);
            return 2 * u64::from(layers) * u64::from(kv_heads) * u64::from(head_dim) * 2;
        }
    }
    (file_bytes / 42_000).clamp(8_192, 512 * 1024)
}

pub fn collect_projectors(primary: &Path, extras: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    walk_projectors(primary, 4, &mut found);
    for extra in extras {
        let path = Path::new(extra.trim());
        if path.as_os_str().is_empty() {
            continue;
        }
        walk_projectors(path, 4, &mut found);
    }
    found
}

fn walk_projectors(dir: &Path, depth: u32, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            walk_projectors(&path, depth - 1, found);
            continue;
        }
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        if lower.ends_with(".gguf") && lower.contains("mmproj") {
            found.push(path.display().to_string());
        }
    }
}

pub fn pair_mmproj(model_path: &str, projectors: &[String]) -> Option<String> {
    let model = Path::new(model_path);
    let model_dir = model.parent();
    let model_name = model.file_name().and_then(|name| name.to_str())?;
    if is_projector_name(model_name, None) {
        return None;
    }
    let model_key = stem_key(model_name);
    let model_size = size_class(model_name);
    if model_key.len() < 4 {
        return None;
    }
    let mut best: Option<(i32, String)> = None;
    for projector in projectors {
        let path = Path::new(projector);
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        let key = stem_key(name);
        if key.len() < 4 {
            continue;
        }
        let projector_size = size_class(name);
        if let (Some(left), Some(right)) = (&model_size, &projector_size) {
            if left != right {
                continue;
            }
        }
        let same_family = model_key.len() >= 8
            && key.len() >= 8
            && (key.contains(&model_key) || model_key.contains(&key));
        let prefix = shared_prefix(&model_key, &key);
        let same_root = path.parent() == model_dir
            || (path.parent().and_then(Path::parent).is_some()
                && path.parent().and_then(Path::parent) == model_dir.and_then(Path::parent));
        if !same_family && !(prefix >= 12 && same_root) {
            continue;
        }
        let mut score = prefix as i32;
        if same_family {
            score += 40;
        }
        if same_root {
            score += 15;
        }
        if model_size.is_some() && model_size == projector_size {
            score += 20;
        }
        if best
            .as_ref()
            .map(|(current, _)| score > *current)
            .unwrap_or(true)
        {
            best = Some((score, projector.clone()));
        }
    }
    best.map(|(_, path)| path)
}

/// Parameter size token such as `9b` or `12b`. `3.5` in `Qwen3.5` is not a size.
fn size_class(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut index = 0;
    let mut found = None;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit() {
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            let next = bytes.get(index).copied();
            let after = bytes.get(index + 1).copied();
            if next == Some(b'b') && after.is_none_or(|ch| !ch.is_ascii_alphanumeric()) {
                found = Some(lower[start..index].trim_end_matches('.').to_string());
            }
            continue;
        }
        index += 1;
    }
    found.filter(|value| !value.is_empty())
}

pub fn looks_like_vision(name: &str) -> bool {
    let padded = format!("-{}-", name.to_ascii_lowercase())
        .replace(['_', '.'], "-")
        .replace("--", "-");
    [
        "-vl-",
        "-vision-",
        "-llava-",
        "-minicpm-",
        "-pixtral-",
        "-moondream-",
    ]
    .iter()
    .any(|token| padded.contains(token))
}

pub fn fit_local_models(
    models: &mut [CatalogModel],
    projectors: &[String],
    vram_bytes: u64,
    overrides: &std::collections::HashMap<String, u32>,
) {
    fit_local_models_with_quant(
        models,
        projectors,
        vram_bytes,
        overrides,
        &std::collections::HashMap::new(),
    );
}

pub fn fit_local_models_with_quant(
    models: &mut [CatalogModel],
    projectors: &[String],
    vram_bytes: u64,
    overrides: &std::collections::HashMap<String, u32>,
    kv_overrides: &std::collections::HashMap<String, String>,
) {
    for model in models
        .iter_mut()
        .filter(|model| model.provider == ProviderId::Local)
    {
        let Some(path) = model.path.clone() else {
            continue;
        };
        if model.tags.iter().any(|tag| tag == "Vision projector") {
            continue;
        }
        model.mmproj_path = pair_mmproj(&path, projectors);
        if model.mmproj_path.is_some() && !model.tags.iter().any(|tag| tag == "Sees images") {
            model.tags.insert(0, "Sees images".into());
        }
        if model.mmproj_path.is_some() && !model.tags.iter().any(|tag| tag == "Vision add-on") {
            model.tags.push("Vision add-on".into());
        }
        let bytes = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        let meta = read_gguf_meta(Path::new(&path)).unwrap_or(crate::gguf::GgufMeta {
            architecture: None,
            context_length: None,
            block_count: None,
            embedding_length: None,
            head_count: None,
            head_count_kv: None,
            has_chat_template: false,
        });
        let ceiling = context_ceiling(meta.context_length);
        let auto = suggest_context(bytes, &meta, vram_bytes).min(ceiling);
        let q8_max = crate::smart_context::suggest_context_q8(bytes, &meta, vram_bytes)
            .min(ceiling)
            .max(auto);
        let chosen = overrides
            .get(&model.id)
            .copied()
            .map(|value| clamp_context_step(value, ceiling))
            .unwrap_or(auto);
        let explicit_kv = kv_overrides
            .get(&model.id)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        model.context_auto = auto;
        model.context_q8_max = q8_max;
        model.context_max = ceiling;
        model.context_limit = chosen;
        model.kv_quant = if explicit_kv == "q8_0" || chosen > auto {
            "q8_0".into()
        } else {
            String::new()
        };
    }
    let used: Vec<String> = models
        .iter()
        .filter_map(|model| model.mmproj_path.clone())
        .collect();
    for model in models.iter_mut().filter(|model| {
        model.provider == ProviderId::Local
            && model.tags.iter().any(|tag| tag == "Vision projector")
    }) {
        let paired = model
            .path
            .as_ref()
            .is_some_and(|path| used.iter().any(|item| item == path));
        model
            .tags
            .retain(|tag| tag != "Paired projector" && tag != "Unmatched projector");
        model.tags.push(if paired {
            "Paired projector".into()
        } else {
            "Unmatched projector".into()
        });
    }
}

fn stem_key(name: &str) -> String {
    let mut text = name.to_ascii_lowercase();
    if let Some(stripped) = text.strip_suffix(".gguf") {
        text = stripped.to_string();
    }
    for token in ["mmproj-", "mmproj_", "-mmproj", "_mmproj", "mmproj"] {
        text = text.replace(token, "");
    }
    for quant in [
        "q8_0", "q6_k", "q5_k_m", "q5_k_s", "q5_0", "q4_k_m", "q4_k_s", "q4_0", "q3_k_m", "iq4_xs",
        "f16", "f32", "bf16",
    ] {
        text = text.replace(quant, "");
    }
    text.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect()
}

fn shared_prefix(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

pub fn loaded_ids(models: &[LoadedModel]) -> Vec<String> {
    models
        .iter()
        .filter(|model| matches!(model.status.as_str(), "loaded" | "sleeping" | "loading"))
        .map(|model| model.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::model_tags;

    #[test]
    fn tags_follow_capabilities_name_and_size() {
        let tags = model_tags(
            "qwen2.5-coder:7b",
            4_000_000_000,
            &["completion".into(), "tools".into(), "thinking".into()],
            false,
        );
        assert!(tags.contains(&"Agent/tools".into()));
        assert!(tags.contains(&"Coding".into()));
        assert!(tags.contains(&"Reasoning".into()));
        assert!(tags.contains(&"Small and fast".into()));
        let embed = model_tags(
            "nomic-embed-text",
            200_000_000,
            &["embedding".into()],
            false,
        );
        assert_eq!(
            embed,
            vec!["Small and fast".to_string(), "Embedding".to_string()]
        );
        let vision = model_tags(
            "llava:7b",
            5_000_000_000,
            &["vision".into(), "completion".into()],
            false,
        );
        assert!(vision.contains(&"Sees images".into()));
    }

    use super::*;

    #[test]
    fn groups_local_files_by_family_and_skips_mmproj() {
        let dir = std::env::temp_dir().join(format!("cllm-models-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Qwen2.5-7B-Instruct-Q5_K_M.gguf"), b"gguf").unwrap();
        fs::write(dir.join("mmproj-qwen.gguf"), b"gguf").unwrap();
        fs::write(dir.join("notes.txt"), b"nope").unwrap();
        let models = scan_gguf_dir(&dir);
        let _ = fs::remove_dir_all(&dir);
        let chat: Vec<_> = models.iter().filter(|model| model.chat_capable).collect();
        assert_eq!(chat.len(), 1);
        assert_eq!(chat[0].family, "Qwen");
        assert_eq!(chat[0].provider, ProviderId::Local);
        assert!(models.iter().any(|model| {
            model.tags.iter().any(|tag| tag == "Vision projector") && !model.chat_capable
        }));
    }

    #[test]
    fn router_unload_list_ignores_unloaded_models() {
        let body = serde_json::json!({
            "data": [
                {"id": "a.gguf", "status": {"value": "loaded"}, "memory": {"effective": {"n_ctx": 8192}}},
                {"id": "b.gguf", "status": {"value": "unloaded"}},
                {"id": "c.gguf", "status": {"value": "sleeping"}}
            ]
        });
        let parsed = parse_router_models(&body);
        assert_eq!(
            loaded_ids(&parsed),
            vec!["a.gguf".to_string(), "c.gguf".to_string()]
        );
        assert_eq!(parsed[0].context_limit, Some(8192));
    }

    #[test]
    fn openrouter_refresh_prefers_known_families() {
        let ids = vec![
            "some-lab/tiny".into(),
            "openai/gpt-4.1".into(),
            "anthropic/claude-sonnet-4.5".into(),
        ];
        let picked = select_model_ids(ProviderId::Openrouter, ids);
        assert_eq!(picked[0], "anthropic/claude-sonnet-4.5");
        assert!(picked.iter().any(|id| id.starts_with("openai/")));
    }

    #[test]
    fn extra_folder_is_scanned_in_place_and_lu_config_is_found() {
        let root = std::env::temp_dir().join(format!("cllm-folders-{}", uuid::Uuid::new_v4()));
        let app = root.join("app-models");
        let extra = root.join("other");
        let lu = root.join("Roaming");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(extra.join("nested")).unwrap();
        std::fs::create_dir_all(lu.join("Locally Uncensored").join("models")).unwrap();
        std::fs::write(app.join("llama.gguf"), b"gguf").unwrap();
        std::fs::write(extra.join("nested").join("qwen.gguf"), b"gguf").unwrap();
        std::fs::write(
            lu.join("Locally Uncensored")
                .join("models")
                .join("phi.gguf"),
            b"gguf",
        )
        .unwrap();
        let models = scan_all_model_dirs(&app, &[extra.display().to_string()]);
        assert!(models
            .iter()
            .any(|model| model.id == "llama.gguf" && model.source_label == "App folder"));
        assert!(models.iter().any(|model| model
            .path
            .as_deref()
            .unwrap_or("")
            .contains("qwen.gguf")));
        let preset = root.join("preset.ini");
        write_models_preset(&preset, &models, 8192, 99).unwrap();
        let text = std::fs::read_to_string(&preset).unwrap();
        assert!(text.contains("qwen.gguf"));
        assert!(!text.to_lowercase().contains("comfyui"));
        assert_eq!(
            detect_lu_model_folder(&lu).as_deref(),
            Some(
                lu.join("Locally Uncensored")
                    .join("models")
                    .to_str()
                    .unwrap()
            )
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nine_b_q4_on_12gb_lands_near_32k() {
        let meta = crate::gguf::GgufMeta {
            architecture: Some("llama".into()),
            context_length: Some(131_072),
            block_count: Some(32),
            embedding_length: Some(4096),
            head_count: Some(32),
            head_count_kv: Some(8),
            has_chat_template: true,
        };
        assert_eq!(
            suggest_context(5_500_000_000, &meta, 12 * 1024 * 1024 * 1024),
            32_768
        );
    }

    #[test]
    fn mmproj_matches_the_model_beside_it() {
        let model = r"D:\models\Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf";
        let projector = r"D:\models\mmproj-Qwen2.5-VL-7B-Instruct-f16.gguf";
        let other = r"D:\models\mmproj-unrelated-f16.gguf";
        assert_eq!(
            pair_mmproj(model, &[other.into(), projector.into()]).as_deref(),
            Some(projector)
        );
        assert!(looks_like_vision(model));
        assert!(!looks_like_vision("Qwen2.5-7B-Instruct-Q4_K_M.gguf"));
        let nine = r"D:\models\Qwen3.5-9B.Q4_K_M.gguf";
        let twenty_seven = r"D:\models\mmproj-Qwen3.5-27B-Q8_0.gguf";
        assert!(pair_mmproj(nine, &[twenty_seven.into()]).is_none());
        let gemma = "gemma-4-12B-agentic-fable5-composer2.5-v2-3.5x-tau2.Q4_K_M.gguf";
        let gemma_path = format!(r"D:\models\{gemma}");
        let gemma_mm =
            r"D:\models\gemma-4-12B-agentic-fable5-composer2.5-v2-3.5x-tau2.BF16-mmproj.gguf";
        assert_eq!(
            pair_mmproj(&gemma_path, &[twenty_seven.into(), gemma_mm.into()]).as_deref(),
            Some(gemma_mm)
        );
        assert!(is_chat_gguf(Some("gemma4"), gemma, true));
        assert!(is_chat_gguf(None, gemma, false));
        let tags = model_tags(gemma, 6_870_000_000, &[], false);
        assert!(!tags.iter().any(|tag| tag == "Embedding"));
        assert!(!is_chat_gguf(
            Some("clip"),
            "mmproj-Qwen3.5-27B-Q8_0.gguf",
            false
        ));
    }

    #[test]
    fn split_gguf_is_one_model_and_incomplete_when_a_part_is_missing() {
        let dir = std::env::temp_dir().join(format!("cllm-shards-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Q8-MTP-00001-of-00005.gguf"), b"gguf").unwrap();
        fs::write(dir.join("Q8-MTP-00002-of-00005.gguf"), b"gguf").unwrap();
        let models = scan_gguf_dir(&dir);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "Q8-MTP.gguf");
        assert!(models[0].tags.iter().any(|tag| tag == "Incomplete file"));
        assert_eq!(models[0].size_bytes, 8);
    }

    #[test]
    fn chatterbox_is_not_a_chat_model_and_stays_out_of_the_llama_preset() {
        assert!(is_chat_gguf(
            Some("qwen35"),
            "Qwen3.5-9B.Q4_K_M.gguf",
            false
        ));
        assert!(!is_chat_gguf(
            Some("chatterbox"),
            "chatterbox-q8_0.gguf",
            false
        ));
        assert!(!is_chat_gguf(None, "chatterbox-q8_0.gguf", false));
        let root = std::env::temp_dir().join(format!("cllm-chat-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Qwen3.5-9B.Q4_K_M.gguf"), b"gguf").unwrap();
        std::fs::write(root.join("chatterbox-q8_0.gguf"), b"gguf").unwrap();
        let models = scan_gguf_dir(&root);
        let chatter = models
            .iter()
            .find(|model| model.name.contains("chatterbox"))
            .unwrap();
        assert!(!chatter.chat_capable);
        assert!(chatter.tags.iter().any(|tag| tag == "Not a chat model"));
        let raw = "llama_model_load: error loading model: tensor blk.7.ffn_gate.weight data is not within the file bounds, model is corrupted or incomplete\ntensor([[1, 2]])";
        assert!(incomplete_model_error(raw));
        let shown = model_error_text(raw);
        assert!(shown.starts_with(INCOMPLETE_MODEL));
        assert!(shown.contains("<details-log>"));
        assert!(!model_error_summary(raw).contains("tensor"));
        let qwen = models
            .iter()
            .find(|model| model.name.contains("Qwen"))
            .unwrap();
        assert!(qwen.chat_capable);
        let preset = root.join("preset.ini");
        write_models_preset(&preset, &models, 8192, 99).unwrap();
        let text = std::fs::read_to_string(&preset).unwrap();
        assert!(text.contains("Qwen3.5-9B.Q4_K_M.gguf"));
        assert!(!text.contains("chatterbox"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nemotron_embed_is_not_chat_even_with_mistral_arch_and_mmproj_pairs_across_subfolders() {
        assert!(!is_chat_gguf(
            Some("mistral3"),
            "nemotron-3-embed-1b-q4_k_m.gguf",
            false
        ));
        assert!(!is_chat_gguf(
            Some("nemotron"),
            "nemotron-3-embed-1b-q4_k_m.gguf",
            true
        ));
        assert_eq!(family_from_filename("nemotron-3-embed-1b-q4_k_m.gguf"), "Nemotron");
        let tags = model_tags("nemotron-3-embed-1b-q4_k_m.gguf", 750_000_000, &[], false);
        assert!(tags.iter().any(|tag| tag == "Embedding"));

        let chat_model = r"C:\models\chat\Agents-A1-4B-Q4_K_M.gguf";
        let vision_mmproj = r"C:\models\vision\Agents-A1-4B-mmproj.gguf";
        assert_eq!(
            pair_mmproj(chat_model, &[vision_mmproj.into()]).as_deref(),
            Some(vision_mmproj)
        );
    }
}
