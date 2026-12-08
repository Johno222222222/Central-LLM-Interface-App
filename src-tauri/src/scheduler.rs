//! Background recurring/daily task scheduler.
//!
//! Runs safely with read-only tools (`schedule_safe_tools`) so unattended background
//! runs never trigger destructive shell, edit, desktop, or settings actions.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use central_llm_core::{
    apply_project_defaults, is_destructive_command, is_schedule_due, new_id, new_message,
    normalize_daily_time, orchestrator_mode_instructions, schedule_safe_tools, ChatSettings,
    CompletionRequest, OutgoingMessage, ProviderId, ScheduledTask, SecretStore,
};
use chrono::{DateTime, Local, Utc};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::stream_until_loaded;
use crate::helpers::{origin_for, studio_notes};
use crate::keychain::KeychainStore;
use crate::tool_runtime::{collect_tools, run_tool_full};
use crate::AppState;

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Brief startup grace period so runtime & UI finish initializing.
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            tick(&app).await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

async fn tick(app: &AppHandle) {
    let tasks = {
        let state = app.state::<AppState>();
        let Ok(store) = state.store.lock() else {
            return;
        };
        store.list_schedules().unwrap_or_default()
    };
    let now_utc = Utc::now();
    let now_local = Local::now();
    let local_hhmm = now_local.format("%H:%M").to_string();
    let local_date = now_local.format("%Y-%m-%d").to_string();

    for task in tasks {
        let last_local_date = DateTime::parse_from_rfc3339(&task.last_run_at)
            .ok()
            .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d").to_string());
        if !is_schedule_due(
            &task,
            now_utc,
            &local_hhmm,
            &local_date,
            last_local_date.as_deref(),
        ) {
            continue;
        }
        let provider = ProviderId::from_slug(&task.provider).unwrap_or(ProviderId::Local);
        if provider == ProviderId::Local && crate::is_local_gpu_busy(&app.state::<AppState>()) {
            continue;
        }
        let _ = execute_task(app, &task).await;
    }
}

#[tauri::command]
pub fn list_schedules(app: AppHandle) -> Result<Vec<ScheduledTask>, String> {
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    store.list_schedules().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn save_schedule(app: AppHandle, task: ScheduledTask) -> Result<ScheduledTask, String> {
    let mut task = task;
    if task.id.trim().is_empty() {
        task.id = new_id();
    }
    task.name = task.name.trim().to_string();
    task.prompt = task.prompt.trim().to_string();
    if task.name.is_empty() {
        return Err("Give the scheduled task a name.".into());
    }
    if task.prompt.is_empty() {
        return Err("Write a prompt for the scheduled task.".into());
    }
    if task.model_id.trim().is_empty() {
        return Err("Pick a model for the scheduled task.".into());
    }
    if task.schedule_kind.eq_ignore_ascii_case("daily") {
        task.schedule_kind = "daily".into();
        task.daily_time = normalize_daily_time(&task.daily_time)?;
    } else {
        task.schedule_kind = "interval".into();
        task.interval_minutes = task.interval_minutes.max(5);
    }
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    store
        .save_schedule(&task)
        .map_err(|error| error.to_string())?;
    drop(store);
    let _ = app.emit("schedule-updated", ());
    Ok(task)
}

#[tauri::command]
pub fn delete_schedule(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    store
        .delete_schedule(&id)
        .map_err(|error| error.to_string())?;
    drop(store);
    let _ = app.emit("schedule-updated", ());
    Ok(())
}

#[tauri::command]
pub async fn run_schedule_now(app: AppHandle, id: String) -> Result<ScheduledTask, String> {
    let task = {
        let state = app.state::<AppState>();
        let store = state
            .store
            .lock()
            .map_err(|_| "The database is busy.".to_string())?;
        store
            .list_schedules()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|item| item.id == id)
            .ok_or("That scheduled task no longer exists.")?
    };
    let provider = ProviderId::from_slug(&task.provider).unwrap_or(ProviderId::Local);
    if provider == ProviderId::Local && crate::is_local_gpu_busy(&app.state::<AppState>()) {
        return Err(
            "Finish or stop the active local chat, benchmark, or ComfyUI run before starting a local scheduled task."
                .into(),
        );
    }
    execute_task(&app, &task).await?;
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    store
        .list_schedules()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| "That scheduled task no longer exists.".into())
}

