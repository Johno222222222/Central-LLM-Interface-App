//! Engine Bridge agent tools:
//! - `search_local_assets`: read-only cached search across existing local UE5 & 3D asset packs.
//! - `blender_process_mesh`: headless Blender 5.3 mesh clean / decimate / Smart UV / UE5 FBX export
//!   (reads input read-only, writes strictly inside `{output_dir}/blender/`).
//! - `ue5_check_build_and_logs`: read-only `.uproject` + `Saved/Logs/*.log` crash/compile doctor,
//!   plus safe UE 5.8 UBT `compile_check` when `UnrealEditor.exe` is closed.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use central_llm_core::AppSettings;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine_bridge::{is_process_running, BLENDER_EXE_PATH, UE58_BUILD_BAT_PATH};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DEFAULT_ASSET_ROOTS: &[&str] = &[
    r"C:\Unreal Projects\TestingAppStuff\Content",
    r"C:\Unreal Projects\1-ProjectMegaSample\Content",
    r"C:\Unreal Projects\GASPALS-1.3\GASPALS-1.3",
    r"D:\JOHNO FPS VIDEO GAME PROJECT\ASSET IMPORTS",
    r"D:\JOHNO FPS VIDEO GAME PROJECT\Animations",
    r"D:\JOHNO FPS VIDEO GAME PROJECT\Blender Exports",
];

#[derive(Debug, Clone)]
struct AssetEntry {
    path: String,
    lower_path: String,
    lower_name: String,
    kind: &'static str,
    size_bytes: u64,
}

static ASSET_CACHE: OnceLock<Mutex<Option<(Instant, String, Vec<AssetEntry>)>>> = OnceLock::new();

fn classify_asset(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let lower_full = path.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "bvh" => Some("animation"),
        "fbx" | "glb" | "gltf" | "obj" | "ply" | "usd" | "usda" | "usdc" | "abc" | "blend" => {
            if lower_full.contains("\\animations\\")
                || lower_full.contains("/animations/")
                || lower_full.contains("mixamo")
            {
                Some("animation")
            } else {
                Some("mesh")
            }
        }
        "uasset" | "umap" => {
            if lower_full.contains("anim") {
                Some("animation")
            } else {
                Some("uasset")
            }
        }
        "png" | "jpg" | "jpeg" | "tga" | "exr" | "hdr" | "dds" | "tif" | "tiff" => Some("texture"),
        "wav" | "mp3" | "ogg" | "flac" => Some("audio"),
        _ => None,
    }
}

fn scan_asset_root(root: &Path, out: &mut Vec<AssetEntry>, max_per_root: usize, depth: u32) {
    if out.len() >= max_per_root || depth > 8 {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= max_per_root {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    ".git"
                        | "intermediate"
                        | "saved"
                        | "binaries"
                        | "deriveddatacache"
                        | "node_modules"
                        | "target"
                        | ".vs"
                ) {
                    continue;
                }
            }
            scan_asset_root(&path, out, max_per_root, depth + 1);
            continue;
        }
        let Some(kind) = classify_asset(&path) else {
            continue;
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let path_str = path.display().to_string();
        let lower_path = path_str.to_ascii_lowercase();
        let lower_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        out.push(AssetEntry {
            path: path_str,
            lower_path,
            lower_name,
            kind,
            size_bytes,
        });
    }
}

fn load_asset_index(extra_roots: &[String]) -> (Vec<String>, Vec<AssetEntry>) {
    let mut roots: Vec<PathBuf> = Vec::new();
    for raw in DEFAULT_ASSET_ROOTS {
        let p = PathBuf::from(raw);
        if p.exists() {
            roots.push(p);
        }
    }
    for raw in extra_roots {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let p = PathBuf::from(trimmed);
        if p.exists()
            && !roots
                .iter()
                .any(|item| item.to_string_lossy().eq_ignore_ascii_case(trimmed))
        {
            roots.push(p);
        }
    }
    let root_labels: Vec<String> = roots.iter().map(|p| p.display().to_string()).collect();
    let cache_key = root_labels.join("|");

    let cache = ASSET_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((ts, key, entries)) = guard.as_ref() {
            if ts.elapsed() < Duration::from_secs(300) && key == &cache_key {
                return (root_labels, entries.clone());
            }
        }
    }

    let mut all = Vec::new();
    for root in &roots {
        let mut per_root = Vec::new();
        scan_asset_root(root, &mut per_root, 4_000, 0);
        all.extend(per_root);
    }

    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), cache_key, all.clone()));
    }
    (root_labels, all)
}

