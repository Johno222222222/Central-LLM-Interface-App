use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use central_llm_core::{
    brave_search_url, builtin_tools, chat_addons, code_tools, comfy_tools, desktop_tools,
    discover_skills, enabled_builtin, engine_tools, eval_math, fact_text, forget_matching,
    format_weather, html_to_text, is_destructive_command, mcp_initialize,
    mcp_initialized_notification, mcp_needs_approval, mcp_tool_name, mcp_tools_call, mcp_tools_list,
    parse_mcp_tool_list, path_is_inside, plan_read_only_tools, public_http_url, rank_chunks_hybrid,
    read_skill_by_name, skill_tools, weather_query, AddonFlags, AppSettings, ChatSettings,
    ImagePart, InputValue, McpBuffer, McpServerConfig, ToolSpec, BRAVE_SEARCH_ACCOUNT,
};
use futures_util::StreamExt;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::keychain::KeychainStore;
use crate::AppState;

pub struct ToolExecution {
    pub text: String,
    pub preview: Option<String>,
    pub image: Option<ImagePart>,
}

pub fn collect_tools(chat: &ChatSettings, settings: &AppSettings) -> Vec<ToolSpec> {
    let mut tools = if chat.orchestrator {
        builtin_tools()
    } else {
        enabled_builtin(&chat.tools)
    };
    if chat.code || (chat.orchestrator && !chat.workspace.trim().is_empty()) {
        for tool in code_tools() {
            if !tools.iter().any(|item| item.name == tool.name) {
                tools.push(tool);
            }
        }
        if !tools.iter().any(|item| item.name == "shell") {
            if let Some(shell) = builtin_tools().into_iter().find(|tool| tool.name == "shell") {
                tools.push(shell);
            }
        }
    } else if !chat.workspace.trim().is_empty() {
        for tool in code_tools() {
            if tool.name != "code_edit"
                && tool.name != "code_patch"
                && !tools.iter().any(|item| item.name == tool.name)
            {
                tools.push(tool);
            }
        }
    }
    if chat.desktop || chat.tools.desktop_control || chat.orchestrator {
        for tool in desktop_tools() {
            if !tools.iter().any(|item| item.name == tool.name) {
                tools.push(tool);
            }
        }
    }
    if chat.tools.app || chat.code || chat.agent || chat.orchestrator {
        for tool in skill_tools() {
            if !tools.iter().any(|item| item.name == tool.name) {
                tools.push(tool);
            }
        }
    }
    if chat.tools.comfy || chat.orchestrator {
        for tool in comfy_tools() {
            if !tools.iter().any(|item| item.name == tool.name) {
                tools.push(tool);
            }
        }
    }
    if chat.tools.engine || chat.orchestrator {
        for tool in engine_tools() {
            if !tools.iter().any(|item| item.name == tool.name) {
                tools.push(tool);
            }
        }
    }
    // Enable Personas/Agents/Memory/KB/Subagents in both normal Chat, Code, and Orchestrator Mode.
    for tool in chat_addons(AddonFlags {
        calculator: settings.calculator_enabled,
        weather: settings.weather_enabled,
        knowledge: !chat.kb_collection_id.trim().is_empty(),
    }) {
        if !tools.iter().any(|item| item.name == tool.name) {
            tools.push(tool);
        }
    }
    if chat.tools.mcp || chat.orchestrator {
        for server in settings.mcp_servers.iter().filter(|server| server.enabled) {
            if let Ok(found) = mcp_list(server) {
                for mut tool in found {
                    let remote_name = tool.name.clone();
                    tool.name = mcp_tool_name(&server.name, &remote_name);
                    tool.title = format!("{} · {}", server.name, remote_name);
                    tool.description = format!("{} (from {})", tool.description, server.name);
                    tools.push(tool);
                }
            }
        }
    }
    if chat.plan && !chat.orchestrator {
        tools = plan_read_only_tools(tools);
    }
    tools
}

pub fn tool_needs_approval(settings: &AppSettings, name: &str) -> bool {
    if name.starts_with("mcp_") {
        let server = settings.mcp_servers.iter().find(|srv| {
            let prefix = format!("mcp_{}_", sanitize_mcp_prefix(&srv.name));
            name.starts_with(&prefix)
        });
        return mcp_needs_approval(server, name);
    }
    central_llm_core::needs_command_approval(name)
}

/// Evaluate whether a tool call requires user approval in the current chat context.
/// In Orchestrator Mode, non-destructive tools auto-execute while destructive OS commands still prompt.
pub fn approval_reason_for_call(
    settings: &AppSettings,
    chat: &ChatSettings,
    name: &str,
    arguments: &str,
) -> Option<String> {
    if chat.orchestrator {
        return is_destructive_command(name, arguments, &chat.workspace);
    }
    if tool_needs_approval(settings, name) {
        return Some(format!("Approve {name} tool call"));
    }
    None
}

