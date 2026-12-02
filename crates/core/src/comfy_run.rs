//! How a Create run finishes, and how a ComfyUI failure is shown.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFailure {
    pub summary: String,
    pub detail: String,
}

pub fn history_finished(entry: &Value) -> bool {
    let status = entry
        .pointer("/status/status_str")
        .and_then(|item| item.as_str())
        .unwrap_or("");
    let completed = entry
        .pointer("/status/completed")
        .and_then(|item| item.as_bool())
        .unwrap_or(false);
    status == "success" || completed
}

pub fn history_failed(entry: &Value) -> bool {
    entry
        .pointer("/status/status_str")
        .and_then(|item| item.as_str())
        == Some("error")
}

/// One file ComfyUI reported for a node. `filename` is the basename. A `3d/`
/// prefix in the original name is moved into `subfolder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedOutput {
    pub node_id: String,
    pub class_type: String,
    pub filename: String,
    pub subfolder: String,
    pub folder_type: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputPick {
    /// Finished files, best one first. `type=input` is never included.
    pub finals: Vec<PickedOutput>,
    /// A temp preview to show only while the run is still going.
    pub progress: Option<PickedOutput>,
}

/// Choose what Create should show from a `/history/{prompt_id}` entry.
pub fn pick_outputs(entry: &Value) -> OutputPick {
    let outputs = entry.get("outputs").unwrap_or(entry);
    let input_names = prompt_input_basenames(entry);
    let mut found = Vec::new();
    if let Some(map) = outputs.as_object() {
        for (node_id, node_out) in map {
            let class_type = class_type_for(entry, node_id);
            collect_node_files(node_id, &class_type, node_out, &mut found);
        }
    }
    found.retain(|file| {
        if file.folder_type.eq_ignore_ascii_case("input") {
            return false;
        }
        let is_save_node = node_rank(&file.class_type) <= 3;
        if !is_save_node && input_names.contains(&file.filename.to_ascii_lowercase()) {
            return false;
        }
        true
    });
    found.sort_by(|a, b| {
        (a.node_id.as_str(), a.filename.as_str(), a.subfolder.as_str(), a.folder_type.as_str())
            .cmp(&(b.node_id.as_str(), b.filename.as_str(), b.subfolder.as_str(), b.folder_type.as_str()))
    });
    found.dedup();
    let (mut saved, temps): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|file| !file.folder_type.eq_ignore_ascii_case("temp"));
    let promoted_temps = saved.is_empty();
    if promoted_temps {
        let has_rich = temps
            .iter()
            .any(|file| matches!(file.kind.as_str(), "3d" | "video" | "audio"));
        saved = if has_rich {
            temps
                .iter()
                .filter(|file| file.kind != "image")
                .cloned()
                .collect()
        } else {
            temps.clone()
        };
    }
    let mut finals = order_finals(saved);
    if promoted_temps && finals.iter().all(|file| file.kind == "image") && finals.len() > 12 {
        finals.truncate(12);
    }
    let progress = temps.into_iter().min_by_key(|file| (node_rank(&file.class_type), kind_rank(&file.kind)));
    OutputPick { finals, progress }
}

fn prompt_input_basenames(entry: &Value) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    let prompt = entry
        .get("prompt")
        .and_then(|item| item.get(2))
        .or_else(|| entry.get("prompt"));
    let Some(nodes) = prompt.and_then(|item| item.as_object()) else {
        return names;
    };
    for node in nodes.values() {
        let Some(inputs) = node.get("inputs").and_then(|item| item.as_object()) else {
            continue;
        };
        for value in inputs.values() {
            collect_input_media_names(value, &mut names);
        }
    }
    names
}

fn collect_input_media_names(value: &Value, out: &mut std::collections::HashSet<String>) {
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if known_extension(trimmed) {
                let base = trimmed
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(trimmed)
                    .to_ascii_lowercase();
                if !base.is_empty() {
                    out.insert(base);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_input_media_names(item, out);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                collect_input_media_names(item, out);
            }
        }
        _ => {}
    }
}

fn order_finals(mut files: Vec<PickedOutput>) -> Vec<PickedOutput> {
    if files.is_empty() {
        return files;
    }
    let has_mesh = files.iter().any(|file| file.kind == "3d");
    files.sort_by_key(|file| {
        let mesh_first = if has_mesh { u8::from(file.kind != "3d") } else { 0 };
        (mesh_first, node_rank(&file.class_type), kind_rank(&file.kind), file.filename.clone())
    });
    files
}

