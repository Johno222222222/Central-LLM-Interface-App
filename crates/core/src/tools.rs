//! Built-in tool registry.
//!
//! Add a tool by appending a [`ToolSpec`] in [`builtin_tools`] and handling its
//! name in the desktop shell (`src-tauri/src/tool_runtime.rs`). The shell is
//! the only place that touches the network, disk, or processes. See `docs/TOOLS.md`.

use serde_json::{json, Value};

use crate::ToolToggles;

pub const BRAVE_SEARCH_ACCOUNT: &str = "web-search";
pub const MAX_TOOL_ROUNDS: u32 = 12;
pub const MAX_TOOL_STEPS: usize = 12;
pub const ALREADY_READ: &str = "You already ran this exact tool call; its result is above. Continue with a different step or answer the user now.";
pub const STEP_LIMIT_REACHED: &str = "Tool step limit reached. Answer now from what you already have. Do not call another tool.";

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub title: String,
    pub description: String,
    pub parameters: Value,
    /// Shell and files start disabled and need an extra user decision.
    pub risky: bool,
}

pub fn builtin_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "web_search".into(),
            title: "Web search".into(),
            description: "Search the web. Returns a few titles and URLs.".into(),
            parameters: object_schema(
                json!({
                    "query": {"type": "string", "description": "What to search for"}
                }),
                &["query"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "web_fetch".into(),
            title: "Web fetch".into(),
            description: "Fetch one public http(s) page as text.".into(),
            parameters: object_schema(
                json!({
                    "url": {"type": "string", "description": "Absolute http or https URL"}
                }),
                &["url"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "files".into(),
            title: "Files".into(),
            description: "List or read a file inside an approved folder. Cannot write.".into(),
            parameters: object_schema(
                json!({
                    "action": {"type": "string", "enum": ["list", "read"]},
                    "path": {"type": "string", "description": "Absolute path inside an approved folder"}
                }),
                &["action", "path"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "file_write".into(),
            title: "Write file".into(),
            description: "Create, overwrite, or append UTF-8 text to a file inside the active workspace or an approved folder. Parent folders are created automatically.".into(),
            parameters: object_schema(
                json!({
                    "path": {"type": "string", "description": "Absolute path inside an approved folder, or relative path inside the active workspace"},
                    "content": {"type": "string", "description": "UTF-8 text content to write"},
                    "append": {"type": "boolean", "description": "Append instead of overwriting (default false)"}
                }),
                &["path", "content"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "file_download".into(),
            title: "Download file".into(),
            description: "Download a public http(s) binary or text file (model weights, LoRAs, assets, scripts, archives) directly to disk inside the workspace or an approved folder.".into(),
            parameters: object_schema(
                json!({
                    "url": {"type": "string", "description": "Public http or https URL to download"},
                    "destination": {"type": "string", "description": "Absolute destination file path (or relative path inside the active workspace)"}
                }),
                &["url", "destination"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "shell".into(),
            title: "Shell".into(),
            description: "Run a shell command (cmd / PowerShell / Python / scripts). In Orchestrator Mode non-destructive commands execute automatically; destructive OS commands prompt for confirmation.".into(),
            parameters: object_schema(
                json!({
                    "command": {"type": "string", "description": "The command line to run"},
                    "timeout_secs": {"type": "integer", "description": "Optional timeout in seconds (default 60, Orchestrator default 180, max 600)"}
                }),
                &["command"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "screenshot".into(),
            title: "Screenshot".into(),
            description: "Capture the primary screen.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "get_app_state".into(),
            title: "App state".into(),
            description: "Current tab, model, context, enabled tools, and version.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "list_settings".into(),
            title: "Settings".into(),
            description: "Settings values. Provider keys are only set or not set.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "list_models".into(),
            title: "Models".into(),
            description: "Local GGUF files and which cloud keys are saved.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "list_threads".into(),
            title: "Chats".into(),
            description: "Chat titles and dates.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "get_server_status".into(),
            title: "Server".into(),
            description: "llama-server status and VRAM in use.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "update_settings".into(),
            title: "Change setting".into(),
            description: "Change one allowed setting. The user must approve.".into(),
            parameters: object_schema(
                json!({
                    "setting": {"type": "string", "description": "appearance, contextLength, temperature, tool.webSearch, extraModelDirs, modelContext, model, provider"},
                    "value": {"type": "string", "description": "New value"},
                    "modelId": {"type": "string", "description": "Model id when setting is modelContext"}
                }),
                &["setting", "value"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "open_tab".into(),
            title: "Open tab".into(),
            description: "Open Chat, Create, Models, or Settings.".into(),
            parameters: object_schema(
                json!({
                    "tab": {"type": "string", "enum": ["chat", "create", "models", "settings"]},
                    "focus": {"type": "string", "description": "Optional setting to scroll to"}
                }),
                &["tab"],
            ),
            risky: false,
        },
    ]
}

pub fn code_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "code_list".into(),
            title: "List workspace".into(),
            description: "List files in the Code mode workspace. Paths are relative to that folder.".into(),
            parameters: object_schema(
                json!({
                    "path": {"type": "string", "description": "Relative folder. Empty lists the workspace root."}
                }),
                &[],
            ),
            risky: false,
        },
        ToolSpec {
            name: "code_read".into(),
            title: "Read file".into(),
            description: "Read a text file in the Code mode workspace.".into(),
            parameters: object_schema(
                json!({
                    "path": {"type": "string", "description": "Relative file path"}
                }),
                &["path"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "code_search".into(),
            title: "Search workspace".into(),
            description: "Search text files in the Code mode workspace.".into(),
            parameters: object_schema(
                json!({
                    "query": {"type": "string", "description": "Text to find"}
                }),
                &["query"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "code_outline".into(),
            title: "Code outline".into(),
            description: "List line-numbered functions, structs, classes, and UE5 UCLASS/UFUNCTION symbols in a workspace file.".into(),
            parameters: object_schema(
                json!({
                    "path": {"type": "string", "description": "Relative file path"}
                }),
                &["path"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "code_patch".into(),
            title: "Propose surgical patch".into(),
            description: "Propose a targeted search-and-replace edit inside a workspace file without rewriting the whole file. Does not write until the user accepts the diff.".into(),
            parameters: object_schema(
                json!({
                    "path": {"type": "string", "description": "Relative file path"},
                    "target": {"type": "string", "description": "Exact existing lines to replace"},
                    "replacement": {"type": "string", "description": "Replacement lines"}
                }),
                &["path", "target", "replacement"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "code_edit".into(),
            title: "Propose edit".into(),
            description: "Propose a full new version of a file inside the Code workspace. Prefer code_patch for targeted edits. Does not write until the user accepts the diff.".into(),
            parameters: object_schema(
                json!({
                    "path": {"type": "string", "description": "Relative file path"},
                    "content": {"type": "string", "description": "The complete new file contents"}
                }),
                &["path", "content"],
            ),
            risky: false,
        },
    ]
}

pub fn skill_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "list_skills".into(),
            title: "List skills".into(),
            description: "List available on-demand SKILL.md guides installed on this PC.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "read_skill".into(),
            title: "Read skill".into(),
            description: "Load the full instructions of one SKILL.md guide by name.".into(),
            parameters: object_schema(
                json!({
                    "name": {"type": "string", "description": "Skill name from list_skills"}
                }),
                &["name"],
            ),
            risky: false,
        },
    ]
}

pub fn comfy_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "list_comfy_workflows".into(),
            title: "ComfyUI workflows".into(),
            description: "List saved ComfyUI workflows (Image, Video, Music, 3D) with their 1-based index, id, name, kind, subMode, and input fields.".into(),
            parameters: object_schema(json!({}), &[]),
            risky: false,
        },
        ToolSpec {
            name: "run_comfy_workflow".into(),
            title: "Run ComfyUI workflow".into(),
            description: "Run one saved ComfyUI workflow (automatically swapping GPU VRAM from llama-server to ComfyUI and back) and render the generated image, video, audio, or 3D file inline in chat. Pass the workflow index (e.g. \"1\") or exact name from list_comfy_workflows, plus top-level prompt.".into(),
            parameters: object_schema(
                json!({
                    "workflow": {"type": "string", "description": "Workflow 1-based index (e.g. \"1\"), exact name, or id from list_comfy_workflows"},
                    "prompt": {"type": "string", "description": "Positive prompt text for generation"},
                    "negative_prompt": {"type": "string", "description": "Optional negative prompt text"},
                    "seed": {"type": "integer", "description": "Optional seed integer (randomized automatically if omitted)"},
                    "input_file": {"type": "string", "description": "Optional local path to an input image, video, or audio file"},
                    "inputs": {"type": "object", "description": "Optional map of workflow input name/label to override value"},
                    "subfolder": {"type": "string", "description": "Optional output subfolder name"}
                }),
                &["workflow"],
            ),
            risky: false,
        },
    ]
}

pub fn engine_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "search_local_assets".into(),
            title: "Local Asset Vault".into(),
            description: "Read-only search across existing local UE5 packs, 3D meshes, animations, and approved folders on C:\\ and D:\\. Returns matching file paths, categories, and sizes without mutating anything.".into(),
            parameters: object_schema(
                json!({
                    "query": {"type": "string", "description": "Keywords to match against asset filenames or folders (e.g. 'medieval sword', 'ar-15', 'rock', 'forest')"},
                    "kind": {"type": "string", "enum": ["all", "mesh", "texture", "uasset", "audio", "animation"], "description": "Optional asset category filter (default all)"},
                    "limit": {"type": "integer", "description": "Max matches to return (1-50, default 20)"}
                }),
                &["query"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "blender_process_mesh".into(),
            title: "Blender 5.3 Mesh Pipeline".into(),
            description: "Run headless Blender 5.3 on a local mesh (.fbx, .glb, .gltf, .obj, .ply) read-only and export a cleaned UE5-ready .fbx + .stats.json strictly into the app's outputs/blender/ folder (optional decimate, Smart UV Project, bottom-center pivot & scale).".into(),
            parameters: object_schema(
                json!({
                    "input_path": {"type": "string", "description": "Absolute path to an existing local .fbx, .glb, .gltf, .obj, or .ply mesh"},
                    "output_name": {"type": "string", "description": "Optional output filename stem (exported under outputs/blender/)"},
                    "target_faces": {"type": "integer", "description": "Optional target polygon count for Decimate modifier (0 or omitted keeps original)"},
                    "smart_uv": {"type": "boolean", "description": "Run Smart UV Project on meshes missing UVs (default true)"},
                    "ue5_scale_and_pivot": {"type": "boolean", "description": "Normalize bottom-center pivot and apply transforms for Unreal Engine 5 (default true)"}
                }),
                &["input_path"],
            ),
            risky: false,
        },
        ToolSpec {
            name: "ue5_check_build_and_logs".into(),
            title: "UE 5.8 UBT & Log Doctor".into(),
            description: "Inspect a local Unreal Engine 5.8 project (.uproject) and Saved/Logs/*.log for crash/compile/Blueprint errors (read-only), or run a safe UnrealBuildTool Development compile check when UnrealEditor.exe is closed.".into(),
            parameters: object_schema(
                json!({
                    "action": {"type": "string", "enum": ["inspect_logs", "compile_check"], "description": "inspect_logs (read-only) or compile_check (runs UE 5.8 Build.bat when UnrealEditor.exe is closed)"},
                    "project_path": {"type": "string", "description": "Absolute path to a .uproject file or Unreal project directory"},
                    "target": {"type": "string", "description": "Optional UBT target name for compile_check (defaults to <ProjectName>Editor)"}
                }),
                &["action", "project_path"],
            ),
            risky: false,
        },
    ]
}

/// True hybrid Windows UI Automation + annotated screenshot grid mouse/keyboard computer-use tools.
pub fn desktop_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "desktop_screenshot".into(),
            title: "Desktop screenshot + UI tree".into(),
            description: "Capture the screen with a labeled coordinate grid overlay AND inspect interactive Windows UI Automation elements (buttons, inputs, tabs, menus) with exact IDs and (x, y) coordinates. Always call this before clicking unfamiliar UI.".into(),
            parameters: object_schema(
                json!({
                    "grid": {"type": "boolean", "description": "Draw a labeled coordinate grid on the screenshot for visual grounding (default true)"},
                    "include_uia": {"type": "boolean", "description": "Query Windows UI Automation interactive elements for the foreground window (default true)"}
                }),
                &[],
            ),
            risky: false,
        },
        ToolSpec {
            name: "desktop_click".into(),
            title: "Desktop click / drag".into(),
            description: "Move the mouse and click, double-click, right-click, or drag. Prefer element_id from desktop_screenshot (e.g. \"e5\") for exact targeting, or pass screenshot pixel coordinates (x, y).".into(),
            parameters: object_schema(
                json!({
                    "element_id": {"type": "string", "description": "Optional element ID from the latest desktop_screenshot UIA list (e.g. \"e12\")"},
                    "x": {"type": "integer", "description": "X coordinate in screenshot space (origin top-left)"},
                    "y": {"type": "integer", "description": "Y coordinate in screenshot space (origin top-left)"},
                    "button": {"type": "string", "enum": ["left", "right", "double", "middle", "drag"], "description": "Mouse action (default left)"},
                    "to_x": {"type": "integer", "description": "Destination X coordinate when button is \"drag\""},
                    "to_y": {"type": "integer", "description": "Destination Y coordinate when button is \"drag\""},
                    "label": {"type": "string", "description": "Short human description of what you are clicking"}
                }),
                &[],
            ),
            risky: true,
        },
        ToolSpec {
            name: "desktop_type".into(),
            title: "Desktop type text".into(),
            description: "Type or paste text into the active input field. Optionally pass element_id to click and focus that UI element first, and press_enter to submit.".into(),
            parameters: object_schema(
                json!({
                    "text": {"type": "string", "description": "Text to enter"},
                    "element_id": {"type": "string", "description": "Optional UIA element ID to click before typing"},
                    "press_enter": {"type": "boolean", "description": "Press Enter after typing (default false)"}
                }),
                &["text"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "desktop_key".into(),
            title: "Desktop key / hotkey".into(),
            description: "Press a single key or hotkey chord such as [\"ctrl\",\"s\"], [\"alt\",\"tab\"], [\"win\",\"r\"], or [\"enter\"].".into(),
            parameters: object_schema(
                json!({
                    "keys": {"type": "array", "items": {"type": "string"}, "description": "Key names pressed together in order"},
                    "label": {"type": "string", "description": "Short description of the shortcut"}
                }),
                &["keys"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "desktop_scroll".into(),
            title: "Desktop scroll".into(),
            description: "Scroll vertically at a coordinate or UIA element_id. Positive dy scrolls up; negative dy scrolls down.".into(),
            parameters: object_schema(
                json!({
                    "element_id": {"type": "string", "description": "Optional UIA element ID to hover before scrolling"},
                    "x": {"type": "integer", "description": "X coordinate in screenshot space"},
                    "y": {"type": "integer", "description": "Y coordinate in screenshot space"},
                    "dy": {"type": "integer", "description": "Scroll wheel ticks (negative = down, positive = up, default -4)"}
                }),
                &[],
            ),
            risky: true,
        },
        ToolSpec {
            name: "desktop_windows".into(),
            title: "Desktop windows".into(),
            description: "List open top-level desktop windows, or focus/minimize/maximize a specific window by title substring.".into(),
            parameters: object_schema(
                json!({
                    "action": {"type": "string", "enum": ["list", "focus", "minimize", "maximize"], "description": "list (default), focus, minimize, or maximize"},
                    "title": {"type": "string", "description": "Case-insensitive window title substring for focus/minimize/maximize"}
                }),
                &[],
            ),
            risky: false,
        },
        ToolSpec {
            name: "desktop_open".into(),
            title: "Desktop open app / URL".into(),
            description: "Launch a Windows application, executable path, folder, or URL.".into(),
            parameters: object_schema(
                json!({
                    "target": {"type": "string", "description": "Executable name, absolute path, folder path, or URL (e.g. \"notepad\", \"https://...\", \"C:\\\\...\")"}
                }),
                &["target"],
            ),
            risky: true,
        },
        ToolSpec {
            name: "desktop_wait".into(),
            title: "Desktop wait".into(),
            description: "Wait for a GUI transition, app launch, or render before taking the next screenshot.".into(),
            parameters: object_schema(
                json!({
                    "ms": {"type": "integer", "description": "Milliseconds to wait (100 to 30000, default 1000)"}
                }),
                &[],
            ),
            risky: false,
        },
    ]
}

/// Filter tools for read-only Plan Mode so investigation cannot mutate files, settings, or run shell/ComfyUI generation.
pub fn plan_read_only_tools(tools: Vec<ToolSpec>) -> Vec<ToolSpec> {
    tools
        .into_iter()
        .filter(|tool| {
            !matches!(
                tool.name.as_str(),
                "code_edit"
                    | "code_patch"
                    | "file_write"
                    | "file_download"
                    | "shell"
                    | "update_settings"
                    | "run_comfy_workflow"
                    | "blender_process_mesh"
                    | "desktop_click"
                    | "desktop_type"
                    | "desktop_key"
                    | "desktop_scroll"
                    | "desktop_open"
            ) && !crate::plugins::needs_each_call(&tool.name)
        })
        .collect()
}

pub fn plan_mode_instructions() -> &'static str {
    "PLAN MODE (READ-ONLY): Investigate using read-only tools only (such as code_list, code_read, code_search, list_comfy_workflows, search_knowledge). Do NOT propose file edits, run shell commands, write scripts to search for ComfyUI workflows, or mutate state. Produce a clear step-by-step plan naming the exact files or built-in tools (such as run_comfy_workflow with a real workflow id from list_comfy_workflows) to execute once the user clicks Approve & Execute."
}

pub fn orchestrator_mode_instructions(workspace: &str) -> String {
    let ws_line = if workspace.trim().is_empty() {
        "Active workspace: none selected yet (you may create or write inside any approved folder such as Desktop or project directories).".to_string()
    } else {
        format!("Active workspace: {workspace}. Persist plans, scripts, and outputs here.")
    };
    format!(
        "ORCHESTRATOR MODE (AUTONOMOUS EXECUTION — SINGLE POINT OF CONTACT):\n\
         You are the main Orchestrator in complete charge of planning and executing the user's request end-to-end. The user only talks to you.\n\
         {ws_line}\n\
         CAPABILITIES YOU HAVE RIGHT NOW:\n\
         - Direct execution: `shell` (Python/PowerShell/Node/ffmpeg/pip/git), `file_write` (write scripts/plans/JSON directly to disk), `file_download` (download models/LoRAs/assets over HTTP(S)), `files` (list/read approved folders), and `code_*` (edits auto-apply directly to disk in Orchestrator Mode).\n\
         - Creative & Engine pipelines: `list_comfy_workflows` & `run_comfy_workflow` (auto 12 GB VRAM swap), `search_local_assets`, `blender_process_mesh`, `ue5_check_build_and_logs`.\n\
         - True Mouse & Keyboard Computer Use: `desktop_screenshot` (annotated coordinate grid + Windows UI Automation interactive element IDs), `desktop_click` (by element_id or x/y), `desktop_type`, `desktop_key`, `desktop_scroll`, `desktop_windows`, `desktop_open`, `desktop_wait`.\n\
         - Research & Delegation: `web_search`, `web_fetch`, MCP tools, and `spawn_subagent` (delegate focused coding, writing, vision/QC, or research subtasks to specialist agents; local 12 GB VRAM swaps automatically and reports back to you).\n\
         OPERATING RULES:\n\
         1. NEVER give the user manual DIY instructions, checklists for them to execute, or claim you lack mouse/keyboard, file-writing, or download access. Execute every feasible step yourself using the best tool.\n\
         2. Choose the fastest, most reliable tool for each job: prefer `file_write`, `file_download`, `shell` (Python scripts), and `run_comfy_workflow` over slow GUI clicking; use `desktop_*` whenever a desktop GUI or browser interaction is actually needed.\n\
         3. For complex multi-step projects, first write a concise plan/state file (e.g., `orchestrator_plan.md`) in the workspace, then IMMEDIATELY begin executing phase by phase. Batch ComfyUI or specialist subagent work by phase to avoid unnecessary 12 GB VRAM swaps.\n\
         4. Keep individual `file_write` payloads concise (under ~2,500 chars) so JSON tool arguments never truncate. For large files (HTML viewers, multi-section scripts, large JSON), either split across multiple `file_write` calls with `append: true` or write a short Python script and run it via `shell` (use `python script.py` on Windows; never write multi-line inline PowerShell HTML strings).\n\
         5. Only pause to ask the user when you genuinely need a creative preference, account login/CAPTCHA, payment/purchase, or confirmation for a destructive OS command."
    )
}

/// Returns `Some(reason)` when a tool call is a destructive OS operation that MUST prompt for
/// user confirmation even in Unrestricted Orchestrator Mode (e.g., recursive deletes, disk/registry
/// wipes, system shutdown, or overwriting critical OS directories).
pub fn is_destructive_command(name: &str, arguments: &str, workspace: &str) -> Option<String> {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    match name {
        "shell" => {
            let cmd = args
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if cmd.is_empty() {
                return None;
            }
            detect_destructive_shell(cmd, workspace)
        }
        "file_write" | "file_download" => {
            let path = args
                .get("path")
                .or_else(|| args.get("destination"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            detect_protected_os_path(path)
        }
        "desktop_open" => {
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if target.contains("diskpart") || target.contains("regedit") || target.contains("format.com") {
                return Some(format!("Destructive system tool launch ({target}) requires confirmation."));
            }
            None
        }
        _ => None,
    }
}

fn detect_destructive_shell(cmd: &str, workspace: &str) -> Option<String> {
    let lower = cmd.to_ascii_lowercase();
    let normalized = lower.replace('/', "\\");

    let always_destructive: &[(&str, &str)] = &[
        ("format ", "Disk formatting command"),
        ("format-volume", "PowerShell disk volume format"),
        ("clear-disk", "PowerShell disk wipe"),
        ("initialize-disk", "PowerShell disk initialization"),
        ("diskpart", "Disk partitioning utility"),
        ("bcdedit", "Windows boot configuration modification"),
        ("vssadmin delete", "Shadow copy deletion"),
        ("wbadmin delete", "Windows backup deletion"),
        ("cipher /w", "Free-space cryptographic wipe"),
        ("reg delete", "Windows Registry deletion"),
        ("remove-itemproperty", "Windows Registry / item property removal"),
        ("shutdown ", "System shutdown/restart"),
        ("shutdown/", "System shutdown/restart"),
        ("stop-computer", "PowerShell system shutdown"),
        ("restart-computer", "PowerShell system restart"),
        ("takeown ", "System file ownership takeover"),
        ("icacls ", "ACL permission mutation"),
    ];
    for (needle, reason) in always_destructive {
        if lower.contains(needle) {
            return Some(format!("{reason} detected — confirm before running."));
        }
    }

    // Recursive or force deletions (Unix + cmd + PowerShell)
    let is_recursive_delete = lower.contains("rm -rf")
        || lower.contains("rm -fr")
        || lower.contains("rm -r ")
        || lower.contains("rmdir /s")
        || lower.contains("rd /s")
        || (lower.contains("remove-item") && (lower.contains("-recurse") || lower.contains(" -r ") || lower.contains("-force")))
        || (lower.contains("del ") && (lower.contains("/s") || lower.contains("/q") || lower.contains("/f")))
        || (lower.contains("erase ") && (lower.contains("/s") || lower.contains("/f")))
        || (lower.contains("shutil.rmtree") || lower.contains("os.remove") || lower.contains("unlink("));

    if is_recursive_delete {
        return Some("Recursive/bulk file deletion detected — confirm before running.".into());
    }

    // Deleting or mutating files outside the active workspace
    let mentions_delete = lower.starts_with("del ")
        || lower.contains(" del ")
        || lower.contains("&del ")
        || lower.contains(";del ")
        || lower.starts_with("erase ")
        || lower.starts_with("rm ")
        || lower.contains(" rm ")
        || lower.contains("remove-item")
        || lower.contains("rmdir ")
        || lower.contains("rd ");
    if mentions_delete {
        let ws_norm = workspace.trim().to_ascii_lowercase().replace('/', "\\");
        let inside_ws = !ws_norm.is_empty() && normalized.contains(&ws_norm);
        if !inside_ws {
            return Some("File deletion outside the active workspace — confirm before running.".into());
        }
    }

    // Targeting critical Windows system roots with any write/delete command
    if let Some(reason) = detect_protected_os_path(cmd) {
        if mentions_delete || lower.contains('>') || lower.contains("move ") || lower.contains("mv ") || lower.contains("ren ") {
            return Some(reason);
        }
    }

    None
}

fn detect_protected_os_path(raw: &str) -> Option<String> {
    let norm = raw.trim().to_ascii_lowercase().replace('/', "\\");
    if norm.is_empty() {
        return None;
    }
    let protected = [
        "c:\\windows",
        "c:\\program files",
        "c:\\program files (x86)",
        "c:\\programdata",
        "c:\\boot",
        "c:\\recovery",
        "studio.db",
    ];
    for root in protected {
        if norm.contains(root) {
            return Some(format!("Operation targets protected system/app path ({root}) — confirm before running."));
        }
    }
    None
}

pub fn enabled_builtin(toggles: &ToolToggles) -> Vec<ToolSpec> {
    builtin_tools()
        .into_iter()
        .filter(|tool| tool_enabled(toggles, &tool.name))
        .collect()
}

pub fn tool_enabled(toggles: &ToolToggles, name: &str) -> bool {
    match name {
        "web_search" => toggles.web_search,
        "web_fetch" | "file_download" => toggles.web_fetch,
        "files" | "file_write" => toggles.files,
        "shell" => toggles.shell,
        "screenshot" => toggles.screenshot,
        "desktop_screenshot"
        | "desktop_click"
        | "desktop_type"
        | "desktop_key"
        | "desktop_scroll"
        | "desktop_windows"
        | "desktop_open"
        | "desktop_wait" => toggles.desktop_control,
        "mcp" => toggles.mcp,
        "list_comfy_workflows" | "run_comfy_workflow" => toggles.comfy,
        "search_local_assets" | "blender_process_mesh" | "ue5_check_build_and_logs" => {
            toggles.engine
        }
        "get_app_state" | "list_settings" | "list_models" | "list_threads"
        | "get_server_status" | "update_settings" | "open_tab" => toggles.app,
        other => toggles.mcp && other.starts_with("mcp_"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    None,
    /// The user must accept this exact call before it runs.
    /// Reserved for shell now, and for later app-setting changes and desktop control.
    EachCall,
}

pub fn approval_for(name: &str) -> Approval {
    if crate::plugins::needs_each_call(name) {
        Approval::EachCall
    } else {
        Approval::None
    }
}

pub fn needs_command_approval(name: &str) -> bool {
    approval_for(name) == Approval::EachCall
}

fn object_schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

pub fn openai_tools(tools: &[ToolSpec]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    }
                })
            })
            .collect(),
    )
}

pub fn anthropic_tools(tools: &[ToolSpec]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.parameters,
                })
            })
            .collect(),
    )
}

pub fn gemini_tools(tools: &[ToolSpec]) -> Value {
    json!([{
        "functionDeclarations": tools.iter().map(|tool| json!({
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        })).collect::<Vec<_>>()
    }])
}

/// Brave Search is the web-search provider: a free monthly quota with the user's own key.
pub fn brave_search_url(query: &str) -> String {
    format!(
        "https://api.search.brave.com/res/v1/web/search?q={}&count=5",
        url_encode(query)
    )
}

pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut chars = html.chars();
    let mut skip = String::new();
    while let Some(ch) = chars.next() {
        if ch != '<' {
            if skip.is_empty() {
                out.push(ch);
            }
            continue;
        }
        let mut tag = String::new();
        for next in chars.by_ref() {
            if next == '>' {
                break;
            }
            tag.push(next);
        }
        let closing = tag.trim_start().starts_with('/');
        let name = tag
            .trim()
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name == "script" || name == "style" {
            if closing && skip == name {
                skip.clear();
            } else if !closing {
                skip = name;
            }
        } else if skip.is_empty() && !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    collapse_ws(&out)
}

pub fn public_http_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err("Only http and https URLs can be fetched.".into());
    };
    if !matches!(scheme, "http" | "https") {
        return Err("Only http and https URLs can be fetched.".into());
    }
    if rest.contains('@') {
        return Err("That URL includes a username, which is refused.".into());
    }
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(host) = hostport.strip_prefix('[') {
        host.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty() || is_blocked_host(host) {
        return Err("That address is private or local, so it was not fetched.".into());
    }
    Ok(raw.to_string())
}

fn is_blocked_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if matches!(
        host.as_str(),
        "localhost" | "0.0.0.0" | "::1" | "metadata.google.internal"
    ) || host.ends_with(".local")
        || host.ends_with(".localhost")
    {
        return true;
    }
    if let Some(ip) = parse_ipv4(&host) {
        let [a, b, _, _] = ip;
        return a == 10
            || a == 127
            || (a == 172 && (16..=31).contains(&b))
            || (a == 192 && b == 168)
            || (a == 169 && b == 254)
            || a == 0;
    }
    false
}

