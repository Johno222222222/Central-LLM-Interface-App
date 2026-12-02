//! One-click .zip Backup (online SQLite VACUUM INTO + workflows + presets, never exporting keychain keys)
//! and validated Restore with automatic .bak rollback.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use central_llm_core::{AppSettings, Store};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::AppState;

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
    pub path: String,
    pub bytes: u64,
    pub file_count: usize,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSummary {
    pub backup_path: String,
    pub rollback_path: String,
    pub restored_workflows: usize,
}

#[tauri::command]
pub fn create_backup(state: State<AppState>, path: String) -> Result<BackupSummary, String> {
    let dest = PathBuf::from(path.trim());
    if path.trim().is_empty() {
        return Err("Choose where to save the backup zip.".into());
    }
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    create_backup_zip(&store, &state.data_dir, &dest)
}

#[tauri::command]
pub fn restore_backup(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<RestoreSummary, String> {
    let zip_path = PathBuf::from(path.trim());
    if !zip_path.is_file() {
        return Err("Choose an existing backup .zip file.".into());
    }
    let defaults = AppSettings::fresh(
        state.data_dir.join("models").display().to_string(),
        state.data_dir.join("outputs").display().to_string(),
    );
    let mut store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    let summary = restore_backup_into_store(&mut store, &state.data_dir, &zip_path, &defaults)?;
    drop(store);
    let _ = app.emit("settings-changed", ());
    Ok(summary)
}

pub fn create_backup_zip(
    store: &Store,
    data_dir: &Path,
    zip_path: &Path,
) -> Result<BackupSummary, String> {
    if let Some(parent) = zip_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
    }
    let created_at = central_llm_core::now_stamp();
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let snapshot = std::env::temp_dir().join(format!(
        "cllm-backup-{}-{stamp}.db",
        std::process::id()
    ));
    store
        .backup_to(&snapshot)
        .map_err(|error| format!("Could not snapshot the database. {error}"))?;

    let tmp_zip = zip_path.with_extension("zip.part");
    let write_result = (|| -> Result<usize, String> {
        let file = File::create(&tmp_zip).map_err(|error| error.to_string())?;
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut included_files: Vec<String> = Vec::new();

        // 1. Online SQLite snapshot
        add_file_to_zip(&mut writer, &snapshot, "studio.db", options)?;
        included_files.push("studio.db".into());

        // 2. Saved ComfyUI workflow JSON graphs
        let workflows_dir = data_dir.join("workflows");
        if workflows_dir.is_dir() {
            add_dir_to_zip(
                &mut writer,
                &workflows_dir,
                "workflows",
                options,
                &mut included_files,
            )?;
        }

        // 3. Optional presets directory or llama models-preset.ini (never model binaries, never API keys)
        let presets_dir = data_dir.join("presets");
        if presets_dir.is_dir() {
            add_dir_to_zip(
                &mut writer,
                &presets_dir,
                "presets",
                options,
                &mut included_files,
            )?;
        }
        let preset_ini = data_dir.join("models-preset.ini");
        if preset_ini.is_file() {
            add_file_to_zip(&mut writer, &preset_ini, "models-preset.ini", options)?;
            included_files.push("models-preset.ini".into());
        }

        // 4. Manifest
        let manifest = serde_json::json!({
            "formatVersion": 1,
            "appVersion": env!("CARGO_PKG_VERSION"),
            "createdAt": created_at,
            "excludesApiKeys": true,
            "files": included_files,
        });
        let manifest_bytes =
            serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
        writer
            .start_file("manifest.json", options)
            .map_err(|error| error.to_string())?;
        writer
            .write_all(&manifest_bytes)
            .map_err(|error| error.to_string())?;
        writer.finish().map_err(|error| error.to_string())?;
        Ok(included_files.len() + 1)
    })();

    let _ = fs::remove_file(&snapshot);
    let file_count = match write_result {
        Ok(count) => count,
        Err(error) => {
            let _ = fs::remove_file(&tmp_zip);
            return Err(error);
        }
    };
    if zip_path.exists() {
        let _ = fs::remove_file(zip_path);
    }
    fs::rename(&tmp_zip, zip_path).map_err(|error| error.to_string())?;
    let bytes = fs::metadata(zip_path).map(|m| m.len()).unwrap_or(0);
    Ok(BackupSummary {
        path: zip_path.display().to_string(),
        bytes,
        file_count,
        created_at,
    })
}

