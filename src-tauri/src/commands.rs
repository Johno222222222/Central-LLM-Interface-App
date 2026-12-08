use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use futures_util::StreamExt;
use std::collections::HashMap;

use central_llm_core::{
    catalog_from_ids, clamp_context_step, classify_reply, default_context_limit, default_origin,
    estimate_thread_tokens, friendly_http_error, hosted_catalog, huggingface_cache_dir,
    is_chat_gguf, is_model_loading_error, loaded_ids, looks_like_vision, new_message, parse_model_ids,
    parse_router_models,
    path_is_inside, read_hf_cache, redact, resolve_comfy_models_root, scan_weight_dir,
    stream_completion, test_provider, test_url, title_from_message, tool_guidance, AppSettings,
    Attachment, CatalogModel, Chat, ChatMessage, ChatSettings, ChatSummary, CompletionRequest,
    HfCacheView, ImagePart, OutgoingMessage, ProviderId, ProviderStatus, RepeatDecision, RepeatGuard,
    StreamPiece, ToolCall, ToolStep, WeightFile, ALREADY_READ, ApprovalReply, BRAVE_SEARCH_ACCOUNT, MAX_TOOL_STEPS,
    STEP_LIMIT_REACHED,
};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::keychain::KeychainStore;
use crate::runtime::{
    self, apply_health, health_snapshot, probe_origin, sync_runtime, validate_origin,
};
use crate::tool_runtime::{approval_reason_for_call, collect_tools, run_tool_full};
use crate::AppState;
use central_llm_core::SecretStore;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub mode: String,
    pub url: String,
    pub running: bool,
    pub binary_found: bool,
    pub binary_path: Option<String>,
    pub detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuTelemetry {
    pub vram_total_mib: u32,
    pub vram_used_mib: u32,
    pub llama_vram_mib: u32,
    pub loaded_model: String,
    pub kv_quant: String,
    pub llama_running: bool,
    pub comfy_connected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendStarted {
    pub user: ChatMessage,
    pub assistant: ChatMessage,
    pub title: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatDelta {
    chat_id: String,
    message_id: String,
    text: String,
    thinking: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelDownloadProgress {
    repo: String,
    file: String,
    downloaded_bytes: u64,
    total_bytes: u64,
    bytes_per_sec: f64,
    percent: f64,
    status: String,
    message: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatDone {
    chat_id: String,
    message_id: String,
    text: String,
    thinking: String,
    context_used: u32,
    context_limit: u32,
    error: Option<String>,
    cancelled: bool,
    title: String,
    status: String,
    stop_reason: String,
    finished_at: String,
    thinking_started_at: String,
    thinking_finished_at: String,
    ttft_ms: u32,
    gen_tps: f64,
}

fn guard<T>(mutex: &std::sync::Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, String> {
    mutex
        .lock()
        .map_err(|_| "The app state was interrupted.".to_string())
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Result<AppSettings, String> {
    let store = guard(&state.store)?;
    let mut settings = store.get_settings().map_err(|error| error.to_string())?;
    let mut dirty = false;
    if settings.comfy_models_dir.trim().is_empty() {
        settings.comfy_models_dir = comfy_models_root(&settings);
        if !settings.comfy_models_dir.trim().is_empty() {
            dirty = true;
        }
    }
    let cleaned = central_llm_core::clean_extra_model_dirs(&settings.extra_model_dirs);
    if cleaned != settings.extra_model_dirs {
        settings.extra_model_dirs = cleaned;
        dirty = true;
    }
    if dirty {
        let _ = store.save_settings(&settings);
    }
    Ok(settings)
}

fn comfy_models_root(settings: &AppSettings) -> String {
    let legacy = [
        settings.image_models_dir.clone(),
        settings.video_models_dir.clone(),
        settings.lora_models_dir.clone(),
    ];
    resolve_comfy_models_root(
        Path::new(&settings.comfy_path),
        &settings.comfy_models_dir,
        &legacy,
    )
}

#[tauri::command]
pub fn save_settings(state: State<AppState>, settings: AppSettings) -> Result<AppSettings, String> {
    validate_origin(&settings.llama_server_url)?;
    let store = guard(&state.store)?;
    store
        .save_settings(&settings)
        .map_err(|error| error.to_string())?;
    crate::hotkey::reconfigure(settings.global_ptt_enabled, &settings.global_ptt_hotkey);
    Ok(settings)
}

#[tauri::command]
pub fn provider_status() -> Result<Vec<ProviderStatus>, String> {
    ProviderId::all_hosted()
        .iter()
        .map(|provider| {
            let saved = KeychainStore.has_key(provider.slug()).unwrap_or(false);
            Ok(ProviderStatus {
                provider: *provider,
                saved,
            })
        })
        .collect()
}

#[tauri::command]
pub fn save_provider_key(provider: String, secret: String) -> Result<(), String> {
    KeychainStore
        .set_key(&provider, &secret)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn clear_provider_key(provider: String) -> Result<(), String> {
    KeychainStore
        .delete_key(&provider)
        .map_err(|error| error.to_string())
}

#[tauri::command(rename = "test_provider")]
pub async fn test_provider_connection(
    state: State<'_, AppState>,
    provider: String,
    draft: Option<String>,
) -> Result<String, String> {
    let provider = ProviderId::from_slug(&provider).ok_or("Unknown provider.")?;
    let key = if let Some(draft) = draft.filter(|value| !value.trim().is_empty()) {
        draft
    } else if provider.needs_key() {
        KeychainStore
            .get_key(provider.slug())
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("Add a {} key in Settings first.", provider.label()))?
    } else {
        String::new()
    };
    let origin = provider_origin(&state, provider)?;
    test_provider(&state.client, provider, &origin, &key)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn runtime_status(state: State<'_, AppState>) -> Result<RuntimeStatus, String> {
    let snapshot = {
        let process = guard(&state.llama)?;
        health_snapshot(&process)
    };
    if snapshot.probe {
        let healthy = probe_origin(&state.client, &snapshot.origin, false).await;
        let mut process = guard(&state.llama)?;
        apply_health(&mut process, &snapshot.origin, healthy);
    }
    status_from(&state)
}

#[tauri::command]
pub async fn restart_runtime(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RuntimeStatus, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    {
        let mut process = guard(&state.llama)?;
        runtime::force_restart(&mut process);
        let overrides = guard(&state.store)?
            .model_context_overrides()
            .unwrap_or_default();
        sync_runtime(&app, &mut process, &settings, &overrides, None)?;
    }
    let snapshot = {
        let process = guard(&state.llama)?;
        health_snapshot(&process)
    };
    if snapshot.probe {
        let healthy = probe_origin(&state.client, &snapshot.origin, true).await;
        let mut process = guard(&state.llama)?;
        apply_health(&mut process, &snapshot.origin, healthy);
    }
    status_from(&state)
}

#[tauri::command]
pub async fn set_models_dir(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<AppSettings, String> {
    if path.trim().is_empty() {
        return Err("Choose a folder for chat models.".into());
    }
    std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    let mut settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    settings.models_dir = path;
    guard(&state.store)?
        .save_settings(&settings)
        .map_err(|error| error.to_string())?;
    {
        let mut process = guard(&state.llama)?;
        runtime::force_restart(&mut process);
        let overrides = guard(&state.store)?
            .model_context_overrides()
            .unwrap_or_default();
        sync_runtime(&app, &mut process, &settings, &overrides, None)?;
    }
    Ok(settings)
}

#[tauri::command]
pub async fn list_models(state: State<'_, AppState>) -> Result<Vec<CatalogModel>, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let _ = central_llm_core::organize_app_models_dir(Path::new(&settings.models_dir));
    let overrides = guard(&state.store)?
        .model_context_overrides()
        .unwrap_or_default();
    let kv_overrides = guard(&state.store)?
        .model_kv_quant_overrides()
        .unwrap_or_default();
    let mut local = runtime::prepared_models_with_quant(&settings, &overrides, &kv_overrides);
    let origin = local_origin(&state).unwrap_or_default();
    if !origin.is_empty() {
        if let Ok(response) = state
            .client
            .get(format!("{origin}/models"))
            .timeout(Duration::from_millis(800))
            .send()
            .await
        {
            if let Ok(body) = response.json::<Value>().await {
                let router = parse_router_models(&body);
                for model in &mut local {
                    if let Some(found) = router
                        .iter()
                        .find(|item| item.id == model.id || item.id.ends_with(&model.name))
                    {
                        model.loaded =
                            matches!(found.status.as_str(), "loaded" | "sleeping" | "loading");
                        if let Some(limit) = found.context_limit {
                            model.context_limit = limit;
                        }
                    }
                }
            }
        }
    }
    let mut hosted = hosted_catalog();
    for model in &mut hosted {
        model.key_saved = KeychainStore
            .has_key(model.provider.slug())
            .unwrap_or(false);
    }
    if let Ok(ollama) = list_ollama_local(&state).await {
        local.extend(ollama);
    }
    if let Ok(Some(key)) = KeychainStore.get_key(ProviderId::OllamaCloud.slug()) {
        if let Ok(Ok(text)) = tokio::time::timeout(
            Duration::from_secs(3),
            get_text(&state, "https://ollama.com/api/tags", &key),
        )
        .await
        {
            let mut cloud = central_llm_core::ollama_models(ProviderId::OllamaCloud, &text);
            if !cloud.is_empty() {
                hosted.retain(|model| model.provider != ProviderId::OllamaCloud);
                for model in &mut cloud {
                    model.key_saved = true;
                }
                hosted.extend(cloud);
            }
        }
    }
    local.extend(hosted);
    let (pinned_ids, display_names) = {
        let store = guard(&state.store)?;
        (
            store.model_pinned_ids().unwrap_or_default(),
            store.model_display_names().unwrap_or_default(),
        )
    };
    for model in &mut local {
        let composite = format!("{}:{}", model.provider.slug(), model.id);
        model.pinned = pinned_ids.contains(&model.id) || pinned_ids.contains(&composite);
        if let Some(alias) = display_names
            .get(&model.id)
            .or_else(|| display_names.get(&composite))
        {
            model.display_name = alias.clone();
        }
    }
    Ok(local)
}

#[tauri::command]
pub fn toggle_model_pin(
    state: State<AppState>,
    model_id: String,
    pinned: bool,
) -> Result<(), String> {
    let trimmed = model_id.trim();
    if trimmed.is_empty() {
        return Err("Missing model id.".into());
    }
    guard(&state.store)?
        .set_model_pinned(trimmed, pinned)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_model_display_name(
    app: AppHandle,
    state: State<AppState>,
    model_id: String,
    display_name: String,
) -> Result<String, String> {
    let id = model_id.trim();
    if id.is_empty() {
        return Err("Missing model id.".into());
    }
    let trimmed: String = display_name.trim().chars().take(120).collect();
    guard(&state.store)?
        .set_model_display_name(id, &trimmed)
        .map_err(|error| error.to_string())?;
    let _ = app.emit("app-settings-changed", ());
    Ok(trimmed)
}

#[tauri::command]
pub async fn gpu_telemetry(state: State<'_, AppState>) -> Result<GpuTelemetry, String> {
    let (settings, kv_overrides, display_names) = {
        let store = guard(&state.store)?;
        let settings = store.get_settings().map_err(|error| error.to_string())?;
        let kv = store.model_kv_quant_overrides().unwrap_or_default();
        let names = store.model_display_names().unwrap_or_default();
        (settings, kv, names)
    };
    let (loaded_raw, llama_running, pid) = {
        let process = guard(&state.llama)?;
        (
            runtime::loaded_model_id(&process).unwrap_or_default(),
            process.running,
            runtime::child_pid(&process),
        )
    };
    let kv_quant = kv_overrides
        .get(&loaded_raw)
        .cloned()
        .unwrap_or_default();
    let loaded_model = if loaded_raw.trim().is_empty() {
        loaded_raw
    } else {
        display_names
            .get(&loaded_raw)
            .cloned()
            .or_else(|| {
                let tail = Path::new(&loaded_raw)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&loaded_raw);
                display_names.get(tail).cloned()
            })
            .unwrap_or(loaded_raw)
    };
    let vram_total_mib = (runtime::detect_vram_bytes() / (1024 * 1024)) as u32;
    let vram_used_mib = runtime::detect_vram_used_mib().unwrap_or(0);
    let llama_vram_mib = pid.and_then(runtime::vram_for_pid).unwrap_or(0);
    let comfy_url = format!(
        "http://{}:{}/system_stats",
        settings.comfy_host.trim(),
        settings.comfy_port
    );
    let comfy_connected = state
        .client
        .get(&comfy_url)
        .timeout(Duration::from_millis(800))
        .send()
        .await
        .map(|resp| resp.status().is_success())
        .unwrap_or(false);
    Ok(GpuTelemetry {
        vram_total_mib,
        vram_used_mib,
        llama_vram_mib,
        loaded_model,
        kv_quant,
        llama_running,
        comfy_connected,
    })
}

#[tauri::command]
pub async fn delete_local_model(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<u64, String> {
    let name = name.trim();
    if name.is_empty() || name.contains("..") {
        return Err("Choose a GGUF file to delete.".into());
    }
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let overrides = guard(&state.store)?
        .model_context_overrides()
        .unwrap_or_default();
    let models = runtime::prepared_models(&settings, &overrides);
    let model = models
        .iter()
        .find(|item| item.provider == ProviderId::Local && (item.id == name || item.name == name))
        .ok_or_else(|| "That file is not in the app models folder.".to_string())?;
    let path = model
        .path
        .clone()
        .ok_or_else(|| "That model has no file to delete.".to_string())?;
    let mut allowed = std::iter::once(settings.models_dir.as_str())
        .chain(settings.extra_model_dirs.iter().map(String::as_str));
    if !allowed.any(|dir| path_is_inside(Path::new(dir), Path::new(&path))) {
        return Err("That file is outside the models folder.".into());
    }
    let bytes = std::fs::metadata(&path)
        .map(|meta| meta.len())
        .unwrap_or(model.size_bytes);
    std::fs::remove_file(&path).map_err(|error| format!("Could not delete {path}. {error}"))?;
    if let Ok(mut process) = state.llama.lock() {
        let overrides = guard(&state.store)?
            .model_context_overrides()
            .unwrap_or_default();
        runtime::force_restart(&mut process);
        let _ = sync_runtime(&app, &mut process, &settings, &overrides, None);
    }
    Ok(bytes)
}

#[tauri::command]
pub fn list_hf_cache() -> HfCacheView {
    read_hf_cache(&huggingface_cache_dir())
}

#[tauri::command]
pub async fn delete_ollama_model(state: State<'_, AppState>, name: String) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("Choose an Ollama model to delete.".into());
    }
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    if !settings.ollama_enabled {
        return Err("Ollama is turned off in Settings.".into());
    }
    let origin = settings.ollama_url.trim().trim_end_matches('/');
    let response = state
        .client
        .delete(format!("{origin}/api/delete"))
        .json(&serde_json::json!({ "model": name }))
        .send()
        .await
        .map_err(|_| "Ollama is not running. Start the Ollama app, then try again.".to_string())?;
    if response.status().is_success() {
        return Ok(());
    }
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    Err(match status.as_u16() {
        404 => format!("Ollama does not have a model named {name}."),
        _ => format!("Ollama could not delete {name} (HTTP {status}). {body}"),
    })
}

async fn list_ollama_local(state: &AppState) -> Result<Vec<CatalogModel>, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    if !settings.ollama_enabled {
        return Err("Ollama is turned off in Settings.".into());
    }
    let origin = settings.ollama_url.trim().trim_end_matches('/').to_string();
    let text = tokio::time::timeout(
        Duration::from_secs(4),
        get_text(state, &format!("{origin}/api/tags"), ""),
    )
    .await
    .map_err(|_| {
        format!("Ollama at {origin} did not answer. Start the Ollama app, then try again.")
    })?
    .map_err(|error| format!("Could not read Ollama models at {origin}. {error}"))?;
    let mut models = central_llm_core::ollama_models(ProviderId::Ollama, &text);
    for model in &mut models {
        let capabilities = tokio::time::timeout(
            Duration::from_secs(2),
            ollama_capabilities(state, &origin, &model.name),
        )
        .await;
        if let Ok(Some(capabilities)) = capabilities {
            model.tags =
                central_llm_core::model_tags(&model.name, model.size_bytes, &capabilities, false);
        }
    }
    Ok(models)
}

async fn ollama_capabilities(state: &AppState, origin: &str, name: &str) -> Option<Vec<String>> {
    let response = state
        .client
        .post(format!("{origin}/api/show"))
        .json(&serde_json::json!({ "model": name }))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body: Value = response.json().await.ok()?;
    Some(
        body.get("capabilities")?
            .as_array()?
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
    )
}

#[tauri::command]
pub async fn refresh_hosted_models(
    state: State<'_, AppState>,
    provider: String,
) -> Result<Vec<CatalogModel>, String> {
    if provider == "ollama" {
        return list_ollama_local(&state).await;
    }
    let provider = ProviderId::from_slug(&provider)
        .filter(|provider| provider.needs_key())
        .ok_or("Choose a hosted provider.")?;
    let key = KeychainStore
        .get_key(provider.slug())
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("Add a {} key in Settings first.", provider.label()))?;
    let origin = default_origin(provider);
    let mut request = state.client.get(test_url(provider, origin));
    for (name, value) in central_llm_core::build_headers(provider, &key) {
        request = request.header(name, value);
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("Could not reach {}. {error}", provider.label()))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(friendly_http_error(
            provider,
            status.as_u16(),
            &redact(&key, &body),
        ));
    }
    if provider == ProviderId::OllamaCloud {
        let mut models = central_llm_core::ollama_models(provider, &body);
        for model in &mut models {
            model.key_saved = true;
        }
        return Ok(models);
    }
    let ids = parse_model_ids(provider, &body).map_err(|error| error.to_string())?;
    let mut models = catalog_from_ids(provider, &ids);
    for model in &mut models {
        model.key_saved = true;
    }
    Ok(models)
}

#[tauri::command]
pub async fn unload_all_models(state: State<'_, AppState>) -> Result<String, String> {
    let origin = local_origin(&state)?;
    let response = state
        .client
        .get(format!("{origin}/models"))
        .timeout(Duration::from_millis(800))
        .send()
        .await;
    let mut unloaded = 0usize;
    let mut errors = Vec::new();
    if let Ok(response) = response {
        if response.status().is_success() {
            if let Ok(body) = response.json::<Value>().await {
                let ids = loaded_ids(&parse_router_models(&body));
                for id in ids {
                    match state
                        .client
                        .post(format!("{origin}/models/unload"))
                        .json(&serde_json::json!({ "model": id }))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => unloaded += 1,
                        Ok(resp) => errors.push(format!("{id} ({})", resp.status())),
                        Err(error) => errors.push(format!("{id} ({error})")),
                    }
                }
            }
        }
    }
    if let Ok(mut process) = state.llama.lock() {
        if process.mode == "bundled" && process.running {
            runtime::release_for_other_model(&mut process);
            if unloaded == 0 {
                unloaded = 1;
            }
        }
    }
    if unloaded == 0 && errors.is_empty() {
        return Ok("No models are loaded.".into());
    }
    if unloaded == 0 {
        return Err(format!("Could not unload models. {}", errors.join(", ")));
    }
    if errors.is_empty() {
        Ok(format!("Unloaded {unloaded} model(s) and freed GPU VRAM."))
    } else {
        Ok(format!(
            "Unloaded {unloaded} model(s). Note: {}",
            errors.join(", ")
        ))
    }
}

#[tauri::command]
pub fn list_chats(state: State<AppState>) -> Result<Vec<ChatSummary>, String> {
    guard(&state.store)?
        .list_chats()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn get_chat(state: State<AppState>, id: String) -> Result<Chat, String> {
    let store = guard(&state.store)?;
    let mut chat = store.get_chat(&id).map_err(|error| error.to_string())?;
    if !chat.settings.agent_id.trim().is_empty()
        && store.get_agent(&chat.settings.agent_id).ok().flatten().is_none()
    {
        chat.settings.agent_id.clear();
        let _ = store.update_chat_settings(&chat.id, &chat.settings);
    }
    Ok(chat)
}

#[tauri::command]
pub fn create_chat(
    state: State<AppState>,
    provider: ProviderId,
    model_id: String,
    project_id: Option<String>,
) -> Result<Chat, String> {
    let store = guard(&state.store)?;
    let settings = store.get_settings().map_err(|error| error.to_string())?;
    let overrides = store.model_context_overrides().unwrap_or_default();
    let limit = context_limit(provider, &model_id, &settings, &overrides);
    let mut chat = store
        .create_chat(provider, &model_id, limit)
        .map_err(|error| error.to_string())?;
    let mut settings_dirty = false;
    if settings.default_orchestrator_mode {
        chat.settings.orchestrator = true;
        chat.settings.tools.desktop_control = true;
        chat.settings.tools.files = true;
        chat.settings.tools.shell = true;
        chat.settings.tools.web_search = true;
        chat.settings.tools.web_fetch = true;
        chat.settings.tools.comfy = true;
        chat.settings.tools.engine = true;
        chat.settings.tools.mcp = true;
        settings_dirty = true;
    }
    if let Some(pid) = project_id.filter(|value| !value.trim().is_empty()) {
        store
            .set_chat_project(&chat.id, &pid)
            .map_err(|error| error.to_string())?;
        if let Ok(Some(project)) = store.get_project(&pid) {
            central_llm_core::apply_project_defaults(&mut chat.settings, &project);
            settings_dirty = true;
        }
    }
    if settings_dirty {
        let _ = store.update_chat_settings(&chat.id, &chat.settings);
        chat = store.get_chat(&chat.id).map_err(|error| error.to_string())?;
    }
    Ok(chat)
}

#[tauri::command]
pub fn set_message_plan_state(
    state: State<AppState>,
    message_id: String,
    plan_state: String,
) -> Result<(), String> {
    guard(&state.store)?
        .set_message_plan_state(&message_id, &plan_state)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn delete_chat(state: State<AppState>, id: String) -> Result<(), String> {
    guard(&state.store)?
        .delete_chat(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn update_chat_model(
    state: State<AppState>,
    id: String,
    provider: ProviderId,
    model_id: String,
) -> Result<Chat, String> {
    let store = guard(&state.store)?;
    let settings = store.get_settings().map_err(|error| error.to_string())?;
    let overrides = store.model_context_overrides().unwrap_or_default();
    let limit = context_limit(provider, &model_id, &settings, &overrides);
    store
        .update_chat_model(&id, provider, &model_id, limit)
        .map_err(|error| error.to_string())?;
    store.get_chat(&id).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn update_chat_settings(
    state: State<AppState>,
    id: String,
    settings: ChatSettings,
) -> Result<(), String> {
    guard(&state.store)?
        .update_chat_settings(&id, &settings)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn stage_attachment(state: State<AppState>, source_path: String) -> Result<Attachment, String> {
    let source = PathBuf::from(&source_path);
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Choose an image file.")?
        .to_string();
    let mime = mime_for(&source).ok_or("Attach a png, jpg, gif, or webp image.")?;
    let meta = std::fs::metadata(&source).map_err(|_| "Could not read that image.".to_string())?;
    if meta.len() > 20_000_000 {
        return Err("That image is larger than 20 MB.".into());
    }
    let root = runtime::attachment_root(&state.data_dir);
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let dest = root.join(format!("{stamp}-{name}"));
    std::fs::copy(&source, &dest).map_err(|error| format!("Could not copy that image. {error}"))?;
    Ok(Attachment {
        name,
        path: dest.display().to_string(),
        mime: mime.to_string(),
    })
}

#[tauri::command]
pub fn stage_attachment_bytes(
    state: State<AppState>,
    name: String,
    mime: String,
    data_base64: String,
) -> Result<Attachment, String> {
    let clean_mime = mime.trim().to_ascii_lowercase();
    let ext = match clean_mime.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => return Err("Paste or drop a png, jpg, gif, or webp image.".into()),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim())
        .map_err(|_| "Could not decode that image.".to_string())?;
    if bytes.is_empty() {
        return Err("That image was empty.".into());
    }
    if bytes.len() > 20_000_000 {
        return Err("That image is larger than 20 MB.".into());
    }
    let root = runtime::attachment_root(&state.data_dir);
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let safe_base: String = name
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        .collect();
    let base = if safe_base.is_empty() {
        format!("pasted-image.{ext}")
    } else if safe_base.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
        safe_base
    } else {
        format!("{safe_base}.{ext}")
    };
    let dest = root.join(format!("{stamp}-{base}"));
    std::fs::write(&dest, &bytes).map_err(|error| format!("Could not save pasted image. {error}"))?;
    Ok(Attachment {
        name: base,
        path: dest.display().to_string(),
        mime: if clean_mime == "image/jpg" {
            "image/jpeg".into()
        } else {
            clean_mime
        },
    })
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    content: String,
    attachment_paths: Vec<String>,
) -> Result<SendStarted, String> {
    let content = content.trim().to_string();
    if content.is_empty() && attachment_paths.is_empty() {
        return Err("Write a message first.".into());
    }
    let chat = guard(&state.store)?
        .get_chat(&chat_id)
        .map_err(|error| error.to_string())?;
    if chat.model_id.trim().is_empty() {
        return Err("Pick a model first.".into());
    }
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let origin = provider_origin(&state, chat.provider)?;
    let key = if chat.provider.needs_key() {
        KeychainStore
            .get_key(chat.provider.slug())
            .map_err(|error| error.to_string())?
            .unwrap_or_default()
    } else {
        String::new()
    };

    let mut user_images = Vec::new();
    let mut user_files = Vec::new();
    for path in &attachment_paths {
        let (file, image) = load_image(&state.data_dir, path)?;
        user_files.push(file);
        user_images.push(image);
    }

    let overrides = guard(&state.store)?
        .model_context_overrides()
        .unwrap_or_default();
    let has_new_images = !user_images.is_empty();
    vision_gate(
        &settings,
        &overrides,
        chat.provider,
        &chat.model_id,
        has_new_images,
    )?;
    let model_accepts_images = vision_gate(
        &settings,
        &overrides,
        chat.provider,
        &chat.model_id,
        true,
    )
    .is_ok();

    let mut outgoing = Vec::new();
    for message in &chat.messages {
        let mut images = Vec::new();
        if model_accepts_images {
            for file in &message.attachments {
                if let Ok((_, image)) = load_image(&state.data_dir, &file.path) {
                    images.push(image);
                }
            }
        }
        push_history_message(&mut outgoing, message, images);
    }
    let mut user_turn = OutgoingMessage::text("user", content.clone());
    user_turn.images = user_images;
    outgoing.push(user_turn);

    let user = new_message("user", &content, user_files, None, None);
    let mut assistant = new_message(
        "assistant",
        "",
        Vec::new(),
        Some(chat.provider),
        Some(chat.model_id.clone()),
    );
    if chat.settings.plan {
        assistant.plan_mode = true;
        assistant.plan_state = "pending".into();
    }
    let title = if chat.messages.is_empty() || chat.title == "New chat" {
        title_from_message(&content)
    } else {
        chat.title.clone()
    };
    if chat.provider == ProviderId::Local {
        let mut process = guard(&state.llama)?;
        sync_runtime(
            &app,
            &mut process,
            &settings,
            &overrides,
            Some(&chat.model_id),
        )?;
    }
    let mut limit = context_limit(chat.provider, &chat.model_id, &settings, &overrides);
    let prior_parts: Vec<String> = chat
        .messages
        .iter()
        .map(|message| message.content.clone())
        .chain(std::iter::once(content.clone()))
        .collect();
    let prior_tokens = estimate_thread_tokens(&prior_parts);
    if chat.provider == ProviderId::Local && prior_tokens.saturating_add(1_024) > limit {
        if let central_llm_core::SmartContextDecision::Upgrade { next_context, .. } =
            try_smart_context_upgrade(
                &app,
                &chat.id,
                &chat.model_id,
                limit,
                prior_tokens.saturating_add(1_536),
                false,
            )
        {
            limit = next_context;
        }
    }
    {
        let store = guard(&state.store)?;
        store
            .insert_message(&chat.id, &user)
            .map_err(|error| error.to_string())?;
        store
            .insert_message(&chat.id, &assistant)
            .map_err(|error| error.to_string())?;
        store
            .touch_chat(&chat.id, Some(&title), chat.context_used, limit)
            .map_err(|error| error.to_string())?;
    }

    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut cancels = guard(&state.cancels)?;
        if let Some(previous) = cancels.insert(chat.id.clone(), flag.clone()) {
            previous.store(true, Ordering::Relaxed);
        }
    }

    let request = CompletionRequest {
        provider: chat.provider,
        model: chat.model_id.clone(),
        messages: outgoing,
        settings: chat.settings.clone(),
        origin,
        tools: Vec::new(),
    };
    let client = state.client.clone();
    let chat_id = chat.id.clone();
    let assistant_id = assistant.id.clone();
    let app_task = app.clone();
    tauri::async_runtime::spawn(async move {
        run_stream(
            app_task,
            client,
            request,
            key,
            flag,
            chat_id,
            assistant_id,
            title,
            limit,
            prior_tokens,
        )
        .await;
    });

    Ok(SendStarted {
        user,
        assistant,
        title: title_from_message_if_needed(&chat, &content),
    })
}

fn title_from_message_if_needed(chat: &Chat, content: &str) -> String {
    if chat.messages.is_empty() || chat.title == "New chat" {
        title_from_message(content)
    } else {
        chat.title.clone()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn compact_tool_args_json(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        match val {
            Value::Object(map) => {
                if trimmed.len() <= 1_200 {
                    return trimmed.to_string();
                }
                let mut compact = serde_json::Map::new();
                for (k, v) in map {
                    if let Some(s) = v.as_str() {
                        if s.chars().count() > 400 {
                            let excerpt = truncate_chars(s, 360);
                            compact.insert(k, Value::String(format!("{excerpt} (truncated in history)")));
                            continue;
                        }
                    }
                    compact.insert(k, v);
                }
                return serde_json::to_string(&Value::Object(compact)).unwrap_or_else(|_| "{}".into());
            }
            other => {
                if trimmed.len() <= 1_200 {
                    return serde_json::to_string(&other).unwrap_or_else(|_| "{}".into());
                }
                return serde_json::json!({ "summary": truncate_chars(trimmed, 300) }).to_string();
            }
        }
    }
    if trimmed.is_empty() {
        "{}".into()
    } else {
        serde_json::json!({ "summary": truncate_chars(trimmed, 300) }).to_string()
    }
}

fn compact_tool_result_text(result: Option<&str>) -> String {
    let trimmed = result.unwrap_or("").trim();
    if trimmed.is_empty() {
        "done".into()
    } else {
        truncate_chars(trimmed, 450)
    }
}

/// Compact older tool results in long Orchestrator runs so multi-phase jobs do not overflow 32k context.
fn compact_old_tool_messages(messages: &mut [OutgoingMessage], keep_recent: usize) {
    let total = messages.len();
    if total <= keep_recent {
        return;
    }
    let cutoff = total.saturating_sub(keep_recent);
    for msg in messages.iter_mut().take(cutoff) {
        if msg.role == "tool" && msg.content.chars().count() > 320 {
            msg.content = format!(
                "{} [compacted older tool output]",
                truncate_chars(&msg.content, 260)
            );
        }
        if msg.role == "user" && msg.content.starts_with("[Desktop visual observation]") {
            msg.images.clear();
        }
    }
}

fn push_history_message(
    outgoing: &mut Vec<OutgoingMessage>,
    message: &ChatMessage,
    images: Vec<ImagePart>,
) {
    let mut replayed_calls = false;
    if message.role == "assistant" && !message.tool_steps.is_empty() {
        let usable: Vec<(usize, &ToolStep)> = message
            .tool_steps
            .iter()
            .enumerate()
            .filter(|(_, step)| !step.name.trim().is_empty() && step.status != "running")
            .collect();
        if !usable.is_empty() {
            replayed_calls = true;
            let mut calls = Vec::with_capacity(usable.len());
            let mut tool_replies = Vec::with_capacity(usable.len());
            for (idx, step) in usable {
                let id = if step.id.trim().is_empty() {
                    format!("hist-{}-{idx}", message.id)
                } else {
                    step.id.clone()
                };
                calls.push(ToolCall {
                    index: idx as u32,
                    id: id.clone(),
                    name: step.name.clone(),
                    arguments: compact_tool_args_json(&step.arguments),
                });
                let mut tool_msg = OutgoingMessage::text(
                    "tool",
                    compact_tool_result_text(step.result.as_deref()),
                );
                tool_msg.tool_call_id = Some(id);
                tool_msg.tool_name = Some(step.name.clone());
                tool_replies.push(tool_msg);
            }
            let mut call_msg = OutgoingMessage::text("assistant", String::new());
            call_msg.tool_calls = calls;
            outgoing.push(call_msg);
            outgoing.extend(tool_replies);
        }
    }
    if replayed_calls && message.content.trim().is_empty() && images.is_empty() {
        return;
    }
    let mut item = OutgoingMessage::text(message.role.clone(), message.content.clone());
    item.images = images;
    outgoing.push(item);
}

fn looks_like_fabricated_media_reply(
    text: &str,
    comfy_enabled: bool,
    steps_taken: usize,
) -> bool {
    if !comfy_enabled || steps_taken > 0 {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let names_media_file = [".png", ".jpg", ".jpeg", ".webp", ".mp4", "qwen_image_"]
        .iter()
        .any(|pat| lower.contains(pat));
    let claims_generation = [
        "generated",
        "all files saved",
        "saved to",
        "rough sketches complete",
        "generation complete",
        "output file",
        "art_assets",
    ]
    .iter()
    .any(|pat| lower.contains(pat));
    names_media_file && claims_generation
}

pub(crate) async fn stream_until_loaded<F>(
    client: &reqwest::Client,
    request: &central_llm_core::CompletionRequest,
    key: &str,
    flag: &AtomicBool,
    halt: &AtomicBool,
    mut on_piece: F,
) -> Result<central_llm_core::StreamOutcome, central_llm_core::CoreError>
where
    F: FnMut(&StreamPiece),
{
    let mut delay = 400u64;
    let mut attempt = 0u32;
    loop {
        match stream_completion(client, request, key, flag, halt, &mut on_piece).await {
            Err(error) if attempt < 7 && is_model_loading_error(&error.to_string()) => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(delay)).await;
                delay = (delay * 2).min(4_000);
            }
            other => return other,
        }
    }
}

async fn run_stream(
    app: AppHandle,
    client: reqwest::Client,
    mut request: CompletionRequest,
    key: String,
    flag: Arc<AtomicBool>,
    chat_id: String,
    assistant_id: String,
    title: String,
    limit: u32,
    prior_tokens: u32,
) {
    struct StreamCancelGuard<'a> {
        app: &'a AppHandle,
        chat_id: String,
        flag: &'a Arc<AtomicBool>,
    }
    impl Drop for StreamCancelGuard<'_> {
        fn drop(&mut self) {
            if let Some(state) = self.app.try_state::<AppState>() {
                if let Ok(mut cancels) = state.cancels.lock() {
                    let should_remove = cancels
                        .get(&self.chat_id)
                        .is_some_and(|existing| Arc::ptr_eq(existing, self.flag));
                    if should_remove {
                        cancels.remove(&self.chat_id);
                    }
                }
            }
        }
    }
    let _cancel_guard = StreamCancelGuard {
        app: &app,
        chat_id: chat_id.clone(),
        flag: &flag,
    };

    let settings = app
        .state::<AppState>()
        .store
        .lock()
        .ok()
        .and_then(|store| store.get_settings().ok());
    let Some(settings) = settings else {
        return;
    };
    if request.provider == ProviderId::Local {
        let overrides = app
            .state::<AppState>()
            .store
            .lock()
            .ok()
            .and_then(|store| store.model_context_overrides().ok())
            .unwrap_or_default();
        let models = runtime::prepared_models(&settings, &overrides);
        let known = models
            .iter()
            .find(|model| model.id == request.model || model.name == request.model);
        if let Some(model) = known {
            if model.tags.iter().any(|tag| tag == "Incomplete file") {
                error_before_stream(
                    &app,
                    &chat_id,
                    &assistant_id,
                    &title,
                    limit,
                    central_llm_core::INCOMPLETE_MODEL,
                );
                return;
            }
        }
        let refuse = match known {
            Some(model) => !model.chat_capable,
            None => !is_chat_gguf(None, &request.model, false),
        };
        if refuse {
            error_before_stream(
                &app,
                &chat_id,
                &assistant_id,
                &title,
                limit,
                &format!(
                    "{} is not a chat model. TTS and embedding GGUFs stay in the models folder and are left out of the chat picker.",
                    request.model
                ),
            );
            return;
        }
    }
    request.tools = collect_tools(&request.settings, &settings);
    if !request.settings.agent_id.is_empty() {
        if let Ok(store) = app.state::<AppState>().store.lock() {
            if let Ok(Some(agent)) = store.get_agent(&request.settings.agent_id) {
                request.tools = central_llm_core::restrict_tools(request.tools, &agent.tools);
            }
        }
    }
    for note in crate::helpers::studio_notes(&app, &client, &settings, &request, &chat_id).await {
        request.messages.insert(0, OutgoingMessage::text("system", note));
    }
    if request.settings.plan && !request.settings.orchestrator {
        request.messages.insert(
            0,
            OutgoingMessage::text("system", central_llm_core::plan_mode_instructions()),
        );
    }
    if request.settings.orchestrator {
        request.messages.insert(
            0,
            OutgoingMessage::text(
                "system",
                central_llm_core::orchestrator_mode_instructions(&request.settings.workspace),
            ),
        );
    }
    if request.settings.code || !request.settings.workspace.trim().is_empty() {
        let folder = request.settings.workspace.trim();
        let note = if folder.is_empty() {
            "Code mode is on, but no workspace folder is chosen yet.".to_string()
        } else {
            let max_brief = if request.settings.orchestrator { 6_000 } else { 12_000 };
            let budget = ((limit as usize).saturating_mul(4).saturating_mul(25) / 100).min(max_brief);
            let brief = crate::code_workspace::project_brief(std::path::Path::new(folder), budget.max(3_000));
            format!(
                "Workspace: {folder}. Cite paths from the project files below. Do not say a listed file likely exists. Use code_read, code_list, or files to read full file contents on demand; other enabled tools remain available whenever relevant.\n\n{brief}"
            )
        };
        request
            .messages
            .insert(0, OutgoingMessage::text("system", note));
    }
    let (latest_image_path, saved_workflows) = if let Ok(store) = app.state::<AppState>().store.lock() {
        let latest = store.get_chat(&chat_id).ok().and_then(|chat| {
            chat.messages.iter().rev().find_map(|msg| {
                msg.attachments.iter().rev().find_map(|att| {
                    let trimmed = att.path.trim();
                    if att.mime.starts_with("image/") && !trimmed.is_empty() {
                        Some(trimmed.to_string())
                    } else {
                        None
                    }
                })
            })
        });
        let workflows = store.list_workflows().unwrap_or_default();
        (latest, workflows)
    } else {
        (None, Vec::new())
    };
    let request_has_images = request.messages.iter().any(|m| !m.images.is_empty());
    if request_has_images {
        if let Some(ref img_path) = latest_image_path {
            request.messages.insert(
                0,
                OutgoingMessage::text(
                    "system",
                    format!(
                        "The user attached an image to this conversation ({img_path}). Visually inspect the attached image directly before answering, proposing designs, or editing it."
                    ),
                ),
            );
        }
    }
    if !request.tools.is_empty() {
        if request
            .tools
            .iter()
            .any(|tool| tool.name == "list_comfy_workflows" || tool.name == "run_comfy_workflow")
        {
            let has_run = request
                .tools
                .iter()
                .any(|tool| tool.name == "run_comfy_workflow");
            request.messages.insert(
                0,
                OutgoingMessage::text(
                    "system",
                    central_llm_core::build_comfy_media_policy(
                        &saved_workflows,
                        has_run,
                        latest_image_path.as_deref(),
                    ),
                ),
            );
        }
        request.messages.insert(
            0,
            OutgoingMessage::text(
                "system",
                tool_guidance(
                    &settings.approved_folders,
                    request
                        .tools
                        .iter()
                        .any(|tool| tool.name == "get_app_state"),
                ),
            ),
        );
    }
    let mut limit = limit;
    let mut steps: Vec<ToolStep> = Vec::new();
    let mut final_text = String::new();
    let mut final_thinking = String::new();
    let mut error = None;
    let mut cancelled = false;
    let mut used = prior_tokens;
    let mut finish_reason: Option<String> = None;
    let mut prompt_tokens: Option<u32> = None;
    let mut completion_tokens: Option<u32> = None;
    let mut last_ttft_ms: u32 = 0;
    let mut last_gen_tps: f64 = 0.0;
    let mut thinking_started_at = String::new();
    let mut thinking_finished_at = String::new();
    let mut thinking_open = false;

    for smart_attempt in 0..3u8 {
    let mut still_loading = false;
    error = None;
    finish_reason = None;
    prompt_tokens = None;
    completion_tokens = None;
    final_text.clear();
    final_thinking.clear();
    thinking_open = false;

    if request.provider == ProviderId::Local {
        let deadline = Instant::now() + Duration::from_secs(180);
        let mut ready = false;
        let mut stopped = String::new();
        while Instant::now() < deadline {
            if runtime::health_ready(&client, &request.origin).await {
                ready = true;
                break;
            }
            if let Ok(mut process) = app.state::<AppState>().llama.lock() {
                if process.bundled_exited() {
                    stopped = explain_model_error(
                        &app,
                        request.provider,
                        "llama-server stopped while loading the model.".into(),
                    );
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        if !ready {
            still_loading = true;
            error = Some(if stopped.is_empty() {
                explain_model_error(
                    &app,
                    request.provider,
                    "The model is still loading. llama-server did not report healthy in time.".into(),
                )
            } else {
                stopped
            });
        }
    }

    if !still_loading {
    app.state::<AppState>()
        .desktop_stop
        .store(false, Ordering::Relaxed);
    if let Ok(mut slot) = app.state::<AppState>().desktop_chat.lock() {
        *slot = Some(chat_id.clone());
    }
    let model_can_see_images = if request.provider == ProviderId::Local {
        let overrides = app
            .state::<AppState>()
            .store
            .lock()
            .ok()
            .and_then(|store| store.model_context_overrides().ok())
            .unwrap_or_default();
        runtime::prepared_models(&settings, &overrides)
            .into_iter()
            .find(|model| model.id == request.model)
            .and_then(|model| model.mmproj_path)
            .is_some()
    } else {
        central_llm_core::desktop_can_see(request.provider, &request.model, true).is_ok()
    };
    let mut repeats = RepeatGuard::default();
    let mut steps_used = 0usize;
    let mut force_answer = false;
    let mut json_tool_retries = 0u8;
    let mut fabrication_retries = 0u8;
    let comfy_tool_available = request.tools.iter().any(|t| t.name == "run_comfy_workflow");
    let halt = Arc::new(AtomicBool::new(false));
    let configured_cap = settings.agent_step_cap.clamp(1, 100) as usize;
    let step_cap = if request.settings.orchestrator {
        settings.orchestrator_step_cap.clamp(25, 500) as usize
    } else if request.settings.code {
        configured_cap.max(MAX_TOOL_STEPS)
    } else {
        configured_cap
    };
    for _ in 0..step_cap {
        if flag.load(Ordering::Relaxed)
            || app.state::<AppState>().desktop_stop.load(Ordering::Relaxed)
        {
            cancelled = true;
            break;
        }
        // Keep long Orchestrator runs within context by compacting older tool outputs between phases.
        if request.settings.orchestrator && steps_used > 0 && steps_used % 12 == 0 {
            compact_old_tool_messages(&mut request.messages, 10);
        }
        if force_answer {
            request.tools.clear();
            request.messages.push(OutgoingMessage::text(
                "user",
                "Stop calling tools. Answer the user now from the files you already read.",
            ));
        }
        let mut text = String::new();
        let mut thinking = String::new();
        let mut last_save = Instant::now();
        let save_app = app.clone();
        let save_id = assistant_id.clone();
        let chat_for_delta = chat_id.clone();
        let message_for_delta = assistant_id.clone();
        let mut result = stream_until_loaded(&client, &request, &key, &flag, &halt, |piece| {
            match piece {
                StreamPiece::Text(chunk) => {
                    text.push_str(chunk);
                    if central_llm_core::is_repetition_loop(&text) {
                        halt.store(true, Ordering::Relaxed);
                    }
                    let _ = app.emit(
                        "chat-delta",
                        ChatDelta {
                            chat_id: chat_for_delta.clone(),
                            message_id: message_for_delta.clone(),
                            text: chunk.clone(),
                            thinking: String::new(),
                        },
                    );
                }
                StreamPiece::Thinking(chunk) => {
                    if thinking_started_at.is_empty() {
                        thinking_started_at = central_llm_core::now_stamp();
                    }
                    thinking_open = true;
                    thinking.push_str(chunk);
                    let _ = app.emit(
                        "chat-delta",
                        ChatDelta {
                            chat_id: chat_for_delta.clone(),
                            message_id: message_for_delta.clone(),
                            text: String::new(),
                            thinking: chunk.clone(),
                        },
                    );
                }
                StreamPiece::Usage { .. }
                | StreamPiece::Timings { .. }
                | StreamPiece::Error(_)
                | StreamPiece::Finish(_)
                | StreamPiece::ToolDelta { .. } => {}
            }
            if last_save.elapsed() > Duration::from_millis(700) {
                persist_partial(&save_app, &save_id, &text, &thinking);
                last_save = Instant::now();
            }
        })
        .await;

        let tool_json_parse_err = match &result {
            Err(failure) => {
                let msg = failure.to_string();
                msg.contains("Failed to parse tool call arguments as JSON")
                    || msg.contains("json.exception.parse_error")
            }
            Ok(outcome) => outcome
                .error
                .as_deref()
                .is_some_and(|msg| {
                    msg.contains("Failed to parse tool call arguments as JSON")
                        || msg.contains("json.exception.parse_error")
                }),
        };
        if tool_json_parse_err && !request.tools.is_empty() && !flag.load(Ordering::Relaxed) {
            if request.provider == ProviderId::Local && json_tool_retries < 2 {
                json_tool_retries += 1;
                if request.settings.max_tokens < 8_192 {
                    request.settings.max_tokens = 8_192;
                }
                request.messages.push(OutgoingMessage::text(
                    "user",
                    "Your previous tool call was cut off or had invalid JSON (usually because the payload was too long for a single JSON string). Keep each tool call concise (under ~2,500 chars): split large files across multiple `file_write` calls using `append: true`, or write a short Python script and run it via `shell`. Retry with valid JSON now.",
                ));
                continue;
            }
            let tool_names: Vec<String> = request.tools.iter().map(|t| t.name.clone()).collect();
            let mut fallback_req = request.clone();
            fallback_req.tools.clear();
            fallback_req.messages.push(OutgoingMessage::text(
                "user",
                format!(
                    "Native tool-call JSON failed to parse. Reply cleanly in plain text, OR if you need to call one tool ({}), output ONLY a single concise valid JSON object with properly escaped quotes (split large files with append=true or use a short Python script).",
                    tool_names.join(", ")
                ),
            ));
            text.clear();
            thinking.clear();
            halt.store(false, Ordering::Relaxed);
            result = stream_until_loaded(&client, &fallback_req, &key, &flag, &halt, |piece| {
                match piece {
                    StreamPiece::Text(chunk) => {
                        text.push_str(chunk);
                        if central_llm_core::is_repetition_loop(&text) {
                            halt.store(true, Ordering::Relaxed);
                        }
                        let _ = app.emit(
                            "chat-delta",
                            ChatDelta {
                                chat_id: chat_for_delta.clone(),
                                message_id: message_for_delta.clone(),
                                text: chunk.clone(),
                                thinking: String::new(),
                            },
                        );
                    }
                    StreamPiece::Thinking(chunk) => {
                        if thinking_started_at.is_empty() {
                            thinking_started_at = central_llm_core::now_stamp();
                        }
                        thinking_open = true;
                        thinking.push_str(chunk);
                        let _ = app.emit(
                            "chat-delta",
                            ChatDelta {
                                chat_id: chat_for_delta.clone(),
                                message_id: message_for_delta.clone(),
                                text: String::new(),
                                thinking: chunk.clone(),
                            },
                        );
                    }
                    StreamPiece::Usage { .. }
                    | StreamPiece::Timings { .. }
                    | StreamPiece::Error(_)
                    | StreamPiece::Finish(_)
                    | StreamPiece::ToolDelta { .. } => {}
                }
                if last_save.elapsed() > Duration::from_millis(700) {
                    persist_partial(&save_app, &save_id, &text, &thinking);
                    last_save = Instant::now();
                }
            })
            .await;
        }

        let outcome = match result {
            Ok(outcome) => outcome,
            Err(failure) => {
                error = Some(explain_model_error(
                    &app,
                    request.provider,
                    failure.to_string(),
                ));
                break;
            }
        };
        if outcome.error.is_some() && outcome.tool_calls.is_empty() {
            error = Some(explain_model_error(
                &app,
                request.provider,
                outcome.error.clone().unwrap_or_default(),
            ));
            final_text = outcome.text;
            final_thinking = outcome.thinking;
            break;
        }
        final_text = outcome.text;
        if halt.load(Ordering::Relaxed) && !final_text.contains("Stopped because the reply started repeating") {
            final_text.push_str("\n\nStopped because the reply started repeating.");
            final_thinking = outcome.thinking;
            break;
        }
        final_thinking = outcome.thinking;
        cancelled = outcome.cancelled;
        if let Some(reason) = outcome.finish_reason.clone() {
            finish_reason = Some(reason);
        }
        if let Some(prompt) = outcome.prompt_tokens {
            used = prompt;
            prompt_tokens = Some(prompt);
        }
        if let Some(completion) = outcome.completion_tokens {
            completion_tokens = Some(completion);
        }
        if let Some(ms) = outcome.ttft_ms {
            if last_ttft_ms == 0 {
                last_ttft_ms = ms;
            }
        }
        if let Some(tps) = outcome.gen_tps {
            if tps > 0.0 {
                last_gen_tps = tps;
            }
        }
        if thinking_open {
            thinking_finished_at = central_llm_core::now_stamp();
            thinking_open = false;
        }
        if cancelled || force_answer {
            break;
        }
        let (calls, cleaned) = calls_from_outcome(&outcome.tool_calls, &final_text);
        if calls.is_empty() {
            if fabrication_retries == 0
                && looks_like_fabricated_media_reply(&final_text, comfy_tool_available, steps.len())
            {
                fabrication_retries += 1;
                let _ = app.emit(
                    "chat-stream-reset",
                    serde_json::json!({
                        "chatId": chat_id,
                        "messageId": assistant_id,
                        "contextLimit": limit,
                        "note": "Caught unexecuted image summary — retrying with real ComfyUI tool calls…",
                    }),
                );
                request.messages.push(OutgoingMessage::text("assistant", final_text.clone()));
                request.messages.push(OutgoingMessage::text(
                    "user",
                    "STOP: You claimed image files were generated or saved without calling `run_comfy_workflow` (0 tool calls were executed). Do NOT fabricate filenames or summary tables. Invoke `run_comfy_workflow` right now to generate the real images.",
                ));
                continue;
            }
            break;
        }
        final_text = cleaned;
        let from_text = outcome.tool_calls.is_empty();
        let mut assistant_turn = OutgoingMessage::text("assistant", final_text.clone());
        assistant_turn.tool_calls = calls.clone();
        request.messages.push(assistant_turn);
        let mut recap = String::from("Tool results. Use these and do not read the same path again.\n");
        let mut pending_cloud_spawns: Vec<ToolCall> = Vec::new();
        let mut pending_visual_image: Option<central_llm_core::ImagePart> = None;
        let total_calls = calls.len();
        for (call_idx, call) in calls.into_iter().enumerate() {
            if call.name == "spawn_subagent"
                && crate::helpers::is_cloud_parallel_spawn(&app, &request, &call.arguments)
            {
                pending_cloud_spawns.push(call);
                let is_last = call_idx + 1 == total_calls;
                if pending_cloud_spawns.len() >= central_llm_core::MAX_PARALLEL_CLOUD_HELPERS || is_last {
                    flush_cloud_spawns(
                        &app,
                        &client,
                        &mut request,
                        &key,
                        flag.as_ref(),
                        &settings,
                        &chat_id,
                        &assistant_id,
                        &mut steps,
                        &mut steps_used,
                        step_cap,
                        &mut force_answer,
                        &mut recap,
                        std::mem::take(&mut pending_cloud_spawns),
                    )
                    .await;
                }
                if force_answer {
                    break;
                }
                continue;
            }
            if !pending_cloud_spawns.is_empty() {
                flush_cloud_spawns(
                    &app,
                    &client,
                    &mut request,
                    &key,
                    flag.as_ref(),
                    &settings,
                    &chat_id,
                    &assistant_id,
                    &mut steps,
                    &mut steps_used,
                    step_cap,
                    &mut force_answer,
                    &mut recap,
                    std::mem::take(&mut pending_cloud_spawns),
                )
                .await;
                if force_answer {
                    break;
                }
            }
            let mut step = ToolStep {
                id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                result: None,
                status: "running".into(),
                started_at: Some(central_llm_core::now_stamp()),
                finished_at: None,
                preview: None,
                children: Vec::new(),
            };
            if let Some(reason) = approval_reason_for_call(
                &settings,
                &request.settings,
                &call.name,
                &call.arguments,
            ) {
                if call.name == "update_settings" {
                    match crate::app_tools::describe_setting_change(&app, &chat_id, &call.arguments)
                    {
                        Ok(summary) => step.arguments = summary,
                        Err(reason) => {
                            step.finished_at = Some(central_llm_core::now_stamp());
                            step.status = "error".into();
                            step.result = Some(reason.clone());
                            steps.push(step.clone());
                            emit_step(&app, &chat_id, &assistant_id, &step);
                            let mut rejected = OutgoingMessage::text("tool", reason);
                            rejected.tool_call_id = Some(call.id);
                            rejected.tool_name = Some(call.name);
                            request.messages.push(rejected);
                            continue;
                        }
                    }
                } else if request.settings.orchestrator {
                    step.arguments = format!("⚠ {reason}\n{}", step.arguments);
                }
                step.status = "approval".into();
                emit_step(&app, &chat_id, &assistant_id, &step);
                let approved = matches!(
                    wait_approval(&app, &call.id).await,
                    ApprovalReply::Allow | ApprovalReply::AllowAll
                );
                if !approved {
                    step.finished_at = Some(central_llm_core::now_stamp());
                    step.status = "denied".into();
                    step.result = Some("You denied this.".into());
                    steps.push(step.clone());
                    emit_step(&app, &chat_id, &assistant_id, &step);
                    let mut denied = OutgoingMessage::text("tool", "The user denied this action.");
                    denied.tool_call_id = Some(call.id);
                    denied.tool_name = Some(call.name);
                    request.messages.push(denied);
                    continue;
                }
            }
            if call.name == "remember" && !settings.memory_auto && !request.settings.orchestrator {
                if let Ok(fact) = central_llm_core::fact_text(&call.arguments) {
                    step.arguments = format!("Remember \"{fact}\"");
                }
                step.status = "approval".into();
                emit_step(&app, &chat_id, &assistant_id, &step);
                let approved = matches!(
                    wait_approval(&app, &call.id).await,
                    ApprovalReply::Allow | ApprovalReply::AllowAll
                );
                if !approved {
                    step.finished_at = Some(central_llm_core::now_stamp());
                    step.status = "denied".into();
                    step.result = Some("You skipped this fact.".into());
                    steps.push(step.clone());
                    emit_step(&app, &chat_id, &assistant_id, &step);
                    let mut denied = OutgoingMessage::text("tool", "The user did not keep that fact.");
                    denied.tool_call_id = Some(call.id);
                    denied.tool_name = Some(call.name);
                    request.messages.push(denied);
                    continue;
                }
            }
            if call.name == "spawn_subagent" {
                let room = step_cap.saturating_sub(steps_used);
                let output = crate::helpers::run_helper(
                    &app,
                    &client,
                    &request,
                    &key,
                    flag.as_ref(),
                    &settings,
                    &chat_id,
                    &call.arguments,
                    room,
                    |children| {
                        step.children = children.to_vec();
                        emit_step(&app, &chat_id, &assistant_id, &step);
                    },
                )
                .await;
                steps_used += output.steps_used.max(1);
                step.children = output.children;
                step.arguments = output.title.clone();
                step.finished_at = Some(central_llm_core::now_stamp());
                step.status = "done".into();
                step.result = Some(output.text.clone());
                steps.push(step.clone());
                emit_step(&app, &chat_id, &assistant_id, &step);
                let mut tool_message = OutgoingMessage::text("tool", output.text);
                tool_message.tool_call_id = Some(call.id.clone());
                tool_message.tool_name = Some(call.name.clone());
                request.messages.push(tool_message);
                if steps_used >= step_cap {
                    force_answer = true;
                }
                continue;
            }
            steps_used += 1;
            let decision = if steps_used > step_cap {
                RepeatDecision::StopTools
            } else {
                repeats.decide(&call.name, &call.arguments)
            };
            if matches!(decision, RepeatDecision::StopTools) || steps_used >= step_cap {
                force_answer = true;
            }
            let (result_text, result_preview) = match decision {
                RepeatDecision::Run => {
                    emit_step(&app, &chat_id, &assistant_id, &step);
                    let outcome = run_tool_full(
                        &app,
                        &call.name,
                        &call.arguments,
                        &settings,
                        &chat_id,
                        flag.as_ref(),
                        request.settings.orchestrator,
                    )
                    .await;
                    if let Some(img) = outcome.image {
                        pending_visual_image = Some(img);
                    }
                    (outcome.text, outcome.preview)
                }
                RepeatDecision::AlreadySeen => (ALREADY_READ.to_string(), None),
                RepeatDecision::StopTools => (
                    if steps_used > step_cap {
                        STEP_LIMIT_REACHED.to_string()
                    } else {
                        ALREADY_READ.to_string()
                    },
                    None,
                ),
            };
            step.finished_at = Some(central_llm_core::now_stamp());
            step.status = "done".into();
            step.result = Some(result_text.clone());
            step.preview = result_preview;
            steps.push(step.clone());
            emit_step(&app, &chat_id, &assistant_id, &step);
            let excerpt: String = result_text.chars().take(6_000).collect();
            let mut tool_message = OutgoingMessage::text("tool", result_text);
            tool_message.tool_call_id = Some(call.id.clone());
            tool_message.tool_name = Some(call.name.clone());
            request.messages.push(tool_message);
            recap.push_str(&format!("\n{} {}\n{excerpt}\n", call.name, call.arguments));
            if force_answer {
                break;
            }
        }
        if !pending_cloud_spawns.is_empty() && !force_answer {
            flush_cloud_spawns(
                &app,
                &client,
                &mut request,
                &key,
                flag.as_ref(),
                &settings,
                &chat_id,
                &assistant_id,
                &mut steps,
                &mut steps_used,
                step_cap,
                &mut force_answer,
                &mut recap,
                pending_cloud_spawns,
            )
            .await;
        }
        if from_text {
            request.messages.push(OutgoingMessage::text("user", recap));
        }
        if let Some(img) = pending_visual_image.take() {
            if model_can_see_images {
                // Prune older desktop screenshot images so repeated screen inspections never blow VRAM/context.
                for msg in &mut request.messages {
                    if msg.role == "user" && msg.content.starts_with("[Desktop visual observation]") {
                        msg.images.clear();
                    }
                }
                let mut obs = OutgoingMessage::text(
                    "user",
                    "[Desktop visual observation] Here is the latest annotated desktop screenshot (cyan coordinate grid + amber UIA element numbers matching the list above). Continue executing the task.",
                );
                obs.images = vec![img];
                request.messages.push(obs);
            }
        }
        if let Ok(store) = app.state::<AppState>().store.lock() {
            let _ = store.save_tool_steps(
                &assistant_id,
                &final_text,
                if final_thinking.is_empty() {
                    None
                } else {
                    Some(final_thinking.as_str())
                },
                &steps,
            );
        }
    }
    crate::desktop::end_desktop_banner(&app);
    app.state::<AppState>()
        .desktop_stop
        .store(false, Ordering::Relaxed);
    if let Ok(mut slot) = app.state::<AppState>().desktop_chat.lock() {
        if slot.as_deref() == Some(chat_id.as_str()) {
            *slot = None;
        }
    }
    }

    let reply_end_check = classify_reply(
        cancelled,
        error.as_deref(),
        finish_reason.as_deref(),
        prompt_tokens.or(Some(prior_tokens)),
        completion_tokens,
        request.settings.max_tokens,
        limit,
    );
    if !cancelled && reply_end_check.status == "cut_off" && reply_end_check.reason == "context limit" {
        if request.provider == ProviderId::Local {
            let needed = used
                .max(prior_tokens)
                .saturating_add(request.settings.max_tokens.min(2_048))
                .max(limit.saturating_add(1));
            if smart_attempt < 2 {
                match try_smart_context_upgrade(
                    &app,
                    &chat_id,
                    &request.model,
                    limit,
                    needed,
                    true,
                ) {
                    central_llm_core::SmartContextDecision::Upgrade {
                        next_context,
                        note,
                        ..
                    } => {
                        limit = next_context;
                        let _ = app.emit(
                            "chat-stream-reset",
                            serde_json::json!({
                                "chatId": chat_id,
                                "messageId": assistant_id,
                                "contextLimit": next_context,
                                "note": note,
                            }),
                        );
                        continue;
                    }
                    central_llm_core::SmartContextDecision::MaxedOut {
                        current_context,
                        kv_quant,
                        vram_mib,
                        model_max,
                        reason,
                    } => {
                        let _ = app.emit(
                            "context-limit-reached",
                            serde_json::json!({
                                "chatId": chat_id,
                                "messageId": assistant_id,
                                "modelId": request.model,
                                "contextLimit": current_context,
                                "kvQuant": kv_quant,
                                "vramMib": vram_mib,
                                "modelMax": model_max,
                                "reason": reason,
                            }),
                        );
                    }
                    central_llm_core::SmartContextDecision::Fits { .. } => {}
                }
            } else {
                let _ = app.emit(
                    "context-limit-reached",
                    serde_json::json!({
                        "chatId": chat_id,
                        "messageId": assistant_id,
                        "modelId": request.model,
                        "contextLimit": limit,
                        "kvQuant": "q8_0",
                        "vramMib": (runtime::detect_vram_bytes() / (1024 * 1024)) as u32,
                        "modelMax": limit,
                        "reason": "This local model is at its safe GPU VRAM context ceiling. Summarize earlier messages, start a fresh chat, or switch to a cloud model.",
                    }),
                );
            }
        } else {
            let _ = app.emit(
                "context-limit-reached",
                serde_json::json!({
                    "chatId": chat_id,
                    "messageId": assistant_id,
                    "modelId": request.model,
                    "contextLimit": limit,
                    "kvQuant": "",
                    "vramMib": 0u32,
                    "modelMax": limit,
                    "reason": "This conversation reached the model's context limit. Summarize earlier messages, start a fresh chat, or switch to a larger cloud model.",
                }),
            );
        }
    }
    break;
    }

    if thinking_open && thinking_finished_at.is_empty() {
        thinking_finished_at = central_llm_core::now_stamp();
    }
    if final_text.trim().is_empty() {
        if let Some(message) = error.clone() {
            final_text = message;
        }
    }
    if error.is_none()
        && !cancelled
        && final_text.trim().is_empty()
        && final_thinking.trim().is_empty()
        && steps.is_empty()
    {
        let message = if request.provider == ProviderId::Local {
            "llama-server returned an empty reply.".to_string()
        } else if request.provider == ProviderId::Ollama
            || request.provider == ProviderId::OllamaCloud
        {
            "Ollama returned an empty reply.".to_string()
        } else {
            String::new()
        };
        if !message.is_empty() {
            error = Some(explain_model_error(&app, request.provider, message));
        }
    }
    let reply_end = classify_reply(
        cancelled,
        error.as_deref(),
        finish_reason.as_deref(),
        prompt_tokens.or(Some(prior_tokens)),
        completion_tokens,
        request.settings.max_tokens,
        limit,
    );
    let finished_at = central_llm_core::now_stamp();
    if reply_end.status == "cut_off" {
        error = None;
    }
    if let Ok(store) = app.state::<AppState>().store.lock() {
        let _ = store.save_tool_steps(
            &assistant_id,
            &final_text,
            if final_thinking.is_empty() {
                None
            } else {
                Some(final_thinking.as_str())
            },
            &steps,
        );
        let _ = store.touch_chat(&chat_id, Some(&title), used, limit);
        let _ = store.save_reply_meta(
            &assistant_id,
            reply_end.status,
            &reply_end.reason,
            &finished_at,
            &thinking_started_at,
            &thinking_finished_at,
        );
        let _ = store.save_reply_telemetry(&assistant_id, last_ttft_ms, last_gen_tps);
    }
    let _ = app.emit(
        "chat-done",
        ChatDone {
            chat_id,
            message_id: assistant_id,
            text: final_text,
            thinking: final_thinking,
            context_used: used,
            context_limit: limit,
            error,
            cancelled,
            title,
            status: reply_end.status.to_string(),
            stop_reason: reply_end.reason,
            finished_at,
            thinking_started_at,
            thinking_finished_at,
            ttft_ms: last_ttft_ms,
            gen_tps: last_gen_tps,
        },
    );
}

#[allow(clippy::too_many_arguments)]
async fn flush_cloud_spawns(
    app: &AppHandle,
    client: &reqwest::Client,
    request: &mut CompletionRequest,
    key: &str,
    flag: &AtomicBool,
    settings: &AppSettings,
    chat_id: &str,
    assistant_id: &str,
    steps: &mut Vec<ToolStep>,
    steps_used: &mut usize,
    step_cap: usize,
    force_answer: &mut bool,
    recap: &mut String,
    batch: Vec<ToolCall>,
) {
    if batch.is_empty() {
        return;
    }
    let room = step_cap.saturating_sub(*steps_used);
    let per_helper = (room / batch.len().max(1)).max(1);
    let request_snapshot = request.clone();
    let started_stamp = central_llm_core::now_stamp();
    for call in &batch {
        let initial = ToolStep {
            id: call.id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
            result: None,
            status: "running".into(),
            started_at: Some(started_stamp.clone()),
            finished_at: None,
            preview: None,
            children: Vec::new(),
        };
        emit_step(app, chat_id, assistant_id, &initial);
    }
    let futures = batch.iter().map(|call| {
        let req_ref = &request_snapshot;
        let call_id = call.id.clone();
        let call_name = call.name.clone();
        let call_args = call.arguments.clone();
        let started = started_stamp.clone();
        async move {
            let mut live_step = ToolStep {
                id: call_id.clone(),
                name: call_name.clone(),
                arguments: call_args.clone(),
                result: None,
                status: "running".into(),
                started_at: Some(started),
                finished_at: None,
                preview: None,
                children: Vec::new(),
            };
            let output = crate::helpers::run_helper(
                app,
                client,
                req_ref,
                key,
                flag,
                settings,
                chat_id,
                &call_args,
                per_helper,
                |children| {
                    live_step.children = children.to_vec();
                    emit_step(app, chat_id, assistant_id, &live_step);
                },
            )
            .await;
            (call_id, call_name, live_step, output)
        }
    });
    let results = futures_util::future::join_all(futures).await;
    for (call_id, call_name, mut step, output) in results {
        *steps_used += output.steps_used.max(1);
        step.children = output.children;
        step.arguments = output.title.clone();
        step.finished_at = Some(central_llm_core::now_stamp());
        step.status = "done".into();
        step.result = Some(output.text.clone());
        steps.push(step.clone());
        emit_step(app, chat_id, assistant_id, &step);
        let excerpt: String = output.text.chars().take(6_000).collect();
        recap.push_str(&format!("\n{call_name} {}\n{excerpt}\n", step.arguments));
        let mut tool_message = OutgoingMessage::text("tool", output.text);
        tool_message.tool_call_id = Some(call_id);
        tool_message.tool_name = Some(call_name);
        request.messages.push(tool_message);
    }
    if *steps_used >= step_cap {
        *force_answer = true;
    }
}

pub(crate) fn calls_from_outcome(native: &[ToolCall], text: &str) -> (Vec<ToolCall>, String) {
    if !native.is_empty() {
        return (native.to_vec(), text.to_string());
    }
    let extracted = central_llm_core::extract_text_tool_calls(text);
    if extracted.calls.is_empty() {
        return (Vec::new(), text.to_string());
    }
    let calls = extracted
        .calls
        .into_iter()
        .enumerate()
        .map(|(index, call)| ToolCall {
            index: index as u32,
            id: format!("text-{index}-{}", call.name),
            name: call.name,
            arguments: call.arguments,
        })
        .collect();
    (calls, extracted.cleaned)
}

fn explain_model_error(app: &AppHandle, provider: ProviderId, message: String) -> String {
    let summary = central_llm_core::model_error_summary(&message);
    if provider != ProviderId::Local {
        return summary;
    }
    let excerpt = llama_log_excerpt(app);
    let detail = if excerpt.is_empty() || message.contains(excerpt.trim()) {
        message
    } else {
        format!("{message}\n{excerpt}")
    };
    if detail.trim().is_empty() || detail.trim() == summary {
        summary
    } else {
        format!("{summary}\n\n<details-log>\n{detail}")
    }
}

fn llama_log_excerpt(app: &AppHandle) -> String {
    let Some(path) = app
        .path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("llama-server.log"))
    else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("command:"))
        .take(1)
        .collect();
    let tail: Vec<&str> = text.lines().rev().take(12).collect();
    for line in tail.into_iter().rev() {
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines.join("\n")
}

fn error_before_stream(
    app: &AppHandle,
    chat_id: &str,
    assistant_id: &str,
    title: &str,
    limit: u32,
    message: &str,
) {
    let finished_at = central_llm_core::now_stamp();
    if let Ok(store) = app.state::<AppState>().store.lock() {
        let _ = store.save_reply_meta(assistant_id, "error", message, &finished_at, "", "");
        let _ = store.update_message(assistant_id, message, None);
    }
    let _ = app.emit(
        "chat-done",
        ChatDone {
            chat_id: chat_id.to_string(),
            message_id: assistant_id.to_string(),
            text: String::new(),
            thinking: String::new(),
            context_used: 0,
            context_limit: limit,
            error: Some(message.to_string()),
            cancelled: false,
            title: title.to_string(),
            status: "error".into(),
            stop_reason: message.to_string(),
            finished_at,
            thinking_started_at: String::new(),
            thinking_finished_at: String::new(),
            ttft_ms: 0,
            gen_tps: 0.0,
        },
    );
}

pub(crate) fn emit_step(app: &AppHandle, chat_id: &str, message_id: &str, step: &ToolStep) {
    let _ = app.emit(
        "tool-step",
        serde_json::json!({
            "chatId": chat_id,
            "messageId": message_id,
            "step": step,
        }),
    );
}

pub(crate) async fn wait_approval(app: &AppHandle, call_id: &str) -> ApprovalReply {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    if let Ok(mut approvals) = app.state::<AppState>().approvals.lock() {
        approvals.insert(call_id.to_string(), sender);
    }
    let _ = app.emit("tool-approval", serde_json::json!({ "callId": call_id }));
    match tokio::time::timeout(Duration::from_secs(180), receiver).await {
        Ok(Ok(reply)) => reply,
        _ => ApprovalReply::Deny,
    }
}

fn persist_partial(app: &AppHandle, message_id: &str, text: &str, thinking: &str) {
    let state = app.state::<AppState>();
    let locked = state.store.lock();
    if let Ok(store) = locked {
        let _ = store.update_message(
            message_id,
            text,
            if thinking.is_empty() {
                None
            } else {
                Some(thinking)
            },
        );
    }
}

#[tauri::command]
pub fn set_ui_state(state: State<AppState>, screen: String, focus: String) -> Result<(), String> {
    let mut ui = state
        .ui
        .lock()
        .map_err(|_| "The app is busy.".to_string())?;
    ui.screen = screen;
    ui.focus = focus;
    Ok(())
}

#[tauri::command]
pub fn resolve_tool_approval(
    state: State<AppState>,
    call_id: String,
    approved: bool,
    choice: Option<String>,
) -> Result<(), String> {
    let reply = match choice.as_deref() {
        Some("allow_all") => ApprovalReply::AllowAll,
        Some("stop") => ApprovalReply::Stop,
        Some("deny") => ApprovalReply::Deny,
        Some("allow") => ApprovalReply::Allow,
        _ if approved => ApprovalReply::Allow,
        _ => ApprovalReply::Deny,
    };
    if let Some(sender) = guard(&state.approvals)?.remove(&call_id) {
        let _ = sender.send(reply);
    }
    Ok(())
}

#[tauri::command]
pub fn detect_lu_folder() -> Result<Option<String>, String> {
    let roaming = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs_fallback());
    let Some(roaming) = roaming else {
        return Ok(None);
    };
    Ok(central_llm_core::detect_lu_model_folder(&roaming))
}

fn dirs_fallback() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|home| {
        std::path::PathBuf::from(home)
            .join("AppData")
            .join("Roaming")
    })
}

#[tauri::command]
pub fn web_search_status() -> Result<bool, String> {
    Ok(KeychainStore
        .get_account(BRAVE_SEARCH_ACCOUNT)
        .map(|value| value.is_some())
        .unwrap_or(false))
}

#[tauri::command]
pub fn save_web_search_key(secret: String) -> Result<(), String> {
    KeychainStore
        .set_account(BRAVE_SEARCH_ACCOUNT, &secret)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn clear_web_search_key() -> Result<(), String> {
    KeychainStore
        .delete_account(BRAVE_SEARCH_ACCOUNT)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_web_search(app: AppHandle) -> Result<String, String> {
    let settings = guard(&app.state::<AppState>().store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let answer = crate::tool_runtime::run_tool(
        &app,
        "web_search",
        r#"{"query":"llama.cpp"}"#,
        &settings,
        "",
    )
    .await;
    if answer.starts_with("Add a Brave")
        || answer.starts_with("Web search returned HTTP")
        || answer.starts_with("Web search could not")
    {
        Err(answer)
    } else {
        Ok("Brave Search answered.".into())
    }
}

#[tauri::command]
pub fn stop_generation(state: State<AppState>, chat_id: String) -> Result<(), String> {
    if let Some(flag) = guard(&state.cancels)?.get(&chat_id) {
        flag.store(true, Ordering::Relaxed);
    }
    let desktop = state
        .desktop_chat
        .lock()
        .ok()
        .and_then(|slot| slot.clone());
    if desktop.as_deref() == Some(chat_id.as_str()) {
        state.desktop_stop.store(true, Ordering::Relaxed);
        if let Ok(mut approvals) = state.approvals.lock() {
            for (_, sender) in approvals.drain() {
                let _ = sender.send(ApprovalReply::Stop);
            }
        }
    }
    Ok(())
}

fn status_from(state: &AppState) -> Result<RuntimeStatus, String> {
    let process = guard(&state.llama)?;
    Ok(RuntimeStatus {
        mode: process.mode.clone(),
        url: process.origin.clone(),
        running: process.running,
        binary_found: process.binary_found,
        binary_path: process.binary_path.clone(),
        detail: process.detail.clone(),
    })
}

fn provider_origin(state: &AppState, provider: ProviderId) -> Result<String, String> {
    match provider {
        ProviderId::Local => local_origin(state),
        ProviderId::Ollama => {
            let settings = guard(&state.store)?
                .get_settings()
                .map_err(|error| error.to_string())?;
            if !settings.ollama_enabled {
                return Err("Ollama is turned off in Settings.".into());
            }
            let url = settings.ollama_url.trim().trim_end_matches('/');
            if url.is_empty() {
                Ok(central_llm_core::OLLAMA_DEFAULT_URL.to_string())
            } else {
                Ok(url.to_string())
            }
        }
        other => Ok(default_origin(other).to_string()),
    }
}

async fn get_text(state: &AppState, url: &str, api_key: &str) -> Result<String, String> {
    let mut request = state.client.get(url);
    if !api_key.is_empty() {
        request = request.header("authorization", format!("Bearer {api_key}"));
    }
    let response = request.send().await.map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(response.status().to_string());
    }
    response.text().await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_weight_files(state: State<'_, AppState>) -> Result<Vec<WeightFile>, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let root = comfy_models_root(&settings);
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(files);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(folder) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        if folder.starts_with('.') {
            continue;
        }
        files.extend(scan_weight_dir(&weight_kind(folder), &path));
    }
    files.sort_by(|a, b| {
        a.kind
            .to_lowercase()
            .cmp(&b.kind.to_lowercase())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(files)
}

fn weight_kind(folder: &str) -> String {
    match folder.to_ascii_lowercase().as_str() {
        "checkpoints" | "checkpoint" => "checkpoints".into(),
        "diffusion_models" | "diffusion" | "video" => "diffusion".into(),
        "loras" | "lora" => "lora".into(),
        "upscale_models" | "upscale" => "upscale".into(),
        "text_encoders" | "text_encoder" => "text_encoders".into(),
        "vae" => "vae".into(),
        "clip" => "clip".into(),
        "unet" => "unet".into(),
        other => other.to_string(),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewBytes {
    pub mime: String,
    pub base64: String,
}

#[tauri::command]
pub fn preview_file(path: String) -> Result<PreviewBytes, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("Choose a file to preview.".into());
    }
    let file = std::path::Path::new(path);
    let meta = std::fs::metadata(file).map_err(|_| "That file could not be read.".to_string())?;
    if meta.len() > 24 * 1024 * 1024 {
        return Err("That file is too large to preview here.".into());
    }
    let bytes = std::fs::read(file).map_err(|_| "That file could not be read.".to_string())?;
    let mime = match file
        .extension()
        .and_then(|item| item.to_str())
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
        _ => "application/octet-stream",
    };
    Ok(PreviewBytes {
        mime: mime.into(),
        base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
    })
}

#[tauri::command]
pub fn open_in_editor(path: String) -> Result<(), String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("Choose a file first.".into());
    }
    let mut command = std::process::Command::new("cmd");
    command.args(["/C", "code", "--", path]);
    crate::runtime::spawn_hidden(command).map_err(|_| {
        "VS Code did not open. Install the `code` command, or open the file from its folder.".to_string()
    })?;
    Ok(())
}

#[tauri::command]
pub async fn search_hub(
    state: State<'_, AppState>,
    query: String,
    categories: Option<Vec<String>>,
    limit: Option<u32>,
) -> Result<Vec<central_llm_core::HfRepo>, String> {
    let query = query.trim().to_string();
    let page = limit.unwrap_or(50).clamp(1, 100);
    let mut terms = Vec::new();
    for category in categories.unwrap_or_default() {
        for term in central_llm_core::chip_search_terms(&category) {
            let combined = if query.is_empty() {
                term
            } else {
                format!("{query} {term}")
            };
            if !terms.iter().any(|item: &String| item.eq_ignore_ascii_case(&combined)) {
                terms.push(combined);
            }
        }
    }
    if terms.is_empty() {
        terms.push(if query.is_empty() { "gguf".into() } else { query });
    }
    let urls: Vec<String> = terms
        .into_iter()
        .map(|term| {
            format!(
                "https://huggingface.co/api/models?search={}&filter=gguf&limit={page}&sort=downloads&direction=-1",
                urlencoding(&term)
            )
        })
        .collect();
    let pages = futures_util::future::join_all(urls.iter().map(|url| get_text(&state, url, ""))).await;
    let mut repos = Vec::new();
    let mut any_ok = false;
    let mut last_error = String::new();
    for page in pages {
        match page {
            Ok(text) => {
                any_ok = true;
                for repo in central_llm_core::parse_hf_repos(&text) {
                    if !repos.iter().any(|item: &central_llm_core::HfRepo| item.id == repo.id) {
                        repos.push(repo);
                    }
                }
            }
            Err(error) => last_error = error,
        }
    }
    if !any_ok {
        return Err(format!("Hugging Face search failed. {last_error}"));
    }
    repos.sort_by(|left, right| right.downloads.cmp(&left.downloads));
    let mut repos = repos;
    for repo in repos.iter_mut().take(8) {
        if repo.files.iter().any(|file| file.size_bytes > 0) {
            continue;
        }
        let tree = format!(
            "https://huggingface.co/api/models/{}/tree/main?recursive=1",
            repo.id
                .split('/')
                .map(urlencoding)
                .collect::<Vec<_>>()
                .join("/")
        );
        if let Ok(body) = get_text(&state, &tree, "").await {
            if let Ok(rows) = serde_json::from_str::<Vec<Value>>(&body) {
                for file in &mut repo.files {
                    if let Some(size) = rows
                        .iter()
                        .find(|row| {
                            row.get("path").and_then(|item| item.as_str())
                                == Some(file.name.as_str())
                        })
                        .and_then(|row| row.get("size"))
                        .and_then(|item| item.as_u64())
                    {
                        file.size_bytes = size;
                    }
                }
                if repo.files.is_empty() {
                    repo.files = rows
                        .iter()
                        .filter_map(|row| {
                            let path = row.get("path").and_then(|item| item.as_str())?;
                            if !path.to_ascii_lowercase().ends_with(".gguf") {
                                return None;
                            }
                            Some(central_llm_core::HfFile {
                                name: path.to_string(),
                                size_bytes: row
                                    .get("size")
                                    .and_then(|item| item.as_u64())
                                    .unwrap_or(0),
                                quant: central_llm_core::quant_label(path),
                                vision: path.to_ascii_lowercase().contains("mmproj"),
                            })
                        })
                        .collect();
                    if let Some(name) = central_llm_core::prefer_quant(&repo.files) {
                        repo.default_file = name;
                    }
                }
            }
        }
    }
    Ok(repos)
}

#[tauri::command]
pub async fn hub_model(
    state: State<'_, AppState>,
    repo: String,
) -> Result<central_llm_core::HfRepo, String> {
    let repo = repo.trim().trim_matches('/');
    if !repo.contains('/') || repo.contains("..") {
        return Err("Choose a Hugging Face model.".into());
    }
    let url = format!(
        "https://huggingface.co/api/models/{}",
        repo.split('/')
            .map(urlencoding)
            .collect::<Vec<_>>()
            .join("/")
    );
    let text = get_text(&state, &url, "").await?;
    central_llm_core::parse_hf_repos(&text)
        .into_iter()
        .next()
        .ok_or_else(|| "Hugging Face did not return that model.".to_string())
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, AppState>) -> Result<(), String> {
    state.download_cancel.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, AppState>,
    repo: String,
    file: String,
) -> Result<String, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let dest = central_llm_core::download_destination(Path::new(&settings.models_dir), &file)?;
    let url = central_llm_core::hf_resolve_url(&repo, &file)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    state.download_cancel.store(false, Ordering::Relaxed);
    let _ = app.emit(
        "model-download-progress",
        ModelDownloadProgress {
            repo: repo.clone(),
            file: file.clone(),
            downloaded_bytes: 0,
            total_bytes: 0,
            bytes_per_sec: 0.0,
            percent: 0.0,
            status: "downloading".into(),
            message: format!("Starting {file}…"),
        },
    );
    let response = match state.client.get(&url).send().await {
        Ok(resp) => resp,
        Err(error) => {
            let msg = format!("Could not download that file. {error}");
            let _ = app.emit(
                "model-download-progress",
                ModelDownloadProgress {
                    repo,
                    file,
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    bytes_per_sec: 0.0,
                    percent: 0.0,
                    status: "error".into(),
                    message: msg.clone(),
                },
            );
            return Err(msg);
        }
    };
    if !response.status().is_success() {
        let msg = format!(
            "Hugging Face returned HTTP {} for that file.",
            response.status()
        );
        let _ = app.emit(
            "model-download-progress",
            ModelDownloadProgress {
                repo,
                file,
                downloaded_bytes: 0,
                total_bytes: 0,
                bytes_per_sec: 0.0,
                percent: 0.0,
                status: "error".into(),
                message: msg.clone(),
            },
        );
        return Err(msg);
    }
    let total_bytes = response.content_length().unwrap_or(0);
    let mut stream = response.bytes_stream();
    let part_path = PathBuf::from(format!("{}.part", dest.display()));
    let mut out_file = std::fs::File::create(&part_path).map_err(|error| error.to_string())?;
    let started = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut downloaded_bytes: u64 = 0;

    while let Some(chunk) = stream.next().await {
        if state.download_cancel.load(Ordering::Relaxed) {
            drop(out_file);
            let _ = std::fs::remove_file(&part_path);
            let _ = app.emit(
                "model-download-progress",
                ModelDownloadProgress {
                    repo,
                    file,
                    downloaded_bytes,
                    total_bytes,
                    bytes_per_sec: 0.0,
                    percent: if total_bytes > 0 {
                        (downloaded_bytes as f64 / total_bytes as f64) * 100.0
                    } else {
                        0.0
                    },
                    status: "cancelled".into(),
                    message: "Download cancelled.".into(),
                },
            );
            return Err("Download cancelled.".into());
        }
        let chunk = match chunk {
            Ok(bytes) => bytes,
            Err(error) => {
                drop(out_file);
                let _ = std::fs::remove_file(&part_path);
                let msg = format!("The download stopped. {error}");
                let _ = app.emit(
                    "model-download-progress",
                    ModelDownloadProgress {
                        repo,
                        file,
                        downloaded_bytes,
                        total_bytes,
                        bytes_per_sec: 0.0,
                        percent: 0.0,
                        status: "error".into(),
                        message: msg.clone(),
                    },
                );
                return Err(msg);
            }
        };
        if let Err(error) = std::io::Write::write_all(&mut out_file, &chunk) {
            drop(out_file);
            let _ = std::fs::remove_file(&part_path);
            return Err(error.to_string());
        }
        downloaded_bytes += chunk.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let bytes_per_sec = downloaded_bytes as f64 / elapsed;
            let percent = if total_bytes > 0 {
                ((downloaded_bytes as f64 / total_bytes as f64) * 100.0).min(100.0)
            } else {
                0.0
            };
            let _ = app.emit(
                "model-download-progress",
                ModelDownloadProgress {
                    repo: repo.clone(),
                    file: file.clone(),
                    downloaded_bytes,
                    total_bytes,
                    bytes_per_sec,
                    percent,
                    status: "downloading".into(),
                    message: format!("Downloading {file}…"),
                },
            );
            last_emit = Instant::now();
        }
    }
    drop(out_file);
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&part_path, &dest).map_err(|error| error.to_string())?;
    let elapsed = started.elapsed().as_secs_f64().max(0.05);
    let _ = app.emit(
        "model-download-progress",
        ModelDownloadProgress {
            repo,
            file: file.clone(),
            downloaded_bytes,
            total_bytes: total_bytes.max(downloaded_bytes),
            bytes_per_sec: downloaded_bytes as f64 / elapsed,
            percent: 100.0,
            status: "done".into(),
            message: format!("Saved {file}."),
        },
    );
    Ok(dest.display().to_string())
}

fn urlencoding(value: &str) -> String {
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

pub(crate) fn local_origin(state: &AppState) -> Result<String, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let custom = settings.llama_server_url.trim().trim_end_matches('/');
    if custom.is_empty() {
        Ok(guard(&state.llama)?.origin.clone())
    } else {
        Ok(custom
            .strip_suffix("/v1")
            .unwrap_or(custom)
            .trim_end_matches('/')
            .to_string())
    }
}

#[tauri::command]
pub async fn edit_message(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    content: String,
) -> Result<SendStarted, String> {
    let content = content.trim().to_string();
    if content.is_empty() {
        return Err("Write a message first.".into());
    }
    {
        let store = guard(&state.store)?;
        let _ = store.archive_branch_from(&chat_id, &message_id);
        store
            .update_message(&message_id, &content, None)
            .map_err(|error| error.to_string())?;
        store
            .delete_messages_from(&chat_id, &message_id, false)
            .map_err(|error| error.to_string())?;
    }
    spawn_reply(app, &state, &chat_id)
}

#[tauri::command]
pub async fn regenerate_message(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    model_id: Option<String>,
    provider: Option<String>,
) -> Result<SendStarted, String> {
    if let Some(model_id) = model_id.filter(|id| !id.trim().is_empty()) {
        let chat = guard(&state.store)?
            .get_chat(&chat_id)
            .map_err(|error| error.to_string())?;
        let provider = provider
            .as_deref()
            .and_then(ProviderId::from_slug)
            .unwrap_or(chat.provider);
        let settings = guard(&state.store)?
            .get_settings()
            .map_err(|error| error.to_string())?;
        let overrides = guard(&state.store)?
            .model_context_overrides()
            .unwrap_or_default();
        let limit = context_limit(provider, &model_id, &settings, &overrides);
        guard(&state.store)?
            .update_chat_model(&chat_id, provider, &model_id, limit)
            .map_err(|error| error.to_string())?;
    }
    {
        let store = guard(&state.store)?;
        let _ = store.archive_branch_from(&chat_id, &message_id);
        store
            .delete_messages_from(&chat_id, &message_id, true)
            .map_err(|error| error.to_string())?;
    }
    spawn_reply(app, &state, &chat_id)
}

#[tauri::command]
pub fn switch_message_branch(
    state: State<AppState>,
    chat_id: String,
    message_id: String,
    delta: i32,
) -> Result<Chat, String> {
    guard(&state.store)?
        .switch_message_branch(&chat_id, &message_id, delta)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn branch_chat(
    state: State<AppState>,
    chat_id: String,
    message_id: String,
) -> Result<Chat, String> {
    let store = guard(&state.store)?;
    let source = store
        .get_chat(&chat_id)
        .map_err(|error| error.to_string())?;
    let end = source
        .messages
        .iter()
        .position(|message| message.id == message_id)
        .ok_or("That message is no longer in the chat.")?;
    let branched = store
        .create_chat(source.provider, &source.model_id, source.context_limit)
        .map_err(|error| error.to_string())?;
    store
        .update_chat_settings(&branched.id, &source.settings)
        .map_err(|error| error.to_string())?;
    for message in source.messages.iter().take(end + 1) {
        let mut copy = message.clone();
        copy.id = new_message(
            &message.role,
            &message.content,
            message.attachments.clone(),
            message.provider,
            message.model_id.clone(),
        )
        .id;
        store
            .insert_message(&branched.id, &copy)
            .map_err(|error| error.to_string())?;
    }
    let title = format!("{} (branch)", source.title);
    store
        .touch_chat(
            &branched.id,
            Some(&title),
            source.context_used,
            source.context_limit,
        )
        .map_err(|error| error.to_string())?;
    store
        .get_chat(&branched.id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn save_feedback(
    state: State<AppState>,
    chat_id: String,
    message_id: String,
    rating: String,
    note: String,
) -> Result<(), String> {
    let store = guard(&state.store)?;
    let chat = store
        .get_chat(&chat_id)
        .map_err(|error| error.to_string())?;
    store
        .save_feedback(&chat_id, &message_id, &rating, note.trim(), &chat.model_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn export_feedback(state: State<AppState>) -> Result<String, String> {
    let rows = guard(&state.store)?
        .list_feedback()
        .map_err(|error| error.to_string())?;
    serde_json::to_string_pretty(&rows).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_model_context(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: String,
    context: u32,
) -> Result<CatalogModel, String> {
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let overrides = guard(&state.store)?
        .model_context_overrides()
        .unwrap_or_default();
    let kv_overrides = guard(&state.store)?
        .model_kv_quant_overrides()
        .unwrap_or_default();
    let current = runtime::prepared_models_with_quant(&settings, &overrides, &kv_overrides);
    let model = current
        .iter()
        .find(|model| model.id == model_id)
        .cloned()
        .ok_or("That model is not in a scanned folder.")?;
    let chosen = clamp_context_step(context, model.context_max.max(2_048));
    let kv_quant = if chosen > model.context_auto {
        "q8_0"
    } else {
        ""
    };
    guard(&state.store)?
        .set_model_context_and_quant(&model_id, chosen, kv_quant)
        .map_err(|error| error.to_string())?;
    let overrides = guard(&state.store)?
        .model_context_overrides()
        .unwrap_or_default();
    let kv_overrides = guard(&state.store)?
        .model_kv_quant_overrides()
        .unwrap_or_default();
    {
        let mut process = guard(&state.llama)?;
        runtime::force_restart(&mut process);
        sync_runtime(&app, &mut process, &settings, &overrides, Some(&model_id))?;
    }
    runtime::prepared_models_with_quant(&settings, &overrides, &kv_overrides)
        .into_iter()
        .find(|model| model.id == model_id)
        .ok_or_else(|| "That model is not in a scanned folder.".into())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuedChatStarted {
    pub chat: Chat,
    pub started: Option<SendStarted>,
}

fn try_smart_context_upgrade(
    app: &AppHandle,
    chat_id: &str,
    model_id: &str,
    current_limit: u32,
    needed_tokens: u32,
    force_step_up: bool,
) -> central_llm_core::SmartContextDecision {
    let state = app.state::<AppState>();
    let (settings, overrides, kv_overrides) = match state.store.lock() {
        Ok(store) => (
            store.get_settings().ok(),
            store.model_context_overrides().unwrap_or_default(),
            store.model_kv_quant_overrides().unwrap_or_default(),
        ),
        Err(_) => (None, HashMap::new(), HashMap::new()),
    };
    let Some(settings) = settings else {
        return central_llm_core::SmartContextDecision::MaxedOut {
            current_context: current_limit,
            kv_quant: String::new(),
            vram_mib: 0,
            model_max: current_limit,
            reason: "Could not read app settings while checking context headroom.".into(),
        };
    };
    let models = runtime::prepared_models_with_quant(&settings, &overrides, &kv_overrides);
    let Some(model) = models
        .iter()
        .find(|m| m.provider == ProviderId::Local && (m.id == model_id || m.name == model_id))
    else {
        return central_llm_core::SmartContextDecision::MaxedOut {
            current_context: current_limit,
            kv_quant: String::new(),
            vram_mib: (runtime::detect_vram_bytes() / (1024 * 1024)) as u32,
            model_max: current_limit,
            reason: "This local model is at its context limit.".into(),
        };
    };
    let path = model.path.as_deref().unwrap_or("");
    let file_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(model.size_bytes);
    let meta = central_llm_core::read_gguf_meta(Path::new(path)).unwrap_or(central_llm_core::GgufMeta {
        architecture: None,
        context_length: Some(model.context_max.max(current_limit)),
        block_count: None,
        embedding_length: None,
        head_count: None,
        head_count_kv: None,
        has_chat_template: false,
    });
    let vram_bytes = runtime::detect_vram_bytes();
    let decision = central_llm_core::plan_smart_context_step(
        current_limit,
        &model.kv_quant,
        needed_tokens,
        force_step_up,
        file_bytes,
        &meta,
        vram_bytes,
    );
    if let central_llm_core::SmartContextDecision::Upgrade {
        from_context,
        next_context,
        ref kv_quant,
        ref note,
    } = decision
    {
        let stored_kv = if kv_quant.eq_ignore_ascii_case("q8_0") {
            "q8_0"
        } else {
            ""
        };
        let mut next_overrides = overrides;
        if let Ok(store) = state.store.lock() {
            let _ = store.set_model_context_and_quant(&model.id, next_context, stored_kv);
            if let Ok(chat) = store.get_chat(chat_id) {
                let _ = store.touch_chat(chat_id, None, chat.context_used, next_context);
            }
            next_overrides = store.model_context_overrides().unwrap_or(next_overrides);
        }
        if let Ok(mut process) = state.llama.lock() {
            runtime::force_restart(&mut process);
            let _ = sync_runtime(app, &mut process, &settings, &next_overrides, Some(&model.id));
        }
        let _ = app.emit("settings-changed", ());
        let _ = app.emit(
            "smart-context-upgraded",
            serde_json::json!({
                "chatId": chat_id,
                "modelId": model.id,
                "fromContext": from_context,
                "nextContext": next_context,
                "kvQuant": kv_quant,
                "note": note,
            }),
        );
    }
    decision
}

fn select_compaction_messages(
    messages: &[ChatMessage],
    replay_last: bool,
) -> (Vec<ChatMessage>, Option<ChatMessage>) {
    if !replay_last {
        return (messages.to_vec(), None);
    }
    let last_user_idx = messages.iter().rposition(|m| m.role == "user");
    match last_user_idx {
        Some(idx) => (messages[..idx].to_vec(), Some(messages[idx].clone())),
        None => (
            messages.to_vec(),
            Some(new_message(
                "user",
                "Continue from the conversation summary above.",
                Vec::new(),
                None,
                None,
            )),
        ),
    }
}

#[tauri::command]
pub async fn summarize_and_continue_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    replay_last: Option<bool>,
) -> Result<ContinuedChatStarted, String> {
    let source = guard(&state.store)?
        .get_chat(&chat_id)
        .map_err(|error| error.to_string())?;
    let should_replay = replay_last.unwrap_or(true);
    let (earlier, pending_user) = select_compaction_messages(&source.messages, should_replay);

    let transcript_budget = (source.context_limit as usize)
        .saturating_mul(2)
        .clamp(2_000, 10_000);
    let compact_source = central_llm_core::compact_chat_transcript(&earlier, transcript_budget);

    // Try a quick bounded model summary; fall back deterministically to the compacted digest so it never fails.
    let mut summary = String::new();
    if !compact_source.is_empty() && !source.model_id.trim().is_empty() {
        if let Ok(origin) = provider_origin(&state, source.provider) {
            let key = if source.provider.needs_key() {
                KeychainStore
                    .get_key(source.provider.slug())
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let mut sum_settings = source.settings.clone();
            sum_settings.max_tokens = 600;
            sum_settings.temperature = 0.2;
            sum_settings.think = false;
            sum_settings.code = false;
            sum_settings.plan = false;
            sum_settings.desktop = false;
            let sum_req = CompletionRequest {
                provider: source.provider,
                model: source.model_id.clone(),
                messages: vec![
                    OutgoingMessage::text(
                        "system",
                        "Summarize this conversation into concise bullet points preserving key facts, decisions, file paths, code changes, and open goals so the assistant can continue cleanly in a fresh context window.",
                    ),
                    OutgoingMessage::text("user", compact_source.clone()),
                ],
                settings: sum_settings,
                origin,
                tools: Vec::new(),
            };
            let flag = AtomicBool::new(false);
            let halt = AtomicBool::new(false);
            if let Ok(Ok(outcome)) = tokio::time::timeout(
                Duration::from_secs(25),
                stream_until_loaded(&state.client, &sum_req, &key, &flag, &halt, |_| {}),
            )
            .await
            {
                let trimmed = outcome.text.trim();
                if !trimmed.is_empty() && outcome.error.is_none() {
                    summary = trimmed.to_string();
                }
            }
        }
    }
    if summary.trim().is_empty() {
        summary = if compact_source.is_empty() {
            "Continuing from the previous thread.".into()
        } else {
            central_llm_core::compact_chat_transcript(&earlier, 3_600)
        };
    }

    let base_title = source.title.trim_end_matches(" (continued)").trim();
    let new_title = if base_title.is_empty() {
        "Continued chat".into()
    } else {
        format!("{base_title} (continued)")
    };

    let new_chat_id = {
        let store = guard(&state.store)?;
        let created = store
            .create_chat(source.provider, &source.model_id, source.context_limit.max(512))
            .map_err(|error| error.to_string())?;
        if !source.project_id.trim().is_empty() {
            let _ = store.set_chat_project(&created.id, &source.project_id);
        }
        let _ = store.update_chat_settings(&created.id, &source.settings);
        let _ = store.touch_chat(&created.id, Some(&new_title), 0, source.context_limit.max(512));

        let handover_user = new_message(
            "user",
            &format!("Context handover from earlier in this conversation:\n\n{summary}"),
            Vec::new(),
            None,
            None,
        );
        let handover_ack = new_message(
            "assistant",
            "Got it — I have the context summary above and am ready to continue.",
            Vec::new(),
            Some(source.provider),
            Some(source.model_id.clone()),
        );
        store
            .insert_message(&created.id, &handover_user)
            .map_err(|error| error.to_string())?;
        store
            .insert_message(&created.id, &handover_ack)
            .map_err(|error| error.to_string())?;
        if let Some(pending) = pending_user.as_ref() {
            let next_user = new_message(
                "user",
                &pending.content,
                pending.attachments.clone(),
                None,
                None,
            );
            store
                .insert_message(&created.id, &next_user)
                .map_err(|error| error.to_string())?;
        }
        created.id
    };

    let started = if pending_user.is_some() {
        Some(spawn_reply(app.clone(), &state, &new_chat_id)?)
    } else {
        None
    };
    let chat = guard(&state.store)?
        .get_chat(&new_chat_id)
        .map_err(|error| error.to_string())?;
    let _ = app.emit("settings-changed", ());
    Ok(ContinuedChatStarted { chat, started })
}

fn spawn_reply(app: AppHandle, state: &AppState, chat_id: &str) -> Result<SendStarted, String> {
    let chat = guard(&state.store)?
        .get_chat(chat_id)
        .map_err(|error| error.to_string())?;
    if chat.model_id.trim().is_empty() {
        return Err("Pick a model first.".into());
    }
    let Some(user) = chat
        .messages
        .iter()
        .rev()
        .find(|message| message.role == "user")
        .cloned()
    else {
        return Err("There is no message to resend.".into());
    };
    let settings = guard(&state.store)?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let overrides = guard(&state.store)?
        .model_context_overrides()
        .unwrap_or_default();
    let last_user_has_images = !user.attachments.is_empty();
    vision_gate(
        &settings,
        &overrides,
        chat.provider,
        &chat.model_id,
        last_user_has_images,
    )?;
    let model_accepts_images = vision_gate(
        &settings,
        &overrides,
        chat.provider,
        &chat.model_id,
        true,
    )
    .is_ok();
    if chat.provider == ProviderId::Local {
        let mut process = guard(&state.llama)?;
        sync_runtime(
            &app,
            &mut process,
            &settings,
            &overrides,
            Some(&chat.model_id),
        )?;
    }
    let origin = provider_origin(state, chat.provider)?;
    let key = if chat.provider.needs_key() {
        KeychainStore
            .get_key(chat.provider.slug())
            .map_err(|error| error.to_string())?
            .unwrap_or_default()
    } else {
        String::new()
    };
    let mut outgoing = Vec::new();
    for message in &chat.messages {
        let mut images = Vec::new();
        if model_accepts_images {
            for file in &message.attachments {
                if let Ok((_, image)) = load_image(&state.data_dir, &file.path) {
                    images.push(image);
                }
            }
        }
        push_history_message(&mut outgoing, message, images);
    }
    let mut assistant = new_message(
        "assistant",
        "",
        Vec::new(),
        Some(chat.provider),
        Some(chat.model_id.clone()),
    );
    if chat.settings.plan {
        assistant.plan_mode = true;
        assistant.plan_state = "pending".into();
    }
    let mut limit = context_limit(chat.provider, &chat.model_id, &settings, &overrides);
    let prior_parts: Vec<String> = chat
        .messages
        .iter()
        .map(|message| message.content.clone())
        .collect();
    let prior_tokens = estimate_thread_tokens(&prior_parts);
    if chat.provider == ProviderId::Local && prior_tokens.saturating_add(1_024) > limit {
        if let central_llm_core::SmartContextDecision::Upgrade { next_context, .. } =
            try_smart_context_upgrade(
                &app,
                &chat.id,
                &chat.model_id,
                limit,
                prior_tokens.saturating_add(1_536),
                false,
            )
        {
            limit = next_context;
        }
    }
    guard(&state.store)?
        .insert_message(&chat.id, &assistant)
        .map_err(|error| error.to_string())?;
    guard(&state.store)?
        .touch_chat(&chat.id, None, chat.context_used, limit)
        .map_err(|error| error.to_string())?;
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut cancels = guard(&state.cancels)?;
        if let Some(previous) = cancels.insert(chat.id.clone(), flag.clone()) {
            previous.store(true, Ordering::Relaxed);
        }
    }
    let request = CompletionRequest {
        provider: chat.provider,
        model: chat.model_id.clone(),
        messages: outgoing,
        settings: chat.settings.clone(),
        origin,
        tools: Vec::new(),
    };
    let client = state.client.clone();
    let chat_id = chat.id.clone();
    let assistant_id = assistant.id.clone();
    let title = chat.title.clone();
    tauri::async_runtime::spawn(async move {
        run_stream(
            app,
            client,
            request,
            key,
            flag,
            chat_id,
            assistant_id,
            title,
            limit,
            prior_tokens,
        )
        .await;
    });
    Ok(SendStarted {
        user,
        assistant,
        title: chat.title,
    })
}

fn context_limit(
    provider: ProviderId,
    model_id: &str,
    settings: &AppSettings,
    overrides: &HashMap<String, u32>,
) -> u32 {
    if provider == ProviderId::Local {
        runtime::prepared_models(settings, overrides)
            .into_iter()
            .find(|model| model.id == model_id)
            .map(|model| model.context_limit)
            .unwrap_or(settings.context_length)
            .max(512)
    } else {
        default_context_limit(provider, model_id)
    }
}

fn chat_has_images(chat: &Chat) -> bool {
    chat.messages
        .iter()
        .any(|message| !message.attachments.is_empty())
}

fn vision_gate(
    settings: &AppSettings,
    overrides: &HashMap<String, u32>,
    provider: ProviderId,
    model_id: &str,
    has_images: bool,
) -> Result<(), String> {
    if provider != ProviderId::Local || !has_images {
        return Ok(());
    }
    let models = runtime::prepared_models(settings, overrides);
    let Some(model) = models.iter().find(|model| model.id == model_id) else {
        return Ok(());
    };
    if model.mmproj_path.is_some() {
        return Ok(());
    }
    if looks_like_vision(&model.name) {
        Err("This vision model needs a matching mmproj GGUF next to the model, or in a scanned folder.".into())
    } else {
        Err("This model can't see images. Pick a vision model, or put a matching mmproj GGUF next to it.".into())
    }
}

fn load_image(data_dir: &Path, path: &str) -> Result<(Attachment, ImagePart), String> {
    let path = PathBuf::from(path);
    let canon = path
        .canonicalize()
        .map_err(|_| "That image is no longer available.".to_string())?;
    let root = runtime::attachment_root(data_dir)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !canon.starts_with(&root) {
        return Err("Images have to be attached from the composer.".into());
    }
    let mime = mime_for(&canon).ok_or("Attach a png, jpg, gif, or webp image.")?;
    let bytes = std::fs::read(&canon).map_err(|_| "Could not read that image.".to_string())?;
    if bytes.len() > 20_000_000 {
        return Err("That image is larger than 20 MB.".into());
    }
    let name = canon
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("image")
        .to_string();
    let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok((
        Attachment {
            name,
            path: canon.display().to_string(),
            mime: mime.to_string(),
        },
        ImagePart {
            mime: mime.to_string(),
            data_base64,
        },
    ))
}

fn mime_for(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_compaction_messages_skips_replay_for_compact_and_keeps_for_recovery() {
        let m1 = new_message("user", "Build a script", Vec::new(), None, None);
        let m2 = new_message("assistant", "Done.", Vec::new(), None, None);
        let m3 = new_message("user", "Generate pages 1-4", Vec::new(), None, None);
        let m4 = new_message("assistant", "Pages 1-4 ready.", Vec::new(), None, None);
        let history = vec![m1, m2, m3, m4];

        let (no_replay_hist, no_replay_next) = select_compaction_messages(&history, false);
        assert_eq!(no_replay_hist.len(), 4);
        assert!(no_replay_next.is_none());

        let (replay_hist, replay_next) = select_compaction_messages(&history, true);
        assert_eq!(replay_hist.len(), 2);
        assert_eq!(replay_next.unwrap().content, "Generate pages 1-4");
    }

    #[test]
    fn push_history_message_replays_prior_tool_calls_with_valid_compact_json() {
        let mut msg = new_message("assistant", "Pages 1-2 generated and Script saved.", Vec::new(), None, None);
        let huge_script = "# Script\n".repeat(300);
        msg.tool_steps = vec![
            ToolStep {
                id: "tc-1".into(),
                name: "run_comfy_workflow".into(),
                arguments: r#"{"workflow":"5","prompt":"seinen manga page 1","subfolder":"Chapter_00_Roughs"}"#.into(),
                result: Some("ComfyUI workflow finished: Qwen_image_2.1_00033.png".into()),
                status: "done".into(),
                started_at: None,
                finished_at: None,
                preview: None,
                children: Vec::new(),
            },
            ToolStep {
                id: "tc-2".into(),
                name: "run_comfy_workflow".into(),
                arguments: r#"{"workflow":"5","prompt":"seinen manga page 2","subfolder":"Chapter_00_Roughs"}"#.into(),
                result: Some("ComfyUI workflow finished: Qwen_image_2.1_00034.png".into()),
                status: "done".into(),
                started_at: None,
                finished_at: None,
                preview: None,
                children: Vec::new(),
            },
            ToolStep {
                id: "tc-3".into(),
                name: "code_edit".into(),
                arguments: serde_json::json!({"path": "Chapter_00_Pilot/Script.md", "content": huge_script}).to_string(),
                result: Some("Proposed edit for Chapter_00_Pilot/Script.md".into()),
                status: "done".into(),
                started_at: None,
                finished_at: None,
                preview: None,
                children: Vec::new(),
            },
        ];

        let mut outgoing = Vec::new();
        push_history_message(&mut outgoing, &msg, Vec::new());

        assert_eq!(outgoing.len(), 5);
        assert_eq!(outgoing[0].role, "assistant");
        assert_eq!(outgoing[0].tool_calls.len(), 3);
        for call in &outgoing[0].tool_calls {
            let parsed: Value = serde_json::from_str(&call.arguments).expect("valid JSON");
            assert!(parsed.is_object());
        }
        assert!(outgoing[0].tool_calls[2].arguments.contains("truncated in history"));
        assert_eq!(outgoing[1].role, "tool");
        assert_eq!(outgoing[1].tool_call_id.as_deref(), Some("tc-1"));
        assert_eq!(outgoing[2].role, "tool");
        assert_eq!(outgoing[3].role, "tool");
        assert_eq!(outgoing[4].role, "assistant");
        assert_eq!(outgoing[4].content, "Pages 1-2 generated and Script saved.");
    }

    #[test]
    fn looks_like_fabricated_media_reply_catches_fake_tables_and_ignores_normal_or_real_runs() {
        let fake = "✅ Pages 17-20 Rough Sketches - Generation Complete\n| 17 | Reality warping | Qwen_image_2.1_00041.png |\nAll files saved to: C:\\Users\\borna\\Desktop\\Manga concept\\Art_Assets\\Chapter_00_Roughs\\";
        assert!(looks_like_fabricated_media_reply(fake, true, 0));
        assert!(!looks_like_fabricated_media_reply(fake, true, 4));
        assert!(!looks_like_fabricated_media_reply(fake, false, 0));
        assert!(!looks_like_fabricated_media_reply(
            "What style should we use for Page 17 before I run it?",
            true,
            0
        ));
    }
}
