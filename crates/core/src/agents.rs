//! Saved agents and the rules for running helpers one at a time.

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

pub fn spawn_spec() -> ToolSpec {
    ToolSpec {
        name: "spawn_subagent".into(),
        title: "Helper".into(),
        description: "Ask one helper to handle a short brief. Helpers run one at a time, share this reply's step cap, and cannot spawn their own helpers. Use the loaded local model unless you name a hosted model.".into(),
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
    if same || provider.eq_ignore_ascii_case("local") {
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
}
