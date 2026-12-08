use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};

use crate::sse::{SseBuffer, StreamPiece};
use crate::{ChatSettings, CoreError, ProviderId, ToolSpec};

#[derive(Debug, Clone)]
pub struct ImagePart {
    pub mime: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCall {
    pub index: u32,
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone)]
pub struct OutgoingMessage {
    pub role: String,
    pub content: String,
    pub images: Vec<ImagePart>,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
}

impl OutgoingMessage {
    pub fn text(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub provider: ProviderId,
    pub model: String,
    pub messages: Vec<OutgoingMessage>,
    pub settings: ChatSettings,
    /// Scheme and host, no path. Example: `https://api.openai.com`.
    pub origin: String,
    pub tools: Vec<ToolSpec>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamOutcome {
    pub text: String,
    pub thinking: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub ttft_ms: Option<u32>,
    pub gen_tps: Option<f64>,
    pub cancelled: bool,
    pub error: Option<String>,
    pub finish_reason: Option<String>,
    pub tool_calls: Vec<ToolCall>,
}

pub fn default_origin(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Local => "http://127.0.0.1:17860",
        ProviderId::Ollama => crate::OLLAMA_DEFAULT_URL,
        ProviderId::OllamaCloud => "https://ollama.com",
        ProviderId::Openai => "https://api.openai.com",
        ProviderId::Anthropic => "https://api.anthropic.com",
        ProviderId::Gemini => "https://generativelanguage.googleapis.com",
        ProviderId::Deepseek => "https://api.deepseek.com",
        ProviderId::Openrouter => "https://openrouter.ai",
    }
}

pub fn completion_url(provider: ProviderId, origin: &str, model: &str) -> String {
    let origin = origin.trim_end_matches('/');
    match provider {
        ProviderId::Local | ProviderId::Ollama | ProviderId::OllamaCloud | ProviderId::Openai | ProviderId::Deepseek => {
            format!("{origin}/v1/chat/completions")
        }
        ProviderId::Openrouter => format!("{origin}/api/v1/chat/completions"),
        ProviderId::Anthropic => format!("{origin}/v1/messages"),
        ProviderId::Gemini => {
            format!(
                "{origin}/v1beta/models/{}:streamGenerateContent?alt=sse",
                path_encode(model)
            )
        }
    }
}

pub fn test_url(provider: ProviderId, origin: &str) -> String {
    let origin = origin.trim_end_matches('/');
    match provider {
        ProviderId::Local => format!("{origin}/health"),
        ProviderId::Ollama | ProviderId::OllamaCloud => format!("{origin}/api/tags"),
        ProviderId::Openai | ProviderId::Anthropic => format!("{origin}/v1/models"),
        ProviderId::Gemini => format!("{origin}/v1beta/models"),
        ProviderId::Deepseek => format!("{origin}/models"),
        ProviderId::Openrouter => format!("{origin}/api/v1/models"),
    }
}

pub fn build_headers(provider: ProviderId, api_key: &str) -> Vec<(String, String)> {
    match provider {
        ProviderId::Local | ProviderId::Ollama => Vec::new(),
        ProviderId::Anthropic => vec![
            ("x-api-key".into(), api_key.to_string()),
            ("anthropic-version".into(), "2023-06-01".into()),
        ],
        ProviderId::Gemini => vec![("x-goog-api-key".into(), api_key.to_string())],
        ProviderId::Openrouter => vec![
            ("authorization".into(), format!("Bearer {api_key}")),
            ("x-title".into(), "Central LLM Interface App".into()),
        ],
        ProviderId::Openai | ProviderId::Deepseek | ProviderId::OllamaCloud => {
            vec![("authorization".into(), format!("Bearer {api_key}"))]
        }
    }
}

/// Sampling goes on the provider's own request shape.
/// OpenAI-compatible calls get temperature, top P, max tokens, and custom
/// params at the top level. Think budget is a real field for Anthropic and Gemini.
pub fn build_body(request: &CompletionRequest) -> Value {
    match request.provider {
        ProviderId::Anthropic => anthropic_body(request),
        ProviderId::Gemini => gemini_body(request),
        ProviderId::Local
        | ProviderId::Ollama
        | ProviderId::OllamaCloud
        | ProviderId::Openai
        | ProviderId::Deepseek
        | ProviderId::Openrouter => openai_body(request),
    }
}

fn openai_body(request: &CompletionRequest) -> Value {
    let mut body = json!({
        "model": request.model,
        "messages": openai_messages(&request.messages),
        "stream": true,
        "stream_options": {"include_usage": true},
        "temperature": request.settings.temperature,
        "top_p": request.settings.top_p,
    });
    let effective_max_tokens = if request.provider == ProviderId::Local
        && request.settings.orchestrator
        && request.settings.max_tokens < 8_192
    {
        8_192
    } else if request.provider == ProviderId::Local
        && (!request.tools.is_empty() || request.settings.think)
        && request.settings.max_tokens <= 1_024
    {
        4_096
    } else {
        request.settings.max_tokens
    };
    if request.provider == ProviderId::Openai {
        body["max_completion_tokens"] = json!(effective_max_tokens);
    } else {
        body["max_tokens"] = json!(effective_max_tokens);
    }
    if request.provider == ProviderId::Local {
        let enabled = request.settings.think;
        body["chat_template_kwargs"] = json!({ "enable_thinking": enabled });
        body["reasoning_effort"] = if enabled {
            json!(request.settings.effort.api_value())
        } else {
            json!("none")
        };
        if !request.tools.is_empty() {
            // Keep tool-calling JSON syntax clean (frequency_penalty=0) while preventing local Gemma/Qwen repetition loops.
            body["repeat_penalty"] = json!(1.06);
            body["frequency_penalty"] = json!(0.0);
            body["presence_penalty"] = json!(0.15);
            body["dry_multiplier"] = json!(0.25);
            body["dry_base"] = json!(1.75);
            body["dry_allowed_length"] = json!(3);
            body["dry_penalty_last_n"] = json!(256);
        } else {
            // Keep a local text-only model from looping the same sentence until max tokens.
            body["repeat_penalty"] = json!(1.1);
            body["frequency_penalty"] = json!(0.4);
            body["presence_penalty"] = json!(0.2);
            body["dry_multiplier"] = json!(0.8);
            body["dry_base"] = json!(1.75);
            body["dry_allowed_length"] = json!(2);
            body["dry_penalty_last_n"] = json!(256);
        }
    } else if request.settings.think {
        body["reasoning_effort"] = json!(request.settings.effort.api_value());
    }
    if !request.tools.is_empty() {
        body["tools"] = crate::openai_tools(&request.tools);
        body["tool_choice"] = json!("auto");
    }
    merge_custom(
        &mut body,
        &request.settings,
        &["model", "messages", "stream", "tools"],
    );
    body
}

fn anthropic_body(request: &CompletionRequest) -> Value {
    let mut system = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    for message in &request.messages {
        if message.role == "system" {
            if !message.content.is_empty() {
                system.push(message.content.clone());
            }
            continue;
        }
        let role = if message.role == "assistant" {
            "assistant"
        } else {
            "user"
        };
        let mut content = Vec::new();
        for image in &message.images {
            content.push(json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": image.mime,
                    "data": image.data_base64,
                }
            }));
        }
        if !message.content.is_empty() || (content.is_empty() && message.tool_calls.is_empty()) {
            content.push(json!({"type": "text", "text": message.content}));
        }
        for call in &message.tool_calls {
            let input = serde_json::from_str::<Value>(&call.arguments).unwrap_or(json!({}));
            content.push(json!({
                "type": "tool_use",
                "id": call.id,
                "name": call.name,
                "input": input,
            }));
        }
        if let Some(last) = messages.last_mut() {
            if last.get("role").and_then(|item| item.as_str()) == Some(role) {
                if let Some(existing) = last.get_mut("content").and_then(|item| item.as_array_mut())
                {
                    existing.extend(content);
                    continue;
                }
            }
        }
        messages.push(json!({"role": role, "content": content}));
    }
    let budget = think_budget(&request.settings);
    let mut max_tokens = request.settings.max_tokens;
    if let Some(budget) = budget {
        if max_tokens <= budget {
            max_tokens = budget.saturating_add(1_024);
        }
    }
    let mut body = json!({
        "model": request.model,
        "max_tokens": max_tokens,
        "temperature": request.settings.temperature,
        "top_p": request.settings.top_p,
        "stream": true,
        "messages": messages,
    });
    if !system.is_empty() {
        body["system"] = json!(system.join("\n\n"));
    }
    if request.settings.think {
        body["thinking"] = json!({
            "type": "enabled",
            "budget_tokens": budget.unwrap_or_else(|| request.settings.effort.anthropic_budget()),
        });
    }
    if !request.tools.is_empty() {
        body["tools"] = crate::anthropic_tools(&request.tools);
    }
    merge_custom(
        &mut body,
        &request.settings,
        &["model", "messages", "stream", "system", "tools"],
    );
    body
}

