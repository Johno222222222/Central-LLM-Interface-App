//! Local speech-to-text (whisper.cpp, CPU) and speech (Piper).
//!
//! Both stay off the GPU. Chatterbox GGUF is listed when the file is present,
//! and the app says it is not the bundled speaker.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use futures_util::StreamExt;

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
    let runtime = find_tool(&app, "audiocpp", "audiocpp_cli.exe").is_some();
    voices.push(VoiceChoice {
        id: "chatterbox-q8_0.gguf".into(),
        label: "Chatterbox".into(),
        available: runtime,
        note: if !runtime {
            "The Windows installer includes the Chatterbox runtime.".into()
        } else if chatter.is_file() {
            "Uses chatterbox-q8_0.gguf. Speaks on the GPU when about 3.5 GB is free, otherwise on the CPU. Stays out of the chat picker.".into()
        } else {
            "The first use downloads the Chatterbox voice that matches this runtime.".into()
        },
    });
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
        return speak_chatterbox(&app, &state, &settings.models_dir, &text).await;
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

const CHATTERBOX_GGUF: &str =
    "https://huggingface.co/audio-cpp/audio.cpp-gguf/resolve/main/Chatterbox-GGUF/chatterbox-q8_0.gguf";
const AUDIOCPP_CUDA: &str =
    "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-windows-x64-cuda13.3.zip";

async fn speak_chatterbox(
    app: &AppHandle,
    state: &AppState,
    models_dir: &str,
    text: &str,
) -> Result<String, String> {
    let binary = chatterbox_binary(app, state).await?;
    let local = PathBuf::from(models_dir).join("chatterbox-q8_0.gguf");
    let official = official_chatterbox(app);
    let model = if official.is_file() {
        official.clone()
    } else if local.is_file() {
        local.clone()
    } else {
        if let Some(parent) = official.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        download_file(state, CHATTERBOX_GGUF, &official).await?;
        official.clone()
    };
    let voice_ref = chatterbox_voice_ref(app, state).await?;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("speech");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let wav = dir.join(format!(
        "say-{}.wav",
        central_llm_core::now_stamp().replace(':', "-")
    ));
    let backend = chatterbox_backend();
    match run_audiocpp(&binary, &model, &voice_ref, &wav, text, &backend).await {
        Ok(()) => Ok(wav.display().to_string()),
        Err(error) if backend == "cuda" => {
            let cpu = find_tool(app, "audiocpp", "audiocpp_cli.exe");
            let cpu_error = if let Some(cpu) = cpu.as_ref() {
                match run_audiocpp(cpu, &model, &voice_ref, &wav, text, "cpu").await {
                    Ok(()) => return Ok(wav.display().to_string()),
                    Err(cpu_error) => cpu_error,
                }
            } else {
                error
            };
            if model == local && chatterbox_file_rejected(&cpu_error) {
                download_official_chatterbox(state, &official).await.map_err(|err| {
                    format!("{cpu_error} The file in the models folder is not the Chatterbox package this runtime speaks. Downloading the matching voice failed. {err}")
                })?;
                let bin = cpu.unwrap_or(binary);
                run_audiocpp(&bin, &official, &voice_ref, &wav, text, "cpu").await?;
                return Ok(wav.display().to_string());
            }
            Err(cpu_error)
        }
        Err(error) if model == local && chatterbox_file_rejected(&error) => {
            download_official_chatterbox(state, &official).await.map_err(|err| {
                format!("{error} The file in the models folder is not the Chatterbox package this runtime speaks. Downloading the matching voice failed. {err}")
            })?;
            run_audiocpp(&binary, &official, &voice_ref, &wav, text, &backend).await?;
            Ok(wav.display().to_string())
        }
        Err(error) => Err(error),
    }
}

async fn download_official_chatterbox(state: &AppState, official: &Path) -> Result<(), String> {
    if let Some(parent) = official.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    download_file(state, CHATTERBOX_GGUF, official).await
}