pub fn restore_backup_into_store(
    store: &mut Store,
    data_dir: &Path,
    zip_path: &Path,
    defaults: &AppSettings,
) -> Result<RestoreSummary, String> {
    let file = File::open(zip_path)
        .map_err(|error| format!("Could not open backup archive. {error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|_| "That file is not a valid .zip backup.".to_string())?;

    let stage_dir = std::env::temp_dir().join(format!(
        "cllm-restore-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    fs::create_dir_all(&stage_dir).map_err(|error| error.to_string())?;

    let extracted = (|| -> Result<(PathBuf, Vec<(String, PathBuf)>), String> {
        let mut staged_db: Option<PathBuf> = None;
        let mut staged_extra: Vec<(String, PathBuf)> = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let raw_name = entry.name().replace('\\', "/");
            let clean_rel = validate_zip_rel_path(&raw_name)?;
            let target = stage_dir.join(&clean_rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|error| error.to_string())?;
            fs::write(&target, &buf).map_err(|error| error.to_string())?;
            let normalized = clean_rel.to_string_lossy().replace('\\', "/");
            if normalized == "studio.db" {
                staged_db = Some(target);
            } else if normalized.starts_with("workflows/")
                || normalized.starts_with("presets/")
                || normalized == "models-preset.ini"
            {
                staged_extra.push((normalized, target));
            }
        }
        let db = staged_db.ok_or_else(|| {
            "That backup zip does not contain studio.db. Nothing was changed.".to_string()
        })?;
        validate_sqlite_file(&db)?;
        Ok((db, staged_extra))
    })();

    let (staged_db, staged_extra) = match extracted {
        Ok(items) => items,
        Err(error) => {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(error);
        }
    };

    let live_db = data_dir.join("studio.db");
    let rollback_path = data_dir.join("studio.db.bak");
    // Flush current live store into rollback snapshot before releasing handle.
    let _ = store.backup_to(&rollback_path);

    // Swap live store temporarily to an in-memory handle so Windows unlocks studio.db for replacement.
    let placeholder =
        Store::open_memory(defaults).map_err(|error| format!("Could not prepare restore. {error}"))?;
    let previous_store = std::mem::replace(store, placeholder);
    drop(previous_store);

    if live_db.exists() && !rollback_path.exists() {
        let _ = fs::copy(&live_db, &rollback_path);
    }
    // Remove WAL/SHM sidecars if present so old WAL cannot corrupt the restored DB.
    let _ = fs::remove_file(data_dir.join("studio.db-wal"));
    let _ = fs::remove_file(data_dir.join("studio.db-shm"));

    if let Err(error) = fs::copy(&staged_db, &live_db) {
        if rollback_path.exists() {
            let _ = fs::copy(&rollback_path, &live_db);
        }
        if let Ok(reopened) = Store::open(&live_db, defaults) {
            *store = reopened;
        }
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(format!("Could not replace studio.db. Rolled back. {error}"));
    }

    match Store::open(&live_db, defaults) {
        Ok(reopened) => {
            *store = reopened;
        }
        Err(error) => {
            if rollback_path.exists() {
                let _ = fs::copy(&rollback_path, &live_db);
            }
            if let Ok(rolled) = Store::open(&live_db, defaults) {
                *store = rolled;
            }
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(format!(
                "Restored database failed to open and was rolled back from studio.db.bak. {error}"
            ));
        }
    }

    let mut restored_workflows = 0usize;
    for (rel, src) in staged_extra {
        let dest = data_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::copy(&src, &dest).is_ok() && rel.starts_with("workflows/") {
            restored_workflows += 1;
        }
    }
    let _ = fs::remove_dir_all(&stage_dir);

    Ok(RestoreSummary {
        backup_path: zip_path.display().to_string(),
        rollback_path: rollback_path.display().to_string(),
        restored_workflows,
    })
}

fn validate_zip_rel_path(name: &str) -> Result<PathBuf, String> {
    let path = Path::new(name);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Backup archive contains an unsafe path ({name}). Restore aborted."
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("Backup archive contains an empty path.".into());
    }
    Ok(clean)
}

fn validate_sqlite_file(path: &Path) -> Result<(), String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header)
        .map_err(|_| "studio.db in the backup is empty or truncated.".to_string())?;
    if &header != SQLITE_MAGIC {
        return Err("studio.db in the backup is not a valid SQLite database.".into());
    }
    let conn = rusqlite::Connection::open(path)
        .map_err(|error| format!("Backup database could not be opened. {error}"))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check;", [], |row| row.get(0))
        .map_err(|error| format!("Backup database integrity check failed. {error}"))?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(format!("Backup database integrity check failed: {integrity}"));
    }
    Ok(())
}

