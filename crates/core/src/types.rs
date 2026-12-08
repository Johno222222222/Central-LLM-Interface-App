use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const COMFY_DEFAULT_PATH: &str =
    r"C:\Users\borna\AppData\Local\Comfy-Desktop\ComfyUI-Installs\ComfyUI\ComfyUI";
/// Path saved by v0.2 before ComfyUI Desktop moved. Migrated when it is still the stored value.
pub const COMFY_PREVIOUS_PATH: &str = r"C:\Users\borna\ComfyUI\Installs\ComfyUI\ComfyUI";
pub const OLLAMA_DEFAULT_URL: &str = "http://127.0.0.1:11434";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Local,
    Ollama,
    #[serde(rename = "ollama-cloud")]
    OllamaCloud,
    Openai,
    Anthropic,
    Gemini,
    Deepseek,
    Openrouter,
}

impl ProviderId {
    pub fn slug(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Ollama => "ollama",
            Self::OllamaCloud => "ollama-cloud",
            Self::Openai => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Deepseek => "deepseek",
            Self::Openrouter => "openrouter",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::Ollama => "Ollama",
            Self::OllamaCloud => "Ollama Cloud",
            Self::Openai => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Gemini",
            Self::Deepseek => "DeepSeek",
            Self::Openrouter => "OpenRouter",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "local" => Some(Self::Local),
            "ollama" => Some(Self::Ollama),
            "ollama-cloud" => Some(Self::OllamaCloud),
            "openai" => Some(Self::Openai),
            "anthropic" => Some(Self::Anthropic),
            "gemini" => Some(Self::Gemini),
            "deepseek" => Some(Self::Deepseek),
            "openrouter" => Some(Self::Openrouter),
            _ => None,
        }
    }

    pub fn needs_key(self) -> bool {
        !matches!(self, Self::Local | Self::Ollama)
    }

    pub fn all_hosted() -> &'static [ProviderId] {
        &[
            Self::OllamaCloud,
            Self::Openai,
            Self::Anthropic,
            Self::Gemini,
            Self::Deepseek,
            Self::Openrouter,
        ]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Default,
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn cycle(self) -> Self {
        match self {
            Self::Default => Self::Low,
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::Default,
        }
    }

    /// Level sent to a provider when Think is on. Default maps to medium so the
    /// toggle changes the request instead of leaving the provider's own default.
    pub fn api_value(self) -> &'static str {
        match self {
            Self::Default | Self::Medium => "medium",
            Self::Low => "low",
            Self::High => "high",
        }
    }

    pub fn anthropic_budget(self) -> u32 {
        match self {
            Self::Low => 1_024,
            Self::Default | Self::Medium => 4_096,
            Self::High => 16_000,
        }
    }
}