fn node_rank(class_type: &str) -> u8 {
    let name = class_type.to_ascii_lowercase();
    if name.contains("savevideo")
        || name.contains("vhs_videocombine")
        || name.contains("videocombine")
        || name.contains("saveanimated")
    {
        0
    } else if name.contains("saveglb")
        || name.contains("savegltf")
        || name.contains("save3d")
        || name.contains("splat")
        || (name.contains("save") && (name.contains("mesh") || name.contains("3d")))
    {
        1
    } else if name.contains("saveimage") {
        2
    } else if name.contains("saveaudio") || name.contains("savewav") {
        3
    } else if name.contains("preview") {
        4
    } else {
        5
    }
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "3d" => 0,
        "video" => 1,
        "image" => 2,
        "audio" => 3,
        _ => 4,
    }
}

fn class_type_for(entry: &Value, node_id: &str) -> String {
    let prompt = entry.get("prompt").and_then(|item| item.get(2)).or_else(|| entry.get("prompt"));
    prompt
        .and_then(|item| item.get(node_id))
        .and_then(|node| node.get("class_type"))
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .to_string()
}

fn collect_node_files(node_id: &str, class_type: &str, node_out: &Value, out: &mut Vec<PickedOutput>) {
    let Some(map) = node_out.as_object() else {
        return;
    };
    for (key, value) in map {
        match value {
            Value::Array(items) => {
                for item in items {
                    if let Some(file) = file_from_value(node_id, class_type, key, item) {
                        out.push(file);
                    }
                }
            }
            Value::String(text) => {
                if let Some(file) = file_from_text(node_id, class_type, text) {
                    out.push(file);
                }
            }
            _ => {}
        }
    }
}

fn file_from_value(node_id: &str, class_type: &str, key: &str, item: &Value) -> Option<PickedOutput> {
    if let Some(text) = item.as_str() {
        return file_from_text(node_id, class_type, text);
    }
    let filename = item.get("filename").and_then(|value| value.as_str())?;
    if filename.is_empty() {
        return None;
    }
    let subfolder = item.get("subfolder").and_then(|value| value.as_str()).unwrap_or("");
    let folder_type = item
        .get("type")
        .and_then(|value| value.as_str())
        .unwrap_or(if key == "images" && class_type.to_ascii_lowercase().contains("preview") {
            "temp"
        } else {
            "output"
        });
    Some(picked(node_id, class_type, filename, subfolder, folder_type))
}

fn file_from_text(node_id: &str, class_type: &str, text: &str) -> Option<PickedOutput> {
    let text = text.trim();
    if !known_extension(text) {
        return None;
    }
    let folder_type = if class_type.to_ascii_lowercase().contains("load") {
        "input"
    } else {
        "output"
    };
    Some(picked(node_id, class_type, text, "", folder_type))
}

fn picked(node_id: &str, class_type: &str, filename: &str, subfolder: &str, folder_type: &str) -> PickedOutput {
    let (filename, subfolder) = split_subfolder(filename, subfolder);
    let kind = media_kind(&filename);
    PickedOutput {
        node_id: node_id.to_string(),
        class_type: class_type.to_string(),
        filename,
        subfolder,
        folder_type: folder_type.to_string(),
        kind: kind.to_string(),
    }
}

fn split_subfolder(filename: &str, subfolder: &str) -> (String, String) {
    let filename = filename.replace('\\', "/");
    match filename.rsplit_once('/') {
        Some((dir, name)) if !name.is_empty() => {
            let subfolder = if subfolder.is_empty() {
                dir.to_string()
            } else {
                format!("{subfolder}/{dir}")
            };
            (name.to_string(), subfolder)
        }
        _ => (filename, subfolder.to_string()),
    }
}

fn known_extension(name: &str) -> bool {
    media_kind(name) != "other"
}

pub fn media_kind(name: &str) -> &'static str {
    let lower = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    if lower.ends_with(".glb")
        || lower.ends_with(".gltf")
        || lower.ends_with(".obj")
        || lower.ends_with(".fbx")
        || lower.ends_with(".ply")
        || lower.ends_with(".spz")
        || lower.ends_with(".splat")
        || lower.ends_with(".stl")
    {
        "3d"
    } else if lower.ends_with(".mp4") || lower.ends_with(".webm") || lower.ends_with(".mov") || lower.ends_with(".mkv") {
        "video"
    } else if lower.ends_with(".mp3") || lower.ends_with(".wav") || lower.ends_with(".flac") {
        "audio"
    } else if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".webp") || lower.ends_with(".gif") {
        "image"
    } else {
        "other"
    }
}

