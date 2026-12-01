//! Run the fixed benchmark suite one model at a time, then unload it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use central_llm_core::{
    fill_missing_rates, load_failure_line, model_error_summary, new_bench_id, now_stamp, observe_ollama_payload,
    observe_openai_payload,
    tasks_for_model, tool_call_is_valid, BenchResult, BenchWinner, ProbeSignal, ProviderId, SecretStore,
};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use crate::commands::local_origin;
use crate::keychain::KeychainStore;
use crate::runtime::{self, prepared_models};
use crate::AppState;

const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4z8BAEiJN9aiGUQ1DSgMAkPn/Afnh+ngAAAAASUVORK5CYII=";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchProgress {
    batch_id: String,
    model_name: String,
    task: String,
    index: u32,
    total: u32,
    status: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchStatus {
    pub running: bool,
    pub label: String,
}

#[derive(Clone)]
struct Target {
    provider: ProviderId,
    model_id: String,
    model_name: String,
    origin: String,
    sees_images: bool,
    key: String,
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchSelection {
    pub provider: String,
    pub model_id: String,
    #[serde(default)]
    pub sees_images: bool,
}

#[tauri::command]
pub fn benchmark_status(state: State<AppState>) -> BenchStatus {
    BenchStatus {
        running: state.bench_running.load(Ordering::SeqCst),
        label: state.bench_label.lock().map(|label| label.clone()).unwrap_or_default(),
    }
}

#[tauri::command]
pub fn list_benchmark_results(state: State<AppState>) -> Result<Vec<BenchResult>, String> {
    let rows = state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .list_benchmarks()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchBoard {
    pub winners: Vec<BenchWinner>,
    pub summaries: Vec<String>,
}

#[tauri::command]
pub fn list_benchmark_winners(state: State<AppState>) -> Result<BenchBoard, String> {
    let rows = state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .list_benchmarks()
        .map_err(|error| error.to_string())?;
    let winners = central_llm_core::winners(&rows);
    let summaries = central_llm_core::bench_summaries(&winners);
    Ok(BenchBoard { winners, summaries })
}

#[tauri::command]
pub fn clear_benchmark_results(state: State<AppState>) -> Result<(), String> {
    state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .clear_benchmarks()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn cancel_benchmark(state: State<AppState>) -> Result<(), String> {
    state.bench_cancel.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn start_benchmark(
    app: AppHandle,
    state: State<'_, AppState>,
    models: Vec<BenchSelection>,
    include_cloud: bool,
) -> Result<String, String> {
    if models.is_empty() {
        return Err("Pick at least one model.".into());
    }
    if state.bench_running.swap(true, Ordering::SeqCst) {
        return Err("A benchmark is already running. Cancel it before starting another.".into());
    }
    state.bench_cancel.store(false, Ordering::SeqCst);
    let targets = match resolve_targets(&state, &models, include_cloud) {
        Ok(targets) => targets,
        Err(error) => {
            state.bench_running.store(false, Ordering::SeqCst);
            return Err(error);
        }
    };
    if targets.is_empty() {
        state.bench_running.store(false, Ordering::SeqCst);
        return Err("Those models are not chat models on this PC.".into());
    }
    let batch_id = new_bench_id();
    let cancel = state.bench_cancel.clone();
    let running = state.bench_running.clone();
    let batch = batch_id.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = RunningGuard(running);
        run_targets(app, targets, batch, cancel).await;
    });
    Ok(batch_id)
}

struct RunningGuard(Arc<AtomicBool>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn resolve_targets(state: &AppState, selected: &[BenchSelection], include_cloud: bool) -> Result<Vec<Target>, String> {
    let store = state.store.lock().map_err(|_| "The app is busy.".to_string())?;
    let settings = store.get_settings().map_err(|error| error.to_string())?;
    let overrides = store.model_context_overrides().unwrap_or_default();
    drop(store);
    let local = prepared_models(&settings, &overrides);
    let ollama_origin = settings.ollama_url.trim().trim_end_matches('/').to_string();
    let llama_origin = local_origin(state).unwrap_or_default();
    let mut targets = Vec::new();
    for item in selected {
        let provider = ProviderId::from_slug(&item.provider).unwrap_or(ProviderId::Local);
        if provider == ProviderId::OllamaCloud && !include_cloud {
            continue;
        }
        if provider == ProviderId::Local {
            let Some(model) = local.iter().find(|model| model.id == item.model_id || model.name == item.model_id) else {
                continue;
            };
            if !model.chat_capable {
                continue;
            }
            targets.push(Target {
                provider,
                model_id: model.id.clone(),
                model_name: model.name.clone(),
                origin: llama_origin.clone(),
                sees_images: item.sees_images || model.mmproj_path.is_some() || model.tags.iter().any(|tag| tag == "Sees images"),
                key: String::new(),
            });
        } else if provider == ProviderId::Ollama {
            if !settings.ollama_enabled {
                continue;
            }
            targets.push(Target {
                provider,
                model_id: item.model_id.clone(),
                model_name: item.model_id.clone(),
                origin: ollama_origin.clone(),
                sees_images: item.sees_images,
                key: String::new(),
            });
        } else if provider == ProviderId::OllamaCloud {
            let key = KeychainStore
                .get_key(ProviderId::OllamaCloud.slug())
                .ok()
                .flatten()
                .unwrap_or_default();
            targets.push(Target {
                provider,
                model_id: item.model_id.clone(),
                model_name: item.model_id.clone(),
                origin: "https://ollama.com".into(),
                sees_images: item.sees_images,
                key,
            });
        }
    }
    Ok(targets)
}

async fn run_targets(app: AppHandle, targets: Vec<Target>, batch_id: String, cancel: Arc<AtomicBool>) {
    let total = targets.iter().map(|target| tasks_for_model(target.sees_images).len()).sum::<usize>() as u32;
    let mut index = 0u32;
    let state = app.state::<AppState>();
    let ollama_origin = state
        .store
        .lock()
        .ok()
        .and_then(|store| store.get_settings().ok())
        .map(|settings| settings.ollama_url)
        .unwrap_or_default();
    for target in &targets {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let tasks = tasks_for_model(target.sees_images);
        if target.provider == ProviderId::Local {
            free_ollama(&state, &ollama_origin).await;
            set_label(&app, &format!("Loading model · {}", target.model_name));
            match prepare_local(&app, target).await {
                Ok(vram) => {
                    for task in tasks {
                        index += 1;
                        if cancel.load(Ordering::SeqCst) {
                            break;
                        }
                        set_label(&app, &format!("{} · {}", target.model_name, task.id));
                        emit(&app, &batch_id, &target.model_name, task.id, index, total, "running");
                        let mut row = probe_task(&state, target, &task, &batch_id, &cancel, 0).await;
                        if row.vram_mib < 128 {
                            row.vram_mib = vram;
                        }
                        if let Ok(store) = state.store.lock() {
                            let _ = store.insert_benchmark(&row);
                        }
                        emit(&app, &batch_id, &target.model_name, task.id, index, total, &row.status);
                    }
                }
                Err(reason) => {
                    for task in tasks {
                        index += 1;
                        let row = failed_row(target, &task, &batch_id, &reason);
                        if let Ok(store) = state.store.lock() {
                            let _ = store.insert_benchmark(&row);
                        }
                        emit(&app, &batch_id, &target.model_name, task.id, index, total, "failed");
                    }
                }
            }
            continue;
        }
        if let Ok(mut process) = state.llama.lock() {
            runtime::release_for_other_model(&mut process);
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        let baseline = runtime::detect_vram_used_mib().unwrap_or(0);
        for task in tasks {
            index += 1;
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            set_label(&app, &format!("{} · {}", target.model_name, task.id));
            emit(&app, &batch_id, &target.model_name, task.id, index, total, "running");
            let row = probe_task(&state, target, &task, &batch_id, &cancel, baseline).await;
            if let Ok(store) = state.store.lock() {
                let _ = store.insert_benchmark(&row);
            }
            emit(&app, &batch_id, &target.model_name, task.id, index, total, &row.status);
        }
        unload_model(&state, target).await;
    }
    set_label(&app, "");
    emit(&app, &batch_id, "", "", index, total, "finished");
}

async fn prepare_local(app: &AppHandle, target: &Target) -> Result<u32, String> {
    let state = app.state::<AppState>();
    let (settings, overrides) = {
        let store = state.store.lock().map_err(|_| "The app is busy.".to_string())?;
        let settings = store.get_settings().map_err(|error| error.to_string())?;
        let overrides = store.model_context_overrides().unwrap_or_default();
        (settings, overrides)
    };
    let before = runtime::detect_vram_used_mib().unwrap_or(0);
    {
        let mut process = state.llama.lock().map_err(|_| "The app is busy.".to_string())?;
        runtime::sync_runtime(app, &mut process, &settings, &overrides, Some(&target.model_id))?;
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut ready = false;
    while Instant::now() < deadline {
        if runtime::health_ready(&state.client, &target.origin).await {
            ready = true;
            break;
        }
        if let Ok(mut process) = state.llama.lock() {
            if process.bundled_exited() {
                let log = runtime::server_log_tail(app);
                return Err(load_failure_line(&format!("{}\n{log}", process.detail)));
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    if !ready {
        let log = runtime::server_log_tail(app);
        return Err(load_failure_line(&format!(
            "The model is still loading. llama-server did not report healthy in time.\n{log}"
        )));
    }
    let pid = state.llama.lock().ok().and_then(|process| runtime::child_pid(&process));
    let measured = pid.and_then(runtime::vram_for_pid).filter(|mib| *mib >= 128);
    Ok(measured.unwrap_or_else(|| {
        runtime::detect_vram_used_mib().unwrap_or(0).saturating_sub(before)
    }))
}

fn failed_row(target: &Target, task: &central_llm_core::BenchTask, batch_id: &str, reason: &str) -> BenchResult {
    BenchResult {
        id: new_bench_id(),
        created_at: now_stamp(),
        batch_id: batch_id.to_string(),
        provider: target.provider.slug().to_string(),
        model_id: target.model_id.clone(),
        model_name: target.model_name.clone(),
        task: task.id.to_string(),
        status: "failed".into(),
        load_ms: 0,
        ttft_ms: 0,
        prompt_tokens: 0,
        completion_tokens: 0,
        prompt_tps: 0.0,
        gen_tps: 0.0,
        vram_mib: 0,
        tool_ok: None,
        error: reason.to_string(),
    }
}

async fn free_ollama(state: &AppState, origin: &str) {
    let origin = origin.trim().trim_end_matches('/');
    if origin.is_empty() {
        return;
    }
    let Ok(response) = state.client.get(format!("{origin}/api/ps")).send().await else {
        return;
    };
    let Ok(value) = response.json::<Value>().await else {
        return;
    };
    let Some(models) = value.get("models").and_then(|item| item.as_array()) else {
        return;
    };
    for model in models {
        let Some(name) = model
            .get("name")
            .or_else(|| model.get("model"))
            .and_then(|item| item.as_str())
        else {
            continue;
        };
        let _ = state
            .client
            .post(format!("{origin}/api/generate"))
            .json(&json!({ "model": name, "keep_alive": 0 }))
            .send()
            .await;
    }
}

fn set_label(app: &AppHandle, label: &str) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut slot) = state.bench_label.lock() {
            *slot = label.to_string();
        }
    }
}

fn emit(app: &AppHandle, batch_id: &str, model_name: &str, task: &str, index: u32, total: u32, status: &str) {
    let _ = app.emit(
        "bench-progress",
        BenchProgress {
            batch_id: batch_id.to_string(),
            model_name: model_name.to_string(),
            task: task.to_string(),
            index,
            total,
            status: status.to_string(),
        },
    );
}

async fn probe_task(
    state: &AppState,
    target: &Target,
    task: &central_llm_core::BenchTask,
    batch_id: &str,
    cancel: &AtomicBool,
    baseline_mib: u32,
) -> BenchResult {
    let started = now_stamp();
    let mut row = BenchResult {
        id: new_bench_id(),
        created_at: started,
        batch_id: batch_id.to_string(),
        provider: target.provider.slug().to_string(),
        model_id: target.model_id.clone(),
        model_name: target.model_name.clone(),
        task: task.id.to_string(),
        status: "done".into(),
        load_ms: 0,
        ttft_ms: 0,
        prompt_tokens: 0,
        completion_tokens: 0,
        prompt_tps: 0.0,
        gen_tps: 0.0,
        vram_mib: 0,
        tool_ok: None,
        error: String::new(),
    };
    if target.provider == ProviderId::OllamaCloud && target.key.is_empty() {
        row.status = "error".into();
        row.error = "Save an Ollama Cloud key in Settings before timing cloud models.".into();
        return row;
    }
    match run_probe(state, target, task, cancel).await {
        Ok(sample) => {
            row.load_ms = sample.load_ms;
            row.ttft_ms = sample.ttft_ms;
            row.prompt_tokens = sample.prompt_tokens;
            row.completion_tokens = sample.completion_tokens;
            row.prompt_tps = sample.prompt_tps;
            row.gen_tps = sample.gen_tps;
            row.vram_mib = sample_vram(state, target, baseline_mib).await;
            if task.tools {
                row.tool_ok = Some(tool_call_is_valid(&sample.tool_name, &sample.tool_arguments));
            }
            if sample.cancelled {
                row.status = "cancelled".into();
            } else if sample.error.is_empty() {
                row.status = "done".into();
            } else {
                row.status = "failed".into();
                row.error = sample.error;
            }
        }
        Err(error) => {
            row.status = if cancel.load(Ordering::SeqCst) { "cancelled" } else { "failed" }.into();
            row.error = load_failure_line(&model_error_summary(&error));
            row.vram_mib = sample_vram(state, target, baseline_mib).await;
        }
    }
    row
}

struct Sample {
    load_ms: u64,
    ttft_ms: u64,
    prompt_tokens: u32,
    completion_tokens: u32,
    prompt_tps: f64,
    gen_tps: f64,
    tool_name: String,
    tool_arguments: String,
    cancelled: bool,
    error: String,
}

async fn send_probe(
    state: &AppState,
    target: &Target,
    url: &str,
    body: &Value,
    cancel: &AtomicBool,
) -> Result<reqwest::Response, String> {
    let mut last_error = String::new();
    for try_index in 0..6 {
        if cancel.load(Ordering::SeqCst) {
            return Err("Cancelled.".into());
        }
        let mut builder = state.client.post(url).json(body);
        if !target.key.is_empty() {
            builder = builder.header("authorization", format!("Bearer {}", target.key));
        }
        match tokio::time::timeout(Duration::from_secs(90), builder.send()).await {
            Ok(Ok(response)) if response.status().as_u16() == 503 => {
                last_error = response.text().await.unwrap_or_else(|_| "Loading model".into());
                tokio::time::sleep(Duration::from_millis(400 * (try_index as u64 + 1))).await;
            }
            Ok(Ok(response)) => return Ok(response),
            Ok(Err(error)) => {
                last_error = format!("Could not reach the model. {error}");
                tokio::time::sleep(Duration::from_millis(400 * (try_index as u64 + 1))).await;
            }
            Err(_) => return Err("The model did not answer in time.".into()),
        }
    }
    Err(if last_error.is_empty() {
        "The model did not answer in time.".into()
    } else {
        last_error
    })
}

async fn run_probe(state: &AppState, target: &Target, task: &central_llm_core::BenchTask, cancel: &AtomicBool) -> Result<Sample, String> {
    let ollama = matches!(target.provider, ProviderId::Ollama | ProviderId::OllamaCloud);
    let url = if ollama {
        format!("{}/api/chat", target.origin.trim_end_matches('/'))
    } else {
        format!("{}/v1/chat/completions", target.origin.trim_end_matches('/'))
    };
    let body = request_body(target, task, ollama);
    let started = Instant::now();
    let response = send_probe(state, target, &url, &body, cancel).await?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let text = text.chars().take(300).collect::<String>();
        return Err(format!("The model returned HTTP {status}. {text}"));
    }
    let mut stream = response.bytes_stream();
    let mut pending = String::new();
    let mut text = String::new();
    let mut tool_name = String::new();
    let mut tool_arguments = String::new();
    let mut timings = central_llm_core::ProviderTimings::default();
    let mut ttft: Option<Duration> = None;
    let mut cancelled = false;
    let deadline = Instant::now() + Duration::from_secs(90);
    while Instant::now() < deadline {
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        let next = tokio::time::timeout(Duration::from_millis(400), stream.next()).await;
        let item = match next {
            Ok(Some(item)) => item,
            Ok(None) => break,
            Err(_) => continue,
        };
        let bytes = item.map_err(|error| error.to_string())?;
        pending.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(index) = pending.find('\n') {
            let line = pending[..index].to_string();
            pending.drain(..=index);
            apply_line(&line, ollama, &mut text, &mut tool_name, &mut tool_arguments, &mut timings, &mut ttft, started);
        }
    }
    if !pending.trim().is_empty() {
        apply_line(&pending, ollama, &mut text, &mut tool_name, &mut tool_arguments, &mut timings, &mut ttft, started);
    }
    let total_ms = started.elapsed().as_millis() as u64;
    let ttft_ms = ttft.map(|item| item.as_millis() as u64).unwrap_or(0);
    fill_missing_rates(&mut timings, ttft_ms, total_ms);
    let produced = !text.trim().is_empty() || !tool_name.is_empty() || timings.completion_tokens > 0 || timings.gen_tps > 0.0;
    let error = if produced || cancelled {
        String::new()
    } else {
        "The model returned an empty reply.".into()
    };
    Ok(Sample {
        load_ms: timings.load_ms,
        ttft_ms,
        prompt_tokens: timings.prompt_tokens,
        completion_tokens: timings.completion_tokens,
        prompt_tps: timings.prompt_tps,
        gen_tps: timings.gen_tps,
        tool_name,
        tool_arguments,
        cancelled,
        error,
    })
}

fn apply_line(
    line: &str,
    ollama: bool,
    text: &mut String,
    tool_name: &mut String,
    tool_arguments: &mut String,
    timings: &mut central_llm_core::ProviderTimings,
    ttft: &mut Option<Duration>,
    started: Instant,
) {
    let line = line.trim();
    if line.is_empty() || line.starts_with(':') {
        return;
    }
    let payload = line.strip_prefix("data:").unwrap_or(line).trim();
    if payload.is_empty() || payload == "[DONE]" {
        return;
    }
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return;
    };
    let signals = if ollama {
        observe_ollama_payload(&value)
    } else {
        observe_openai_payload(&value)
    };
    for signal in signals {
        match signal {
            ProbeSignal::Text(chunk) => {
                text.push_str(&chunk);
                if ttft.is_none() {
                    *ttft = Some(started.elapsed());
                }
            }
            ProbeSignal::ToolName(name) => {
                if tool_name.is_empty() {
                    *tool_name = name;
                }
                if ttft.is_none() {
                    *ttft = Some(started.elapsed());
                }
            }
            ProbeSignal::ToolArguments(arguments) => tool_arguments.push_str(&arguments),
            ProbeSignal::Done(next) => *timings = next,
        }
    }
}

fn request_body(target: &Target, task: &central_llm_core::BenchTask, ollama: bool) -> Value {
    let user = if task.image && ollama {
        json!({"role": "user", "content": task.prompt, "images": [RED_PNG]})
    } else if task.image {
        json!({"role": "user", "content": [
            {"type": "text", "text": task.prompt},
            {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{RED_PNG}")}}
        ]})
    } else {
        json!({"role": "user", "content": task.prompt})
    };
    let tools = json!([{
        "type": "function",
        "function": {
            "name": "add",
            "description": "Add two integers.",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "integer"}, "b": {"type": "integer"}},
                "required": ["a", "b"]
            }
        }
    }]);
    if ollama {
        let mut body = json!({
            "model": target.model_id,
            "messages": [user],
            "stream": true,
            "think": false,
            "keep_alive": "10m",
            "options": {"temperature": 0, "num_predict": task.max_tokens}
        });
        if task.tools {
            body["tools"] = tools;
        }
        body
    } else {
        let mut body = json!({
            "model": target.model_id,
            "messages": [user],
            "stream": true,
            "temperature": 0,
            "max_tokens": task.max_tokens,
            "chat_template_kwargs": {"enable_thinking": false}
        });
        if task.tools {
            body["tools"] = tools;
            body["tool_choice"] = json!("auto");
        }
        body
    }
}

async fn sample_vram(state: &AppState, target: &Target, baseline_mib: u32) -> u32 {
    if target.provider == ProviderId::Ollama || target.provider == ProviderId::OllamaCloud {
        return ollama_vram_mib(state, target).await.unwrap_or(0);
    }
    let used = runtime::detect_vram_used_mib().unwrap_or(0);
    used.saturating_sub(baseline_mib)
}

async fn ollama_vram_mib(state: &AppState, target: &Target) -> Option<u32> {
    let response = state
        .client
        .get(format!("{}/api/ps", target.origin.trim_end_matches('/')))
        .send()
        .await
        .ok()?;
    let value = response.json::<Value>().await.ok()?;
    let models = value.get("models").and_then(|item| item.as_array())?;
    let wanted = target.model_id.to_ascii_lowercase();
    let matched = models.iter().find(|item| ollama_name_matches(item, &wanted));
    let chosen = matched.or_else(|| (models.len() == 1).then(|| &models[0]))?;
    let bytes = chosen.get("size_vram").and_then(json_bytes).filter(|bytes| *bytes > 0)?;
    Some((bytes / (1024 * 1024)) as u32)
}

fn ollama_name_matches(item: &Value, wanted: &str) -> bool {
    ["name", "model"].iter().any(|key| {
        item.get(*key)
            .and_then(|name| name.as_str())
            .map(|name| {
                let name = name.to_ascii_lowercase();
                name == wanted || name.starts_with(&format!("{wanted}:")) || wanted.starts_with(&name)
            })
            .unwrap_or(false)
    })
}

fn json_bytes(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().map(|item| item as u64))
}

async fn unload_model(state: &AppState, target: &Target) {
    if target.provider == ProviderId::Ollama || target.provider == ProviderId::OllamaCloud {
        let mut request = state.client.post(format!("{}/api/generate", target.origin.trim_end_matches('/'))).json(&json!({
            "model": target.model_id,
            "keep_alive": 0
        }));
        if !target.key.is_empty() {
            request = request.header("authorization", format!("Bearer {}", target.key));
        }
        let _ = request.send().await;
        return;
    }
    let _ = state
        .client
        .post(format!("{}/models/unload", target.origin.trim_end_matches('/')))
        .json(&json!({ "model": target.model_id }))
        .send()
        .await;
}
