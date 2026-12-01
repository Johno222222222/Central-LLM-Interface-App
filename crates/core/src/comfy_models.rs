//! One ComfyUI models root, discovered from Desktop's shared folder.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const MODEL_EXT: &[&str] = &[".safetensors", ".ckpt", ".pt", ".pth", ".bin", ".gguf"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HfCacheRepo {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HfCacheView {
    pub path: String,
    pub bytes: u64,
    pub repos: Vec<HfCacheRepo>,
}

/// Prefer an explicit folder, then ComfyUI Desktop's shared models directory,
/// then a path named in extra_model_paths.yaml or a Desktop config, then a
/// parent of the old per-category settings, then `{install}/models`.
pub fn resolve_comfy_models_root(install: &Path, configured: &str, legacy_dirs: &[String]) -> String {
    let configured = configured.trim();
    if !configured.is_empty() && Path::new(configured).is_dir() {
        return configured.to_string();
    }
    if let Some(shared) = find_shared_models(install) {
        return shared.display().to_string();
    }
    if let Some(from_config) = find_config_models(install) {
        return from_config.display().to_string();
    }
    if let Some(parent) = legacy_models_parent(legacy_dirs) {
        return parent;
    }
    install.join("models").display().to_string()
}

pub fn huggingface_cache_dir() -> PathBuf {
    if let Ok(path) = std::env::var("HUGGINGFACE_HUB_CACHE") {
        let path = PathBuf::from(path);
        if !path.as_os_str().is_empty() {
            return path;
        }
    }
    if let Ok(path) = std::env::var("HF_HOME") {
        let path = PathBuf::from(path);
        if !path.as_os_str().is_empty() {
            return path.join("hub");
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default();
    PathBuf::from(home)
        .join(".cache")
        .join("huggingface")
        .join("hub")
}

/// Read-only sizes for the Hugging Face hub cache. This app does not download
/// those blobs and does not delete them.
pub fn read_hf_cache(path: &Path) -> HfCacheView {
    let mut repos = Vec::new();
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let child = entry.path();
            if !child.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let bytes = dir_bytes(&child);
            repos.push(HfCacheRepo { name, bytes });
        }
    }
    repos.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let bytes = repos.iter().map(|repo| repo.bytes).sum();
    HfCacheView {
        path: path.display().to_string(),
        bytes,
        repos,
    }
}

pub fn is_placeholder_weight(name: &str, size_bytes: u64) -> bool {
    if size_bytes == 0 {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.starts_with("put_") && lower.contains("here")
}

fn find_shared_models(install: &Path) -> Option<PathBuf> {
    let mut cursor = Some(install);
    for _ in 0..6 {
        let Some(current) = cursor else {
            break;
        };
        let candidate = current.join("ComfyUI-Shared").join("models");
        if candidate.is_dir() {
            return Some(candidate);
        }
        cursor = current.parent();
    }
    None
}

fn find_config_models(install: &Path) -> Option<PathBuf> {
    let mut files = vec![
        install.join("extra_model_paths.yaml"),
        install.join("extra_model_paths.yml"),
        install.join("user").join("extra_model_paths.yaml"),
        install.join("user").join("default").join("extra_model_paths.yaml"),
    ];
    let mut cursor = Some(install);
    for _ in 0..6 {
        let Some(current) = cursor else {
            break;
        };
        files.push(current.join("extra_model_paths.yaml"));
        files.push(current.join("extra_model_paths.yml"));
        cursor = current.parent();
    }
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        if let Some(found) = models_dir_from_config_text(&text) {
            return Some(found);
        }
    }
    None
}

fn models_dir_from_config_text(text: &str) -> Option<PathBuf> {
    for base in base_paths_in_text(text) {
        let path = PathBuf::from(&base);
        let nested = path.join("models");
        if nested.is_dir() {
            return Some(nested);
        }
        if path.is_dir() && path.file_name().and_then(|name| name.to_str()) == Some("models") {
            return Some(path);
        }
    }
    None
}

fn base_paths_in_text(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches('-').trim();
        let value = trimmed
            .strip_prefix("base_path:")
            .or_else(|| trimmed.strip_prefix("\"base_path\"").and_then(|rest| rest.trim().strip_prefix(':')))
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let Some(value) = value else {
            continue;
        };
        let value = value.trim_matches(|ch| matches!(ch, '"' | '\'' | ',')).trim();
        if !value.is_empty() {
            found.push(value.to_string());
        }
    }
    found
}