fn add_file_to_zip<W: Write + std::io::Seek>(
    writer: &mut ZipWriter<W>,
    src: &Path,
    zip_name: &str,
    options: SimpleFileOptions,
) -> Result<(), String> {
    let bytes = fs::read(src).map_err(|error| error.to_string())?;
    writer
        .start_file(zip_name, options)
        .map_err(|error| error.to_string())?;
    writer.write_all(&bytes).map_err(|error| error.to_string())?;
    Ok(())
}

fn add_dir_to_zip<W: Write + std::io::Seek>(
    writer: &mut ZipWriter<W>,
    dir: &Path,
    prefix: &str,
    options: SimpleFileOptions,
    included: &mut Vec<String>,
) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        let rel = format!("{prefix}/{name}");
        if path.is_dir() {
            add_dir_to_zip(writer, &path, &rel, options, included)?;
        } else if path.is_file() {
            add_file_to_zip(writer, &path, &rel, options)?;
            included.push(rel);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use central_llm_core::{new_message, Project, ProviderId};

    #[test]
    fn backup_and_restore_roundtrip_creates_bak_and_preserves_data() {
        let dir = std::env::temp_dir().join(format!(
            "cllm-backup-rt-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_millis()
        ));
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("workflows").join("wf1.json"), r#"{"nodes":[]}"#).unwrap();
        let defaults = AppSettings::fresh(
            dir.join("models").display().to_string(),
            dir.join("outputs").display().to_string(),
        );
        let db_path = dir.join("studio.db");
        let mut store = Store::open(&db_path, &defaults).unwrap();

        let chat = store
            .create_chat(ProviderId::Local, "qwen.gguf", 8192)
            .unwrap();
        store
            .insert_message(
                &chat.id,
                &new_message("user", "Backup roundtrip check", Vec::new(), None, None),
            )
            .unwrap();
        store
            .save_project(&Project {
                id: "p1".into(),
                name: "Fantasy RPG".into(),
                description: String::new(),
                workspace: r"C:\Unreal Projects\Fantasy".into(),
                kb_collection_id: String::new(),
                instructions: "Keep GAS clean.".into(),
                comfy_subfolder: "Fantasy".into(),
                created_at: String::new(),
                updated_at: String::new(),
            })
            .unwrap();

        let zip_path = dir.join("backup.zip");
        let summary = create_backup_zip(&store, &dir, &zip_path).unwrap();
        assert!(zip_path.is_file());
        assert!(summary.file_count >= 3); // studio.db + wf1.json + manifest.json

        // Mutate live DB and delete workflow after backup
        store.delete_chat(&chat.id).unwrap();
        store.delete_project("p1").unwrap();
        fs::remove_file(dir.join("workflows").join("wf1.json")).unwrap();
        assert!(store.list_chats().unwrap().is_empty());

        // Restore
        let restored = restore_backup_into_store(&mut store, &dir, &zip_path, &defaults).unwrap();
        assert_eq!(restored.restored_workflows, 1);
        assert!(dir.join("studio.db.bak").is_file());
        assert!(dir.join("workflows").join("wf1.json").is_file());
        assert_eq!(store.list_chats().unwrap().len(), 1);
        assert_eq!(
            store.get_chat(&chat.id).unwrap().messages[0].content,
            "Backup roundtrip check"
        );
        assert_eq!(store.list_projects().unwrap()[0].name, "Fantasy RPG");

        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_rejects_corrupt_db_and_zip_slip_without_touching_live_db() {
        let dir = std::env::temp_dir().join(format!(
            "cllm-backup-bad-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        let defaults = AppSettings::fresh(
            dir.join("models").display().to_string(),
            dir.join("outputs").display().to_string(),
        );
        let mut store = Store::open(&dir.join("studio.db"), &defaults).unwrap();
        let chat = store
            .create_chat(ProviderId::Local, "qwen.gguf", 8192)
            .unwrap();

        // Corrupt SQLite zip
        let bad_zip = dir.join("bad.zip");
        {
            let file = File::create(&bad_zip).unwrap();
            let mut writer = ZipWriter::new(file);
            writer
                .start_file("studio.db", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"not a real sqlite file at all").unwrap();
            writer.finish().unwrap();
        }
        let err = restore_backup_into_store(&mut store, &dir, &bad_zip, &defaults).unwrap_err();
        assert!(err.contains("not a valid SQLite"));
        assert_eq!(store.list_chats().unwrap().len(), 1);
        assert_eq!(store.list_chats().unwrap()[0].id, chat.id);

        // Zip-slip path traversal check
        assert!(validate_zip_rel_path("../evil.txt").is_err());
        assert!(validate_zip_rel_path("workflows/../../evil.json").is_err());

        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }
}