fn gemini_body(request: &CompletionRequest) -> Value {
    let mut contents = Vec::new();
    let mut system = Vec::new();
    for message in &request.messages {
        if message.role == "tool" {
            contents.push(json!({
                "role": "user",
                "parts": [{
                    "functionResponse": {
                        "name": message.tool_name.clone().unwrap_or_else(|| "tool".into()),
                        "response": {"result": message.content}
                    }
                }]
            }));
            continue;
        }
        if message.role == "system" {
            if !message.content.is_empty() {
                system.push(message.content.clone());
            }
            continue;
        }
        let role = if message.role == "assistant" {
            "model"
        } else {
            "user"
        };
        let mut parts = Vec::new();
        for call in &message.tool_calls {
            let args = serde_json::from_str::<Value>(&call.arguments).unwrap_or(json!({}));
            parts.push(json!({"functionCall": {"name": call.name, "args": args}}));
        }
        if !message.content.is_empty() {
            parts.push(json!({"text": message.content}));
        }
        for image in &message.images {
            parts.push(json!({
                "inlineData": {
                    "mimeType": image.mime,
                    "data": image.data_base64,
                }
            }));
        }
        if parts.is_empty() {
            parts.push(json!({"text": ""}));
        }
        contents.push(json!({"role": role, "parts": parts}));
    }
    let mut generation = json!({
        "temperature": request.settings.temperature,
        "topP": request.settings.top_p,
        "maxOutputTokens": request.settings.max_tokens,
    });
    if request.settings.think {
        let budget = think_budget(&request.settings)
            .unwrap_or_else(|| request.settings.effort.anthropic_budget());
        generation["thinkingConfig"] = json!({ "thinkingBudget": budget });
    } else {
        generation["thinkingConfig"] = json!({ "thinkingBudget": 0 });
    }
    if let Some(object) = generation.as_object_mut() {
        for (key, value) in &request.settings.custom_params {
            if key.is_empty() || key == "thinkingConfig" {
                continue;
            }
            object.insert(key.clone(), value.clone());
        }
    }
    let mut body = json!({
        "contents": contents,
        "generationConfig": generation,
    });
    if !system.is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{"text": system.join("\n\n")}]
        });
    }
    if !request.tools.is_empty() {
        body["tools"] = crate::gemini_tools(&request.tools);
    }
    body
}

