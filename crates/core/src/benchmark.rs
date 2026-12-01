//! Fixed, short benchmark tasks and the numbers the Benchmark tab shows.
//!
//! The desktop runner measures the clock and reads provider payloads. This
//! module only decides which tasks to run, reads timings, and picks winners.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BENCH_TASKS: &[&str] = &["chat", "coding", "reasoning", "tools", "vision"];

pub fn new_bench_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BenchTask {
    pub id: &'static str,
    pub prompt: &'static str,
    pub max_tokens: u32,
    pub tools: bool,
    pub image: bool,
}

pub fn tasks_for_model(sees_images: bool) -> Vec<BenchTask> {
    let mut tasks = vec![
        BenchTask {
            id: "chat",
            prompt: "In one sentence, what is a GPU?",
            max_tokens: 256,
            tools: false,
            image: false,
        },
        BenchTask {
            id: "coding",
            prompt: "Write a Python function named add that returns the sum of two numbers. Reply with the function only.",
            max_tokens: 384,
            tools: false,
            image: false,
        },
        BenchTask {
            id: "reasoning",
            prompt: "A bat and a ball cost $1.10 in total. The bat costs $1.00 more than the ball. How much does the ball cost? Reply with the amount only.",
            max_tokens: 256,
            tools: false,
            image: false,
        },
        BenchTask {
            id: "tools",
            prompt: "Use the add tool to add 2 and 3. Do not answer in prose.",
            max_tokens: 128,
            tools: true,
            image: false,
        },
    ];
    if sees_images {
        tasks.push(BenchTask {
            id: "vision",
            prompt: "What is the dominant color in this image? One word.",
            max_tokens: 64,
            tools: false,
            image: true,
        });
    }
    tasks
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderTimings {
    pub load_ms: u64,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub prompt_tps: f64,
    pub gen_tps: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProbeSignal {
    Text(String),
    ToolName(String),
    ToolArguments(String),
    Done(ProviderTimings),
}

pub fn timings_from_ollama(value: &Value) -> ProviderTimings {
    let load_ns = json_u64(value, "load_duration");
    let prompt_ns = json_u64(value, "prompt_eval_duration");
    let gen_ns = json_u64(value, "eval_duration");
    let prompt_tokens = u32_from(json_u64(value, "prompt_eval_count"));
    let completion_tokens = u32_from(json_u64(value, "eval_count"));
    ProviderTimings {
        load_ms: load_ns / 1_000_000,
        prompt_tokens,
        completion_tokens,
        prompt_tps: tokens_per_second(prompt_tokens, prompt_ns),
        gen_tps: tokens_per_second(completion_tokens, gen_ns),
    }
}

pub fn timings_from_llama(value: &Value) -> ProviderTimings {
    let timings = value.get("timings");
    let usage = value.get("usage");
    let prompt_tokens = timings
        .and_then(|item| item.get("prompt_n"))
        .and_then(value_u64)
        .or_else(|| usage.and_then(|item| item.get("prompt_tokens")).and_then(value_u64))
        .map(u32_from)
        .unwrap_or(0);
    let completion_tokens = timings
        .and_then(|item| item.get("predicted_n"))
        .and_then(value_u64)
        .or_else(|| usage.and_then(|item| item.get("completion_tokens")).and_then(value_u64))
        .map(u32_from)
        .unwrap_or(0);
    let prompt_tps = timings
        .and_then(|item| item.get("prompt_per_second"))
        .and_then(value_f64)
        .unwrap_or(0.0);
    let gen_tps = timings
        .and_then(|item| item.get("predicted_per_second"))
        .and_then(value_f64)
        .unwrap_or(0.0);
    ProviderTimings {
        load_ms: 0,
        prompt_tokens,
        completion_tokens,
        prompt_tps,
        gen_tps,
    }
}

/// Fill rates from the wall clock only when the provider did not report them.
pub fn fill_missing_rates(timings: &mut ProviderTimings, ttft_ms: u64, total_ms: u64) {
    let gen_ms = total_ms.saturating_sub(ttft_ms);
    if timings.gen_tps <= 0.0 && timings.completion_tokens > 0 && gen_ms > 0 {
        timings.gen_tps = timings.completion_tokens as f64 / (gen_ms as f64 / 1000.0);
    }
    let prefill_ms = ttft_ms.saturating_sub(timings.load_ms);
    if timings.prompt_tps <= 0.0 && timings.prompt_tokens > 0 && prefill_ms > 0 {
        timings.prompt_tps = timings.prompt_tokens as f64 / (prefill_ms as f64 / 1000.0);
    }
}

pub fn observe_ollama_payload(value: &Value) -> Vec<ProbeSignal> {
    let mut signals = Vec::new();
    if let Some(message) = value.get("message") {
        if let Some(text) = message.get("content").and_then(|item| item.as_str()) {
            if !text.is_empty() {
                signals.push(ProbeSignal::Text(text.to_string()));
            }
        }
        if let Some(text) = message.get("thinking").and_then(|item| item.as_str()) {
            if !text.is_empty() {
                signals.push(ProbeSignal::Text(text.to_string()));
            }
        }
        if let Some(calls) = message.get("tool_calls").and_then(|item| item.as_array()) {
            for call in calls {
                let function = call.get("function").unwrap_or(call);
                if let Some(name) = function.get("name").and_then(|item| item.as_str()) {
                    if !name.is_empty() {
                        signals.push(ProbeSignal::ToolName(name.to_string()));
                    }
                }
                if let Some(arguments) = function.get("arguments") {
                    let text = arguments_text(arguments);
                    if !text.is_empty() {
                        signals.push(ProbeSignal::ToolArguments(text));
                    }
                }
            }
        }
    }
    if value.get("done").and_then(|item| item.as_bool()) == Some(true) {
        signals.push(ProbeSignal::Done(timings_from_ollama(value)));
    }
    signals
}

pub fn observe_openai_payload(value: &Value) -> Vec<ProbeSignal> {
    let mut signals = Vec::new();
    if let Some(choices) = value.get("choices").and_then(|item| item.as_array()) {
        for choice in choices {
            let delta = choice.get("delta").unwrap_or(choice);
            if let Some(text) = delta.get("content").and_then(|item| item.as_str()) {
                if !text.is_empty() {
                    signals.push(ProbeSignal::Text(text.to_string()));
                }
            }
            for key in ["reasoning_content", "reasoning"] {
                if let Some(text) = delta.get(key).and_then(|item| item.as_str()) {
                    if !text.is_empty() {
                        signals.push(ProbeSignal::Text(text.to_string()));
                    }
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(|item| item.as_array()) {
                for call in calls {
                    let function = call.get("function").unwrap_or(call);
                    if let Some(name) = function.get("name").and_then(|item| item.as_str()) {
                        if !name.is_empty() {
                            signals.push(ProbeSignal::ToolName(name.to_string()));
                        }
                    }
                    if let Some(arguments) = function.get("arguments").and_then(|item| item.as_str()) {
                        if !arguments.is_empty() {
                            signals.push(ProbeSignal::ToolArguments(arguments.to_string()));
                        }
                    }
                }
            }
        }
    }
    if value.get("timings").is_some() || value.get("usage").is_some() {
        signals.push(ProbeSignal::Done(timings_from_llama(value)));
    }
    signals
}

pub fn tool_call_is_valid(name: &str, arguments: &str) -> bool {
    if name.trim() != "add" {
        return false;
    }
    let Ok(value) = serde_json::from_str::<Value>(arguments) else {
        return false;
    };
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("a").and_then(value_f64).is_some() && object.get("b").and_then(value_f64).is_some()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchResult {
    pub id: String,
    pub created_at: String,
    pub batch_id: String,
    pub provider: String,
    pub model_id: String,
    pub model_name: String,
    pub task: String,
    pub status: String,
    pub load_ms: u64,
    pub ttft_ms: u64,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub prompt_tps: f64,
    pub gen_tps: f64,
    pub vram_mib: u32,
    pub tool_ok: Option<bool>,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchWinner {
    pub task: String,
    pub provider: String,
    pub model_id: String,
    pub model_name: String,
    pub gen_tps: f64,
    pub tool_ok: Option<bool>,
}

/// Newest successful sample per model and task, then the fastest generator.
/// Tool-call winners must have emitted a valid tool call.
pub fn winners(rows: &[BenchResult]) -> Vec<BenchWinner> {
    let mut latest: Vec<&BenchResult> = Vec::new();
    for row in rows {
        if row.status != "done" {
            continue;
        }
        if let Some(existing) = latest.iter_mut().find(|item| {
            item.provider == row.provider && item.model_id == row.model_id && item.task == row.task
        }) {
            if row.created_at > existing.created_at {
                *existing = row;
            }
        } else {
            latest.push(row);
        }
    }
    let mut picked = Vec::new();
    for task in BENCH_TASKS {
        let mut best: Option<&BenchResult> = None;
        for row in &latest {
            if row.task != *task || row.gen_tps <= 0.0 {
                continue;
            }
            if *task == "tools" && row.tool_ok != Some(true) {
                continue;
            }
            let replace = match best {
                None => true,
                Some(current) => {
                    row.gen_tps > current.gen_tps
                        || ((row.gen_tps - current.gen_tps).abs() < f64::EPSILON && row.ttft_ms < current.ttft_ms)
                }
            };
            if replace {
                best = Some(row);
            }
        }
        if let Some(row) = best {
            picked.push(BenchWinner {
                task: row.task.clone(),
                provider: row.provider.clone(),
                model_id: row.model_id.clone(),
                model_name: row.model_name.clone(),
                gen_tps: row.gen_tps,
                tool_ok: row.tool_ok,
            });
        }
    }
    picked
}

/// One line for a benchmark row when llama-server never became healthy.
pub fn load_failure_line(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("out of memory") || lower.contains("cuda_error_out_of_memory") {
        return "failed to load: out of memory".into();
    }
    for line in detail.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("command:") {
            continue;
        }
        let lowered = trimmed.to_ascii_lowercase();
        if lowered.contains("error") || lowered.contains("failed") || lowered.contains("unable") {
            let one: String = trimmed.chars().take(160).collect();
            return format!("failed to load: {one}");
        }
    }
    let fallback = detail
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("command:"))
        .unwrap_or("the model did not become ready");
    let one: String = fallback.chars().take(160).collect();
    format!("failed to load: {one}")
}

pub fn bench_summaries(picked: &[BenchWinner]) -> Vec<String> {
    let mut lines = Vec::new();
    for task in BENCH_TASKS {
        let Some(winner) = picked.iter().find(|item| item.task == *task) else {
            continue;
        };
        let label = match *task {
            "chat" => "chat",
            "coding" => "coding",
            "reasoning" => "reasoning",
            "tools" => "tool calling",
            "vision" => "vision",
            other => other,
        };
        lines.push(format!(
            "Fastest for {label}: {} ({:.0} tok/s).",
            winner.model_name, winner.gen_tps
        ));
    }
    lines
}

fn tokens_per_second(count: u32, nanos: u64) -> f64 {
    if count == 0 || nanos == 0 {
        return 0.0;
    }
    count as f64 / (nanos as f64 / 1_000_000_000.0)
}

fn json_u64(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(value_u64).unwrap_or(0)
}

fn value_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().map(|item| item as u64))
}

fn value_f64(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_u64().map(|item| item as f64))
}

fn u32_from(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn arguments_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(model: &str, task: &str, tps: f64, at: &str, tool_ok: Option<bool>) -> BenchResult {
        BenchResult {
            id: format!("{model}-{task}-{at}"),
            created_at: at.into(),
            batch_id: "batch".into(),
            provider: if model.contains(':') { "ollama".into() } else { "local".into() },
            model_id: model.into(),
            model_name: model.into(),
            task: task.into(),
            status: "done".into(),
            load_ms: 100,
            ttft_ms: 200,
            prompt_tokens: 12,
            completion_tokens: 8,
            prompt_tps: 100.0,
            gen_tps: tps,
            vram_mib: 6000,
            tool_ok,
            error: String::new(),
        }
    }

    #[test]
    fn vision_is_only_added_when_the_model_sees_images() {
        assert!(tasks_for_model(false).iter().all(|task| task.id != "vision"));
        assert!(tasks_for_model(true).iter().any(|task| task.id == "vision"));
        assert!(tasks_for_model(false).iter().any(|task| task.id == "tools"));
    }

    #[test]
    fn ollama_durations_become_tokens_per_second_and_load_time() {
        let timings = timings_from_ollama(&json!({
            "load_duration": 1_500_000_000u64,
            "prompt_eval_count": 20,
            "prompt_eval_duration": 100_000_000u64,
            "eval_count": 10,
            "eval_duration": 200_000_000u64
        }));
        assert_eq!(timings.load_ms, 1500);
        assert_eq!(timings.prompt_tokens, 20);
        assert_eq!(timings.completion_tokens, 10);
        assert!((timings.prompt_tps - 200.0).abs() < 0.01);
        assert!((timings.gen_tps - 50.0).abs() < 0.01);
    }

    #[test]
    fn llama_timings_and_a_valid_add_tool_call_are_read() {
        let timings = timings_from_llama(&json!({
            "timings": {"prompt_n": 8, "prompt_per_second": 120.5, "predicted_n": 4, "predicted_per_second": 40.0},
            "usage": {"prompt_tokens": 99, "completion_tokens": 99}
        }));
        assert_eq!(timings.prompt_tokens, 8);
        assert_eq!(timings.completion_tokens, 4);
        assert!((timings.gen_tps - 40.0).abs() < 0.01);
        let mut missing = timings_from_llama(&json!({"usage": {"prompt_tokens": 10, "completion_tokens": 5}}));
        fill_missing_rates(&mut missing, 400, 900);
        assert!(missing.gen_tps > 0.0);
        assert!(tool_call_is_valid("add", r#"{"a":2,"b":3}"#));
        assert!(!tool_call_is_valid("add", "not json"));
        assert!(!tool_call_is_valid("other", r#"{"a":2,"b":3}"#));
    }

    #[test]
    fn a_newer_slower_run_replaces_an_older_sample_before_winners_are_picked() {
        let rows = vec![
            row("gemma4:12b", "coding", 80.0, "2026-12-01T00:00:00Z", None),
            row("gemma4:12b", "coding", 30.0, "2026-12-01T01:00:00Z", None),
            row("Qwen.gguf", "coding", 45.0, "2026-12-01T01:00:00Z", None),
            row("gemma4:12b", "tools", 20.0, "2026-12-01T01:00:00Z", Some(false)),
            row("Qwen.gguf", "tools", 10.0, "2026-12-01T01:00:00Z", Some(true)),
        ];
        let picked = winners(&rows);
        let coding = picked.iter().find(|item| item.task == "coding").unwrap();
        assert_eq!(coding.model_name, "Qwen.gguf");
        let tools = picked.iter().find(|item| item.task == "tools").unwrap();
        assert_eq!(tools.model_name, "Qwen.gguf");
        let lines = bench_summaries(&picked);
        assert!(lines.iter().any(|line| line.starts_with("Fastest for coding: Qwen.gguf")));
        assert!(lines.iter().any(|line| line.starts_with("Fastest for tool calling: Qwen.gguf")));
        let mut failed = row("llama.gguf", "coding", 200.0, "2026-12-01T02:00:00Z", None);
        failed.status = "failed".into();
        let mut rows = rows;
        rows.push(failed);
        let picked = winners(&rows);
        let coding = picked.iter().find(|item| item.task == "coding").unwrap();
        assert_eq!(coding.model_name, "Qwen.gguf");
        assert_eq!(
            load_failure_line("cuda_error_out_of_memory: out of memory"),
            "failed to load: out of memory"
        );
    }

    #[test]
    fn ollama_and_openai_streams_surface_text_and_tool_calls() {
        let ollama = observe_ollama_payload(&json!({
            "message": {"content": "", "tool_calls": [{"function": {"name": "add", "arguments": {"a": 2, "b": 3}}}]},
            "done": false
        }));
        assert!(matches!(ollama[0], ProbeSignal::ToolName(_)));
        assert!(matches!(ollama[1], ProbeSignal::ToolArguments(_)));
        let done = observe_ollama_payload(&json!({"done": true, "eval_count": 4, "eval_duration": 100_000_000u64}));
        assert!(matches!(done[0], ProbeSignal::Done(_)));
        let thinking = observe_openai_payload(&json!({
            "choices": [{"delta": {"content": "", "reasoning_content": "the ball costs 5 cents"}}],
            "timings": {"predicted_n": 12, "predicted_per_second": 33.0}
        }));
        assert!(thinking.iter().any(|signal| matches!(signal, ProbeSignal::Text(_))));
        assert!(thinking.iter().any(|signal| matches!(signal, ProbeSignal::Done(timings) if (timings.gen_tps - 33.0).abs() < 0.01)));
        let ollama_think = observe_ollama_payload(&json!({
            "message": {"content": "", "thinking": "5 cents"},
            "done": true,
            "eval_count": 8,
            "eval_duration": 100_000_000u64
        }));
        assert!(ollama_think.iter().any(|signal| matches!(signal, ProbeSignal::Text(_))));
        assert!(ollama_think.iter().any(|signal| matches!(signal, ProbeSignal::Done(timings) if timings.completion_tokens == 8)));
        let openai = observe_openai_payload(&json!({
            "choices": [{"delta": {"tool_calls": [{"function": {"name": "add", "arguments": "{\"a\":2}"}}]}}]
        }));
        assert!(matches!(openai[0], ProbeSignal::ToolName(_)));
    }
}
