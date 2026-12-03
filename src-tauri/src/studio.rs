//! Personas, agents, memory, knowledge collections, and the Locally Uncensored move.

use std::fs;
use std::path::{Path, PathBuf};

use central_llm_core::{
    apply_move, apply_project_defaults, chunk_document, delete_folders, discover_skills,
    extract_text, file_name, inventory, is_indexable_name, leftovers, parse_mcp_config_json,
    plan_move, plugin_rows, without_sources, AgentProfile, AppSettings, ChatSearchHit,
    DiscoveredMcpServer, FolderSize, KbChunk, KbCollection, McpServerConfig, MemoryFact, Persona,
    PlannedFile, PluginRow, Project, RuleEntry, SkillSummary,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::helpers::embed_texts;
use crate::AppState;

fn with_store<T>(
    app: &AppHandle,
    body: impl FnOnce(&central_llm_core::Store) -> Result<T, String>,
) -> Result<T, String> {
    let state = app.state::<AppState>();
    let guard = state.store.lock().map_err(|_| "The database is busy.".to_string())?;
    body(&guard)
}

#[tauri::command]
pub fn list_plugins(app: AppHandle) -> Result<Vec<PluginRow>, String> {
    let settings = with_store(&app, |store| store.get_settings().map_err(|error| error.to_string()))?;
    Ok(plugin_rows(
        settings.calculator_enabled,
        settings.weather_enabled,
        &settings.mcp_servers,
    ))
}

#[tauri::command]
pub fn discover_local_mcp_servers(app: AppHandle) -> Result<Vec<DiscoveredMcpServer>, String> {
    let settings = with_store(&app, |store| {
        store.get_settings().map_err(|error| error.to_string())
    })?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home = PathBuf::from(home);
        candidates.push(home.join(".gemini").join("config").join("mcp_config.json"));
        candidates.push(home.join(".cursor").join("mcp.json"));
        candidates.push(home.join(".claude.json"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let appdata = PathBuf::from(appdata);
        candidates.push(appdata.join("Claude").join("claude_desktop_config.json"));
    }
    let mut found: Vec<DiscoveredMcpServer> = Vec::new();
    for path in candidates {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let source = path.display().to_string();
        for mut server in parse_mcp_config_json(&raw, &source) {
            if found
                .iter()
                .any(|item| item.name.eq_ignore_ascii_case(&server.name))
            {
                continue;
            }
            server.already_imported = settings
                .mcp_servers
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(&server.name));
            found.push(server);
        }
    }
    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(found)
}

#[tauri::command]
pub fn import_local_mcp_servers(
    app: AppHandle,
    servers: Vec<McpServerConfig>,
) -> Result<AppSettings, String> {
    let mut settings = with_store(&app, |store| {
        store.get_settings().map_err(|error| error.to_string())
    })?;
    for mut incoming in servers {
        incoming.name = incoming.name.trim().to_string();
        if incoming.name.is_empty()
            || (incoming.command.trim().is_empty() && incoming.url.trim().is_empty())
        {
            continue;
        }
        if incoming.id.trim().is_empty() {
            incoming.id = central_llm_core::new_id();
        }
        if incoming.approval.trim().is_empty() {
            incoming.approval = "writes".into();
        }
        if let Some(existing) = settings
            .mcp_servers
            .iter_mut()
            .find(|item| item.name.eq_ignore_ascii_case(&incoming.name))
        {
            existing.command = incoming.command;
            existing.args = incoming.args;
            existing.url = incoming.url;
            if !incoming.headers.is_empty() {
                existing.headers = incoming.headers;
            }
            if !incoming.env.is_empty() {
                existing.env = incoming.env;
            }
            existing.approval = incoming.approval;
            existing.enabled = incoming.enabled;
        } else {
            settings.mcp_servers.push(incoming);
        }
    }
    with_store(&app, |store| {
        store
            .save_settings(&settings)
            .map_err(|error| error.to_string())
    })?;
    Ok(settings)
}

#[tauri::command]
pub fn list_projects(app: AppHandle) -> Result<Vec<Project>, String> {
    with_store(&app, |store| {
        store.list_projects().map_err(|error| error.to_string())
    })
}

#[tauri::command]
pub fn save_project(app: AppHandle, project: Project) -> Result<Project, String> {
    let mut project = project;
    if project.id.trim().is_empty() {
        project.id = central_llm_core::new_id();
    }
    project.name = project.name.trim().to_string();
    if project.name.is_empty() {
        return Err("Give the project a name.".into());
    }
    project.comfy_subfolder = central_llm_core::sanitize_subfolder(&project.comfy_subfolder);
    with_store(&app, |store| {
        store
            .save_project(&project)
            .map_err(|error| error.to_string())
    })?;
    with_store(&app, |store| {
        store
            .get_project(&project.id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "Project could not be reloaded.".to_string())
    })
}

#[tauri::command]
pub fn delete_project(app: AppHandle, id: String) -> Result<(), String> {
    with_store(&app, |store| {
        store.delete_project(&id).map_err(|error| error.to_string())
    })
}

#[tauri::command]
pub fn set_chat_project(app: AppHandle, chat_id: String, project_id: String) -> Result<central_llm_core::Chat, String> {
    with_store(&app, |store| {
        store
            .set_chat_project(&chat_id, &project_id)
            .map_err(|error| error.to_string())?;
        if let Ok(Some(project)) = store.get_project(&project_id) {
            if let Ok(mut chat) = store.get_chat(&chat_id) {
                apply_project_defaults(&mut chat.settings, &project);
                let _ = store.update_chat_settings(&chat_id, &chat.settings);
            }
        }
        store.get_chat(&chat_id).map_err(|error| error.to_string())
    })
}

#[tauri::command]
pub fn list_personas(app: AppHandle) -> Result<Vec<Persona>, String> {
    with_store(&app, |store| store.list_personas().map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn save_persona(app: AppHandle, persona: Persona) -> Result<Persona, String> {
    let mut persona = persona;
    if persona.id.trim().is_empty() {
        persona.id = central_llm_core::new_id();
    }
    persona.name = persona.name.trim().to_string();
    if persona.name.is_empty() {
        return Err("Give the persona a name.".into());
    }
    with_store(&app, |store| store.save_persona(&persona).map_err(|error| error.to_string()))?;
    Ok(persona)
}

#[tauri::command]
pub fn delete_persona(app: AppHandle, id: String) -> Result<(), String> {
    with_store(&app, |store| store.delete_persona(&id).map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn list_agents(app: AppHandle) -> Result<Vec<AgentProfile>, String> {
    with_store(&app, |store| store.list_agents().map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn save_agent(app: AppHandle, agent: AgentProfile) -> Result<AgentProfile, String> {
    let mut agent = agent;
    if agent.id.trim().is_empty() {
        agent.id = central_llm_core::new_id();
    }
    agent.name = agent.name.trim().to_string();
    if agent.name.is_empty() {
        return Err("Give the agent a name.".into());
    }
    with_store(&app, |store| store.save_agent(&agent).map_err(|error| error.to_string()))?;
    let _ = app.emit("app-settings-changed", ());
    Ok(agent)
}

#[tauri::command]
pub fn delete_agent(app: AppHandle, id: String) -> Result<(), String> {
    with_store(&app, |store| {
        store.delete_agent(&id).map_err(|error| error.to_string())?;
        if let Ok(chats) = store.list_chats() {
            for summary in chats {
                if let Ok(mut chat) = store.get_chat(&summary.id) {
                    if chat.settings.agent_id == id {
                        chat.settings.agent_id.clear();
                        let _ = store.update_chat_settings(&chat.id, &chat.settings);
                    }
                }
            }
        }
        Ok(())
    })?;
    let _ = app.emit("app-settings-changed", ());
    Ok(())
}

#[tauri::command]
pub fn list_memories(app: AppHandle, agent_id: String) -> Result<Vec<MemoryFact>, String> {
    with_store(&app, |store| store.list_memories(&agent_id).map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn save_memory(app: AppHandle, fact: MemoryFact) -> Result<MemoryFact, String> {
    let mut fact = fact;
    if fact.id.trim().is_empty() {
        fact.id = central_llm_core::new_id();
    }
    fact.text = fact.text.trim().to_string();
    if fact.text.is_empty() {
        return Err("Write the fact first.".into());
    }
    if fact.created_at.is_empty() {
        fact.created_at = central_llm_core::now_stamp();
    }
    with_store(&app, |store| store.save_memory(&fact).map_err(|error| error.to_string()))?;
    Ok(fact)
}

#[tauri::command]
pub fn delete_memory(app: AppHandle, id: String) -> Result<(), String> {
    with_store(&app, |store| store.delete_memory(&id).map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn search_chats(app: AppHandle, query: String) -> Result<Vec<ChatSearchHit>, String> {
    with_store(&app, |store| store.search_messages(&query).map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn list_collections(app: AppHandle) -> Result<Vec<KbCollection>, String> {
    with_store(&app, |store| store.list_collections().map_err(|error| error.to_string()))
}

#[tauri::command]
pub fn save_collection(app: AppHandle, collection: KbCollection) -> Result<KbCollection, String> {
    let mut collection = collection;
    if collection.id.trim().is_empty() {
        collection.id = central_llm_core::new_id();
    }
    collection.name = collection.name.trim().to_string();
    if collection.name.is_empty() {
        return Err("Give the collection a name.".into());
    }
    with_store(&app, |store| {
        store.save_collection(&collection).map_err(|error| error.to_string())
    })?;
    Ok(collection)
}

#[tauri::command]
pub fn delete_collection(app: AppHandle, id: String) -> Result<(), String> {
    with_store(&app, |store| store.delete_collection(&id).map_err(|error| error.to_string()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LuPreview {
    pub files: Vec<PlannedFile>,
    pub folders: Vec<FolderSize>,
}

#[tauri::command]
pub fn preview_lu_move(app: AppHandle) -> Result<LuPreview, String> {
    let settings = with_store(&app, |store| store.get_settings().map_err(|error| error.to_string()))?;
    Ok(preview_for(&settings.models_dir))
}

#[tauri::command]
pub fn move_lu_models(app: AppHandle) -> Result<LuPreview, String> {
    let mut settings = with_store(&app, |store| store.get_settings().map_err(|error| error.to_string()))?;
    let roots = lu_roots();
    let mut files = Vec::new();
    for root in &roots {
        files.extend(inventory(root));
    }
    let plan = plan_move(&files, Path::new(&settings.models_dir));
    apply_move(&plan)?;
    let moved: Vec<String> = plan.iter().map(|item| item.from.clone()).collect();
    settings.extra_model_dirs = without_sources(&settings.extra_model_dirs, &moved);
    with_store(&app, |store| store.save_settings(&settings).map_err(|error| error.to_string()))?;
    Ok(preview_for(&settings.models_dir))
}

#[tauri::command]
pub fn delete_lu_folders(app: AppHandle, paths: Vec<String>) -> Result<LuPreview, String> {
    let settings = with_store(&app, |store| store.get_settings().map_err(|error| error.to_string()))?;
    let allowed = lu_roots();
    let mut chosen = Vec::new();
    for path in paths {
        let candidate = PathBuf::from(&path);
        if allowed.iter().any(|root| root == &candidate) {
            chosen.push(candidate);
        }
    }
    delete_folders(&chosen)?;
    let mut settings = settings;
    settings.extra_model_dirs = without_sources(
        &settings.extra_model_dirs,
        &chosen.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
    );
    with_store(&app, |store| store.save_settings(&settings).map_err(|error| error.to_string()))?;
    Ok(preview_for(&settings.models_dir))
}

fn preview_for(models_dir: &str) -> LuPreview {
    let roots = lu_roots();
    let mut files = Vec::new();
    for root in &roots {
        files.extend(inventory(root));
    }
    LuPreview {
        files: plan_move(&files, Path::new(models_dir)),
        folders: leftovers(&roots),
    }
}

fn lu_roots() -> Vec<PathBuf> {
    let Some(roaming) = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join("AppData").join("Roaming")))
    else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    let own = roaming.join("Locally Uncensored").join("models");
    if own.exists() {
        roots.push(own);
    }
    if let Some(found) = central_llm_core::detect_lu_model_folder(&roaming) {
        let path = PathBuf::from(found);
        if !roots.iter().any(|item| item == &path) {
            roots.push(path);
        }
    }
    roots
}

#[tauri::command]
pub async fn index_knowledge(app: AppHandle, collection_id: String, paths: Vec<String>) -> Result<usize, String> {
    let settings = with_store(&app, |store| store.get_settings().map_err(|error| error.to_string()))?;
    let mut chunks = if paths.is_empty() {
        let existing = with_store(&app, |store| store.list_chunks(&collection_id).map_err(|error| error.to_string()))?;
        let unique: Vec<String> = existing
            .iter()
            .map(|chunk| chunk.path.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        read_chunks(&collection_id, &unique)?
    } else {
        let mut files = Vec::new();
        for path in &paths {
            collect_files(Path::new(path), &mut files);
        }
        let mut chunks = with_store(&app, |store| Ok(store.list_chunks(&collection_id).unwrap_or_default()))?;
        chunks.extend(read_chunks(&collection_id, &files.iter().map(|path| path.display().to_string()).collect::<Vec<_>>())?);
        chunks
    };
    let texts: Vec<String> = chunks.iter().map(|chunk| chunk.text.clone()).collect();
    if let Some(vectors) = embed_texts(&app, &app.state::<AppState>().client, &settings, &texts).await {
        if vectors.len() == chunks.len() {
            for (chunk, vector) in chunks.iter_mut().zip(vectors) {
                chunk.embedding = vector;
            }
        }
    }
    let count = chunks.len();
    with_store(&app, |store| {
        store
            .replace_chunks(&collection_id, &chunks)
            .map_err(|error| error.to_string())
    })?;
    Ok(count)
}

pub(crate) fn read_chunks(collection_id: &str, paths: &[String]) -> Result<Vec<KbChunk>, String> {
    let mut chunks = Vec::new();
    for path in paths {
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.len() > 4_000_000 {
            continue;
        }
        let file_mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let name = file_name(path);
        let text = match extract_text(&name, &bytes) {
            Ok(text) => text,
            Err(_) => continue,
        };
        for (section, body) in chunk_document(path, &text) {
            chunks.push(KbChunk {
                id: central_llm_core::new_id(),
                collection_id: collection_id.to_string(),
                path: path.clone(),
                section,
                text: body,
                embedding: Vec::new(),
                file_mtime,
            });
        }
    }
    Ok(chunks)
}

pub(crate) fn collect_files(path: &Path, files: &mut Vec<PathBuf>) {
    collect_files_capped(path, files, 250, 0);
}

pub(crate) fn collect_files_capped(
    path: &Path,
    files: &mut Vec<PathBuf>,
    max_files: usize,
    depth: u32,
) {
    if files.len() >= max_files || depth > 8 {
        return;
    }
    if path.is_dir() {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                ".git" | "node_modules" | "target" | "binaries" | "intermediate" | "saved" | "deriveddatacache" | ".vs"
            ) {
                return;
            }
        }
        if let Ok(entries) = fs::read_dir(path) {
            let mut sub_entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            sub_entries.sort();
            for entry in sub_entries {
                if files.len() >= max_files {
                    return;
                }
                collect_files_capped(&entry, files, max_files, depth + 1);
            }
        }
        return;
    }
    if path.is_file() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if is_indexable_name(name) {
            files.push(path.to_path_buf());
        }
    }
}

#[tauri::command]
pub fn list_rules(app: AppHandle) -> Result<Vec<RuleEntry>, String> {
    with_store(&app, |store| store.list_rules().map_err(|e| e.to_string()))
}

#[tauri::command]
pub fn save_rule(app: AppHandle, rule: RuleEntry) -> Result<RuleEntry, String> {
    let mut rule = rule;
    if rule.id.trim().is_empty() {
        rule.id = central_llm_core::new_id();
    }
    rule.name = rule.name.trim().to_string();
    rule.content = rule.content.trim().to_string();
    if rule.name.is_empty() {
        rule.name = rule.content.chars().take(42).collect();
    }
    if rule.content.is_empty() {
        return Err("Write the rule content first.".into());
    }
    if rule.created_at.trim().is_empty() {
        rule.created_at = central_llm_core::now_stamp();
    }
    with_store(&app, |store| store.save_rule(&rule).map_err(|e| e.to_string()))?;
    Ok(rule)
}

#[tauri::command]
pub fn delete_rule(app: AppHandle, id: String) -> Result<(), String> {
    with_store(&app, |store| store.delete_rule(&id).map_err(|e| e.to_string()))
}

#[tauri::command]
pub fn list_discovered_skills(app: AppHandle, workspace: Option<String>) -> Result<Vec<SkillSummary>, String> {
    let roots = crate::helpers::skill_roots_for(&app, workspace.as_deref().unwrap_or(""));
    Ok(discover_skills(&roots))
}

#[tauri::command]
pub fn learn_rule(
    app: AppHandle,
    chat_id: String,
    text: String,
    scope: Option<String>,
) -> Result<RuleEntry, String> {
    let clean = text.trim();
    if clean.is_empty() {
        return Err("Provide a rule or takeaway after /learn.".into());
    }
    let project_id = with_store(&app, |store| {
        Ok(store
            .get_chat(&chat_id)
            .ok()
            .map(|c| c.project_id)
            .unwrap_or_default())
    })
    .unwrap_or_default();
    let resolved_scope = match scope.as_deref().unwrap_or("").trim() {
        "global" => "global".to_string(),
        "project" if !project_id.is_empty() => "project".to_string(),
        "glob" => "glob".to_string(),
        _ if !project_id.is_empty() => "project".to_string(),
        _ => "global".to_string(),
    };
    let name: String = clean
        .lines()
        .next()
        .unwrap_or(clean)
        .chars()
        .take(48)
        .collect();
    let rule = RuleEntry {
        id: central_llm_core::new_id(),
        name,
        scope: resolved_scope,
        project_id: if project_id.is_empty() { String::new() } else { project_id },
        glob_pattern: String::new(),
        content: clean.to_string(),
        enabled: true,
        created_at: central_llm_core::now_stamp(),
    };
    with_store(&app, |store| store.save_rule(&rule).map_err(|e| e.to_string()))?;
    Ok(rule)
}

#[tauri::command]
pub async fn add_watched_kb_folder(
    app: AppHandle,
    collection_id: String,
    folder_path: String,
) -> Result<usize, String> {
    let clean = folder_path.trim().to_string();
    if clean.is_empty() || !Path::new(&clean).is_dir() {
        return Err("Choose an existing folder to watch.".into());
    }
    with_store(&app, |store| {
        let mut collections = store.list_collections().map_err(|e| e.to_string())?;
        let Some(col) = collections.iter_mut().find(|c| c.id == collection_id) else {
            return Err("Knowledge collection not found.".into());
        };
        if !col
            .watched_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&clean))
        {
            col.watched_paths.push(clean.clone());
            store.save_collection(col).map_err(|e| e.to_string())?;
        }
        Ok(())
    })?;
    index_knowledge(app, collection_id, vec![clean]).await
}