fn legacy_models_parent(legacy_dirs: &[String]) -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    for dir in legacy_dirs {
        let dir = dir.trim();
        if dir.is_empty() {
            continue;
        }
        let path = Path::new(dir);
        let parent = path.parent()?;
        if !parent.is_dir() {
            continue;
        }
        let bytes = real_model_bytes(parent);
        if bytes == 0 {
            continue;
        }
        if best.as_ref().is_none_or(|(size, _)| bytes > *size) {
            best = Some((bytes, parent.display().to_string()));
        }
    }
    best.map(|(_, path)| path)
}

fn real_model_bytes(dir: &Path) -> u64 {
    fn walk(dir: &Path, depth: u32, total: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth > 0 {
                    walk(&path, depth - 1, total);
                }
                continue;
            }
            let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
                continue;
            };
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            if is_model_file(name) && !is_placeholder_weight(name, size) {
                *total = total.saturating_add(size);
            }
        }
    }
    let mut total = 0;
    walk(dir, 4, &mut total);
    total
}

fn is_model_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    MODEL_EXT.iter().any(|ext| lower.ends_with(ext))
}

fn dir_bytes(dir: &Path) -> u64 {
    fn walk(dir: &Path, total: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, total);
            } else {
                *total = total.saturating_add(entry.metadata().map(|meta| meta.len()).unwrap_or(0));
            }
        }
    }
    let mut total = 0;
    walk(dir, &mut total);
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "cllm-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn shared_models_win_over_the_install_folder_and_old_category_paths() {
        let root = scratch("comfy-root");
        let desktop = root.join("Comfy-Desktop");
        let install = desktop
            .join("ComfyUI-Installs")
            .join("ComfyUI")
            .join("ComfyUI");
        let shared = desktop.join("ComfyUI-Shared").join("models").join("vae");
        let install_models = install.join("models").join("checkpoints");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&install_models).unwrap();
        fs::write(shared.join("real.safetensors"), b"weights").unwrap();
        fs::write(install_models.join("put_checkpoints_here"), b"").unwrap();
        let legacy = install_models.display().to_string();
        let resolved = resolve_comfy_models_root(&install, "", &[legacy]);
        assert_eq!(
            resolved,
            desktop.join("ComfyUI-Shared").join("models").display().to_string()
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn yaml_base_path_is_used_when_there_is_no_shared_folder() {
        let root = scratch("comfy-yaml");
        let install = root.join("ComfyUI");
        fs::create_dir_all(install.join("user")).unwrap();
        let models = root.join("custom").join("models").join("text_encoders");
        fs::create_dir_all(&models).unwrap();
        fs::write(models.join("clip.safetensors"), b"abc").unwrap();
        let yaml = format!("desktop:\n  base_path: {}\n", root.join("custom").display());
        fs::write(install.join("extra_model_paths.yaml"), yaml).unwrap();
        let resolved = resolve_comfy_models_root(&install, "", &[]);
        assert_eq!(resolved, root.join("custom").join("models").display().to_string());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_old_category_folder_migrates_to_its_models_parent() {
        let root = scratch("comfy-legacy");
        let install = root.join("install");
        let models = root.join("models");
        fs::create_dir_all(install.join("models")).unwrap();
        fs::create_dir_all(models.join("loras")).unwrap();
        fs::write(models.join("loras").join("style.safetensors"), b"lora").unwrap();
        let legacy = models.join("loras").display().to_string();
        let resolved = resolve_comfy_models_root(&install, "", &[legacy]);
        assert_eq!(resolved, models.display().to_string());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_chosen_folder_overrides_detection() {
        let root = scratch("comfy-chosen");
        let chosen = root.join("picked");
        fs::create_dir_all(chosen.join("vae")).unwrap();
        let resolved = resolve_comfy_models_root(&root.join("missing"), &chosen.display().to_string(), &[]);
        assert_eq!(resolved, chosen.display().to_string());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hf_cache_is_read_only_and_sums_repo_sizes() {
        let root = scratch("hf-cache");
        let repo = root.join("models--meta--llama");
        fs::create_dir_all(repo.join("blobs")).unwrap();
        fs::write(repo.join("blobs").join("a"), vec![1u8; 8]).unwrap();
        let view = read_hf_cache(&root);
        assert_eq!(view.repos.len(), 1);
        assert_eq!(view.bytes, 8);
        assert!(root.join("models--meta--llama").is_dir());
        let _ = fs::remove_dir_all(&root);
    }
}
