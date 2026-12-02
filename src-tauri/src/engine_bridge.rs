//! Engine Bridge health checks (ComfyUI, Blender 5.3 / blender-mcp, UE 5.8 / unreal-mcp)
//! and 1-click Knowledge Base mount presets for verified local studio folders.

use std::collections::BTreeSet;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use central_llm_core::{new_id, KbCollection};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::helpers::embed_texts;
use crate::studio::{collect_files_capped, read_chunks};
use crate::AppState;

pub const BLENDER_EXE_PATH: &str = r"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe";
pub const UE58_ROOT_PATH: &str = r"C:\Program Files\Epic Games\UE_5.8";
pub const UE58_BUILD_BAT_PATH: &str =
    r"C:\Program Files\Epic Games\UE_5.8\Engine\Build\BatchFiles\Build.bat";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineNodeStatus {
    pub id: String,
    pub label: String,
    pub installed: bool,
    pub live: bool,
    pub detail: String,
    pub endpoint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineBridgeStatus {
    pub comfy: EngineNodeStatus,
    pub blender: EngineNodeStatus,
    pub ue5: EngineNodeStatus,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KbPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: String,
    pub exists: bool,
    pub mounted: bool,
    pub collection_id: String,
    pub chunk_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MountPresetResult {
    pub preset_id: String,
    pub collection_id: String,
    pub name: String,
    pub files_indexed: usize,
    pub chunks_indexed: usize,
    pub attached_to_chat: bool,
}

struct PresetSpec {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    path: &'static str,
    hide_if_missing: bool,
}

const STUDIO_KB_PRESETS: &[PresetSpec] = &[
    PresetSpec {
        id: "johno-fps-notes",
        name: "JOHNO FPS Notes & Planning",
        description: "GDDs, poly-count guides, and optimization notes",
        path: r"D:\JOHNO FPS VIDEO GAME PROJECT\GAME NOTES & PLANNING",
        hide_if_missing: false,
    },
    PresetSpec {
        id: "rpg-backup-rules",
        name: "RPG Logic & Architecture Rules",
        description: "Core RPG systems, rules, and design documentation",
        path: r"D:\RPG GAME - BACKUP LOGIC AND RULES",
        hide_if_missing: false,
    },
    PresetSpec {
        id: "blender-kb",
        name: "Blender 5.3 Knowledge Base",
        description: "Blender 5.3 Python API examples and RST docs (up to 200 files)",
        path: r"C:\Users\borna\agent-workspace\BLENDER-knowledge-base",
        hide_if_missing: false,
    },
    PresetSpec {
        id: "ue5-kb",
        name: "UE 5.8 Knowledge Base",
        description: "Unreal Engine 5 offline docs & C++ headers (up to 200 files)",
        path: r"C:\Users\borna\agent-workspace\UE5-knowledge-base",
        hide_if_missing: false,
    },
    PresetSpec {
        id: "ue5-info-d",
        name: "UE5 & Blender Info (D:)",
        description: "Local UE5 & Blender notes on D: drive",
        path: r"D:\UE5 & Blender INFO",
        hide_if_missing: true,
    },
];

pub fn is_process_running(image_name: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let filter = format!("IMAGENAME eq {image_name}");
        let mut cmd = Command::new("tasklist");
        cmd.args(["/FI", &filter, "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW);
        let Ok(out) = cmd.output() else {
            return false;
        };
        let stdout = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        stdout.contains(&image_name.to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        let _ = image_name;
        false
    }
}

fn tcp_alive(addr: &str, timeout_ms: u64) -> bool {
    let Ok(parsed) = addr.parse::<SocketAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&parsed, Duration::from_millis(timeout_ms)).is_ok()
}

#[tauri::command]
pub async fn engine_bridge_status(app: AppHandle) -> Result<EngineBridgeStatus, String> {
    let state = app.state::<AppState>();
    let settings = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?
        .get_settings()
        .map_err(|e| e.to_string())?;

    // 1. ComfyUI status
    let comfy_endpoint = format!("http://{}:{}", settings.comfy_host, settings.comfy_port);
    let comfy_installed = Path::new(&settings.comfy_path).exists();
    let comfy_live = state
        .client
        .get(format!("{comfy_endpoint}/system_stats"))
        .timeout(Duration::from_millis(800))
        .send()
        .await
        .map(|resp| resp.status().is_success())
        .unwrap_or(false);
    let comfy = EngineNodeStatus {
        id: "comfy".into(),
        label: "ComfyUI".into(),
        installed: comfy_installed || comfy_live,
        live: comfy_live,
        detail: if comfy_live {
            format!("Online on :{}", settings.comfy_port)
        } else if comfy_installed {
            "Installed (offline)".into()
        } else {
            "Offline".into()
        },
        endpoint: comfy_endpoint,
    };

    // 2. Blender 5.3 + blender-mcp socket (:9876)
    let blender_installed = Path::new(BLENDER_EXE_PATH).is_file();
    let blender_mcp_configured = settings
        .mcp_servers
        .iter()
        .any(|s| s.enabled && s.name.to_ascii_lowercase().contains("blender"));
    let blender_socket_live = tokio::task::spawn_blocking(|| tcp_alive("127.0.0.1:9876", 250))
        .await
        .unwrap_or(false);
    let blender = EngineNodeStatus {
        id: "blender".into(),
        label: "Blender 5.3".into(),
        installed: blender_installed,
        live: blender_socket_live,
        detail: if blender_socket_live {
            "blender-mcp live (:9876)".into()
        } else if blender_installed && blender_mcp_configured {
            "CLI ready · MCP configured".into()
        } else if blender_installed {
            "Headless CLI ready".into()
        } else {
            "Not detected".into()
        },
        endpoint: "127.0.0.1:9876".into(),
    };

    // 3. UE 5.8 + unreal-mcp (:8000/mcp) + UnrealEditor.exe check
    let ue5_installed = Path::new(UE58_ROOT_PATH).is_dir();
    let ue5_mcp_url = settings
        .mcp_servers
        .iter()
        .find(|s| s.enabled && s.name.to_ascii_lowercase().contains("unreal") && !s.url.is_empty())
        .map(|s| s.url.clone())
        .unwrap_or_else(|| "http://127.0.0.1:8000/mcp".into());
    let ue5_mcp_live = state
        .client
        .get(&ue5_mcp_url)
        .timeout(Duration::from_millis(500))
        .send()
        .await
        .is_ok();
    let ue5_editor_open =
        tokio::task::spawn_blocking(|| is_process_running("UnrealEditor.exe"))
            .await
            .unwrap_or(false);
    let ue5_live = ue5_mcp_live || ue5_editor_open;
    let ue5 = EngineNodeStatus {
        id: "ue5".into(),
        label: "UE 5.8".into(),
        installed: ue5_installed,
        live: ue5_live,
        detail: if ue5_mcp_live && ue5_editor_open {
            "Editor + unreal-mcp live".into()
        } else if ue5_mcp_live {
            "unreal-mcp live (:8000)".into()
        } else if ue5_editor_open {
            "Editor running (Live Coding)".into()
        } else if ue5_installed {
            "UE 5.8 + UBT ready".into()
        } else {
            "Not detected".into()
        },
        endpoint: ue5_mcp_url,
    };

    Ok(EngineBridgeStatus {
        comfy,
        blender,
        ue5,
        checked_at: central_llm_core::now_stamp(),
    })
}

#[tauri::command]
pub fn list_kb_presets(app: AppHandle) -> Result<Vec<KbPreset>, String> {
    let state = app.state::<AppState>();
    let store = state
        .store
        .lock()
        .map_err(|_| "The database is busy.".to_string())?;
    let collections = store.list_collections().unwrap_or_default();
    let mut presets = Vec::new();
    for spec in STUDIO_KB_PRESETS {
        let exists = Path::new(spec.path).exists();
        if !exists && spec.hide_if_missing {
            continue;
        }
        let target_norm = spec.path.to_ascii_lowercase();
        let matched = collections.iter().find(|col| {
            col.id == format!("preset-{}", spec.id)
                || col.name.eq_ignore_ascii_case(spec.name)
                || col
                    .watched_paths
                    .iter()
                    .any(|p| p.to_ascii_lowercase() == target_norm)
        });
        let (mounted, collection_id, chunk_count) = if let Some(col) = matched {
            let count = store
                .list_chunks(&col.id)
                .map(|rows| rows.len())
                .unwrap_or(0);
            (true, col.id.clone(), count)
        } else {
            (false, String::new(), 0)
        };
        presets.push(KbPreset {
            id: spec.id.into(),
            name: spec.name.into(),
            description: spec.description.into(),
            path: spec.path.into(),
            exists,
            mounted,
            collection_id,
            chunk_count,
        });
    }
    Ok(presets)
}

#[tauri::command]
pub async fn mount_kb_preset(
    app: AppHandle,
    preset_id: String,
    chat_id: Option<String>,
) -> Result<MountPresetResult, String> {
    let spec = STUDIO_KB_PRESETS
        .iter()
        .find(|item| item.id == preset_id)
        .ok_or_else(|| format!("Unknown studio KB preset: {preset_id}"))?;
    let root = Path::new(spec.path);
    if !root.exists() {
        return Err(format!("Preset folder not found on this PC: {}", spec.path));
    }

    let state = app.state::<AppState>();
    let (settings, collection) = {
        let store = state
            .store
            .lock()
            .map_err(|_| "The database is busy.".to_string())?;
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        let existing = store
            .list_collections()
            .unwrap_or_default()
            .into_iter()
            .find(|col| {
                col.id == format!("preset-{}", spec.id)
                    || col.name.eq_ignore_ascii_case(spec.name)
            });
        let mut col = existing.unwrap_or_else(|| KbCollection {
            id: format!("preset-{}", spec.id),
            name: spec.name.into(),
            watched_paths: Vec::new(),
        });
        if col.id.trim().is_empty() {
            col.id = new_id();
        }
        if !col
            .watched_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(spec.path))
        {
            col.watched_paths.push(spec.path.into());
        }
        store.save_collection(&col).map_err(|e| e.to_string())?;
        (settings, col)
    };

    let root_owned = root.to_path_buf();
    let col_id_clone = collection.id.clone();
    let (files_indexed, mut chunks) = tokio::task::spawn_blocking(move || {
        let mut files = Vec::new();
        collect_files_capped(&root_owned, &mut files, 200, 0);
        let paths: Vec<String> = files
            .iter()
            .map(|p| p.display().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let file_count = paths.len();
        let chunks = read_chunks(&col_id_clone, &paths).unwrap_or_default();
        (file_count, chunks)
    })
    .await
    .map_err(|e| e.to_string())?;

    if !chunks.is_empty() {
        let texts: Vec<String> = chunks.iter().map(|c| c.text.clone()).collect();
        if let Some(vectors) = embed_texts(&app, &state.client, &settings, &texts).await {
            if vectors.len() == chunks.len() {
                for (chunk, vector) in chunks.iter_mut().zip(vectors) {
                    chunk.embedding = vector;
                }
            }
        }
    }

    let chunks_indexed = chunks.len();
    let mut attached_to_chat = false;
    {
        let store = state
            .store
            .lock()
            .map_err(|_| "The database is busy.".to_string())?;
        store
            .replace_chunks(&collection.id, &chunks)
            .map_err(|e| e.to_string())?;
        if let Some(cid) = chat_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(mut chat) = store.get_chat(cid) {
                chat.settings.kb_collection_id = collection.id.clone();
                if store.update_chat_settings(cid, &chat.settings).is_ok() {
                    attached_to_chat = true;
                }
            }
        }
    }

    let _ = app.emit("settings-changed", ());
    Ok(MountPresetResult {
        preset_id: spec.id.into(),
        collection_id: collection.id,
        name: collection.name,
        files_indexed,
        chunks_indexed,
        attached_to_chat,
    })
}