fn sanitize_mcp_prefix(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

pub async fn run_tool(
    app: &AppHandle,
    name: &str,
    arguments: &str,
    settings: &AppSettings,
    chat_id: &str,
) -> String {
    run_tool_with_preview(app, name, arguments, settings, chat_id)
        .await
        .text
}

pub async fn run_tool_with_preview(
    app: &AppHandle,
    name: &str,
    arguments: &str,
    settings: &AppSettings,
    chat_id: &str,
) -> ToolExecution {
    let never_cancelled = AtomicBool::new(false);
    run_tool_full(app, name, arguments, settings, chat_id, &never_cancelled, false).await
}

pub async fn run_tool_full(
    app: &AppHandle,
    name: &str,
    arguments: &str,
    settings: &AppSettings,
    chat_id: &str,
    flag: &AtomicBool,
    orchestrator: bool,
) -> ToolExecution {
    let trimmed_args = arguments.trim();
    let args: Value = if trimmed_args.is_empty() {
        json!({})
    } else {
        match serde_json::from_str::<Value>(trimmed_args) {
            Ok(v) => v,
            Err(err) => {
                return ToolExecution {
                    text: format!(
                        "Malformed or truncated JSON arguments for {name} ({err}). Keep each tool payload concise (under ~2,500 chars); for large files, split across multiple file_write calls with append=true or run a short Python generator script via shell."
                    ),
                    preview: None,
                    image: None,
                };
            }
        }
    };
    if let Some(rest) = name.strip_prefix("mcp_") {
        let text = call_named_mcp(settings, rest, &args);
        return ToolExecution {
            text,
            preview: None,
            image: None,
        };
    }
    if name.starts_with("desktop_") {
        let out = crate::desktop::run_desktop_tool(app, name, &args, flag).await;
        return ToolExecution {
            text: out.text,
            preview: out.preview,
            image: out.image,
        };
    }
    if name == "run_comfy_workflow" {
        return run_comfy_workflow_tool(app, chat_id, &args).await;
    }
    let text = match name {
        "list_comfy_workflows" => list_comfy_workflows_tool(app),
        "search_local_assets" => {
            let settings_owned = settings.clone();
            let args_owned = args.clone();
            tokio::task::spawn_blocking(move || {
                crate::engine_tools::search_local_assets(&settings_owned, &args_owned)
            })
            .await
            .unwrap_or_else(|e| e.to_string())
        }
        "blender_process_mesh" => {
            let settings_owned = settings.clone();
            let args_owned = args.clone();
            tokio::task::spawn_blocking(move || {
                crate::engine_tools::blender_process_mesh(&settings_owned, &args_owned)
            })
            .await
            .unwrap_or_else(|e| e.to_string())
        }
        "ue5_check_build_and_logs" => {
            let args_owned = args.clone();
            tokio::task::spawn_blocking(move || {
                crate::engine_tools::ue5_check_build_and_logs(&args_owned)
            })
            .await
            .unwrap_or_else(|e| e.to_string())
        }
        "web_search" => {
            web_search(
                app,
                args.get("query")
                    .and_then(|item| item.as_str())
                    .unwrap_or(""),
            )
            .await
        }
        "web_fetch" => {
            web_fetch(
                app,
                args.get("url").and_then(|item| item.as_str()).unwrap_or(""),
            )
            .await
        }
        "file_write" => file_write(app, settings, chat_id, &args),
        "file_download" => file_download(app, settings, chat_id, &args).await,
        "code_list" | "code_read" | "code_search" | "code_outline" | "code_patch" | "code_edit" => {
            code_tool(app, chat_id, name, &args, orchestrator)
        }
        "list_skills" => list_skills_tool(app, chat_id),
        "read_skill" => read_skill_tool(
            app,
            chat_id,
            args.get("name").and_then(|item| item.as_str()).unwrap_or(""),
        ),
        "calculator" => eval_math(args.get("expression").and_then(|item| item.as_str()).unwrap_or(""))
            .unwrap_or_else(|error| error),
        "weather" => {
            weather(
                &app.state::<AppState>().client,
                args.get("place").and_then(|item| item.as_str()).unwrap_or(""),
            )
            .await
        }
        "remember" => remember(app, chat_id, &args),
        "forget" => forget(app, chat_id, &args),
        "search_knowledge" => search_knowledge(
            app,
            settings,
            chat_id,
            args.get("query").and_then(|item| item.as_str()).unwrap_or(""),
        )
        .await,
        "files" => files(
            settings,
            args.get("action")
                .and_then(|item| item.as_str())
                .unwrap_or(""),
            args.get("path")
                .and_then(|item| item.as_str())
                .unwrap_or(""),
        ),
        "shell" => {
            let timeout = args
                .get("timeout_secs")
                .and_then(|v| v.as_u64())
                .unwrap_or(if orchestrator { 180 } else { 60 })
                .clamp(5, 600);
            shell(
                args.get("command")
                    .and_then(|item| item.as_str())
                    .unwrap_or(""),
                crate::code_workspace::chat_workspace(app, chat_id).ok().as_deref(),
                timeout,
                orchestrator,
            )
        }
        "screenshot" => screenshot(&app.state::<AppState>().data_dir),
        "get_app_state" => crate::app_tools::app_state_text(app, chat_id),
        "list_settings" => crate::app_tools::settings_text(app, chat_id),
        "list_models" => crate::app_tools::models_text(app),
        "list_threads" => crate::app_tools::threads_text(app),
        "get_server_status" => crate::app_tools::server_status_text(app),
        "update_settings" => crate::app_tools::apply_setting_change(app, chat_id, arguments)
            .unwrap_or_else(|error| error),
        "open_tab" => crate::app_tools::open_tab(app, arguments),
        _ => format!("Unknown tool {name}."),
    };
    ToolExecution {
        text,
        preview: None,
        image: None,
    }
}

fn list_comfy_workflows_tool(app: &AppHandle) -> String {
    let state = app.state::<AppState>();
    let Ok(store) = state.store.lock() else {
        return "The database is busy.".into();
    };
    let workflows = store.list_workflows().unwrap_or_default();
    if workflows.is_empty() {
        return "No ComfyUI workflows are imported yet. Import workflow JSON files on the Create tab first.".into();
    }
    let rows: Vec<Value> = workflows
        .into_iter()
        .enumerate()
        .map(|(idx, wf)| {
            let mut visible: Vec<&central_llm_core::WorkflowInput> = wf
                .inputs
                .iter()
                .filter(|input| !input.advanced)
                .collect();
            visible.sort_by_key(|input| {
                let name_l = input.name.to_ascii_lowercase();
                let label_l = input.label.to_ascii_lowercase();
                if label_l.contains("filename") || name_l.contains("filename") {
                    3
                } else if input.kind == "prompt"
                    || name_l == "prompt"
                    || label_l.starts_with("prompt")
                {
                    0
                } else if matches!(input.kind.as_str(), "image" | "video" | "audio") {
                    1
                } else {
                    2
                }
            });
            let inputs: Vec<String> = visible
                .into_iter()
                .map(|input| format!("{} ({})", input.label, input.kind))
                .take(4)
                .collect();
            json!({
                "index": idx + 1,
                "id": wf.id,
                "name": wf.name,
                "kind": wf.kind,
                "subMode": wf.sub_mode,
                "inputs": inputs,
            })
        })
        .collect();
    serde_json::to_string_pretty(&rows).unwrap_or_else(|_| "[]".into())
}

async fn run_comfy_workflow_tool(
    app: &AppHandle,
    chat_id: &str,
    args: &Value,
) -> ToolExecution {
    let wanted = args
        .get("workflow")
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return ToolExecution {
            text: "Pass a workflow index (e.g. \"1\") or name from list_comfy_workflows.".into(),
            preview: None,
            image: None,
        };
    }
    let (all_workflows, workflow, fallback_hint, project_subfolder, workspace_dir, latest_chat_image) = {
        let state = app.state::<AppState>();
        let Ok(store) = state.store.lock() else {
            return ToolExecution {
                text: "The database is busy.".into(),
                preview: None,
                image: None,
            };
        };
        let workflows = store.list_workflows().unwrap_or_default();
        let found = central_llm_core::resolve_workflow_query(&workflows, wanted).cloned();
        let hint = if found.is_none() {
            workflows
                .iter()
                .enumerate()
                .take(8)
                .map(|(i, wf)| format!("[{}] {} ({}/{})", i + 1, wf.name, wf.kind, wf.sub_mode))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            String::new()
        };
        let chat = store.get_chat(chat_id).ok();
        let project = chat
            .as_ref()
            .and_then(|c| store.get_project(&c.project_id).ok().flatten());
        let project_subfolder = project
            .as_ref()
            .map(|proj| proj.comfy_subfolder.clone())
            .unwrap_or_default();
        let workspace_dir = chat
            .as_ref()
            .map(|c| c.settings.workspace.trim().to_string())
            .filter(|p| !p.is_empty() && Path::new(p).is_dir())
            .or_else(|| {
                project
                    .as_ref()
                    .map(|p| p.workspace.trim().to_string())
                    .filter(|p| !p.is_empty() && Path::new(p).is_dir())
            })
            .map(PathBuf::from);
        let latest_chat_image = chat.and_then(|c| {
            c.messages.iter().rev().find_map(|msg| {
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
        (
            workflows,
            found,
            hint,
            project_subfolder,
            workspace_dir,
            latest_chat_image,
        )
    };
    let Some(workflow) = workflow else {
        let suffix = if fallback_hint.is_empty() {
            "Call list_comfy_workflows first.".to_string()
        } else {
            format!("Available workflows include: {fallback_hint}. Pass an index like \"1\" or exact name.")
        };
        return ToolExecution {
            text: format!("No ComfyUI workflow matched \"{wanted}\". {suffix}"),
            preview: None,
            image: None,
        };
    };

    let random_seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_nanos() as u64) & 0x7FFF_FFFF_FFFF)
        .unwrap_or(1_234_567)
        .max(1);
    let normalized_args =
        normalize_comfy_tool_args(&workflow, args, latest_chat_image.as_deref());
    if let Err(reason) = validate_comfy_image_requirement(&workflow, &normalized_args, &all_workflows) {
        return ToolExecution {
            text: reason,
            preview: None,
            image: None,
        };
    }
    let overrides: Vec<InputValue> =
        central_llm_core::build_comfy_tool_overrides(&workflow, &normalized_args, Some(random_seed));

    let explicit_sub = args
        .get("subfolder")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let subfolder = if !explicit_sub.is_empty() {
        Some(explicit_sub)
    } else if !project_subfolder.trim().is_empty() {
        Some(project_subfolder.as_str())
    } else {
        None
    };

    match crate::comfy_client::execute_workflow_with_vram_swap(
        app,
        &workflow.id,
        overrides,
        subfolder,
        true,
    )
    .await
    {
        Ok(run) => {
            let preview_json = json!({
                "kind": "comfy_outputs",
                "workflow": workflow.name,
                "workflowKind": workflow.kind,
                "outputs": run.outputs,
            })
            .to_string();
            let paths: Vec<String> = run
                .outputs
                .iter()
                .map(|o| format!("{} ({}) -> {}", o.filename, o.kind, o.path))
                .collect();
            let mut text = format!(
                "ComfyUI workflow \"{}\" finished and produced {} output(s):\n{}",
                workflow.name,
                run.outputs.len(),
                paths.join("\n")
            );
            if let Some(ws) = workspace_dir.as_deref() {
                let mirrored = mirror_comfy_outputs_to_workspace(ws, subfolder, &run.outputs);
                if !mirrored.is_empty() {
                    let mirror_lines: Vec<String> = mirrored
                        .iter()
                        .map(|(rel, full)| format!("{rel} -> {}", full.display()))
                        .collect();
                    text.push_str(&format!("\n\nSaved to workspace:\n{}", mirror_lines.join("\n")));
                }
            }
            ToolExecution {
                text,
                preview: Some(preview_json),
                image: None,
            }
        }
        Err(error) => ToolExecution {
            text: format!("ComfyUI workflow \"{}\" failed: {error}", workflow.name),
            preview: None,
            image: None,
        },
    }
}

async fn web_search(app: &AppHandle, query: &str) -> String {
    if query.trim().is_empty() {
        return "Say what to search for.".into();
    }
    let key = KeychainStore
        .get_account(BRAVE_SEARCH_ACCOUNT)
        .ok()
        .flatten()
        .unwrap_or_default();
    if key.is_empty() {
        return "Add a Brave Search key in Settings before web search can run.".into();
    }
    let state = app.state::<AppState>();
    let response = state
        .client
        .get(brave_search_url(query))
        .header("X-Subscription-Token", key)
        .send()
        .await;
    match response {
        Ok(response) if response.status().is_success() => {
            let body = response.text().await.unwrap_or_default();
            summarize_brave(&body)
        }
        Ok(response) => format!("Web search returned HTTP {}.", response.status()),
        Err(error) => format!("Web search could not connect. {error}"),
    }
}

fn summarize_brave(body: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return "Web search returned something that was not JSON.".into();
    };
    let Some(results) = value
        .pointer("/web/results")
        .and_then(|item| item.as_array())
    else {
        return "Web search returned no results.".into();
    };
    if results.is_empty() {
        return "Web search returned no results.".into();
    }
    results
        .iter()
        .take(5)
        .map(|item| {
            let title = item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Result");
            let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let snippet = item
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            format!("{title}\n{url}\n{snippet}")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

async fn web_fetch(app: &AppHandle, url: &str) -> String {
    let url = match public_http_url(url) {
        Ok(url) => url,
        Err(error) => return error,
    };
    let state = app.state::<AppState>();
    match state.client.get(&url).send().await {
        Ok(response) if response.status().is_success() => {
            let body = response.text().await.unwrap_or_default();
            let text = html_to_text(&body);
            truncate(&text, 12_000)
        }
        Ok(response) => format!("Fetch returned HTTP {}.", response.status()),
        Err(error) => format!("Could not fetch that page. {error}"),
    }
}

fn files(settings: &AppSettings, action: &str, path: &str) -> String {
    if settings.approved_folders.is_empty() {
        return "Files is on, but no folder is approved in Settings.".into();
    }
    let candidate = Path::new(path);
    let allowed = settings
        .approved_folders
        .iter()
        .any(|root| path_is_inside(Path::new(root), candidate));
    if !allowed {
        return "That path is outside the folders approved in Settings.".into();
    }
    match action {
        "list" => match std::fs::read_dir(candidate) {
            Ok(entries) => {
                let mut names = entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect::<Vec<_>>();
                names.sort();
                let truncated = names.len() > 60;
                names.truncate(60);
                if names.is_empty() {
                    "That folder is empty.".into()
                } else {
                    let mut text = names.join("\n");
                    if truncated {
                        text.push_str("\n…listing truncated");
                    }
                    truncate(&text, 4_000)
                }
            }
            Err(error) => format!("Could not list that folder. {error}"),
        },
        "read" => match std::fs::read(candidate) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                truncate(&text, 8_000)
            }
            Err(error) => format!("Could not read that file. {error}"),
        },
        _ => "Use action list or read.".into(),
    }
}

fn resolve_writable_path(
    app: &AppHandle,
    settings: &AppSettings,
    chat_id: &str,
    raw: &str,
) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Provide a file path.".into());
    }
    let ws = crate::code_workspace::chat_workspace(app, chat_id).ok();
    let candidate = PathBuf::from(trimmed);
    let resolved = if candidate.is_absolute() {
        candidate
    } else if let Some(root) = ws.as_ref() {
        root.join(&candidate)
    } else {
        return Err("Pass an absolute path inside an approved folder, or select a workspace folder first.".into());
    };
    let in_ws = ws
        .as_ref()
        .is_some_and(|root| path_is_inside(root, &resolved));
    let in_approved = settings
        .approved_folders
        .iter()
        .any(|root| path_is_inside(Path::new(root), &resolved));
    if !in_ws && !in_approved {
        return Err(format!(
            "Path {} is outside the workspace and approved folders.",
            resolved.display()
        ));
    }
    Ok(resolved)
}