pub fn search_local_assets(settings: &AppSettings, args: &Value) -> String {
    let query = args
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if query.is_empty() {
        return "Provide a non-empty search query (for example 'sword', 'rock', 'ar-15', or 'forest').".into();
    }
    let kind_filter = args
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("all")
        .trim()
        .to_ascii_lowercase();
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(20)
        .clamp(1, 50) as usize;

    let (roots, entries) = load_asset_index(&settings.approved_folders);
    if entries.is_empty() {
        return "No local asset roots were found on disk.".into();
    }

    let tokens: Vec<String> = query
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();
    if tokens.is_empty() {
        return "Provide at least one alphanumeric keyword to search.".into();
    }

    let mut scored: Vec<(i32, &AssetEntry)> = entries
        .iter()
        .filter(|entry| kind_filter == "all" || entry.kind == kind_filter)
        .filter_map(|entry| {
            let mut score = 0i32;
            let mut matched = 0usize;
            for token in &tokens {
                if entry.lower_name.contains(token) {
                    score += 6;
                    matched += 1;
                } else if entry.lower_path.contains(token) {
                    score += 3;
                    matched += 1;
                }
            }
            if matched == 0 {
                return None;
            }
            if matched == tokens.len() {
                score += 10;
            }
            if entry.kind == "mesh" {
                score += 2;
            }
            Some((score, entry))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    let total_hits = scored.len();
    let top: Vec<Value> = scored
        .into_iter()
        .take(limit)
        .map(|(_, entry)| {
            json!({
                "path": entry.path,
                "kind": entry.kind,
                "size": format_bytes(entry.size_bytes),
                "sizeBytes": entry.size_bytes
            })
        })
        .collect();

    serde_json::to_string_pretty(&json!({
        "query": query,
        "kind": kind_filter,
        "scannedRoots": roots,
        "indexedAssets": entries.len(),
        "totalMatches": total_hits,
        "matches": top,
        "note": "Read-only Local Asset Vault search. Never mutate source asset folders; export modified meshes via blender_process_mesh into outputs/blender/."
    }))
    .unwrap_or_else(|_| format!("Found {total_hits} local assets for '{query}'."))
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlenderPipelineStats {
    pub input_path: String,
    pub output_fbx: String,
    pub mesh_count: usize,
    pub initial_verts: usize,
    pub initial_faces: usize,
    pub final_verts: usize,
    pub final_faces: usize,
    pub smart_uv_applied: bool,
    pub ue5_pivot_applied: bool,
}

const BLENDER_PIPELINE_SCRIPT: &str = r#"
import bpy
import json
import os
import sys
from mathutils import Vector

argv = sys.argv
if "--" not in argv:
    raise RuntimeError("Missing -- argument separator")
args = argv[argv.index("--") + 1:]
input_path, out_fbx, out_stats, target_faces_raw, smart_uv_raw, ue5_pivot_raw = args[:6]
target_faces = int(target_faces_raw)
smart_uv = smart_uv_raw == "1"
ue5_pivot = ue5_pivot_raw == "1"

bpy.ops.wm.read_factory_settings(use_empty=True)

ext = os.path.splitext(input_path)[1].lower()
if ext == ".fbx":
    if hasattr(bpy.ops.wm, "fbx_import"):
        bpy.ops.wm.fbx_import(filepath=input_path)
    else:
        bpy.ops.import_scene.fbx(filepath=input_path)
elif ext in (".glb", ".gltf"):
    bpy.ops.import_scene.gltf(filepath=input_path)
elif ext == ".obj":
    if hasattr(bpy.ops.wm, "obj_import"):
        bpy.ops.wm.obj_import(filepath=input_path)
    else:
        bpy.ops.import_scene.obj(filepath=input_path)
elif ext == ".ply":
    if hasattr(bpy.ops.wm, "ply_import"):
        bpy.ops.wm.ply_import(filepath=input_path)
    else:
        bpy.ops.import_mesh.ply(filepath=input_path)
else:
    raise RuntimeError(f"Unsupported mesh extension: {ext}")

meshes = [obj for obj in bpy.context.scene.objects if obj.type == "MESH"]
if not meshes:
    raise RuntimeError("Imported file contained no mesh objects.")

def count_geo(objs):
    verts = sum(len(o.data.vertices) for o in objs)
    faces = sum(len(o.data.polygons) for o in objs)
    return verts, faces

initial_verts, initial_faces = count_geo(meshes)

if target_faces > 0 and initial_faces > target_faces:
    ratio = max(0.05, min(1.0, float(target_faces) / float(initial_faces)))
    for obj in meshes:
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        mod = obj.modifiers.new(name="CLLM_Decimate", type="DECIMATE")
        mod.ratio = ratio
        bpy.ops.object.modifier_apply(modifier=mod.name)

uv_applied = False
if smart_uv:
    for obj in meshes:
        if len(obj.data.uv_layers) == 0:
            bpy.ops.object.select_all(action="DESELECT")
            obj.select_set(True)
            bpy.context.view_layer.objects.active = obj
            obj.data.uv_layers.new(name="UVMap")
            bpy.ops.object.mode_set(mode="EDIT")
            bpy.ops.mesh.select_all(action="SELECT")
            bpy.ops.uv.smart_project(angle_limit=1.15192, island_margin=0.02)
            bpy.ops.object.mode_set(mode="OBJECT")
            uv_applied = True

if ue5_pivot:
    depsgraph = bpy.context.evaluated_depsgraph_get()
    xs, ys, zs = [], [], []
    for obj in meshes:
        for corner in obj.bound_box:
            w = obj.matrix_world @ Vector(corner)
            xs.append(w.x)
            ys.append(w.y)
            zs.append(w.z)
    if xs:
        cx = (min(xs) + max(xs)) * 0.5
        cy = (min(ys) + max(ys)) * 0.5
        min_z = min(zs)
        roots = [o for o in bpy.context.scene.objects if o.parent is None]
        for root in roots:
            root.location.x -= cx
            root.location.y -= cy
            root.location.z -= min_z
        bpy.ops.object.select_all(action="DESELECT")
        for obj in meshes:
            obj.select_set(True)
        bpy.context.view_layer.objects.active = meshes[0]
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)

final_verts, final_faces = count_geo(meshes)

os.makedirs(os.path.dirname(out_fbx), exist_ok=True)
bpy.ops.export_scene.fbx(
    filepath=out_fbx,
    use_selection=False,
    apply_scale_options="FBX_SCALE_NONE",
    mesh_smooth_type="FACE",
    add_leaf_bones=False,
    bake_anim=False,
)

stats = {
    "inputPath": input_path,
    "outputFbx": out_fbx,
    "meshCount": len(meshes),
    "initialVerts": initial_verts,
    "initialFaces": initial_faces,
    "finalVerts": final_verts,
    "finalFaces": final_faces,
    "smartUvApplied": uv_applied,
    "ue5PivotApplied": ue5_pivot,
}
with open(out_stats, "w", encoding="utf-8") as fh:
    json.dump(stats, fh, indent=2)
print("CLLM_BLENDER_OK")
"#;

fn sanitize_stem(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "mesh".into()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Result<std::process::ExitStatus, String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "Process timed out after {}s and was terminated cleanly.",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(err) => return Err(err.to_string()),
        }
    }
}

