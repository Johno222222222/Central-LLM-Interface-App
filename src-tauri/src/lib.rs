mod app_tools;
mod backup;
mod bench;
mod code_workspace;
mod comfy_client;
mod comfy_frontend;
mod commands;
mod desktop;
mod engine_bridge;
mod engine_tools;
mod helpers;
mod hotkey;
mod keychain;
mod knowledge_watch;
mod night_shift;
mod runtime;
mod scheduler;
mod studio;
mod tool_runtime;
mod voice;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use central_llm_core::{AppSettings, ApprovalReply, Store};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::{Manager, WindowEvent};

use crate::runtime::{apply_health, health_snapshot, probe_origin, stop, sync_runtime};

pub struct UiState {
    pub screen: String,
    pub focus: String,
}

pub struct AppState {
    pub store: Mutex<Store>,
    pub client: reqwest::Client,
    pub llama: Mutex<runtime::LlamaProcess>,
    pub data_dir: PathBuf,
    pub cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub approvals: Mutex<HashMap<String, tokio::sync::oneshot::Sender<ApprovalReply>>>,
    pub desktop_stop: Arc<AtomicBool>,
    pub desktop_chat: Mutex<Option<String>>,
    pub ui: Mutex<UiState>,
    pub bench_cancel: Arc<AtomicBool>,
    pub bench_running: Arc<AtomicBool>,
    pub bench_label: Mutex<String>,
    pub create_cancel: Arc<AtomicBool>,
    pub create_running: Arc<AtomicBool>,
    pub download_cancel: Arc<AtomicBool>,
    pub quitting: Arc<AtomicBool>,
}

/// True while an interactive local chat stream, benchmark, or ComfyUI run is active on this PC.
pub fn is_local_gpu_busy(state: &AppState) -> bool {
    if state.bench_running.load(Ordering::Relaxed)
        || state.create_running.load(Ordering::Relaxed)
    {
        return true;
    }
    if let Ok(cancels) = state.cancels.lock() {
        if cancels.values().any(|flag| !flag.load(Ordering::Relaxed)) {
            return true;
        }
    }
    false
}