fn file_write(app: &AppHandle, settings: &AppSettings, chat_id: &str, args: &Value) -> String {
    let raw_path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let append = args.get("append").and_then(|v| v.as_bool()).unwrap_or(false);
    let dest = match resolve_writable_path(app, settings, chat_id, raw_path) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if let Some(parent) = dest.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            return format!("Could not create directory {}: {err}", parent.display());
        }
    }
    let write_res = if append {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&dest)
            .and_then(|mut f| f.write_all(content.as_bytes()))
    } else {
        std::fs::write(&dest, content.as_bytes())
    };
    match write_res {
        Ok(()) => format!(
            "{} {} bytes to {}",
            if append { "Appended" } else { "Wrote" },
            content.len(),
            dest.display()
        ),
        Err(err) => format!("Could not write {}: {err}", dest.display()),
    }
}

async fn file_download(app: &AppHandle, settings: &AppSettings, chat_id: &str, args: &Value) -> String {
    let raw_url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
    let raw_dest = args
        .get("destination")
        .or_else(|| args.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let url = match public_http_url(raw_url) {
        Ok(u) => u,
        Err(err) => return err,
    };
    let dest = match resolve_writable_path(app, settings, chat_id, raw_dest) {
        Ok(p) => p,
        Err(err) => return err,
    };
    if let Some(parent) = dest.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            return format!("Could not create directory {}: {err}", parent.display());
        }
    }
    let client = app.state::<AppState>().client.clone();
    let response = match client
        .get(&url)
        .header("User-Agent", "Central-LLM-Interface-App/1.5")
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => return format!("Download failed for {url}: {err}"),
    };
    if !response.status().is_success() {
        return format!("Download returned HTTP {} for {url}.", response.status());
    }
    let tmp = dest.with_extension("download.part");
    let mut file = match std::fs::File::create(&tmp) {
        Ok(f) => f,
        Err(err) => return format!("Could not create {}: {err}", tmp.display()),
    };
    let mut stream = response.bytes_stream();
    let mut total: u64 = 0;
    const MAX_BYTES: u64 = 10 * 1024 * 1024 * 1024; // 10 GB safety ceiling
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(bytes) => {
                total = total.saturating_add(bytes.len() as u64);
                if total > MAX_BYTES {
                    drop(file);
                    let _ = std::fs::remove_file(&tmp);
                    return "Download aborted: exceeded 10 GB safety limit.".into();
                }
                if let Err(err) = file.write_all(&bytes) {
                    drop(file);
                    let _ = std::fs::remove_file(&tmp);
                    return format!("Write failed during download: {err}");
                }
            }
            Err(err) => {
                drop(file);
                let _ = std::fs::remove_file(&tmp);
                return format!("Network error during download: {err}");
            }
        }
    }
    let _ = file.flush();
    drop(file);
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    if let Err(err) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        return format!("Could not move downloaded file into place: {err}");
    }
    let mb = total as f64 / (1024.0 * 1024.0);
    format!("Downloaded {total} bytes ({mb:.2} MB) from {url} to {}", dest.display())
}

