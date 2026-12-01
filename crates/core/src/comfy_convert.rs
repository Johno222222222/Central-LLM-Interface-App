//! Turn a ComfyUI UI workflow into the API prompt ComfyUI actually runs.
//!
//! Subgraph instances are expanded the way the frontend does: inner nodes
//! become `{instance}:{inner}` and a value typed on the subgraph is written
//! onto every interior input that subgraph input feeds, including sockets
//! that are not widgets. Widget arrays follow `input_order` from object_info,
//! and a seed's control_after_generate value is not the next input.

use serde_json::{json, Map, Value};

use crate::comfy::{InputTarget, WorkflowInput};

const CONTROL: &[&str] = &["fixed", "randomize", "increment", "decrement"];

pub fn ui_workflow_to_api(graph: &Value, object_info: Option<&Value>) -> Result<Value, String> {
    let (nodes, links) = expand_graph(graph)?;
    let mut prompt = Map::new();
    for node in &nodes {
        let id = node_id(node);
        let class_type = node.get("type").and_then(|item| item.as_str()).unwrap_or("");
        if id.is_empty() || class_type.is_empty() || skip_node(node) {
            continue;
        }
        let inputs = api_inputs(node, &nodes, &links, object_info);
        prompt.insert(id, json!({ "class_type": class_type, "inputs": inputs }));
    }
    if prompt.is_empty() {
        return Err("The UI workflow has no nodes.".into());
    }
    Ok(Value::Object(prompt))
}

pub fn form_inputs(graph: &Value, object_info: Option<&Value>) -> Vec<WorkflowInput> {
    let mut fields = Vec::new();
    let defs = subgraph_defs(graph);
    let links = parse_links(graph.get("links"));
    let nodes = graph.get("nodes").and_then(|item| item.as_array()).cloned().unwrap_or_default();
    for node in &nodes {
        let class_type = node.get("type").and_then(|item| item.as_str()).unwrap_or("");
        if skip_node(node) {
            continue;
        }
        if let Some(def) = defs.get(class_type) {
            fields.extend(promoted_fields(node, def, object_info));
            continue;
        }
        fields.extend(node_fields(node, &links, object_info, false));
    }
    fields.sort_by_key(field_rank);
    fields
}

pub fn explain_queue_error(body: &Value) -> String {
    let mut lines = Vec::new();
    if let Some(nodes) = body.get("node_errors").and_then(|item| item.as_object()) {
        for (id, node) in nodes {
            let class_type = node.get("class_type").and_then(|item| item.as_str()).unwrap_or("node");
            let errors = node.get("errors").and_then(|item| item.as_array()).cloned().unwrap_or_default();
            if errors.is_empty() {
                lines.push(format!("{class_type} (node {id}) was rejected."));
            }
            for error in errors {
                lines.push(explain_node_error(id, class_type, &error));
            }
        }
    }
    if lines.is_empty() {
        let message = body
            .pointer("/error/message")
            .or_else(|| body.get("error"))
            .and_then(|item| item.as_str())
            .unwrap_or("Prompt outputs failed validation");
        return format!("ComfyUI rejected the workflow. {message}");
    }
    format!("ComfyUI rejected the workflow.\n{}", lines.join("\n"))
}

fn explain_node_error(id: &str, class_type: &str, error: &Value) -> String {
    let input = error
        .pointer("/extra_info/input_name")
        .or_else(|| error.get("details"))
        .and_then(|item| item.as_str())
        .unwrap_or("input");
    let received = error.pointer("/extra_info/received_value");
    let kind = error.get("type").and_then(|item| item.as_str()).unwrap_or("");
    let received_text = received.map(value_text).unwrap_or_default();
    match kind {
        "value_not_in_list" => format!(
            "{class_type} (node {id}): {input} {received_text}is not one of the files ComfyUI has installed."
        ),
        "required_input_missing" => format!("{class_type} (node {id}): missing {input}."),
        "bad_linked_input" | "return_type_mismatch" => {
            format!("{class_type} (node {id}): {input} is connected to the wrong kind of node.")
        }
        _ => {
            let message = error.get("message").and_then(|item| item.as_str()).unwrap_or("rejected");
            format!("{class_type} (node {id}): {input} {message}.{received_text}")
        }
    }
}

fn value_text(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    if text.is_empty() {
        String::new()
    } else {
        format!("'{text}' ")
    }
}

fn expand_graph(graph: &Value) -> Result<(Vec<Value>, Vec<Link>), String> {
    let defs = subgraph_defs(graph);
    let mut nodes = graph.get("nodes").and_then(|item| item.as_array()).cloned().unwrap_or_default();
    let mut links = parse_links(graph.get("links"));
    if nodes.is_empty() {
        return Err("The UI workflow has no nodes.".into());
    }
    for _ in 0..8 {
        let mut next = Vec::new();
        let mut grew = false;
        let snapshot = nodes.clone();
        for node in snapshot {
            let class_type = node.get("type").and_then(|item| item.as_str()).unwrap_or("");
            if let Some(def) = defs.get(class_type) {
                if node.get("mode").and_then(|item| item.as_i64()) == Some(2) {
                    continue;
                }
                grew = true;
                let (inner, extra, output_rewrites) = expand_instance(&node, def, &links);
                for link in &mut links {
                    if link.origin_id == node_id(&node) {
                        if let Some((id, slot)) = output_rewrites.get(&link.origin_slot) {
                            link.origin_id = id.clone();
                            link.origin_slot = *slot;
                        }
                    }
                }
                links.retain(|link| link.target_id != node_id(&node) && link.origin_id != node_id(&node));
                links.extend(extra);
                next.extend(inner);
            } else {
                next.push(node);
            }
        }
        nodes = next;
        if !grew {
            break;
        }
    }
    Ok((nodes, links))
}