pub fn run() {
    #[cfg(windows)]
    let show_event_handle = match acquire_single_instance() {
        Some(handle) => Some(handle),
        None => return,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_permission_request(|_webview, kind| match kind {
            PermissionKind::Microphone => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .setup(move |app| {
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(data.join("models"))?;
            std::fs::create_dir_all(data.join("outputs"))?;
            std::fs::create_dir_all(data.join("attachments"))?;
            let defaults = AppSettings::fresh(
                data.join("models").display().to_string(),
                data.join("outputs").display().to_string(),
            );
            let store = Store::open(&data.join("studio.db"), &defaults)
                .map_err(|error| -> Box<dyn std::error::Error> { error.to_string().into() })?;
            if let Ok(mut saved) = store.get_settings() {
                let _ = central_llm_core::organize_app_models_dir(std::path::Path::new(&saved.models_dir));
                let cleaned = central_llm_core::clean_extra_model_dirs(&saved.extra_model_dirs);
                if cleaned != saved.extra_model_dirs {
                    saved.extra_model_dirs = cleaned;
                    let _ = store.save_settings(&saved);
                }
            }
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .build()
                .expect("http client");
            app.manage(AppState {
                store: Mutex::new(store),
                client,
                llama: Mutex::new(runtime::LlamaProcess::new()),
                data_dir: data,
                cancels: Mutex::new(HashMap::new()),
                approvals: Mutex::new(HashMap::new()),
                desktop_stop: Arc::new(AtomicBool::new(false)),
                desktop_chat: Mutex::new(None),
                ui: Mutex::new(UiState {
                    screen: "chat".into(),
                    focus: String::new(),
                }),
                bench_cancel: Arc::new(AtomicBool::new(false)),
                bench_running: Arc::new(AtomicBool::new(false)),
                bench_label: Mutex::new(String::new()),
                create_cancel: Arc::new(AtomicBool::new(false)),
                create_running: Arc::new(AtomicBool::new(false)),
                download_cancel: Arc::new(AtomicBool::new(false)),
                quitting: Arc::new(AtomicBool::new(false)),
            });
            app.manage(night_shift::NightShiftState::new());
            setup_tray(app);
            crate::scheduler::start(app.handle().clone());
            crate::knowledge_watch::start(app.handle().clone());
            crate::hotkey::start(app.handle().clone());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                let settings = state
                    .store
                    .lock()
                    .ok()
                    .and_then(|store| store.get_settings().ok());
                if let Some(settings) = settings {
                    let overrides = state
                        .store
                        .lock()
                        .ok()
                        .and_then(|store| store.model_context_overrides().ok())
                        .unwrap_or_default();
                    if let Ok(mut process) = state.llama.lock() {
                        let _ = sync_runtime(&handle, &mut process, &settings, &overrides, None);
                    }
                    let snapshot = state
                        .llama
                        .lock()
                        .ok()
                        .map(|process| health_snapshot(&process));
                    if let Some(snapshot) = snapshot {
                        if snapshot.probe {
                            let healthy = probe_origin(&state.client, &snapshot.origin, true).await;
                            if let Ok(mut process) = state.llama.lock() {
                                apply_health(&mut process, &snapshot.origin, healthy);
                            }
                        }
                    }
                }
            });
            crate::desktop::install(app.handle());
            #[cfg(windows)]
            if let Some(event_raw) = show_event_handle {
                if event_raw != 0 {
                    let wake_handle = app.handle().clone();
                    let _ = std::thread::Builder::new()
                        .name("single-instance-wake".into())
                        .spawn(move || loop {
                            let wait = unsafe {
                                windows_sys::Win32::System::Threading::WaitForSingleObject(
                                    event_raw as *mut std::ffi::c_void,
                                    windows_sys::Win32::System::Threading::INFINITE,
                                )
                            };
                            if wait != 0 {
                                break;
                            }
                            if let Some(window) = wake_handle.get_webview_window("main") {
                                let _ = window.show();
                                let _ = window.unminimize();
                                let _ = window.set_focus();
                            }
                        });
                }
            }
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.with_webview(|webview| {
                    let _ = grant_microphone(&webview);
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    return;
                }
                let app = window.app_handle();
                if let Some(state) = app.try_state::<AppState>() {
                    if !state.quitting.load(Ordering::Relaxed) {
                        let hide_to_tray = state
                            .store
                            .lock()
                            .ok()
                            .and_then(|store| store.get_settings().ok())
                            .map(|settings| settings.minimize_to_tray)
                            .unwrap_or(false);
                        if hide_to_tray {
                            api.prevent_close();
                            let _ = window.hide();
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::provider_status,
            commands::save_provider_key,
            commands::clear_provider_key,
            commands::test_provider_connection,
            commands::runtime_status,
            commands::restart_runtime,
            commands::set_models_dir,
            commands::list_models,
            commands::toggle_model_pin,
            commands::set_model_display_name,
            commands::gpu_telemetry,
            commands::delete_ollama_model,
            commands::delete_local_model,
            commands::list_hf_cache,
            commands::refresh_hosted_models,
            commands::unload_all_models,
            commands::list_chats,
            commands::get_chat,
            commands::create_chat,
            commands::delete_chat,
            commands::update_chat_model,
            commands::update_chat_settings,
            commands::set_message_plan_state,
            commands::stage_attachment,
            commands::stage_attachment_bytes,
            commands::send_message,
            commands::edit_message,
            commands::regenerate_message,
            commands::switch_message_branch,
            commands::branch_chat,
            commands::save_feedback,
            commands::export_feedback,
            commands::set_model_context,
            commands::summarize_and_continue_chat,
            commands::set_ui_state,
            commands::stop_generation,
            commands::resolve_tool_approval,
            desktop::stop_desktop,
            commands::detect_lu_folder,
            commands::web_search_status,
            commands::save_web_search_key,
            commands::clear_web_search_key,
            commands::test_web_search,
            commands::list_weight_files,
            commands::search_hub,
            commands::preview_file,
            commands::open_in_editor,
            commands::hub_model,
            commands::download_model,
            commands::cancel_model_download,
            bench::start_benchmark,
            bench::cancel_benchmark,
            bench::benchmark_status,
            bench::list_benchmark_results,
            bench::list_benchmark_winners,
            bench::clear_benchmark_results,
            comfy_client::comfy_status,
            comfy_client::import_workflow,
            comfy_client::list_workflows,
            comfy_client::set_workflow_tags,
            comfy_client::set_workflow_sub_mode,
            comfy_client::delete_workflow,
            comfy_client::import_workflow_folder,
            comfy_client::move_workflow,
            comfy_client::list_create_runs,
            comfy_client::run_workflow,
            comfy_client::cancel_create_run,
            comfy_client::install_node_pack,
            comfy_client::preview_media,
            comfy_client::reveal_in_folder,
            comfy_client::create_debug_log,
            comfy_client::list_library,
            comfy_client::delete_library_file,
            voice::list_voices,
            voice::transcribe_wav,
            voice::speak_text,
            code_workspace::list_code_tree,
            code_workspace::read_code_file,
            code_workspace::propose_code_block_apply,
            code_workspace::list_code_edits,
            code_workspace::resolve_code_edit,
            code_workspace::list_code_checkpoints,
            code_workspace::undo_last_code_edit,
            studio::list_plugins,
            studio::discover_local_mcp_servers,
            studio::import_local_mcp_servers,
            studio::list_projects,
            studio::save_project,
            studio::delete_project,
            studio::set_chat_project,
            studio::list_personas,
            studio::save_persona,
            studio::delete_persona,
            studio::list_agents,
            studio::save_agent,
            studio::delete_agent,
            studio::list_memories,
            studio::save_memory,
            studio::delete_memory,
            studio::search_chats,
            studio::list_collections,
            studio::save_collection,
            studio::delete_collection,
            studio::index_knowledge,
            studio::add_watched_kb_folder,
            studio::list_rules,
            studio::save_rule,
            studio::delete_rule,
            studio::list_discovered_skills,
            studio::learn_rule,
            studio::preview_lu_move,
            studio::move_lu_models,
            studio::delete_lu_folders,
            scheduler::list_schedules,
            scheduler::save_schedule,
            scheduler::delete_schedule,
            scheduler::run_schedule_now,
            engine_bridge::engine_bridge_status,
            engine_bridge::list_kb_presets,
            engine_bridge::mount_kb_preset,
            night_shift::list_night_shift,
            night_shift::enqueue_night_shift,
            night_shift::delete_night_shift,
            night_shift::clear_finished_night_shift,
            night_shift::night_shift_status,
            night_shift::run_night_shift_now,
            night_shift::stop_night_shift,
            backup::create_backup,
            backup::restore_backup,
        ])
        .build(tauri::generate_context!())
        .expect("Central LLM Interface App failed to start")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(state) = app.try_state::<AppState>() {
                    if let Ok(mut process) = state.llama.lock() {
                        stop(&mut process);
                    }
                }
            }
        });
}

fn setup_tray(app: &tauri::App) {
    let Ok(show_item) = MenuItem::with_id(app, "tray_show", "Show Central LLM", true, None::<&str>)
    else {
        return;
    };
    let Ok(quit_item) = MenuItem::with_id(app, "tray_quit", "Quit", true, None::<&str>) else {
        return;
    };
    let Ok(menu) = Menu::with_items(app, &[&show_item, &quit_item]) else {
        return;
    };
    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("Central LLM Interface App")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray_show" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
            "tray_quit" => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.quitting.store(true, Ordering::Relaxed);
                    if let Ok(mut process) = state.llama.lock() {
                        stop(&mut process);
                    }
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Some(window) = tray.app_handle().get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    let _ = builder.build(app);
}

/// Ensure only one instance runs at a time. When a second launch occurs (e.g. clicking the
/// Desktop shortcut while minimized to the system tray), signal the running instance to
/// show and focus its main window, then exit immediately.
#[cfg(windows)]
fn acquire_single_instance() -> Option<usize> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent};

    let mutex_name: Vec<u16> = "Local\\CentralLlmInterfaceSingleInstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let event_name: Vec<u16> = "Local\\CentralLlmInterfaceShowWindow"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
        let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;
        if already_exists {
            if !event.is_null() {
                let _ = SetEvent(event);
            }
            return None;
        }
        // Intentionally hold the mutex handle for the process lifetime.
        let _ = mutex;
        Some(event as usize)
    }
}

/// Saved WebView2 microphone prefs skip PermissionRequested. Allow the app origin
/// so a previous deny does not leave Mic and the Settings list dead.
#[cfg(windows)]
fn grant_microphone(webview: &tauri::webview::PlatformWebview) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile4, ICoreWebView2_13, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::SetPermissionStateCompletedHandler;
    use windows_core::Interface;
    unsafe {
        let controller = webview.controller();
        let core = controller
            .CoreWebView2()
            .map_err(|error| error.to_string())?;
        let core: ICoreWebView2_13 = core.cast().map_err(|error| error.to_string())?;
        let profile = core.Profile().map_err(|error| error.to_string())?;
        let profile: ICoreWebView2Profile4 = profile.cast().map_err(|error| error.to_string())?;
        for origin in [
            "http://tauri.localhost",
            "https://tauri.localhost",
            "http://localhost:5173",
        ] {
            let wide: Vec<u16> = origin.encode_utf16().chain(std::iter::once(0)).collect();
            let handler = SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
            profile
                .SetPermissionState(
                    COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
                    windows_core::PCWSTR(wide.as_ptr()),
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                    &handler,
                )
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}