fn think_budget(settings: &ChatSettings) -> Option<u32> {
    settings.think_budget.filter(|value| *value > 0)
}

fn merge_custom(body: &mut Value, settings: &ChatSettings, locked: &[&str]) {
    let Some(object) = body.as_object_mut() else {
        return;
    };
    for (key, value) in &settings.custom_params {
        if key.is_empty() || locked.contains(&key.as_str()) {
            continue;
        }
        object.insert(key.clone(), value.clone());
    }
}

fn openai_messages(messages: &[OutgoingMessage]) -> Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut non_system = Vec::new();
    for message in messages {
        if message.role == "system" {
            let trimmed = message.content.trim();
            if !trimmed.is_empty() {
                system_parts.push(trimmed.to_string());
            }
            continue;
        }
        if message.role == "tool" {
            non_system.push(json!({
                "role": "tool",
                "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
                "content": message.content,
            }));
            continue;
        }
        if !message.tool_calls.is_empty() {
            non_system.push(json!({
                "role": "assistant",
                "content": message.content,
                "tool_calls": message.tool_calls.iter().map(|call| json!({
                    "id": call.id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments}
                })).collect::<Vec<_>>()
            }));
            continue;
        }
        if message.images.is_empty() {
            non_system.push(json!({
                "role": message.role,
                "content": message.content,
            }));
        } else {
            let mut parts = Vec::new();
            if !message.content.is_empty() {
                parts.push(json!({"type": "text", "text": message.content}));
            }
            for image in &message.images {
                let url = format!("data:{};base64,{}", image.mime, image.data_base64);
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {"url": url}
                }));
            }
            non_system.push(json!({"role": message.role, "content": parts}));
        }
    }
    let mut items = Vec::with_capacity(non_system.len() + 1);
    if !system_parts.is_empty() {
        items.push(json!({
            "role": "system",
            "content": system_parts.join("\n\n"),
        }));
    }
    items.extend(non_system);
    Value::Array(items)
}

