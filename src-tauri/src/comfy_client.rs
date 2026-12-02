use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use central_llm_core::{
    apply_prompt_overrides, batch_warning, class_types_of_prompt, detect_comfy_shared_dirs,
    folders_from_system_stats, form_from_api_prompt, infer_workflow_sub_mode,
    kind_from_class_types, missing_class_types, missing_model_files, view_ref_from_source,
    view_url, CreateOutput, CreateRun, InputValue, StoredWorkflow, ViewRef,
};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_tungstenite::connect_async;

use crate::runtime::spawn_hidden;
use crate::AppState;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyStatus {
    pub connected: bool,
    pub detail: String,
    pub node_count: u32,
    pub input_dir: String,
    pub output_dir: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateProgress {
    run_id: String,
    status: String,
    value: u32,
    max: u32,
    node: String,
    message: String,
    preview_url: String,
}

#[tauri::command]
pub async fn comfy_status(state: State<'_, AppState>) -> Result<ComfyStatus, String> {
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let origin = comfy_origin(&settings);
    let fallback_folders = detect_comfy_shared_dirs(
        Path::new(&settings.comfy_path),
        &central_llm_core::ComfyFolders {
            input_dir: String::new(),
            output_dir: String::new(),
        },
    );
    match state.client.get(format!("{origin}/system_stats")).send().await {
        Ok(response) if response.status().is_success() => {
            let body = response.text().await.unwrap_or_default();
            let stats = folders_from_system_stats(&body);
            let folders = detect_comfy_shared_dirs(Path::new(&settings.comfy_path), &stats);
            Ok(ComfyStatus {
                connected: true,
                detail: format!("Connected to ComfyUI at {origin}."),
                node_count: 0,
                input_dir: folders.input_dir,
                output_dir: folders.output_dir,
            })
        }
        Ok(response) => Ok(ComfyStatus {
            connected: false,
            detail: format!("ComfyUI answered HTTP {} at {origin}.", response.status()),
            node_count: 0,
            input_dir: fallback_folders.input_dir,
            output_dir: fallback_folders.output_dir,
        }),
        Err(_) => Ok(ComfyStatus {
            connected: false,
            detail: format!("ComfyUI Desktop is not running at {origin}. Start Desktop, then check again. This app does not update or replace that install."),
            node_count: 0,
            input_dir: fallback_folders.input_dir,
            output_dir: fallback_folders.output_dir,
        }),
    }
}

#[tauri::command]
pub async fn import_workflow(app: AppHandle, path: String) -> Result<StoredWorkflow, String> {
    let state = app.state::<AppState>();
    let bytes = std::fs::read(&path).map_err(|_| "Could not read that workflow.".to_string())?;
    let graph: Value =
        serde_json::from_slice(&bytes).map_err(|_| "That file is not JSON.".to_string())?;
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let origin = comfy_origin(&settings);
    let info = fetch_object_info(&state.client, &origin).await;
    let prompt = crate::comfy_frontend::convert_with_frontend(&app, &origin, &graph, &[]).await?;
    let inputs = form_from_api_prompt(&prompt, info.as_ref());
    let class_types = class_types_of_prompt(&prompt);
    let missing = info
        .as_ref()
        .map(|item| missing_class_types(&class_types, item))
        .unwrap_or_default();
    let missing_files = missing_model_files(&inputs);
    let format = if graph.get("nodes").is_some() {
        "ui"
    } else {
        "api"
    };
    let kind = kind_from_class_types(&class_types);
    let id = new_id();
    let dir = state.data_dir.join("workflows");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let graph_path = dir.join(format!("{id}.json"));
    std::fs::write(&graph_path, &bytes).map_err(|error| error.to_string())?;
    let name = Path::new(&path)
        .file_stem()
        .and_then(|item| item.to_str())
        .unwrap_or("Workflow")
        .to_string();
    let sub_mode = infer_workflow_sub_mode(&kind, &name).to_string();
    let workflow = StoredWorkflow {
        id,
        name,
        format: format.into(),
        kind,
        sub_mode,
        tags: Vec::new(),
        inputs,
        outputs: class_types
            .iter()
            .filter_map(|name| {
                let lowered = name.to_ascii_lowercase();
                let kind = if lowered.contains("glb")
                    || lowered.contains("gltf")
                    || lowered.contains("splat")
                    || lowered.contains("spz")
                    || lowered.contains("mesh")
                {
                    "3d"
                } else if lowered.contains("video") {
                    "video"
                } else if lowered.contains("audio") || lowered.contains("music") {
                    "music"
                } else if lowered.contains("saveimage") || lowered.contains("previewimage") {
                    "image"
                } else {
                    return None;
                };
                Some(central_llm_core::WorkflowOutput {
                    node_id: String::new(),
                    kind: kind.into(),
                })
            })
            .collect(),
        missing_nodes: missing,
        missing_files,
        graph_path: graph_path.display().to_string(),
        created_at: central_llm_core::now_stamp(),
        sort_order: state
            .store
            .lock()
            .map_err(|_| "The app is busy.")?
            .next_workflow_order()
            .unwrap_or(0),
    };
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .insert_workflow(&workflow)
        .map_err(|error| error.to_string())?;
    Ok(workflow)
}

#[tauri::command]
pub fn list_workflows(state: State<AppState>) -> Result<Vec<StoredWorkflow>, String> {
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .list_workflows()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_workflow_tags(
    state: State<AppState>,
    id: String,
    tags: Vec<String>,
) -> Result<(), String> {
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .set_workflow_tags(&id, &tags)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_workflow_sub_mode(
    state: State<AppState>,
    id: String,
    sub_mode: String,
) -> Result<(), String> {
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .set_workflow_sub_mode(&id, &sub_mode)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cancel_create_run(state: State<'_, AppState>) -> Result<(), String> {
    state.create_cancel.store(true, Ordering::Relaxed);
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let origin = comfy_origin(&settings);
    let _ = state
        .client
        .post(format!("{origin}/interrupt"))
        .json(&json!({}))
        .timeout(Duration::from_secs(5))
        .send()
        .await;
    Ok(())
}

#[tauri::command]
pub async fn import_workflow_folder(
    app: AppHandle,
    path: String,
) -> Result<Vec<StoredWorkflow>, String> {
    let mut imported = Vec::new();
    let entries =
        std::fs::read_dir(&path).map_err(|_| "Could not read that folder.".to_string())?;
    for entry in entries.flatten() {
        let file = entry.path();
        let is_json = file
            .extension()
            .and_then(|item| item.to_str())
            .is_some_and(|item| item.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }
        match import_workflow(app.clone(), file.display().to_string()).await {
            Ok(workflow) => imported.push(workflow),
            Err(_) => continue,
        }
    }
    if imported.is_empty() {
        return Err("That folder has no ComfyUI workflow JSON files.".into());
    }
    Ok(imported)
}

#[tauri::command]
pub fn move_workflow(state: State<AppState>, id: String, direction: i64) -> Result<(), String> {
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .move_workflow(&id, direction)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn delete_workflow(state: State<AppState>, id: String) -> Result<(), String> {
    let store = state.store.lock().map_err(|_| "The app is busy.")?;
    let path = store
        .list_workflows()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|item| item.id == id)
        .map(|item| item.graph_path);
    store
        .delete_workflow(&id)
        .map_err(|error| error.to_string())?;
    drop(store);
    if let Some(path) = path {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

#[tauri::command]
pub fn list_create_runs(
    state: State<AppState>,
    workflow_id: String,
) -> Result<Vec<CreateRun>, String> {
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .list_runs(&workflow_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn run_workflow(
    app: AppHandle,
    workflow_id: String,
    values: Vec<InputValue>,
    subfolder: Option<String>,
) -> Result<CreateRun, String> {
    let clean = subfolder
        .as_deref()
        .map(central_llm_core::sanitize_subfolder)
        .filter(|s| !s.is_empty());
    execute_workflow_with_vram_swap(&app, &workflow_id, values, clean.as_deref(), false).await
}

pub async fn execute_workflow_with_vram_swap(
    app: &AppHandle,
    workflow_id: &str,
    values: Vec<InputValue>,
    output_subfolder: Option<&str>,
    restore_llama: bool,
) -> Result<CreateRun, String> {
    let state = app.state::<AppState>();
    let (settings, workflow) = {
        let store = state.store.lock().map_err(|_| "The app is busy.")?;
        let settings = store.get_settings().map_err(|error| error.to_string())?;
        let workflow = store
            .list_workflows()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|item| item.id == workflow_id)
            .ok_or("That workflow is no longer on this computer.")?;
        (settings, workflow)
    };
    if let Some(warning) = batch_warning(&workflow.inputs, &values) {
        let _ = warning;
    }
    let origin = comfy_origin(&settings);
    let _info = fetch_object_info(&state.client, &origin)
        .await
        .ok_or_else(|| {
            format!("ComfyUI Desktop is not running at {origin}. Start it, then try Create again.")
        })?;
    let graph: Value = serde_json::from_slice(
        &std::fs::read(&workflow.graph_path)
            .map_err(|_| "The workflow file is missing.".to_string())?,
    )
    .map_err(|_| "The workflow file is not JSON.".to_string())?;
    let mut values = values;
    for input in &workflow.inputs {
        if !matches!(input.kind.as_str(), "image" | "video" | "audio") {
            continue;
        }
        let Some(change) = values
            .iter_mut()
            .find(|item| item.node_id == input.node_id && item.name == input.name)
        else {
            continue;
        };
        let Some(path) = change.value.as_str() else {
            continue;
        };
        if path.is_empty() || !Path::new(path).is_file() {
            continue;
        }
        let uploaded = upload_input(&state.client, &origin, Path::new(path)).await?;
        change.value = Value::String(uploaded);
    }
    let mut prompt =
        crate::comfy_frontend::convert_with_frontend(app, &origin, &graph, &values).await?;
    apply_prompt_overrides(&mut prompt, &values);
    struct BusyGuard<'a>(&'a std::sync::atomic::AtomicBool);
    impl Drop for BusyGuard<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Relaxed);
        }
    }
    state.create_running.store(true, Ordering::Relaxed);
    let _create_busy = BusyGuard(&state.create_running);

    let swapped_llama_model = free_gpu_for_comfy(app, &state, &origin).await;
    state.create_cancel.store(false, Ordering::Relaxed);
    let client_id = new_id();
    let run_id = new_id();
    let run = CreateRun {
        id: run_id.clone(),
        workflow_id: workflow.id.clone(),
        status: "running".into(),
        error: String::new(),
        outputs: Vec::new(),
        created_at: central_llm_core::now_stamp(),
    };
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .insert_run(&run)
        .map_err(|error| error.to_string())?;
    let execution = async {
        let prompt_id = queue_prompt(&state.client, &origin, &prompt, &client_id).await?;
        emit_progress(app, &run_id, "running", 0, 1, "", "Queued in ComfyUI.", "");
        let ws_origin = origin.replacen("http", "ws", 1);
        let ws_url = format!("{ws_origin}/ws?clientId={client_id}");
        let outputs = wait_for_outputs(
            app,
            &state.client,
            &origin,
            &prompt_id,
            &run_id,
            &ws_url,
            &state.create_cancel,
        )
        .await?;
        save_outputs(&state, &origin, &run_id, output_subfolder, &outputs).await
    }
    .await;

    if restore_llama {
        // Release ComfyUI's VRAM before restoring llama-server on 12 GB GPUs.
        let _ = state
            .client
            .post(format!("{origin}/free"))
            .json(&json!({ "unload_models": true, "free_memory": true }))
            .timeout(Duration::from_secs(10))
            .send()
            .await;
        crate::comfy_frontend::append_create_log(
            app,
            "Asked ComfyUI to free GPU memory after chat tool run.",
        );
        if let Some(model_id) = swapped_llama_model {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let overrides = state
                .store
                .lock()
                .ok()
                .and_then(|store| store.model_context_overrides().ok())
                .unwrap_or_default();
            if let Ok(mut process) = state.llama.lock() {
                let _ = crate::runtime::sync_runtime(
                    app,
                    &mut process,
                    &settings,
                    &overrides,
                    Some(&model_id),
                );
            }
            if let Ok(llama_origin) = crate::commands::local_origin(&state) {
                let deadline = Instant::now() + Duration::from_secs(90);
                while Instant::now() < deadline {
                    if crate::runtime::health_ready(&state.client, &llama_origin).await {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(350)).await;
                }
            }
        }
    }

    match execution {
        Ok(saved) => {
            state
                .store
                .lock()
                .map_err(|_| "The app is busy.")?
                .update_run(&run_id, "done", "", &saved)
                .map_err(|error| error.to_string())?;
            emit_progress(app, &run_id, "done", 1, 1, "", "Create finished.", "");
            Ok(CreateRun {
                status: "done".into(),
                outputs: saved,
                ..run
            })
        }
        Err(err) => {
            let final_status = if state.create_cancel.load(Ordering::Relaxed)
                || err.to_ascii_lowercase().contains("stopped")
            {
                "cancelled"
            } else {
                "error"
            };
            if let Ok(store) = state.store.lock() {
                let _ = store.update_run(&run_id, final_status, &err, &[]);
            }
            emit_progress(app, &run_id, final_status, 1, 1, "", &err, "");
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn install_node_pack(
    state: State<'_, AppState>,
    git_url: String,
) -> Result<String, String> {
    let url = git_url.trim();
    if !url.starts_with("https://") || url.contains(' ') || url.contains("..") {
        return Err("Paste an https git URL for the node pack.".into());
    }
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let custom = PathBuf::from(&settings.comfy_path).join("custom_nodes");
    if !custom.is_dir() {
        return Err("The ComfyUI install path does not have a custom_nodes folder. Check the path in Settings.".into());
    }
    let name = git_repo_name(url);
    let dest = custom.join(&name);
    if dest.exists() {
        return Err(format!(
            "{name} is already in custom_nodes. Restart ComfyUI Desktop to load it."
        ));
    }
    let mut command = std::process::Command::new("git");
    command.args(["clone", "--depth", "1", url, &dest.display().to_string()]);
    let mut child =
        spawn_hidden(command).map_err(|error| format!("Could not start git. {error}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return Ok(format!("Installed {name}. Restart ComfyUI Desktop so it loads the new nodes. This app does not update ComfyUI itself."));
            }
            Ok(Some(_)) => return Err(format!("git clone did not finish for {url}.")),
            Ok(None) if started.elapsed() > Duration::from_secs(120) => {
                let _ = child.kill();
                return Err("The node pack download took too long.".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub path: String,
    pub filename: String,
    pub kind: String,
    pub modified: String,
}

#[tauri::command]
pub fn create_debug_log(app: AppHandle) -> Result<String, String> {
    crate::comfy_frontend::create_debug_log_path(&app)
}

#[tauri::command]
pub async fn list_library(state: State<'_, AppState>, kind: String) -> Result<Vec<LibraryItem>, String> {
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let folders = comfy_folders(&state).await;
    let mut items = Vec::new();
    collect_library(Path::new(&settings.output_dir), &kind, &mut items);
    let comfy_output = PathBuf::from(&settings.comfy_path).join("output");
    collect_library(&comfy_output, &kind, &mut items);
    if !folders.output_dir.is_empty() {
        collect_library(Path::new(&folders.output_dir), &kind, &mut items);
    }
    items.sort_by(|a, b| b.modified.cmp(&a.modified));
    items.dedup_by(|a, b| a.path == b.path);
    items.truncate(240);
    Ok(items)
}

#[tauri::command]
pub async fn delete_library_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let folders = comfy_folders(&state).await;
    let file = PathBuf::from(&path);
    let mut allowed = vec![
        PathBuf::from(&settings.output_dir),
        PathBuf::from(&settings.comfy_path).join("output"),
    ];
    if !folders.output_dir.is_empty() {
        allowed.push(PathBuf::from(&folders.output_dir));
    }
    if !allowed
        .iter()
        .any(|root| central_llm_core::path_is_inside(root, &file))
    {
        return Err("That file is outside the output folders.".into());
    }
    std::fs::remove_file(&file).map_err(|error| format!("Could not delete {path}. {error}"))?;
    Ok(())
}

fn collect_library(root: &Path, kind: &str, items: &mut Vec<LibraryItem>) {
    fn walk(dir: &Path, kind: &str, depth: u32, items: &mut Vec<LibraryItem>) {
        if depth == 0 || items.len() >= 400 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, kind, depth - 1, items);
                continue;
            }
            let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
                continue;
            };
            if name.to_ascii_lowercase().contains("comfyui_temp") {
                continue;
            }
            if path.parent().and_then(|dir| dir.file_name()).and_then(|item| item.to_str()).is_some_and(|dir| dir.eq_ignore_ascii_case("temp")) {
                continue;
            }
            let file_kind = kind_for_file(name);
            let wanted = match kind {
                "image" => file_kind == "image",
                "video" => file_kind == "video",
                "audio" => file_kind == "audio",
                "3d" => file_kind == "3d",
                _ => false,
            };
            if !wanted {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .map(|time| {
                    time.duration_since(std::time::UNIX_EPOCH)
                        .map(|item| item.as_secs())
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            items.push(LibraryItem {
                path: path.display().to_string(),
                filename: name.to_string(),
                kind: file_kind,
                modified: modified.to_string(),
            });
        }
    }
    walk(root, kind, 6, items);
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewBytes {
    pub mime: String,
    pub base64: String,
}

#[tauri::command]
pub async fn preview_media(state: State<'_, AppState>, source: String) -> Result<PreviewBytes, String> {
    load_preview(&state, source.trim()).await
}

pub async fn load_preview(state: &AppState, source: &str) -> Result<PreviewBytes, String> {
    if source.is_empty() {
        return Err("Choose a file to preview.".into());
    }
    if let Some(bytes) = read_media_file(Path::new(source)) {
        return Ok(bytes);
    }
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let origin = comfy_origin(&settings);
    let folders = comfy_folders(state).await;
    let fallback_input = PathBuf::from(&settings.comfy_path).join("input");
    let fallback_output = PathBuf::from(&settings.comfy_path).join("output");
    let view = view_ref_from_source(source).or_else(|| filename_view(source));
    let url = if source.starts_with("http://") || source.starts_with("https://") {
        source.to_string()
    } else if let Some(view) = &view {
        view_url(&origin, view)
    } else {
        String::new()
    };
    if let Some(view) = &view {
        for candidate in disk_candidates(&folders, &fallback_input, &fallback_output, view) {
            if let Some(bytes) = read_media_file(&candidate) {
                return Ok(bytes);
            }
        }
    }
    if !url.is_empty() {
        return fetch_view(&state.client, &url).await;
    }
    Err(format!("Could not preview {source}. That file is not in the ComfyUI input or output folder."))
}

fn filename_view(source: &str) -> Option<ViewRef> {
    let name = Path::new(source).file_name().and_then(|item| item.to_str())?;
    if name.is_empty() || name == source {
        return None;
    }
    Some(ViewRef {
        filename: name.to_string(),
        subfolder: String::new(),
        folder_type: "output".into(),
    })
}

fn disk_candidates(folders: &central_llm_core::ComfyFolders, fallback_input: &Path, fallback_output: &Path, view: &ViewRef) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for root in [&folders.input_dir, &folders.output_dir] {
        if !root.is_empty() {
            roots.push(PathBuf::from(root));
            let parent = Path::new(root).parent().map(Path::to_path_buf);
            if let Some(parent) = parent {
                roots.push(parent.join("temp"));
            }
        }
    }
    roots.push(fallback_input.to_path_buf());
    roots.push(fallback_output.to_path_buf());
    if let Some(parent) = fallback_output.parent() {
        roots.push(parent.join("temp"));
    }
    roots
        .into_iter()
        .map(|root| {
            if view.subfolder.is_empty() {
                root.join(&view.filename)
            } else {
                root.join(&view.subfolder).join(&view.filename)
            }
        })
        .collect()
}

fn read_media_file(path: &Path) -> Option<PreviewBytes> {
    if !path.is_file() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 220 * 1024 * 1024 {
        return None;
    }
    Some(PreviewBytes {
        mime: mime_for(path).into(),
        base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
    })
}

pub async fn fetch_view(client: &reqwest::Client, url: &str) -> Result<PreviewBytes, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("Could not preview {url}. {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Could not preview {url}. ComfyUI returned HTTP {status}."));
    }
    let header_mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("Could not preview {url}. {error}"))?;
    if bytes.len() > 220 * 1024 * 1024 {
        return Err(format!("Could not preview {url}. The file is too large to show here."));
    }
    let mime = if header_mime.starts_with("image/") || header_mime.starts_with("video/") || header_mime.starts_with("audio/") {
        header_mime
    } else {
        mime_for(Path::new(url)).into()
    };
    Ok(PreviewBytes {
        mime,
        base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
    })
}

async fn comfy_folders(state: &AppState) -> central_llm_core::ComfyFolders {
    let Some(settings) = state.store.lock().ok().and_then(|store| store.get_settings().ok()) else {
        return central_llm_core::ComfyFolders { input_dir: String::new(), output_dir: String::new() };
    };
    let origin = comfy_origin(&settings);
    let stats = match state.client.get(format!("{origin}/system_stats")).send().await {
        Ok(response) if response.status().is_success() => {
            let body = response.text().await.unwrap_or_default();
            folders_from_system_stats(&body)
        }
        _ => central_llm_core::ComfyFolders {
            input_dir: String::new(),
            output_dir: String::new(),
        },
    };
    detect_comfy_shared_dirs(Path::new(&settings.comfy_path), &stats)
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|item| item.to_str())
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "spz" | "ply" | "splat" => "application/octet-stream",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

#[tauri::command]
pub async fn reveal_in_folder(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let mut file = PathBuf::from(&path);
    if !file.exists() {
        let settings = state
            .store
            .lock()
            .map_err(|_| "The app is busy.".to_string())?
            .get_settings()
            .map_err(|error| error.to_string())?;
        let folders = comfy_folders(&state).await;
        let fallback_input = PathBuf::from(&settings.comfy_path).join("input");
        let fallback_output = PathBuf::from(&settings.comfy_path).join("output");
        if let Some(view) = view_ref_from_source(&path).or_else(|| filename_view(&path)) {
            if let Some(found) = disk_candidates(&folders, &fallback_input, &fallback_output, &view)
                .into_iter()
                .find(|candidate| candidate.is_file())
            {
                file = found;
            }
        }
    }
    if !file.exists() {
        return Err(format!("Could not reveal {path}. That file is not in the ComfyUI input or output folder."));
    }
    let path = file.display().to_string();
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("explorer");
        command.arg(format!("/select,{path}"));
        spawn_hidden(command).map_err(|error| error.to_string())?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = (file, path);
        Err("Reveal in folder runs on Windows.".into())
    }
}

async fn fetch_object_info(client: &reqwest::Client, origin: &str) -> Option<Value> {
    let response = client
        .get(format!("{origin}/object_info"))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json().await.ok()
}

async fn upload_input(
    client: &reqwest::Client,
    origin: &str,
    path: &Path,
) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    if bytes.len() > 200_000_000 {
        return Err("That input is larger than 200 MB.".into());
    }
    let name = path
        .file_name()
        .and_then(|item| item.to_str())
        .unwrap_or("input.bin")
        .to_string();
    let part = reqwest::multipart::Part::bytes(bytes).file_name(name.clone());
    let form = reqwest::multipart::Form::new()
        .part("image", part)
        .text("overwrite", "true");
    let response = client
        .post(format!("{origin}/upload/image"))
        .multipart(form)
        .send()
        .await
        .map_err(|error| format!("Could not upload that file to ComfyUI. {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "ComfyUI rejected the upload (HTTP {}).",
            response.status()
        ));
    }
    let body: Value = response.json().await.unwrap_or(json!({}));
    Ok(body
        .get("name")
        .and_then(|item| item.as_str())
        .unwrap_or(&name)
        .to_string())
}