fn expand_instance(instance: &Value, def: &Value, outer_links: &[Link]) -> (Vec<Value>, Vec<Link>, std::collections::HashMap<i64, (String, i64)>) {
    let prefix = node_id(instance);
    let mut idmap = std::collections::HashMap::<String, String>::new();
    let mut inner_nodes = Vec::new();
    for node in def.get("nodes").and_then(|item| item.as_array()).into_iter().flatten() {
        let id = node_id(node);
        if id.is_empty() || is_boundary(&id) || skip_node(node) {
            continue;
        }
        let new_id = format!("{prefix}:{id}");
        idmap.insert(id, new_id.clone());
        let mut copy = node.clone();
        copy["id"] = json!(new_id);
        if let Some(inputs) = copy.get_mut("inputs").and_then(|item| item.as_array_mut()) {
            for input in inputs {
                input.as_object_mut().map(|item| item.insert("link".into(), Value::Null));
            }
        }
        inner_nodes.push(copy);
    }
    let def_links = parse_links(def.get("links"));
    let mut extra = Vec::new();
    let mut next_link = outer_links.iter().map(|link| link.id).max().unwrap_or(0) + 10_000;
    for link in &def_links {
        if is_boundary(&link.origin_id) || is_boundary(&link.target_id) {
            continue;
        }
        let Some(origin) = idmap.get(&link.origin_id) else { continue };
        let Some(target) = idmap.get(&link.target_id) else { continue };
        let id = next_link;
        next_link += 1;
        extra.push(Link {
            id,
            origin_id: origin.clone(),
            origin_slot: link.origin_slot,
            target_id: target.clone(),
            target_slot: link.target_slot,
        });
        if let Some(node) = inner_nodes.iter_mut().find(|node| node_id(node) == *target) {
            set_input_link(node, link.target_slot, id);
        }
    }
    let host_values = widget_array(instance);
    let instance_inputs = instance.get("inputs").and_then(|item| item.as_array());
    let def_inputs = def.get("inputs").and_then(|item| item.as_array()).cloned().unwrap_or_default();
    for (index, input) in def_inputs.iter().enumerate() {
        let slot = index as i64;
        let name = input.get("name").and_then(|item| item.as_str()).unwrap_or("");
        let external = instance_inputs.and_then(|items| {
            items.iter().find(|item| item.get("name").and_then(|value| value.as_str()) == Some(name))
                .and_then(|item| item.get("link"))
                .filter(|item| !item.is_null())
        });
        let external_source = external.and_then(|link_id| link_id.as_i64()).and_then(|link_id| {
            outer_links.iter().find(|link| link.id == link_id).map(|link| (link.origin_id.clone(), link.origin_slot))
        });
        let targets: Vec<&Link> = def_links.iter().filter(|link| link.origin_id == "-10" && link.origin_slot == slot).collect();
        for target in targets {
            let Some(new_target) = idmap.get(&target.target_id) else { continue };
            let Some(node) = inner_nodes.iter_mut().find(|node| node_id(node) == *new_target) else { continue };
            let input_name = input_name_at(def, &target.target_id, target.target_slot).unwrap_or_else(|| name.to_string());
            if let Some((origin, origin_slot)) = &external_source {
                let id = next_link;
                next_link += 1;
                extra.push(Link {
                    id,
                    origin_id: origin.clone(),
                    origin_slot: *origin_slot,
                    target_id: new_target.clone(),
                    target_slot: target.target_slot,
                });
                set_input_link(node, target.target_slot, id);
            } else if let Some(value) = host_values.get(index) {
                force_input(node, &input_name, value.clone());
            }
        }
    }
    let mut output_rewrites = std::collections::HashMap::new();
    for link in &def_links {
        if link.target_id == "-20" {
            if let Some(origin) = idmap.get(&link.origin_id) {
                output_rewrites.insert(link.target_slot, (origin.clone(), link.origin_slot));
            }
        }
    }
    (inner_nodes, extra, output_rewrites)
}

fn api_inputs(node: &Value, nodes: &[Value], links: &[Link], object_info: Option<&Value>) -> Value {
    let mut inputs = Map::new();
    let class_type = node.get("type").and_then(|item| item.as_str()).unwrap_or("");
    let pairs = widget_pairs(node, class_type, object_info);
    if let Some(list) = node.get("inputs").and_then(|item| item.as_array()) {
        for slot in list {
            let Some(name) = slot.get("name").and_then(|item| item.as_str()) else { continue };
            if let Some(link_id) = slot.get("link").and_then(|item| item.as_i64()) {
                if let Some(source) = resolve_link(link_id, nodes, links) {
                    match source {
                        Source::Link(id, slot) => {
                            inputs.insert(name.to_string(), json!([id, slot]));
                        }
                        Source::Value(value) => {
                            inputs.insert(name.to_string(), value);
                        }
                    }
                    continue;
                }
            }
        }
    }
    if let Some(forced) = node.get("_forced").and_then(|item| item.as_object()) {
        for (name, value) in forced {
            inputs.insert(name.clone(), value.clone());
        }
    }
    for (name, value) in pairs {
        if inputs.contains_key(&name) {
            continue;
        }
        if value.as_str() == Some("") && !name_is_text(&name) {
            continue;
        }
        inputs.insert(name, value);
    }
    Value::Object(inputs)
}

enum Source {
    Link(String, i64),
    Value(Value),
}

fn resolve_link(link_id: i64, nodes: &[Value], links: &[Link]) -> Option<Source> {
    let mut link = links.iter().find(|item| item.id == link_id)?;
    for _ in 0..12 {
        let Some(origin) = nodes.iter().find(|node| node_id(node) == link.origin_id) else {
            return Some(Source::Link(link.origin_id.clone(), link.origin_slot));
        };
        let class_type = origin.get("type").and_then(|item| item.as_str()).unwrap_or("");
        if is_reroute(class_type) {
            let next = origin.get("inputs").and_then(|item| item.as_array())?.first()?.get("link")?.as_i64()?;
            link = links.iter().find(|item| item.id == next)?;
            continue;
        }
        if is_primitive(class_type) {
            return widget_array(origin).into_iter().next().map(Source::Value);
        }
        return Some(Source::Link(link.origin_id.clone(), link.origin_slot));
    }
    None
}

fn widget_pairs(node: &Value, class_type: &str, object_info: Option<&Value>) -> Vec<(String, Value)> {
    let values = widget_array(node);
    if let Some(map) = node.get("widgets_values").and_then(|item| item.as_object()) {
        return map.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
    }
    if let Some(schema) = object_info.and_then(|info| info.get(class_type)) {
        let ordered = ordered_specs(schema);
        if ordered.iter().any(|(_, spec)| is_widget(spec)) {
            return walk_specs(&ordered, &values);
        }
    }
    fallback_pairs(node, class_type, &values)
}