fn code_tool(app: &AppHandle, chat_id: &str, name: &str, args: &Value, orchestrator: bool) -> String {
    let root = match crate::code_workspace::chat_workspace(app, chat_id) {
        Ok(root) => root,
        Err(error) => return error,
    };
    match name {
        "code_list" => {
            let relative = args.get("path").and_then(|item| item.as_str()).unwrap_or("");
            match crate::code_workspace::list_dir(&root, relative) {
                Ok(entries) if entries.is_empty() => format!(
                    "Folder {} is empty. Do not invent files inside it.",
                    root.join(relative.trim()).display()
                ),
                Ok(entries) => {
                    let mut lines = vec![format!("Workspace {}.", root.display())];
                    lines.push("Use only these relative paths. Do not invent others:".into());
                    for entry in entries {
                        lines.push(entry.path);
                    }
                    lines.join("\n")
                }
                Err(error) => error,
            }
        }
        "code_read" => crate::code_workspace::read_workspace_file(
            &root,
            args.get("path").and_then(|item| item.as_str()).unwrap_or(""),
        ),
        "code_search" => crate::code_workspace::search_workspace(
            &root,
            args.get("query").and_then(|item| item.as_str()).unwrap_or(""),
        ),
        "code_outline" => crate::code_workspace::outline_workspace_file(
            &root,
            args.get("path").and_then(|item| item.as_str()).unwrap_or(""),
        ),
        "code_patch" => {
            let path = args.get("path").and_then(|item| item.as_str()).unwrap_or("");
            let target = args.get("target").and_then(|item| item.as_str()).unwrap_or("");
            let replacement = args.get("replacement").and_then(|item| item.as_str()).unwrap_or("");
            if orchestrator {
                crate::code_workspace::apply_direct_patch(app, chat_id, &root, path, target, replacement)
            } else {
                crate::code_workspace::propose_patch(app, chat_id, &root, path, target, replacement)
            }
        }
        "code_edit" => {
            let path = args.get("path").and_then(|item| item.as_str()).unwrap_or("");
            let content = args.get("content").and_then(|item| item.as_str()).unwrap_or("");
            if orchestrator {
                crate::code_workspace::apply_direct_edit(app, chat_id, &root, path, content)
            } else {
                crate::code_workspace::propose_edit(app, chat_id, &root, path, content)
            }
        }
        _ => format!("Unknown tool {name}."),
    }
}

fn list_skills_tool(app: &AppHandle, chat_id: &str) -> String {
    let ws = crate::code_workspace::chat_workspace(app, chat_id)
        .ok()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let roots = crate::helpers::skill_roots_for(app, &ws);
    let skills = discover_skills(&roots);
    if skills.is_empty() {
        return "No SKILL.md files found.".into();
    }
    skills
        .into_iter()
        .map(|s| format!("- {} [{}]: {}", s.name, s.source, s.description))
        .collect::<Vec<_>>()
        .join("\n")
}

fn read_skill_tool(app: &AppHandle, chat_id: &str, name: &str) -> String {
    let ws = crate::code_workspace::chat_workspace(app, chat_id)
        .ok()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let roots = crate::helpers::skill_roots_for(app, &ws);
    let skills = discover_skills(&roots);
    read_skill_by_name(&skills, name).unwrap_or_else(|err| err)
}

fn workspace_child(root: &std::path::Path, relative: &str) -> std::path::PathBuf {
    central_llm_core::workspace_file(root, relative).unwrap_or_else(|_| root.to_path_buf())
}

#[cfg(windows)]
fn detect_windows_python_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Python315"),
        PathBuf::from(r"C:\Python314"),
        PathBuf::from(r"C:\Python313"),
        PathBuf::from(r"C:\Python312"),
        PathBuf::from(r"C:\Python311"),
    ];
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let py_root = PathBuf::from(local_app).join("Programs").join("Python");
        if let Ok(entries) = std::fs::read_dir(py_root) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.join("python.exe").is_file())
                .collect();
            found.sort();
            found.reverse();
            candidates.extend(found);
        }
    }
    candidates
        .into_iter()
        .find(|dir| dir.join("python.exe").is_file())
}

#[cfg(windows)]
fn normalize_windows_python_command(command: &str, python_dir: Option<&Path>) -> String {
    let Some(dir) = python_dir else {
        return command.to_string();
    };
    if dir.join("python3.exe").is_file() {
        return command.to_string();
    }
    let py_exe = dir.join("python.exe");
    let py_str = py_exe.display().to_string();
    let trimmed = command.trim_start();
    if let Some(rest) = trimmed
        .strip_prefix("python3 ")
        .or_else(|| trimmed.strip_prefix("python3\t"))
    {
        return format!("\"{py_str}\" {rest}");
    }
    if trimmed.eq_ignore_ascii_case("python3") {
        return format!("\"{py_str}\"");
    }
    command.replace(" python3 ", &format!(" \"{py_str}\" "))
}