async fn execute_task(app: &AppHandle, task: &ScheduledTask) -> Result<(), String> {
    let state = app.state::<AppState>();
    let provider = ProviderId::from_slug(&task.provider).unwrap_or(ProviderId::Local);
    let (settings, overrides, project) = {
        let store = state
            .store
            .lock()
            .map_err(|_| "The database is busy.".to_string())?;
        let settings = store.get_settings().map_err(|error| error.to_string())?;
        let overrides = store.model_context_overrides().unwrap_or_default();
        let project = store.get_project(&task.project_id).ok().flatten();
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
        record_outcome(
            app,
            &task.id,
            "error",
            &format!("No API key saved for {}.", provider.label()),
            "",
        );
        return Err(format!("No API key saved for {}.", provider.label()));
    }

    if provider == ProviderId::Local {
        if let Ok(mut process) = state.llama.lock() {
            let _ = crate::runtime::sync_runtime(
                app,
                &mut process,
                &settings,
                &overrides,
                Some(&task.model_id),
            );
        }
        let origin = origin_for(&settings, ProviderId::Local);
        let deadline = std::time::Instant::now() + Duration::from_secs(90);
        while std::time::Instant::now() < deadline {
            if crate::runtime::health_ready(&state.client, &origin).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }

    let mut chat_settings = ChatSettings::default();
    chat_settings.agent_id = task.agent_id.clone();
    chat_settings.orchestrator = task.orchestrator_mode;
    chat_settings.tools.comfy = task.orchestrator_mode;
    if task.orchestrator_mode {
        chat_settings.tools.files = true;
        chat_settings.tools.shell = true;
        chat_settings.tools.web_search = true;
        chat_settings.tools.web_fetch = true;
        chat_settings.tools.desktop_control = true;
        chat_settings.tools.mcp = true;
    }
    if let Some(proj) = project.as_ref() {
        apply_project_defaults(&mut chat_settings, proj);
    }

    let (chat_id, assistant_id) = {
        let store = state
            .store
            .lock()
            .map_err(|_| "The database is busy.".to_string())?;
        let chat = store
            .create_chat(provider, &task.model_id, settings.context_length.max(8_192))
            .map_err(|error| error.to_string())?;
        if !task.project_id.trim().is_empty() {
            let _ = store.set_chat_project(&chat.id, &task.project_id);
        }
        let _ = store.update_chat_settings(&chat.id, &chat_settings);
        let title = format!("[Schedule] {}", task.name);
        let _ = store.touch_chat(&chat.id, Some(&title), 0, chat.context_limit);
        let user_msg = new_message("user", &task.prompt, Vec::new(), None, None);
        let assistant_msg = new_message(
            "assistant",
            "",
            Vec::new(),
            Some(provider),
            Some(task.model_id.clone()),
        );
        let _ = store.insert_message(&chat.id, &user_msg);
        let _ = store.insert_message(&chat.id, &assistant_msg);
        (chat.id, assistant_msg.id)
    };

    let all_tools = collect_tools(&chat_settings, &settings);
    let active_tools = if task.orchestrator_mode {
        all_tools
    } else {
        schedule_safe_tools(all_tools)
    };
    let workspace = chat_settings.workspace.clone();
    let mut request = CompletionRequest {
        provider,
        model: task.model_id.clone(),
        messages: vec![OutgoingMessage::text("user", task.prompt.clone())],
        settings: chat_settings,
        origin: origin_for(&settings, provider),
        tools: active_tools,
    };
    for note in studio_notes(app, &state.client, &settings, &request, &chat_id).await {
        request
            .messages
            .insert(0, OutgoingMessage::text("system", note));
    }
    if task.orchestrator_mode {
        request.messages.insert(
            0,
            OutgoingMessage::text(
                "system",
                format!(
                    "{}\n\nScheduled unattended Orchestrator run: execute autonomously end-to-end. Destructive OS commands are blocked unattended.",
                    orchestrator_mode_instructions(&workspace)
                ),
            ),
        );
    } else {
        request.messages.insert(
            0,
            OutgoingMessage::text(
                "system",
                "Scheduled unattended run. Read-only tools only. Be concise and direct.",
            ),
        );
    }

    let flag = AtomicBool::new(false);
    let halt = AtomicBool::new(false);
    let mut reply = String::new();
    let mut status = "done";
    let max_rounds = if task.orchestrator_mode {
        settings.orchestrator_step_cap.clamp(25, 250) as usize
    } else {
        4
    };
    for _ in 0..max_rounds {
        match stream_until_loaded(&state.client, &request, &key, &flag, &halt, |_| {}).await {
            Ok(outcome) => {
                if let Some(err) = outcome.error.filter(|_| outcome.tool_calls.is_empty()) {
                    reply = err;
                    status = "error";
                    break;
                }
                let (calls, cleaned) = crate::commands::calls_from_outcome(&outcome.tool_calls, &outcome.text);
                reply = cleaned;
                if calls.is_empty() {
                    break;
                }
                let mut assistant = OutgoingMessage::text("assistant", reply.clone());
                assistant.tool_calls = calls.clone();
                request.messages.push(assistant);
                for call in calls {
                    if !request.tools.iter().any(|t| t.name == call.name) {
                        let mut blocked =
                            OutgoingMessage::text("tool", "Blocked in unattended scheduled run.");
                        blocked.tool_call_id = Some(call.id);
                        blocked.tool_name = Some(call.name);
                        request.messages.push(blocked);
                        continue;
                    }
                    if let Some(reason) = is_destructive_command(&call.name, &call.arguments, &workspace) {
                        let mut blocked = OutgoingMessage::text(
                            "tool",
                            format!("Blocked destructive command during unattended schedule: {reason}"),
                        );
                        blocked.tool_call_id = Some(call.id);
                        blocked.tool_name = Some(call.name);
                        request.messages.push(blocked);
                        continue;
                    }
                    if call.name == "spawn_subagent" && task.orchestrator_mode {
                        let out = crate::helpers::run_helper(
                            app,
                            &state.client,
                            &request,
                            &key,
                            &flag,
                            &settings,
                            &chat_id,
                            &call.arguments,
                            12,
                            |_| {},
                        )
                        .await;
                        let mut tool_msg = OutgoingMessage::text("tool", out.text);
                        tool_msg.tool_call_id = Some(call.id);
                        tool_msg.tool_name = Some(call.name);
                        request.messages.push(tool_msg);
                        continue;
                    }
                    let outcome = run_tool_full(
                        app,
                        &call.name,
                        &call.arguments,
                        &settings,
                        &chat_id,
                        &flag,
                        task.orchestrator_mode,
                    )
                    .await;
                    let mut tool_msg = OutgoingMessage::text("tool", outcome.text);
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
        let _ = store.save_reply_meta(
            &assistant_id,
            status,
            "",
            &central_llm_core::now_stamp(),
            "",
            "",
        );
    }
    let snippet: String = reply.chars().take(400).collect();
    record_outcome(app, &task.id, status, &snippet, &chat_id);
    Ok(())
}

fn record_outcome(app: &AppHandle, id: &str, status: &str, output: &str, chat_id: &str) {
    let state = app.state::<AppState>();
    if let Ok(store) = state.store.lock() {
        let _ = store.record_schedule_run(id, status, output, chat_id);
    }
    let _ = app.emit("schedule-updated", ());
}
