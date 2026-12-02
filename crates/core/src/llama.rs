use std::path::PathBuf;

/// Port for the bundled server. ComfyUI usually takes 8188, llama.cpp's own
/// default has moved around, so this app picks a port of its own.
pub const DEFAULT_PORT: u16 = 17860;

/// Leave about 2 GB of VRAM free on a 12 GB card so the desktop stays usable.
pub const VRAM_MARGIN_MIB: u32 = 2_048;

/// One GGUF, loaded the way a direct `llama-server -m <file>` command loads it.
/// Router mode (`--models-preset` plus an empty `--models-dir`) answers chat with
/// `model name=... failed to load` for files that `-m` loads.
#[derive(Debug, Clone)]
pub struct LlamaLaunch {
    pub binary: PathBuf,
    pub model: PathBuf,
    pub mmproj: Option<PathBuf>,
    pub port: u16,
    pub context: u32,
    pub gpu_layers: u32,
    /// Optional KV-cache quantization mode (`Some("q8_0")` enables `--flash-attn on -ctk q8_0 -ctv q8_0`).
    pub kv_quant: Option<String>,
    /// Minimum prompt prefix chunk size to reuse across turns via KV shifting (`--cache-reuse 256`).
    pub cache_reuse: u32,
}

pub fn llama_command_args(launch: &LlamaLaunch) -> Vec<String> {
    let mut args = vec![
        "-m".into(),
        launch.model.display().to_string(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        launch.port.to_string(),
        "-ngl".into(),
        launch.gpu_layers.to_string(),
        "-c".into(),
        launch.context.to_string(),
    ];
    if launch.cache_reuse > 0 {
        args.push("--cache-reuse".into());
        args.push(launch.cache_reuse.to_string());
    }
    if launch
        .kv_quant
        .as_deref()
        .is_some_and(|mode| mode.eq_ignore_ascii_case("q8_0"))
    {
        args.push("--flash-attn".into());
        args.push("on".into());
        args.push("-ctk".into());
        args.push("q8_0".into());
        args.push("-ctv".into());
        args.push("q8_0".into());
    }
    if let Some(mmproj) = &launch.mmproj {
        args.push("--mmproj".into());
        args.push(mmproj.display().to_string());
    }
    args
}

pub fn bundled_origin(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_args_load_a_small_gguf() {
        let dir = std::env::temp_dir().join(format!("cllm-launch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let model = dir.join("tiny.gguf");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x4655_4747u32.to_le_bytes());
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        std::fs::write(&model, &bytes).unwrap();
        let launch = LlamaLaunch {
            binary: PathBuf::from(
                r"C:\Program Files\Central LLM Interface App\llama\llama-server.exe",
            ),
            model: model.clone(),
            mmproj: None,
            port: DEFAULT_PORT,
            context: 4096,
            gpu_layers: 99,
            kv_quant: None,
            cache_reuse: 256,
        };
        let args = llama_command_args(&launch);
        let joined = args.join(" ");
        assert_eq!(args[0], "-m");
        assert_eq!(args[1], model.display().to_string());
        assert!(joined.contains("-ngl 99"));
        assert!(joined.contains("-c 4096"));
        assert!(joined.contains("--port 17860"));
        assert!(joined.contains("--cache-reuse 256"));
        assert!(!joined.contains("-ctk"));
        assert!(!joined.contains("--models-preset"));
        assert!(!joined.contains("--models-dir"));
        assert!(!joined.contains("--models-max"));
        let magic = std::fs::read(&model).unwrap();
        assert_eq!(&magic[0..4], b"GGUF");
        let with_q8 = LlamaLaunch {
            kv_quant: Some("q8_0".into()),
            ..launch.clone()
        };
        let q8_args = llama_command_args(&with_q8);
        assert!(q8_args
            .windows(6)
            .any(|w| w == ["--flash-attn", "on", "-ctk", "q8_0", "-ctv", "q8_0"]));
        let with_projector = LlamaLaunch {
            mmproj: Some(dir.join("mmproj-other.gguf")),
            ..launch
        };
        let projected = llama_command_args(&with_projector);
        assert!(projected.iter().any(|arg| arg == "--mmproj"));
        assert!(projected
            .iter()
            .any(|arg| arg.ends_with("mmproj-other.gguf")));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(bundled_origin(DEFAULT_PORT), "http://127.0.0.1:17860");
    }
}
