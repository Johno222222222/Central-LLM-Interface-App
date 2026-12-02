//! Move chat GGUFs out of Locally Uncensored folders into the app models folder.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlannedFile {
    pub from: String,
    pub to: String,
    pub bytes: u64,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderSize {
    pub path: String,
    pub bytes: u64,
}

pub fn gguf_kind(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.contains("mmproj") || lower.contains("clip") {
        "vision"
    } else if crate::embedding_filename(&lower) || lower.contains("nomic") {
        "embedding"
    } else if lower.contains("chatterbox") || lower.contains("tts") || lower.contains("whisper") {
        "voice"
    } else {
        "chat"
    }
}

/// Idempotently sort loose `.gguf` files in the root of `models_dir` into
/// `chat/`, `vision/`, `embedding/`, and `voice/` subfolders using same-drive `fs::rename`.
pub fn organize_app_models_dir(models_dir: &Path) -> Result<Vec<PlannedFile>, String> {
    let Ok(entries) = fs::read_dir(models_dir) else {
        return Ok(Vec::new());
    };
    let mut moved = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".gguf") {
            continue;
        }
        let kind = gguf_kind(name);
        let dest_dir = models_dir.join(kind);
        let dest = dest_dir.join(name);
        if dest.exists() {
            continue;
        }
        fs::create_dir_all(&dest_dir).map_err(|error| error.to_string())?;
        let bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        if fs::rename(&path, &dest).is_err() {
            fs::copy(&path, &dest).map_err(|error| error.to_string())?;
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        moved.push(PlannedFile {
            from: path.display().to_string(),
            to: dest.display().to_string(),
            bytes,
            kind: kind.into(),
        });
    }
    Ok(moved)
}

/// Remove non-GGUF Ollama blob store directories from `extra_model_dirs`
/// since Ollama models are already read directly via `/api/tags`.
pub fn clean_extra_model_dirs(extra: &[String]) -> Vec<String> {
    extra
        .iter()
        .filter(|dir| {
            let n = norm(dir);
            !n.ends_with("/appdata/local/ollama")
                && !n.ends_with("/.ollama/models")
                && !n.ends_with("/ollama/models")
        })
        .cloned()
        .collect()
}

pub fn inventory(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

fn walk(dir: &Path, files: &mut Vec<(PathBuf, u64)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, files);
            continue;
        }
        let name = path.file_name().and_then(|item| item.to_str()).unwrap_or("");
        if name.to_ascii_lowercase().ends_with(".gguf") {
            let bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            files.push((path, bytes));
        }
    }
}

pub fn plan_move(files: &[(PathBuf, u64)], dest_root: &Path) -> Vec<PlannedFile> {
    let mut planned = Vec::new();
    for (path, bytes) in files {
        let name = path
            .file_name()
            .and_then(|item| item.to_str())
            .unwrap_or("model.gguf");
        let kind = gguf_kind(name);
        let mut target = dest_root.join(kind).join(name);
        let mut suffix = 2u32;
        while planned.iter().any(|item: &PlannedFile| item.to == target.display().to_string())
            || target.exists()
        {
            let stem = Path::new(name).file_stem().and_then(|item| item.to_str()).unwrap_or("model");
            target = dest_root.join(kind).join(format!("{stem}-{suffix}.gguf"));
            suffix += 1;
        }
        planned.push(PlannedFile {
            from: path.display().to_string(),
            to: target.display().to_string(),
            bytes: *bytes,
            kind: kind.into(),
        });
    }
    planned
}

/// Rename each file into the app folder. The source is gone afterwards.
/// This does not delete the leftover folders.
pub fn apply_move(plan: &[PlannedFile]) -> Result<(), String> {
    for item in plan {
        let from = PathBuf::from(&item.from);
        let to = PathBuf::from(&item.to);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        if fs::rename(&from, &to).is_err() {
            fs::copy(&from, &to).map_err(|error| error.to_string())?;
            fs::remove_file(&from).map_err(|error| error.to_string())?;
        }
        if from.exists() {
            return Err(format!("{} is still in the old folder.", item.from));
        }
    }
    Ok(())
}

