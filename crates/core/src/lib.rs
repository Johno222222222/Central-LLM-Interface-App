//! Shared logic for Central LLM Interface App.
//!
//! The Tauri shell calls into this crate. API keys never pass through the
//! database types defined here; callers keep them in the OS keychain.

mod agents;
mod app_awareness;
mod benchmark;
mod comfy;
mod comfy_convert;
mod comfy_models;
mod code_edit;
mod comfy_run;
mod db;
mod desktop;
mod gguf;
mod knowledge;
mod llama;
mod memory;
mod model_move;
mod models;
mod plugins;
mod projects;
mod providers;
mod reply;
mod rules_skills;
mod schedules;
mod secrets;
mod smart_context;
mod sse;
mod studio;
mod tokens;
mod tools;
mod types;

pub use agents::{
    agents_index_block, helper_is_cloud_parallel, helper_tools, merged_answer, parse_spawn,
    partition_helper_batches, route_helper, route_helper_with_swap, run_sequential, spawn_allowed,
    spawn_spec, AgentProfile, HelperJob, HelperRoute, HelperTrace, SpawnRequest,
    MAX_PARALLEL_CLOUD_HELPERS,
};
pub use app_awareness::{
    open_tab_name, propose_setting, provider_key_line, quant_label, setting_is_forbidden,
    settings_report, SettingProposal, SettingSnapshot, SettingValue,
};
pub use benchmark::{
    bench_summaries, fill_missing_rates, load_failure_line, new_bench_id, observe_ollama_payload,
    observe_openai_payload, tasks_for_model, timings_from_llama, timings_from_ollama,
    tool_call_is_valid, winners, BenchResult, BenchTask, BenchWinner, ProbeSignal, ProviderTimings,
    BENCH_TASKS,
};
pub use comfy::{
    batch_warning, build_comfy_tool_overrides, build_prompt, infer_workflow_sub_mode,
    kind_from_class_types, missing_class_types, parse_workflow, parse_workflow_with_info,
    resolve_workflow_query, CreateOutput, CreateRun, InputTarget, InputValue, ParsedWorkflow,
    StoredWorkflow, WorkflowInput, WorkflowOutput,
};
pub use comfy_convert::{
    apply_prompt_overrides, class_types_of_prompt, explain_queue_error, form_from_api_prompt,
    inline_primitives, missing_model_files, strip_ui_nodes,
};
pub use comfy_models::{
    huggingface_cache_dir, is_placeholder_weight, read_hf_cache, resolve_comfy_models_root,
    HfCacheRepo, HfCacheView,
};
pub use code_edit::{
    apply_hunks, apply_search_replace, extract_code_outline, unified_diff, workspace_file,
    DiffHunk, DiffLine,
};
pub use comfy_run::{
    detect_comfy_shared_dirs, failure_from_history, folders_from_argv, folders_from_system_stats,
    friendly_execution_error, history_failed, history_finished, media_kind, pick_outputs,
    speech_sentences, view_ref_from_source, view_url, ComfyFolders, OutputPick, PickedOutput,
    RunFailure, ViewRef,
};
pub use db::{new_id, new_message, now_stamp, Store};
pub use desktop::{
    action_hits_own_window, consider_repeat, desktop_can_see, desktop_instructions, downscale_size,
    local_can_drive_desktop, map_point, on_model_action, parse_desktop_action, point_in_rect,
    primary_input_point, props_accept_images, ActionOutcome, ApprovalChoice, ApprovalReply,
    CaptureGeometry, DesktopAction, DesktopTask, StepPermit, WindowRect, ALREADY_ACTED,
    CANT_SEE_SCREEN, DEFAULT_STEP_CAP, SHOT_WIDTH, STOPPED_WITHOUT_ACTING,
};
pub use gguf::{gguf_file_is_truncated, gguf_is_truncated, read_gguf_meta, GgufMeta};
pub use knowledge::{
    chunk_document, citation, extract_text, file_name, is_indexable_name, knowledge_block,
    rank_chunks, rank_chunks_hybrid, search_spec, KbChunk, KbCollection, RankedChunk,
};
pub use memory::{
    fact_text, forget_matching, forget_spec, memory_block, remember_choice, remember_spec, search_chats,
    ChatSearchHit, MemoryFact, Persona, RememberChoice,
};
pub use model_move::{
    apply_move, clean_extra_model_dirs, delete_folders, folder_bytes, gguf_kind, inventory,
    leftovers, organize_app_models_dir, plan_move, without_sources, FolderSize, PlannedFile,
};
pub use plugins::{
    approval_label, approval_of, chat_addons, eval_math, format_weather, mcp_approval_label,
    mcp_needs_approval, needs_each_call, parse_mcp_config_json, plugin_rows, restrict_tools,
    weather_query, AddonFlags, DiscoveredMcpServer, PluginRow,
};
pub use projects::{apply_project_defaults, project_prompt_block, sanitize_subfolder, Project};
pub use rules_skills::{
    active_rules_block, discover_skills, glob_match, load_workspace_rule_files, matches_any_glob,
    parse_skill_frontmatter, read_skill_by_name, skills_index_block, RuleEntry, SkillSummary,
};
pub use schedules::{
    is_schedule_due, normalize_daily_time, schedule_cadence_label, schedule_safe_tools,
    ScheduledTask,
};
pub use llama::{bundled_origin, llama_command_args, LlamaLaunch, DEFAULT_PORT, VRAM_MARGIN_MIB};
pub use models::{
    catalog_from_ids, clamp_context_step, collect_projectors, context_ceiling,
    default_context_limit, detect_lu_model_folder, embedding_filename, family_for_model_id,
    family_from_filename, fit_local_models, fit_local_models_with_quant, hosted_catalog,
    incomplete_model_error, is_chat_gguf, loaded_ids, looks_like_vision, model_error_summary,
    model_error_text, model_tags, INCOMPLETE_MODEL, pair_mmproj, parse_model_list,
    parse_router_models, scan_all_model_dirs, scan_gguf_dir, select_model_ids, suggest_context,
    write_models_preset, CONTEXT_STEPS, DEFAULT_VRAM_BYTES,
};
pub use smart_context::{
    compact_chat_transcript, plan_smart_context_step, suggest_context_q8, SmartContextDecision,
    KV_QUANT_F16, KV_QUANT_Q8_0,
};
pub use providers::{
    build_body, build_headers, completion_url, default_origin, friendly_http_error,
    health_body_ready, is_model_loading_error, is_repetition_loop, parse_model_ids, redact, stream_completion,
    test_provider, test_url, CompletionRequest, ImagePart, OutgoingMessage, StreamOutcome, ToolCall,
};
pub use reply::classify_reply;
pub use secrets::{require_account, require_hosted, MemorySecretStore, SecretStore};
pub use sse::{parse_sse_block, SseBuffer, StreamPiece};
pub use studio::{
    chip_search_terms, download_destination, fit_for_12gb, hf_resolve_url, media_dir,
    ollama_model_count, ollama_models, parse_hf_repos, prefer_quant, scan_weight_dir, HfFile,
    HfRepo, WeightFile,
};
pub use tokens::{estimate_thread_tokens, estimate_tokens, format_context, title_from_message};
pub use tools::{
    anthropic_tools, brave_search_url, build_comfy_media_policy, builtin_tools, code_tools,
    comfy_tool_guidance, comfy_tools, desktop_tools,
    enabled_builtin, encode_mcp_message, engine_tools, extract_text_tool_calls, gemini_tools,
    html_to_text, is_destructive_command, mcp_initialize, mcp_initialized_notification,
    mcp_tool_name, mcp_tools_call, mcp_tools_list, needs_command_approval, openai_tools,
    orchestrator_mode_instructions, parse_mcp_tool_list, path_is_inside, paths_contain,
    plan_mode_instructions, plan_read_only_tools, public_http_url, skill_tools, tool_enabled,
    tool_guidance, McpBuffer, ParsedToolCall, RepeatDecision, RepeatGuard, TextTools, ToolSpec,
    ALREADY_READ, BRAVE_SEARCH_ACCOUNT, MAX_TOOL_ROUNDS, MAX_TOOL_STEPS, STEP_LIMIT_REACHED,
};
pub use types::*;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("{0}")]
    Message(String),
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<String> for CoreError {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}
