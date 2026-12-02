//! Night-Shift sequential GPU goal queue.
//!
//! Runs queued overnight goals one-by-one while respecting the 12 GB local GPU budget
//! (never collides with interactive chats, benchmarks, or Create runs) and builds a
//! consolidated `[Morning Digest]` chat thread when the batch finishes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use central_llm_core::{
    apply_project_defaults, new_id, new_message, now_stamp, scan_all_model_dirs, ChatSettings,
    CompletionRequest, NightShiftItem, OutgoingMessage, ProviderId, SecretStore, ToolSpec,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::stream_until_loaded;
use crate::helpers::{origin_for, studio_notes};
use crate::keychain::KeychainStore;
use crate::tool_runtime::{collect_tools, run_tool_with_preview};
use crate::AppState;

pub struct NightShiftState {
    pub running: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
    pub active_id: Mutex<String>,
}

impl NightShiftState {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            active_id: Mutex::new(String::new()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NightShiftStatus {
    pub running: bool,
    pub active_id: String,
    pub queued_count: usize,
}

fn filter_night_shift_tools(tools: Vec<ToolSpec>) -> Vec<ToolSpec> {
    tools
        .into_iter()
        .filter(|tool| {
            !matches!(
                tool.name.as_str(),
                "shell" | "code_edit" | "code_patch" | "update_settings" | "screenshot"
            ) && !central_llm_core::needs_command_approval(&tool.name)
        })
        .collect()
}

fn current_status(app: &AppHandle) -> Result<NightShiftStatus, String> {
    let ns = app.state::<NightShiftState>();
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    let queued_count = store
        .list_night_shift()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|i| i.status == "queued")
        .count();
    let active_id = ns.active_id.lock().map(|g| g.clone()).unwrap_or_default();
    Ok(NightShiftStatus {
        running: ns.running.load(Ordering::Relaxed),
        active_id,
        queued_count,
    })
}

#[tauri::command]
pub fn list_night_shift(app: AppHandle) -> Result<Vec<NightShiftItem>, String> {
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    store.list_night_shift().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn enqueue_night_shift(app: AppHandle, mut item: NightShiftItem) -> Result<NightShiftItem, String> {
    item.title = item.title.trim().to_string();
    item.prompt = item.prompt.trim().to_string();
    if item.prompt.is_empty() {
        return Err("Write a prompt or goal for the Night-Shift job.".into());
    }
    if item.title.is_empty() {
        item.title = item.prompt.chars().take(48).collect();
    }
    if item.provider.trim().is_empty() {
        item.provider = "local".into();
    }
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    if item.model_id.trim().is_empty() {
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        let scanned = scan_all_model_dirs(
            std::path::Path::new(&settings.models_dir),
            &settings.extra_model_dirs,
        );
        if let Some(first) = scanned.into_iter().find(|m| m.chat_capable) {
            item.model_id = first.id;
        } else if let Some(last_chat) = store.list_chats().ok().and_then(|c| c.into_iter().next()) {
            item.provider = last_chat.provider.slug().into();
            item.model_id = last_chat.model_id;
        }
    }
    if item.id.trim().is_empty() {
        item.id = new_id();
    }
    item.status = "queued".into();
    item.created_at = now_stamp();
    let saved = store.enqueue_night_shift(&item).map_err(|e| e.to_string())?;
    drop(store);
    let _ = app.emit("night-shift-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn delete_night_shift(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    store.delete_night_shift(&id).map_err(|e| e.to_string())?;
    drop(store);
    let _ = app.emit("night-shift-updated", ());
    Ok(())
}

#[tauri::command]
pub fn clear_finished_night_shift(app: AppHandle) -> Result<usize, String> {
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    let removed = store
        .clear_finished_night_shift()
        .map_err(|e| e.to_string())?;
    drop(store);
    let _ = app.emit("night-shift-updated", ());
    Ok(removed)
}

#[tauri::command]
pub fn night_shift_status(app: AppHandle) -> Result<NightShiftStatus, String> {
    current_status(&app)
}

#[tauri::command]
pub fn stop_night_shift(app: AppHandle) -> Result<(), String> {
    let ns = app.state::<NightShiftState>();
    ns.cancel.store(true, Ordering::Relaxed);
    let _ = app.emit("night-shift-updated", ());
    Ok(())
}

#[tauri::command]
pub fn run_night_shift_now(app: AppHandle) -> Result<NightShiftStatus, String> {
    let ns = app.state::<NightShiftState>();
    if ns.running.load(Ordering::Relaxed) {
        return current_status(&app);
    }
    if crate::is_local_gpu_busy(&app.state::<AppState>()) {
        return Err(
            "An active local chat, benchmark, or ComfyUI run is using the GPU. Wait for it to finish before starting Night-Shift."
                .into(),
        );
    }
    let status = current_status(&app)?;
    if status.queued_count == 0 {
        return Err("Queue at least one Night-Shift goal before starting.".into());
    }
    ns.cancel.store(false, Ordering::Relaxed);
    ns.running.store(true, Ordering::Relaxed);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        run_queue_worker(handle).await;
    });
    current_status(&app)
}

async fn run_queue_worker(app: AppHandle) {
    let mut digest_rows: Vec<(String, String, String, String)> = Vec::new();
    let mut last_provider = ProviderId::Local;
    let mut last_model = String::new();

    loop {
        let cancel_flag = app.state::<NightShiftState>().cancel.clone();
        if cancel_flag.load(Ordering::Relaxed) {
            break;
        }
        // Wait cleanly if user starts an interactive GPU task mid-batch.
        while crate::is_local_gpu_busy(&app.state::<AppState>()) {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        if cancel_flag.load(Ordering::Relaxed) {
            break;
        }

        let next_item = {
            let state = app.state::<AppState>();
            let Ok(store) = state.store.lock() else {
                break;
            };
            store
                .list_night_shift()
                .ok()
                .and_then(|list| list.into_iter().find(|i| i.status == "queued"))
        };
        let Some(item) = next_item else {
            break;
        };

        if let Ok(mut active) = app.state::<NightShiftState>().active_id.lock() {
            *active = item.id.clone();
        }
        if let Ok(store) = app.state::<AppState>().store.lock() {
            let started = now_stamp();
            let _ = store.update_night_shift_status(
                &item.id,
                "running",
                "Running…",
                "",
                Some(&started),
                None,
            );
        }
        let _ = app.emit("night-shift-updated", ());

        let provider = ProviderId::from_slug(&item.provider).unwrap_or(ProviderId::Local);
        last_provider = provider;
        if !item.model_id.is_empty() {
            last_model = item.model_id.clone();
        }

        let (status, summary, chat_id) = execute_item(&app, &item, &cancel_flag).await;
        let finished = now_stamp();
        if let Ok(store) = app.state::<AppState>().store.lock() {
            let _ = store.update_night_shift_status(
                &item.id,
                &status,
                &summary,
                &chat_id,
                None,
                Some(&finished),
            );
        }
        digest_rows.push((item.title.clone(), status, chat_id, summary));
        let _ = app.emit("night-shift-updated", ());
    }

    if !digest_rows.is_empty() {
        write_morning_digest(&app, last_provider, &last_model, &digest_rows);
    }

    if let Ok(mut active) = app.state::<NightShiftState>().active_id.lock() {
        active.clear();
    }
    app.state::<NightShiftState>()
        .running
        .store(false, Ordering::Relaxed);
    let _ = app.emit("night-shift-updated", ());
}

async fn execute_item(
    app: &AppHandle,
    item: &NightShiftItem,
    cancel: &Arc<AtomicBool>,
) -> (String, String, String) {
    let state = app.state::<AppState>();
    let provider = ProviderId::from_slug(&item.provider).unwrap_or(ProviderId::Local);
    if item.model_id.trim().is_empty() {
        return (
            "error".into(),
            "No model selected for this Night-Shift item.".into(),
            String::new(),
        );
    }

    let (settings, overrides, project) = {
        let Ok(store) = state.store.lock() else {
            return ("error".into(), "Database busy.".into(), String::new());
        };
        let Ok(settings) = store.get_settings() else {
            return ("error".into(), "Could not read settings.".into(), String::new());
        };
        let overrides = store.model_context_overrides().unwrap_or_default();
        let project = store.get_project(&item.project_id).ok().flatten();
        (settings, overrides, project)
    };

    let key = if provider.needs_key() {
        KeychainStore
            .get_key(provider.slug())
            .ok()
            .flatten()
            .unwrap_or_default()
    } else {
        String::new()
    };
    if provider.needs_key() && key.is_empty() {
        return (
            "error".into(),
            format!("No API key saved for {}.", provider.label()),
            String::new(),
        );
    }

    if provider == ProviderId::Local {
        if let Ok(mut process) = state.llama.lock() {
            let _ = crate::runtime::sync_runtime(
                app,
                &mut process,
                &settings,
                &overrides,
                Some(&item.model_id),
            );
        }
        let origin = origin_for(&settings, ProviderId::Local);
        let deadline = std::time::Instant::now() + Duration::from_secs(90);
        while std::time::Instant::now() < deadline {
            if cancel.load(Ordering::Relaxed) {
                return ("cancelled".into(), "Stopped by user.".into(), String::new());
            }
            if crate::runtime::health_ready(&state.client, &origin).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }

    let mut chat_settings = ChatSettings::default();
    chat_settings.tools.comfy = true;
    chat_settings.tools.engine = true;
    chat_settings.tools.shell = false;
    if let Some(proj) = project.as_ref() {
        apply_project_defaults(&mut chat_settings, proj);
    }

    let (chat_id, assistant_id) = {
        let Ok(store) = state.store.lock() else {
            return ("error".into(), "Database busy.".into(), String::new());
        };
        let Ok(chat) = store.create_chat(
            provider,
            &item.model_id,
            settings.context_length.max(8_192),
        ) else {
            return ("error".into(), "Could not create chat.".into(), String::new());
        };
        if !item.project_id.trim().is_empty() {
            let _ = store.set_chat_project(&chat.id, &item.project_id);
        }
        let _ = store.update_chat_settings(&chat.id, &chat_settings);
        let title = format!("[Night-Shift] {}", item.title);
        let _ = store.touch_chat(&chat.id, Some(&title), 0, chat.context_limit);
        let user_msg = new_message("user", &item.prompt, Vec::new(), None, None);
        let assistant_msg = new_message(
            "assistant",
            "",
            Vec::new(),
            Some(provider),
            Some(item.model_id.clone()),
        );
        let _ = store.insert_message(&chat.id, &user_msg);
        let _ = store.insert_message(&chat.id, &assistant_msg);
        (chat.id, assistant_msg.id)
    };

    let safe_tools = filter_night_shift_tools(collect_tools(&chat_settings, &settings));
    let mut request = CompletionRequest {
        provider,
        model: item.model_id.clone(),
        messages: vec![OutgoingMessage::text("user", item.prompt.clone())],
        settings: chat_settings,
        origin: origin_for(&settings, provider),
        tools: safe_tools,
    };
    for note in studio_notes(app, &state.client, &settings, &request, &chat_id).await {
        request
            .messages
            .insert(0, OutgoingMessage::text("system", note));
    }
    request.messages.insert(
        0,
        OutgoingMessage::text(
            "system",
            "Night-Shift unattended GPU batch run. Safe tools (Knowledge Base, Local Asset Vault, ComfyUI workflows with VRAM swap, headless Blender 5.3 pipeline, UE 5.8 log/UBT inspection) are enabled; destructive shell/code edits are disabled. Deliver a concise, actionable result.",
        ),
    );

    let halt = AtomicBool::new(false);
    let mut reply = String::new();
    let mut status = "done";
    for _ in 0..6 {
        if cancel.load(Ordering::Relaxed) {
            status = "cancelled";
            if reply.is_empty() {
                reply = "Cancelled by user.".into();
            }
            break;
        }
        match stream_until_loaded(&state.client, &request, &key, cancel, &halt, |_| {}).await {
            Ok(outcome) => {
                if outcome.cancelled {
                    status = "cancelled";
                    reply = if outcome.text.is_empty() {
                        "Cancelled by user.".into()
                    } else {
                        outcome.text
                    };
                    break;
                }
                if let Some(err) = outcome.error.filter(|_| outcome.tool_calls.is_empty()) {
                    reply = err;
                    status = "error";
                    break;
                }
                reply = outcome.text;
                if outcome.tool_calls.is_empty() {
                    break;
                }
                let mut assistant = OutgoingMessage::text("assistant", reply.clone());
                assistant.tool_calls = outcome.tool_calls.clone();
                request.messages.push(assistant);
                for call in outcome.tool_calls {
                    if !request.tools.iter().any(|t| t.name == call.name) {
                        let mut blocked =
                            OutgoingMessage::text("tool", "Blocked in unattended Night-Shift run.");
                        blocked.tool_call_id = Some(call.id);
                        blocked.tool_name = Some(call.name);
                        request.messages.push(blocked);
                        continue;
                    }
                    let result =
                        run_tool_with_preview(app, &call.name, &call.arguments, &settings, &chat_id)
                            .await;
                    let mut tool_msg = OutgoingMessage::text("tool", result.text);
                    tool_msg.tool_call_id = Some(call.id);
                    tool_msg.tool_name = Some(call.name);
                    request.messages.push(tool_msg);
                }
            }
            Err(error) => {
                reply = error.to_string();
                status = "error";
                break;
            }
        }
    }

    if let Ok(store) = state.store.lock() {
        let _ = store.update_message(&assistant_id, &reply, None);
        let _ = store.save_reply_meta(&assistant_id, status, "", &now_stamp(), "", "");
    }
    let summary: String = reply
        .replace('\n', " ")
        .trim()
        .chars()
        .take(280)
        .collect();
    (status.into(), summary, chat_id)
}

fn write_morning_digest(
    app: &AppHandle,
    provider: ProviderId,
    model_id: &str,
    rows: &[(String, String, String, String)],
) {
    let state = app.state::<AppState>();
    let Ok(store) = state.store.lock() else {
        return;
    };
    let model = if model_id.is_empty() {
        "night-shift"
    } else {
        model_id
    };
    let Ok(chat) = store.create_chat(provider, model, 8_192) else {
        return;
    };
    let title = format!(
        "[Morning Digest] Night-Shift ({} job{})",
        rows.len(),
        if rows.len() == 1 { "" } else { "s" }
    );
    let _ = store.touch_chat(&chat.id, Some(&title), 0, chat.context_limit);

    let done_count = rows.iter().filter(|r| r.1 == "done").count();
    let err_count = rows.iter().filter(|r| r.1 == "error").count();
    let mut body = format!(
        "## Morning Digest — Night-Shift Queue\n\nCompleted **{done_count}/{}** queued jobs ({err_count} errors).\n\n| Job | Status | Summary |\n| --- | --- | --- |\n",
        rows.len()
    );
    for (job_title, status, _cid, summary) in rows {
        let safe_title = job_title.replace('|', "/");
        let safe_summary = summary.replace('|', "/");
        body.push_str(&format!("| {safe_title} | `{status}` | {safe_summary} |\n"));
    }
    let msg = new_message(
        "assistant",
        &body,
        Vec::new(),
        Some(provider),
        Some(model.into()),
    );
    let _ = store.insert_message(&chat.id, &msg);
    let _ = store.save_reply_meta(&msg.id, "done", "", &now_stamp(), "", "");
}