pub fn failure_from_history(entry: &Value) -> RunFailure {
    if let Some(data) = find_execution_error(entry) {
        return friendly_execution_error(data);
    }
    friendly_execution_error(entry)
}

pub fn friendly_execution_error(data: &Value) -> RunFailure {
    let node_id = text_field(data, "node_id");
    let node_type = {
        let name = text_field(data, "node_type");
        if name.is_empty() {
            "A node".to_string()
        } else {
            name
        }
    };
    let exception_type = {
        let name = text_field(data, "exception_type");
        if name.is_empty() {
            "Error".to_string()
        } else {
            name
        }
    };
    let message = text_field(data, "exception_message");
    let message = if message.is_empty() {
        "ComfyUI reported an error.".to_string()
    } else {
        message
    };
    let one = first_line(&message);
    let where_node = if node_id.is_empty() {
        node_type.clone()
    } else {
        format!("{node_type} (node {node_id})")
    };
    let summary = if is_oom(&exception_type, &message) {
        format!(
            "Out of VRAM in {where_node}. {exception_type}: {one} Lower the resolution or frame count, try an fp8 or GGUF model, or start ComfyUI with --lowvram."
        )
    } else {
        format!("{where_node} failed. {exception_type}: {one}")
    };
    RunFailure {
        summary,
        detail: serde_json::to_string_pretty(data).unwrap_or_else(|_| message),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComfyFolders {
    pub input_dir: String,
    pub output_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewRef {
    pub filename: String,
    pub subfolder: String,
    pub folder_type: String,
}

/// `--input-directory` and `--output-directory` from ComfyUI's `system.argv`.
pub fn folders_from_system_stats(body: &str) -> ComfyFolders {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return ComfyFolders { input_dir: String::new(), output_dir: String::new() };
    };
    let argv = value
        .pointer("/system/argv")
        .and_then(|item| item.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let (input_dir, output_dir) = folders_from_argv(&argv);
    ComfyFolders { input_dir, output_dir }
}

/// Resolve ComfyUI Desktop `ComfyUI-Shared/input` and `ComfyUI-Shared/output`
/// whenever `/system_stats` did not supply them (e.g. while Desktop is offline).
pub fn detect_comfy_shared_dirs(comfy_path: &std::path::Path, stats: &ComfyFolders) -> ComfyFolders {
    let mut input_dir = stats.input_dir.trim().to_string();
    let mut output_dir = stats.output_dir.trim().to_string();
    let mut shared_roots = Vec::new();
    for ancestor in comfy_path.ancestors() {
        let candidate = ancestor.join("ComfyUI-Shared");
        if candidate.is_dir() && !shared_roots.iter().any(|item| item == &candidate) {
            shared_roots.push(candidate);
        }
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let candidate = std::path::PathBuf::from(local_app_data)
            .join("Comfy-Desktop")
            .join("ComfyUI-Shared");
        if candidate.is_dir() && !shared_roots.iter().any(|item| item == &candidate) {
            shared_roots.push(candidate);
        }
    }
    if input_dir.is_empty() {
        if let Some(found) = shared_roots
            .iter()
            .map(|root| root.join("input"))
            .find(|dir| dir.is_dir())
        {
            input_dir = found.display().to_string();
        } else {
            let local = comfy_path.join("input");
            if local.is_dir() {
                input_dir = local.display().to_string();
            }
        }
    }
    if output_dir.is_empty() {
        if let Some(found) = shared_roots
            .iter()
            .map(|root| root.join("output"))
            .find(|dir| dir.is_dir())
        {
            output_dir = found.display().to_string();
        } else {
            let local = comfy_path.join("output");
            if local.is_dir() {
                output_dir = local.display().to_string();
            }
        }
    }
    ComfyFolders { input_dir, output_dir }
}

pub fn folders_from_argv(argv: &[String]) -> (String, String) {
    let mut input_dir = String::new();
    let mut output_dir = String::new();
    let mut index = 0;
    while index < argv.len() {
        let arg = argv[index].as_str();
        if let Some(value) = arg.strip_prefix("--input-directory=") {
            input_dir = value.to_string();
        } else if arg == "--input-directory" {
            if let Some(value) = argv.get(index + 1) {
                input_dir = value.clone();
                index += 1;
            }
        } else if let Some(value) = arg.strip_prefix("--output-directory=") {
            output_dir = value.to_string();
        } else if arg == "--output-directory" {
            if let Some(value) = argv.get(index + 1) {
                output_dir = value.clone();
                index += 1;
            }
        }
        index += 1;
    }
    (input_dir, output_dir)
}

/// A `/view` URL, a bare Comfy filename, or nothing when the source is a local path.
pub fn view_ref_from_source(source: &str) -> Option<ViewRef> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    if source.contains("/view?") || source.contains("/view&") {
        let query = source.split_once('?').map(|(_, query)| query).unwrap_or("");
        let mut filename = String::new();
        let mut subfolder = String::new();
        let mut folder_type = String::new();
        for pair in query.split('&') {
            let Some((key, value)) = pair.split_once('=') else { continue };
            let value = query_decode(value);
            match key {
                "filename" => filename = value,
                "subfolder" => subfolder = value,
                "type" => folder_type = value,
                _ => {}
            }
        }
        if filename.is_empty() {
            return None;
        }
        if folder_type.is_empty() {
            folder_type = "input".into();
        }
        return Some(ViewRef { filename, subfolder, folder_type });
    }
    if source.starts_with("http://") || source.starts_with("https://") || is_local_path(source) {
        return None;
    }
    let normalized = source.replace('\\', "/");
    let (subfolder, filename) = match normalized.rfind('/') {
        Some(index) => (normalized[..index].to_string(), normalized[index + 1..].to_string()),
        None => (String::new(), normalized),
    };
    if filename.is_empty() {
        return None;
    }
    Some(ViewRef { filename, subfolder, folder_type: "input".into() })
}

pub fn view_url(origin: &str, view: &ViewRef) -> String {
    let origin = origin.trim_end_matches('/');
    format!(
        "{origin}/view?filename={}&type={}&subfolder={}",
        query_encode(&view.filename),
        query_encode(&view.folder_type),
        query_encode(&view.subfolder)
    )
}

fn query_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn query_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &value[index + 1..index + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_local_path(source: &str) -> bool {
    let bytes = source.as_bytes();
    (bytes.len() >= 3 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
        || source.starts_with('/')
        || source.starts_with("\\\\")
}

pub fn speech_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        current.push(ch);
        if matches!(ch, '.' | '!' | '?' | '\n') {
            let sentence = current.trim().to_string();
            if !sentence.is_empty() {
                sentences.push(sentence);
            }
            current.clear();
        }
    }
    let rest = current.trim().to_string();
    if !rest.is_empty() {
        sentences.push(rest);
    }
    sentences
}

fn find_execution_error(entry: &Value) -> Option<&Value> {
    let messages = entry.pointer("/status/messages")?.as_array()?;
    for message in messages {
        let row = message.as_array()?;
        if row.first().and_then(|item| item.as_str()) == Some("execution_error") {
            return row.get(1);
        }
    }
    None
}

fn text_field(data: &Value, key: &str) -> String {
    data.get(key)
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn first_line(message: &str) -> String {
    let line = message.lines().next().unwrap_or(message).trim();
    let mut short = String::new();
    for ch in line.chars().take(160) {
        short.push(ch);
    }
    if short.is_empty() {
        "ComfyUI reported an error.".into()
    } else {
        short
    }
}

fn is_oom(exception_type: &str, message: &str) -> bool {
    let blob = format!("{exception_type} {message}").to_ascii_lowercase();
    blob.contains("outofmemory")
        || blob.contains("out of memory")
        || blob.contains("allocation on device")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nested_temp_video_outputs_count_as_finished_files() {
        let entry = json!({
            "outputs": {
                "167:49": {
                    "gifs": [{"filename": "sam3.mp4", "subfolder": "", "type": "temp"}]
                }
            },
            "status": {"status_str": "success", "completed": true}
        });
        assert!(history_finished(&entry));
        let pick = pick_outputs(&entry);
        assert_eq!(pick.finals[0].filename, "sam3.mp4");
        assert_eq!(pick.finals[0].folder_type, "temp");
    }

    fn prompt(nodes: Value, outputs: Value) -> Value {
        json!({
            "prompt": [1, "pid", nodes, {}, []],
            "outputs": outputs,
            "status": {"status_str": "success", "completed": true}
        })
    }

    #[test]
    fn pixal3d_keeps_the_3d_subfolder_and_prefers_the_glb() {
        let entry = prompt(
            json!({"9": {"class_type": "SaveGLB"}, "3": {"class_type": "PreviewImage"}}),
            json!({
                "9": {"3d": [{"filename": "3d/ComfyUI_00003.glb", "subfolder": "", "type": "output"}]},
                "3": {"images": [{"filename": "ComfyUI_temp_imodel_00001_.png", "subfolder": "", "type": "temp"}]}
            }),
        );
        let pick = pick_outputs(&entry);
        assert_eq!(pick.finals[0].filename, "ComfyUI_00003.glb");
        assert_eq!(pick.finals[0].subfolder, "3d");
        assert_eq!(pick.finals[0].folder_type, "output");
        assert_eq!(pick.finals[0].kind, "3d");
        assert!(pick.finals.iter().all(|file| file.folder_type != "temp"));
        let explicit = prompt(
            json!({"9": {"class_type": "SaveGLB"}}),
            json!({"9": {"mesh": [{"filename": "ComfyUI_00003.glb", "subfolder": "3d", "type": "output"}]}}),
        );
        let pick = pick_outputs(&explicit);
        assert_eq!(pick.finals[0].subfolder, "3d");
        assert_eq!(pick.finals[0].filename, "ComfyUI_00003.glb");
    }

    #[test]
    fn tripo_splat_is_the_main_file_and_the_turntable_is_kept() {
        let entry = prompt(
            json!({"20": {"class_type": "SaveTripoSplat"}, "21": {"class_type": "VHS_VideoCombine"}}),
            json!({
                "20": {"3d": [{"filename": "3d_idol_image_to_gaussian_splat_00007_.spz", "subfolder": "", "type": "output"}]},
                "21": {"gifs": [{"filename": "tripo_turntable_00007_.mp4", "subfolder": "", "type": "output"}]}
            }),
        );
        let pick = pick_outputs(&entry);
        assert_eq!(pick.finals[0].filename, "3d_idol_image_to_gaussian_splat_00007_.spz");
        assert_eq!(pick.finals[0].kind, "3d");
        assert_eq!(pick.finals[1].filename, "tripo_turntable_00007_.mp4");
        assert_eq!(pick.finals[1].kind, "video");
    }

    #[test]
    fn sam3_segment_prefers_the_saved_video_over_the_temp_mask() {
        let entry = prompt(
            json!({"12": {"class_type": "PreviewImage"}, "40": {"class_type": "VHS_VideoCombine"}}),
            json!({
                "12": {"images": [{"filename": "ComfyUI_temp_mask_00001_.png", "subfolder": "", "type": "temp"}]},
                "40": {"gifs": [{"filename": "sam3_segment_00001_.mp4", "subfolder": "", "type": "output"}]}
            }),
        );
        let pick = pick_outputs(&entry);
        assert_eq!(pick.finals.len(), 1);
        assert_eq!(pick.finals[0].filename, "sam3_segment_00001_.mp4");
        assert_eq!(pick.progress.unwrap().filename, "ComfyUI_temp_mask_00001_.png");
    }

    #[test]
    fn sam3_inpaint_and_capybara_ignore_the_loadvideo_input_preview() {
        for (source, saved, class_name) in [
            ("snowboarder.mp4", "sam3_inpaint_00001_.mp4", "VHS_VideoCombine"),
            ("horse_running.mp4", "capybara_edit_00001_.mp4", "SaveVideo"),
        ] {
            let entry = prompt(
                json!({"5": {"class_type": "VHS_LoadVideo"}, "8": {"class_type": class_name}}),
                json!({
                    "5": {"gifs": [{"filename": source, "subfolder": "", "type": "input"}], "videos": [source]},
                    "8": {"gifs": [{"filename": saved, "subfolder": "", "type": "output"}]}
                }),
            );
            let pick = pick_outputs(&entry);
            assert_eq!(pick.finals.len(), 1, "{source}");
            assert_eq!(pick.finals[0].filename, saved);
            assert_eq!(pick.finals[0].folder_type, "output");
            assert!(pick.finals.iter().all(|file| file.filename != source));
        }
    }

    #[test]
    fn oom_traceback_stays_out_of_the_short_message() {
        let data = json!({
            "node_id": "103:119",
            "node_type": "CLIPVisionEncode",
            "exception_type": "torch.OutOfMemoryError",
            "exception_message": "Allocation on device. Currently allocated 10.76 GiB.",
            "traceback": ["tensor([[1, 2, 3]], device='cuda:0')"]
        });
        let failure = friendly_execution_error(&data);
        assert!(failure.summary.contains("Out of VRAM"));
        assert!(failure.summary.contains("CLIPVisionEncode"));
        assert!(failure.summary.contains("103:119"));
        assert!(!failure.summary.contains("tensor"));
        assert!(failure.detail.contains("tensor"));
    }

    #[test]
    fn system_stats_argv_names_the_shared_input_and_output_dirs() {
        let body = r#"{"system":{"argv":["python","main.py","--input-directory","C:\\Users\\borna\\AppData\\Local\\Comfy-Desktop\\ComfyUI-Shared\\input","--output-directory","C:\\Users\\borna\\AppData\\Local\\Comfy-Desktop\\ComfyUI-Shared\\output"]}}"#;
        let folders = folders_from_system_stats(body);
        assert_eq!(folders.input_dir, r"C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Shared\input");
        assert_eq!(folders.output_dir, r"C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Shared\output");
        let view = view_ref_from_source("http://127.0.0.1:8188/view?filename=snowboarder.mp4&type=input").unwrap();
        assert_eq!(view.filename, "snowboarder.mp4");
        assert_eq!(view.folder_type, "input");
        let bare = view_ref_from_source("clips/drinking_unicorn.mp4").unwrap();
        assert_eq!(bare.subfolder, "clips");
        assert_eq!(bare.filename, "drinking_unicorn.mp4");
        assert!(view_ref_from_source(r"D:\Comfy\input\snowboarder.mp4").is_none());
    }

    #[test]
    fn sentences_split_on_punctuation() {
        let lines = speech_sentences("Hello there. How are you? Fine!");
        assert_eq!(lines, vec!["Hello there.", "How are you?", "Fine!"]);
    }

    #[test]
    fn subgraph_input_video_is_excluded_and_temp_video_wins_over_frame_dumps() {
        let mut frame_images = Vec::new();
        for index in 1..=25 {
            frame_images.push(json!({
                "filename": format!("ComfyUI_temp_pose_{index:05}_.png"),
                "subfolder": "",
                "type": "temp"
            }));
        }
        let entry = prompt(
            json!({
                "167:10": {"class_type": "SubgraphVideoReader", "inputs": {"file": "snowboarder.mp4"}},
                "167:49": {"class_type": "PreviewVideo"}
            }),
            json!({
                "167:10": {"videos": ["snowboarder.mp4"]},
                "167:48": {"images": frame_images},
                "167:49": {"gifs": [{"filename": "sam3_result.mp4", "subfolder": "", "type": "temp"}]}
            }),
        );
        let pick = pick_outputs(&entry);
        assert_eq!(pick.finals.len(), 1);
        assert_eq!(pick.finals[0].filename, "sam3_result.mp4");
        assert_eq!(pick.finals[0].folder_type, "temp");
        assert!(pick.finals.iter().all(|file| file.filename != "snowboarder.mp4"));

        let mut many_frames = Vec::new();
        for index in 1..=20 {
            many_frames.push(json!({
                "filename": format!("frame_{index:05}.png"),
                "subfolder": "",
                "type": "temp"
            }));
        }
        let frames_only = prompt(
            json!({"3": {"class_type": "PreviewImage"}}),
            json!({"3": {"images": many_frames}}),
        );
        let pick_frames = pick_outputs(&frames_only);
        assert_eq!(pick_frames.finals.len(), 12);
    }

    #[test]
    fn detect_comfy_shared_dirs_finds_desktop_shared_folders() {
        let root = std::env::temp_dir().join(format!("cllm-comfy-shared-{}", uuid::Uuid::new_v4()));
        let install = root.join("Comfy-Desktop").join("ComfyUI-Installs").join("ComfyUI").join("ComfyUI");
        let shared_in = root.join("Comfy-Desktop").join("ComfyUI-Shared").join("input");
        let shared_out = root.join("Comfy-Desktop").join("ComfyUI-Shared").join("output");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&shared_in).unwrap();
        std::fs::create_dir_all(&shared_out).unwrap();
        let empty = ComfyFolders { input_dir: String::new(), output_dir: String::new() };
        let resolved = detect_comfy_shared_dirs(&install, &empty);
        assert_eq!(resolved.input_dir, shared_in.display().to_string());
        assert_eq!(resolved.output_dir, shared_out.display().to_string());
        let _ = std::fs::remove_dir_all(&root);
    }
}
