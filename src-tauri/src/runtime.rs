use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use central_llm_core::{
    bundled_origin, collect_projectors, fit_local_models_with_quant, llama_command_args,
    scan_all_model_dirs, AppSettings, CatalogModel, LlamaLaunch, DEFAULT_PORT, DEFAULT_VRAM_BYTES,
};
use tauri::{AppHandle, Manager};

pub struct LlamaProcess {
    child: Option<Child>,
    pub origin: String,
    pub mode: String,
    pub binary_path: Option<String>,
    pub binary_found: bool,
    pub running: bool,
    pub detail: String,
    fingerprint: String,
    /// Model path, mmproj, GPU layers, and port. Code mode does not change this.
    launch_key: String,
    loaded_model: String,
}

impl LlamaProcess {
    pub fn new() -> Self {
        Self {
            child: None,
            origin: bundled_origin(DEFAULT_PORT),
            mode: "bundled".into(),
            binary_path: None,
            binary_found: false,
            running: false,
            detail: "The local server has not been started.".into(),
            fingerprint: String::new(),
            launch_key: String::new(),
            loaded_model: String::new(),
        }
    }
}

impl Drop for LlamaProcess {
    fn drop(&mut self) {
        stop(self);
    }
}

/// Stop the bundled server. On Windows the process is also in a job that
/// Windows kills when this process exits, including a crash or a forced close.
pub fn stop(process: &mut LlamaProcess) {
    stop_child(&mut process.child);
    process.running = false;
}

/// Stop the bundled server and forget which GGUF it had, so Ollama can use the GPU.
pub fn release_for_other_model(process: &mut LlamaProcess) {
    process.loaded_model.clear();
    process.launch_key.clear();
    process.fingerprint.clear();
    stop(process);
    process.detail = "llama-server is stopped so another model can use the GPU.".into();
}

pub fn loaded_model_id(process: &LlamaProcess) -> Option<String> {
    if process.mode == "bundled" && process.child.is_some() && !process.loaded_model.trim().is_empty() {
        Some(process.loaded_model.clone())
    } else {
        None
    }
}

pub fn child_pid(process: &LlamaProcess) -> Option<u32> {
    process.child.as_ref().map(|child| child.id())
}

pub fn parse_process_vram(csv: &str, pid: u32) -> Option<u32> {
    csv.lines().find_map(|line| {
        let mut parts = line.split(',');
        let got = parts.next()?.trim().parse::<u32>().ok()?;
        let mib = parts.next()?.trim().parse::<u32>().ok()?;
        (got == pid && mib > 0).then_some(mib)
    })
}

#[cfg(test)]
mod vram_tests {
    use super::parse_process_vram;

    #[test]
    fn process_vram_matches_the_llama_server_pid() {
        let csv = "111, 45\n222, 8192\n";
        assert_eq!(parse_process_vram(csv, 222), Some(8192));
        assert_eq!(parse_process_vram(csv, 111), Some(45));
        assert_eq!(parse_process_vram(csv, 9), None);
    }
}

pub fn vram_for_pid(pid: u32) -> Option<u32> {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-compute-apps=pid,used_memory", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_process_vram(&text, pid)
}

pub fn force_restart(process: &mut LlamaProcess) {
    process.fingerprint.clear();
    process.launch_key.clear();
    stop(process);
}

pub fn prepared_models(
    settings: &AppSettings,
    overrides: &HashMap<String, u32>,
) -> Vec<CatalogModel> {
    prepared_models_with_quant(settings, overrides, &HashMap::new())
}

pub fn prepared_models_with_quant(
    settings: &AppSettings,
    overrides: &HashMap<String, u32>,
    kv_overrides: &HashMap<String, String>,
) -> Vec<CatalogModel> {
    let mut models =
        scan_all_model_dirs(Path::new(&settings.models_dir), &settings.extra_model_dirs);
    let projectors =
        collect_projectors(Path::new(&settings.models_dir), &settings.extra_model_dirs);
    fit_local_models_with_quant(
        &mut models,
        &projectors,
        detect_vram_bytes(),
        overrides,
        kv_overrides,
    );
    models
}

