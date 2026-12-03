//! Saved agents and the rules for running helpers one at a time.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ToolSpec;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfile {
    pub id: String,
    pub name: String,
    pub model_id: String,
    pub provider: String,
    pub prompt: String,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnRequest {
    pub brief: String,
    pub agent: String,
    pub model: String,
    pub provider: String,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperRoute {
    /// Stay on the model that is already loaded.
    Reuse { note: String },
    /// A hosted or Ollama model can run without starting a second local GGUF.
    Switch { provider: String, model: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperJob {
    pub name: String,
    pub brief: String,
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperTrace {
    pub name: String,
    pub model: String,
    pub note: String,
    pub result: String,
}

pub const MAX_PARALLEL_CLOUD_HELPERS: usize = 4;

/// True when the routed helper targets a hosted cloud API (requiring an API key),
/// meaning up to 4 helpers can run concurrently without contending for local 12 GB VRAM.
pub fn helper_is_cloud_parallel(
    loaded_provider: &str,
    loaded_model: &str,
    requested_provider: &str,
    requested_model: &str,
) -> bool {
    let effective_provider = match route_helper(
        loaded_provider,
        loaded_model,
        requested_provider,
        requested_model,
    ) {
        HelperRoute::Reuse { .. } => loaded_provider.to_string(),
        HelperRoute::Switch { provider, .. } => provider,
    };
    crate::ProviderId::from_slug(&effective_provider)
        .map(|p| p.needs_key())
        .unwrap_or(false)
}

/// Partition helper jobs into execution batches:
/// - Local / Ollama helpers always run sequentially (batch of 1) to protect 12 GB VRAM.
/// - Cloud API helpers run in parallel batches of up to `MAX_PARALLEL_CLOUD_HELPERS` (4).
pub fn partition_helper_batches(
    loaded_provider: &str,
    loaded_model: &str,
    jobs: &[HelperJob],
) -> Vec<Vec<usize>> {
    let mut batches: Vec<Vec<usize>> = Vec::new();
    let mut cloud_batch: Vec<usize> = Vec::new();
    for (index, job) in jobs.iter().enumerate() {
        if helper_is_cloud_parallel(loaded_provider, loaded_model, &job.provider, &job.model) {
            cloud_batch.push(index);
            if cloud_batch.len() >= MAX_PARALLEL_CLOUD_HELPERS {
                batches.push(std::mem::take(&mut cloud_batch));
            }
        } else {
            if !cloud_batch.is_empty() {
                batches.push(std::mem::take(&mut cloud_batch));
            }
            batches.push(vec![index]);
        }
    }
    if !cloud_batch.is_empty() {
        batches.push(cloud_batch);
    }
    batches
}

pub fn spawn_spec() -> ToolSpec {
    ToolSpec {
        name: "spawn_subagent".into(),
        title: "Helper".into(),
        description: "Ask a helper to handle a short brief. Local 12 GB models run helpers one at a time; cloud-targeted helpers run up to 4 in parallel. Helpers share this reply's step cap and cannot spawn their own helpers.".into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "brief": {"type": "string", "description": "What the helper should do"},
                "agent": {"type": "string", "description": "Optional saved agent name or id"},
                "model": {"type": "string", "description": "Optional model id"},
                "provider": {"type": "string", "description": "Optional provider slug"},
                "tools": {"type": "array", "items": {"type": "string"}, "description": "Optional tool names the helper may use"}
            },
            "required": ["brief"],
            "additionalProperties": false
        }),
        risky: false,
    }
}

pub fn parse_spawn(arguments: &str) -> Result<SpawnRequest, String> {
    let value: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let brief = value
        .get("brief")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if brief.is_empty() {
        return Err("A helper needs a brief.".into());
    }
    let tools = value
        .get("tools")
        .and_then(|item| item.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(SpawnRequest {
        brief,
        agent: text_field(&value, "agent"),
        model: text_field(&value, "model"),
        provider: text_field(&value, "provider"),
        tools,
    })
}

fn text_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn spawn_allowed(depth: u32) -> Result<(), String> {
    if depth >= 1 {
        Err("Helpers cannot spawn other helpers.".into())
    } else {
        Ok(())
    }
}

pub fn route_helper(
    loaded_provider: &str,
    loaded_model: &str,
    requested_provider: &str,
    requested_model: &str,
) -> HelperRoute {
    route_helper_with_swap(
        loaded_provider,
        loaded_model,
        requested_provider,
        requested_model,
        false,
    )
}

pub fn route_helper_with_swap(
    loaded_provider: &str,
    loaded_model: &str,
    requested_provider: &str,
    requested_model: &str,
    allow_local_swap: bool,
) -> HelperRoute {
    let model = requested_model.trim();
    if model.is_empty() {
        return HelperRoute::Reuse {
            note: "Reused the loaded model.".into(),
        };
    }
    let provider = if requested_provider.trim().is_empty() {
        if model.to_ascii_lowercase().ends_with(".gguf") {
            "local"
        } else {
            loaded_provider
        }
    } else {
        requested_provider.trim()
    };
    let same = provider.eq_ignore_ascii_case(loaded_provider)
        && model.eq_ignore_ascii_case(loaded_model);
    if same || (provider.eq_ignore_ascii_case("local") && !allow_local_swap) {
        let note = if provider.eq_ignore_ascii_case("local")
            && !model.eq_ignore_ascii_case(loaded_model)
        {
            format!("Kept {loaded_model} loaded so a second local model is not started.")
        } else {
            "Reused the loaded model.".into()
        };
        return HelperRoute::Reuse { note };
    }
    HelperRoute::Switch {
        provider: provider.to_string(),
        model: model.to_string(),
    }
}

pub fn agents_index_block(
    agents: &[AgentProfile],
    display_names: &HashMap<String, String>,
) -> String {
    if agents.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = agents
        .iter()
        .take(12)
        .map(|agent| {
            let model_label = if agent.model_id.trim().is_empty() {
                "current model".to_string()
            } else {
                display_names
                    .get(&agent.model_id)
                    .cloned()
                    .unwrap_or_else(|| agent.model_id.clone())
            };
            let scope = if agent.tools.is_empty() {
                "all chat tools".to_string()
            } else {
                format!("tools: {}", agent.tools.join(", "))
            };
            let summary = agent
                .prompt
                .split(['.', '\n'])
                .next()
                .unwrap_or("")
                .trim();
            let short: String = summary.chars().take(120).collect();
            format!(
                "- \"{}\" (model: {}, {}): {}",
                agent.name, model_label, scope, short
            )
        })
        .collect();
    format!(
        "Saved Specialist Agents available via spawn_subagent(agent=\"<name>\", brief=\"...\"):\n{}",
        lines.join("\n")
    )
}

pub fn helper_tools(tools: &[ToolSpec], allow: &[String]) -> Vec<ToolSpec> {
    tools
        .iter()
        .filter(|tool| tool.name != "spawn_subagent")
        .filter(|tool| allow.is_empty() || allow.iter().any(|name| name == &tool.name))
        .cloned()
        .collect()
}

/// Run helper jobs one after another. `work` returns the helper text and how many
/// steps it used. A stop or a spent cap ends the run before the next helper.
pub fn run_sequential(
    loaded_provider: &str,
    loaded_model: &str,
    jobs: &[HelperJob],
    cap: u32,
    stopped: bool,
    mut work: impl FnMut(&HelperJob, &str) -> (String, u32),
) -> Vec<HelperTrace> {
    let mut used = 0u32;
    let mut traces = Vec::new();
    if stopped || cap == 0 {
        return traces;
    }
    for job in jobs {
        if used >= cap {
            break;
        }
        let (model, note) = match route_helper(loaded_provider, loaded_model, &job.provider, &job.model)
        {
            HelperRoute::Reuse { note } => (loaded_model.to_string(), note),
            HelperRoute::Switch { model, .. } => (model, String::new()),
        };
        let (result, cost) = work(job, &model);
        let room = cap - used;
        let cost = cost.max(1).min(room);
        used += cost;
        traces.push(HelperTrace {
            name: job.name.clone(),
            model,
            note,
            result,
        });
    }
    traces
}

pub fn merged_answer(traces: &[HelperTrace]) -> String {
    traces
        .iter()
        .map(|trace| format!("{}: {}", trace.name, trace.result))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_cannot_spawn_and_two_helpers_run_in_order() {
        assert!(spawn_allowed(0).is_ok());
        assert_eq!(
            spawn_allowed(1).unwrap_err(),
            "Helpers cannot spawn other helpers."
        );
        let jobs = vec![
            HelperJob {
                name: "UE5 C++ tutor".into(),
                brief: "Explain Tick".into(),
                provider: "local".into(),
                model: "loaded.gguf".into(),
            },
            HelperJob {
                name: "Blender helper".into(),
                brief: "Export an FBX".into(),
                provider: "openai".into(),
                model: "gpt-4o-mini".into(),
            },
        ];
        let traces = run_sequential("local", "loaded.gguf", &jobs, 25, false, |job, model| {
            (format!("{model} did {}", job.brief), 1)
        });
        assert_eq!(traces.len(), 2);
        assert_eq!(traces[0].model, "loaded.gguf");
        assert!(traces[0].note.contains("Reused"));
        assert_eq!(traces[1].model, "gpt-4o-mini");
        assert!(merged_answer(&traces).contains("Explain Tick"));
        assert!(merged_answer(&traces).contains("Export an FBX"));
    }

    #[test]
    fn a_second_local_model_stays_unloaded_and_the_cap_stops_the_run() {
        let route = route_helper("local", "loaded.gguf", "local", "other.gguf");
        match route {
            HelperRoute::Reuse { note } => assert!(note.contains("second local model")),
            HelperRoute::Switch { .. } => panic!("a second local model was selected"),
        }
        let jobs = vec![
            HelperJob {
                name: "One".into(),
                brief: "a".into(),
                provider: String::new(),
                model: String::new(),
            },
            HelperJob {
                name: "Two".into(),
                brief: "b".into(),
                provider: String::new(),
                model: String::new(),
            },
        ];
        let traces = run_sequential("local", "loaded.gguf", &jobs, 1, false, |_, _| ("ok".into(), 1));
        assert_eq!(traces.len(), 1);
        assert!(run_sequential("local", "loaded.gguf", &jobs, 25, true, |_, _| ("ok".into(), 1)).is_empty());
    }

    #[test]
    fn spawn_parses_a_brief_and_drops_itself_from_helper_tools() {
        let parsed = parse_spawn(r#"{"brief":"List the files","tools":["files","calculator"]}"#).unwrap();
        assert_eq!(parsed.brief, "List the files");
        assert!(parse_spawn("{}").is_err());
        let tools = helper_tools(
            &[spawn_spec(), crate::plugins::calculator_spec()],
            &["calculator".into()],
        );
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "calculator");
    }

    #[test]
    fn cloud_helpers_batch_up_to_four_while_local_helpers_stay_sequential() {
        let jobs: Vec<HelperJob> = (0..6)
            .map(|i| HelperJob {
                name: format!("Cloud {i}"),
                brief: "check".into(),
                provider: "openai".into(),
                model: "gpt-4.1-mini".into(),
            })
            .collect();
        let batches = partition_helper_batches("local", "qwen.gguf", &jobs);
        assert_eq!(batches, vec![vec![0, 1, 2, 3], vec![4, 5]]);

        let mixed = vec![
            HelperJob {
                name: "Local 1".into(),
                brief: "a".into(),
                provider: "local".into(),
                model: "qwen.gguf".into(),
            },
            HelperJob {
                name: "Cloud 1".into(),
                brief: "b".into(),
                provider: "gemini".into(),
                model: "gemini-2.5-flash".into(),
            },
            HelperJob {
                name: "Cloud 2".into(),
                brief: "c".into(),
                provider: "anthropic".into(),
                model: "claude-haiku-4-5".into(),
            },
            HelperJob {
                name: "Ollama 1".into(),
                brief: "d".into(),
                provider: "ollama".into(),
                model: "gemma4:12b".into(),
            },
        ];
        let mixed_batches = partition_helper_batches("local", "qwen.gguf", &mixed);
        assert_eq!(mixed_batches, vec![vec![0], vec![1, 2], vec![3]]);
    }

    #[test]
    fn route_helper_with_swap_switches_local_specialist_when_enabled() {
        assert_eq!(
            route_helper_with_swap("local", "gemma.gguf", "local", "qwen-coder.gguf", false),
            HelperRoute::Reuse {
                note: "Kept gemma.gguf loaded so a second local model is not started.".into()
            }
        );
        assert_eq!(
            route_helper_with_swap("local", "gemma.gguf", "local", "qwen-coder.gguf", true),
            HelperRoute::Switch {
                provider: "local".into(),
                model: "qwen-coder.gguf".into(),
            }
        );

        let agents = vec![AgentProfile {
            id: "a1".into(),
            name: "Quality Control & Auditor".into(),
            model_id: "Agents-A1-4B-Q4_K_M.gguf".into(),
            provider: "local".into(),
            prompt: "Read-only code and UE5 log auditor. Never modify files.".into(),
            tools: vec!["code_read".into()],
        }];
        let mut names = HashMap::new();
        names.insert("Agents-A1-4B-Q4_K_M.gguf".into(), "Agents 4b A1".into());
        let roster = agents_index_block(&agents, &names);
        assert!(roster.contains("Quality Control & Auditor"));
        assert!(roster.contains("Agents 4b A1"));
        assert!(roster.contains("code_read"));
    }
}
