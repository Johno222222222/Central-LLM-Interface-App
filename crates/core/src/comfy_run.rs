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

/// Pull every saved file out of a history entry or an `executed` payload, including
/// `temp` previews and nested subgraph node ids such as `167:49`.
pub fn output_files(value: &Value) -> Vec<(String, String, String)> {
    let mut files = Vec::new();
    collect_files(value, &mut files);
    files.sort();
    files.dedup();
    files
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

fn collect_files(value: &Value, out: &mut Vec<(String, String, String)>) {
    match value {
        Value::Object(map) => {
            if let Some(filename) = map.get("filename").and_then(|item| item.as_str()) {
                if !filename.is_empty() {
                    let subfolder = map
                        .get("subfolder")
                        .and_then(|item| item.as_str())
                        .unwrap_or("");
                    let folder_type = map
                        .get("type")
                        .and_then(|item| item.as_str())
                        .unwrap_or("output");
                    out.push((
                        filename.to_string(),
                        subfolder.to_string(),
                        folder_type.to_string(),
                    ));
                }
            }
            for child in map.values() {
                collect_files(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_files(child, out);
            }
        }
        _ => {}
    }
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
        assert_eq!(
            output_files(&entry),
            vec![("sam3.mp4".into(), String::new(), "temp".into())]
        );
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
    fn sentences_split_on_punctuation() {
        let lines = speech_sentences("Hello there. How are you? Fine!");
        assert_eq!(lines, vec!["Hello there.", "How are you?", "Fine!"]);
    }
}