pub fn detect_vram_bytes() -> u64 {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let Ok(output) = command.output() else {
        return DEFAULT_VRAM_BYTES;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.split(|ch: char| !ch.is_ascii_digit())
        .find(|part| !part.is_empty())
        .and_then(|part| part.parse::<u64>().ok())
        .filter(|mib| *mib >= 1024)
        .map(|mib| mib * 1024 * 1024)
        .unwrap_or(DEFAULT_VRAM_BYTES)
}

pub fn detect_vram_used_mib() -> Option<u32> {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split(|ch: char| !ch.is_ascii_digit())
        .find(|part| !part.is_empty())
        .and_then(|part| part.parse::<u32>().ok())
}

pub fn sync_runtime(
    app: &AppHandle,
    process: &mut LlamaProcess,
    settings: &AppSettings,
    overrides: &HashMap<String, u32>,
    active_model: Option<&str>,
) -> Result<(), String> {
    let custom = normalize_origin(&settings.llama_server_url);
    let kv_overrides = app
        .try_state::<crate::AppState>()
        .and_then(|state| {
            let guard = state.store.try_lock().ok()?;
            guard.model_kv_quant_overrides().ok()
        })
        .unwrap_or_default();
    let models = prepared_models_with_quant(settings, overrides, &kv_overrides);
    let requested = active_model
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let kept = process.loaded_model.trim();
            if kept.is_empty() {
                None
            } else {
                Some(kept.to_string())
            }
        });
    let chosen = requested.as_deref().and_then(|id| {
        models.iter().find(|model| {
            model.provider == central_llm_core::ProviderId::Local
                && model.chat_capable
                && (model.id == id || model.name == id)
        })
    });
    let fingerprint = match &chosen {
        Some(model) => format!(
            "{custom}|{}|{}|{}|{}|{}|{}",
            settings.models_dir,
            settings.extra_model_dirs.join(";"),
            settings.gpu_layers,
            model.path.as_deref().unwrap_or(""),
            model.context_limit,
            model.mmproj_path.as_deref().unwrap_or("")
        ),
        None => format!("{custom}|idle"),
    };
    if !custom.is_empty() {
        stop_child(&mut process.child);
        process.mode = "custom".into();
        process.origin = custom;
        process.fingerprint = fingerprint;
        process.running = false;
        process.loaded_model.clear();
        process.detail = format!("Using your server at {}.", process.origin);
        return Ok(());
    }

    let binary = find_binary(app);
    process.binary_found = binary.is_some();
    process.binary_path = binary.as_ref().map(|path| path.display().to_string());
    process.mode = "bundled".into();
    process.origin = bundled_origin(DEFAULT_PORT);
    let Some(binary) = binary else {
        stop_child(&mut process.child);
        process.running = false;
        process.fingerprint = fingerprint;
        process.detail = "The bundled llama-server was not found. The Windows installer includes it. You can also paste a server URL below.".into();
        return Ok(());
    };
    let Some(model) = chosen else {
        stop_child(&mut process.child);
        process.running = false;
        process.fingerprint = fingerprint;
        process.loaded_model.clear();
        process.detail = "Pick a local model in Chat. llama-server loads that GGUF with -m.".into();
        return Ok(());
    };
    let Some(model_path) = model.path.clone() else {
        return Err("That model has no file to load.".into());
    };
    let launch_key = format!(
        "{}|{}|{}|{}|{}|{}",
        model_path,
        model.mmproj_path.as_deref().unwrap_or(""),
        settings.gpu_layers,
        DEFAULT_PORT,
        model.context_limit.max(512),
        model.kv_quant
    );

    let alive = process
        .child
        .as_mut()
        .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
    // Same GGUF, projector, GPU layers, context limit, and KV quant: keep the process.
    if alive && process.launch_key == launch_key {
        process.running = true;
        process.fingerprint = fingerprint;
        process.loaded_model = model.id.clone();
        process.detail = format!(
            "Bundled llama-server is running {} at {}.",
            model.name, process.origin
        );
        return Ok(());
    }

    stop_child(&mut process.child);
    std::fs::create_dir_all(&settings.models_dir).map_err(|error| error.to_string())?;
    let launch = LlamaLaunch {
        binary: binary.clone(),
        model: PathBuf::from(&model_path),
        mmproj: model.mmproj_path.as_ref().map(PathBuf::from),
        port: DEFAULT_PORT,
        context: model.context_limit.max(512),
        gpu_layers: settings.gpu_layers,
        kv_quant: if model.kv_quant.eq_ignore_ascii_case("q8_0") {
            Some("q8_0".into())
        } else {
            None
        },
        cache_reuse: 256,
    };
    let args = llama_command_args(&launch);
    let mut command = Command::new(&binary);
    command.args(&args);
    if let Some(dir) = binary.parent() {
        command.current_dir(dir);
    }
    command.stdin(Stdio::null());
    if let Some(log_path) = app
        .path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("llama-server.log"))
    {
        if let Ok(mut file) = std::fs::File::create(&log_path) {
            use std::io::Write;
            let _ = writeln!(file, "command: {} {}", binary.display(), args.join(" "));
            if let Ok(cloned) = file.try_clone() {
                command
                    .stdout(Stdio::from(file))
                    .stderr(Stdio::from(cloned));
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    match command.spawn() {
        Ok(child) => {
            #[cfg(windows)]
            assign_kill_on_close(&child);
            process.child = Some(child);
            process.fingerprint = fingerprint;
            process.launch_key = launch_key;
            process.loaded_model = model.id.clone();
            std::thread::sleep(Duration::from_millis(300));
            if let Some(child) = process.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    stop_child(&mut process.child);
                    process.running = false;
                    process.launch_key.clear();
                    let log = server_log_tail(app);
                    process.detail = format!("llama-server exited while loading the model ({status}).\n{log}");
                    return Err(process.detail.clone());
                }
            }
            process.running = true;
            process.detail = format!("Loading {}…", model.name);
            Ok(())
        }
        Err(error) => {
            process.running = false;
            process.detail = format!("Could not start llama-server. {error}");
            Err(process.detail.clone())
        }
    }
}