fn walk_specs(ordered: &[(String, Value)], values: &[Value]) -> Vec<(String, Value)> {
    let mut cursor = 0usize;
    let mut pairs = Vec::new();
    for (index, (name, spec)) in ordered.iter().enumerate() {
        if !is_widget(spec) {
            continue;
        }
        let Some(value) = values.get(cursor).cloned() else { break };
        cursor += 1;
        let next_spec = ordered.iter().skip(index + 1).find(|(_, spec)| is_widget(spec)).map(|(_, spec)| spec);
        if cursor < values.len() && control_companion(name, spec, &values[cursor], next_spec) {
            cursor += 1;
        }
        pairs.push((name.clone(), value));
    }
    pairs
}

fn ordered_specs(schema: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for section in ["required", "optional"] {
        let Some(map) = schema.pointer(&format!("/input/{section}")).and_then(|item| item.as_object()) else {
            continue;
        };
        let order = schema
            .pointer(&format!("/input_order/{section}"))
            .and_then(|item| item.as_array())
            .map(|items| items.iter().filter_map(|item| item.as_str()).map(str::to_string).collect::<Vec<_>>());
        let mut names: Vec<String> = map.keys().cloned().collect();
        if let Some(order) = order {
            let mut listed = order.into_iter().filter(|name| map.contains_key(name)).collect::<Vec<_>>();
            for name in names {
                if !listed.contains(&name) {
                    listed.push(name);
                }
            }
            names = listed;
        }
        for name in names {
            if let Some(spec) = map.get(&name) {
                out.push((name, spec.clone()));
            }
        }
    }
    out
}

fn is_widget(spec: &Value) -> bool {
    let Some(items) = spec.as_array() else { return false };
    let options = items.get(1).and_then(|item| item.as_object());
    if options.is_some_and(|item| item.get("forceInput").and_then(|v| v.as_bool()) == Some(true)) {
        return false;
    }
    match items.first() {
        Some(Value::Array(_)) => true,
        Some(Value::String(name)) => matches!(name.as_str(), "INT" | "FLOAT" | "STRING" | "BOOLEAN" | "COMBO"),
        _ => false,
    }
}

fn control_companion(name: &str, spec: &Value, next: &Value, next_spec: Option<&Value>) -> bool {
    let Some(text) = next.as_str() else { return false };
    if !CONTROL.contains(&text) {
        return false;
    }
    let options = spec.as_array().and_then(|items| items.get(1)).and_then(|item| item.as_object());
    if let Some(flag) = options.and_then(|item| item.get("control_after_generate")).and_then(|item| item.as_bool()) {
        return flag;
    }
    let kind = spec.as_array().and_then(|items| items.first()).and_then(|item| item.as_str());
    if kind != Some("INT") || (name != "seed" && name != "noise_seed" && !name.ends_with(".seed")) {
        return false;
    }
    !combo_lists(next_spec, text)
}

fn combo_lists(spec: Option<&Value>, value: &str) -> bool {
    let Some(items) = spec.and_then(|item| item.as_array()) else { return false };
    match items.first() {
        Some(Value::Array(options)) => options.iter().any(|item| item.as_str() == Some(value)),
        Some(Value::String(kind)) if kind == "COMBO" => items
            .get(1)
            .and_then(|item| item.get("options"))
            .and_then(|item| item.as_array())
            .is_some_and(|options| options.iter().any(|item| item.as_str() == Some(value))),
        _ => false,
    }
}