fn shell(command: &str, cwd: Option<&std::path::Path>, timeout_secs: u64, orchestrator: bool) -> String {
    if command.trim().is_empty() {
        return "There was no command to run.".into();
    }
    if !orchestrator {
        let lower = command.to_ascii_lowercase();
        if lower.contains("\\temp\\") || lower.contains("/temp/") || lower.contains("%temp%") {
            return "Do not write files in Temp. Use code_edit with a path relative to the workspace, and only when the user asked for a code change.".into();
        }
    }
    #[cfg(windows)]
    let (effective_cmd, py_dir) = {
        let dir = detect_windows_python_dir();
        let norm = normalize_windows_python_command(command, dir.as_deref());
        (norm, dir)
    };
    #[cfg(not(windows))]
    let effective_cmd = command.to_string();

    let mut process = if cfg!(windows) {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", &effective_cmd]);
        #[cfg(windows)]
        if let Some(dir) = py_dir.as_ref() {
            let scripts = dir.join("Scripts");
            let current_path = std::env::var("PATH").unwrap_or_default();
            let patched_path = format!("{};{};{}", dir.display(), scripts.display(), current_path);
            cmd.env("PATH", patched_path);
        }
        cmd
    } else {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &effective_cmd]);
        cmd
    };
    if let Some(cwd) = cwd {
        process.current_dir(cwd);
    }
    process.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match crate::runtime::spawn_hidden(process) {
        Ok(child) => child,
        Err(error) => return format!("Could not run that command. {error}"),
    };
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let mut err = String::new();
        if let Some(pipe) = stdout.as_mut() {
            let _ = pipe.read_to_string(&mut out);
        }
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.read_to_string(&mut err);
        }
        (out, err)
    });
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > Duration::from_secs(timeout_secs) => {
                let _ = child.kill();
                let _ = child.wait();
                return format!("The command did not finish within {timeout_secs} seconds.");
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => return format!("Could not wait for that command. {error}"),
        }
    };
    let (out, err) = reader.join().unwrap_or_default();
    let mut text = out;
    if !err.trim().is_empty() {
        text.push('\n');
        text.push_str(&err);
    }
    text.push_str(&format!("\nexit {}", status.code().unwrap_or(-1)));
    truncate(&text, 12_000)
}

fn screenshot(data_dir: &Path) -> String {
    #[cfg(windows)]
    {
        let dest = data_dir.join("attachments");
        let _ = std::fs::create_dir_all(&dest);
        let file = dest.join(format!("screenshot-{}.bmp", std::process::id()));
        match capture_screen(&file) {
            Ok(()) => format!("Saved a screenshot at {}", file.display()),
            Err(error) => format!("Screenshot failed. {error}"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = data_dir;
        "Screenshot runs on Windows.".into()
    }
}

#[cfg(windows)]
fn capture_screen(path: &Path) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: *mut c_void) -> *mut c_void;
        fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateCompatibleBitmap(hdc: *mut c_void, width: i32, height: i32) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
        fn DeleteObject(object: *mut c_void) -> i32;
        fn BitBlt(
            dest: *mut c_void,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            src: *mut c_void,
            src_x: i32,
            src_y: i32,
            rop: u32,
        ) -> i32;
        fn GetDIBits(
            hdc: *mut c_void,
            bitmap: *mut c_void,
            start: u32,
            lines: u32,
            bits: *mut c_void,
            info: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
    }
    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels: i32,
        y_pels: i32,
        clr_used: u32,
        clr_important: u32,
    }
    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
    }
    unsafe {
        let width = GetSystemMetrics(0);
        let height = GetSystemMetrics(1);
        if width <= 0 || height <= 0 {
            return Err("No screen was found.".into());
        }
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("Could not read the screen.".into());
        }
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        if memory.is_null() || bitmap.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("Could not prepare the capture.".into());
        }
        let previous = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, width, height, screen, 0, 0, 0x00CC_0020);
        let stride = (width as usize) * 4;
        let mut pixels = vec![0u8; stride * height as usize];
        let mut info = BitmapInfo {
            header: BitmapInfoHeader {
                size: 40,
                width,
                height,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: pixels.len() as u32,
                x_pels: 0,
                y_pels: 0,
                clr_used: 0,
                clr_important: 0,
            },
        };
        let rows = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr() as *mut c_void,
            &mut info,
            0,
        );
        SelectObject(memory, previous);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        if copied == 0 || rows == 0 {
            return Err("Could not copy the screen.".into());
        }
        write_bmp(path, width, height, &pixels)
    }
}

#[cfg(windows)]
fn write_bmp(path: &Path, width: i32, height: i32, pixels: &[u8]) -> Result<(), String> {
    let image_size = pixels.len() as u32;
    let offset = 14 + 40;
    let file_size = offset + image_size;
    let mut bytes = Vec::with_capacity(file_size as usize);
    bytes.extend_from_slice(b"BM");
    bytes.extend_from_slice(&file_size.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(&40u32.to_le_bytes());
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&image_size.to_le_bytes());
    bytes.extend_from_slice(&[0u8; 16]);
    bytes.extend_from_slice(pixels);
    std::fs::write(path, bytes).map_err(|error| error.to_string())
}

fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

fn call_named_mcp(settings: &AppSettings, prefixed: &str, args: &Value) -> String {
    let wanted = format!("mcp_{prefixed}");
    for server in settings.mcp_servers.iter().filter(|server| server.enabled) {
        let Ok(tools) = mcp_list(server) else {
            continue;
        };
        for tool in tools {
            if mcp_tool_name(&server.name, &tool.name) == wanted {
                return mcp_call(&server, &tool.name, args).unwrap_or_else(|error| error);
            }
        }
    }
    format!("No connected MCP tool matches {prefixed}.")
}

fn mcp_list(server: &McpServerConfig) -> Result<Vec<ToolSpec>, String> {
    let messages = mcp_exchange(
        server,
        &[
            mcp_initialize(1),
            mcp_initialized_notification(),
            mcp_tools_list(2),
        ],
    )?;
    Ok(messages
        .iter()
        .find_map(|message| {
            let tools = parse_mcp_tool_list(message);
            if tools.is_empty() {
                None
            } else {
                Some(tools)
            }
        })
        .unwrap_or_default())
}

fn mcp_call(server: &McpServerConfig, name: &str, args: &Value) -> Result<String, String> {
    let messages = mcp_exchange(
        server,
        &[
            mcp_initialize(1),
            mcp_initialized_notification(),
            mcp_tools_call(3, name, args),
        ],
    )?;
    let Some(message) = messages
        .iter()
        .find(|message| message.get("id").and_then(|id| id.as_i64()) == Some(3))
    else {
        return Err("The MCP server did not answer the tool call.".into());
    };
    if let Some(error) = message
        .pointer("/error/message")
        .and_then(|item| item.as_str())
    {
        return Err(error.to_string());
    }
    Ok(message
        .pointer("/result/content")
        .map(|item| item.to_string())
        .unwrap_or_else(|| message.to_string()))
}

