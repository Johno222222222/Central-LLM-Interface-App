//! Code mode workspace reads and edit proposals. Writes happen only from resolve_code_edit.

use std::fs;
use std::path::{Path, PathBuf};

use central_llm_core::{
    apply_hunks, apply_search_replace, extract_code_outline, unified_diff, workspace_file,
    DiffHunk, DiffLine,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeProposal {
    pub id: String,
    pub path: String,
    pub diff: String,
    pub hunks: Vec<StoredHunk>,
    pub original: String,
    pub proposed: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredHunk {
    pub old_start: usize,
    pub lines: Vec<StoredLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredLine {
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeCheckpoint {
    pub id: String,
    pub path: String,
    pub existed_before: bool,
    pub previous_content: String,
    pub created_at: String,
}

pub fn propose_patch(
    app: &AppHandle,
    chat_id: &str,
    root: &Path,
    relative: &str,
    target: &str,
    replacement: &str,
) -> String {
    let path = match workspace_file(root, relative) {
        Ok(path) => path,
        Err(error) => return error,
    };
    if !path.is_file() {
        return missing_file(root, relative);
    }
    let original = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => return format!("Could not read {relative}: {error}"),
    };
    match apply_search_replace(&original, target, replacement) {
        Ok(updated) => propose_edit(app, chat_id, root, relative, &updated),
        Err(error) => error,
    }
}

pub fn outline_workspace_file(root: &Path, relative: &str) -> String {
    let text = read_workspace_file(root, relative);
    if text.starts_with("Could not read")
        || text.starts_with("This file is ")
        || text.starts_with("Stay inside")
        || text.starts_with("That path is outside")
    {
        return text;
    }
    extract_code_outline(relative, &text)
}

pub fn build_code_proposal(root: &Path, relative: &str, content: &str) -> Result<CodeProposal, String> {
    let path = workspace_file(root, relative)?;
    if path.is_dir() {
        return Err("Choose a file, not a folder.".into());
    }
    if let Some(ext) = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
    {
        if matches!(ext.as_str(), "docx" | "xlsx" | "pptx" | "pdf") {
            let rel_clean = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let suggested = path
                .with_extension("md")
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| format!("{rel_clean}.md"));
            return Err(format!(
                "Cannot write binary format '.{ext}' with code_edit because it writes plain text. Use a Markdown (.md) or text (.txt) file instead (for example '{suggested}')."
            ));
        }
    }
    let original = fs::read_to_string(&path).unwrap_or_default();
    if original == content {
        return Err("That file already has those contents.".into());
    }
    let display = path
        .strip_prefix(root)
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            relative
                .trim()
                .trim_start_matches(['/', '\\'])
                .replace('\\', "/")
        });
    if display.is_empty() {
        return Err("Choose a file, not a folder.".into());
    }
    let (diff, hunks) = unified_diff(&display, &original, content);
    Ok(CodeProposal {
        id: central_llm_core::new_bench_id(),
        path: display,
        diff,
        hunks: hunks.into_iter().map(store_hunk).collect(),
        original,
        proposed: content.to_string(),
    })
}

pub fn propose_edit(app: &AppHandle, chat_id: &str, root: &Path, relative: &str, content: &str) -> String {
    let proposal = match build_code_proposal(root, relative, content) {
        Ok(proposal) => proposal,
        Err(error) => return error,
    };
    if let Err(error) = write_proposal(app, chat_id, &proposal) {
        return error;
    }
    format!(
        "Proposed edit {} for {}. It is not written yet. Accept or reject it in the Code panel.\n{}",
        proposal.id, proposal.path, proposal.diff
    )
}