pub fn without_sources(extra: &[String], moved_from: &[String]) -> Vec<String> {
    extra
        .iter()
        .filter(|dir| {
        let normalized = norm(dir);
        !moved_from.iter().any(|file| {
            let file_norm = norm(file);
            let parent = Path::new(file)
                .parent()
                .map(|path| norm(&path.display().to_string()))
                .unwrap_or_default();
            file_norm == normalized
                || file_norm.starts_with(&format!("{normalized}/"))
                || (!parent.is_empty() && (parent == normalized || parent.starts_with(&format!("{normalized}/"))))
        })
        })
        .cloned()
        .collect()
}

pub fn leftovers(roots: &[PathBuf]) -> Vec<FolderSize> {
    roots
        .iter()
        .filter(|path| path.exists())
        .map(|path| FolderSize {
            path: path.display().to_string(),
            bytes: folder_bytes(path),
        })
        .collect()
}

pub fn folder_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            if child.is_dir() {
                stack.push(child);
            } else {
                total += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// Removes the listed folders. Call this only after a separate confirmation.
pub fn delete_folders(paths: &[PathBuf]) -> Result<(), String> {
    for path in paths {
        if path.exists() {
            fs::remove_dir_all(path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn norm(path: &str) -> String {
    path.replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_move_by_type_and_the_old_folder_is_left_for_a_separate_delete() {
        let root = std::env::temp_dir().join(format!("lu-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let lu = root.join("Locally Uncensored").join("models");
        let app = root.join("app-models");
        fs::create_dir_all(&lu).unwrap();
        fs::write(lu.join("qwen.gguf"), b"chat-weights").unwrap();
        fs::write(lu.join("mmproj-qwen.gguf"), b"vision").unwrap();
        fs::write(root.join("ComfyUI").join("models").join("keep.gguf"), b"stay").ok();
        let files = inventory(&lu);
        assert_eq!(files.len(), 2);
        let plan = plan_move(&files, &app);
        assert!(plan.iter().any(|item| item.kind == "chat" && item.bytes == 12));
        assert!(plan.iter().any(|item| item.kind == "vision"));
        apply_move(&plan).unwrap();
        assert!(!lu.join("qwen.gguf").exists());
        assert!(app.join("chat").join("qwen.gguf").exists());
        assert!(lu.exists(), "the empty LU folder stays until a separate delete");
        let extra = without_sources(
            &[lu.display().to_string(), root.join("other").display().to_string()],
            &plan.iter().map(|item| item.from.clone()).collect::<Vec<_>>(),
        );
        assert_eq!(extra.len(), 1);
        assert!(extra[0].contains("other"));
        let left = leftovers(&[lu.clone()]);
        assert_eq!(left[0].bytes, 0);
        delete_folders(&[lu.clone()]).unwrap();
        assert!(!lu.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn organize_app_models_dir_sorts_root_ggufs_idempotently_and_cleans_ollama_dir() {
        let root = std::env::temp_dir().join(format!("app-sort-{}", uuid::Uuid::new_v4()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("Qwen3.5-9B.Q4_K_M.gguf"), b"chat").unwrap();
        fs::write(root.join("Agents-A1-4B-mmproj.gguf"), b"vision").unwrap();
        fs::write(root.join("nemotron-3-embed-1b-q4_k_m.gguf"), b"embed").unwrap();

        let first = organize_app_models_dir(&root).unwrap();
        assert_eq!(first.len(), 3);
        assert!(root.join("chat").join("Qwen3.5-9B.Q4_K_M.gguf").is_file());
        assert!(root.join("vision").join("Agents-A1-4B-mmproj.gguf").is_file());
        assert!(root.join("embedding").join("nemotron-3-embed-1b-q4_k_m.gguf").is_file());

        let second = organize_app_models_dir(&root).unwrap();
        assert!(second.is_empty());

        let cleaned = clean_extra_model_dirs(&[
            r"C:\Users\borna\AppData\Local\Ollama".into(),
            r"D:\CustomGGUFs".into(),
        ]);
        assert_eq!(cleaned, vec![r"D:\CustomGGUFs".to_string()]);
        let _ = fs::remove_dir_all(&root);
    }
}