pub fn redact(secret: &str, text: &str) -> String {
    if secret.trim().len() < 4 {
        return text.to_string();
    }
    text.replace(secret, "•••")
}

/// llama-server returns this while the GGUF is still loading. The TCP port is open before `/health` is ok.
pub fn is_model_loading_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("503") && lower.contains("loading model")
}

/// `GET /health` is ready only on HTTP 200 with an ok status, not a loading body.
pub fn health_body_ready(status: u16, body: &str) -> bool {
    if status != 200 {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    lower.contains("ok") && !lower.contains("loading model")
}

pub fn friendly_http_error(provider: ProviderId, status: u16, body: &str) -> String {
    if matches!(provider, ProviderId::Ollama | ProviderId::OllamaCloud) {
        if let Some(message) = ollama_http_error(status, body) {
            return message;
        }
    }
    let lower = body.to_lowercase();
    if provider == ProviderId::Local
        && (lower.contains("mmproj") || lower.contains("image input is not supported"))
    {
        return "This model can't see images. Put a matching mmproj GGUF next to it, or pick a vision model.".into();
    }
    if status == 402
        || lower.contains("insufficient balance")
        || lower.contains("insufficient_quota")
        || (lower.contains("credit") && lower.contains("balance"))
    {
        return credit_message(provider);
    }
    let detail = extract_error_message(body);
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(" {detail}")
    };
    match status {
        401 | 403 => format!("That key was rejected.{detail}"),
        404 => format!("The model or endpoint was not found.{detail}"),
        413 => "That request is too large for the provider.".into(),
        429 => {
            format!("The provider is rate limiting requests. Wait a moment and try again.{detail}")
        }
        500..=599 => format!("The provider had an internal error ({status}).{detail}"),
        _ => format!("The provider returned HTTP {status}.{detail}"),
    }
}

fn credit_message(provider: ProviderId) -> String {
    match provider {
        ProviderId::Deepseek => "Your DeepSeek account is out of credit. Top up on DeepSeek's site, or switch to OpenRouter.".into(),
        ProviderId::Openrouter => "Your OpenRouter account is out of credit. Add credits there, or switch to another model.".into(),
        ProviderId::Openai => "Your OpenAI account is out of credit. Check billing on OpenAI, or switch models.".into(),
        ProviderId::Anthropic => "Your Anthropic account is out of credit. Check billing, or switch models.".into(),
        ProviderId::Gemini => "Your Gemini account is out of quota. Check the Google AI quota, or switch models.".into(),
        ProviderId::Local | ProviderId::Ollama => "The local server refused the request.".into(),
        ProviderId::OllamaCloud => {
            "Ollama Cloud needs credits before this can run. Add credits on ollama.com, or use a local model.".into()
        }
    }
}

fn ollama_http_error(status: u16, body: &str) -> Option<String> {
    let detail = extract_error_message(body);
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(" {detail}")
    };
    Some(match status {
        401 => format!(
            "That Ollama API key was rejected. Create one at ollama.com/settings/keys and paste it in Settings.{detail}"
        ),
        402 => "Ollama Cloud needs credits before this can run. Add credits on ollama.com, or use a local model.".into(),
        404 => format!("Ollama doesn't have a model by that name. Pick one from the model list.{detail}"),
        429 => format!(
            "Ollama Cloud hit its usage limit. Wait and try again, or switch to a local model.{detail}"
        ),
        _ => return None,
    })
}

pub fn friendly_transport(provider: ProviderId, detail: &str) -> String {
    let lower = detail.to_lowercase();
    if provider == ProviderId::Local
        && (lower.contains("connection refused") || lower.contains("connect"))
    {
        return "The local llama-server is not running. Check Settings, or point at a server that is already up.".into();
    }
    if provider == ProviderId::Ollama {
        return "Ollama is not running. Start the Ollama app, or check the URL in Settings.".into();
    }
    format!("Could not reach {}. {}", provider.label(), collapse(detail))
}

fn extract_error_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        let message = value
            .pointer("/error/message")
            .or_else(|| value.pointer("/error/error/message"))
            .or_else(|| value.get("message"))
            .and_then(|item| item.as_str());
        if let Some(message) = message {
            return collapse(message);
        }
        if let Some(text) = value.get("error").and_then(|item| item.as_str()) {
            return collapse(text);
        }
    }
    collapse(body)
}