pub fn run_blender_mesh_pipeline(
    input_path: &Path,
    out_dir: &Path,
    output_name: Option<&str>,
    target_faces: u32,
    smart_uv: bool,
    ue5_scale_and_pivot: bool,
) -> Result<BlenderPipelineStats, String> {
    if !input_path.is_file() {
        return Err(format!(
            "Input mesh not found: {}",
            input_path.display()
        ));
    }
    let ext = input_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "fbx" | "glb" | "gltf" | "obj" | "ply") {
        return Err(format!(
            "Unsupported mesh format '.{ext}'. Supported: .fbx, .glb, .gltf, .obj, .ply."
        ));
    }
    let blender = Path::new(BLENDER_EXE_PATH);
    if !blender.is_file() {
        return Err(format!("Blender 5.3 not found at {BLENDER_EXE_PATH}."));
    }

    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let stem = output_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_stem)
        .unwrap_or_else(|| {
            let base = input_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("mesh");
            format!("{}_ue5", sanitize_stem(base))
        });

    let out_fbx = out_dir.join(format!("{stem}.fbx"));
    let out_stats = out_dir.join(format!("{stem}.stats.json"));
    let script_path = std::env::temp_dir().join(format!(
        "cllm_blender_pipe_{}.py",
        central_llm_core::new_id()
    ));
    fs::write(&script_path, BLENDER_PIPELINE_SCRIPT).map_err(|e| e.to_string())?;

    let mut cmd = Command::new(blender);
    cmd.args([
        "--background",
        "--factory-startup",
        "--python",
        &script_path.display().to_string(),
        "--",
        &input_path.display().to_string(),
        &out_fbx.display().to_string(),
        &out_stats.display().to_string(),
        &target_faces.to_string(),
        if smart_uv { "1" } else { "0" },
        if ue5_scale_and_pivot { "1" } else { "0" },
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| {
        let _ = fs::remove_file(&script_path);
        format!("Failed to launch Blender 5.3: {e}")
    })?;

    let status_res = wait_with_timeout(&mut child, Duration::from_secs(120));
    let _ = fs::remove_file(&script_path);
    let status = status_res?;

    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = std::io::Read::read_to_string(&mut out, &mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = std::io::Read::read_to_string(&mut err, &mut stderr);
    }

    if !status.success() || !out_fbx.is_file() || !out_stats.is_file() {
        let tail: String = format!("{stdout}\n{stderr}")
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(format!(
            "Blender 5.3 mesh pipeline failed (exit {:?}):\n{tail}",
            status.code()
        ));
    }

    let stats_raw = fs::read_to_string(&out_stats).map_err(|e| e.to_string())?;
    let stats: BlenderPipelineStats =
        serde_json::from_str(&stats_raw).map_err(|e| format!("Invalid stats JSON: {e}"))?;
    Ok(stats)
}

