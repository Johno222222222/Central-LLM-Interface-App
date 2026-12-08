//! One helper at a time. A second local GGUF is not loaded while one is already running.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use central_llm_core::{
    active_rules_block, agents_index_block, default_origin, discover_skills,
    helper_is_cloud_parallel, helper_tools, knowledge_block, memory_block, now_stamp, parse_spawn,
    project_prompt_block, rank_chunks_hybrid, route_helper_with_swap, skills_index_block,
    AgentProfile, AppSettings, CompletionRequest, HelperRoute, OutgoingMessage, ProviderId,
    ToolCall, ToolStep,
};
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::commands::{stream_until_loaded, wait_approval};
use crate::keychain::KeychainStore;
use crate::tool_runtime::{approval_reason_for_call, run_tool_full};
use crate::AppState;
use central_llm_core::SecretStore;

pub struct HelperOutput {
    pub title: String,
    pub text: String,
    pub children: Vec<ToolStep>,
    pub steps_used: usize,
}

pub fn is_cloud_parallel_spawn(
    app: &AppHandle,
    parent: &CompletionRequest,
    arguments: &str,
) -> bool {
    let Ok(request) = parse_spawn(arguments) else {
        return false;
    };
    let agent = find_agent(app, &request.agent);
    let requested_model = if request.model.is_empty() {
        agent.as_ref().map(|item| item.model_id.as_str()).unwrap_or("")
    } else {
        request.model.as_str()
    };
    let requested_provider = if request.provider.is_empty() {
        agent.as_ref().map(|item| item.provider.as_str()).unwrap_or("")
    } else {
        request.provider.as_str()
    };
    helper_is_cloud_parallel(
        parent.provider.slug(),
        &parent.model,
        requested_provider,
        requested_model,
    )
}