fn collapse(text: &str) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 400 {
        let clipped: String = one.chars().take(400).collect();
        format!("{clipped}…")
    } else {
        one
    }
}

fn path_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The same 8-word phrase three times means the model is stuck.
pub fn is_repetition_loop(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 24 {
        return false;
    }
    let mut counts = std::collections::HashMap::<String, u32>::new();
    for window in words.windows(8) {
        let key = window.join(" ").to_ascii_lowercase();
        let count = counts.entry(key).or_insert(0);
        *count += 1;
        if *count >= 3 {
            return true;
        }
    }
    false
}

pub async fn stream_completion<F>(
    client: &reqwest::Client,
    request: &CompletionRequest,
    api_key: &str,
    cancel: &AtomicBool,
    halt: &AtomicBool,
    mut on_piece: F,
) -> Result<StreamOutcome, CoreError>
where
    F: FnMut(&StreamPiece),
{
    if request.provider.needs_key() && api_key.trim().is_empty() {
        return Err(CoreError::Message(format!(
            "Add a {} key in Settings first.",
            request.provider.label()
        )));
    }
    if request.model.trim().is_empty() {
        return Err(CoreError::Message("Pick a model first.".into()));
    }
    let url = completion_url(request.provider, &request.origin, &request.model);
    let body = build_body(request);
    let mut builder = client.post(&url).json(&body);
    for (key, value) in build_headers(request.provider, api_key) {
        builder = builder.header(key, value);
    }
    let started = std::time::Instant::now();
    let response = builder.send().await.map_err(|error| {
        CoreError::Message(friendly_transport(request.provider, &error.to_string()))
    })?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        return Err(CoreError::Message(friendly_http_error(
            request.provider,
            status.as_u16(),
            &redact(api_key, &text),
        )));
    }
    let mut stream = response.bytes_stream();
    let mut parser = SseBuffer::default();
    let mut outcome = StreamOutcome::default();
    let mut first_token_at: Option<std::time::Instant> = None;
    while let Some(item) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            outcome.cancelled = true;
            break;
        }
        if halt.load(Ordering::Relaxed) {
            outcome.finish_reason = Some("repetition".into());
            break;
        }
        let bytes = item.map_err(|error| CoreError::Message(error.to_string()))?;
        let text = String::from_utf8_lossy(&bytes);
        for piece in parser.push(&text, request.provider) {
            if first_token_at.is_none()
                && matches!(
                    piece,
                    StreamPiece::Text(_) | StreamPiece::Thinking(_) | StreamPiece::ToolDelta { .. }
                )
            {
                let now = std::time::Instant::now();
                first_token_at = Some(now);
                outcome.ttft_ms = Some(now.duration_since(started).as_millis().min(u32::MAX as u128) as u32);
            }
            on_piece(&piece);
            apply_piece(&mut outcome, piece);
        }
    }
    for piece in parser.finish(request.provider) {
        on_piece(&piece);
        apply_piece(&mut outcome, piece);
    }
    if outcome.gen_tps.is_none() {
        if let Some(first) = first_token_at {
            let gen_secs = first.elapsed().as_secs_f64();
            let approx_tokens = outcome.completion_tokens.unwrap_or_else(|| {
                let chars = outcome.text.chars().count() + outcome.thinking.chars().count();
                ((chars as f64) / 4.0).round() as u32
            });
            if approx_tokens > 0 && gen_secs > 0.05 {
                outcome.gen_tps = Some((approx_tokens as f64) / gen_secs);
            }
        }
    }
    if outcome.text.is_empty() && outcome.thinking.is_empty() && outcome.tool_calls.is_empty() {
        if let Some(error) = outcome.error.clone() {
            return Err(CoreError::Message(error));
        }
    }
    Ok(outcome)
}

