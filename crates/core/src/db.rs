use std::path::Path;

use rusqlite::{params, Connection};
use uuid::Uuid;

use std::collections::HashMap;

use crate::{
    search_chats, AgentProfile, AppSettings, Attachment, BenchResult, Chat, ChatMessage, ChatSearchHit,
    ChatSettings, ChatSummary, CoreError, CreateOutput, CreateRun, FeedbackEntry, KbChunk, KbCollection,
    MemoryFact, Persona, Project, ProviderId, ScheduledTask, StoredWorkflow,
};

pub fn now_stamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn new_id() -> String {
    Uuid::new_v4().to_string()
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path, defaults: &AppSettings) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| CoreError::Message(error.to_string()))?;
            }
        }
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.migrate(defaults)?;
        Ok(store)
    }

    pub fn open_memory(defaults: &AppSettings) -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.migrate(defaults)?;
        Ok(store)
    }

    fn migrate(&self, defaults: &AppSettings) -> Result<(), CoreError> {
        self.conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS settings (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                llama_server_url TEXT NOT NULL,
                comfy_host TEXT NOT NULL,
                comfy_port INTEGER NOT NULL,
                comfy_path TEXT NOT NULL,
                models_dir TEXT NOT NULL,
                output_dir TEXT NOT NULL,
                appearance TEXT NOT NULL,
                context_length INTEGER NOT NULL,
                gpu_layers INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS chats (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                model_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                settings_json TEXT NOT NULL,
                context_used INTEGER NOT NULL,
                context_limit INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                thinking TEXT,
                attachments_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                provider TEXT,
                model_id TEXT
            );
            ",
        )?;
        self.ensure_column(
            "settings",
            "extra_model_dirs",
            "extra_model_dirs TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column(
            "settings",
            "approved_folders",
            "approved_folders TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column(
            "settings",
            "mcp_servers_json",
            "mcp_servers_json TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column(
            "messages",
            "tools_json",
            "tools_json TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column("messages", "status", "status TEXT NOT NULL DEFAULT ''")?;
        self.ensure_column(
            "messages",
            "stop_reason",
            "stop_reason TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "messages",
            "finished_at",
            "finished_at TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "messages",
            "thinking_started_at",
            "thinking_started_at TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "messages",
            "thinking_finished_at",
            "thinking_finished_at TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "settings",
            "ollama_url",
            "ollama_url TEXT NOT NULL DEFAULT 'http://127.0.0.1:11434'",
        )?;
        self.ensure_column(
            "settings",
            "ollama_enabled",
            "ollama_enabled INTEGER NOT NULL DEFAULT 1",
        )?;
        self.ensure_column(
            "settings",
            "image_models_dir",
            "image_models_dir TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "settings",
            "video_models_dir",
            "video_models_dir TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "settings",
            "lora_models_dir",
            "lora_models_dir TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "settings",
            "comfy_models_dir",
            "comfy_models_dir TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "settings",
            "speak_replies",
            "speak_replies INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "settings",
            "voice_auto_send",
            "voice_auto_send INTEGER NOT NULL DEFAULT 1",
        )?;
        self.ensure_column(
            "settings",
            "stt_model",
            "stt_model TEXT NOT NULL DEFAULT 'base.en'",
        )?;
        self.ensure_column(
            "settings",
            "tts_voice",
            "tts_voice TEXT NOT NULL DEFAULT 'en_US-lessac-medium'",
        )?;
        self.ensure_column(
            "settings",
            "mic_device",
            "mic_device TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "settings",
            "desktop_step_cap",
            "desktop_step_cap INTEGER NOT NULL DEFAULT 25",
        )?;
        self.ensure_column(
            "settings",
            "calculator_enabled",
            "calculator_enabled INTEGER NOT NULL DEFAULT 1",
        )?;
        self.ensure_column(
            "settings",
            "weather_enabled",
            "weather_enabled INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "settings",
            "memory_auto",
            "memory_auto INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "settings",
            "agent_step_cap",
            "agent_step_cap INTEGER NOT NULL DEFAULT 25",
        )?;
        self.ensure_column(
            "settings",
            "minimize_to_tray",
            "minimize_to_tray INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "settings",
            "theme_palette",
            "theme_palette TEXT NOT NULL DEFAULT 'obsidian-amber'",
        )?;
        self.ensure_column(
            "chats",
            "project_id",
            "project_id TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "messages",
            "plan_mode",
            "plan_mode INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "messages",
            "plan_state",
            "plan_state TEXT NOT NULL DEFAULT ''",
        )?;
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS model_prefs (
                model_id TEXT PRIMARY KEY,
                context_length INTEGER NOT NULL
            );
            ",
        )?;
        self.ensure_column(
            "model_prefs",
            "kv_quant",
            "kv_quant TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "model_prefs",
            "pinned",
            "pinned INTEGER NOT NULL DEFAULT 0",
        )?;
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS model_prefs (
                model_id TEXT PRIMARY KEY,
                context_length INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS workflows (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                format TEXT NOT NULL,
                kind TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                inputs_json TEXT NOT NULL,
                outputs_json TEXT NOT NULL,
                missing_json TEXT NOT NULL,
                graph_path TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS create_runs (
                id TEXT PRIMARY KEY,
                workflow_id TEXT NOT NULL,
                status TEXT NOT NULL,
                error TEXT NOT NULL,
                outputs_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS benchmark_results (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                batch_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                model_id TEXT NOT NULL,
                model_name TEXT NOT NULL,
                task TEXT NOT NULL,
                status TEXT NOT NULL,
                load_ms INTEGER NOT NULL,
                ttft_ms INTEGER NOT NULL,
                prompt_tokens INTEGER NOT NULL,
                completion_tokens INTEGER NOT NULL,
                prompt_tps REAL NOT NULL,
                gen_tps REAL NOT NULL,
                vram_mib INTEGER NOT NULL,
                tool_ok INTEGER,
                error TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS feedback (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL,
                message_id TEXT NOT NULL,
                rating TEXT NOT NULL,
                note TEXT NOT NULL,
                model_id TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS personas (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                prompt TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS agents (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                model_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                prompt TEXT NOT NULL,
                tools_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS memories (
                id TEXT PRIMARY KEY,
                agent_id TEXT NOT NULL,
                text TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS kb_collections (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS kb_chunks (
                id TEXT PRIMARY KEY,
                collection_id TEXT NOT NULL,
                path TEXT NOT NULL,
                section TEXT NOT NULL,
                body TEXT NOT NULL,
                embedding_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                workspace TEXT NOT NULL DEFAULT '',
                kb_collection_id TEXT NOT NULL DEFAULT '',
                instructions TEXT NOT NULL DEFAULT '',
                comfy_subfolder TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS schedules (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                prompt TEXT NOT NULL,
                schedule_kind TEXT NOT NULL DEFAULT 'interval',
                interval_minutes INTEGER NOT NULL DEFAULT 60,
                daily_time TEXT NOT NULL DEFAULT '',
                provider TEXT NOT NULL DEFAULT '',
                model_id TEXT NOT NULL DEFAULT '',
                project_id TEXT NOT NULL DEFAULT '',
                agent_id TEXT NOT NULL DEFAULT '',
                enabled INTEGER NOT NULL DEFAULT 1,
                last_run_at TEXT NOT NULL DEFAULT '',
                last_status TEXT NOT NULL DEFAULT '',
                last_output TEXT NOT NULL DEFAULT '',
                last_chat_id TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );
            ",
        )?;
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))?;
        self.ensure_column(
            "workflows",
            "missing_files",
            "missing_files TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column(
            "workflows",
            "sort_order",
            "sort_order INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "workflows",
            "sub_mode",
            "sub_mode TEXT NOT NULL DEFAULT ''",
        )?;
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, name, kind FROM workflows WHERE sub_mode = ''")?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, name, kind) in rows {
                let inferred = crate::infer_workflow_sub_mode(&kind, &name);
                self.conn.execute(
                    "UPDATE workflows SET sub_mode = ?1 WHERE id = ?2",
                    params![inferred, id],
                )?;
            }
        }
        if count == 0 {
            self.save_settings(defaults)?;
        }
        self.conn.execute(
            "UPDATE settings SET comfy_path = ?1 WHERE comfy_path = ?2",
            rusqlite::params![crate::COMFY_DEFAULT_PATH, crate::COMFY_PREVIOUS_PATH],
        )?;
        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings, CoreError> {
        self.conn.query_row(
            "SELECT llama_server_url, comfy_host, comfy_port, comfy_path, models_dir, output_dir, appearance, context_length, gpu_layers, extra_model_dirs, approved_folders, mcp_servers_json, ollama_url, ollama_enabled, image_models_dir, video_models_dir, lora_models_dir, comfy_models_dir, speak_replies, voice_auto_send, stt_model, tts_voice, mic_device, desktop_step_cap, calculator_enabled, weather_enabled, memory_auto, agent_step_cap, minimize_to_tray, theme_palette FROM settings WHERE id = 1",
            [],
            |row| {
                let appearance: String = row.get(6)?;
                let extra: String = row.get(9)?;
                let folders: String = row.get(10)?;
                let mcp: String = row.get(11)?;
                let enabled: i64 = row.get(13)?;
                let speak: i64 = row.get(18)?;
                let auto_send: i64 = row.get(19)?;
                let calculator: i64 = row.get(24)?;
                let weather: i64 = row.get(25)?;
                let memory_auto: i64 = row.get(26)?;
                let minimize_to_tray: i64 = row.get(28)?;
                let theme_palette: String = row.get(29)?;
                Ok(AppSettings {
                    llama_server_url: row.get(0)?,
                    comfy_host: row.get(1)?,
                    comfy_port: row.get(2)?,
                    comfy_path: row.get(3)?,
                    image_models_dir: row.get(14)?,
                    video_models_dir: row.get(15)?,
                    lora_models_dir: row.get(16)?,
                    comfy_models_dir: row.get(17)?,
                    ollama_url: row.get(12)?,
                    ollama_enabled: enabled != 0,
                    models_dir: row.get(4)?,
                    output_dir: row.get(5)?,
                    appearance: parse_appearance(&appearance),
                    context_length: row.get(7)?,
                    gpu_layers: row.get(8)?,
                    extra_model_dirs: serde_json::from_str(&extra).unwrap_or_default(),
                    approved_folders: serde_json::from_str(&folders).unwrap_or_default(),
                    mcp_servers: serde_json::from_str(&mcp).unwrap_or_default(),
                    speak_replies: speak != 0,
                    voice_auto_send: auto_send != 0,
                    stt_model: row.get(20)?,
                    tts_voice: row.get(21)?,
                    mic_device: row.get(22)?,
                    desktop_step_cap: row.get::<_, u32>(23)?.clamp(1, 100),
                    calculator_enabled: calculator != 0,
                    weather_enabled: weather != 0,
                    memory_auto: memory_auto != 0,
                    agent_step_cap: row.get::<_, u32>(27)?.clamp(1, 100),
                    minimize_to_tray: minimize_to_tray != 0,
                    theme_palette: normalize_theme_palette(&theme_palette),
                })
            },
        ).map_err(CoreError::from)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO settings (id, llama_server_url, comfy_host, comfy_port, comfy_path, models_dir, output_dir, appearance, context_length, gpu_layers, extra_model_dirs, approved_folders, mcp_servers_json, ollama_url, ollama_enabled, image_models_dir, video_models_dir, lora_models_dir, comfy_models_dir, speak_replies, voice_auto_send, stt_model, tts_voice, mic_device, desktop_step_cap, calculator_enabled, weather_enabled, memory_auto, agent_step_cap, minimize_to_tray, theme_palette)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)
             ON CONFLICT(id) DO UPDATE SET
                llama_server_url = excluded.llama_server_url,
                comfy_host = excluded.comfy_host,
                comfy_port = excluded.comfy_port,
                comfy_path = excluded.comfy_path,
                models_dir = excluded.models_dir,
                output_dir = excluded.output_dir,
                appearance = excluded.appearance,
                context_length = excluded.context_length,
                gpu_layers = excluded.gpu_layers,
                extra_model_dirs = excluded.extra_model_dirs,
                approved_folders = excluded.approved_folders,
                mcp_servers_json = excluded.mcp_servers_json,
                ollama_url = excluded.ollama_url,
                ollama_enabled = excluded.ollama_enabled,
                image_models_dir = excluded.image_models_dir,
                video_models_dir = excluded.video_models_dir,
                lora_models_dir = excluded.lora_models_dir,
                comfy_models_dir = excluded.comfy_models_dir,
                speak_replies = excluded.speak_replies,
                voice_auto_send = excluded.voice_auto_send,
                stt_model = excluded.stt_model,
                tts_voice = excluded.tts_voice,
                mic_device = excluded.mic_device,
                desktop_step_cap = excluded.desktop_step_cap,
                calculator_enabled = excluded.calculator_enabled,
                weather_enabled = excluded.weather_enabled,
                memory_auto = excluded.memory_auto,
                agent_step_cap = excluded.agent_step_cap,
                minimize_to_tray = excluded.minimize_to_tray,
                theme_palette = excluded.theme_palette",
            params![
                settings.llama_server_url,
                settings.comfy_host,
                settings.comfy_port,
                settings.comfy_path,
                settings.models_dir,
                settings.output_dir,
                appearance_name(settings.appearance),
                settings.context_length,
                settings.gpu_layers,
                serde_json::to_string(&settings.extra_model_dirs).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&settings.approved_folders).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&settings.mcp_servers).unwrap_or_else(|_| "[]".into()),
                settings.ollama_url,
                if settings.ollama_enabled { 1 } else { 0 },
                settings.image_models_dir,
                settings.video_models_dir,
                settings.lora_models_dir,
                settings.comfy_models_dir,
                if settings.speak_replies { 1 } else { 0 },
                if settings.voice_auto_send { 1 } else { 0 },
                settings.stt_model,
                settings.tts_voice,
                settings.mic_device,
                settings.desktop_step_cap.clamp(1, 100),
                if settings.calculator_enabled { 1 } else { 0 },
                if settings.weather_enabled { 1 } else { 0 },
                if settings.memory_auto { 1 } else { 0 },
                settings.agent_step_cap.clamp(1, 100),
                if settings.minimize_to_tray { 1 } else { 0 },
                normalize_theme_palette(&settings.theme_palette),
            ],
        )?;
        Ok(())
    }

    pub fn list_chats(&self) -> Result<Vec<ChatSummary>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, created_at, updated_at, model_id, provider, context_used, context_limit, project_id
             FROM chats ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ChatSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                model_id: row.get(4)?,
                provider: parse_provider(&row.get::<_, String>(5)?),
                context_used: row.get(6)?,
                context_limit: row.get(7)?,
                project_id: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn get_chat(&self, id: &str) -> Result<Chat, CoreError> {
        let summary = self.chat_summary(id)?;
        let settings = self.chat_settings(id)?;
        let mut stmt = self.conn.prepare(
            "SELECT id, role, content, thinking, attachments_json, created_at, provider, model_id, tools_json, status, stop_reason, finished_at, thinking_started_at, thinking_finished_at, plan_mode, plan_state
             FROM messages WHERE chat_id = ?1 ORDER BY created_at ASC, rowid ASC",
        )?;
        let messages = stmt
            .query_map(params![id], |row| {
                let attachments: String = row.get(4)?;
                let provider: Option<String> = row.get(6)?;
                let tools: String = row.get(8)?;
                let plan_mode: i64 = row.get(14)?;
                Ok(ChatMessage {
                    id: row.get(0)?,
                    role: row.get(1)?,
                    content: row.get(2)?,
                    thinking: row.get(3)?,
                    attachments: serde_json::from_str(&attachments).unwrap_or_default(),
                    created_at: row.get(5)?,
                    provider: provider.as_deref().and_then(ProviderId::from_slug),
                    model_id: row.get(7)?,
                    tool_steps: serde_json::from_str(&tools).unwrap_or_default(),
                    status: row.get(9)?,
                    stop_reason: row.get(10)?,
                    finished_at: row.get(11)?,
                    thinking_started_at: row.get(12)?,
                    thinking_finished_at: row.get(13)?,
                    plan_mode: plan_mode != 0,
                    plan_state: row.get(15)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Chat {
            id: summary.id,
            title: summary.title,
            created_at: summary.created_at,
            updated_at: summary.updated_at,
            model_id: summary.model_id,
            provider: summary.provider,
            messages,
            settings,
            context_used: summary.context_used,
            context_limit: summary.context_limit,
            project_id: summary.project_id,
        })
    }

    pub fn create_chat(
        &self,
        provider: ProviderId,
        model_id: &str,
        context_limit: u32,
    ) -> Result<Chat, CoreError> {
        let id = Uuid::new_v4().to_string();
        let stamp = now_stamp();
        let settings = ChatSettings::default();
        let settings_json = serde_json::to_string(&settings)?;
        self.conn.execute(
            "INSERT INTO chats (id, title, created_at, updated_at, model_id, provider, settings_json, context_used, context_limit)
             VALUES (?1, 'New chat', ?2, ?2, ?3, ?4, ?5, 0, ?6)",
            params![id, stamp, model_id, provider.slug(), settings_json, context_limit],
        )?;
        self.get_chat(&id)
    }

    pub fn delete_chat(&self, id: &str) -> Result<(), CoreError> {
        self.conn
            .execute("DELETE FROM chats WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn update_chat_model(
        &self,
        id: &str,
        provider: ProviderId,
        model_id: &str,
        context_limit: u32,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE chats SET provider = ?1, model_id = ?2, context_limit = ?3, updated_at = ?4 WHERE id = ?5",
            params![provider.slug(), model_id, context_limit, now_stamp(), id],
        )?;
        Ok(())
    }

    pub fn update_chat_settings(&self, id: &str, settings: &ChatSettings) -> Result<(), CoreError> {
        let json = serde_json::to_string(settings)?;
        self.conn.execute(
            "UPDATE chats SET settings_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![json, now_stamp(), id],
        )?;
        Ok(())
    }

    pub fn insert_message(&self, chat_id: &str, message: &ChatMessage) -> Result<(), CoreError> {
        let attachments = serde_json::to_string(&message.attachments)?;
        self.conn.execute(
            "INSERT INTO messages (id, chat_id, role, content, thinking, attachments_json, created_at, provider, model_id, tools_json, plan_mode, plan_state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                message.id,
                chat_id,
                message.role,
                message.content,
                message.thinking,
                attachments,
                message.created_at,
                message.provider.map(|provider| provider.slug().to_string()),
                message.model_id,
                serde_json::to_string(&message.tool_steps).unwrap_or_else(|_| "[]".into()),
                if message.plan_mode { 1 } else { 0 },
                message.plan_state,
            ],
        )?;
        Ok(())
    }

    pub fn set_message_plan_state(&self, message_id: &str, plan_state: &str) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE messages SET plan_state = ?1 WHERE id = ?2",
            params![plan_state, message_id],
        )?;
        Ok(())
    }

    pub fn set_chat_project(&self, chat_id: &str, project_id: &str) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE chats SET project_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![project_id, now_stamp(), chat_id],
        )?;
        Ok(())
    }

    pub fn update_message(
        &self,
        id: &str,
        content: &str,
        thinking: Option<&str>,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE messages SET content = ?1, thinking = ?2 WHERE id = ?3",
            params![content, thinking, id],
        )?;
        Ok(())
    }

    pub fn save_tool_steps(
        &self,
        id: &str,
        content: &str,
        thinking: Option<&str>,
        tool_steps: &[crate::ToolStep],
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE messages SET content = ?1, thinking = ?2, tools_json = ?3 WHERE id = ?4",
            params![
                content,
                thinking,
                serde_json::to_string(tool_steps).unwrap_or_else(|_| "[]".into()),
                id
            ],
        )?;
        Ok(())
    }

    pub fn save_reply_meta(
        &self,
        id: &str,
        status: &str,
        stop_reason: &str,
        finished_at: &str,
        thinking_started_at: &str,
        thinking_finished_at: &str,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE messages SET status = ?1, stop_reason = ?2, finished_at = ?3, thinking_started_at = ?4, thinking_finished_at = ?5 WHERE id = ?6",
            params![
                status,
                stop_reason,
                finished_at,
                thinking_started_at,
                thinking_finished_at,
                id
            ],
        )?;
        Ok(())
    }

    pub fn touch_chat(
        &self,
        id: &str,
        title: Option<&str>,
        context_used: u32,
        context_limit: u32,
    ) -> Result<(), CoreError> {
        if let Some(title) = title {
            self.conn.execute(
                "UPDATE chats SET title = ?1, updated_at = ?2, context_used = ?3, context_limit = ?4 WHERE id = ?5",
                params![title, now_stamp(), context_used, context_limit, id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE chats SET updated_at = ?1, context_used = ?2, context_limit = ?3 WHERE id = ?4",
                params![now_stamp(), context_used, context_limit, id],
            )?;
        }
        Ok(())
    }

    fn chat_summary(&self, id: &str) -> Result<ChatSummary, CoreError> {
        self.conn
            .query_row(
                "SELECT id, title, created_at, updated_at, model_id, provider, context_used, context_limit, project_id FROM chats WHERE id = ?1",
                params![id],
                |row| {
                    Ok(ChatSummary {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at: row.get(2)?,
                        updated_at: row.get(3)?,
                        model_id: row.get(4)?,
                        provider: parse_provider(&row.get::<_, String>(5)?),
                        context_used: row.get(6)?,
                        context_limit: row.get(7)?,
                        project_id: row.get(8)?,
                    })
                },
            )
            .map_err(|_| CoreError::Message("That chat is not on this computer.".into()))
    }

    fn chat_settings(&self, id: &str) -> Result<ChatSettings, CoreError> {
        let json: String = self.conn.query_row(
            "SELECT settings_json FROM chats WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        Ok(serde_json::from_str(&json).unwrap_or_default())
    }

    pub fn model_context_overrides(&self) -> Result<HashMap<String, u32>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT model_id, context_length FROM model_prefs WHERE context_length > 0")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (id, value) = row?;
            map.insert(id, value);
        }
        Ok(map)
    }

    pub fn model_pinned_ids(&self) -> Result<std::collections::HashSet<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT model_id FROM model_prefs WHERE pinned != 0")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = std::collections::HashSet::new();
        for row in rows {
            set.insert(row?);
        }
        Ok(set)
    }

    pub fn set_model_pinned(&self, model_id: &str, pinned: bool) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO model_prefs (model_id, context_length, pinned) VALUES (?1, 0, ?2)
             ON CONFLICT(model_id) DO UPDATE SET pinned = excluded.pinned",
            params![model_id, if pinned { 1 } else { 0 }],
        )?;
        Ok(())
    }

    pub fn model_kv_quant_overrides(&self) -> Result<HashMap<String, String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT model_id, kv_quant FROM model_prefs WHERE kv_quant != ''")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (id, value) = row?;
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                map.insert(id, trimmed.to_string());
            }
        }
        Ok(map)
    }

    pub fn set_model_context(&self, model_id: &str, context: u32) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO model_prefs (model_id, context_length) VALUES (?1, ?2)
             ON CONFLICT(model_id) DO UPDATE SET context_length = excluded.context_length",
            params![model_id, context],
        )?;
        Ok(())
    }

    pub fn set_model_context_and_quant(
        &self,
        model_id: &str,
        context: u32,
        kv_quant: &str,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO model_prefs (model_id, context_length, kv_quant) VALUES (?1, ?2, ?3)
             ON CONFLICT(model_id) DO UPDATE SET context_length = excluded.context_length, kv_quant = excluded.kv_quant",
            params![model_id, context, kv_quant.trim()],
        )?;
        Ok(())
    }

    pub fn delete_messages_from(
        &self,
        chat_id: &str,
        message_id: &str,
        inclusive: bool,
    ) -> Result<(), CoreError> {
        let op = if inclusive { ">=" } else { ">" };
        self.conn.execute(
            &format!(
                "DELETE FROM messages WHERE chat_id = ?1 AND rowid {op} (
                    SELECT rowid FROM messages WHERE id = ?2 AND chat_id = ?1
                )"
            ),
            params![chat_id, message_id],
        )?;
        Ok(())
    }

    pub fn save_feedback(
        &self,
        chat_id: &str,
        message_id: &str,
        rating: &str,
        note: &str,
        model_id: &str,
    ) -> Result<(), CoreError> {
        let rating = if rating == "down" { "down" } else { "up" };
        self.conn.execute(
            "INSERT INTO feedback (id, chat_id, message_id, rating, note, model_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                Uuid::new_v4().to_string(),
                chat_id,
                message_id,
                rating,
                note,
                model_id,
                now_stamp()
            ],
        )?;
        Ok(())
    }

    pub fn list_feedback(&self) -> Result<Vec<FeedbackEntry>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_id, message_id, rating, note, model_id, created_at FROM feedback ORDER BY created_at",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(FeedbackEntry {
                id: row.get(0)?,
                chat_id: row.get(1)?,
                message_id: row.get(2)?,
                rating: row.get(3)?,
                note: row.get(4)?,
                model_id: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn list_personas(&self) -> Result<Vec<Persona>, CoreError> {
        let mut stmt = self.conn.prepare("SELECT id, name, prompt FROM personas ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            Ok(Persona {
                id: row.get(0)?,
                name: row.get(1)?,
                prompt: row.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn save_persona(&self, persona: &Persona) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO personas (id, name, prompt) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, prompt = excluded.prompt",
            params![persona.id, persona.name, persona.prompt],
        )?;
        Ok(())
    }

    pub fn delete_persona(&self, id: &str) -> Result<(), CoreError> {
        self.conn.execute("DELETE FROM personas WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_agents(&self) -> Result<Vec<AgentProfile>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, model_id, provider, prompt, tools_json FROM agents ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            let tools: String = row.get(5)?;
            Ok(AgentProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                model_id: row.get(2)?,
                provider: row.get(3)?,
                prompt: row.get(4)?,
                tools: serde_json::from_str(&tools).unwrap_or_default(),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn get_agent(&self, id: &str) -> Result<Option<AgentProfile>, CoreError> {
        Ok(self.list_agents()?.into_iter().find(|agent| agent.id == id))
    }

    pub fn save_agent(&self, agent: &AgentProfile) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO agents (id, name, model_id, provider, prompt, tools_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, model_id = excluded.model_id, provider = excluded.provider, prompt = excluded.prompt, tools_json = excluded.tools_json",
            params![
                agent.id,
                agent.name,
                agent.model_id,
                agent.provider,
                agent.prompt,
                serde_json::to_string(&agent.tools).unwrap_or_else(|_| "[]".into())
            ],
        )?;
        Ok(())
    }

    pub fn delete_agent(&self, id: &str) -> Result<(), CoreError> {
        self.conn.execute("DELETE FROM agents WHERE id = ?1", params![id])?;
        self.conn.execute("DELETE FROM memories WHERE agent_id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_memories(&self, agent_id: &str) -> Result<Vec<MemoryFact>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, agent_id, text, created_at FROM memories WHERE agent_id = ?1 ORDER BY created_at",
        )?;
        let rows = stmt.query_map(params![agent_id], |row| {
            Ok(MemoryFact {
                id: row.get(0)?,
                agent_id: row.get(1)?,
                text: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn save_memory(&self, fact: &MemoryFact) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO memories (id, agent_id, text, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET text = excluded.text",
            params![fact.id, fact.agent_id, fact.text, fact.created_at],
        )?;
        Ok(())
    }

    pub fn delete_memory(&self, id: &str) -> Result<(), CoreError> {
        self.conn.execute("DELETE FROM memories WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn search_messages(&self, query: &str) -> Result<Vec<ChatSearchHit>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.title, m.content FROM messages m JOIN chats c ON c.id = m.chat_id ORDER BY c.updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?;
        let mut grouped: Vec<(String, String, String)> = Vec::new();
        for row in rows {
            let (id, title, content) = row?;
            if let Some(existing) = grouped.iter_mut().find(|item| item.0 == id) {
                existing.2.push('\n');
                existing.2.push_str(&content);
            } else {
                grouped.push((id, title, content));
            }
        }
        Ok(search_chats(&grouped, query))
    }

    pub fn list_collections(&self) -> Result<Vec<KbCollection>, CoreError> {
        let mut stmt = self.conn.prepare("SELECT id, name FROM kb_collections ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            Ok(KbCollection {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn save_collection(&self, collection: &KbCollection) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO kb_collections (id, name) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name",
            params![collection.id, collection.name],
        )?;
        Ok(())
    }

    pub fn delete_collection(&self, id: &str) -> Result<(), CoreError> {
        self.conn.execute("DELETE FROM kb_chunks WHERE collection_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM kb_collections WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_chunks(&self, collection_id: &str) -> Result<Vec<KbChunk>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, collection_id, path, section, body, embedding_json FROM kb_chunks WHERE collection_id = ?1",
        )?;
        let rows = stmt.query_map(params![collection_id], |row| {
            let embedding: String = row.get(5)?;
            Ok(KbChunk {
                id: row.get(0)?,
                collection_id: row.get(1)?,
                path: row.get(2)?,
                section: row.get(3)?,
                text: row.get(4)?,
                embedding: serde_json::from_str(&embedding).unwrap_or_default(),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn replace_chunks(&self, collection_id: &str, chunks: &[KbChunk]) -> Result<(), CoreError> {
        self.conn.execute("DELETE FROM kb_chunks WHERE collection_id = ?1", params![collection_id])?;
        for chunk in chunks {
            self.conn.execute(
                "INSERT INTO kb_chunks (id, collection_id, path, section, body, embedding_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    chunk.id,
                    collection_id,
                    chunk.path,
                    chunk.section,
                    chunk.text,
                    serde_json::to_string(&chunk.embedding).unwrap_or_else(|_| "[]".into())
                ],
            )?;
        }
        Ok(())
    }
}

pub fn new_message(
    role: &str,
    content: &str,
    attachments: Vec<Attachment>,
    provider: Option<ProviderId>,
    model_id: Option<String>,
) -> ChatMessage {
    ChatMessage {
        id: Uuid::new_v4().to_string(),
        role: role.to_string(),
        content: content.to_string(),
        thinking: None,
        attachments,
        created_at: now_stamp(),
        provider,
        model_id,
        tool_steps: Vec::new(),
        status: String::new(),
        stop_reason: String::new(),
        finished_at: String::new(),
        thinking_started_at: String::new(),
        thinking_finished_at: String::new(),
        plan_mode: false,
        plan_state: String::new(),
    }
}

impl Store {
    /// Create a consistent online snapshot of the SQLite database using `VACUUM INTO`.
    pub fn backup_to(&self, dest: &Path) -> Result<(), CoreError> {
        if dest.exists() {
            let _ = std::fs::remove_file(dest);
        }
        let target = dest.to_string_lossy().replace('\'', "''");
        self.conn
            .execute_batch(&format!("VACUUM INTO '{target}';"))?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, workspace, kb_collection_id, instructions, comfy_subfolder, created_at, updated_at
             FROM projects ORDER BY updated_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Project {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                workspace: row.get(3)?,
                kb_collection_id: row.get(4)?,
                instructions: row.get(5)?,
                comfy_subfolder: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn get_project(&self, id: &str) -> Result<Option<Project>, CoreError> {
        if id.trim().is_empty() {
            return Ok(None);
        }
        Ok(self.list_projects()?.into_iter().find(|project| project.id == id))
    }

    pub fn save_project(&self, project: &Project) -> Result<(), CoreError> {
        let now = now_stamp();
        let created = if project.created_at.trim().is_empty() {
            now.clone()
        } else {
            project.created_at.clone()
        };
        let subfolder = crate::sanitize_subfolder(&project.comfy_subfolder);
        self.conn.execute(
            "INSERT INTO projects (id, name, description, workspace, kb_collection_id, instructions, comfy_subfolder, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                workspace = excluded.workspace,
                kb_collection_id = excluded.kb_collection_id,
                instructions = excluded.instructions,
                comfy_subfolder = excluded.comfy_subfolder,
                updated_at = excluded.updated_at",
            params![
                project.id,
                project.name,
                project.description,
                project.workspace,
                project.kb_collection_id,
                project.instructions,
                subfolder,
                created,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn delete_project(&self, id: &str) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE chats SET project_id = '' WHERE project_id = ?1",
            params![id],
        )?;
        self.conn
            .execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_schedules(&self) -> Result<Vec<ScheduledTask>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, prompt, schedule_kind, interval_minutes, daily_time, provider, model_id, project_id, agent_id, enabled, last_run_at, last_status, last_output, last_chat_id, created_at
             FROM schedules ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let enabled: i64 = row.get(10)?;
            Ok(ScheduledTask {
                id: row.get(0)?,
                name: row.get(1)?,
                prompt: row.get(2)?,
                schedule_kind: row.get(3)?,
                interval_minutes: row.get::<_, u32>(4)?.max(5),
                daily_time: row.get(5)?,
                provider: row.get(6)?,
                model_id: row.get(7)?,
                project_id: row.get(8)?,
                agent_id: row.get(9)?,
                enabled: enabled != 0,
                last_run_at: row.get(11)?,
                last_status: row.get(12)?,
                last_output: row.get(13)?,
                last_chat_id: row.get(14)?,
                created_at: row.get(15)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn save_schedule(&self, task: &ScheduledTask) -> Result<(), CoreError> {
        let created = if task.created_at.trim().is_empty() {
            now_stamp()
        } else {
            task.created_at.clone()
        };
        let kind = if task.schedule_kind.eq_ignore_ascii_case("daily") {
            "daily"
        } else {
            "interval"
        };
        self.conn.execute(
            "INSERT INTO schedules (id, name, prompt, schedule_kind, interval_minutes, daily_time, provider, model_id, project_id, agent_id, enabled, last_run_at, last_status, last_output, last_chat_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                prompt = excluded.prompt,
                schedule_kind = excluded.schedule_kind,
                interval_minutes = excluded.interval_minutes,
                daily_time = excluded.daily_time,
                provider = excluded.provider,
                model_id = excluded.model_id,
                project_id = excluded.project_id,
                agent_id = excluded.agent_id,
                enabled = excluded.enabled",
            params![
                task.id,
                task.name,
                task.prompt,
                kind,
                task.interval_minutes.max(5),
                task.daily_time,
                task.provider,
                task.model_id,
                task.project_id,
                task.agent_id,
                if task.enabled { 1 } else { 0 },
                task.last_run_at,
                task.last_status,
                task.last_output,
                task.last_chat_id,
                created,
            ],
        )?;
        Ok(())
    }

    pub fn record_schedule_run(
        &self,
        id: &str,
        status: &str,
        output: &str,
        chat_id: &str,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE schedules SET last_run_at = ?1, last_status = ?2, last_output = ?3, last_chat_id = ?4 WHERE id = ?5",
            params![now_stamp(), status, output, chat_id, id],
        )?;
        Ok(())
    }

    pub fn delete_schedule(&self, id: &str) -> Result<(), CoreError> {
        self.conn
            .execute("DELETE FROM schedules WHERE id = ?1", params![id])?;
        Ok(())
    }
}

impl Store {
    fn ensure_column(&self, table: &str, column: &str, definition: &str) -> Result<(), CoreError> {
        let mut stmt = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let names = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for name in names {
            if name? == column {
                return Ok(());
            }
        }
        self.conn
            .execute(&format!("ALTER TABLE {table} ADD COLUMN {definition}"), [])?;
        Ok(())
    }
}

impl Store {
    pub fn insert_workflow(&self, workflow: &StoredWorkflow) -> Result<(), CoreError> {
        let sub_mode = if workflow.sub_mode.trim().is_empty() {
            crate::infer_workflow_sub_mode(&workflow.kind, &workflow.name).to_string()
        } else {
            workflow.sub_mode.clone()
        };
        self.conn.execute(
            "INSERT INTO workflows (id, name, format, kind, tags_json, inputs_json, outputs_json, missing_json, graph_path, created_at, missing_files, sort_order, sub_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                workflow.id,
                workflow.name,
                workflow.format,
                workflow.kind,
                serde_json::to_string(&workflow.tags)?,
                serde_json::to_string(&workflow.inputs)?,
                serde_json::to_string(&workflow.outputs)?,
                serde_json::to_string(&workflow.missing_nodes)?,
                workflow.graph_path,
                workflow.created_at,
                serde_json::to_string(&workflow.missing_files)?,
                workflow.sort_order,
                sub_mode,
            ],
        )?;
        Ok(())
    }

    pub fn list_workflows(&self) -> Result<Vec<StoredWorkflow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, format, kind, tags_json, inputs_json, outputs_json, missing_json, graph_path, created_at, missing_files, sort_order, sub_mode
             FROM workflows ORDER BY sort_order ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], workflow_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn set_workflow_tags(&self, id: &str, tags: &[String]) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE workflows SET tags_json = ?1 WHERE id = ?2",
            params![serde_json::to_string(tags)?, id],
        )?;
        Ok(())
    }

    pub fn set_workflow_sub_mode(&self, id: &str, sub_mode: &str) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE workflows SET sub_mode = ?1 WHERE id = ?2",
            params![sub_mode.trim(), id],
        )?;
        Ok(())
    }

    pub fn move_workflow(&self, id: &str, direction: i64) -> Result<(), CoreError> {
        let workflows = self.list_workflows()?;
        let Some(index) = workflows.iter().position(|item| item.id == id) else {
            return Ok(());
        };
        let other = if direction < 0 {
            index.checked_sub(1)
        } else {
            index.checked_add(1).filter(|item| *item < workflows.len())
        };
        let Some(other) = other else { return Ok(()) };
        let left = &workflows[index];
        let right = &workflows[other];
        let left_order = if left.sort_order == right.sort_order {
            other as i64
        } else {
            right.sort_order
        };
        let right_order = if left.sort_order == right.sort_order {
            index as i64
        } else {
            left.sort_order
        };
        self.conn.execute(
            "UPDATE workflows SET sort_order = ?1 WHERE id = ?2",
            params![left_order, left.id],
        )?;
        self.conn.execute(
            "UPDATE workflows SET sort_order = ?1 WHERE id = ?2",
            params![right_order, right.id],
        )?;
        Ok(())
    }

    pub fn next_workflow_order(&self) -> Result<i64, CoreError> {
        let value: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM workflows",
            [],
            |row| row.get(0),
        )?;
        Ok(value)
    }

    pub fn delete_workflow(&self, id: &str) -> Result<(), CoreError> {
        self.conn
            .execute("DELETE FROM workflows WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn insert_benchmark(&self, row: &BenchResult) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO benchmark_results (
                id, created_at, batch_id, provider, model_id, model_name, task, status,
                load_ms, ttft_ms, prompt_tokens, completion_tokens, prompt_tps, gen_tps, vram_mib, tool_ok, error
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                row.id,
                row.created_at,
                row.batch_id,
                row.provider,
                row.model_id,
                row.model_name,
                row.task,
                row.status,
                row.load_ms,
                row.ttft_ms,
                row.prompt_tokens,
                row.completion_tokens,
                row.prompt_tps,
                row.gen_tps,
                row.vram_mib,
                row.tool_ok.map(|value| if value { 1 } else { 0 }),
                row.error,
            ],
        )?;
        Ok(())
    }

    pub fn list_benchmarks(&self) -> Result<Vec<BenchResult>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, created_at, batch_id, provider, model_id, model_name, task, status,
                    load_ms, ttft_ms, prompt_tokens, completion_tokens, prompt_tps, gen_tps, vram_mib, tool_ok, error
             FROM benchmark_results ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let tool_ok: Option<i64> = row.get(15)?;
            Ok(BenchResult {
                id: row.get(0)?,
                created_at: row.get(1)?,
                batch_id: row.get(2)?,
                provider: row.get(3)?,
                model_id: row.get(4)?,
                model_name: row.get(5)?,
                task: row.get(6)?,
                status: row.get(7)?,
                load_ms: row.get(8)?,
                ttft_ms: row.get(9)?,
                prompt_tokens: row.get(10)?,
                completion_tokens: row.get(11)?,
                prompt_tps: row.get(12)?,
                gen_tps: row.get(13)?,
                vram_mib: row.get(14)?,
                tool_ok: tool_ok.map(|value| value != 0),
                error: row.get(16)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    pub fn clear_benchmarks(&self) -> Result<(), CoreError> {
        self.conn.execute("DELETE FROM benchmark_results", [])?;
        Ok(())
    }

    pub fn insert_run(&self, run: &CreateRun) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO create_runs (id, workflow_id, status, error, outputs_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                run.id,
                run.workflow_id,
                run.status,
                run.error,
                serde_json::to_string(&run.outputs)?,
                run.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn update_run(
        &self,
        id: &str,
        status: &str,
        error: &str,
        outputs: &[CreateOutput],
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "UPDATE create_runs SET status = ?1, error = ?2, outputs_json = ?3 WHERE id = ?4",
            params![status, error, serde_json::to_string(outputs)?, id],
        )?;
        Ok(())
    }

    pub fn list_runs(&self, workflow_id: &str) -> Result<Vec<CreateRun>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, workflow_id, status, error, outputs_json, created_at FROM create_runs
             WHERE workflow_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![workflow_id], |row| {
            let outputs: String = row.get(4)?;
            Ok(CreateRun {
                id: row.get(0)?,
                workflow_id: row.get(1)?,
                status: row.get(2)?,
                error: row.get(3)?,
                outputs: serde_json::from_str(&outputs).unwrap_or_default(),
                created_at: row.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}

fn workflow_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredWorkflow> {
    let name: String = row.get(1)?;
    let kind: String = row.get(3)?;
    let tags: String = row.get(4)?;
    let inputs: String = row.get(5)?;
    let outputs: String = row.get(6)?;
    let missing: String = row.get(7)?;
    let files: String = row.get(10).unwrap_or_else(|_| "[]".into());
    let raw_sub_mode: String = row.get(12).unwrap_or_default();
    let sub_mode = if raw_sub_mode.trim().is_empty() {
        crate::infer_workflow_sub_mode(&kind, &name).to_string()
    } else {
        raw_sub_mode
    };
    Ok(StoredWorkflow {
        id: row.get(0)?,
        name,
        format: row.get(2)?,
        kind,
        sub_mode,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        inputs: serde_json::from_str(&inputs).unwrap_or_default(),
        outputs: serde_json::from_str(&outputs).unwrap_or_default(),
        missing_nodes: serde_json::from_str(&missing).unwrap_or_default(),
        missing_files: serde_json::from_str(&files).unwrap_or_default(),
        graph_path: row.get(8)?,
        created_at: row.get(9)?,
        sort_order: row.get(11).unwrap_or(0),
    })
}

fn appearance_name(appearance: crate::Appearance) -> &'static str {
    match appearance {
        crate::Appearance::System => "system",
        crate::Appearance::Light => "light",
        crate::Appearance::Dark => "dark",
    }
}

fn parse_appearance(value: &str) -> crate::Appearance {
    match value {
        "system" => crate::Appearance::System,
        "light" => crate::Appearance::Light,
        _ => crate::Appearance::Dark,
    }
}

fn normalize_theme_palette(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "midnight-cyan" => "midnight-cyan".into(),
        "oled-black" => "oled-black".into(),
        "ue5-slate" => "ue5-slate".into(),
        _ => "obsidian-amber".into(),
    }
}

fn parse_provider(value: &str) -> ProviderId {
    ProviderId::from_slug(value).unwrap_or(ProviderId::Local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySecretStore;
    use crate::SecretStore;

    #[test]
    fn a_thread_survives_reopening_the_database() {
        let dir = std::env::temp_dir().join(format!("cllm-db-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chats.db");
        let models = dir.join("models");
        let outputs = dir.join("outputs");
        let defaults =
            AppSettings::fresh(models.display().to_string(), outputs.display().to_string());
        let chat_id;
        {
            let store = Store::open(&path, &defaults).unwrap();
            let chat = store
                .create_chat(ProviderId::Local, "Qwen2.5-7B-Q4_K_M.gguf", 8192)
                .unwrap();
            chat_id = chat.id.clone();
            let message = new_message("user", "Remember this", Vec::new(), None, None);
            store.insert_message(&chat.id, &message).unwrap();
            store
                .touch_chat(&chat.id, Some("Remember this"), 4, 8192)
                .unwrap();
        }
        let store = Store::open(&path, &defaults).unwrap();
        let chat = store.get_chat(&chat_id).unwrap();
        assert_eq!(chat.messages.len(), 1);
        assert_eq!(chat.messages[0].content, "Remember this");
        assert_eq!(chat.title, "Remember this");
        assert_eq!(chat.model_id, "Qwen2.5-7B-Q4_K_M.gguf");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn api_keys_are_not_written_into_the_database() {
        let secret = "sk-test-DO_NOT_STORE_9f3a";
        let secrets = MemorySecretStore::default();
        secrets.set_key("openai", secret).unwrap();
        let dir = std::env::temp_dir().join(format!("cllm-secret-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chats.db");
        let defaults = AppSettings::fresh(
            dir.join("models").display().to_string(),
            dir.join("out").display().to_string(),
        );
        let store = Store::open(&path, &defaults).unwrap();
        let saved = serde_json::to_value(store.get_settings().unwrap()).unwrap();
        for key in saved.as_object().unwrap().keys() {
            let lower = key.to_lowercase();
            assert!(!lower.contains("secret"), "{key}");
            assert!(!lower.contains("password"), "{key}");
            assert!(
                !lower.contains("apikey") && !lower.contains("api_key"),
                "{key}"
            );
        }
        store
            .create_chat(ProviderId::Openai, "gpt-4.1-mini", 128_000)
            .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        store
            .set_model_context("Qwen2.5-7B-Q4_K_M.gguf", 32_768)
            .unwrap();
        assert_eq!(
            store
                .model_context_overrides()
                .unwrap()
                .get("Qwen2.5-7B-Q4_K_M.gguf"),
            Some(&32_768)
        );
        // Pinning a model with no manual context override must NOT insert a 0 context override.
        store.set_model_pinned("Gemma-4-12B.gguf", true).unwrap();
        assert!(store.model_pinned_ids().unwrap().contains("Gemma-4-12B.gguf"));
        assert!(!store
            .model_context_overrides()
            .unwrap()
            .contains_key("Gemma-4-12B.gguf"));
        // Theme palette round-trips through settings.
        let mut themed = store.get_settings().unwrap();
        themed.theme_palette = "ue5-slate".into();
        store.save_settings(&themed).unwrap();
        assert_eq!(store.get_settings().unwrap().theme_palette, "ue5-slate");
        let chat = store
            .create_chat(ProviderId::Local, "Qwen2.5-7B-Q4_K_M.gguf", 32_768)
            .unwrap();
        let first = new_message("user", "one", Vec::new(), None, None);
        let second = new_message("assistant", "two", Vec::new(), None, None);
        let third = new_message("user", "three", Vec::new(), None, None);
        store.insert_message(&chat.id, &first).unwrap();
        store.insert_message(&chat.id, &second).unwrap();
        store.insert_message(&chat.id, &third).unwrap();
        store
            .delete_messages_from(&chat.id, &second.id, true)
            .unwrap();
        assert_eq!(store.get_chat(&chat.id).unwrap().messages.len(), 1);
        store
            .save_feedback(&chat.id, &first.id, "down", "too short", "local-model")
            .unwrap();
        let exported = store.list_feedback().unwrap();
        assert_eq!(exported.len(), 1);
        assert_eq!(exported[0].note, "too short");
        assert!(!text.contains(secret));
        assert_eq!(secrets.get_key("openai").unwrap().as_deref(), Some(secret));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn benchmark_history_survives_a_reopen_and_can_be_cleared() {
        let dir = std::env::temp_dir().join(format!("cllm-bench-db-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("studio.db");
        let defaults = AppSettings::fresh(
            dir.join("models").display().to_string(),
            dir.join("out").display().to_string(),
        );
        let row = BenchResult {
            id: "row-1".into(),
            created_at: "2026-12-01T00:00:00Z".into(),
            batch_id: "batch".into(),
            provider: "ollama".into(),
            model_id: "gemma4:12b".into(),
            model_name: "gemma4:12b".into(),
            task: "coding".into(),
            status: "done".into(),
            load_ms: 10,
            ttft_ms: 20,
            prompt_tokens: 4,
            completion_tokens: 8,
            prompt_tps: 100.0,
            gen_tps: 40.0,
            vram_mib: 7000,
            tool_ok: None,
            error: String::new(),
        };
        {
            let store = Store::open(&path, &defaults).unwrap();
            store.insert_benchmark(&row).unwrap();
        }
        let store = Store::open(&path, &defaults).unwrap();
        let listed = store.list_benchmarks().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].model_name, "gemma4:12b");
        assert!((listed[0].gen_tps - 40.0).abs() < 0.01);
        store.clear_benchmarks().unwrap();
        assert!(store.list_benchmarks().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn projects_schedules_plan_state_and_vacuum_backup_roundtrip() {
        let dir = std::env::temp_dir().join(format!("cllm-p2-db-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("studio.db");
        let snapshot = dir.join("snapshot.db");
        let defaults = AppSettings::fresh(
            dir.join("models").display().to_string(),
            dir.join("out").display().to_string(),
        );
        let store = Store::open(&path, &defaults).unwrap();

        let project = Project {
            id: "proj-1".into(),
            name: "Project JOHNO FPS".into(),
            description: "UE5 FPS".into(),
            workspace: r"D:\JOHNO FPS".into(),
            kb_collection_id: "kb-1".into(),
            instructions: "Keep weapons data-driven.".into(),
            comfy_subfolder: "JOHNO-FPS".into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        store.save_project(&project).unwrap();
        let chat = store
            .create_chat(ProviderId::Local, "qwen.gguf", 8192)
            .unwrap();
        store.set_chat_project(&chat.id, "proj-1").unwrap();
        let mut plan_msg = new_message("assistant", "1. Inspect files", Vec::new(), None, None);
        plan_msg.plan_mode = true;
        plan_msg.plan_state = "pending".into();
        store.insert_message(&chat.id, &plan_msg).unwrap();
        store.set_message_plan_state(&plan_msg.id, "approved").unwrap();

        let task = ScheduledTask {
            id: "sched-1".into(),
            name: "Daily check".into(),
            prompt: "Summarize notes".into(),
            schedule_kind: "daily".into(),
            interval_minutes: 60,
            daily_time: "09:00".into(),
            provider: "local".into(),
            model_id: "qwen.gguf".into(),
            project_id: "proj-1".into(),
            agent_id: String::new(),
            enabled: true,
            last_run_at: String::new(),
            last_status: String::new(),
            last_output: String::new(),
            last_chat_id: String::new(),
            created_at: String::new(),
        };
        store.save_schedule(&task).unwrap();
        store
            .record_schedule_run("sched-1", "done", "All good", &chat.id)
            .unwrap();

        store.backup_to(&snapshot).unwrap();
        drop(store);

        let restored = Store::open(&snapshot, &defaults).unwrap();
        let projects = restored.list_projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Project JOHNO FPS");
        let loaded_chat = restored.get_chat(&chat.id).unwrap();
        assert_eq!(loaded_chat.project_id, "proj-1");
        assert!(loaded_chat.messages[0].plan_mode);
        assert_eq!(loaded_chat.messages[0].plan_state, "approved");
        let schedules = restored.list_schedules().unwrap();
        assert_eq!(schedules.len(), 1);
        assert_eq!(schedules[0].last_status, "done");
        assert_eq!(schedules[0].last_output, "All good");

        restored.delete_project("proj-1").unwrap();
        assert_eq!(restored.get_chat(&chat.id).unwrap().project_id, "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
