//! Local speech-to-text (whisper.cpp, CPU) and speech (Piper).
//!
//! Both stay off the GPU. Chatterbox GGUF is listed when the file is present,
//! and the app says it is not the bundled speaker.

use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::runtime::spawn_hidden;
use crate::AppState;

const WHISPER_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin";
const PIPER_ONNX: &str =
    "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/en/en_US/lessac/medium/en_US-lessac-medium.onnx";
const PIPER_JSON: &str =
    "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/en/en_US/lessac/medium/en_US-lessac-medium.onnx.json";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceChoice {
    pub id: String,
    pub label: String,
    pub available: bool,
    pub note: String,
}

#[tauri::command]
pub fn list_voices(app: AppHandle, state: State<AppState>) -> Result<Vec<VoiceChoice>, String> {
    let mut voices = vec![VoiceChoice {
        id: "en_US-lessac-medium".into(),
        label: "Piper · Lessac (US English)".into(),
        available: find_tool(&app, "piper", "piper.exe").is_some(),
        note: "Runs on the CPU. The first use downloads the voice.".into(),
    }];
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let chatter = PathBuf::from(&settings.models_dir).join("chatterbox-q8_0.gguf");
    if chatter.is_file() {
        voices.push(VoiceChoice {
            id: "chatterbox-q8_0.gguf".into(),
            label: "Chatterbox Q8".into(),
            available: false,
            note: "The GGUF is in the models folder. This build speaks with Piper. A Chatterbox runtime is not bundled.".into(),
        });
    }
    Ok(voices)
}

#[tauri::command]
pub async fn transcribe_wav(
    app: AppHandle,
    state: State<'_, AppState>,
    wav_base64: String,
) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(wav_base64.trim())
        .map_err(|_| "The recording was not valid audio.".to_string())?;
    if bytes.len() < 44 {
        return Err("The recording was too short.".into());
    }
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .get_settings()
        .map_err(|error| error.to_string())?;
    let binary = find_tool(&app, "whisper", "whisper-cli.exe").ok_or_else(|| {
        "Whisper is not installed. The Windows installer includes whisper-cli.".to_string()
    })?;
    let model_name = if settings.stt_model.trim().is_empty() {
        "base.en".to_string()
    } else {
        settings.stt_model.trim().to_string()
    };
    let model = ensure_whisper_model(&app, &state, &model_name).await?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let wav = dir.join("talk.wav");
    std::fs::write(&wav, bytes).map_err(|error| error.to_string())?;
    let mut command = Command::new(&binary);
    command
        .current_dir(binary.parent().unwrap_or(Path::new(".")))
        .args([
            "-m",
            &model.display().to_string(),
            "-f",
            &wav.display().to_string(),
            "-nt",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child =
        spawn_hidden(command).map_err(|error| format!("Could not start Whisper. {error}"))?;
    let output = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Whisper failed. {}",
            err.chars().take(240).collect::<String>()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let transcript = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("whisper_"))
        .collect::<Vec<_>>()
        .join(" ");
    if transcript.is_empty() {
        return Err("Whisper did not hear any speech.".into());
    }
    Ok(transcript)
}

#[tauri::command]
pub async fn speak_text(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<String, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("There is nothing to say.".into());
    }
    let settings = state
        .store
        .lock()
        .map_err(|_| "The app is busy.".to_string())?
        .get_settings()
        .map_err(|error| error.to_string())?;
    if settings.tts_voice.contains("chatterbox") {
        return Err("Chatterbox GGUF is in the models folder, and this build speaks with Piper. Choose Piper · Lessac in Settings.".into());
    }
    let binary = find_tool(&app, "piper", "piper.exe")
        .ok_or_else(|| "Piper is not installed. The Windows installer includes it.".to_string())?;
    let model = ensure_piper_voice(&app, &state).await?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(dir.join("speech")).map_err(|error| error.to_string())?;
    let wav = dir.join("speech").join(format!(
        "say-{}.wav",
        central_llm_core::now_stamp().replace(':', "-")
    ));
    let mut command = Command::new(&binary);
    command
        .current_dir(binary.parent().unwrap_or(Path::new(".")))
        .args([
            "--model",
            &model.display().to_string(),
            "--output_file",
            &wav.display().to_string(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child =
        spawn_hidden(command).map_err(|error| format!("Could not start Piper. {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(text.as_bytes());
    }
    let status = tokio::task::spawn_blocking(move || child.wait())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err("Piper could not speak that line.".into());
    }
    Ok(wav.display().to_string())
}

fn find_tool(app: &AppHandle, folder: &str, file: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = app.path().resource_dir() {
        candidates.push(dir.join(folder).join(file));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(folder).join(file));
            candidates.push(dir.join(file));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

async fn ensure_whisper_model(
    app: &AppHandle,
    state: &AppState,
    name: &str,
) -> Result<PathBuf, String> {
    let safe = name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '-' || *ch == '_')
        .collect::<String>();
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("whisper");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("ggml-{safe}.bin"));
    if path.is_file() {
        return Ok(path);
    }
    let url = if safe == "base.en" {
        WHISPER_URL.to_string()
    } else {
        format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{safe}.bin")
    };
    download_file(state, &url, &path).await?;
    Ok(path)
}

async fn ensure_piper_voice(app: &AppHandle, state: &AppState) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("piper");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let onnx = dir.join("en_US-lessac-medium.onnx");
    let json = dir.join("en_US-lessac-medium.onnx.json");
    if !onnx.is_file() {
        download_file(state, PIPER_ONNX, &onnx).await?;
    }
    if !json.is_file() {
        download_file(state, PIPER_JSON, &json).await?;
    }
    Ok(onnx)
}

async fn download_file(state: &AppState, url: &str, dest: &Path) -> Result<(), String> {
    let response = state
        .client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("Could not download the voice file. {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Could not download the voice file (HTTP {}).",
            response.status()
        ));
    }
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(dest, bytes).map_err(|error| error.to_string())?;
    Ok(())
}