async fn queue_prompt(
    client: &reqwest::Client,
    origin: &str,
    prompt: &Value,
    client_id: &str,
) -> Result<String, String> {
    let response = client
        .post(format!("{origin}/prompt"))
        .json(&json!({ "prompt": prompt, "client_id": client_id }))
        .send()
        .await
        .map_err(|error| format!("Could not queue the workflow. {error}"))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(json!({}));
    if !status.is_success()
        || body
            .get("node_errors")
            .and_then(|item| item.as_object())
            .is_some_and(|item| !item.is_empty())
    {
        return Err(central_llm_core::explain_queue_error(&body));
    }
    body.get("prompt_id")
        .and_then(|item| item.as_str())
        .map(str::to_string)
        .ok_or_else(|| "ComfyUI did not return a prompt id.".into())
}

async fn free_gpu_for_comfy(app: &AppHandle, state: &AppState, origin: &str) -> Option<String> {
    let freed = state
        .client
        .post(format!("{origin}/free"))
        .json(&json!({ "unload_models": true, "free_memory": true }))
        .send()
        .await;
    crate::comfy_frontend::append_create_log(
        app,
        &format!(
            "Asked ComfyUI to free GPU memory ({}).",
            if freed.is_ok() { "ok" } else { "no response" }
        ),
    );
    // Stop bundled llama-server so all 12 GB GPU VRAM is freed for ComfyUI.
    let mut swapped_model = None;
    if let Ok(mut process) = state.llama.lock() {
        if let Some(model_id) = crate::runtime::loaded_model_id(&process) {
            crate::runtime::release_for_other_model(&mut process);
            crate::comfy_frontend::append_create_log(
                app,
                &format!("Stopped bundled llama-server ({model_id}) to free 12 GB VRAM for ComfyUI."),
            );
            swapped_model = Some(model_id);
        }
    }
    if swapped_model.is_some() {
        tokio::time::sleep(Duration::from_millis(350)).await;
        return swapped_model;
    }
    let Ok(llama) = crate::commands::local_origin(state) else {
        return None;
    };
    let Ok(response) = state.client.get(format!("{llama}/models")).send().await else {
        return None;
    };
    let Ok(body) = response.json::<Value>().await else {
        return None;
    };
    for id in central_llm_core::loaded_ids(&central_llm_core::parse_router_models(&body)) {
        let _ = state
            .client
            .post(format!("{llama}/models/unload"))
            .json(&json!({ "model": id }))
            .send()
            .await;
        crate::comfy_frontend::append_create_log(
            app,
            &format!("Unloaded llama-server model {id} before Create."),
        );
    }
    None
}