fn fallback_pairs(node: &Value, class_type: &str, values: &[Value]) -> Vec<(String, Value)> {
    let names = match class_type {
        "KSampler" | "KSamplerAdvanced" => vec!["seed", "steps", "cfg", "sampler_name", "scheduler", "denoise"],
        "CLIPTextEncode" | "CLIPTextEncodeSDXL" => vec!["text"],
        "LoadImage" | "LoadImageMask" => vec!["image"],
        "LoadVideo" | "VHS_LoadVideo" => vec!["video"],
        "LoadAudio" | "VHS_LoadAudio" => vec!["audio"],
        "EmptyLatentImage" => vec!["width", "height", "batch_size"],
        "CheckpointLoaderSimple" => vec!["ckpt_name"],
        "SaveImage" | "SaveGLB" | "SaveGLTF" | "SaveImageAdvanced" | "SaveAudioAdvanced" | "SaveVideo" => vec!["filename_prefix"],
        _ => node
            .get("inputs")
            .and_then(|item| item.as_array())
            .map(|items| {
                items.iter().filter_map(|item| {
                    if item.get("widget").is_none() {
                        return None;
                    }
                    item.get("name").and_then(|value| value.as_str())
                }).collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    };
    let mut cursor = 0usize;
    let mut pairs = Vec::new();
    for name in names {
        let Some(value) = values.get(cursor).cloned() else { break };
        cursor += 1;
        if name == "seed" || name == "noise_seed" {
            if values.get(cursor).and_then(|item| item.as_str()).is_some_and(|item| CONTROL.contains(&item)) {
                cursor += 1;
            }
        }
        if class_type.starts_with("LoadImage") && value.as_str() == Some("image") {
            continue;
        }
        pairs.push((name.to_string(), value));
    }
    pairs
}

fn node_fields(node: &Value, links: &[Link], object_info: Option<&Value>, advanced_models: bool) -> Vec<WorkflowInput> {
    let class_type = node.get("type").and_then(|item| item.as_str()).unwrap_or("");
    let id = node_id(node);
    let pairs = widget_pairs(node, class_type, object_info);
    let schema = object_info.and_then(|info| info.get(class_type));
    let linked: Vec<String> = node
        .get("inputs")
        .and_then(|item| item.as_array())
        .map(|items| {
            items.iter().filter_map(|item| {
                if item.get("link").and_then(|value| value.as_i64()).is_some() {
                    item.get("name").and_then(|value| value.as_str()).map(str::to_string)
                } else {
                    None
                }
            }).collect()
        })
        .unwrap_or_default();
    let _ = links;
    pairs
        .into_iter()
        .filter(|(name, value)| !(class_type.starts_with("LoadImage") && value.as_str() == Some("image") && name != "image"))
        .filter(|(name, _)| !linked.iter().any(|item| item == name))
        .map(|(name, value)| {
            field_from(&id, &name, &value, spec_named(schema, &name), false, Vec::new(), advanced_models, "")
        })
        .collect()
}

fn promoted_fields(instance: &Value, def: &Value, object_info: Option<&Value>) -> Vec<WorkflowInput> {
    let values = widget_array(instance);
    let instance_inputs = instance.get("inputs").and_then(|item| item.as_array());
    let prefix = node_id(instance);
    let mut fields = Vec::new();
    let inputs = def.get("inputs").and_then(|item| item.as_array()).cloned().unwrap_or_default();
    for (index, input) in inputs.iter().enumerate() {
        let name = input.get("name").and_then(|item| item.as_str()).unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let linked = instance_inputs.and_then(|items| {
            items.iter().find(|item| item.get("name").and_then(|value| value.as_str()) == Some(name.as_str()))
                .and_then(|item| item.get("link"))
                .and_then(|item| item.as_i64())
        });
        if linked.is_some() {
            continue;
        }
        let value = values.get(index).cloned().unwrap_or(Value::Null);
        let input_type = input.get("type").and_then(|item| item.as_str()).unwrap_or("");
        let targets = promoted_targets(def, &prefix, index as i64);
        let spec = targets.first().and_then(|target| {
            let inner_id = target.node_id.split(':').next_back()?;
            let node = def.get("nodes")?.as_array()?.iter().find(|node| node_id(node) == inner_id)?;
            let class_type = node.get("type")?.as_str()?;
            spec_named(object_info.and_then(|info| info.get(class_type)), &target.name)
        });
        let title = instance.get("title").and_then(|item| item.as_str()).unwrap_or("");
        let mut field = field_from(&prefix, &name, &value, spec, true, targets, true, title);
        if field.kind == "other" {
            field.kind = kind_from_type(input_type, &name, &value);
        }
        fields.push(field);
    }
    fields
}

fn promoted_targets(def: &Value, prefix: &str, slot: i64) -> Vec<InputTarget> {
    let mut targets = Vec::new();
    for link in parse_links(def.get("links")) {
        if link.origin_id != "-10" || link.origin_slot != slot {
            continue;
        }
        let Some(name) = input_name_at(def, &link.target_id, link.target_slot) else { continue };
        targets.push(InputTarget {
            node_id: format!("{prefix}:{}", link.target_id),
            name,
        });
    }
    targets
}

fn field_from(
    node_id: &str,
    name: &str,
    value: &Value,
    spec: Option<Value>,
    promoted: bool,
    targets: Vec<InputTarget>,
    allow_advanced: bool,
    title: &str,
) -> WorkflowInput {
    let options = combo_options(spec.as_ref());
    let mut kind = kind_for_field(name, value, spec.as_ref());
    let plumbing = is_plumbing_field(name);
    let advanced = plumbing || (allow_advanced && is_model_field(name, &options));
    if advanced && !plumbing {
        kind = "model".into();
    }
    if promoted && matches!(kind.as_str(), "text") {
        kind = "text".into();
    }
    let mut label = label_for(name.rsplit('.').next().unwrap_or(name));
    if !title.is_empty() {
        label = format!("{label} · {title}");
    }
    WorkflowInput {
        node_id: node_id.to_string(),
        name: name.to_string(),
        kind,
        label,
        default_value: value.clone(),
        min: None,
        max: None,
        options,
        advanced,
        targets,
    }
}

fn filename_media_kind(value: &Value) -> Option<&'static str> {
    let text = value.as_str()?.trim();
    if text.is_empty() || text.contains(' ') {
        return None;
    }
    let lower = text.rsplit(['/', '\\']).next().unwrap_or(text).to_ascii_lowercase();
    if lower.ends_with(".mp4") || lower.ends_with(".webm") || lower.ends_with(".mov") || lower.ends_with(".mkv") {
        Some("video")
    } else if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".webp") || lower.ends_with(".gif") {
        Some("image")
    } else {
        None
    }
}

fn kind_for_field(name: &str, value: &Value, spec: Option<&Value>) -> String {
    let spec_type = spec.and_then(|item| item.as_array()).and_then(|items| items.first()).and_then(|item| item.as_str()).unwrap_or("");
    let key = name.to_ascii_lowercase();
    if spec_type == "BOOLEAN" || value.is_boolean() {
        return "boolean".into();
    }
    if key == "seed" || key == "noise_seed" || key.ends_with("seed") {
        return "seed".into();
    }
    if key.contains("sampler") || key.contains("scheduler") {
        return "sampler".into();
    }
    if is_model_field(name, &combo_options(spec)) {
        return "model".into();
    }
    if let Some(kind) = filename_media_kind(value) {
        if key == "file" || key == "upload" || key == "mask" || key.contains("video") || key.contains("image") {
            return kind.into();
        }
    }
    if key.contains("video") {
        return "video".into();
    }
    if key.contains("audio") {
        return "audio".into();
    }
    if key == "image" || key.ends_with("_image") || (key.contains("image") && !key.contains("image_")) {
        return "image".into();
    }
    if spec_type == "STRING" || key.contains("prompt") || key.contains("text") || key.contains("tag") || key.contains("lyric") || key.contains("caption") {
        return "text".into();
    }
    if spec_type == "INT" || spec_type == "FLOAT" || value.is_number() {
        return "number".into();
    }
    "other".into()
}

fn kind_from_type(input_type: &str, name: &str, value: &Value) -> String {
    match input_type {
        "STRING" => "text".into(),
        "INT" | "FLOAT" => {
            if name.to_ascii_lowercase().contains("seed") { "seed".into() } else { "number".into() }
        }
        "BOOLEAN" => "boolean".into(),
        "COMBO" => "sampler".into(),
        "IMAGE" => "image".into(),
        "VIDEO" => "video".into(),
        "AUDIO" => "audio".into(),
        _ => kind_for_field(name, value, None),
    }
}

fn name_is_text(name: &str) -> bool {
    let key = name.to_ascii_lowercase();
    key.contains("prompt") || key.contains("text") || key.contains("tag") || key.contains("lyric") || key.contains("caption")
}