pub fn blender_process_mesh(settings: &AppSettings, args: &Value) -> String {
    let input = args
        .get("input_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if input.is_empty() {
        return "Provide input_path pointing to an existing .fbx, .glb, .gltf, .obj, or .ply mesh."
            .into();
    }
    let output_name = args.get("output_name").and_then(|v| v.as_str());
    let target_faces = args
        .get("target_faces")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let smart_uv = args
        .get("smart_uv")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let ue5_pivot = args
        .get("ue5_scale_and_pivot")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let out_dir = Path::new(&settings.output_dir).join("blender");
    match run_blender_mesh_pipeline(
        Path::new(input),
        &out_dir,
        output_name,
        target_faces,
        smart_uv,
        ue5_pivot,
    ) {
        Ok(stats) => serde_json::to_string_pretty(&stats).unwrap_or_else(|_| {
            format!(
                "Exported UE5 FBX to {} ({} -> {} faces).",
                stats.output_fbx, stats.initial_faces, stats.final_faces
            )
        }),
        Err(err) => err,
    }
}

pub fn parse_ue5_log_diagnostics(log_text: &str, max_lines: usize) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut findings = Vec::new();
    for line in log_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_issue = trimmed.contains("Fatal error:")
            || trimmed.contains("LogWindows: Error:")
            || trimmed.contains("Ensure condition failed:")
            || trimmed.contains("Assertion failed:")
            || trimmed.contains("BlueprintRuntimeError")
            || trimmed.contains("LogCompile: Error:")
            || trimmed.contains("Error: ")
            || trimmed.contains("error C")
            || trimmed.contains("error LNK");
        if !is_issue {
            continue;
        }
        let compact: String = trimmed.chars().take(240).collect();
        if seen.insert(compact.clone()) {
            findings.push(compact);
            if findings.len() >= max_lines {
                break;
            }
        }
    }
    findings
}

fn resolve_uproject(raw: &Path) -> Result<PathBuf, String> {
    if raw.is_file()
        && raw
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("uproject"))
    {
        return Ok(raw.to_path_buf());
    }
    if raw.is_dir() {
        if let Ok(entries) = fs::read_dir(raw) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("uproject"))
                {
                    return Ok(p);
                }
            }
        }
    }
    Err(format!(
        "No .uproject file found at {}. Pass a .uproject file or Unreal project directory.",
        raw.display()
    ))
}

fn read_tail_text(path: &Path, max_bytes: usize) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let slice = if bytes.len() > max_bytes {
        &bytes[bytes.len() - max_bytes..]
    } else {
        &bytes[..]
    };
    String::from_utf8_lossy(slice).into_owned()
}