async fn wait_for_outputs(
    app: &AppHandle,
    client: &reqwest::Client,
    origin: &str,
    prompt_id: &str,
    run_id: &str,
    ws_url: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<central_llm_core::PickedOutput>, String> {
    let mut socket = connect_async(ws_url).await.ok().map(|(stream, _)| stream);
    let started = Instant::now();
    let mut last_progress = Instant::now();
    let mut last_node = String::new();
    let mut connect_failures = 0u32;
    let mut saw_success = false;
    let mut announced_preview = String::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            crate::comfy_frontend::append_create_log(app, "Create run stopped by user.");
            return Err("Create stopped.".into());
        }
        if started.elapsed() > Duration::from_secs(15 * 60) {
            let message = format!(
                "ComfyUI did not finish within 15 minutes{}.",
                node_suffix(&last_node)
            );
            crate::comfy_frontend::append_create_log(app, &message);
            return Err(message);
        }
        if !last_node.is_empty() && last_progress.elapsed() > Duration::from_secs(8 * 60) {
            let message = format!(
                "ComfyUI is still on node {node} and has not produced a file for 8 minutes. The run was stopped.",
                node = if last_node.is_empty() { "unknown" } else { last_node.as_str() }
            );
            crate::comfy_frontend::append_create_log(app, &message);
            return Err(message);
        }
        if let Some(stream) = socket.as_mut() {
            match tokio::time::timeout(Duration::from_millis(700), stream.next()).await {
                Ok(Some(Ok(message))) => {
                    if let Some(text) = message.to_text().ok().filter(|item| !item.is_empty()) {
                        if let Ok(value) = serde_json::from_str::<Value>(text) {
                            handle_ws(
                                app,
                                run_id,
                                prompt_id,
                                &value,
                                &mut last_node,
                                &mut last_progress,
                                &mut saw_success,
                            )?;
                        }
                    }
                    continue;
                }
                Ok(Some(Err(_)) | None) => {
                    socket = None;
                }
                Err(_) => {}
            }
        }
        match client
            .get(format!("{origin}/history/{prompt_id}"))
            .send()
            .await
        {
            Ok(response) => {
                connect_failures = 0;
                let body: Value = response.json().await.unwrap_or(json!({}));
                if let Some(entry) = body.get(prompt_id) {
                    if central_llm_core::history_failed(entry) {
                        let failure = central_llm_core::failure_from_history(entry);
                        crate::comfy_frontend::append_create_log(app, &failure.detail);
                        return Err(failure.summary);
                    }
                    let finished = central_llm_core::history_finished(entry);
                    if finished {
                        saw_success = true;
                    }
                    let pick = central_llm_core::pick_outputs(entry);
                    if finished && !pick.finals.is_empty() {
                        for file in &pick.finals {
                            crate::comfy_frontend::append_create_log(
                                app,
                                &format!(
                                    "output node={} class={} filename={} subfolder={} type={}",
                                    file.node_id, file.class_type, file.filename, file.subfolder, file.folder_type
                                ),
                            );
                        }
                        emit_progress(app, run_id, "running", 1, 1, &last_node, "Fetching outputs.", "");
                        return Ok(pick.finals);
                    }
                    if finished && pick.finals.is_empty() && last_progress.elapsed() > Duration::from_secs(4) {
                        let message = "ComfyUI finished without an output file.".to_string();
                        crate::comfy_frontend::append_create_log(app, &message);
                        return Err(message);
                    }
                    if let Some(progress) = pick.progress {
                        let label = format!("{}|{}|{}", progress.filename, progress.subfolder, progress.folder_type);
                        if announced_preview != label {
                            announced_preview = label;
                            crate::comfy_frontend::append_create_log(
                                app,
                                &format!(
                                    "preview node={} class={} filename={} subfolder={} type={}",
                                    progress.node_id, progress.class_type, progress.filename, progress.subfolder, progress.folder_type
                                ),
                            );
                            let url = central_llm_core::view_url(
                                origin,
                                &central_llm_core::ViewRef {
                                    filename: progress.filename.clone(),
                                    subfolder: progress.subfolder.clone(),
                                    folder_type: progress.folder_type.clone(),
                                },
                            );
                            emit_progress(app, run_id, "running", 0, 1, &progress.node_id, "Preview (in progress)", &url);
                        }
                    }
                }
            }
            Err(error) => {
                connect_failures += 1;
                crate::comfy_frontend::append_create_log(
                    app,
                    &format!("ComfyUI history request failed. {error}"),
                );
                if connect_failures >= 3 {
                    return Err("ComfyUI crashed or restarted. Start ComfyUI Desktop, then press Create to try again.".into());
                }
            }
        }
        if socket.is_none() {
            socket = connect_async(ws_url).await.ok().map(|(stream, _)| stream);
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

fn node_suffix(node: &str) -> String {
    if node.is_empty() {
        String::new()
    } else {
        format!(" (last node {node})")
    }
}

fn handle_ws(
    app: &AppHandle,
    run_id: &str,
    prompt_id: &str,
    value: &Value,
    last_node: &mut String,
    last_progress: &mut Instant,
    saw_success: &mut bool,
) -> Result<(), String> {
    let kind = value
        .get("type")
        .and_then(|item| item.as_str())
        .unwrap_or("");
    let data = value.get("data").cloned().unwrap_or(json!({}));
    let event_prompt = data
        .get("prompt_id")
        .and_then(|item| item.as_str())
        .unwrap_or("");
    if !event_prompt.is_empty() && event_prompt != prompt_id {
        return Ok(());
    }
    match kind {
        "progress" | "executing" => {
            if kind == "executing"
                && data
                    .get("node")
                    .and_then(|item| item.as_str())
                    .unwrap_or("")
                    .is_empty()
            {
                if !last_node.is_empty() {
                    *saw_success = true;
                    *last_progress = Instant::now();
                }
                return Ok(());
            }
            let node = data
                .get("node")
                .and_then(|item| item.as_str())
                .unwrap_or("")
                .to_string();
            if !node.is_empty() {
                *last_node = node.clone();
            }
            *last_progress = Instant::now();
            let value = data
                .get("value")
                .and_then(|item| item.as_u64())
                .unwrap_or(0) as u32;
            let max = data.get("max").and_then(|item| item.as_u64()).unwrap_or(1) as u32;
            emit_progress(
                app,
                run_id,
                "running",
                value,
                max.max(1),
                &node,
                "ComfyUI is working.",
                "",
            );
        }
        "executed" => {
            *last_progress = Instant::now();
            if let Some(node) = data.get("node").and_then(|item| item.as_str()) {
                *last_node = node.to_string();
            }
            let _ = data.get("output");
        }
        "execution_success" => {
            *saw_success = true;
            *last_progress = Instant::now();
        }
        "execution_error" => {
            let failure = central_llm_core::friendly_execution_error(&data);
            crate::comfy_frontend::append_create_log(app, &failure.detail);
            return Err(failure.summary);
        }
        "execution_interrupted" => {
            crate::comfy_frontend::append_create_log(app, "ComfyUI reported execution_interrupted.");
            return Err("Create stopped.".into());
        }
        _ => {}
    }
    Ok(())
}

async fn save_outputs(
    state: &AppState,
    origin: &str,
    run_id: &str,
    output_subfolder: Option<&str>,
    files: &[central_llm_core::PickedOutput],
) -> Result<Vec<CreateOutput>, String> {
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.")?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let clean_sub = output_subfolder
        .map(central_llm_core::sanitize_subfolder)
        .unwrap_or_default();
    let dir = if clean_sub.is_empty() {
        PathBuf::from(&settings.output_dir)
            .join("create")
            .join(run_id)
    } else {
        PathBuf::from(&settings.output_dir)
            .join("create")
            .join(&clean_sub)
            .join(run_id)
    };
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let mut saved = Vec::new();
    let has_rich = files
        .iter()
        .any(|file| matches!(file.kind.as_str(), "3d" | "video" | "audio"));
    let mut saved_temp_images = 0usize;
    for file in files {
        if file.folder_type.eq_ignore_ascii_case("input") {
            continue;
        }
        if file.folder_type.eq_ignore_ascii_case("temp") && file.kind == "image" {
            if has_rich || saved_temp_images >= 12 {
                continue;
            }
            saved_temp_images += 1;
        }
        let url = format!(
            "{origin}/view?filename={}&subfolder={}&type={}",
            query_encode(&file.filename),
            query_encode(&file.subfolder),
            query_encode(&file.folder_type)
        );
        let response = state
            .client
            .get(&url)
            .send()
            .await
            .map_err(|error| format!("Could not fetch {}. {error}", file.filename))?;
        if !response.status().is_success() {
            let status = response.status();
            if files.len() == 1 {
                return Err(format!("Could not preview {url}. ComfyUI returned HTTP {status}."));
            }
            continue;
        }
        let bytes = response.bytes().await.map_err(|error| error.to_string())?;
        let path = dir.join(&file.filename);
        std::fs::write(&path, &bytes).map_err(|error| error.to_string())?;
        saved.push(CreateOutput {
            filename: file.filename.clone(),
            kind: file.kind.clone(),
            path: path.display().to_string(),
            subfolder: file.subfolder.clone(),
            folder_type: file.folder_type.clone(),
            node_id: file.node_id.clone(),
            class_type: file.class_type.clone(),
            preview: false,
        });
    }
    if saved.is_empty() {
        return Err("ComfyUI finished, but the app could not save an output.".into());
    }
    Ok(saved)
}

fn kind_for_file(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".glb")
        || lower.ends_with(".gltf")
        || lower.ends_with(".spz")
        || lower.ends_with(".ply")
        || lower.ends_with(".splat")
    {
        "3d".into()
    } else if lower.ends_with(".mp4") || lower.ends_with(".webm") || lower.ends_with(".gif") || lower.ends_with(".mov") {
        "video".into()
    } else if lower.ends_with(".mp3")
        || lower.ends_with(".wav")
        || lower.ends_with(".flac")
        || lower.ends_with(".ogg")
        || lower.ends_with(".m4a")
    {
        "audio".into()
    } else {
        "image".into()
    }
}

fn comfy_origin(settings: &central_llm_core::AppSettings) -> String {
    let host = settings.comfy_host.trim();
    let host = if host.is_empty() { "127.0.0.1" } else { host };
    format!("http://{host}:{}", settings.comfy_port.max(1))
}

fn git_repo_name(url: &str) -> String {
    let trimmed = url.trim_end_matches('/').trim_end_matches(".git");
    trimmed
        .rsplit('/')
        .next()
        .filter(|item| !item.is_empty())
        .unwrap_or("node-pack")
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

fn emit_progress(
    app: &AppHandle,
    run_id: &str,
    status: &str,
    value: u32,
    max: u32,
    node: &str,
    message: &str,
    preview_url: &str,
) {
    let _ = app.emit(
        "create-progress",
        CreateProgress {
            run_id: run_id.to_string(),
            status: status.to_string(),
            value,
            max,
            node: node.to_string(),
            message: message.to_string(),
            preview_url: preview_url.to_string(),
        },
    );
}

fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|item| item.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

#[cfg(test)]
mod tests {
    use super::fetch_view;

    #[tokio::test]
    async fn a_view_url_is_downloaded_without_cors_headers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = b"\x00\x00\x00\x18ftypmp42snowboarder";
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, header.as_bytes()).await;
            let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, body).await;
        });
        let client = reqwest::Client::new();
        let url = format!("http://{addr}/view?filename=snowboarder.mp4&type=input");
        let preview = fetch_view(&client, &url).await.unwrap();
        assert_eq!(preview.mime, "video/mp4");
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &preview.base64).unwrap();
        assert!(bytes.windows(4).any(|window| window == b"ftyp"));
        assert!(!preview.base64.is_empty());
    }
}

fn query_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