fn chatterbox_file_rejected(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("namespace")
        || lower.contains("packed gguf")
        || lower.contains("failed to load")
        || lower.contains("not a valid")
}

async fn chatterbox_binary(app: &AppHandle, state: &AppState) -> Result<PathBuf, String> {
    if chatterbox_backend() == "cuda" {
        if let Ok(path) = ensure_cuda_audiocpp(app, state).await {
            return Ok(path);
        }
    }
    find_tool(app, "audiocpp", "audiocpp_cli.exe").ok_or_else(|| {
        "Chatterbox is not installed. The Windows installer includes audiocpp_cli.".to_string()
    })
}

fn chatterbox_backend() -> String {
    let total = crate::runtime::detect_vram_bytes() / (1024 * 1024);
    let used = u64::from(crate::runtime::detect_vram_used_mib().unwrap_or(0));
    if total.saturating_sub(used) >= 3_500 {
        "cuda".into()
    } else {
        "cpu".into()
    }
}

fn official_chatterbox(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("chatterbox")
        .join("chatterbox-q8_0.gguf")
}

async fn chatterbox_voice_ref(app: &AppHandle, state: &AppState) -> Result<PathBuf, String> {
    let path = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("chatterbox")
        .join("voice-ref.wav");
    if path.is_file() {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let piper = find_tool(app, "piper", "piper.exe").ok_or_else(|| {
        "Chatterbox needs a short reference voice. Piper is not installed, so that sample could not be made.".to_string()
    })?;
    let model = ensure_piper_voice(app, state).await?;
    let mut command = Command::new(&piper);
    command
        .current_dir(piper.parent().unwrap_or(Path::new(".")))
        .args([
            "--model",
            &model.display().to_string(),
            "--output_file",
            &path.display().to_string(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = spawn_hidden(command)
        .map_err(|error| format!("Could not start Piper for the Chatterbox voice. {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(b"Hello. This is the default speaking voice.");
    }
    let status = tokio::task::spawn_blocking(move || child.wait())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if !status.success() || !path.is_file() {
        return Err("Piper could not make the reference voice Chatterbox needs.".into());
    }
    Ok(path)
}

async fn run_audiocpp(
    binary: &Path,
    model: &Path,
    voice_ref: &Path,
    wav: &Path,
    text: &str,
    backend: &str,
) -> Result<(), String> {
    let mut command = Command::new(binary);
    command
        .current_dir(binary.parent().unwrap_or(Path::new(".")))
        .args([
            "--task",
            "clon",
            "--family",
            "chatterbox",
            "--model",
            &model.display().to_string(),
            "--backend",
            backend,
            "--text",
            text,
            "--voice-ref",
            &voice_ref.display().to_string(),
            "--out",
            &wav.display().to_string(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child =
        spawn_hidden(command).map_err(|error| format!("Could not start Chatterbox. {error}"))?;
    let output = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    let err = String::from_utf8_lossy(&output.stderr);
    let out = String::from_utf8_lossy(&output.stdout);
    let note = format!("{err}{out}").chars().take(400).collect::<String>();
    if !output.status.success() || !wav.is_file() {
        return Err(format!(
            "Chatterbox ({backend}) could not speak that line. {note}"
        ));
    }
    match ensure_pcm_wav(wav) {
        Ok(()) => Ok(()),
        Err(reason) => Err(format!(
            "Chatterbox ({backend}) did not write playable audio. {reason} {note}"
        )),
    }
}

/// Piper writes PCM WAV. audio.cpp can write float WAV or an error body. Playback
/// needs a 16-bit PCM WAV, and a bad file is reported instead of handed to the player.
fn ensure_pcm_wav(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        let preview = String::from_utf8_lossy(&bytes[..bytes.len().min(120)]);
        return Err(format!("The file is not a WAV ({preview})."));
    }
    let mut cursor = 12usize;
    let mut format = 0u16;
    let mut channels = 0u16;
    let mut rate = 0u32;
    let mut bits = 0u16;
    let mut data: Option<(usize, usize)> = None;
    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let size =
            u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = cursor + 8;
        let end = start.saturating_add(size).min(bytes.len());
        if id == b"fmt " && end >= start + 16 {
            format = u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap_or([0; 2]));
            channels = u16::from_le_bytes(bytes[start + 2..start + 4].try_into().unwrap_or([0; 2]));
            rate = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().unwrap_or([0; 4]));
            bits = u16::from_le_bytes(bytes[start + 14..start + 16].try_into().unwrap_or([0; 2]));
        } else if id == b"data" {
            data = Some((start, end));
        }
        cursor = end + (size % 2);
    }
    let Some((start, end)) = data else {
        return Err("The WAV has no audio data.".into());
    };
    if channels == 0 || rate == 0 || end <= start {
        return Err(format!(
            "The WAV header is empty (format {format}, {rate} Hz, {bits}-bit)."
        ));
    }
    if format == 1 && bits == 16 {
        return Ok(());
    }
    let samples = if format == 3 && bits == 32 {
        bytes[start..end]
            .chunks_exact(4)
            .map(|chunk| {
                let value = f32::from_le_bytes(chunk.try_into().unwrap_or([0; 4]));
                (value.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
            })
            .collect::<Vec<_>>()
    } else if format == 1 && bits == 32 {
        bytes[start..end]
            .chunks_exact(4)
            .map(|chunk| (i32::from_le_bytes(chunk.try_into().unwrap_or([0; 4])) / 65536) as i16)
            .collect::<Vec<_>>()
    } else {
        return Err(format!(
            "Unsupported WAV format {format}, {channels} ch, {rate} Hz, {bits}-bit."
        ));
    };
    if samples.is_empty() {
        return Err("The WAV data is empty.".into());
    }
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    let data_bytes = (samples.len() * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    let block = channels.saturating_mul(2);
    out.extend_from_slice(&(rate.saturating_mul(u32::from(block))).to_le_bytes());
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, out).map_err(|error| error.to_string())
}

async fn ensure_cuda_audiocpp(app: &AppHandle, state: &AppState) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("audiocpp-cuda");
    let exe = dir.join("audiocpp_cli.exe");
    if exe.is_file() {
        return Ok(exe);
    }
    #[cfg(windows)]
    {
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let zip = dir.join("cuda.zip");
        download_file(state, AUDIOCPP_CUDA, &zip).await?;
        let mut command = Command::new("powershell");
        command.args([
            "-NoProfile",
            "-Command",
            &format!(
                "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
                zip.display(),
                dir.display()
            ),
        ]);
        let mut child = spawn_hidden(command).map_err(|error| error.to_string())?;
        let status = tokio::task::spawn_blocking(move || child.wait())
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        let _ = std::fs::remove_file(&zip);
        if !status.success() {
            return Err("Could not unpack the Chatterbox GPU runtime.".into());
        }
        if let Some(found) = find_named(&dir, "audiocpp_cli.exe") {
            return Ok(found);
        }
        return Err("The Chatterbox GPU runtime did not contain audiocpp_cli.exe.".into());
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        Err(
            "The Chatterbox GPU runtime is downloaded on Windows. Speech will use the CPU runtime."
                .into(),
        )
    }
}

fn find_named(dir: &Path, file: &str) -> Option<PathBuf> {
    let direct = dir.join(file);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_named(&path, file) {
                return Some(found);
            }
        } else if path.file_name().and_then(|name| name.to_str()) == Some(file) {
            return Some(path);
        }
    }
    None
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
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut file = std::fs::File::create(dest).map_err(|error| error.to_string())?;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| error.to_string())?;
        file.write_all(&chunk).map_err(|error| error.to_string())?;
    }
    Ok(())
}