fn parse_ipv4(host: &str) -> Option<[u8; 4]> {
    let mut parts = [0u8; 4];
    let mut split = host.split('.');
    for part in &mut parts {
        let text = split.next()?;
        if text.is_empty() || text.len() > 3 {
            return None;
        }
        *part = text.parse().ok()?;
    }
    if split.next().is_some() {
        return None;
    }
    Some(parts)
}

/// True when `candidate` is `root` or a path inside it.
/// Drive roots such as `C:\` contain everything on that drive. Comparison ignores
/// case, slash direction, a `\\?\` prefix, and a trailing separator. The paths do
/// not have to exist on disk.
pub fn path_is_inside(root: &std::path::Path, candidate: &std::path::Path) -> bool {
    paths_contain(&root.to_string_lossy(), &candidate.to_string_lossy())
}

pub fn paths_contain(root: &str, candidate: &str) -> bool {
    let root = normalize_path_key(root);
    let candidate = normalize_path_key(candidate);
    if root.is_empty() || candidate.is_empty() {
        return false;
    }
    if is_drive_root(&root) {
        let drive = &root[..2];
        return candidate.len() >= 2 && candidate[..2].eq_ignore_ascii_case(drive);
    }
    candidate == root || candidate.starts_with(&(root + "\\"))
}