impl Default for Effort {
    fn default() -> Self {
        Self::Default
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl Default for Appearance {
    fn default() -> Self {
        Self::Dark
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSettings {
    pub temperature: f64,
    pub top_p: f64,
    pub max_tokens: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub think_budget: Option<u32>,
    #[serde(default)]
    pub custom_params: Map<String, Value>,
    #[serde(default)]
    pub agent: bool,
    #[serde(default)]
    pub sandbox: bool,
    #[serde(default)]
    pub code: bool,
    /// Read-only investigation that produces an interactive Plan card before executing.
    #[serde(default)]
    pub plan: bool,
    /// See the screen and act, one approved action at a time.
    #[serde(default)]
    pub desktop: bool,
    /// Unrestricted Orchestrator Mode: single point of contact, auto-executes non-destructive
    /// tools (including hybrid mouse/keyboard computer use, file writes, downloads, ComfyUI, and subagents).
    #[serde(default)]
    pub orchestrator: bool,
    /// Folder Code mode may read and edit.
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub voice: bool,
    #[serde(default)]
    pub think: bool,
    #[serde(default)]
    pub effort: Effort,
    /// Per-chat tool toggles. Risky tools stay off until the user turns them on.
    #[serde(default)]
    pub tools: ToolToggles,
    /// Saved persona applied to this chat. Empty means none.
    #[serde(default)]
    pub persona_id: String,
    /// Saved agent applied to this chat. Empty means none.
    #[serde(default)]
    pub agent_id: String,
    /// Knowledge collection attached to this chat. Empty means off.
    #[serde(default)]
    pub kb_collection_id: String,
    /// Smart Local Router: auto-picks vision, coding, or fastest local model per message.
    #[serde(default)]
    pub auto_route: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolToggles {
    #[serde(default)]
    pub web_search: bool,
    #[serde(default)]
    pub web_fetch: bool,
    #[serde(default)]
    pub files: bool,
    #[serde(default)]
    pub shell: bool,
    #[serde(default)]
    pub screenshot: bool,
    #[serde(default)]
    pub mcp: bool,
    /// List and run saved ComfyUI workflows inline in chat with 12 GB VRAM swap.
    #[serde(default = "default_true")]
    pub comfy: bool,
    /// Reads about this app. On unless the user turns the App group off.
    #[serde(default = "default_true")]
    pub app: bool,
    /// Engine Bridge tools: read-only Local Asset Vault search, headless Blender 5.3 mesh pipeline, and UE 5.8 UBT/log doctor.
    #[serde(default = "default_true")]
    pub engine: bool,
    /// Hybrid mouse/keyboard computer use (Windows UI Automation + annotated screenshot grid).
    #[serde(default)]
    pub desktop_control: bool,
}

impl Default for ToolToggles {
    fn default() -> Self {
        Self {
            web_search: false,
            web_fetch: false,
            files: false,
            shell: false,
            screenshot: false,
            mcp: false,
            comfy: true,
            app: true,
            engine: true,
            desktop_control: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolStep {
    pub id: String,
    pub name: String,
    pub arguments: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// running, approval, done, denied, or error
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    /// Small image for a desktop approval card. A data URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// Steps a helper took. Empty for a normal tool call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ToolStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// HTTP / Streamable-HTTP MCP endpoint (e.g. http://127.0.0.1:8000/mcp). Empty for stdio servers.
    #[serde(default)]
    pub url: String,
    /// Optional HTTP headers forwarded on HTTP MCP calls (never displayed in plain UI detail).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Optional environment variables forwarded to stdio MCP processes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// "writes" (default: reads auto, writes/commands ask), "always", or "never".
    #[serde(default = "default_mcp_approval")]
    pub approval: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_mcp_approval() -> String {
    "writes".into()
}

fn default_true() -> bool {
    true
}

fn default_ollama_url() -> String {
    OLLAMA_DEFAULT_URL.to_string()
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            temperature: 0.7,
            top_p: 0.95,
            max_tokens: 4_096,
            think_budget: None,
            custom_params: Map::new(),
            agent: false,
            sandbox: false,
            code: false,
            plan: false,
            desktop: false,
            orchestrator: false,
            workspace: String::new(),
            voice: false,
            think: false,
            effort: Effort::Default,
            tools: ToolToggles::default(),
            persona_id: String::new(),
            agent_id: String::new(),
            kb_collection_id: String::new(),
            auto_route: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    /// Empty means the app should auto-start the bundled llama-server.
    pub llama_server_url: String,
    pub comfy_host: String,
    pub comfy_port: u32,
    pub comfy_path: String,
    /// Empty uses `{comfy_path}/models/checkpoints`.
    #[serde(default)]
    pub image_models_dir: String,
    /// Empty uses `{comfy_path}/models/video`.
    #[serde(default)]
    pub video_models_dir: String,
    /// Empty uses `{comfy_path}/models/loras`. Kept so older databases still open.
    #[serde(default)]
    pub lora_models_dir: String,
    /// One ComfyUI models root. Empty means detect ComfyUI-Shared, then a Desktop config, then the install folder.
    #[serde(default)]
    pub comfy_models_dir: String,
    #[serde(default = "default_ollama_url")]
    pub ollama_url: String,
    #[serde(default = "default_true")]
    pub ollama_enabled: bool,
    pub models_dir: String,
    pub output_dir: String,
    pub appearance: Appearance,
    pub context_length: u32,
    pub gpu_layers: u32,
    /// Extra GGUF folders scanned in place. The app folder stays `models_dir`.
    #[serde(default)]
    pub extra_model_dirs: Vec<String>,
    /// Folders the Files tool is allowed to read. Empty means the tool cannot read anything.
    #[serde(default)]
    pub approved_folders: Vec<String>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    /// Speak assistant replies with the local TTS voice.
    #[serde(default)]
    pub speak_replies: bool,
    /// Put the transcript in the box and send it.
    #[serde(default = "default_true")]
    pub voice_auto_send: bool,
    /// Whisper ggml name, such as base.en. Speech-to-text runs on the CPU.
    #[serde(default = "default_stt_model")]
    pub stt_model: String,
    /// Piper voice id. Chatterbox GGUF is listed when the file is present.
    #[serde(default = "default_tts_voice")]
    pub tts_voice: String,
    /// Empty uses the system default microphone.
    #[serde(default)]
    pub mic_device: String,
    /// How many desktop actions one message may run. Allow-all still stops here.
    #[serde(default = "default_desktop_cap")]
    pub desktop_step_cap: u32,
    /// Calculator plugin. On until the user turns it off.
    #[serde(default = "default_true")]
    pub calculator_enabled: bool,
    /// Weather plugin. Off until the user turns it on.
    #[serde(default)]
    pub weather_enabled: bool,
    /// Save remembered facts without an extra confirmation.
    #[serde(default)]
    pub memory_auto: bool,
    /// Tool steps one reply may use, including every helper. Code mode keeps its own limit.
    #[serde(default = "default_desktop_cap")]
    pub agent_step_cap: u32,
    /// Closing the main window hides to the system tray so scheduled tasks stay active.
    #[serde(default)]
    pub minimize_to_tray: bool,
    /// Visual dark-mode theme palette: obsidian-amber, midnight-cyan, oled-black, ue5-slate.
    #[serde(default = "default_theme_palette")]
    pub theme_palette: String,
    /// Register a Windows global push-to-talk hotkey that toggles the microphone from any app.
    #[serde(default = "default_true")]
    pub global_ptt_enabled: bool,
    /// Configurable global PTT chord (default "Ctrl+Shift+Space").
    #[serde(default = "default_global_ptt_hotkey")]
    pub global_ptt_hotkey: String,
    /// Optional specialist model used when Plan mode is enabled.
    #[serde(default)]
    pub planner_model_id: String,
    /// Optional specialist model handed off to on Approve & Execute.
    #[serde(default)]
    pub executor_model_id: String,
    /// Optional specialist quality-control model used by `/review`.
    #[serde(default)]
    pub reviewer_model_id: String,
    /// Allow sequential 12 GB GPU VRAM swaps when a local sub-agent specifies a different local model.
    #[serde(default = "default_true")]
    pub local_subagent_vram_swap: bool,
    /// Dedicated main Orchestrator model (provider-agnostic; empty uses current chat model).
    #[serde(default)]
    pub orchestrator_model_id: String,
    /// Provider slug for orchestrator_model_id (empty infers from catalog / local).
    #[serde(default)]
    pub orchestrator_provider: String,
    /// Default all new chats into Orchestrator Mode.
    #[serde(default)]
    pub default_orchestrator_mode: bool,
    /// Maximum tool/subagent steps per Orchestrator turn (default 200, range 25..=500).
    #[serde(default = "default_orchestrator_cap")]
    pub orchestrator_step_cap: u32,
}

fn default_orchestrator_cap() -> u32 {
    200
}

fn default_theme_palette() -> String {
    "obsidian-amber".into()
}

fn default_global_ptt_hotkey() -> String {
    "Ctrl+Shift+Space".into()
}

fn default_desktop_cap() -> u32 {
    crate::DEFAULT_STEP_CAP
}

fn default_stt_model() -> String {
    "base.en".into()
}

fn default_tts_voice() -> String {
    "en_US-lessac-medium".into()
}

impl AppSettings {
    pub fn fresh(models_dir: impl Into<String>, output_dir: impl Into<String>) -> Self {
        Self {
            llama_server_url: String::new(),
            comfy_host: "127.0.0.1".into(),
            comfy_port: 8188,
            comfy_path: COMFY_DEFAULT_PATH.into(),
            image_models_dir: String::new(),
            video_models_dir: String::new(),
            lora_models_dir: String::new(),
            comfy_models_dir: String::new(),
            ollama_url: OLLAMA_DEFAULT_URL.into(),
            ollama_enabled: true,
            models_dir: models_dir.into(),
            output_dir: output_dir.into(),
            appearance: Appearance::Dark,
            context_length: 8_192,
            gpu_layers: 99,
            extra_model_dirs: Vec::new(),
            approved_folders: Vec::new(),
            mcp_servers: Vec::new(),
            speak_replies: false,
            voice_auto_send: true,
            stt_model: default_stt_model(),
            tts_voice: default_tts_voice(),
            mic_device: String::new(),
            desktop_step_cap: crate::DEFAULT_STEP_CAP,
            calculator_enabled: true,
            weather_enabled: false,
            memory_auto: false,
            agent_step_cap: crate::DEFAULT_STEP_CAP,
            minimize_to_tray: false,
            theme_palette: default_theme_palette(),
            global_ptt_enabled: true,
            global_ptt_hotkey: default_global_ptt_hotkey(),
            planner_model_id: String::new(),
            executor_model_id: String::new(),
            reviewer_model_id: String::new(),
            local_subagent_vram_swap: true,
            orchestrator_model_id: String::new(),
            orchestrator_provider: String::new(),
            default_orchestrator_mode: false,
            orchestrator_step_cap: default_orchestrator_cap(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub path: String,
    pub mime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default)]
    pub tool_steps: Vec<ToolStep>,
    /// done, stopped, cut_off, or error. Empty on older messages.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub stop_reason: String,
    #[serde(default)]
    pub finished_at: String,
    #[serde(default)]
    pub thinking_started_at: String,
    #[serde(default)]
    pub thinking_finished_at: String,
    /// True when this assistant message was generated in read-only Plan Mode.
    #[serde(default)]
    pub plan_mode: bool,
    /// "", "pending", "approved", or "revised".
    #[serde(default)]
    pub plan_state: String,
    /// Time to first token in milliseconds (0 when unavailable).
    #[serde(default)]
    pub ttft_ms: u32,
    /// Generation throughput in tokens/sec (0.0 when unavailable).
    #[serde(default)]
    pub gen_tps: f64,
    /// 1-based sibling branch index when regenerated or edited (0/1 when unbranched).
    #[serde(default)]
    pub branch_index: u32,
    /// Total sibling branches at this position (0/1 when unbranched).
    #[serde(default)]
    pub branch_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub model_id: String,
    pub provider: ProviderId,
    pub context_used: u32,
    pub context_limit: u32,
    #[serde(default)]
    pub project_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub model_id: String,
    pub provider: ProviderId,
    pub messages: Vec<ChatMessage>,
    pub settings: ChatSettings,
    pub context_used: u32,
    pub context_limit: u32,
    #[serde(default)]
    pub project_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    pub provider: ProviderId,
    pub family: String,
    pub context_limit: u32,
    pub installed: bool,
    pub path: Option<String>,
    pub loaded: bool,
    pub key_saved: bool,
    /// Where a local file was found, such as "App folder" or "Locally Uncensored".
    #[serde(default)]
    pub source_label: String,
    /// Largest context the slider offers, usually the model's training window.
    #[serde(default)]
    pub context_max: u32,
    /// Context the app would pick from VRAM and model size, before a manual override.
    #[serde(default)]
    pub context_auto: u32,
    /// Matching vision projector, when one was found beside the model.
    #[serde(default)]
    pub mmproj_path: Option<String>,
    /// File size in bytes when this row is a file on disk or an Ollama tag.
    #[serde(default)]
    pub size_bytes: u64,
    /// Agent/tools, Sees images, Coding, Reasoning, Small and fast, Embedding, or Not a chat model.
    #[serde(default)]
    pub tags: Vec<String>,
    /// False for TTS, embedding, and other GGUFs that llama-server cannot chat with.
    #[serde(default = "default_true")]
    pub chat_capable: bool,
    /// Active KV-cache quantization mode for local llama-server (`""` / `"f16"` or `"q8_0"`).
    #[serde(default)]
    pub kv_quant: String,
    /// Largest safe context window on this GPU when using `q8_0` KV-cache quantization.
    #[serde(default)]
    pub context_q8_max: u32,
    /// True when the user starred/pinned this model in ModelPicker or ModelsScreen.
    #[serde(default)]
    pub pinned: bool,
    /// Optional custom in-app display name alias stored in model_prefs (canonical id stays unchanged).
    #[serde(default)]
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackEntry {
    pub id: String,
    pub chat_id: String,
    pub message_id: String,
    pub rating: String,
    pub note: String,
    pub model_id: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub provider: ProviderId,
    pub saved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoadedModel {
    pub id: String,
    pub status: String,
    pub context_limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NightShiftItem {
    pub id: String,
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model_id: String,
    #[serde(default)]
    pub project_id: String,
    /// queued, running, done, error, or cancelled
    #[serde(default = "default_night_shift_status")]
    pub status: String,
    #[serde(default)]
    pub result_summary: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub started_at: String,
    #[serde(default)]
    pub finished_at: String,
}

fn default_night_shift_status() -> String {
    "queued".into()
}
