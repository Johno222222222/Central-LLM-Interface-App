//! Ask the running ComfyUI page to convert a workflow.
//!
//! The hidden webview loads ComfyUI's own frontend and calls `app.graphToPrompt`.
//! That is the same function the Queue button uses, so PrimitiveNode, Reroute,
//! subgraphs, and V3 widgets stay on ComfyUI's side of the conversion.

use std::time::Duration;

use central_llm_core::{inline_primitives, strip_ui_nodes};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const NOT_READY: &str = "Start ComfyUI first. Create builds the prompt on ComfyUI's own page, and that page is not ready.";
const READY: &str = r#"(function(){ try { var types = window.LiteGraph && window.LiteGraph.registered_node_types; var count = types ? Object.keys(types).length : 0; return Boolean(window.app && window.app.loadGraphData && window.app.graphToPrompt && count > 20); } catch (e) { return false; } })()"#;
const RESULT: &str = "window.__wfResult || ''";

pub async fn convert_with_frontend(
    app: &AppHandle,
    origin: &str,
    graph: &Value,
    overrides: &[central_llm_core::InputValue],
) -> Result<Value, String> {
    let graph = workflow_document(graph);
    if graph.get("nodes").is_none() {
        if looks_like_api_prompt(&graph) {
            let mut prompt = graph;
            strip_ui_nodes(&mut prompt);
            return Ok(prompt);
        }
        return Err(NOT_READY.into());
    }
    let label = format!("comfy-convert-{}", std::process::id());
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.close();
    }
    let url: tauri::Url = origin
        .parse()
        .map_err(|_| format!("{origin} is not a URL ComfyUI can open."))?;
    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title("ComfyUI converter")
        .visible(false)
        .focused(false)
        .inner_size(960.0, 640.0)
        .build()
        .map_err(|error| format!("Could not open ComfyUI's page. {error}"))?;
    let outcome = convert_in_window(app, &window, &graph, overrides).await;
    let _ = window.close();
    outcome
}

async fn convert_in_window(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    graph: &Value,
    overrides: &[central_llm_core::InputValue],
) -> Result<Value, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    loop {
        if std::time::Instant::now() > deadline {
            return Err(NOT_READY.into());
        }
        match eval_raw(window, READY).await {
            Ok(value) if matches!(unwrap_eval_string(&value).as_str(), "true" | "True") => break,
            _ => tokio::time::sleep(Duration::from_millis(400)).await,
        }
    }
    tokio::time::sleep(Duration::from_millis(800)).await;
    let bytes = serde_json::to_vec(graph).map_err(|error| error.to_string())?;
    let encoded = base64_encode(&bytes);
    let override_bytes =
        serde_json::to_vec(&override_payload(overrides)).map_err(|error| error.to_string())?;
    let overrides_encoded = base64_encode(&override_bytes);
    let start = conversion_script(&encoded, &overrides_encoded);
    eval_raw(window, &start).await?;
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        if std::time::Instant::now() > deadline {
            return Err("ComfyUI took too long to convert this workflow.".into());
        }
        let raw = eval_raw(window, RESULT).await.unwrap_or_default();
        let text = unwrap_eval_string(&raw);
        if text.is_empty() {
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        }
        let parsed: Value =
            serde_json::from_str(&text).unwrap_or(json!({ "ok": false, "error": text }));
        if parsed.get("ok").and_then(|item| item.as_bool()) == Some(true) {
            if parsed.get("source").and_then(|item| item.as_str()) != Some("graphToPrompt") {
                return Err(NOT_READY.into());
            }
            let mut prompt = parsed
                .get("prompt")
                .cloned()
                .ok_or_else(|| "ComfyUI did not return an API prompt.".to_string())?;
            if prompt.get("nodes").is_some() && !looks_like_api_prompt(&prompt) {
                return Err(NOT_READY.into());
            }
            strip_ui_nodes(&mut prompt);
            match inline_primitives(&mut prompt) {
                Ok(notes) => {
                    if notes.is_empty() {
                        append_create_log(
                            app,
                            "graphToPrompt finished. No primitive nodes needed inlining.",
                        );
                    }
                    for note in &notes {
                        append_create_log(app, note);
                    }
                }
                Err(error) => {
                    append_create_log(app, &error);
                    return Err(error);
                }
            }
            if !looks_like_api_prompt(&prompt) {
                return Err(NOT_READY.into());
            }
            return Ok(prompt);
        }
        let message = parsed
            .get("error")
            .and_then(|item| item.as_str())
            .unwrap_or("ComfyUI could not convert this workflow.");
        return Err(message.to_string());
    }
}

async fn eval_raw(window: &tauri::WebviewWindow, script: &str) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    window
        .eval_with_callback(script, move |value| {
            let _ = tx.send(value);
        })
        .map_err(|error| error.to_string())?;
    let script_owned = script.to_string();
    tokio::task::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(20)))
        .await
        .map_err(|_| format!("ComfyUI's page stopped responding while running {script_owned}."))?
        .map_err(|_| "ComfyUI's page stopped responding.".to_string())
}

fn override_payload(overrides: &[central_llm_core::InputValue]) -> Vec<Value> {
    overrides
        .iter()
        .map(|item| json!({ "nodeId": item.node_id, "name": item.name, "value": item.value }))
        .collect()
}