/// Apply a file edit immediately on disk (used by Orchestrator Mode) while still recording a rollback checkpoint.
pub fn apply_direct_edit(app: &AppHandle, chat_id: &str, root: &Path, relative: &str, content: &str) -> String {
    let proposal = match build_code_proposal(root, relative, content) {
        Ok(proposal) => proposal,
        Err(error) => return error,
    };
    let target = match workspace_file(root, &proposal.path) {
        Ok(path) => path,
        Err(error) => return error,
    };
    let existed_before = target.is_file();
    let _ = save_checkpoint(app, chat_id, &proposal.path, existed_before, &proposal.original);
    if let Some(parent) = target.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            return format!("Could not create parent folder for {}: {error}", proposal.path);
        }
    }
    if let Err(error) = fs::write(&target, &proposal.proposed) {
        return format!("Could not write {}: {error}", proposal.path);
    }
    format!(
        "Applied edit directly to {} ({} bytes, checkpoint saved).\n{}",
        proposal.path,
        proposal.proposed.len(),
        proposal.diff
    )
}

/// Apply a surgical search-and-replace patch immediately on disk (used by Orchestrator Mode).
pub fn apply_direct_patch(
    app: &AppHandle,
    chat_id: &str,
    root: &Path,
    relative: &str,
    target: &str,
    replacement: &str,
) -> String {
    let path = match workspace_file(root, relative) {
        Ok(path) => path,
        Err(error) => return error,
    };
    if !path.is_file() {
        return missing_file(root, relative);
    }
    let original = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => return format!("Could not read {relative}: {error}"),
    };
    match apply_search_replace(&original, target, replacement) {
        Ok(updated) => apply_direct_edit(app, chat_id, root, relative, &updated),
        Err(error) => error,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeEntry {
    pub name: String,
    pub path: String,
    pub dir: bool,
}

/// One folder only. A UE5 tree is too large to walk up front.
pub fn list_dir(root: &Path, relative: &str) -> Result<Vec<TreeEntry>, String> {
    let dir = if relative.trim().trim_matches(['/', '\\']).is_empty() {
        root.to_path_buf()
    } else {
        workspace_file(root, relative)?
    };
    if !dir.is_dir() {
        return Err("That path is not a folder.".into());
    }
    let mut entries = Vec::new();
    let read = fs::read_dir(&dir).map_err(|error| error.to_string())?;
    for entry in read.flatten() {
        if entries.len() >= 400 {
            break;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        if name.is_empty() || skip_name(name) {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string()
            .replace('\\', "/");
        let is_dir = path.is_dir();
        entries.push(TreeEntry {
            name: name.to_string(),
            path: if is_dir { format!("{relative}/") } else { relative },
            dir: is_dir,
        });
    }
    entries.sort_by(|left, right| {
        right
            .dir
            .cmp(&left.dir)
            .then(left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    Ok(entries)
}

pub fn read_workspace_file(root: &Path, relative: &str) -> String {
    let path = match workspace_file(root, relative) {
        Ok(path) => path,
        Err(error) => return error,
    };
    if !path.is_file() {
        return missing_file(root, relative);
    }
    match fs::read(&path) {
        Ok(bytes) => {
            if bytes.len() > 1_500_000 {
                return "This file is too large to show here. Open it in VS Code. Do not read it again.".into();
            }
            if bytes.iter().take(8_000).any(|byte| *byte == 0) {
                return "This file is binary. It is not shown as text. Do not read it again.".into();
            }
            let text = String::from_utf8_lossy(&bytes);
            let mut text = text.chars().take(12_000).collect::<String>();
            if bytes.len() > text.len() {
                text.push_str("\n…file truncated. Do not read this file again. Answer from this excerpt.");
            }
            text
        }
        Err(_) => missing_file(root, relative),
    }
}

fn missing_file(root: &Path, relative: &str) -> String {
    let display = relative.trim().trim_start_matches(['/', '\\']).replace('\\', "/");
    let parent = Path::new(&display).parent().map(|path| path.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let nearby = list_dir(root, &parent).unwrap_or_default();
    let names = if nearby.is_empty() {
        "That folder has no readable files.".to_string()
    } else {
        nearby.into_iter().map(|entry| entry.path).collect::<Vec<_>>().join("\n")
    };
    format!(
        "Could not read \"{display}\". That file is not in the workspace.\nNearby files:\n{names}\nDo not invent a path. Read one of these or answer now."
    )
}

/// Files the model should see before it answers a question about the project.
/// Headers come first. Binary Content assets are listed, not read.
pub fn project_brief(root: &Path, budget_chars: usize) -> String {
    if !root.is_dir() {
        return String::new();
    }
    let mut files = Vec::new();
    collect_project_files(root, root, 0, &mut files);
    files.sort_by_key(|path| project_rank(root, path));
    let mut text = format!(
        "Real files from {}.\nCite these paths. Do not say a listed file likely exists. Do not invent a class that is not in this text.\n\n",
        root.display()
    );
    let mut tree = Vec::new();
    for path in &files {
        if let Ok(relative) = path.strip_prefix(root) {
            tree.push(relative.display().to_string().replace('\\', "/"));
        }
    }
    text.push_str("Tree:\n");
    if tree.is_empty() {
        text.push_str("(empty workspace — no files exist yet; do not call code_list repeatedly)\n");
    } else {
        text.push_str(&tree.join("\n"));
        text.push('\n');
    }
    for path in files {
        if text.len() >= budget_chars {
            text.push_str("\n…more files were left out so this fits the context. Call code_read with any path listed in Tree: above to inspect files past the excerpt cutoff.\n");
            break;
        }
        let Ok(relative) = path.strip_prefix(root) else { continue };
        let display = relative.display().to_string().replace('\\', "/");
        let Ok(bytes) = fs::read(&path) else { continue };
        if bytes.iter().take(8_000).any(|byte| *byte == 0) {
            continue;
        }
        let body = String::from_utf8_lossy(&bytes);
        let room = budget_chars.saturating_sub(text.len());
        if room < 200 {
            text.push_str("\n…more files were left out so this fits the context. Call code_read with any path listed in Tree: above to inspect files past the excerpt cutoff.\n");
            break;
        }
        let excerpt: String = body.chars().take(room.saturating_sub(display.len() + 16)).collect();
        text.push_str(&format!("\n--- {display} ---\n{excerpt}\n"));
    }
    text
}

fn project_rank(root: &Path, path: &Path) -> (u8, String) {
    let relative = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let file_name = relative.rsplit('/').next().unwrap_or(&relative);
    let rank = if relative.ends_with(".uproject")
        || relative.ends_with(".uplugin")
        || matches!(
            file_name,
            "cargo.toml" | "package.json" | "pyproject.toml" | "tauri.conf.json" | "readme.md"
        )
    {
        0
    } else if relative.ends_with(".build.cs")
        || relative.ends_with(".target.cs")
        || matches!(file_name, "tsconfig.json" | "vite.config.ts" | "vite.config.js")
    {
        1
    } else if relative.ends_with(".h")
        || relative.ends_with(".hpp")
        || matches!(
            file_name,
            "lib.rs" | "main.rs" | "types.rs" | "types.ts" | "app.tsx" | "main.tsx"
        )
    {
        2
    } else if relative.ends_with(".rs")
        || relative.ends_with(".ts")
        || relative.ends_with(".tsx")
        || relative.ends_with(".py")
        || relative.ends_with(".cpp")
        || relative.ends_with(".cc")
        || relative.ends_with(".c")
        || relative.ends_with(".cs")
        || relative.ends_with(".js")
        || relative.ends_with(".jsx")
        || relative.ends_with(".ps1")
        || relative.ends_with(".sql")
    {
        3
    } else {
        4
    };
    (rank, relative)
}

fn collect_project_files(root: &Path, dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() >= 80 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else { continue };
        if skip_name(name) {
            continue;
        }
        if path.is_dir() {
            if name.eq_ignore_ascii_case("content") {
                continue;
            }
            collect_project_files(root, &path, depth + 1, out);
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "cargo.lock"
        ) {
            continue;
        }
        let wanted = lower.ends_with(".uproject")
            || lower.ends_with(".uplugin")
            || lower.ends_with(".build.cs")
            || lower.ends_with(".target.cs")
            || lower.ends_with(".h")
            || lower.ends_with(".hh")
            || lower.ends_with(".hpp")
            || lower.ends_with(".c")
            || lower.ends_with(".cc")
            || lower.ends_with(".cpp")
            || lower.ends_with(".cs")
            || lower.ends_with(".usf")
            || lower.ends_with(".ush")
            || lower.ends_with(".rs")
            || lower.ends_with(".toml")
            || lower.ends_with(".ts")
            || lower.ends_with(".tsx")
            || lower.ends_with(".js")
            || lower.ends_with(".jsx")
            || lower.ends_with(".mjs")
            || lower.ends_with(".cjs")
            || lower.ends_with(".py")
            || lower.ends_with(".json")
            || lower.ends_with(".md")
            || lower.ends_with(".yaml")
            || lower.ends_with(".yml")
            || lower.ends_with(".ps1")
            || lower.ends_with(".sh")
            || lower.ends_with(".sql")
            || lower.ends_with(".html")
            || lower.ends_with(".css");
        if wanted {
            out.push(path);
        }
    }
}

pub fn search_workspace(root: &Path, query: &str) -> String {
    let query = query.trim();
    if query.is_empty() {
        return "Say what to search for.".into();
    }
    let mut hits = Vec::new();
    search_dir(root, root, query, 0, &mut hits);
    if hits.is_empty() {
        "No matches.".into()
    } else {
        hits.join("\n")
    }
}

#[tauri::command]
pub async fn list_code_tree(
    state: State<'_, AppState>,
    chat_id: String,
    path: Option<String>,
) -> Result<Vec<TreeEntry>, String> {
    let root = workspace_root(&state, &chat_id)?;
    let relative = path.unwrap_or_default();
    tokio::task::spawn_blocking(move || list_dir(&root, &relative))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn read_code_file(state: State<AppState>, chat_id: String, path: String) -> Result<String, String> {
    let root = workspace_root(&state, &chat_id)?;
    Ok(read_workspace_file(&root, &path))
}

#[tauri::command]
pub fn propose_code_block_apply(
    app: AppHandle,
    state: State<AppState>,
    chat_id: String,
    path: String,
    content: String,
) -> Result<String, String> {
    let root = workspace_root(&state, &chat_id)?;
    let result = propose_edit(&app, &chat_id, &root, &path, &content);
    if result.starts_with("Proposed edit ") {
        Ok(result)
    } else {
        Err(result)
    }
}

#[tauri::command]
pub fn list_code_edits(app: AppHandle, chat_id: String) -> Result<Vec<CodeProposal>, String> {
    let dir = proposal_dir(&app, &chat_id)?;
    let mut edits = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(&dir).map_err(|error| error.to_string())?.flatten() {
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            if let Ok(proposal) = serde_json::from_str::<CodeProposal>(&text) {
                edits.push(proposal);
            }
        }
    }
    edits.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(edits)
}

#[tauri::command]
pub fn resolve_code_edit(
    app: AppHandle,
    state: State<AppState>,
    chat_id: String,
    edit_id: String,
    accept: bool,
    hunks: Vec<usize>,
) -> Result<String, String> {
    let path = proposal_dir(&app, &chat_id)?.join(format!("{edit_id}.json"));
    let text = fs::read_to_string(&path).map_err(|_| "That edit is no longer pending.".to_string())?;
    let proposal: CodeProposal = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    if !accept {
        let _ = fs::remove_file(&path);
        return Ok(format!("Rejected the edit to {}.", proposal.path));
    }
    let root = workspace_root(&state, &chat_id)?;
    let file = workspace_file(&root, &proposal.path)?;
    let written = if hunks.len() == proposal.hunks.len() {
        proposal.proposed.clone()
    } else {
        apply_hunks(&proposal.original, &proposal.hunks.iter().map(load_hunk).collect::<Vec<_>>(), &hunks)?
    };
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let existed_before = file.is_file();
    let previous_content = if existed_before {
        fs::read_to_string(&file).unwrap_or_default()
    } else {
        String::new()
    };
    let _ = save_checkpoint(&app, &chat_id, &proposal.path, existed_before, &previous_content);
    fs::write(&file, written).map_err(|error| error.to_string())?;
    let _ = fs::remove_file(&path);
    Ok(format!("Wrote {}.", proposal.path))
}

#[tauri::command]
pub fn list_code_checkpoints(app: AppHandle, chat_id: String) -> Result<Vec<CodeCheckpoint>, String> {
    let dir = checkpoint_dir(&app, &chat_id)?;
    Ok(read_checkpoints_from_dir(&dir))
}

#[tauri::command]
pub fn undo_last_code_edit(
    app: AppHandle,
    state: State<AppState>,
    chat_id: String,
) -> Result<String, String> {
    let root = workspace_root(&state, &chat_id)?;
    let dir = checkpoint_dir(&app, &chat_id)?;
    undo_checkpoint_in_dir(&root, &dir)
}

fn save_checkpoint(
    app: &AppHandle,
    chat_id: &str,
    relative_path: &str,
    existed_before: bool,
    previous_content: &str,
) -> Result<(), String> {
    let dir = checkpoint_dir(app, chat_id)?;
    write_checkpoint_to_dir(&dir, relative_path, existed_before, previous_content)
}

fn write_checkpoint_to_dir(
    dir: &Path,
    relative_path: &str,
    existed_before: bool,
    previous_content: &str,
) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let id = format!("{stamp}-{}", central_llm_core::new_bench_id());
    let cp = CodeCheckpoint {
        id: id.clone(),
        path: relative_path.to_string(),
        existed_before,
        previous_content: previous_content.to_string(),
        created_at: central_llm_core::now_stamp(),
    };
    let json = serde_json::to_string_pretty(&cp).map_err(|error| error.to_string())?;
    fs::write(dir.join(format!("{id}.json")), json).map_err(|error| error.to_string())?;
    // Keep at most 20 checkpoints per chat
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|error| error.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    while files.len() > 20 {
        let oldest = files.remove(0);
        let _ = fs::remove_file(oldest);
    }
    Ok(())
}

fn read_checkpoints_from_dir(dir: &Path) -> Vec<CodeCheckpoint> {
    let mut list = Vec::new();
    if !dir.is_dir() {
        return list;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return list;
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths.into_iter().rev() {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(cp) = serde_json::from_str::<CodeCheckpoint>(&raw) {
                list.push(cp);
            }
        }
    }
    list
}

fn undo_checkpoint_in_dir(root: &Path, dir: &Path) -> Result<String, String> {
    let Some(latest) = read_checkpoints_from_dir(dir).into_iter().next() else {
        return Err("No recent code edit checkpoint to undo.".into());
    };
    let target = workspace_file(root, &latest.path)?;
    if latest.existed_before {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::write(&target, &latest.previous_content).map_err(|error| error.to_string())?;
    } else if target.is_file() {
        fs::remove_file(&target).map_err(|error| error.to_string())?;
    }
    let _ = fs::remove_file(dir.join(format!("{}.json", latest.id)));
    Ok(format!("Restored {} from shadow checkpoint.", latest.path))
}

fn checkpoint_dir(app: &AppHandle, chat_id: &str) -> Result<PathBuf, String> {
    let root = app.path().app_data_dir().map_err(|error| error.to_string())?;
    Ok(root.join("code-checkpoints").join(safe_id(chat_id)))
}

fn workspace_root(state: &AppState, chat_id: &str) -> Result<PathBuf, String> {
    let store = state.store.lock().map_err(|_| "The app is busy.".to_string())?;
    let chat = store.get_chat(chat_id).map_err(|error| error.to_string())?;
    let folder = chat.settings.workspace.trim();
    if folder.is_empty() {
        return Err("Choose a workspace folder in Code mode first.".into());
    }
    let path = PathBuf::from(folder);
    if !path.is_dir() {
        return Err("The workspace folder is missing.".into());
    }
    Ok(path)
}

pub fn chat_workspace(app: &AppHandle, chat_id: &str) -> Result<PathBuf, String> {
    let state = app.state::<AppState>();
    workspace_root(&state, chat_id)
}

fn write_proposal(app: &AppHandle, chat_id: &str, proposal: &CodeProposal) -> Result<(), String> {
    let dir = proposal_dir(app, chat_id)?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let text = serde_json::to_string_pretty(proposal).map_err(|error| error.to_string())?;
    fs::write(dir.join(format!("{}.json", proposal.id)), text).map_err(|error| error.to_string())
}

fn proposal_dir(app: &AppHandle, chat_id: &str) -> Result<PathBuf, String> {
    let root = app.path().app_data_dir().map_err(|error| error.to_string())?;
    Ok(root.join("code-edits").join(safe_id(chat_id)))
}

fn safe_id(value: &str) -> String {
    value.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-').collect()
}

fn store_hunk(hunk: DiffHunk) -> StoredHunk {
    StoredHunk {
        old_start: hunk.old_start,
        lines: hunk
            .lines
            .into_iter()
            .map(|line| match line {
                DiffLine::Context(text) => StoredLine { kind: "context".into(), text },
                DiffLine::Remove(text) => StoredLine { kind: "remove".into(), text },
                DiffLine::Add(text) => StoredLine { kind: "add".into(), text },
            })
            .collect(),
    }
}

fn load_hunk(hunk: &StoredHunk) -> DiffHunk {
    DiffHunk {
        old_start: hunk.old_start,
        lines: hunk
            .lines
            .iter()
            .map(|line| match line.kind.as_str() {
                "remove" => DiffLine::Remove(line.text.clone()),
                "add" => DiffLine::Add(line.text.clone()),
                _ => DiffLine::Context(line.text.clone()),
            })
            .collect(),
    }
}

fn search_dir(root: &Path, dir: &Path, query: &str, depth: u32, hits: &mut Vec<String>) {
    if hits.len() >= 40 || depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if hits.len() >= 40 {
            return;
        }
        let path = entry.path();
        let name = path.file_name().and_then(|item| item.to_str()).unwrap_or("");
        if skip_name(name) {
            continue;
        }
        if path.is_dir() {
            search_dir(root, &path, query, depth + 1, hits);
            continue;
        }
        if !is_text_name(name) {
            continue;
        }
        let Ok(meta) = path.metadata() else {
            continue;
        };
        if meta.len() > 1_000_000 {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for (index, line) in text.lines().enumerate() {
            if line.to_ascii_lowercase().contains(&query.to_ascii_lowercase()) {
                let relative = path.strip_prefix(root).unwrap_or(&path).display().to_string().replace('\\', "/");
                hits.push(format!("{relative}:{}: {}", index + 1, line.trim()));
                if hits.len() >= 40 {
                    return;
                }
            }
        }
    }
}

fn skip_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "node_modules"
            | ".git"
            | "target"
            | "dist"
            | ".venv"
            | "venv"
            | "binaries"
            | "intermediate"
            | "saved"
            | "deriveddatacache"
            | ".vs"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ue5_root_lists_source_and_skips_build_folders() {
        let dir = std::env::temp_dir().join(format!("cllm-ue-{}", std::process::id()));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::create_dir_all(dir.join("Binaries").join("Win64")).unwrap();
        fs::create_dir_all(dir.join("Intermediate")).unwrap();
        fs::create_dir_all(dir.join("Saved")).unwrap();
        fs::create_dir_all(dir.join("DerivedDataCache")).unwrap();
        fs::create_dir_all(dir.join(".vs")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        fs::write(dir.join("Source").join("Game.cpp"), "int main(){return 0;}\n").unwrap();
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        let root = list_dir(&dir, "").unwrap();
        let names: Vec<_> = root.iter().map(|entry| entry.name.as_str()).collect();
        assert!(names.contains(&"Source"));
        assert!(names.contains(&"README.md"));
        assert!(!names.iter().any(|name| {
            matches!(
                *name,
                "Binaries" | "Intermediate" | "Saved" | "DerivedDataCache" | ".vs" | ".git" | "node_modules"
            )
        }));
        let source = list_dir(&dir, "Source").unwrap();
        assert_eq!(source.len(), 1);
        assert_eq!(source[0].name, "Game.cpp");
        assert!(!source[0].dir);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fifty_thousand_build_files_stay_out_of_the_root_listing() {
        let dir = std::env::temp_dir().join(format!("cllm-ue-50k-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Intermediate")).unwrap();
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(dir.join("Source").join("Game.cpp"), "int main(){return 0;}\n").unwrap();
        for index in 0..50_000 {
            fs::write(dir.join("Intermediate").join(format!("part-{index}.obj")), b"x").unwrap();
        }
        let started = std::time::Instant::now();
        let root = list_dir(&dir, "").unwrap();
        let elapsed = started.elapsed();
        let _ = fs::remove_dir_all(&dir);
        assert!(elapsed.as_secs() < 5, "listing the root took {elapsed:?}");
        assert!(root.iter().any(|entry| entry.name == "Source"));
        assert!(!root.iter().any(|entry| entry.name.eq_ignore_ascii_case("Intermediate")));
        assert!(root.len() < 10);
    }

    #[test]
    fn a_missing_file_names_the_real_neighbors() {
        let dir = std::env::temp_dir().join(format!("cllm-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("GameModes")).unwrap();
        fs::write(dir.join("GameModes").join("WorldSettings.h"), "class World {}\n").unwrap();
        fs::write(dir.join("GameModes").join("WorldSettings.cpp"), "void tick() {}\n").unwrap();
        let text = read_workspace_file(&dir, "GameModes/GameModeBase.cpp");
        let _ = fs::remove_dir_all(&dir);
        assert!(text.contains("not in the workspace"));
        assert!(text.contains("GameModes/WorldSettings.h"));
        assert!(text.contains("GameModes/WorldSettings.cpp"));
        assert!(!text.contains("GameModeBase.cpp\n"));
    }

    #[test]
    fn a_fake_ue_project_brief_cites_the_real_class() {
        let dir = std::env::temp_dir().join(format!("cllm-ue-brief-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Source").join("TestingApp").join("Characters")).unwrap();
        fs::create_dir_all(dir.join("Content")).unwrap();
        fs::create_dir_all(dir.join("Saved")).unwrap();
        fs::write(dir.join("TestingApp.uproject"), "{\n  \"Modules\": [{\"Name\": \"TestingApp\"}]\n}\n").unwrap();
        fs::write(
            dir.join("Source").join("TestingApp").join("TestingApp.Build.cs"),
            "public class TestingApp : ModuleRules { }\n",
        ).unwrap();
        fs::write(
            dir.join("Source").join("TestingApp").join("Characters").join("ACharacterBase.h"),
            "class ACharacterBase : public ACharacter { public: void MoveForward(); };\n",
        ).unwrap();
        fs::write(dir.join("Content").join("Hero.uasset"), [0u8, 1, 2, 3]).unwrap();
        fs::write(dir.join("Saved").join("Logs.txt"), "should be skipped\n").unwrap();
        let brief = project_brief(&dir, 20_000);
        let _ = fs::remove_dir_all(&dir);
        assert!(brief.contains("ACharacterBase"));
        assert!(brief.contains("MoveForward"));
        assert!(brief.contains("TestingApp.Build.cs"));
        assert!(brief.contains("TestingApp.uproject"));
        assert!(!brief.contains("should be skipped"));
        assert!(!brief.contains("Hero.uasset"));
    }

    #[test]
    fn a_polyglot_rust_and_ts_project_brief_lists_manifests_and_sources() {
        let dir = std::env::temp_dir().join(format!("cllm-poly-brief-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        fs::write(dir.join("package.json"), "{\"name\":\"demo\"}\n").unwrap();
        fs::write(dir.join("package-lock.json"), "{\"lockfileVersion\":3}\n").unwrap();
        fs::write(dir.join("src").join("main.rs"), "fn main() { println!(\"ok\"); }\n").unwrap();
        fs::write(dir.join("src").join("App.tsx"), "export function App() { return null; }\n").unwrap();
        fs::write(dir.join("scripts").join("run.py"), "def run_task():\n    return 42\n").unwrap();
        fs::write(dir.join("scripts").join("deploy.ps1"), "Write-Host 'hi'\n").unwrap();
        let brief = project_brief(&dir, 20_000);
        let _ = fs::remove_dir_all(&dir);
        assert!(brief.contains("Cargo.toml"));
        assert!(brief.contains("package.json"));
        assert!(brief.contains("src/main.rs"));
        assert!(brief.contains("src/App.tsx"));
        assert!(brief.contains("scripts/run.py"));
        assert!(brief.contains("scripts/deploy.ps1"));
        assert!(!brief.contains("package-lock.json"));
    }

    #[test]
    fn truncated_brief_hints_to_call_code_read_for_tree_files() {
        let dir = std::env::temp_dir().join(format!("cllm-trunc-brief-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        fs::write(dir.join("src").join("big.rs"), "a".repeat(5_000)).unwrap();
        fs::write(dir.join("src").join("other.rs"), "fn other() {}\n").unwrap();
        let brief = project_brief(&dir, 400);
        let _ = fs::remove_dir_all(&dir);
        assert!(brief.contains("src/other.rs"));
        assert!(brief.contains("Call code_read"));
    }

    #[test]
    fn shadow_checkpoint_restores_previous_file_contents() {
        let dir = std::env::temp_dir().join(format!("cllm-cp-{}", std::process::id()));
        let cp_dir = std::env::temp_dir().join(format!("cllm-cp-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&cp_dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let target = dir.join("src").join("demo.rs");
        fs::write(&target, "fn v1() {}\n").unwrap();
        write_checkpoint_to_dir(&cp_dir, "src/demo.rs", true, "fn v1() {}\n").unwrap();
        fs::write(&target, "fn v2() {}\n").unwrap();
        let msg = undo_checkpoint_in_dir(&dir, &cp_dir).unwrap();
        assert!(msg.contains("src/demo.rs"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "fn v1() {}\n");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&cp_dir);
    }

    #[test]
    fn build_code_proposal_rejects_binary_docs_and_normalizes_in_workspace_absolute_paths() {
        let dir = std::env::temp_dir().join(format!("cllm-prop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let docx_err = build_code_proposal(
            &dir,
            "Chapter 00/PILOT/Script.docx",
            "# Chapter 00\n",
        )
        .unwrap_err();
        assert!(docx_err.contains(".docx"));
        assert!(docx_err.contains("Chapter 00/PILOT/Script.md"));

        let abs_md = dir.join("Chapter 00").join("PILOT").join("Script.md");
        let proposal = build_code_proposal(
            &dir,
            &abs_md.to_string_lossy(),
            "# Chapter 00\n",
        )
        .unwrap();
        assert_eq!(proposal.path, "Chapter 00/PILOT/Script.md");

        let brief = project_brief(&dir, 4_000);
        assert!(brief.contains("empty workspace"));
        let _ = fs::remove_dir_all(&dir);
    }
}

fn is_text_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !lower.ends_with(".png")
        && !lower.ends_with(".jpg")
        && !lower.ends_with(".jpeg")
        && !lower.ends_with(".gif")
        && !lower.ends_with(".webp")
        && !lower.ends_with(".gguf")
        && !lower.ends_with(".bin")
        && !lower.ends_with(".exe")
        && !lower.ends_with(".dll")
        && !lower.ends_with(".zip")
        && !lower.ends_with(".mp4")
        && !lower.ends_with(".wasm")
        && !lower.ends_with(".uasset")
        && !lower.ends_with(".umap")
        && !lower.ends_with(".glb")
        && !lower.ends_with(".spz")
        && !lower.ends_with(".ply")
        && !lower.ends_with(".mp3")
        && !lower.ends_with(".wav")
        && !lower.ends_with(".flac")
        && !lower.ends_with(".safetensors")
        && !lower.ends_with(".pt")
        && !lower.ends_with(".pth")
        && !lower.ends_with(".onnx")
        && !lower.ends_with(".db")
        && !lower.ends_with(".sqlite")
        && !lower.ends_with(".pdb")
        && !lower.ends_with(".obj")
        && !lower.ends_with(".pch")
}