pub async fn run_helper(
    app: &AppHandle,
    client: &reqwest::Client,
    parent: &CompletionRequest,
    parent_key: &str,
    flag: &AtomicBool,
    settings: &AppSettings,
    chat_id: &str,
    arguments: &str,
    budget: usize,
    mut publish: impl FnMut(&[ToolStep]),
) -> HelperOutput {
    let request = match parse_spawn(arguments) {
        Ok(request) => request,
        Err(reason) => return empty("Helper", reason, 1),
    };
    if budget == 0 || flag.load(Ordering::Relaxed) {
        return empty("Helper", "Stopped before this helper started.".into(), 0);
    }
    let agent = find_agent(app, &request.agent);
    let (provider, model, note, key) = resolve_route(parent, parent_key, settings, &request, agent.as_ref());
    let title = agent
        .as_ref()
        .map(|item| item.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Helper".into());
    let allow = if request.tools.is_empty() {
        agent.as_ref().map(|item| item.tools.clone()).unwrap_or_default()
    } else {
        request.tools.clone()
    };
    let mut system = agent
        .as_ref()
        .map(|item| item.prompt.clone())
        .unwrap_or_else(|| "You are a helper. Answer the brief. Do not spawn helpers.".into());
    if !note.is_empty() {
        system.push('\n');
        system.push_str(&note);
    }
    let swapped_local = provider == ProviderId::Local && !model.eq_ignore_ascii_case(&parent.model);
    let mut helper_request = CompletionRequest {
        provider,
        model: model.clone(),
        messages: vec![
            OutgoingMessage::text("system", system),
            OutgoingMessage::text("user", request.brief.clone()),
        ],
        settings: parent.settings.clone(),
        origin: origin_for(settings, provider),
        tools: helper_tools(&parent.tools, &allow),
    };
    let mut children = Vec::new();
    let mut used = 1usize;
    let mut text = String::new();
    let halt = AtomicBool::new(false);
    if swapped_local {
        children.push(ToolStep {
            id: format!("vram-swap-in-{}", now_stamp()),
            name: "model_swap".into(),
            arguments: format!("Swap VRAM -> {model}"),
            result: None,
            status: "running".into(),
            started_at: Some(now_stamp()),
            finished_at: None,
            preview: None,
            children: Vec::new(),
        });
        publish(&children);
        if let Err(reason) = swap_local_model_and_wait(app, client, settings, &model, flag).await {
            if let Some(last) = children.last_mut() {
                last.status = "error".into();
                last.result = Some(reason.clone());
                last.finished_at = Some(now_stamp());
            }
            publish(&children);
            if parent.provider == ProviderId::Local && !parent.model.trim().is_empty() {
                let _ = swap_local_model_and_wait(app, client, settings, &parent.model, flag).await;
            }
            return HelperOutput {
                title,
                text: format!("Could not swap local specialist model {model}: {reason}"),
                children,
                steps_used: 1,
            };
        }
        if let Some(last) = children.last_mut() {
            last.status = "done".into();
            last.result = Some(format!("Loaded specialist {model}"));
            last.finished_at = Some(now_stamp());
        }
        publish(&children);
    }
    for _ in 0..budget {
        if flag.load(Ordering::Relaxed) {
            text.push_str("\nStopped.");
            break;
        }
        let outcome = match stream_until_loaded(client, &helper_request, &key, flag, &halt, |_| {}).await {
            Ok(outcome) => outcome,
            Err(error) => {
                text = error.to_string();
                break;
            }
        };
        text = if outcome.text.trim().is_empty() {
            outcome
                .error
                .unwrap_or_else(|| "The helper returned an empty reply.".into())
        } else {
            outcome.text
        };
        if outcome.cancelled || flag.load(Ordering::Relaxed) {
            break;
        }
        let (calls, cleaned) = crate::commands::calls_from_outcome(&outcome.tool_calls, &text);
        text = cleaned;
        if calls.is_empty() {
            break;
        }
        let mut assistant = OutgoingMessage::text("assistant", text.clone());
        assistant.tool_calls = calls.clone();
        helper_request.messages.push(assistant);
        for call in calls {
            if used >= budget {
                text = central_llm_core::STEP_LIMIT_REACHED.into();
                break;
            }
            if call.name == "spawn_subagent" {
                let message = "Helpers cannot spawn other helpers.";
                children.push(done_child(&call, message));
                publish(&children);
                push_tool(&mut helper_request, &call, message);
                used += 1;
                continue;
            }
            let mut child = ToolStep {
                id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                result: None,
                status: "running".into(),
                started_at: Some(now_stamp()),
                finished_at: None,
                preview: None,
                children: Vec::new(),
            };
            if let Some(reason) = approval_reason_for_call(settings, &parent.settings, &call.name, &call.arguments) {
                if parent.settings.orchestrator {
                    child.arguments = format!("⚠ {reason}\n{}", child.arguments);
                }
                child.status = "approval".into();
                children.push(child.clone());
                publish(&children);
                let approved = matches!(
                    wait_approval(app, &call.id).await,
                    central_llm_core::ApprovalReply::Allow | central_llm_core::ApprovalReply::AllowAll
                );
                children.pop();
                if !approved {
                    child.status = "denied".into();
                    child.result = Some("You denied this.".into());
                    child.finished_at = Some(now_stamp());
                    children.push(child);
                    publish(&children);
                    push_tool(&mut helper_request, &call, "The user denied this action.");
                    used += 1;
                    continue;
                }
            }
            if call.name == "remember" && !settings.memory_auto && !parent.settings.orchestrator {
                child.status = "approval".into();
                children.push(child.clone());
                publish(&children);
                let approved = matches!(
                    wait_approval(app, &call.id).await,
                    central_llm_core::ApprovalReply::Allow | central_llm_core::ApprovalReply::AllowAll
                );
                children.pop();
                if !approved {
                    child.status = "denied".into();
                    child.result = Some("You skipped this fact.".into());
                    child.finished_at = Some(now_stamp());
                    children.push(child);
                    publish(&children);
                    push_tool(&mut helper_request, &call, "The user did not keep that fact.");
                    used += 1;
                    continue;
                }
            }
            used += 1;
            let outcome = run_tool_full(
                app,
                &call.name,
                &call.arguments,
                settings,
                chat_id,
                flag,
                parent.settings.orchestrator,
            )
            .await;
            child.status = "done".into();
            child.result = Some(outcome.text.clone());
            child.preview = outcome.preview;
            child.finished_at = Some(now_stamp());
            children.push(child);
            publish(&children);
            push_tool(&mut helper_request, &call, &outcome.text);
        }
    }
    if text.trim().is_empty() {
        text = "The helper finished without an answer.".into();
    }
    if swapped_local && parent.provider == ProviderId::Local && !parent.model.trim().is_empty() {
        let _ = swap_local_model_and_wait(app, client, settings, &parent.model, flag).await;
    }
    HelperOutput {
        title,
        text,
        children,
        steps_used: used.min(budget.max(1)),
    }
}

async fn swap_local_model_and_wait(
    app: &AppHandle,
    client: &reqwest::Client,
    settings: &AppSettings,
    model_id: &str,
    flag: &AtomicBool,
) -> Result<(), String> {
    let overrides = {
        let state = app.state::<AppState>();
        let store = state
            .store
            .lock()
            .map_err(|_| "The database is busy.".to_string())?;
        store.model_context_overrides().unwrap_or_default()
    };
    {
        let state = app.state::<AppState>();
        let mut process = state
            .llama
            .lock()
            .map_err(|_| "The local model runtime lock is busy.".to_string())?;
        crate::runtime::sync_runtime(app, &mut process, settings, &overrides, Some(model_id))?;
    }
    let origin = origin_for(settings, ProviderId::Local);
    let deadline = std::time::Instant::now() + Duration::from_secs(90);
    while std::time::Instant::now() < deadline {
        if flag.load(Ordering::Relaxed) {
            return Err("Cancelled during model swap.".into());
        }
        if crate::runtime::health_ready(client, &origin).await {
            return Ok(());
        }
        {
            let state = app.state::<AppState>();
            let exited = state
                .llama
                .lock()
                .map(|mut process| process.bundled_exited())
                .unwrap_or(false);
            if exited {
                return Err(format!("llama-server exited while loading {model_id}."));
            }
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
    Err(format!("Timed out waiting for {model_id} to become ready."))
}

fn empty(title: &str, text: String, steps_used: usize) -> HelperOutput {
    HelperOutput {
        title: title.into(),
        text,
        children: Vec::new(),
        steps_used,
    }
}

fn done_child(call: &ToolCall, result: &str) -> ToolStep {
    ToolStep {
        id: call.id.clone(),
        name: call.name.clone(),
        arguments: call.arguments.clone(),
        result: Some(result.into()),
        status: "done".into(),
        started_at: Some(now_stamp()),
        finished_at: Some(now_stamp()),
        preview: None,
        children: Vec::new(),
    }
}

fn push_tool(request: &mut CompletionRequest, call: &ToolCall, result: &str) {
    let mut message = OutgoingMessage::text("tool", result);
    message.tool_call_id = Some(call.id.clone());
    message.tool_name = Some(call.name.clone());
    request.messages.push(message);
}

fn find_agent(app: &AppHandle, name_or_id: &str) -> Option<AgentProfile> {
    let needle = name_or_id.trim();
    if needle.is_empty() {
        return None;
    }
    let state = app.state::<AppState>();
    let store = state.store.lock().ok()?;
    store.list_agents().ok()?.into_iter().find(|agent| {
        agent.id == needle || agent.name.eq_ignore_ascii_case(needle)
    })
}

fn resolve_route(
    parent: &CompletionRequest,
    parent_key: &str,
    settings: &AppSettings,
    request: &central_llm_core::SpawnRequest,
    agent: Option<&AgentProfile>,
) -> (ProviderId, String, String, String) {
    let requested_model = if request.model.is_empty() {
        agent.map(|item| item.model_id.clone()).unwrap_or_default()
    } else {
        request.model.clone()
    };
    let requested_provider = if request.provider.is_empty() {
        agent.map(|item| item.provider.clone()).unwrap_or_default()
    } else {
        request.provider.clone()
    };
    match route_helper_with_swap(
        parent.provider.slug(),
        &parent.model,
        &requested_provider,
        &requested_model,
        settings.local_subagent_vram_swap,
    ) {
        HelperRoute::Reuse { note } => (parent.provider, parent.model.clone(), note, parent_key.to_string()),
        HelperRoute::Switch { provider, model } => {
            let provider_id = ProviderId::from_slug(&provider).unwrap_or(parent.provider);
            if provider_id == ProviderId::Local && !settings.local_subagent_vram_swap {
                return (
                    parent.provider,
                    parent.model.clone(),
                    format!("Kept {} loaded so a second local model is not started.", parent.model),
                    parent_key.to_string(),
                );
            }
            if provider_id == ProviderId::Local && !central_llm_core::is_chat_gguf(None, &model, false) {
                return (
                    parent.provider,
                    parent.model.clone(),
                    format!("{model} is not a chat GGUF, so the loaded model was used."),
                    parent_key.to_string(),
                );
            }
            let key = if provider_id.needs_key() {
                KeychainStore.get_key(provider_id.slug()).ok().flatten().unwrap_or_default()
            } else {
                String::new()
            };
            if provider_id.needs_key() && key.is_empty() {
                return (
                    parent.provider,
                    parent.model.clone(),
                    format!("No key is saved for {provider}, so the loaded model was used."),
                    parent_key.to_string(),
                );
            }
            (provider_id, model, String::new(), key)
        }
    }
}

pub fn origin_for(settings: &AppSettings, provider: ProviderId) -> String {
    match provider {
        ProviderId::Local => {
            let custom = settings.llama_server_url.trim();
            if custom.is_empty() {
                default_origin(provider).to_string()
            } else {
                custom.trim_end_matches('/').to_string()
            }
        }
        ProviderId::Ollama => settings.ollama_url.trim_end_matches('/').to_string(),
        _ => default_origin(provider).to_string(),
    }
}

pub fn skill_roots_for(app: &AppHandle, workspace: &str) -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    let ws = workspace.trim();
    if !ws.is_empty() {
        roots.push(("Workspace".into(), PathBuf::from(ws).join(".cllm").join("skills")));
    }
    let state = app.state::<AppState>();
    roots.push(("App".into(), state.data_dir.join("skills")));
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        roots.push((
            "Antigravity".into(),
            PathBuf::from(home).join(".gemini").join("config").join("skills"),
        ));
    }
    roots
}

pub async fn studio_notes(
    app: &AppHandle,
    client: &reqwest::Client,
    settings: &AppSettings,
    request: &CompletionRequest,
    chat_id: &str,
) -> Vec<String> {
    let (mut notes, kb_chunks, fts_ids, query) = {
        let state = app.state::<AppState>();
        let Ok(store) = state.store.lock() else {
            return Vec::new();
        };
        let mut notes = Vec::new();
        let project = if !chat_id.trim().is_empty() {
            store
                .get_chat(chat_id)
                .ok()
                .and_then(|chat| store.get_project(&chat.project_id).ok().flatten())
        } else {
            None
        };
        if let Some(proj) = project.as_ref() {
            let block = project_prompt_block(proj);
            if !block.is_empty() {
                notes.push(block);
            }
        }
        let query = request
            .messages
            .iter()
            .rev()
            .find(|message| message.role == "user")
            .map(|message| message.content.clone())
            .unwrap_or_default();
        // Inject Global + Project + File-Glob + Workspace (.cllm/rules.md / AGENTS.md) Rules
        let rules = store.list_rules().unwrap_or_default();
        let mut candidate_paths: Vec<String> = Vec::new();
        for tok in query.split_whitespace() {
            let clean = tok.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '/' | '\\' | '_' | '-'));
            if clean.contains('.') && clean.len() >= 3 {
                candidate_paths.push(clean.to_string());
            }
        }
        let ws = request.settings.workspace.trim();
        if !ws.is_empty() {
            if let Ok(entries) = crate::code_workspace::list_dir(std::path::Path::new(ws), "") {
                for entry in entries.into_iter().take(40) {
                    candidate_paths.push(entry.path);
                }
            }
        }
        let rules_block = active_rules_block(
            &rules,
            project.as_ref().map(|p| p.id.as_str()).unwrap_or(""),
            ws,
            &candidate_paths,
        );
        if !rules_block.is_empty() {
            notes.push(rules_block);
        }
        // Inject compact on-demand SKILL.md index
        let skills = discover_skills(&skill_roots_for(app, ws));
        let skill_block = skills_index_block(&skills);
        if !skill_block.is_empty() {
            notes.push(skill_block);
        }
        // Inject saved Specialist Agents roster whenever sub-agent delegation is available
        if request.tools.iter().any(|t| t.name == "spawn_subagent") {
            let agents = store.list_agents().unwrap_or_default();
            let display_names = store.model_display_names().unwrap_or_default();
            let roster = agents_index_block(&agents, &display_names);
            if !roster.is_empty() {
                notes.push(roster);
            }
        }
        if let Ok(Some(agent)) = store.get_agent(&request.settings.agent_id) {
            if !agent.prompt.trim().is_empty() {
                notes.push(agent.prompt);
            }
        }
        if let Ok(personas) = store.list_personas() {
            if let Some(persona) = personas.into_iter().find(|item| item.id == request.settings.persona_id) {
                if !persona.prompt.trim().is_empty() {
                    notes.push(format!("Persona {}:\n{}", persona.name, persona.prompt));
                }
            }
        }
        let mut facts = store.list_memories("").unwrap_or_default();
        if !request.settings.agent_id.is_empty() {
            facts.extend(store.list_memories(&request.settings.agent_id).unwrap_or_default());
        }
        let memory = memory_block(&facts);
        if !memory.is_empty() {
            notes.push(memory);
        }
        let kb_id = if !request.settings.kb_collection_id.trim().is_empty() {
            request.settings.kb_collection_id.trim().to_string()
        } else {
            project
                .as_ref()
                .map(|p| p.kb_collection_id.trim().to_string())
                .unwrap_or_default()
        };
        let (kb_chunks, fts_ids) = if !kb_id.is_empty() {
            let chunks = store.list_chunks(&kb_id).unwrap_or_default();
            let fts = store.fts_search_chunk_ids(&kb_id, &query, 16);
            (chunks, fts)
        } else {
            (Vec::new(), Vec::new())
        };
        (notes, kb_chunks, fts_ids, query)
    };
    if !kb_chunks.is_empty() && !query.trim().is_empty() {
        let query_vec = if kb_chunks.iter().any(|chunk| !chunk.embedding.is_empty()) {
            embed_texts(app, client, settings, std::slice::from_ref(&query))
                .await
                .and_then(|mut vectors| vectors.pop())
        } else {
            None
        };
        let hits = rank_chunks_hybrid(&query, query_vec.as_deref(), &fts_ids, &kb_chunks, 4);
        let block = knowledge_block(&hits);
        if !block.is_empty() {
            notes.push(block);
        }
    }
    notes
}