fn conversion_script(workflow_b64: &str, overrides_b64: &str) -> String {
    format!(
        r#"(function() {{
            window.__wfB64 = "{workflow_b64}";
            window.__wfOverridesB64 = "{overrides_b64}";
            window.__wfResult = "";
            (async function() {{
                try {{
                    const decode = function(b64) {{
                        const bytes = Uint8Array.from(atob(b64), function(ch) {{ return ch.charCodeAt(0); }});
                        return JSON.parse(new TextDecoder().decode(bytes));
                    }};
                    let workflow = decode(window.__wfB64);
                    if (workflow && workflow.workflow && workflow.workflow.nodes && !workflow.nodes) workflow = workflow.workflow;
                    const overrides = decode(window.__wfOverridesB64);
                    await window.app.loadGraphData(workflow, true, false);
                    const root = window.app.rootGraph || window.app.graph;
                    const visit = function(graph) {{
                        const nodes = (graph && (graph._nodes || graph.nodes)) || [];
                        for (let i = 0; i < nodes.length; i++) {{
                            const node = nodes[i];
                            const widgets = node.widgets || [];
                            for (let w = 0; w < widgets.length; w++) {{
                                const widget = widgets[w];
                                if (widget && typeof widget.beforeQueued === "function") {{
                                    try {{ widget.beforeQueued({{ isPartialExecution: false }}); }} catch (e) {{}}
                                }}
                            }}
                            if (node && node.subgraph) visit(node.subgraph);
                        }}
                    }};
                    visit(root);
                    const findNode = function(graph, id) {{
                        const text = String(id);
                        const nodes = (graph && (graph._nodes || graph.nodes)) || [];
                        const colon = text.indexOf(":");
                        if (colon < 0) {{
                            for (let i = 0; i < nodes.length; i++) if (String(nodes[i].id) === text) return nodes[i];
                            return null;
                        }}
                        const head = text.slice(0, colon);
                        const rest = text.slice(colon + 1);
                        for (let i = 0; i < nodes.length; i++) {{
                            if (String(nodes[i].id) === head && nodes[i].subgraph) return findNode(nodes[i].subgraph, rest);
                        }}
                        return null;
                    }};
                    for (let i = 0; i < overrides.length; i++) {{
                        const change = overrides[i];
                        if (!change || change.value === "" || change.value == null) continue;
                        const node = findNode(root, change.nodeId);
                        if (!node || !node.widgets) continue;
                        for (let w = 0; w < node.widgets.length; w++) {{
                            const widget = node.widgets[w];
                            if (!widget || widget.name !== change.name) continue;
                            widget.value = change.value;
                            if (typeof widget.callback === "function") {{
                                try {{ widget.callback(widget.value); }} catch (e) {{}}
                            }}
                        }}
                    }}
                    const ordered = root.computeExecutionOrder ? root.computeExecutionOrder(false) : (root._nodes || root.nodes || []);
                    for (let n = 0; n < ordered.length; n++) {{
                        const node = ordered[n];
                        const inner = node && node.getInnerNodes ? node.getInnerNodes(new Map()) : [node];
                        for (let k = 0; k < inner.length; k++) {{
                            if (inner[k] && inner[k].isVirtualNode && typeof inner[k].applyToGraph === "function") {{
                                try {{ inner[k].applyToGraph(); }} catch (e) {{}}
                            }}
                        }}
                    }}
                    const converted = await window.app.graphToPrompt(root);
                    if (!converted || !converted.output) throw new Error("ComfyUI did not return an API prompt.");
                    window.__wfResult = JSON.stringify({{ ok: true, source: "graphToPrompt", prompt: converted.output }});
                }} catch (error) {{
                    window.__wfResult = JSON.stringify({{ ok: false, error: String(error && error.message || error) }});
                }}
            }})();
            return "started";
        }})()"#
    )
}

pub(crate) fn append_create_log(app: &AppHandle, line: &str) {
    let Some(path) = app
        .path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("create-debug.log"))
    else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stamp = central_llm_core::now_stamp();
    let mut file = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(_) => return,
    };
    use std::io::Write;
    let _ = writeln!(file, "{stamp} {line}");
}

pub fn create_debug_log_path(app: &AppHandle) -> Result<String, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("create-debug.log");
    if !path.exists() {
        std::fs::write(&path, "").map_err(|error| error.to_string())?;
    }
    Ok(path.display().to_string())
}

fn workflow_document(graph: &Value) -> Value {
    if graph.get("nodes").is_some() {
        return graph.clone();
    }
    if let Some(inner) = graph.get("workflow") {
        if inner.get("nodes").is_some() {
            return inner.clone();
        }
    }
    graph.clone()
}

fn looks_like_api_prompt(value: &Value) -> bool {
    value.as_object().is_some_and(|object| {
        object.values().any(|node| {
            node.get("class_type")
                .and_then(|item| item.as_str())
                .is_some()
        })
    })
}

fn unwrap_eval_string(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw.trim()) {
        Ok(Value::String(text)) => text,
        Ok(Value::Null) => String::new(),
        Ok(other) => other.to_string(),
        Err(_) => raw.trim().trim_matches('"').to_string(),
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let value = ((bytes[index] as u32) << 16)
            | ((bytes[index + 1] as u32) << 8)
            | bytes[index + 2] as u32;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        out.push(TABLE[((value >> 6) & 63) as usize] as char);
        out.push(TABLE[(value & 63) as usize] as char);
        index += 3;
    }
    if index < bytes.len() {
        let rest = bytes.len() - index;
        let mut value = (bytes[index] as u32) << 16;
        if rest == 2 {
            value |= (bytes[index + 1] as u32) << 8;
        }
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        if rest == 2 {
            out.push(TABLE[((value >> 6) & 63) as usize] as char);
            out.push('=');
        } else {
            out.push('=');
            out.push('=');
        }
    }
    out
}
