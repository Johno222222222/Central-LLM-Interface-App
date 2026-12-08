//! Recurring and daily scheduled tasks with strict unattended-safety tool filtering.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ToolSpec;

fn default_true() -> bool {
    true
}

fn default_interval() -> u32 {
    60
}

fn default_kind() -> String {
    "interval".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTask {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// "interval" (every N minutes) or "daily" (HH:MM local time)
    #[serde(default = "default_kind")]
    pub schedule_kind: String,
    /// Minutes between runs when schedule_kind == "interval" (minimum 5)
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    /// "HH:MM" 24-hour local time when schedule_kind == "daily"
    #[serde(default)]
    pub daily_time: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model_id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub last_run_at: String,
    #[serde(default)]
    pub last_status: String,
    #[serde(default)]
    pub last_output: String,
    #[serde(default)]
    pub last_chat_id: String,
    #[serde(default)]
    pub created_at: String,
    /// When true, this scheduled task runs with full Orchestrator tools (file writes, ComfyUI, subagents, non-destructive shell) instead of read-only.
    #[serde(default)]
    pub orchestrator_mode: bool,
}

/// Normalize "H:MM" or "HH:MM" into strict "HH:MM" 24-hour form, or return Err.
pub fn normalize_daily_time(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let Some((h, m)) = trimmed.split_once(':') else {
        return Err("Use 24-hour HH:MM time (for example 09:00 or 18:30).".into());
    };
    let hour: u32 = h
        .trim()
        .parse()
        .map_err(|_| "Use 24-hour HH:MM time (for example 09:00).".to_string())?;
    let minute: u32 = m
        .trim()
        .parse()
        .map_err(|_| "Use 24-hour HH:MM time (for example 09:00).".to_string())?;
    if hour > 23 || minute > 59 {
        return Err("Time must be between 00:00 and 23:59.".into());
    }
    Ok(format!("{hour:02}:{minute:02}"))
}

/// True when `task` is enabled and due to execute now.
///
/// - `now_utc`: current UTC instant.
/// - `local_hhmm`: current local wall-clock time as `"HH:MM"`.
/// - `local_date`: current local date as `"YYYY-MM-DD"`.
/// - `last_run_local_date`: local `"YYYY-MM-DD"` date of `task.last_run_at`, if previously run.
pub fn is_schedule_due(
    task: &ScheduledTask,
    now_utc: DateTime<Utc>,
    local_hhmm: &str,
    local_date: &str,
    last_run_local_date: Option<&str>,
) -> bool {
    if !task.enabled || task.prompt.trim().is_empty() || task.model_id.trim().is_empty() {
        return false;
    }
    if task.schedule_kind.eq_ignore_ascii_case("daily") {
        let Ok(target) = normalize_daily_time(&task.daily_time) else {
            return false;
        };
        if local_hhmm < target.as_str() {
            return false;
        }
        return last_run_local_date != Some(local_date);
    }
    // Interval mode
    let minutes = task.interval_minutes.max(5) as i64;
    if task.last_run_at.trim().is_empty() {
        return true;
    }
    let Ok(last) = DateTime::parse_from_rfc3339(&task.last_run_at) else {
        return true;
    };
    now_utc.signed_duration_since(last.with_timezone(&Utc)).num_minutes() >= minutes
}

/// Strip every mutating, approval-gated, or unattended-unsafe tool before a background schedule runs.
pub fn schedule_safe_tools(tools: Vec<ToolSpec>) -> Vec<ToolSpec> {
    tools
        .into_iter()
        .filter(|tool| {
            !tool.risky
                && !crate::plugins::needs_each_call(&tool.name)
            && !matches!(
                tool.name.as_str(),
                "code_edit"
                    | "code_patch"
                    | "file_write"
                    | "file_download"
                    | "shell"
                    | "update_settings"
                    | "open_tab"
                    | "run_comfy_workflow"
                    | "screenshot"
                    | "desktop_screenshot"
                    | "desktop_click"
                    | "desktop_type"
                    | "desktop_key"
                    | "desktop_scroll"
                    | "desktop_windows"
                    | "desktop_open"
                    | "desktop_wait"
                    | "spawn_subagent"
            )
        })
        .collect()
}

pub fn schedule_cadence_label(task: &ScheduledTask) -> String {
    if task.schedule_kind.eq_ignore_ascii_case("daily") {
        let time = normalize_daily_time(&task.daily_time).unwrap_or_else(|_| "09:00".into());
        format!("Daily at {time}")
    } else {
        let mins = task.interval_minutes.max(5);
        if mins % 60 == 0 && mins >= 60 {
            let hours = mins / 60;
            if hours == 1 {
                "Every hour".into()
            } else {
                format!("Every {hours} hours")
            }
        } else {
            format!("Every {mins} min")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample_task(kind: &str) -> ScheduledTask {
        ScheduledTask {
            id: "s1".into(),
            name: "Morning digest".into(),
            prompt: "Summarize project status".into(),
            schedule_kind: kind.into(),
            interval_minutes: 30,
            daily_time: "09:00".into(),
            provider: "local".into(),
            model_id: "qwen.gguf".into(),
            project_id: String::new(),
            agent_id: String::new(),
            enabled: true,
            last_run_at: String::new(),
            last_status: String::new(),
            last_output: String::new(),
            last_chat_id: String::new(),
            created_at: "2026-12-02T00:00:00Z".into(),
            orchestrator_mode: false,
        }
    }

    #[test]
    fn interval_schedule_fires_when_elapsed_and_respects_enabled() {
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap();
        let mut task = sample_task("interval");
        assert!(is_schedule_due(&task, now, "07:00", "2026-12-02", None));

        task.last_run_at = "2026-12-02T11:45:00Z".into();
        assert!(!is_schedule_due(&task, now, "07:00", "2026-12-02", Some("2026-12-02")));

        task.last_run_at = "2026-12-02T11:25:00Z".into();
        assert!(is_schedule_due(&task, now, "07:00", "2026-12-02", Some("2026-12-02")));

        task.enabled = false;
        assert!(!is_schedule_due(&task, now, "07:00", "2026-12-02", Some("2026-12-02")));
    }

    #[test]
    fn daily_schedule_fires_once_per_day_at_or_after_target_time() {
        let now = Utc.with_ymd_and_hms(2026, 12, 2, 14, 0, 0).unwrap();
        let task = sample_task("daily");
        assert!(!is_schedule_due(&task, now, "08:59", "2026-12-02", None));
        assert!(is_schedule_due(&task, now, "09:00", "2026-12-02", None));
        assert!(!is_schedule_due(&task, now, "09:05", "2026-12-02", Some("2026-12-02")));
        assert!(is_schedule_due(&task, now, "09:05", "2026-12-03", Some("2026-12-02")));
    }

    #[test]
    fn schedule_safe_tools_blocks_all_destructive_or_approval_tools() {
        let mut tools = crate::builtin_tools();
        tools.extend(crate::code_tools());
        tools.extend(crate::comfy_tools());
        tools.push(crate::spawn_spec());
        let safe = schedule_safe_tools(tools);
        let names: Vec<_> = safe.iter().map(|t| t.name.as_str()).collect();
        assert!(!names.contains(&"shell"));
        assert!(!names.contains(&"code_edit"));
        assert!(!names.contains(&"update_settings"));
        assert!(!names.contains(&"run_comfy_workflow"));
        assert!(!names.contains(&"spawn_subagent"));
        assert!(names.contains(&"code_read"));
        assert!(names.contains(&"list_comfy_workflows"));
    }
}