pub async fn embed_texts(
    app: &AppHandle,
    client: &reqwest::Client,
    settings: &AppSettings,
    texts: &[String],
) -> Option<Vec<Vec<f32>>> {
    if texts.is_empty() {
        return None;
    }
    if settings.ollama_enabled {
        let ollama = settings.ollama_url.trim_end_matches('/');
        if let Some(vectors) = post_embed(
            client,
            &format!("{ollama}/api/embed"),
            serde_json::json!({ "model": "nomic-embed-text", "input": texts }),
            Duration::from_secs(3),
        )
        .await
        {
            return Some(vectors);
        }
    }
    if !settings.llama_server_url.trim().is_empty() {
        let origin = origin_for(settings, ProviderId::Local);
        if let Some(vectors) = post_embed(
            client,
            &format!("{origin}/v1/embeddings"),
            serde_json::json!({ "model": "nomic-embed-text", "input": texts }),
            Duration::from_secs(6),
        )
        .await
        {
            return Some(vectors);
        }
    }
    if let Some(gguf) = crate::runtime::find_embedding_gguf(settings) {
        if let Some(vectors) =
            crate::runtime::embed_with_local_gguf(app, client, &gguf, texts).await
        {
            return Some(vectors);
        }
    }
    None
}

async fn post_embed(
    client: &reqwest::Client,
    url: &str,
    body: Value,
    timeout: Duration,
) -> Option<Vec<Vec<f32>>> {
    let response = client.post(url).json(&body).timeout(timeout).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    parse_embeddings(&response.json().await.ok()?)
}

fn parse_embeddings(value: &Value) -> Option<Vec<Vec<f32>>> {
    if let Some(rows) = value.get("embeddings").and_then(|item| item.as_array()) {
        return Some(rows.iter().filter_map(vector_of).collect());
    }
    value.get("data").and_then(|item| item.as_array()).map(|rows| {
        rows.iter()
            .filter_map(|row| row.get("embedding").and_then(vector_of))
            .collect()
    })
}

fn vector_of(value: &Value) -> Option<Vec<f32>> {
    value.as_array().map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_f64().map(|number| number as f32))
            .collect()
    })
}