fn is_model_field(name: &str, options: &[String]) -> bool {
    let key = name.to_ascii_lowercase();
    let named = key.contains("ckpt") || key.contains("vae") || key.contains("clip") || key.contains("unet")
        || key.contains("lora") || key.contains("text_encoder") || key.contains("model_name") || key.ends_with("_name");
    let files = options.iter().any(|item| {
        let lower = item.to_ascii_lowercase();
        lower.ends_with(".safetensors") || lower.ends_with(".gguf") || lower.ends_with(".ckpt") || lower.ends_with(".pt") || lower.ends_with(".pth") || lower.ends_with(".bin")
    });
    named || files
}

fn combo_options(spec: Option<&Value>) -> Vec<String> {
    let Some(items) = spec.and_then(|item| item.as_array()) else { return Vec::new() };
    if let Some(Value::Array(options)) = items.first() {
        return options.iter().filter_map(|item| item.as_str().map(str::to_string)).collect();
    }
    items.get(1).and_then(|item| item.get("options")).and_then(|item| item.as_array())
        .map(|options| options.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn spec_named(schema: Option<&Value>, name: &str) -> Option<Value> {
    let schema = schema?;
    for section in ["required", "optional"] {
        if let Some(spec) = schema.pointer(&format!("/input/{section}/{name}")) {
            return Some(spec.clone());
        }
    }
    None
}

pub fn class_types_of_prompt(prompt: &Value) -> Vec<String> {
    let mut types = prompt
        .as_object()
        .map(|nodes| {
            nodes
                .values()
                .filter_map(|node| node.get("class_type").and_then(|item| item.as_str()).map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    types.sort();
    types.dedup();
    types
}

pub fn form_from_api_prompt(prompt: &Value, object_info: Option<&Value>) -> Vec<WorkflowInput> {
    let mut fields = Vec::new();
    let Some(nodes) = prompt.as_object() else {
        return fields;
    };
    for (id, node) in nodes {
        let class_type = node.get("class_type").and_then(|item| item.as_str()).unwrap_or("");
        let Some(inputs) = node.get("inputs").and_then(|item| item.as_object()) else {
            continue;
        };
        let schema = object_info.and_then(|info| info.get(class_type));
        for (name, value) in inputs {
            if is_link(value) {
                continue;
            }
            let title = node
                .get("_meta")
                .and_then(|item| item.get("title"))
                .and_then(|item| item.as_str())
                .filter(|item| !item.is_empty())
                .unwrap_or(class_type);
            fields.push(field_from(id, name, value, spec_named(schema, name), false, Vec::new(), true, title));
        }
    }
    fields.sort_by_key(field_rank);
    fields
}

pub fn apply_prompt_overrides(prompt: &mut Value, overrides: &[crate::comfy::InputValue]) {
    let Some(nodes) = prompt.as_object_mut() else {
        return;
    };
    for change in overrides {
        let Some(inputs) = nodes
            .get_mut(&change.node_id)
            .and_then(|node| node.get_mut("inputs"))
            .and_then(|item| item.as_object_mut())
        else {
            continue;
        };
        if is_blank_override(&change.value) || inputs.get(&change.name).is_some_and(is_link) {
            continue;
        }
        inputs.insert(change.name.clone(), change.value.clone());
    }
}

fn is_blank_override(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

fn is_plumbing_field(name: &str) -> bool {
    let key = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
    key == "expression" || key.contains("viewport")
}

fn is_link(value: &Value) -> bool {
    let Some(row) = value.as_array() else {
        return false;
    };
    row.len() == 2
        && row.first().and_then(|item| item.as_str()).is_some()
        && row.get(1).is_some_and(|item| item.as_i64().is_some() || item.as_u64().is_some())
}

pub fn missing_model_files(inputs: &[WorkflowInput]) -> Vec<String> {
    let mut missing = Vec::new();
    for input in inputs {
        if input.kind != "model" || input.options.is_empty() {
            continue;
        }
        let Some(value) = input.default_value.as_str() else { continue };
        if value.is_empty() || input.options.iter().any(|item| item == value) {
            continue;
        }
        missing.push(format!("{value} ({})", input.label));
    }
    missing.sort();
    missing.dedup();
    missing
}

fn field_rank(input: &WorkflowInput) -> (u8, String) {
    let group = if input.advanced {
        4
    } else {
        match input.kind.as_str() {
            "text" => 0,
            "image" | "video" | "audio" => 1,
            "seed" | "sampler" | "number" | "boolean" => 2,
            _ => 3,
        }
    };
    (group, input.label.clone())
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

fn widget_array(node: &Value) -> Vec<Value> {
    node.get("widgets_values").and_then(|item| item.as_array()).cloned().unwrap_or_default()
}

fn set_input_link(node: &mut Value, slot: i64, link_id: i64) {
    let Some(inputs) = node.get_mut("inputs").and_then(|item| item.as_array_mut()) else { return };
    if let Some(input) = inputs.get_mut(slot as usize).and_then(|item| item.as_object_mut()) {
        input.insert("link".into(), json!(link_id));
    }
}

fn force_input(node: &mut Value, name: &str, value: Value) {
    let forced = node.as_object_mut().unwrap().entry("_forced").or_insert_with(|| json!({}));
    if let Some(map) = forced.as_object_mut() {
        map.insert(name.to_string(), value);
    }
}

fn input_name_at(def: &Value, target: &str, slot: i64) -> Option<String> {
    let nodes = def.get("nodes")?.as_array()?;
    let node = nodes.iter().find(|node| node_id(node) == target)?;
    node.get("inputs")?.as_array()?.get(slot as usize)?.get("name")?.as_str().map(str::to_string)
}

#[derive(Clone)]
struct Link {
    id: i64,
    origin_id: String,
    origin_slot: i64,
    target_id: String,
    target_slot: i64,
}

fn parse_links(value: Option<&Value>) -> Vec<Link> {
    let Some(items) = value.and_then(|item| item.as_array()) else { return Vec::new() };
    items.iter().filter_map(parse_link).collect()
}

fn parse_link(value: &Value) -> Option<Link> {
    if let Some(row) = value.as_array() {
        return Some(Link {
            id: row.first()?.as_i64()?,
            origin_id: id_value(row.get(1)?)?,
            origin_slot: row.get(2)?.as_i64().unwrap_or(0),
            target_id: id_value(row.get(3)?)?,
            target_slot: row.get(4)?.as_i64().unwrap_or(0),
        });
    }
    Some(Link {
        id: value.get("id")?.as_i64()?,
        origin_id: id_value(value.get("origin_id")?)?,
        origin_slot: value.get("origin_slot").and_then(|item| item.as_i64()).unwrap_or(0),
        target_id: id_value(value.get("target_id")?)?,
        target_slot: value.get("target_slot").and_then(|item| item.as_i64()).unwrap_or(0),
    })
}

fn subgraph_defs(graph: &Value) -> std::collections::HashMap<String, Value> {
    let mut defs = std::collections::HashMap::new();
    collect_defs(graph.get("definitions").and_then(|item| item.get("subgraphs")), &mut defs);
    defs
}

fn collect_defs(value: Option<&Value>, defs: &mut std::collections::HashMap<String, Value>) {
    let Some(items) = value.and_then(|item| item.as_array()) else { return };
    for item in items {
        let Some(id) = item.get("id").and_then(|value| value.as_str()) else { continue };
        defs.insert(id.to_string(), item.clone());
        collect_defs(item.get("definitions").and_then(|value| value.get("subgraphs")), defs);
    }
}

fn node_id(node: &Value) -> String {
    node.get("id").and_then(id_value).unwrap_or_default()
}

fn id_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn is_boundary(id: &str) -> bool {
    id == "-10" || id == "-20"
}

fn skip_node(node: &Value) -> bool {
    let class_type = node.get("type").and_then(|item| item.as_str()).unwrap_or("");
    if class_type.is_empty() || is_ui_only(class_type) || is_reroute(class_type) {
        return true;
    }
    node.get("mode").and_then(|item| item.as_i64()) == Some(2)
}

fn is_ui_only(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("primitive") || is_stripped_class(&name)
}

/// Preview and widget-only nodes. ComfyUI's own graphToPrompt omits these once
/// the page is ready. They are also removed here so a half-loaded page cannot
/// queue PrimitiveNode or ImageCompare.
/// Copy a primitive widget's value onto every input that links to it, then drop the node.
/// ComfyUI Desktop 0.47 keeps PrimitiveInt and PrimitiveString in the API prompt.
/// Aborting on those names blocked Create even while Desktop was running.
pub fn inline_primitives(prompt: &mut Value) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    for _ in 0..64 {
        let ids = primitive_node_ids(prompt);
        if ids.is_empty() {
            return Ok(notes);
        }
        let mut progressed = false;
        for id in ids {
            match primitive_resolution(prompt, &id) {
                Some(resolution) => {
                    let class_type = node_class(prompt, &id);
                    let title = node_title(prompt, &id);
                    rewrite_links_to(prompt, &id, &resolution);
                    if let Some(object) = prompt.as_object_mut() {
                        object.remove(&id);
                    }
                    notes.push(format!("Inlined {class_type} node {id} ({title})."));
                    progressed = true;
                    break;
                }
                None => {}
            }
        }
        if !progressed {
            let id = primitive_node_ids(prompt)
                .into_iter()
                .next()
                .unwrap_or_else(|| "?".into());
            return Err(format!(
                "Could not read a value for {} node {id} ({}). The widget was empty after ComfyUI converted the workflow.",
                node_class(prompt, &id),
                node_title(prompt, &id)
            ));
        }
    }
    Err("Could not finish inlining primitive widgets.".into())
}

fn primitive_node_ids(prompt: &Value) -> Vec<String> {
    prompt
        .as_object()
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|(id, node)| {
                    let class_type = node.get("class_type").and_then(|item| item.as_str()).unwrap_or("");
                    if is_primitive_class(class_type) {
                        Some(id.clone())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn is_primitive_class(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "primitivenode" || name.starts_with("primitive")
}

fn node_class(prompt: &Value, id: &str) -> String {
    prompt
        .get(id)
        .and_then(|node| node.get("class_type"))
        .and_then(|item| item.as_str())
        .unwrap_or("Primitive")
        .to_string()
}

fn node_title(prompt: &Value, id: &str) -> String {
    prompt
        .get(id)
        .and_then(|node| node.get("_meta"))
        .and_then(|item| item.get("title"))
        .and_then(|item| item.as_str())
        .filter(|item| !item.is_empty())
        .unwrap_or("untitled")
        .to_string()
}

fn primitive_resolution(prompt: &Value, id: &str) -> Option<Value> {
    let inputs = prompt.get(id)?.get("inputs")?.as_object()?;
    let chosen = inputs
        .get("value")
        .or_else(|| {
            inputs.iter().find_map(|(name, value)| {
                let key = name.to_ascii_lowercase();
                if key.contains("control_after_generate") {
                    None
                } else {
                    Some(value)
                }
            })
        })?;
    if let Some(link) = link_target(chosen) {
        let (target, _) = link;
        if is_primitive_class(&node_class(prompt, &target)) {
            return None;
        }
        return Some(chosen.clone());
    }
    Some(chosen.clone())
}

fn link_target(value: &Value) -> Option<(String, i64)> {
    let row = value.as_array()?;
    if row.len() != 2 {
        return None;
    }
    let id = match row.first()? {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    let slot = row.get(1)?.as_i64().or_else(|| row.get(1)?.as_u64().map(|item| item as i64))?;
    Some((id, slot))
}

fn rewrite_links_to(prompt: &mut Value, source: &str, replacement: &Value) {
    let Some(nodes) = prompt.as_object_mut() else {
        return;
    };
    for (id, node) in nodes.iter_mut() {
        if id == source {
            continue;
        }
        let Some(inputs) = node.get_mut("inputs").and_then(|item| item.as_object_mut()) else {
            continue;
        };
        for value in inputs.values_mut() {
            if link_target(value).is_some_and(|(target, _)| target == source) {
                *value = replacement.clone();
            }
        }
    }
}

pub fn strip_ui_nodes(prompt: &mut Value) {
    let Some(object) = prompt.as_object_mut() else {
        return;
    };
    let drop_ids: Vec<String> = object
        .iter()
        .filter_map(|(id, node)| {
            let class_type = node.get("class_type").and_then(|item| item.as_str()).unwrap_or("");
            if is_stripped_class(class_type) {
                Some(id.clone())
            } else {
                None
            }
        })
        .collect();
    if drop_ids.is_empty() {
        return;
    }
    for id in &drop_ids {
        object.remove(id);
    }
    for node in object.values_mut() {
        let Some(inputs) = node.get_mut("inputs").and_then(|item| item.as_object_mut()) else {
            continue;
        };
        let stale: Vec<String> = inputs
            .iter()
            .filter_map(|(key, value)| {
                let link = value.as_array()?;
                let id = match link.first()? {
                    Value::String(text) => text.clone(),
                    Value::Number(number) => number.to_string(),
                    _ => return None,
                };
                if drop_ids.iter().any(|dropped| dropped == &id) {
                    Some(key.clone())
                } else {
                    None
                }
            })
            .collect();
        for key in stale {
            inputs.remove(&key);
        }
    }
}

fn is_stripped_class(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("reroute")
        || name == "imagecompare"
        || matches!(name.as_str(), "markdownnote" | "note" | "group")
        || name.ends_with("note")
}

fn is_reroute(name: &str) -> bool {
    name.to_ascii_lowercase().contains("reroute")
}

fn is_primitive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("primitive")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comfy::InputValue;
    use serde_json::json;

    fn ace_info() -> Value {
        json!({
            "TextEncodeAceStepAudio1.5": {
                "input_order": {"required": ["clip", "tags", "lyrics", "seed", "bpm", "duration", "timesignature", "language", "keyscale", "generate_audio_codes", "cfg_scale", "temperature", "top_p", "top_k", "min_p"]},
                "input": {"required": {
                    "clip": ["CLIP"],
                    "tags": ["STRING", {"multiline": true}],
                    "lyrics": ["STRING", {"multiline": true}],
                    "seed": ["INT", {"control_after_generate": true}],
                    "bpm": ["INT"],
                    "duration": ["FLOAT"],
                    "timesignature": [["2", "3", "4", "6"]],
                    "language": [["en", "zh"]],
                    "keyscale": [["E minor", "C major"]],
                    "generate_audio_codes": ["BOOLEAN"],
                    "cfg_scale": ["FLOAT"],
                    "temperature": ["FLOAT"],
                    "top_p": ["FLOAT"],
                    "top_k": ["INT"],
                    "min_p": ["FLOAT"]
                }}
            }
        })
    }

    #[test]
    fn ace_step_widgets_follow_input_order_not_the_shifted_labels() {
        let graph = json!({
            "nodes": [{
                "id": 94,
                "type": "TextEncodeAceStepAudio1.5",
                "inputs": [
                    {"name": "clip", "type": "CLIP", "link": 244},
                    {"name": "seed", "type": "INT", "link": 257, "widget": {"name": "seed"}},
                    {"name": "duration", "type": "FLOAT", "link": 251, "widget": {"name": "duration"}}
                ],
                "widgets_values": [
                    "Neo-Soul: a warm track",
                    "[Verse]\nlate night",
                    31, "fixed", 190, 120, "4", "en", "E minor", true, 2, 0.85, 0.9, 0, 0
                ]
            }],
            "links": []
        });
        let info = ace_info();
        let prompt = ui_workflow_to_api(&graph, Some(&info)).unwrap();
        let inputs = &prompt["94"]["inputs"];
        assert!(inputs["tags"].as_str().unwrap().starts_with("Neo-Soul"));
        assert_eq!(inputs["bpm"], 190);
        assert_eq!(inputs["cfg_scale"], 2);
        assert_eq!(inputs["temperature"], 0.85);
        assert_eq!(inputs["top_p"], 0.9);
        assert_eq!(inputs["top_k"], 0);
        assert_eq!(inputs["min_p"], 0);
        assert_eq!(inputs["language"], "en");
        assert_eq!(inputs["keyscale"], "E minor");
        let form = form_inputs(&graph, Some(&info));
        let cfg = form.iter().find(|item| item.name == "cfg_scale").unwrap();
        assert_eq!(cfg.default_value, 2);
        assert!(!cfg.advanced);
        let tags = form.iter().find(|item| item.name == "tags").unwrap();
        assert_eq!(tags.kind, "text");
    }

    #[test]
    fn qwen_subgraph_puts_the_prompt_on_the_encoder_and_the_switch() {
        let graph = json!({
            "nodes": [{
                "id": 459,
                "type": "c291ceec-b98f-4751-9d0b-7bc288f27b30",
                "inputs": [
                    {"name": "prompt", "type": "STRING", "link": null, "widget": {"name": "prompt"}},
                    {"name": "width", "type": "INT", "link": 670, "widget": {"name": "width"}}
                ],
                "widgets_values": ["a cat in a hat", 1024]
            }],
            "links": [[670, 13, 0, 459, 1, "INT"]],
            "definitions": {"subgraphs": [{
                "id": "c291ceec-b98f-4751-9d0b-7bc288f27b30",
                "inputs": [
                    {"name": "prompt", "type": "STRING"},
                    {"name": "width", "type": "INT"}
                ],
                "outputs": [{"name": "IMAGE", "type": "IMAGE"}],
                "nodes": [
                    {"id": 452, "type": "TextEncodeQwenImage21", "inputs": [
                        {"name": "clip", "link": null},
                        {"name": "prompt", "link": null, "widget": {"name": "prompt"}}
                    ], "widgets_values": [""]},
                    {"id": 474, "type": "ComfySwitchNode", "inputs": [
                        {"name": "on_false", "link": null},
                        {"name": "on_true", "link": null}
                    ], "widgets_values": []},
                    {"id": 12, "type": "EmptyLatentImage", "inputs": [
                        {"name": "width", "link": null, "widget": {"name": "width"}},
                        {"name": "height", "link": null}
                    ], "widgets_values": [1024, 1024]}
                ],
                "links": [
                    {"id": 711, "origin_id": -10, "origin_slot": 0, "target_id": 452, "target_slot": 1, "type": "STRING"},
                    {"id": 684, "origin_id": -10, "origin_slot": 0, "target_id": 474, "target_slot": 0, "type": "STRING"},
                    {"id": 660, "origin_id": -10, "origin_slot": 1, "target_id": 12, "target_slot": 0, "type": "INT"}
                ]
            }]}
        });
        let prompt = ui_workflow_to_api(&graph, None).unwrap();
        assert!(prompt.get("c291ceec-b98f-4751-9d0b-7bc288f27b30").is_none());
        assert_eq!(prompt["459:452"]["inputs"]["prompt"], "a cat in a hat");
        assert_eq!(prompt["459:474"]["inputs"]["on_false"], "a cat in a hat");
        assert_eq!(prompt["459:12"]["inputs"]["width"], json!(["13", 0]));
        let form = form_inputs(&graph, None);
        assert!(form.iter().any(|item| item.name == "prompt" && item.kind == "text" && item.default_value == "a cat in a hat"));
        assert!(!form.iter().any(|item| item.name == "width"));
        assert!(form.iter().find(|item| item.name == "prompt").unwrap().targets.len() >= 2);
    }

    #[test]
    fn queue_error_names_the_node_and_the_rejected_file() {
        let body = json!({
            "error": {"message": "Prompt outputs failed validation"},
            "node_errors": {
                "14": {
                    "class_type": "VAELoader",
                    "errors": [{
                        "type": "value_not_in_list",
                        "message": "Value not in list",
                        "details": "vae_name",
                        "extra_info": {"input_name": "vae_name", "received_value": "qwen_image_2.1_vae_bf16.safetensors"}
                    }]
                }
            }
        });
        let text = explain_queue_error(&body);
        assert!(text.contains("VAELoader"));
        assert!(text.contains("vae_name"));
        assert!(text.contains("qwen_image_2.1_vae_bf16.safetensors"));
    }

    #[test]
    fn strip_ui_nodes_keeps_primitives_and_drops_preview_nodes() {
        let mut prompt = json!({
            "1": {"class_type": "PrimitiveNode", "inputs": {"value": "hello"}},
            "2": {"class_type": "ImageCompare", "inputs": {"image": ["3", 0]}},
            "3": {"class_type": "KSampler", "inputs": {"seed": ["1", 0], "steps": 20, "resize_type.longer_size": 1024}},
            "4": {"class_type": "Note", "inputs": {}}
        });
        strip_ui_nodes(&mut prompt);
        assert!(prompt.get("1").is_some());
        assert!(prompt.get("2").is_none());
        assert!(prompt.get("4").is_none());
        assert_eq!(prompt["3"]["inputs"]["seed"], json!(["1", 0]));
        assert_eq!(prompt["3"]["inputs"]["resize_type.longer_size"], 1024);
    }

    #[test]
    fn primitive_int_and_string_values_are_copied_onto_the_linked_inputs() {
        let mut prompt = json!({
            "4": {"class_type": "PrimitiveInt", "_meta": {"title": "Seed"}, "inputs": {"value": 17, "control_after_generate": "fixed"}},
            "5": {"class_type": "PrimitiveString", "_meta": {"title": "Prompt"}, "inputs": {"value": "a red boat"}},
            "2": {"class_type": "ComfyMathExpression", "inputs": {"values.a": 1}},
            "6": {"class_type": "PrimitiveNode", "_meta": {"title": "Switch"}, "inputs": {"value": ["2", 0]}},
            "8": {"class_type": "KSampler", "_meta": {"title": "Sampler"}, "inputs": {"seed": ["4", 0], "steps": 20}},
            "9": {"class_type": "ComfySwitchNode", "inputs": {"switch": ["6", 0], "prompt": ["5", 0], "on_true": "keep"}}
        });
        let notes = inline_primitives(&mut prompt).unwrap();
        assert!(notes.iter().any(|line| line.contains("PrimitiveInt node 4")));
        assert!(prompt.get("4").is_none());
        assert!(prompt.get("5").is_none());
        assert!(prompt.get("6").is_none());
        assert_eq!(prompt["8"]["inputs"]["seed"], 17);
        assert_eq!(prompt["9"]["inputs"]["prompt"], "a red boat");
        assert_eq!(prompt["9"]["inputs"]["switch"], json!(["2", 0]));
    }

    #[test]
    fn a_primitive_with_no_widget_value_names_the_node() {
        let mut prompt = json!({
            "12:3": {"class_type": "PrimitiveInt", "_meta": {"title": "Width"}, "inputs": {}}
        });
        let error = inline_primitives(&mut prompt).unwrap_err();
        assert!(error.contains("12:3"));
        assert!(error.contains("PrimitiveInt"));
        assert!(error.contains("Width"));
    }

    #[test]
    fn blank_overrides_do_not_erase_dynamic_combo_values() {
        let mut prompt = json!({
            "9": {"class_type": "ResizeImageMaskNode", "inputs": {
                "resize_type": "longer_size",
                "resize_type.longer_size": 1280,
                "seed": 7
            }}
        });
        apply_prompt_overrides(&mut prompt, &[
            InputValue { node_id: "9".into(), name: "resize_type.longer_size".into(), value: json!("") },
            InputValue { node_id: "9".into(), name: "seed".into(), value: json!(11) },
            InputValue { node_id: "9".into(), name: "resize_type".into(), value: json!("width") },
        ]);
        assert_eq!(prompt["9"]["inputs"]["resize_type.longer_size"], 1280);
        assert_eq!(prompt["9"]["inputs"]["seed"], 11);
        assert_eq!(prompt["9"]["inputs"]["resize_type"], "width");
    }

    #[test]
    fn duplicate_fields_are_labeled_with_the_node_and_plumbing_is_advanced() {
        let prompt = json!({
            "1": {"class_type": "CLIPLoader", "_meta": {"title": "Text encoder"}, "inputs": {"weight_dtype": "default"}},
            "2": {"class_type": "VAELoader", "_meta": {"title": "VAE"}, "inputs": {"weight_dtype": "fp8", "expression": "a+b", "viewport_state": {}}}
        });
        let fields = form_from_api_prompt(&prompt, None);
        let labels: Vec<_> = fields.iter().map(|item| item.label.as_str()).collect();
        assert!(labels.contains(&"Weight Dtype · Text encoder"));
        assert!(labels.contains(&"Weight Dtype · VAE"));
        assert!(fields.iter().any(|item| item.name == "expression" && item.advanced));
        assert!(fields.iter().any(|item| item.name == "viewport_state" && item.advanced));
        assert!(fields.iter().any(|item| item.name == "weight_dtype" && !item.advanced));
    }
}