fn mcp_exchange(server: &McpServerConfig, outbound: &[Value]) -> Result<Vec<Value>, String> {
    if !server.url.trim().is_empty() {
        return mcp_http_exchange(server, outbound);
    }
    if server.command.trim().is_empty() {
        return Err(format!("{} has no command or URL configured.", server.name));
    }
    let mut command = Command::new(&server.command);
    command
        .args(&server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if !server.env.is_empty() {
        command.envs(&server.env);
    }
    hide_console(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start {}. {error}", server.name))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| format!("{} has no input.", server.name))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("{} has no output.", server.name))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = McpBuffer::default();
        let mut chunk = [0u8; 4096];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(size) => {
                    for message in buffer.push(&chunk[..size]) {
                        let _ = tx.send(message);
                    }
                }
            }
        }
    });
    for payload in outbound {
        let frame = central_llm_core::encode_mcp_message(payload);
        stdin
            .write_all(frame.as_bytes())
            .map_err(|error| format!("Could not talk to {}. {error}", server.name))?;
    }
    let _ = stdin.flush();
    let mut replies = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    replies.push(value);
                }
                if replies
                    .iter()
                    .any(|message| message.get("id").and_then(|id| id.as_i64()) == Some(2))
                    || replies
                        .iter()
                        .any(|message| message.get("id").and_then(|id| id.as_i64()) == Some(3))
                {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if replies.is_empty() {
        Err(format!("{} did not answer.", server.name))
    } else {
        Ok(replies)
    }
}

/// Streamable-HTTP / JSON-RPC over HTTP MCP exchange (supports unreal-mcp, parallel-search, etc.).
fn mcp_http_exchange(server: &McpServerConfig, outbound: &[Value]) -> Result<Vec<Value>, String> {
    let url = server.url.trim().to_string();
    let name = server.name.clone();
    let headers = server.headers.clone();
    let payloads = outbound.to_vec();
    std::thread::spawn(move || -> Result<Vec<Value>, String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        rt.block_on(async move {
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|error| error.to_string())?;
            let mut replies = Vec::new();
            let mut session_id: Option<String> = None;
            for payload in &payloads {
                let mut req = client
                    .post(&url)
                    .header("Accept", "application/json, text/event-stream")
                    .header("Content-Type", "application/json")
                    .json(payload);
                for (k, v) in &headers {
                    if !k.trim().is_empty() {
                        req = req.header(k.trim(), v);
                    }
                }
                if let Some(sid) = session_id.as_deref() {
                    req = req.header("Mcp-Session-Id", sid);
                }
                let response = req
                    .send()
                    .await
                    .map_err(|error| format!("Could not reach {name} at {url}. {error}"))?;
                if let Some(sid) = response
                    .headers()
                    .get("mcp-session-id")
                    .and_then(|v| v.to_str().ok())
                {
                    session_id = Some(sid.to_string());
                }
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                if !status.is_success() {
                    if payload.get("id").is_none() {
                        // Notification endpoints sometimes return 202/204/405; ignore.
                        continue;
                    }
                    return Err(format!("{name} returned HTTP {status}."));
                }
                let trimmed = body.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                    replies.push(value);
                } else {
                    for line in trimmed.lines() {
                        if let Some(data) = line.strip_prefix("data:") {
                            if let Ok(value) = serde_json::from_str::<Value>(data.trim()) {
                                replies.push(value);
                            }
                        }
                    }
                }
            }
            if replies.is_empty() {
                Err(format!("{name} did not answer."))
            } else {
                Ok(replies)
            }
        })
    })
    .join()
    .map_err(|_| format!("{} thread panicked.", server.name))?
}

async fn weather(client: &reqwest::Client, place: &str) -> String {
    let place = match weather_query(place) {
        Ok(place) => place,
        Err(error) => return error,
    };
    let geo_url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?count=1&name={}",
        encode(&place)
    );
    let geo: Value = match client.get(geo_url).send().await {
        Ok(response) => response.json().await.unwrap_or(Value::Null),
        Err(error) => return format!("Weather lookup failed. {error}"),
    };
    let row = geo
        .get("results")
        .and_then(|item| item.as_array())
        .and_then(|rows| rows.first());
    let Some(row) = row else {
        return format!("No weather match for {place}.");
    };
    let lat = row.get("latitude").and_then(|item| item.as_f64()).unwrap_or(0.0);
    let lon = row.get("longitude").and_then(|item| item.as_f64()).unwrap_or(0.0);
    let name = row.get("name").and_then(|item| item.as_str()).unwrap_or(&place);
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?current=temperature_2m,weather_code&latitude={lat}&longitude={lon}"
    );
    let forecast: Value = match client.get(url).send().await {
        Ok(response) => response.json().await.unwrap_or(Value::Null),
        Err(error) => return format!("Weather lookup failed. {error}"),
    };
    let current = forecast.get("current");
    let temp = current
        .and_then(|item| item.get("temperature_2m"))
        .and_then(|item| item.as_f64())
        .unwrap_or(0.0);
    let code = current
        .and_then(|item| item.get("weather_code"))
        .and_then(|item| item.as_i64())
        .unwrap_or(-1);
    format_weather(name, temp, code)
}

fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn remember(app: &AppHandle, chat_id: &str, args: &Value) -> String {
    let fact = match fact_text(&args.to_string()) {
        Ok(fact) => fact,
        Err(error) => return error,
    };
    save_fact(app, &agent_of(app, chat_id), &fact)
}

fn forget(app: &AppHandle, chat_id: &str, args: &Value) -> String {
    let fact = match fact_text(&args.to_string()) {
        Ok(fact) => fact,
        Err(error) => return error,
    };
    let agent_id = agent_of(app, chat_id);
    let state = app.state::<AppState>();
    let Ok(store) = state.store.lock() else {
        return "The database is busy.".into();
    };
    let facts = store.list_memories(&agent_id).unwrap_or_default();
    let mut kept = facts.clone();
    let removed = forget_matching(&mut kept, &fact);
    for fact in &facts {
        if !kept.iter().any(|item| item.id == fact.id) {
            let _ = store.delete_memory(&fact.id);
        }
    }
    if removed == 0 {
        format!("No saved fact matched \"{fact}\".")
    } else {
        format!("Forgot {removed}.")
    }
}

fn agent_of(app: &AppHandle, chat_id: &str) -> String {
    let state = app.state::<AppState>();
    let Ok(store) = state.store.lock() else {
        return String::new();
    };
    store
        .get_chat(chat_id)
        .ok()
        .map(|chat| chat.settings.agent_id)
        .unwrap_or_default()
}

fn save_fact(app: &AppHandle, agent_id: &str, text: &str) -> String {
    let state = app.state::<AppState>();
    let Ok(store) = state.store.lock() else {
        return "The database is busy.".into();
    };
    let fact = central_llm_core::MemoryFact {
        id: central_llm_core::new_id(),
        agent_id: agent_id.to_string(),
        text: text.to_string(),
        created_at: central_llm_core::now_stamp(),
    };
    match store.save_memory(&fact) {
        Ok(()) => format!("Remembered: {text}"),
        Err(error) => error.to_string(),
    }
}

async fn search_knowledge(
    app: &AppHandle,
    settings: &AppSettings,
    chat_id: &str,
    query: &str,
) -> String {
    let (chunks, fts_ids) = {
        let state = app.state::<AppState>();
        let Ok(store) = state.store.lock() else {
            return "The database is busy.".into();
        };
        let Ok(chat) = store.get_chat(chat_id) else {
            return "No knowledge collection is attached.".into();
        };
        if chat.settings.kb_collection_id.is_empty() {
            return "No knowledge collection is attached.".into();
        }
        let fts_ids = store.fts_search_chunk_ids(&chat.settings.kb_collection_id, query, 16);
        match store.list_chunks(&chat.settings.kb_collection_id) {
            Ok(chunks) => (chunks, fts_ids),
            Err(_) => return "That collection could not be read.".into(),
        }
    };
    let query_vec = if chunks.iter().any(|chunk| !chunk.embedding.is_empty()) && !query.trim().is_empty() {
        let client = app.state::<AppState>().client.clone();
        crate::helpers::embed_texts(app, &client, settings, &[query.to_string()])
            .await
            .and_then(|mut vectors| vectors.pop())
    } else {
        None
    };
    let hits = rank_chunks_hybrid(query, query_vec.as_deref(), &fts_ids, &chunks, 4);
    if hits.is_empty() {
        "Nothing in the collection matched.".into()
    } else {
        central_llm_core::knowledge_block(&hits)
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        let clipped: String = text.chars().take(max_chars).collect();
        format!("{clipped}\n…")
    }
}

