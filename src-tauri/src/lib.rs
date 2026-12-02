mod app_tools;
mod desktop;
mod bench;
mod code_workspace;
mod comfy_client;
mod comfy_frontend;
mod commands;
mod helpers;
mod keychain;
mod runtime;
mod studio;
mod tool_runtime;
mod voice;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use central_llm_core::{AppSettings, ApprovalReply, Store};
use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::Manager;

use crate::runtime::{apply_health, health_snapshot, probe_origin, stop, sync_runtime};
use std::sync::atomic::AtomicBool;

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
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_permission_request(|_webview, kind| match kind {
            PermissionKind::Microphone => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .setup(|app| {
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
            });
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
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.with_webview(|webview| {
                    let _ = grant_microphone(&webview);
                });
            }
            Ok(())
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
            commands::stage_attachment,
            commands::send_message,
            commands::edit_message,
            commands::regenerate_message,
            commands::branch_chat,
            commands::save_feedback,
            commands::export_feedback,
            commands::set_model_context,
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
            code_workspace::list_code_edits,
            code_workspace::resolve_code_edit,
            studio::list_plugins,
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
            studio::preview_lu_move,
            studio::move_lu_models,
            studio::delete_lu_folders,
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