pub fn server_log_tail(app: &AppHandle) -> String {
    let Some(path) = app
        .path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("llama-server.log"))
    else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(16);
    lines[start..].join("\n")
}

pub struct HealthSnapshot {
    pub origin: String,
    pub probe: bool,
}

pub fn health_snapshot(process: &LlamaProcess) -> HealthSnapshot {
    HealthSnapshot {
        probe: process.mode == "custom" || process.child.is_some(),
        origin: process.origin.clone(),
    }
}

pub fn apply_health(process: &mut LlamaProcess, origin: &str, healthy: bool) {
    if process.origin != origin {
        return;
    }
    process.running = healthy;
    if healthy {
        process.detail = if process.mode == "custom" {
            format!("Connected to your server at {}.", process.origin)
        } else {
            format!("Bundled llama-server is running at {}.", process.origin)
        };
    } else if process.mode == "custom" {
        process.detail = format!(
            "Could not reach {}. Check that the server is running.",
            process.origin
        );
    } else if process.binary_found {
        process.detail = format!(
            "llama-server did not answer at {}. The log is llama-server.log in the app data folder.",
            process.origin
        );
    }
}

/// One `/health` check. A listening port is not enough: llama-server answers
/// 503 `Loading model` until the GGUF is loaded.
pub async fn health_ready(client: &reqwest::Client, origin: &str) -> bool {
    healthy_once(client, origin).await
}

impl LlamaProcess {
    /// The bundled process is gone. A custom server URL has no child to watch.
    pub fn bundled_exited(&mut self) -> bool {
        if self.mode == "custom" {
            return false;
        }
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(Some(_))),
            None => true,
        }
    }
}

async fn healthy_once(client: &reqwest::Client, origin: &str) -> bool {
    let url = format!("{}/health", origin.trim_end_matches('/'));
    let Ok(response) = client.get(url).timeout(Duration::from_secs(2)).send().await else {
        return false;
    };
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    central_llm_core::health_body_ready(status, &body)
}

pub async fn probe_origin(client: &reqwest::Client, origin: &str, wait: bool) -> bool {
    if wait {
        probe_until_ready(client, origin).await
    } else {
        probe_once(client, origin).await
    }
}

async fn probe_once(client: &reqwest::Client, origin: &str) -> bool {
    let url = format!("{}/health", origin.trim_end_matches('/'));
    client
        .get(url)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map(|response| response.status().is_success())
        .unwrap_or(false)
}

async fn probe_until_ready(client: &reqwest::Client, origin: &str) -> bool {
    for _ in 0..20 {
        if probe_once(client, origin).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    false
}

pub fn find_binary(app: &AppHandle) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    let mut candidates = Vec::new();
    if let Ok(dir) = app.path().resource_dir() {
        candidates.push(dir.join("llama").join(name));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("llama").join(name));
            candidates.push(dir.join(name));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn normalize_origin(value: &str) -> String {
    let trimmed = value.trim().trim_end_matches('/');
    trimmed
        .strip_suffix("/v1")
        .unwrap_or(trimmed)
        .trim_end_matches('/')
        .to_string()
}

pub fn spawn_hidden(mut command: Command) -> std::io::Result<Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let child = command.spawn()?;
    #[cfg(windows)]
    assign_kill_on_close(&child);
    Ok(child)
}

