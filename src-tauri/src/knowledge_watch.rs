//! Background incremental Knowledge Base folder watcher.
//! Polls watched folders every 45 seconds when the local GPU is idle and re-indexes
//! only files whose modification timestamp changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use tauri::{AppHandle, Manager};

use crate::helpers::embed_texts;
use crate::studio::{collect_files_capped, read_chunks};
use crate::AppState;

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        loop {
            sync_watched_collections(&app).await;
            tokio::time::sleep(Duration::from_secs(45)).await;
        }
    });
}

async fn sync_watched_collections(app: &AppHandle) {
    let state = app.state::<AppState>();
    if crate::is_local_gpu_busy(&state) {
        return;
    }
    let (settings, collections) = {
        let Ok(store) = state.store.lock() else {
            return;
        };
        let Ok(settings) = store.get_settings() else {
            return;
        };
        let Ok(cols) = store.list_collections() else {
            return;
        };
        (settings, cols)
    };

    for col in collections {
        if col.watched_paths.is_empty() {
            continue;
        }
        if crate::is_local_gpu_busy(&state) {
            break;
        }
        let existing_chunks = {
            let Ok(store) = state.store.lock() else {
                continue;
            };
            store.list_chunks(&col.id).unwrap_or_default()
        };
        let mut known_mtime: HashMap<String, u64> = HashMap::new();
        for chunk in &existing_chunks {
            let entry = known_mtime.entry(chunk.path.clone()).or_insert(0);
            if chunk.file_mtime > *entry {
                *entry = chunk.file_mtime;
            }
        }

        let mut disk_files: Vec<PathBuf> = Vec::new();
        for folder in &col.watched_paths {
            let root = Path::new(folder);
            if root.exists() {
                collect_files_capped(root, &mut disk_files, 250, 0);
            }
        }

        let mut changed_paths: Vec<String> = Vec::new();
        for file in &disk_files {
            let mtime = std::fs::metadata(file)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let key = file.display().to_string();
            if known_mtime.get(&key).copied().unwrap_or(0) != mtime {
                changed_paths.push(key);
            }
        }
        if changed_paths.is_empty() {
            continue;
        }

        let Ok(mut fresh) = read_chunks(&col.id, &changed_paths) else {
            continue;
        };
        if !fresh.is_empty() {
            let texts: Vec<String> = fresh.iter().map(|c| c.text.clone()).collect();
            if let Some(vectors) = embed_texts(app, &state.client, &settings, &texts).await {
                if vectors.len() == fresh.len() {
                    for (chunk, vec) in fresh.iter_mut().zip(vectors) {
                        chunk.embedding = vec;
                    }
                }
            }
        }
        let changed_set: std::collections::HashSet<&str> =
            changed_paths.iter().map(String::as_str).collect();
        let mut merged: Vec<central_llm_core::KbChunk> = existing_chunks
            .into_iter()
            .filter(|chunk| !changed_set.contains(chunk.path.as_str()))
            .collect();
        merged.extend(fresh);
        if let Ok(store) = state.store.lock() {
            let _ = store.replace_chunks(&col.id, &merged);
        }
    }
}