fn comfy_workflow_needs_image(workflow: &central_llm_core::StoredWorkflow) -> bool {
    matches!(
        workflow.sub_mode.to_ascii_lowercase().as_str(),
        "edit" | "cutout" | "upscale" | "pose" | "mesh" | "splat"
    ) || workflow.inputs.iter().any(|input| input.kind == "image")
}

fn normalize_comfy_tool_args(
    workflow: &central_llm_core::StoredWorkflow,
    args: &Value,
    latest_chat_image: Option<&str>,
) -> Value {
    let mut map = args.as_object().cloned().unwrap_or_default();
    if workflow.sub_mode.eq_ignore_ascii_case("generate") {
        map.remove("input_file");
        return Value::Object(map);
    }
    if comfy_workflow_needs_image(workflow) {
        let current = map
            .get("input_file")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .unwrap_or("");
        let current_exists = !current.is_empty() && Path::new(current).is_file();
        if !current_exists {
            let fallback_key_path = ["image", "image_path"].iter().find_map(|key| {
                map.get(*key)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|p| !p.is_empty() && Path::new(p).is_file())
                    .map(str::to_string)
            });
            if let Some(alt_path) = fallback_key_path {
                map.insert("input_file".into(), Value::String(alt_path));
            } else if let Some(attached) = latest_chat_image.map(str::trim).filter(|p| !p.is_empty()) {
                if Path::new(attached).exists() {
                    map.insert("input_file".into(), Value::String(attached.to_string()));
                }
            }
        }
    }
    Value::Object(map)
}

fn validate_comfy_image_requirement(
    workflow: &central_llm_core::StoredWorkflow,
    normalized_args: &Value,
    all_workflows: &[central_llm_core::StoredWorkflow],
) -> Result<(), String> {
    if !comfy_workflow_needs_image(workflow) {
        return Ok(());
    }
    let has_valid_input = normalized_args
        .get("input_file")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|p| !p.is_empty() && Path::new(p).is_file());
    if has_valid_input {
        return Ok(());
    }
    let gen_suggestion = all_workflows
        .iter()
        .enumerate()
        .find(|(_, wf)| {
            wf.kind.eq_ignore_ascii_case(&workflow.kind)
                && wf.sub_mode.eq_ignore_ascii_case("generate")
        })
        .or_else(|| {
            all_workflows
                .iter()
                .enumerate()
                .find(|(_, wf)| wf.sub_mode.eq_ignore_ascii_case("generate"))
        });
    let guidance = match gen_suggestion {
        Some((idx, gen_wf)) => {
            let one_based = idx + 1;
            format!(
                "To generate a new image from text alone, call [{one_based}] \"{}\" (`workflow=\"{one_based}\"`).",
                gen_wf.name
            )
        }
        None => "Pass a Text-to-Image (`generate`) workflow instead of an image-editing workflow."
            .to_string(),
    };
    Err(format!(
        "Workflow \"{}\" ({}/{}) requires an existing `input_file` image path, and no image is attached to this chat. Do not run it without a real input image. Pass a valid local `input_file`, or choose a generation workflow. {guidance}",
        workflow.name, workflow.kind, workflow.sub_mode
    ))
}

fn sanitize_path_component(segment: &str) -> String {
    segment
        .trim()
        .chars()
        .map(|ch| match ch {
            ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => ch,
        })
        .collect::<String>()
        .trim_matches('.')
        .trim()
        .to_string()
}

fn unique_dest_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("output");
    let ext = Path::new(filename).extension().and_then(|s| s.to_str());
    for n in 2..=9999 {
        let next_name = match ext {
            Some(ext) if !ext.is_empty() => format!("{stem}-{n}.{ext}"),
            _ => format!("{stem}-{n}"),
        };
        let next = dir.join(next_name);
        if !next.exists() {
            return next;
        }
    }
    candidate
}