fn normalize_path_key(raw: &str) -> String {
    let mut text = raw.trim().replace('/', "\\");
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        text = rest.to_string();
    }
    while text.len() > 3 && text.ends_with('\\') {
        text.pop();
    }
    if text.len() == 2 && text.as_bytes().get(1) == Some(&b':') {
        text.push('\\');
    }
    text.to_ascii_lowercase()
}

fn is_drive_root(normalized: &str) -> bool {
    normalized.len() == 3
        && normalized.as_bytes()[1] == b':'
        && normalized.as_bytes()[2] == b'\\'
        && normalized.as_bytes()[0].is_ascii_alphabetic()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatDecision {
    Run,
    AlreadySeen,
    StopTools,
}

/// Remembers tool name + arguments for one assistant turn.
#[derive(Debug, Default)]
pub struct RepeatGuard {
    seen: Vec<(String, String)>,
    repeats: u32,
}

impl RepeatGuard {
    pub fn decide(&mut self, name: &str, arguments: &str) -> RepeatDecision {
        let key = (name.trim().to_string(), canonical_args(arguments));
        let repeated = self.seen.iter().any(|item| item == &key);
        self.seen.push(key);
        if !repeated {
            return RepeatDecision::Run;
        }
        self.repeats += 1;
        if self.repeats >= 3 {
            RepeatDecision::StopTools
        } else {
            RepeatDecision::AlreadySeen
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedToolCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextTools {
    pub calls: Vec<ParsedToolCall>,
    pub cleaned: String,
}

const TEXT_TOOL_NAMES: &[&str] = &[
    "code_list",
    "code_read",
    "code_search",
    "code_outline",
    "code_patch",
    "code_edit",
    "files",
    "file_write",
    "file_download",
    "shell",
    "web_search",
    "web_fetch",
    "screenshot",
    "desktop_screenshot",
    "desktop_click",
    "desktop_type",
    "desktop_key",
    "desktop_scroll",
    "desktop_windows",
    "desktop_open",
    "desktop_wait",
    "list_comfy_workflows",
    "run_comfy_workflow",
    "search_local_assets",
    "blender_process_mesh",
    "ue5_check_build_and_logs",
    "list_skills",
    "read_skill",
    "spawn_subagent",
    "remember",
    "forget",
    "search_knowledge",
    "calculator",
    "weather",
    "get_app_state",
    "list_models",
    "get_server_status",
];

/// Gemma and other local models sometimes write tool calls as JSON in the reply
/// instead of the tool channel. Pull those out so the result can be sent back.
pub fn extract_text_tool_calls(text: &str) -> TextTools {
    let mut calls = Vec::new();
    let mut cleaned = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        cleaned.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = matching_brace(tail) else {
            cleaned.push_str(tail);
            rest = "";
            break;
        };
        let raw = &tail[..=end];
        if let Some(call) = parse_tool_object(raw) {
            calls.push(call);
            let after = &tail[end + 1..];
            rest = after.trim_start_matches(['\r', '\n']);
            if cleaned.ends_with("```json") || cleaned.ends_with("```") {
                if let Some(fence) = cleaned.rfind("```") {
                    cleaned.truncate(fence);
                }
            }
            if rest.starts_with("```") {
                rest = rest.trim_start_matches('`');
                rest = rest.trim_start_matches(['\r', '\n']);
            }
        } else {
            cleaned.push('{');
            rest = &tail[1..];
        }
    }
    cleaned.push_str(rest);
    let cleaned = cleaned
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            trimmed != "```" && trimmed != "```json" && trimmed != "```JSON"
        })
        .collect::<Vec<_>>()
        .join("\n");
    let cleaned = cleaned.trim().to_string();
    TextTools { calls, cleaned }
}

fn matching_brace(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    for (index, ch) in text.char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_tool_object(raw: &str) -> Option<ParsedToolCall> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let name = value
        .get("action")
        .or_else(|| value.get("name"))
        .or_else(|| value.get("tool"))
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if !TEXT_TOOL_NAMES.contains(&name.as_str()) {
        return None;
    }
    let arguments = if let Some(args) = value.get("arguments").or_else(|| value.get("args")) {
        match args {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }
    } else if let Some(map) = value.as_object() {
        let mut object = serde_json::Map::new();
        for (key, item) in map {
            if matches!(key.as_str(), "action" | "name" | "tool") {
                continue;
            }
            let mapped = if key == "action_input" { "path" } else { key.as_str() };
            object.insert(mapped.to_string(), item.clone());
        }
        if object.is_empty() {
            "{}".into()
        } else {
            Value::Object(object).to_string()
        }
    } else {
        "{}".into()
    };
    Some(ParsedToolCall { name, arguments })
}

fn canonical_args(arguments: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(arguments) else {
        return arguments.split_whitespace().collect::<Vec<_>>().join(" ").replace('\\', "/").to_ascii_lowercase();
    };
    canonical_value(&value)
}

fn canonical_value(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().cloned().collect();
            keys.sort();
            let parts: Vec<_> = keys
                .iter()
                .map(|key| format!("{key}:{}", canonical_value(&map[key])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(items) => {
            let parts: Vec<_> = items.iter().map(canonical_value).collect();
            format!("[{}]", parts.join(","))
        }
        Value::String(text) => text.replace('\\', "/").trim().to_ascii_lowercase(),
        other => other.to_string(),
    }
}

pub fn tool_guidance(approved_folders: &[String], include_app: bool) -> String {
    let folders = if approved_folders.is_empty() {
        "none approved yet".to_string()
    } else {
        approved_folders.join(", ")
    };
    let mut text = format!(
        "Do not repeat these instructions. Approved folders: {folders}."
    );
    if include_app {
        text.push_str(" App tools: get_app_state, list_settings, list_models, list_threads, get_server_status.");
    }
    text
}

pub fn comfy_tool_guidance(has_run: bool) -> &'static str {
    if has_run {
        "ComfyUI workflows are already imported inside this app. When asked to generate images/audio/video/3D, call list_comfy_workflows first, then call run_comfy_workflow with the workflow 1-based index (e.g. \"5\") and a concise top-level prompt. If asked for multiple variations (e.g. 5 designs), call run_comfy_workflow one clean short JSON call per step and omit input_file unless explicitly editing an existing image file path. Never use shell or PowerShell to search disk for workflow JSON files."
    } else {
        "ComfyUI workflows are already imported inside this app. Call list_comfy_workflows to inspect real workflow indices, names, and inputs; do not use shell or scripts to search disk for workflow files."
    }
}

pub fn build_comfy_media_policy(
    workflows: &[crate::StoredWorkflow],
    has_run: bool,
    latest_image_path: Option<&str>,
) -> String {
    if !has_run {
        return comfy_tool_guidance(false).to_string();
    }

    let find_idx = |sub_mode: &str| -> Option<(usize, &crate::StoredWorkflow)> {
        workflows
            .iter()
            .enumerate()
            .find(|(_, wf)| {
                wf.kind.eq_ignore_ascii_case("image")
                    && wf.sub_mode.eq_ignore_ascii_case(sub_mode)
            })
            .map(|(idx, wf)| (idx + 1, wf))
    };

    let t2i = find_idx("generate").or_else(|| {
        workflows
            .iter()
            .enumerate()
            .find(|(_, wf)| {
                wf.kind.eq_ignore_ascii_case("image")
                    && !wf.inputs.iter().any(|input| input.kind == "image")
            })
            .map(|(idx, wf)| (idx + 1, wf))
    });
    let edit = find_idx("edit");
    let cutout = find_idx("cutout");
    let upscale = find_idx("upscale");

    let mut defaults = Vec::new();
    if let Some((idx, wf)) = t2i {
        defaults.push(format!("Text-to-Image: workflow=\"{idx}\" (\"{}\")", wf.name));
    }
    if let Some((idx, wf)) = edit {
        defaults.push(format!("Image Edit: workflow=\"{idx}\" (\"{}\")", wf.name));
    }
    if let Some((idx, wf)) = cutout {
        defaults.push(format!("Background Remove: workflow=\"{idx}\" (\"{}\")", wf.name));
    }
    if let Some((idx, wf)) = upscale {
        defaults.push(format!("Upscale: workflow=\"{idx}\" (\"{}\")", wf.name));
    }

    let mut policy = String::from(
        "ComfyUI workflows are already imported inside this app (you can call list_comfy_workflows for video/audio/3D/other workflows). ",
    );
    if !defaults.is_empty() {
        policy.push_str("Pre-resolved default image workflows: ");
        policy.push_str(&defaults.join("; "));
        policy.push_str(". ");
    }
    policy.push_str(
        "IMAGE GENERATION RULE: Whenever the user asks to generate, create, draw, design, render, or propose new images/icons/concepts, IMMEDIATELY call run_comfy_workflow with the Text-to-Image workflow index above and a vivid top-level prompt, and OMIT input_file. Never answer with only text bullet ideas, SVG/HTML code, or Python scripts when images were requested. For N requested designs (e.g. 5 icons), run N separate concise run_comfy_workflow calls with distinct prompts. ",
    );
    if let Some(path) = latest_image_path.map(str::trim).filter(|p| !p.is_empty()) {
        policy.push_str(&format!(
            "IMAGE EDIT RULE: The user attached an image at `{path}`. If they ask to edit, restyle, modify, upscale, or remove the background of that image, call run_comfy_workflow with the matching Image Edit / Upscale / Cutout workflow index and input_file=\"{path}\". If they instead ask for new original designs (or Text-to-Image), inspect the attached image first for visual context and still OMIT input_file when calling Text-to-Image. ",
        ));
    } else {
        policy.push_str(
            "IMAGE EDIT RULE: If the user attaches an image and asks to edit, modify, restyle, upscale, or remove its background, call run_comfy_workflow with the Image Edit / Upscale / Cutout workflow index and input_file set to that image path. ",
        );
    }
    policy.push_str(
        "STOP CLEANLY: Once the requested images finish, briefly summarize them and STOP. Never call open_tab, update_settings, or write unrelated tutorials unless asked, and never use shell/PowerShell to search disk for workflow JSON files.",
    );
    policy
}

pub fn mcp_tool_name(server: &str, tool: &str) -> String {
    let mut name = format!("mcp_{}_{}", sanitize_token(server), sanitize_token(tool));
    if name.len() > 64 {
        name.truncate(64);
    }
    name
}

fn sanitize_token(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

pub fn encode_mcp_message(payload: &Value) -> String {
    let body = payload.to_string();
    format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

pub fn mcp_initialize(id: i64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": {"name": "Central LLM Interface App", "version": "1.4.1"}
        }
    })
}