fn apply_piece(outcome: &mut StreamOutcome, piece: StreamPiece) {
    match piece {
        StreamPiece::Text(text) => outcome.text.push_str(&text),
        StreamPiece::Thinking(text) => outcome.thinking.push_str(&text),
        StreamPiece::Usage { prompt, completion } => {
            outcome.prompt_tokens = Some(prompt);
            outcome.completion_tokens = Some(completion);
        }
        StreamPiece::Timings {
            prompt_ms,
            predicted_per_second,
        } => {
            if let Some(ms) = prompt_ms {
                if ms > 0.0 && outcome.ttft_ms.is_none() {
                    outcome.ttft_ms = Some(ms.round() as u32);
                }
            }
            if let Some(tps) = predicted_per_second {
                if tps > 0.0 {
                    outcome.gen_tps = Some(tps);
                }
            }
        }
        StreamPiece::Error(message) => outcome.error = Some(message),
        StreamPiece::Finish(reason) => {
            if !reason.trim().is_empty() {
                outcome.finish_reason = Some(reason);
            }
        }
        StreamPiece::ToolDelta {
            index,
            id,
            name,
            arguments,
        } => {
            if let Some(call) = outcome
                .tool_calls
                .iter_mut()
                .find(|call| call.index == index)
            {
                if !id.is_empty() {
                    call.id = id;
                }
                if !name.is_empty() {
                    call.name = name;
                }
                call.arguments.push_str(&arguments);
            } else {
                outcome.tool_calls.push(ToolCall {
                    index,
                    id: if id.is_empty() {
                        format!("call-{index}")
                    } else {
                        id
                    },
                    name,
                    arguments,
                });
            }
        }
    }
}

pub async fn test_provider(
    client: &reqwest::Client,
    provider: ProviderId,
    origin: &str,
    api_key: &str,
) -> Result<String, CoreError> {
    if provider.needs_key() && api_key.trim().is_empty() {
        return Err(CoreError::Message(format!(
            "Add a {} key in Settings first.",
            provider.label()
        )));
    }
    let url = test_url(provider, origin);
    let mut builder = client.get(&url).timeout(Duration::from_secs(20));
    for (key, value) in build_headers(provider, api_key) {
        builder = builder.header(key, value);
    }
    let response = builder
        .send()
        .await
        .map_err(|error| CoreError::Message(friendly_transport(provider, &error.to_string())))?;
    let status = response.status();
    if status.is_success() {
        if matches!(provider, ProviderId::Ollama | ProviderId::OllamaCloud) {
            let text = response.text().await.unwrap_or_default();
            let count = crate::studio::ollama_model_count(&text);
            if count == 0 {
                return Ok(
                    "Connected, but no models are pulled yet. Pull one in the Ollama app, then try again."
                        .into(),
                );
            }
            let noun = if count == 1 { "model" } else { "models" };
            return Ok(format!("Connected. {count} {noun} available."));
        }
        return Ok(format!("Connected to {}.", provider.label()));
    }
    let text = response.text().await.unwrap_or_default();
    Err(CoreError::Message(friendly_http_error(
        provider,
        status.as_u16(),
        &redact(api_key, &text),
    )))
}