fn mirror_comfy_outputs_to_workspace(
    workspace: &Path,
    subfolder: Option<&str>,
    outputs: &[central_llm_core::CreateOutput],
) -> Vec<(String, PathBuf)> {
    if !workspace.is_dir() || outputs.is_empty() {
        return Vec::new();
    }
    let mut dest_dir = workspace.join("Art_Assets");
    if let Some(sub) = subfolder {
        for raw_seg in sub.split(['/', '\\']) {
            let trimmed = raw_seg.trim();
            if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.ends_with(':') {
                continue;
            }
            let clean = sanitize_path_component(trimmed);
            if !clean.is_empty() {
                dest_dir.push(clean);
            }
        }
    }
    if std::fs::create_dir_all(&dest_dir).is_err() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for output in outputs {
        let src = Path::new(&output.path);
        if !src.is_file() {
            continue;
        }
        let base_name = src
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(output.filename.as_str());
        let clean_name = sanitize_path_component(base_name);
        if clean_name.is_empty() {
            continue;
        }
        let dest = unique_dest_path(&dest_dir, &clean_name);
        if std::fs::copy(src, &dest).is_ok() {
            let rel = dest
                .strip_prefix(workspace)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| clean_name);
            saved.push((rel, dest));
        }
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_wf(sub_mode: &str, with_image: bool) -> central_llm_core::StoredWorkflow {
        central_llm_core::StoredWorkflow {
            id: "wf".into(),
            name: "Test WF".into(),
            format: "api".into(),
            kind: "image".into(),
            sub_mode: sub_mode.into(),
            tags: Vec::new(),
            inputs: if with_image {
                vec![central_llm_core::WorkflowInput {
                    node_id: "1".into(),
                    name: "image".into(),
                    kind: "image".into(),
                    label: "Image".into(),
                    default_value: Value::Null,
                    min: None,
                    max: None,
                    options: Vec::new(),
                    advanced: false,
                    targets: Vec::new(),
                }]
            } else {
                Vec::new()
            },
            outputs: Vec::new(),
            missing_nodes: Vec::new(),
            missing_files: Vec::new(),
            graph_path: String::new(),
            created_at: String::new(),
            sort_order: 0,
        }
    }

    #[test]
    fn normalize_comfy_args_strips_input_for_generate_and_autofills_for_edit() {
        let temp_img = std::env::temp_dir().join(format!(
            "cllm-comfy-norm-{}.png",
            std::process::id()
        ));
        std::fs::write(&temp_img, b"png").unwrap();
        let img_str = temp_img.to_string_lossy().to_string();

        let t2i = test_wf("generate", false);
        let stripped = normalize_comfy_tool_args(
            &t2i,
            &json!({"workflow": "1", "prompt": "amber icon", "input_file": img_str}),
            Some(&img_str),
        );
        assert!(stripped.get("input_file").is_none());

        let edit = test_wf("edit", true);
        let autofilled = normalize_comfy_tool_args(
            &edit,
            &json!({"workflow": "2", "prompt": "make it glowing cyan", "input_file": "C:\\nonexistent\\missing.png"}),
            Some(&img_str),
        );
        assert_eq!(
            autofilled.get("input_file").and_then(|v| v.as_str()),
            Some(img_str.as_str())
        );

        let _ = std::fs::remove_file(&temp_img);
    }

    #[test]
    fn validate_comfy_image_requirement_blocks_edit_without_image_and_suggests_t2i() {
        let mut t2i = test_wf("generate", false);
        t2i.name = "Image-Qwen 2.1 Turbo (Text-to-Image)".into();
        let mut edit = test_wf("edit", true);
        edit.name = "Image-Qwen 2.1 Turbo (Image Edit)".into();
        let catalog = vec![t2i.clone(), edit.clone()];

        assert!(validate_comfy_image_requirement(&t2i, &json!({"workflow": "1", "prompt": "city"}), &catalog).is_ok());

        let err = validate_comfy_image_requirement(
            &edit,
            &json!({"workflow": "2", "prompt": "manga page 1"}),
            &catalog,
        )
        .unwrap_err();
        assert!(err.contains("requires an existing `input_file`"));
        assert!(err.contains("[1] \"Image-Qwen 2.1 Turbo (Text-to-Image)\""));

        let temp_img = std::env::temp_dir().join(format!("cllm-comfy-req-{}.png", std::process::id()));
        std::fs::write(&temp_img, b"png").unwrap();
        assert!(validate_comfy_image_requirement(
            &edit,
            &json!({"workflow": "2", "input_file": temp_img.to_string_lossy()}),
            &catalog,
        )
        .is_ok());
        let _ = std::fs::remove_file(&temp_img);
    }

    #[test]
    fn mirror_comfy_outputs_copies_into_workspace_sanitizes_subfolder_and_avoids_overwrite() {
        let root = std::env::temp_dir().join(format!("cllm-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ws = root.join("ws");
        let src_dir = root.join("src");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&src_dir).unwrap();

        let src_img = src_dir.join("Qwen_001.png");
        std::fs::write(&src_img, b"png-1").unwrap();
        let out = central_llm_core::CreateOutput {
            filename: "Qwen_001.png".into(),
            kind: "image".into(),
            path: src_img.to_string_lossy().into_owned(),
            subfolder: String::new(),
            folder_type: "output".into(),
            node_id: "1".into(),
            class_type: "SaveImage".into(),
            preview: false,
        };

        let first = mirror_comfy_outputs_to_workspace(&ws, Some("../rough_sketches"), &[out.clone()]);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].0, "Art_Assets/rough_sketches/Qwen_001.png");
        assert!(first[0].1.starts_with(ws.join("Art_Assets").join("rough_sketches")));

        std::fs::write(&src_img, b"png-2").unwrap();
        let second = mirror_comfy_outputs_to_workspace(&ws, Some("rough_sketches"), &[out]);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].0, "Art_Assets/rough_sketches/Qwen_001-2.png");
        assert_eq!(std::fs::read(&first[0].1).unwrap(), b"png-1");
        assert_eq!(std::fs::read(&second[0].1).unwrap(), b"png-2");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn code_mode_includes_subagents_memory_and_comfy_while_plan_mode_stays_read_only() {
        let settings = AppSettings::fresh("models", "out");
        let mut chat = ChatSettings::default();
        chat.code = true;
        chat.kb_collection_id = "kb-1".into();
        let names: Vec<_> = collect_tools(&chat, &settings)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(names.iter().any(|name| name == "code_read"));
        assert!(names.iter().any(|name| name == "code_edit"));
        assert!(names.iter().any(|name| name == "spawn_subagent"));
        assert!(names.iter().any(|name| name == "remember"));
        assert!(names.iter().any(|name| name == "search_knowledge"));
        assert!(names.iter().any(|name| name == "list_comfy_workflows"));
        assert!(names.iter().any(|name| name == "run_comfy_workflow"));
        assert!(names.iter().any(|name| name == "search_local_assets"));
        assert!(names.iter().any(|name| name == "blender_process_mesh"));
        assert!(names.iter().any(|name| name == "ue5_check_build_and_logs"));

        chat.plan = true;
        let plan_names: Vec<_> = collect_tools(&chat, &settings)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(plan_names.iter().any(|name| name == "code_read"));
        assert!(plan_names.iter().any(|name| name == "list_comfy_workflows"));
        assert!(plan_names.iter().any(|name| name == "spawn_subagent"));
        assert!(plan_names.iter().any(|name| name == "search_local_assets"));
        assert!(!plan_names.iter().any(|name| name == "code_edit"));
        assert!(!plan_names.iter().any(|name| name == "blender_process_mesh"));
        assert!(!plan_names.iter().any(|name| name == "shell"));
        assert!(!plan_names.iter().any(|name| name == "run_comfy_workflow"));
        assert!(!plan_names.iter().any(|name| name == "update_settings"));
    }

    #[test]
    fn orchestrator_mode_exposes_hybrid_desktop_and_file_tools_and_only_prompts_on_destructive_ops() {
        let settings = AppSettings::fresh("models", "out");
        let mut chat = ChatSettings::default();
        chat.orchestrator = true;
        chat.workspace = r"C:\Users\borna\Desktop\Manga".into();
        let names: Vec<_> = collect_tools(&chat, &settings)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        for expected in [
            "shell",
            "file_write",
            "file_download",
            "desktop_screenshot",
            "desktop_click",
            "desktop_type",
            "desktop_key",
            "desktop_scroll",
            "desktop_windows",
            "desktop_open",
            "desktop_wait",
            "run_comfy_workflow",
            "spawn_subagent",
            "code_edit",
        ] {
            assert!(names.iter().any(|n| n == expected), "missing {expected}");
        }

        // Auto-approved in Orchestrator Mode
        assert!(approval_reason_for_call(&settings, &chat, "shell", r#"{"command":"python build.py"}"#).is_none());
        assert!(approval_reason_for_call(&settings, &chat, "desktop_click", r#"{"element_id":"e3"}"#).is_none());
        assert!(approval_reason_for_call(&settings, &chat, "file_write", r#"{"path":"plan.md","content":"ok"}"#).is_none());
        assert!(approval_reason_for_call(&settings, &chat, "file_download", r#"{"url":"https://example.com/a.bin","destination":"a.bin"}"#).is_none());

        // Destructive OS commands STILL prompt in Orchestrator Mode
        assert!(approval_reason_for_call(&settings, &chat, "shell", r#"{"command":"rm -rf C:\\Users\\borna"}"#).is_some());
        assert!(approval_reason_for_call(&settings, &chat, "shell", r#"{"command":"format C:"}"#).is_some());
        assert!(approval_reason_for_call(&settings, &chat, "file_write", r#"{"path":"C:\\Windows\\System32\\x.txt","content":"no"}"#).is_some());

        // Outside Orchestrator Mode, shell and desktop_click ask while desktop_screenshot is read-only
        chat.orchestrator = false;
        assert!(approval_reason_for_call(&settings, &chat, "shell", r#"{"command":"python build.py"}"#).is_some());
        assert!(approval_reason_for_call(&settings, &chat, "desktop_click", r#"{"element_id":"e3"}"#).is_some());
        assert!(approval_reason_for_call(&settings, &chat, "desktop_screenshot", r#"{}"#).is_none());
    }
}