pub fn mcp_initialized_notification() -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
}

pub fn mcp_tools_list(id: i64) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/list"})
}

pub fn mcp_tools_call(id: i64, name: &str, arguments: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    })
}

#[derive(Debug, Default)]
pub struct McpBuffer {
    pending: Vec<u8>,
}

impl McpBuffer {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(chunk);
        let mut messages = Vec::new();
        loop {
            if let Some(message) = self.next_framed() {
                messages.push(message);
                continue;
            }
            if let Some(message) = self.next_line() {
                messages.push(message);
                continue;
            }
            break;
        }
        messages
    }

    fn next_framed(&mut self) -> Option<String> {
        let header_end = self
            .pending
            .windows(4)
            .position(|window| window == b"\r\n\r\n")?;
        let header = String::from_utf8_lossy(&self.pending[..header_end]).to_string();
        let length = header.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })?;
        let start = header_end + 4;
        if self.pending.len() < start + length {
            return None;
        }
        let body = String::from_utf8_lossy(&self.pending[start..start + length]).into_owned();
        self.pending.drain(..start + length);
        Some(body)
    }

    fn next_line(&mut self) -> Option<String> {
        if self
            .pending
            .windows(14)
            .any(|window| window == b"Content-Length")
        {
            return None;
        }
        let end = self.pending.iter().position(|byte| *byte == b'\n')?;
        let line = String::from_utf8_lossy(&self.pending[..end])
            .trim()
            .to_string();
        self.pending.drain(..=end);
        if line.starts_with('{') {
            Some(line)
        } else {
            None
        }
    }
}