pub fn parse_model_ids(provider: ProviderId, body: &str) -> Result<Vec<String>, CoreError> {
    let value: Value = serde_json::from_str(body)?;
    Ok(crate::parse_model_list(provider, &value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Effort;
    use serde_json::json;

    fn text_request(provider: ProviderId) -> CompletionRequest {
        let mut settings = ChatSettings::default();
        settings.temperature = 0.4;
        settings.top_p = 0.8;
        settings.max_tokens = 256;
        settings.custom_params.insert("min_p".into(), json!(0.05));
        CompletionRequest {
            provider,
            model: "demo-model".into(),
            messages: vec![OutgoingMessage::text("user", "Hello")],
            settings,
            origin: "http://127.0.0.1:9".into(),
            tools: Vec::new(),
        }
    }

    #[test]
    fn a_local_tool_result_stays_in_the_next_request() {
        let mut request = text_request(ProviderId::Local);
        let mut assistant = OutgoingMessage::text("assistant", "Looking.");
        assistant.tool_calls.push(ToolCall {
            index: 0,
            id: "call-1".into(),
            name: "code_read".into(),
            arguments: r#"{"path":"GameModes/WorldSettings.h"}"#.into(),
        });
        let mut tool = OutgoingMessage::text("tool", "class WorldSettings {};");
        tool.tool_call_id = Some("call-1".into());
        tool.tool_name = Some("code_read".into());
        request.messages.push(assistant);
        request.messages.push(tool);
        let body = build_body(&request);
        let messages = body["messages"].as_array().unwrap();
        let tool_message = messages.iter().find(|item| item["role"] == "tool").unwrap();
        assert_eq!(tool_message["tool_call_id"], "call-1");
        assert!(tool_message["content"].as_str().unwrap().contains("WorldSettings"));
        let assistant_message = messages.iter().find(|item| item["role"] == "assistant").unwrap();
        assert_eq!(assistant_message["tool_calls"][0]["function"]["name"], "code_read");
    }

    #[test]
    fn a_loading_model_is_a_503_and_health_waits_for_ok() {
        assert!(is_model_loading_error(
            "The provider had an internal error (503). Loading model"
        ));
        assert!(!is_model_loading_error("The provider had an internal error (500). failed to load"));
        assert!(health_body_ready(200, r#"{"status":"ok"}"#));
        assert!(!health_body_ready(503, r#"{"error":{"message":"Loading model"}}"#));
        assert!(!health_body_ready(200, "Loading model"));
    }

    #[test]
    fn openai_sampling_is_top_level() {
        let body = build_body(&text_request(ProviderId::Openai));
        assert_eq!(body["temperature"], 0.4);
        assert_eq!(body["top_p"], 0.8);
        assert_eq!(body["max_completion_tokens"], 256);
        assert!(body.get("max_tokens").is_none());
        let deepseek = build_body(&text_request(ProviderId::Deepseek));
        assert_eq!(deepseek["max_tokens"], 256);
        assert_eq!(body["min_p"], 0.05);
        assert!(body.get("options").is_none());
        assert!(body.get("reasoning_effort").is_none());
        let headers = build_headers(ProviderId::Openai, "sk-secret");
        assert!(headers
            .iter()
            .any(|(key, value)| key == "authorization" && value == "Bearer sk-secret"));
        assert!(!body.to_string().contains("sk-secret"));
    }

    #[test]
    fn local_think_toggle_sets_reasoning_effort() {
        let mut request = text_request(ProviderId::Local);
        request.settings.think = false;
        let off = build_body(&request);
        assert_eq!(off["reasoning_effort"], "none");
        assert_eq!(off["chat_template_kwargs"]["enable_thinking"], false);

        request.settings.think = true;
        request.settings.effort = Effort::High;
        let on = build_body(&request);
        assert_eq!(on["reasoning_effort"], "high");
        assert_eq!(on["chat_template_kwargs"]["enable_thinking"], true);
        assert_eq!(on["repeat_penalty"], 1.1);
        assert_eq!(on["frequency_penalty"], 0.4);
        assert!(is_repetition_loop(
            "I will look at the ACharacterBase class in the Source folder. \
             I will look at the ACharacterBase class in the Source folder. \
             I will look at the ACharacterBase class in the Source folder."
        ));
        assert!(!is_repetition_loop("The class ACharacterBase is in Source/Game/ACharacterBase.h."));
    }

    #[test]
    fn anthropic_sends_think_budget() {
        let mut request = text_request(ProviderId::Anthropic);
        request.settings.think = true;
        request.settings.think_budget = Some(2_048);
        request.settings.max_tokens = 256;
        let body = build_body(&request);
        assert_eq!(body["thinking"]["budget_tokens"], 2_048);
        assert!(body["max_tokens"].as_u64().unwrap() > 2_048);
        assert_eq!(body["temperature"], 0.4);
        assert_eq!(body["top_p"], 0.8);
    }

    #[test]
    fn gemini_puts_sampling_in_generation_config() {
        let mut request = text_request(ProviderId::Gemini);
        request.model = "gemini-2.5-flash".into();
        request.settings.think = false;
        let body = build_body(&request);
        assert_eq!(body["generationConfig"]["temperature"], 0.4);
        assert_eq!(body["generationConfig"]["topP"], 0.8);
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 256);
        assert_eq!(
            body["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            0
        );
        assert_eq!(body["generationConfig"]["min_p"], 0.05);
        let url = completion_url(
            ProviderId::Gemini,
            "https://example.test",
            "gemini-2.5-flash",
        );
        assert!(url.contains("/models/gemini-2.5-flash:streamGenerateContent"));
    }

    #[test]
    fn bad_key_error_is_readable_and_redacts_the_secret() {
        let message = friendly_http_error(
            ProviderId::Openai,
            401,
            r#"{"error":{"message":"invalid api key sk-secret-value"}}"#,
        );
        let message = redact("sk-secret-value", &message);
        assert!(message.contains("That key was rejected."));
        assert!(!message.contains("sk-secret-value"));
        let credit = friendly_http_error(
            ProviderId::Deepseek,
            402,
            r#"{"error":{"message":"Insufficient Balance"}}"#,
        );
        assert!(credit.contains("DeepSeek account is out of credit"));
        assert!(credit.contains("OpenRouter"));
        let vision = friendly_http_error(
            ProviderId::Local,
            500,
            "image input is not supported - hint: you may need to provide the mmproj",
        );
        assert!(vision.contains("can't see images"));
    }

    #[tokio::test]
    async fn hosted_reply_streams_from_an_openai_compatible_server() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, response.as_bytes()).await;
        });
        let client = reqwest::Client::new();
        let mut request = text_request(ProviderId::Openai);
        request.origin = format!("http://{addr}");
        let outcome = stream_completion(
            &client,
            &request,
            "sk-test",
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(outcome.text, "Hello");
    }

    async fn serve_once(status: u16, body: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf).await;
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, response.as_bytes()).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn ollama_local_streams_from_a_mock_and_reports_an_empty_list() {
        let tags = r#"{"models":[{"name":"qwen2.5:7b","size":1000,"details":{"family":"qwen2"}}]}"#;
        let origin = serve_once(200, tags).await;
        let client = reqwest::Client::new();
        let message = test_provider(&client, ProviderId::Ollama, &origin, "")
            .await
            .unwrap();
        assert!(message.contains("1 model"));

        let empty = serve_once(200, r#"{"models":[]}"#).await;
        let message = test_provider(&client, ProviderId::Ollama, &empty, "")
            .await
            .unwrap();
        assert!(message.contains("no models are pulled"));

        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
                sse.len()
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut socket, response.as_bytes()).await;
        });
        let mut request = text_request(ProviderId::Ollama);
        request.origin = format!("http://{addr}");
        request.model = "qwen2.5:7b".into();
        let outcome = stream_completion(&client, &request, "", &AtomicBool::new(false), &AtomicBool::new(false), |_| {})
            .await
            .unwrap();
        assert_eq!(outcome.text, "hi");
        assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
    }

    #[tokio::test]
    async fn ollama_cloud_errors_come_from_the_mock_and_hide_the_key() {
        let client = reqwest::Client::new();
        let cases = [
            (401, "rejected"),
            (402, "credits"),
            (404, "name"),
            (429, "usage limit"),
        ];
        for (status, needle) in cases {
            let origin = serve_once(status, r#"{"error":"bad key ollama-secret"}"#).await;
            let error = test_provider(&client, ProviderId::OllamaCloud, &origin, "ollama-secret")
                .await
                .unwrap_err()
                .to_string();
            assert!(error.to_lowercase().contains(needle), "{error}");
            assert!(!error.contains("ollama-secret"), "{error}");
        }
    }

    #[tokio::test]
    async fn ollama_not_running_is_a_plain_message() {
        let client = reqwest::Client::new();
        let error = test_provider(&client, ProviderId::Ollama, "http://127.0.0.1:1", "")
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Ollama is not running"), "{error}");
    }

    #[test]
    fn openai_messages_merges_multiple_system_messages_into_single_leading_message() {
        let mut request = text_request(ProviderId::Local);
        request.messages = vec![
            OutgoingMessage::text("system", "First system rule."),
            OutgoingMessage::text("user", "Hello"),
            OutgoingMessage::text("system", "Trailing system note."),
            OutgoingMessage::text("assistant", "Hi there"),
        ];
        let body = build_body(&request);
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert!(msgs[0]["content"].as_str().unwrap().contains("First system rule."));
        assert!(msgs[0]["content"].as_str().unwrap().contains("Trailing system note."));
        assert_eq!(
            msgs.iter().filter(|m| m["role"] == "system").count(),
            1,
            "All system messages must be merged at index 0"
        );
        assert_eq!(msgs[1]["role"], "user");
        assert_eq!(msgs[2]["role"], "assistant");
    }

    #[test]
    fn local_tool_calls_use_json_safe_anti_loop_sampling_and_orchestrator_token_floor() {
        let mut request = text_request(ProviderId::Local);
        request.tools = crate::comfy_tools();
        let body = build_body(&request);
        assert_eq!(body["repeat_penalty"], 1.06);
        assert_eq!(body["frequency_penalty"], 0.0);
        assert_eq!(body["presence_penalty"], 0.15);
        assert_eq!(body["dry_multiplier"], 0.25);

        request.settings.orchestrator = true;
        request.settings.max_tokens = 4_096;
        let orch_body = build_body(&request);
        assert_eq!(orch_body["max_tokens"], 8_192);
    }
}
