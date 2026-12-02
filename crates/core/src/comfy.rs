//! ComfyUI workflow import: UI and API JSON, output classification, and the
//! prompt the Create tab sends. The shell does the HTTP.

use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowInput {
    pub node_id: String,
    pub name: String,
    pub kind: String,
    pub label: String,
    pub default_value: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub options: Vec<String>,
    /// Model file pickers and other loader settings, shown behind Advanced.
    #[serde(default)]
    pub advanced: bool,
    /// Every expanded node input this field writes, when it comes from a subgraph.
    #[serde(default)]
    pub targets: Vec<InputTarget>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputTarget {
    pub node_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowOutput {
    pub node_id: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedWorkflow {
    pub format: String,
    pub kind: String,
    pub inputs: Vec<WorkflowInput>,
    pub outputs: Vec<WorkflowOutput>,
    pub class_types: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredWorkflow {
    pub id: String,
    pub name: String,
    pub format: String,
    pub kind: String,
    #[serde(default)]
    pub sub_mode: String,
    pub tags: Vec<String>,
    pub inputs: Vec<WorkflowInput>,
    pub outputs: Vec<WorkflowOutput>,
    pub missing_nodes: Vec<String>,
    #[serde(default)]
    pub missing_files: Vec<String>,
    pub graph_path: String,
    pub created_at: String,
    #[serde(default)]
    pub sort_order: i64,
}

pub fn infer_workflow_sub_mode(kind: &str, name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    match kind {
        "image" => {
            if lower.contains("upscale") || lower.contains("seedvr") {
                "upscale"
            } else if lower.contains("background remove")
                || lower.contains("rembg")
                || lower.contains("cutout")
                || lower.contains("segment")
            {
                "cutout"
            } else if lower.contains("pose")
                || lower.contains("sdpose")
                || lower.contains("depth")
                || lower.contains("moge")
                || lower.contains("geometry")
            {
                "pose"
            } else if lower.contains("edit") || lower.contains("inpaint") {
                "edit"
            } else {
                "generate"
            }
        }
        "video" => {
            if lower.contains("upscale")
                || lower.contains("seedvr")
                || lower.contains("interpolat")
                || lower.contains("frame net")
            {
                "upscale"
            } else if lower.contains("inpaint")
                || lower.contains("segment")
                || lower.contains("sam3")
            {
                "inpaint"
            } else if lower.contains("motion transfer")
                || lower.contains("control")
                || lower.contains("pose")
                || lower.contains("sdpose")
            {
                "control"
            } else {
                "generate"
            }
        }
        "music" => "generate",
        "3d" => {
            if lower.contains("splat") || lower.contains("spz") || lower.contains("gaussian") {
                "splat"
            } else {
                "mesh"
            }
        }
        _ => "generate",
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateOutput {
    pub filename: String,
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub subfolder: String,
    #[serde(default)]
    pub folder_type: String,
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub class_type: String,
    #[serde(default)]
    pub preview: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRun {
    pub id: String,
    pub workflow_id: String,
    pub status: String,
    pub error: String,
    pub outputs: Vec<CreateOutput>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputValue {
    pub node_id: String,
    pub name: String,
    pub value: Value,
}

pub fn parse_workflow(value: &Value) -> Result<ParsedWorkflow, String> {
    let value = unwrap_workflow(value);
    if is_api_graph(&value) {
        parse_api(&value)
    } else if value.get("nodes").and_then(|item| item.as_array()).is_some() {
        parse_ui(&value, None)
    } else {
        Err("That file is not a ComfyUI workflow. Use a UI-format or API-format JSON.".into())
    }
}

pub fn parse_workflow_with_info(value: &Value, object_info: &Value) -> Result<ParsedWorkflow, String> {
    let value = unwrap_workflow(value);
    if is_api_graph(&value) {
        parse_api(&value)
    } else if value.get("nodes").and_then(|item| item.as_array()).is_some() {
        parse_ui(&value, Some(object_info))
    } else {
        Err("That file is not a ComfyUI workflow. Use a UI-format or API-format JSON.".into())
    }
}

pub fn missing_class_types(class_types: &[String], object_info: &Value) -> Vec<String> {
    let Some(map) = object_info.as_object() else {
        return Vec::new();
    };
    if map.is_empty() {
        return Vec::new();
    }
    let mut missing = class_types
        .iter()
        .filter(|name| !is_ui_only(name) && !is_uuid(name) && !map.contains_key(name.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    missing.sort();
    missing.dedup();
    missing
}

pub fn build_prompt(graph: &Value, object_info: Option<&Value>, overrides: &[InputValue]) -> Result<Value, String> {
    let graph = unwrap_workflow(graph);
    let mut prompt = if is_api_graph(&graph) {
        graph
    } else {
        crate::comfy_convert::ui_workflow_to_api(&graph, object_info)?
    };
    let Some(nodes) = prompt.as_object_mut() else {
        return Err("The workflow has no nodes to run.".into());
    };
    for change in overrides {
        let Some(node) = nodes.get_mut(&change.node_id) else {
            continue;
        };
        if let Some(inputs) = node.get_mut("inputs").and_then(|item| item.as_object_mut()) {
            if inputs.get(&change.name).and_then(|item| item.as_array()).is_some() {
                continue;
            }
            inputs.insert(change.name.clone(), change.value.clone());
        }
    }
    Ok(prompt)
}

pub fn batch_warning(inputs: &[WorkflowInput], overrides: &[InputValue]) -> Option<String> {
    for input in inputs {
        let name = input.name.to_ascii_lowercase();
        if !name.contains("batch") {
            continue;
        }
        let value = overrides
            .iter()
            .find(|item| item.node_id == input.node_id && item.name == input.name)
            .map(|item| &item.value)
            .unwrap_or(&input.default_value);
        let number = value.as_f64().or_else(|| value.as_i64().map(|item| item as f64));
        if number.is_some_and(|item| item > 1.0) {
            return Some(
                "Batch size is above 1. On a 12 GB card that often runs out of VRAM. Create uses 1 unless you raise it."
                    .into(),
            );
        }
    }
    None
}

fn unwrap_workflow(value: &Value) -> Value {
    if let Some(inner) = value.get("workflow") {
        if inner.get("nodes").is_some() || is_api_graph(inner) {
            return inner.clone();
        }
    }
    if let Some(inner) = value.get("prompt") {
        if is_api_graph(inner) {
            return inner.clone();
        }
    }
    value.clone()
}

fn is_api_graph(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if map.is_empty() || map.contains_key("nodes") {
        return false;
    }
    map.values().any(|node| {
        node.get("class_type").and_then(|item| item.as_str()).is_some()
            && node.get("inputs").and_then(|item| item.as_object()).is_some()
    })
}

fn parse_api(graph: &Value) -> Result<ParsedWorkflow, String> {
    let map = graph.as_object().ok_or("The API workflow has no nodes.")?;
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut class_types = Vec::new();
    for (id, node) in map {
        let Some(class_type) = node.get("class_type").and_then(|item| item.as_str()) else {
            continue;
        };
        if is_ui_only(class_type) || is_uuid(class_type) {
            continue;
        }
        class_types.push(class_type.to_string());
        if let Some(kind) = output_kind(class_type) {
            outputs.push(WorkflowOutput {
                node_id: id.clone(),
                kind: kind.into(),
            });
        }
        let Some(fields) = node.get("inputs").and_then(|item| item.as_object()) else {
            continue;
        };
        for (name, value) in fields {
            if value.as_array().is_some() {
                continue;
            }
            inputs.push(input_from_value(id, name, value));
        }
    }
    if class_types.is_empty() {
        return Err("The API workflow has no nodes.".into());
    }
    Ok(ParsedWorkflow {
        format: "api".into(),
        kind: choose_kind(&outputs),
        inputs,
        outputs,
        class_types,
    })
}

fn parse_ui(graph: &Value, object_info: Option<&Value>) -> Result<ParsedWorkflow, String> {
    let class_types = graph
        .get("nodes")
        .and_then(|item| item.as_array())
        .map(|nodes| visible_class_types(nodes, graph))
        .unwrap_or_default();
    let prompt = crate::comfy_convert::ui_workflow_to_api(graph, object_info).map_err(|error| error);
    let mut parsed = match prompt {
        Ok(prompt) => parse_api(&prompt)?,
        Err(error) => {
            if class_types.is_empty() {
                return Err(error);
            }
            ParsedWorkflow {
                format: "ui".into(),
                kind: "image".into(),
                inputs: Vec::new(),
                outputs: Vec::new(),
                class_types: Vec::new(),
            }
        }
    };
    parsed.format = "ui".into();
    if !class_types.is_empty() {
        parsed.class_types = class_types;
    }
    let form = crate::comfy_convert::form_inputs(graph, object_info);
    if !form.is_empty() {
        parsed.inputs = form;
    }
    Ok(parsed)
}

fn ui_to_api(graph: &Value, object_info: Option<&Value>) -> Result<Value, String> {
    let nodes = graph
        .get("nodes")
        .and_then(|item| item.as_array())
        .ok_or("The UI workflow has no nodes.")?;
    let links = graph.get("links").and_then(|item| item.as_array());
    let mut prompt = serde_json::Map::new();
    for node in nodes {
        let Some(id) = node.get("id") else {
            continue;
        };
        let id = match id {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => continue,
        };
        let Some(class_type) = node.get("type").and_then(|item| item.as_str()) else {
            continue;
        };
        if is_ui_only(class_type) || is_uuid(class_type) || subgraph_nodes(graph, class_type).is_some() {
            continue;
        }
        let widgets = node
            .get("widgets_values")
            .and_then(|item| item.as_array())
            .cloned()
            .unwrap_or_default();
        let inputs = collect_ui_inputs(node, class_type, &widgets, links, object_info);
        prompt.insert(
            id,
            json!({
                "class_type": class_type,
                "inputs": inputs,
            }),
        );
    }
    if prompt.is_empty() {
        return Err("The UI workflow has no nodes.".into());
    }
    Ok(Value::Object(prompt))
}

fn collect_ui_inputs(
    node: &Value,
    class_type: &str,
    widgets: &[Value],
    links: Option<&Vec<Value>>,
    object_info: Option<&Value>,
) -> Value {
    let mut inputs = serde_json::Map::new();
    let node_inputs = node.get("inputs").and_then(|item| item.as_array());
    if let Some(specs) = object_info.and_then(|info| info.get(class_type)) {
        let mut cursor = 0usize;
        for (name, spec) in info_inputs(specs) {
            if let Some(link) = linked_input(node_inputs, &name, links) {
                inputs.insert(name, link);
                continue;
            }
            if !is_widget_spec(&spec) {
                continue;
            }
            if let Some(value) = next_widget(widgets, &mut cursor, &name) {
                inputs.insert(name, value);
            }
        }
        return Value::Object(inputs);
    }
    if let Some(node_inputs) = node_inputs {
        let mut cursor = 0usize;
        let mut consumed = false;
        for slot in node_inputs {
            let Some(name) = slot.get("name").and_then(|item| item.as_str()) else {
                continue;
            };
            if let Some(link) = slot_link(slot, links) {
                inputs.insert(name.to_string(), link);
                continue;
            }
            if slot.get("widget").is_none() && slot.get("link").is_some() {
                continue;
            }
            if let Some(value) = next_widget(widgets, &mut cursor, name) {
                consumed = true;
                inputs.insert(name.to_string(), value);
            }
        }
        if consumed || widgets.is_empty() {
            return Value::Object(inputs);
        }
    }
    if let Some(names) = fallback_widget_names(class_type) {
        let mut cursor = 0usize;
        for name in names {
            if let Some(value) = next_widget(widgets, &mut cursor, name) {
                inputs.insert((*name).to_string(), value);
            }
        }
    }
    Value::Object(inputs)
}

fn info_inputs(spec: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for group in ["required", "optional"] {
        let Some(map) = spec.pointer(&format!("/input/{group}")).and_then(|item| item.as_object()) else {
            continue;
        };
        for (name, spec) in map {
            out.push((name.clone(), spec.clone()));
        }
    }
    out
}

fn is_widget_spec(spec: &Value) -> bool {
    let Some(items) = spec.as_array() else {
        return false;
    };
    match items.first() {
        Some(Value::Array(_)) => true,
        Some(Value::String(name)) => matches!(name.as_str(), "INT" | "FLOAT" | "STRING" | "BOOLEAN"),
        _ => false,
    }
}

fn linked_input(node_inputs: Option<&Vec<Value>>, name: &str, links: Option<&Vec<Value>>) -> Option<Value> {
    let node_inputs = node_inputs?;
    let slot = node_inputs.iter().find(|slot| slot.get("name").and_then(|item| item.as_str()) == Some(name))?;
    slot_link(slot, links)
}

fn slot_link(slot: &Value, links: Option<&Vec<Value>>) -> Option<Value> {
    let link_id = slot.get("link")?;
    if link_id.is_null() {
        return None;
    }
    let links = links?;
    for link in links {
        let row = link.as_array()?;
        if row.first()? == link_id {
            let from = row.get(1)?;
            let slot = row.get(2)?.as_u64().unwrap_or(0) as u32;
            let from_id = match from {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => continue,
            };
            return Some(json!([from_id, slot]));
        }
    }
    None
}

fn fallback_widget_names(class_type: &str) -> Option<&'static [&'static str]> {
    Some(match class_type {
        "KSampler" | "KSamplerAdvanced" => &["seed", "steps", "cfg", "sampler_name", "scheduler", "denoise"],
        "CLIPTextEncode" | "CLIPTextEncodeSDXL" => &["text"],
        "LoadImage" | "LoadImageMask" => &["image"],
        "LoadVideo" | "VHS_LoadVideo" => &["video"],
        "LoadAudio" | "VHS_LoadAudio" => &["audio"],
        "EmptyLatentImage" => &["width", "height", "batch_size"],
        "CheckpointLoaderSimple" => &["ckpt_name"],
        "SaveImage" | "SaveGLB" | "SaveGLTF" => &["filename_prefix"],
        _ => return None,
    })
}

fn input_from_value(node_id: &str, name: &str, value: &Value) -> WorkflowInput {
    let kind = kind_for(name, value);
    let (min, max, options) = bounds_for(&kind, value);
    WorkflowInput {
        node_id: node_id.to_string(),
        name: name.to_string(),
        label: label_for(name),
        kind,
        default_value: value.clone(),
        min,
        max,
        options,
        advanced: false,
        targets: Vec::new(),
    }
}

fn media_filename_kind(value: &Value) -> Option<&'static str> {
    let text = value.as_str()?.trim();
    if text.is_empty() || text.contains(' ') {
        return None;
    }
    let lower = text.rsplit(['/', '\\']).next().unwrap_or(text).to_ascii_lowercase();
    if lower.ends_with(".mp4") || lower.ends_with(".webm") || lower.ends_with(".mov") || lower.ends_with(".mkv") {
        Some("video")
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
    {
        Some("image")
    } else {
        None
    }
}

fn kind_for(name: &str, value: &Value) -> String {
    let key = name.to_ascii_lowercase();
    if let Some(kind) = media_filename_kind(value) {
        if key == "file" || key == "upload" || key == "mask" || key.contains("video") || key.contains("image") {
            return kind.into();
        }
    }
    if key.contains("image") {
        return "image".into();
    }
    if key.contains("video") {
        return "video".into();
    }
    if key.contains("audio") {
        return "audio".into();
    }
    if key == "seed" {
        return "seed".into();
    }
    if key.contains("sampler") || key.contains("scheduler") {
        return "sampler".into();
    }
    if key.contains("text") || key.contains("prompt") || key.contains("string") {
        return "text".into();
    }
    match value {
        Value::Number(_) => "number".into(),
        Value::String(text) if text.len() > 40 || text.contains(' ') => "text".into(),
        Value::String(_) => "other".into(),
        _ => "other".into(),
    }
}

fn bounds_for(kind: &str, value: &Value) -> (Option<f64>, Option<f64>, Vec<String>) {
    match kind {
        "number" | "seed" => {
            let current = value.as_f64().unwrap_or(0.0);
            (Some(0.0), Some((current.max(1.0) * 8.0).max(100.0)), Vec::new())
        }
        "sampler" => (None, None, Vec::new()),
        _ => (None, None, Vec::new()),
    }
}

fn label_for(name: &str) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for ch in name.replace('_', " ").chars() {
        if last_space {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        last_space = ch == ' ';
    }
    out
}

fn output_kind(class_type: &str) -> Option<&'static str> {
    let name = class_type.to_ascii_lowercase();
    if name.contains("glb")
        || name.contains("gltf")
        || name.contains("splat")
        || name.contains("spz")
        || name.contains("save3d")
        || name.contains("savemesh")
        || (name.contains("mesh") && name.contains("save"))
    {
        return Some("3d");
    }
    if name.contains("video") || name.contains("webp") && name.contains("save") {
        return Some("video");
    }
    if name.contains("audio") || name.contains("music") {
        return Some("music");
    }
    if name.contains("saveimage") || name.contains("previewimage") {
        return Some("image");
    }
    None
}

pub fn kind_from_class_types(types: &[String]) -> String {
    let outputs = types
        .iter()
        .filter_map(|name| {
            output_kind(name).map(|kind| WorkflowOutput {
                node_id: String::new(),
                kind: kind.into(),
            })
        })
        .collect::<Vec<_>>();
    choose_kind(&outputs)
}

fn choose_kind(outputs: &[WorkflowOutput]) -> String {
    const ORDER: &[&str] = &["3d", "video", "music", "image"];
    for kind in ORDER {
        if outputs.iter().any(|item| item.kind == *kind) {
            return (*kind).to_string();
        }
    }
    "image".into()
}

fn next_widget(widgets: &[Value], cursor: &mut usize, name: &str) -> Option<Value> {
    while widgets.get(*cursor).is_some_and(is_seed_mode_value) && name != "seed" {
        *cursor += 1;
    }
    let value = widgets.get(*cursor).cloned()?;
    *cursor += 1;
    if name == "control_after_generate" {
        return None;
    }
    if name == "seed" {
        if let Some(mode) = widgets.get(*cursor).and_then(|item| item.as_str()) {
            if is_seed_mode(mode) {
                *cursor += 1;
            }
        }
    }
    Some(value)
}

fn visible_class_types(nodes: &[Value], graph: &Value) -> Vec<String> {
    let mut out = Vec::new();
    push_class_types(nodes, graph, &mut out);
    out.sort();
    out.dedup();
    out
}

fn push_class_types(nodes: &[Value], graph: &Value, out: &mut Vec<String>) {
    for node in nodes {
        let Some(class_type) = node.get("type").and_then(|item| item.as_str()) else {
            continue;
        };
        if is_ui_only(class_type) {
            continue;
        }
        if let Some(inner) = subgraph_nodes(graph, class_type) {
            push_class_types(inner, graph, out);
            continue;
        }
        if is_uuid(class_type) {
            continue;
        }
        out.push(class_type.to_string());
    }
}

fn subgraph_nodes<'a>(graph: &'a Value, id: &str) -> Option<&'a Vec<Value>> {
    graph
        .pointer("/definitions/subgraphs")
        .and_then(|item| item.as_array())
        .and_then(|items| items.iter().find(|item| item.get("id").and_then(|value| value.as_str()) == Some(id)))
        .and_then(|item| item.get("nodes"))
        .and_then(|item| item.as_array())
}

fn is_ui_only(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "markdownnote" | "note" | "primitivenode" | "primitive" | "group" | "reroute" | "imagecompare"
    ) || name.contains("reroute")
        || name.starts_with("primitive")
}

fn is_uuid(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == 5
        && [parts[0].len(), parts[1].len(), parts[2].len(), parts[3].len(), parts[4].len()]
            == [8, 4, 4, 4, 12]
        && value.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-')
}

fn is_seed_mode(value: &str) -> bool {
    matches!(value, "fixed" | "randomize" | "increment" | "decrement")
}

fn is_seed_mode_value(value: &Value) -> bool {
    value.as_str().is_some_and(is_seed_mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_mesh_workflow_lands_under_3d_and_keeps_the_image_slot() {
        let graph = json!({
            "1": {"class_type": "LoadImage", "inputs": {"image": "photo.png"}},
            "2": {"class_type": "SaveGLB", "inputs": {"filename_prefix": "mesh", "image": ["1", 0]}}
        });
        let parsed = parse_workflow(&graph).unwrap();
        assert_eq!(parsed.format, "api");
        assert_eq!(parsed.kind, "3d");
        assert!(parsed.inputs.iter().any(|item| item.kind == "image" && item.node_id == "1"));
        assert!(!parsed.inputs.iter().any(|item| item.name == "image" && item.node_id == "2"));
    }

    #[test]
    fn image_only_graph_stays_under_image() {
        let graph = json!({
            "4": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "model.safetensors"}},
            "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "a cat", "clip": ["4", 1]}},
            "9": {"class_type": "SaveImage", "inputs": {"filename_prefix": "out", "images": ["8", 0]}}
        });
        let parsed = parse_workflow(&graph).unwrap();
        assert_eq!(parsed.kind, "image");
        let text = parsed.inputs.iter().find(|item| item.name == "text").unwrap();
        assert_eq!(text.kind, "text");
    }

    #[test]
    fn ui_workflow_skips_the_seed_mode_widget_and_classifies_video() {
        let graph = json!({
            "nodes": [
                {
                    "id": 3,
                    "type": "KSampler",
                    "widgets_values": [5, "randomize", 20, 7.5, "euler", "normal", 1],
                    "inputs": [
                        {"name": "model", "type": "MODEL", "link": 1},
                        {"name": "positive", "type": "CONDITIONING", "link": 2},
                        {"name": "negative", "type": "CONDITIONING", "link": 3},
                        {"name": "latent_image", "type": "LATENT", "link": 4}
                    ]
                },
                {"id": 9, "type": "VHS_VideoCombine", "widgets_values": ["video"], "inputs": []}
            ],
            "links": [
                [1, 4, 0, 3, 0, "MODEL"],
                [2, 6, 0, 3, 1, "CONDITIONING"],
                [3, 7, 0, 3, 2, "CONDITIONING"],
                [4, 5, 0, 3, 3, "LATENT"]
            ]
        });
        let parsed = parse_workflow(&graph).unwrap();
        assert_eq!(parsed.kind, "video");
        let seed = parsed.inputs.iter().find(|item| item.name == "seed").unwrap();
        assert_eq!(seed.default_value, json!(5));
        let steps = parsed.inputs.iter().find(|item| item.name == "steps").unwrap();
        assert_eq!(steps.default_value, json!(20));
        let prompt = build_prompt(&graph, None, &[InputValue {
            node_id: "3".into(),
            name: "steps".into(),
            value: json!(12),
        }]).unwrap();
        assert_eq!(prompt["3"]["inputs"]["steps"], 12);
        assert_eq!(prompt["3"]["inputs"]["model"], json!(["4", 0]));
    }

    #[test]
    fn missing_nodes_come_from_object_info_and_batch_warns() {
        let graph = json!({
            "1": {"class_type": "LoadImage", "inputs": {"image": "a.png"}},
            "2": {"class_type": "Pixal3D", "inputs": {"batch_size": 4, "image": ["1", 0]}},
            "3": {"class_type": "SaveGLB", "inputs": {"filename_prefix": "out", "mesh": ["2", 0]}}
        });
        let parsed = parse_workflow(&graph).unwrap();
        assert_eq!(parsed.kind, "3d");
        let info = json!({"LoadImage": {}, "SaveGLB": {}});
        assert_eq!(missing_class_types(&parsed.class_types, &info), vec!["Pixal3D".to_string()]);
        let warning = batch_warning(&parsed.inputs, &[]).unwrap();
        assert!(warning.contains("12 GB"));
    }

    #[test]
    fn qwen_image_workflow_skips_notes_and_maps_widgets_in_object_info_order() {
        let graph = json!({
            "definitions": {
                "subgraphs": [{
                    "id": "c291ceec-1111-4222-8333-444444444444",
                    "nodes": [
                        {"id": 1, "type": "MarkdownNote"},
                        {"id": 2, "type": "MissingQwenNode"}
                    ]
                }]
            },
            "nodes": [
                {"id": 1, "type": "MarkdownNote", "widgets_values": ["hello"]},
                {"id": 2, "type": "Note"},
                {"id": 3, "type": "PrimitiveNode"},
                {"id": 4, "type": "Reroute"},
                {"id": 5, "type": "c291ceec-1111-4222-8333-444444444444"},
                {
                    "id": 6,
                    "type": "CLIPLoader",
                    "widgets_values": [
                        447606998181262u64,
                        "randomize",
                        "qwen3vl_8b_int8_convrot.safetensors",
                        "qwen_image_2.1_vae_bf16.safetensors"
                    ]
                }
            ],
            "links": []
        });
        let info = json!({
            "CLIPLoader": {
                "input": {
                    "required": {
                        "seed": ["INT", {"default": 0}],
                        "clip_name": [["qwen3vl_8b_int8_convrot.safetensors"]],
                        "vae_name": [["qwen_image_2.1_vae_bf16.safetensors"]],
                        "device": [["cpu", "gpu"]]
                    }
                }
            }
        });
        let parsed = parse_workflow_with_info(&graph, &info).unwrap();
        assert_eq!(
            missing_class_types(&parsed.class_types, &info),
            vec!["MissingQwenNode".to_string()]
        );
        assert!(!parsed.class_types.iter().any(|name| name == "MarkdownNote" || is_uuid(name)));
        let seed = parsed.inputs.iter().find(|item| item.name == "seed").unwrap();
        assert_eq!(seed.default_value, json!(447606998181262u64));
        let clip = parsed.inputs.iter().find(|item| item.name == "clip_name").unwrap();
        assert_eq!(clip.default_value, json!("qwen3vl_8b_int8_convrot.safetensors"));
        let vae = parsed.inputs.iter().find(|item| item.name == "vae_name").unwrap();
        assert_eq!(vae.default_value, json!("qwen_image_2.1_vae_bf16.safetensors"));
        assert!(parsed.inputs.iter().all(|item| item.name != "device" || item.default_value != json!("qwen_image_2.1_vae_bf16.safetensors")));
    }
}