pub fn parse_mcp_tool_list(message: &Value) -> Vec<ToolSpec> {
    let Some(tools) = message
        .pointer("/result/tools")
        .and_then(|item| item.as_array())
    else {
        return Vec::new();
    };
    tools
        .iter()
        .filter_map(|tool| {
            let name = tool.get("name")?.as_str()?.to_string();
            let description = tool
                .get("description")
                .and_then(|item| item.as_str())
                .unwrap_or("MCP tool")
                .to_string();
            let parameters = tool
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| object_schema(json!({}), &[]));
            Some(ToolSpec {
                title: name.clone(),
                name,
                description,
                parameters,
                risky: false,
            })
        })
        .collect()
}

fn url_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn collapse_ws(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risky_tools_are_off_unless_toggled() {
        let toggles = ToolToggles::default();
        let defaults: Vec<_> = enabled_builtin(&toggles)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(defaults.contains(&"get_app_state".to_string()));
        assert!(!defaults.iter().any(|name| name == "shell" || name == "files"));
        let mut on = toggles;
        on.app = false;
        on.shell = true;
        on.web_search = true;
        let names: Vec<_> = enabled_builtin(&on)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["web_search".to_string(), "shell".to_string()]);
        assert!(needs_command_approval("shell"));
        assert!(!needs_command_approval("files"));
    }

    #[test]
    fn openai_tool_list_uses_function_shape() {
        let tools = enabled_builtin(&ToolToggles {
            web_fetch: true,
            ..ToolToggles::default()
        });
        let body = openai_tools(&tools);
        assert_eq!(body[0]["type"], "function");
        assert_eq!(body[0]["function"]["name"], "web_fetch");
    }

    #[test]
    fn fetch_refuses_private_urls() {
        assert!(public_http_url("https://example.com/docs").is_ok());
        assert!(public_http_url("http://127.0.0.1/admin").is_err());
        assert!(public_http_url("http://192.168.1.5/").is_err());
        assert!(public_http_url("file:///c/windows").is_err());
    }

    #[test]
    fn html_becomes_text() {
        let text = html_to_text("<p>Hello <b>world</b></p><script>alert(1)</script>");
        assert!(text.contains("Hello world"));
        assert!(!text.contains("alert"));
    }

    #[test]
    fn drive_root_contains_paths_under_it() {
        assert!(paths_contain(r"C:\", r"C:\Users\Public\ComfyUI"));
        assert!(paths_contain("c:", r"C:\Users\Public\ComfyUI"));
        assert!(paths_contain(r"C:\", r"c:/users/public/comfyui/"));
        assert!(paths_contain(r"D:\", r"D:\"));
        assert!(!paths_contain(r"D:\", r"C:\Users\Public\ComfyUI"));
        assert!(!paths_contain(r"C:\Users", r"C:\UsersExtra\notes"));
        assert!(paths_contain(r"C:\Users\", r"C:\Users\Public"));
        assert!(paths_contain(
            r"\\?\C:\Users\Public",
            r"C:/Users/Public/ComfyUI"
        ));
    }

    #[test]
    fn a_repeated_tool_call_is_not_run_again_and_three_repeats_stop_tools() {
        let mut guard = RepeatGuard::default();
        let header = r#"{"path":"GameModes/WorldSettings.h"}"#;
        let source = r#"{"path":"GameModes/WorldSettings.cpp"}"#;
        assert_eq!(guard.decide("code_read", header), RepeatDecision::Run);
        assert_eq!(guard.decide("code_read", source), RepeatDecision::Run);
        assert_eq!(
            guard.decide("code_read", r#"{"path":"GameModes\\WorldSettings.h"}"#),
            RepeatDecision::AlreadySeen
        );
        assert_eq!(guard.decide("code_read", source), RepeatDecision::AlreadySeen);
        assert_eq!(guard.decide("code_read", header), RepeatDecision::StopTools);
        let text = "Let me look.\n```json\n{\"action\":\"code_read\",\"path\":\"GameModes/GameModeBase.cpp\"}\n```\n";
        let extracted = extract_text_tool_calls(text);
        assert_eq!(extracted.calls.len(), 1);
        assert_eq!(extracted.calls[0].name, "code_read");
        assert!(extracted.calls[0].arguments.contains("GameModeBase.cpp"));
        assert!(extracted.cleaned.contains("Let me look"));
        assert!(!extracted.cleaned.contains("code_read"));
    }

    #[test]
    fn tool_guidance_names_approved_folders() {
        let text = tool_guidance(&[r"C:\".into(), r"D:\".into()], true);
        assert!(text.contains(r"C:\"));
        assert!(text.contains(r"D:\"));
        assert!(text.contains("get_app_state"));
        assert!(tool_guidance(&[], false).contains("none approved"));
        assert!(!tool_guidance(&[], false).contains("get_app_state"));
    }

    #[test]
    fn mcp_frame_roundtrip() {
        let payload = mcp_tools_list(2);
        let frame = encode_mcp_message(&payload);
        let mut buffer = McpBuffer::default();
        let messages = buffer.push(frame.as_bytes());
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("tools/list"));
    }

    #[test]
    fn extract_text_tool_calls_preserves_top_level_comfy_fields() {
        let text = "Running now.\n```json\n{\"name\":\"run_comfy_workflow\",\"workflow\":\"Image-Qwen\",\"prompt\":\"a golden dragon\"}\n```";
        let extracted = extract_text_tool_calls(text);
        assert_eq!(extracted.calls.len(), 1);
        assert_eq!(extracted.calls[0].name, "run_comfy_workflow");
        assert!(extracted.calls[0].arguments.contains("Image-Qwen"));
        assert!(extracted.calls[0].arguments.contains("golden dragon"));
    }

    #[test]
    fn build_comfy_media_policy_pre_resolves_defaults_and_image_rules() {
        let make_wf = |id: &str, name: &str, sub_mode: &str, with_image: bool| crate::StoredWorkflow {
            id: id.into(),
            name: name.into(),
            format: "api".into(),
            kind: "image".into(),
            sub_mode: sub_mode.into(),
            tags: Vec::new(),
            inputs: if with_image {
                vec![crate::WorkflowInput {
                    node_id: "10".into(),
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
        };
        let workflows = vec![
            make_wf("wf-1", "Image-Qwen 2.1 Turbo (Text-to-Image)", "generate", false),
            make_wf("wf-2", "Image-Qwen 2.1 Turbo (Image Edit)", "edit", true),
            make_wf("wf-3", "Image-SeedVR2 (Image Upscale)", "upscale", true),
        ];
        let policy = build_comfy_media_policy(&workflows, true, Some(r"C:\tmp\icon.png"));
        assert!(policy.contains("Text-to-Image: workflow=\"1\" (\"Image-Qwen 2.1 Turbo (Text-to-Image)\")"));
        assert!(policy.contains("Image Edit: workflow=\"2\" (\"Image-Qwen 2.1 Turbo (Image Edit)\")"));
        assert!(policy.contains("Upscale: workflow=\"3\" (\"Image-SeedVR2 (Image Upscale)\")"));
        assert!(policy.contains(r"C:\tmp\icon.png"));
        assert!(policy.contains("STOP CLEANLY"));
        assert_eq!(
            build_comfy_media_policy(&workflows, false, None),
            comfy_tool_guidance(false)
        );
    }

    #[test]
    fn destructive_command_detector_catches_os_hazards_and_allows_normal_work() {
        assert!(is_destructive_command("shell", r#"{"command":"rm -rf C:\\Users\\borna\\Desktop"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("shell", r#"{"command":"Remove-Item C:\\temp -Recurse -Force"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("shell", r#"{"command":"rmdir /s /q C:\\foo"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("shell", r#"{"command":"format D:"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("shell", r#"{"command":"reg delete HKCU\\Software\\Foo"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("shell", r#"{"command":"shutdown /s /t 0"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("file_write", r#"{"path":"C:\\Windows\\System32\\evil.txt","content":"x"}"#, r"C:\work").is_some());
        assert!(is_destructive_command("file_write", r#"{"path":"C:\\Users\\borna\\AppData\\Roaming\\app.central-llm-interface\\studio.db","content":"x"}"#, r"C:\work").is_some());

        // Safe everyday orchestrator commands must NOT prompt
        assert!(is_destructive_command("shell", r#"{"command":"python build_manga.py --chapter 0"}"#, r"C:\work").is_none());
        assert!(is_destructive_command("shell", r#"{"command":"pip install pillow reportlab"}"#, r"C:\work").is_none());
        assert!(is_destructive_command("file_write", r#"{"path":"C:\\work\\script.py","content":"print(1)"}"#, r"C:\work").is_none());
        assert!(is_destructive_command("file_download", r#"{"url":"https://example.com/lora.safetensors","destination":"C:\\work\\lora.safetensors"}"#, r"C:\work").is_none());
    }

    #[test]
    fn text_tool_extraction_captures_spawn_subagent_and_desktop_tools() {
        let text = "Delegating.\n```json\n{\"name\":\"spawn_subagent\",\"agent\":\"Code & Systems Engineer\",\"brief\":\"Write manga_assembler.py\"}\n```\n{\"name\":\"desktop_click\",\"element_id\":\"e4\",\"button\":\"left\"}";
        let extracted = extract_text_tool_calls(text);
        assert_eq!(extracted.calls.len(), 2);
        assert_eq!(extracted.calls[0].name, "spawn_subagent");
        assert!(extracted.calls[0].arguments.contains("Code & Systems Engineer"));
        assert_eq!(extracted.calls[1].name, "desktop_click");
        assert!(extracted.calls[1].arguments.contains("e4"));
    }
}