pub fn ue5_check_build_and_logs(args: &Value) -> String {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("inspect_logs")
        .trim()
        .to_ascii_lowercase();
    let project_raw = args
        .get("project_path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if project_raw.is_empty() {
        return "Provide project_path pointing to a .uproject file or Unreal project folder.".into();
    }
    let uproject = match resolve_uproject(Path::new(project_raw)) {
        Ok(p) => p,
        Err(err) => return err,
    };
    let project_dir = uproject.parent().unwrap_or_else(|| Path::new("."));
    let project_name = uproject
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Project")
        .to_string();

    let uproject_json: Value = fs::read_to_string(&uproject)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(json!({}));
    let engine_assoc = uproject_json
        .get("EngineAssociation")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let modules: Vec<String> = uproject_json
        .get("Modules")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("Name").and_then(|n| n.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let enabled_plugins: Vec<String> = uproject_json
        .get("Plugins")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|p| p.get("Enabled").and_then(|e| e.as_bool()).unwrap_or(false))
                .filter_map(|p| p.get("Name").and_then(|n| n.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();

    if action == "compile_check" {
        if is_process_running("UnrealEditor.exe") {
            return serde_json::to_string_pretty(&json!({
                "action": "compile_check",
                "project": uproject.display().to_string(),
                "status": "editor_running",
                "message": "UnrealEditor.exe is currently open. To avoid file lock conflicts, press Ctrl+Alt+F11 inside Unreal Editor to run Live Coding, or close UnrealEditor.exe before running an external UBT compile_check."
            }))
            .unwrap_or_else(|_| "UnrealEditor.exe is running; use Live Coding (Ctrl+Alt+F11).".into());
        }
        let build_bat = Path::new(UE58_BUILD_BAT_PATH);
        if !build_bat.is_file() {
            return format!("UE 5.8 Build.bat not found at {UE58_BUILD_BAT_PATH}.");
        }
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("{project_name}Editor"));

        let mut cmd = Command::new("cmd.exe");
        let cmdline = format!(
            "\"{}\" {} Win64 Development -Project=\"{}\" -WaitMutex -NoHotReloadFromIDE",
            UE58_BUILD_BAT_PATH,
            target,
            uproject.display()
        );
        cmd.args(["/C", &cmdline])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => return format!("Failed to start UBT Build.bat: {err}"),
        };
        let status = match wait_with_timeout(&mut child, Duration::from_secs(180)) {
            Ok(st) => st,
            Err(err) => return err,
        };
        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(mut out) = child.stdout.take() {
            let _ = std::io::Read::read_to_string(&mut out, &mut stdout);
        }
        if let Some(mut err) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut err, &mut stderr);
        }
        let combined = format!("{stdout}\n{stderr}");
        let diagnostics = parse_ue5_log_diagnostics(&combined, 35);
        return serde_json::to_string_pretty(&json!({
            "action": "compile_check",
            "project": uproject.display().to_string(),
            "target": target,
            "exitCode": status.code(),
            "succeeded": status.success(),
            "diagnostics": diagnostics,
        }))
        .unwrap_or_else(|_| format!("UBT exit {:?}", status.code()));
    }

    // Default: read-only inspect_logs
    let logs_dir = project_dir.join("Saved").join("Logs");
    let mut log_files: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&logs_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("log"))
            {
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((mtime, p))
            } else {
                None
            }
        })
        .collect();
    log_files.sort_by(|a, b| b.0.cmp(&a.0));

    let mut inspected = Vec::new();
    let mut findings = Vec::new();
    for (_, path) in log_files.into_iter().take(5) {
        inspected.push(path.display().to_string());
        let text = read_tail_text(&path, 512 * 1024);
        for hit in parse_ue5_log_diagnostics(&text, 35) {
            if !findings.contains(&hit) && findings.len() < 35 {
                findings.push(hit);
            }
        }
    }

    serde_json::to_string_pretty(&json!({
        "action": "inspect_logs",
        "project": uproject.display().to_string(),
        "projectName": project_name,
        "engineAssociation": engine_assoc,
        "modules": modules,
        "enabledPluginsCount": enabled_plugins.len(),
        "logsInspected": inspected,
        "issueCount": findings.len(),
        "issues": findings,
    }))
    .unwrap_or_else(|_| format!("Inspected {project_name}: {} issues.", findings.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_asset_vault_searches_without_mutating() {
        let dir = std::env::temp_dir().join(format!("cllm-vault-{}", central_llm_core::new_id()));
        fs::create_dir_all(dir.join("Weapons")).unwrap();
        let mesh = dir.join("Weapons").join("CrystalBlade_Test.fbx");
        fs::write(&mesh, b"stub-fbx").unwrap();

        let mut settings = AppSettings::fresh("models", "out");
        settings.approved_folders = vec![dir.display().to_string()];

        let out = search_local_assets(
            &settings,
            &json!({"query": "CrystalBlade_Test", "kind": "mesh", "limit": 10}),
        );
        assert!(out.contains("CrystalBlade_Test.fbx"), "{out}");
        assert_eq!(fs::read(&mesh).unwrap(), b"stub-fbx");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ue5_doctor_parses_logs_and_reads_gaspals_uproject() {
        let sample = "\
[2026.12.01-01.00.00] LogInit: Display: Running
[2026.12.01-01.00.01] LogCompile: Error: Missing UPROPERTY on AttributeSet
[2026.12.01-01.00.02] LogWindows: Error: Assertion failed: Health >= 0
[2026.12.01-01.00.03] Fatal error: [File:Player.cpp] [Line:42] Null ASC
[2026.12.01-01.00.04] error C2065: 'UAbilitySystemComponent': undeclared identifier
";
        let hits = parse_ue5_log_diagnostics(sample, 10);
        assert_eq!(hits.len(), 4);
        assert!(hits.iter().any(|l| l.contains("Missing UPROPERTY")));
        assert!(hits.iter().any(|l| l.contains("Fatal error:")));
        assert!(hits.iter().any(|l| l.contains("error C2065")));

        let gaspals = Path::new(r"C:\Unreal Projects\GASPALS-1.3\GASPALS-1.3");
        if gaspals.is_dir() {
            let report = ue5_check_build_and_logs(&json!({
                "action": "inspect_logs",
                "project_path": gaspals.display().to_string()
            }));
            assert!(report.contains("\"projectName\""), "{report}");
        }
    }

    #[test]
    fn headless_blender_53_exports_ue5_fbx_without_touching_source() {
        if !Path::new(BLENDER_EXE_PATH).is_file() {
            return;
        }
        let temp_dir =
            std::env::temp_dir().join(format!("cllm-blender-test-{}", central_llm_core::new_id()));
        fs::create_dir_all(&temp_dir).unwrap();

        let real_ar15 = Path::new(
            r"D:\JOHNO FPS VIDEO GAME PROJECT\ASSET IMPORTS\Sketchfab\ar-15\source\Ar-15\Source\AR-15.fbx",
        );
        let source_path = if real_ar15.is_file() {
            real_ar15.to_path_buf()
        } else {
            let obj = temp_dir.join("test_cube.obj");
            fs::write(
                &obj,
                "v 0 0 1\nv 1 0 1\nv 1 1 1\nv 0 1 1\nv 0 0 2\nv 1 0 2\nv 1 1 2\nv 0 1 2\nf 1 2 3 4\nf 5 6 7 8\n",
            )
            .unwrap();
            obj
        };

        let before_meta = fs::metadata(&source_path).unwrap();
        let before_len = before_meta.len();
        let before_mtime = before_meta.modified().unwrap();

        let out_dir = temp_dir.join("exported");
        let stats = run_blender_mesh_pipeline(
            &source_path,
            &out_dir,
            Some("pipeline_verify"),
            0,
            true,
            true,
        )
        .expect("Blender 5.3 headless pipeline should succeed");

        let out_fbx = Path::new(&stats.output_fbx);
        assert!(out_fbx.is_file(), "Expected output FBX at {}", stats.output_fbx);
        assert!(fs::metadata(out_fbx).unwrap().len() > 0);
        assert!(stats.mesh_count >= 1);
        assert!(stats.final_verts >= 4);

        let after_meta = fs::metadata(&source_path).unwrap();
        assert_eq!(after_meta.len(), before_len, "Source mesh length changed!");
        assert_eq!(
            after_meta.modified().unwrap(),
            before_mtime,
            "Source mesh mtime changed!"
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