fn stop_child(slot: &mut Option<Child>) {
    let Some(mut child) = slot.take() else {
        return;
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .creation_flags(0x08000000)
            .output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Keep llama-server in a job that dies with this process.
/// The handle stays open until the process itself exits, so a crash still
/// closes it and Windows kills the server.
#[cfg(windows)]
fn assign_kill_on_close(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    static JOB: OnceLock<isize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of_val(&info) as u32,
        );
        if configured == 0 {
            return 0;
        }
        job as isize
    });
    if job == 0 {
        return;
    }
    unsafe {
        let _ = AssignProcessToJobObject(job as *mut std::ffi::c_void, child.as_raw_handle());
    }
}

pub fn validate_origin(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() || value.starts_with("http://") || value.starts_with("https://") {
        Ok(())
    } else {
        Err("The server URL needs to start with http:// or https://.".into())
    }
}

pub fn attachment_root(data_dir: &Path) -> PathBuf {
    data_dir.join("attachments")
}

struct TempChildGuard(Option<Child>);

impl Drop for TempChildGuard {
    fn drop(&mut self) {
        stop_child(&mut self.0);
    }
}

pub fn find_embedding_gguf(settings: &AppSettings) -> Option<PathBuf> {
    let mut found = Vec::new();
    collect_embedding_ggufs(Path::new(&settings.models_dir), 3, &mut found);
    for extra in &settings.extra_model_dirs {
        let dir = Path::new(extra.trim());
        if !dir.as_os_str().is_empty() {
            collect_embedding_ggufs(dir, 3, &mut found);
        }
    }
    found.sort_by_key(|path| {
        let lower = path
            .file_name()
            .and_then(|item| item.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let rank = if lower.contains("nemotron") { 0u8 } else { 1u8 };
        (rank, lower)
    });
    found.into_iter().next()
}

fn collect_embedding_ggufs(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            collect_embedding_ggufs(&path, depth - 1, out);
            continue;
        }
        let Some(name) = path.file_name().and_then(|item| item.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".gguf") && central_llm_core::embedding_filename(&lower) {
            out.push(path);
        }
    }
}

pub async fn embed_with_local_gguf(
    app: &AppHandle,
    client: &reqwest::Client,
    model_path: &Path,
    texts: &[String],
) -> Option<Vec<Vec<f32>>> {
    let binary = find_binary(app)?;
    embed_with_binary_and_model(&binary, client, model_path, texts).await
}

pub async fn embed_with_binary_and_model(
    binary: &Path,
    client: &reqwest::Client,
    model_path: &Path,
    texts: &[String],
) -> Option<Vec<Vec<f32>>> {
    if texts.is_empty() || !binary.is_file() || !model_path.is_file() {
        return None;
    }
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
        listener.local_addr().ok()?.port()
    };
    let mut command = Command::new(binary);
    command.env("CUDA_VISIBLE_DEVICES", "");
    command.args([
        "-m",
        &model_path.display().to_string(),
        "--embedding",
        "-ngl",
        "0",
        "--device",
        "none",
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "-c",
        "2048",
        "-ub",
        "2048",
    ]);
    if let Some(dir) = binary.parent() {
        command.current_dir(dir);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = spawn_hidden(command).ok()?;
    let mut guard = TempChildGuard(Some(child));
    let origin = format!("http://127.0.0.1:{port}");
    let deadline = std::time::Instant::now() + Duration::from_secs(25);
    let mut ready = false;
    while std::time::Instant::now() < deadline {
        if let Some(child) = guard.0.as_mut() {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return None;
            }
        }
        if health_ready(client, &origin).await {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    if !ready {
        return None;
    }
    let url = format!("{origin}/v1/embeddings");
    let mut all = Vec::with_capacity(texts.len());
    for batch in texts.chunks(16) {
        let response = client
            .post(&url)
            .json(&serde_json::json!({ "input": batch }))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body: serde_json::Value = response.json().await.ok()?;
        let rows = body.get("data")?.as_array()?;
        let mut indexed: Vec<(usize, Vec<f32>)> = rows
            .iter()
            .enumerate()
            .filter_map(|(fallback_idx, row)| {
                let idx = row
                    .get("index")
                    .and_then(|item| item.as_u64())
                    .map(|item| item as usize)
                    .unwrap_or(fallback_idx);
                let vec: Vec<f32> = row
                    .get("embedding")?
                    .as_array()?
                    .iter()
                    .filter_map(|item| item.as_f64().map(|n| n as f32))
                    .collect();
                if vec.is_empty() {
                    None
                } else {
                    Some((idx, vec))
                }
            })
            .collect();
        indexed.sort_by_key(|(idx, _)| *idx);
        if indexed.len() != batch.len() {
            return None;
        }
        for (_, vec) in indexed {
            all.push(vec);
        }
    }
    drop(guard);
    Some(all)
}
