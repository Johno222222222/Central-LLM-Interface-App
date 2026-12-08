//! Chat add-ons beyond the built-in tool row: calculator, weather, and MCP servers.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::tools::{Approval, ToolSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonFlags {
    pub calculator: bool,
    pub weather: bool,
    pub knowledge: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginRow {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub approval: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredMcpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub url: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    pub transport: String,
    pub source: String,
    pub already_imported: bool,
}

fn extract_string_map(value: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    let Some(obj) = value.and_then(|v| v.as_object()) else {
        return BTreeMap::new();
    };
    let mut map = BTreeMap::new();
    for (k, v) in obj {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        if let Some(s) = v.as_str() {
            map.insert(key.to_string(), s.to_string());
        }
    }
    map
}

/// Parse standard MCP config JSON (`{ "mcpServers": { ... } }`) used by Gemini/Antigravity,
/// Claude Desktop, Cursor, and similar local harnesses.
pub fn parse_mcp_config_json(raw: &str, source: &str) -> Vec<DiscoveredMcpServer> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(servers) = value
        .get("mcpServers")
        .or_else(|| value.get("servers"))
        .and_then(|item| item.as_object())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, spec) in servers {
        let command = spec
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let args = spec
            .get("args")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let url = spec
            .get("serverUrl")
            .or_else(|| spec.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if command.is_empty() && url.is_empty() {
            continue;
        }
        let headers = extract_string_map(spec.get("headers"));
        let env = extract_string_map(spec.get("env"));
        let transport = if !url.is_empty() { "http" } else { "stdio" };
        out.push(DiscoveredMcpServer {
            name: name.clone(),
            command,
            args,
            url,
            headers,
            env,
            transport: transport.into(),
            source: source.to_string(),
            already_imported: false,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn mcp_approval_label(rule: &str) -> &'static str {
    match rule {
        "always" => "Each call",
        "never" => "No approval",
        _ => "Each call when a tool writes, deletes, or runs a command",
    }
}

pub fn mcp_needs_approval(server: Option<&crate::McpServerConfig>, tool_name: &str) -> bool {
    match server.map(|s| s.approval.as_str()).unwrap_or("writes") {
        "always" => true,
        "never" => false,
        _ => needs_each_call(tool_name),
    }
}

pub fn plugin_rows(calculator: bool, weather: bool, mcp: &[crate::McpServerConfig]) -> Vec<PluginRow> {
    let mut rows = vec![
        PluginRow {
            id: "calculator".into(),
            name: "Calculator".into(),
            kind: "calculator".into(),
            enabled: calculator,
            approval: "No approval".into(),
            detail: "Math with + - * / and parentheses. Nothing is sent off this computer.".into(),
        },
        PluginRow {
            id: "weather".into(),
            name: "Weather".into(),
            kind: "weather".into(),
            enabled: weather,
            approval: "No approval".into(),
            detail: "Looks up the current weather for a place name.".into(),
        },
        PluginRow {
            id: "shell".into(),
            name: "Shell".into(),
            kind: "shell".into(),
            enabled: true,
            approval: "Each call".into(),
            detail: "Runs a command only after you allow that exact command.".into(),
        },
        PluginRow {
            id: "files".into(),
            name: "Files".into(),
            kind: "files".into(),
            enabled: true,
            approval: "Reads need no approval. A write still asks.".into(),
            detail: "Reads folders you approved. A plugin that writes a file asks first.".into(),
        },
        PluginRow {
            id: "desktop".into(),
            name: "Desktop".into(),
            kind: "desktop".into(),
            enabled: true,
            approval: "Each call".into(),
            detail: "Click, type, and keys use the desktop approval card.".into(),
        },
    ];
    for server in mcp {
        let mut detail = if !server.url.trim().is_empty() {
            server.url.trim().to_string()
        } else {
            format!("{} {}", server.command, server.args.join(" "))
                .trim()
                .to_string()
        };
        if !server.headers.is_empty() {
            let count = server.headers.len();
            detail.push_str(&format!(
                " · {count} header{}",
                if count == 1 { "" } else { "s" }
            ));
        }
        if !server.env.is_empty() {
            detail.push_str(&format!(" · {} env", server.env.len()));
        }
        rows.push(PluginRow {
            id: server.id.clone(),
            name: server.name.clone(),
            kind: "mcp".into(),
            enabled: server.enabled,
            approval: mcp_approval_label(&server.approval).into(),
            detail,
        });
    }
    rows
}

pub fn chat_addons(flags: AddonFlags) -> Vec<ToolSpec> {
    let mut tools = Vec::new();
    if flags.calculator {
        tools.push(calculator_spec());
    }
    if flags.weather {
        tools.push(weather_spec());
    }
    tools.push(crate::agents::spawn_spec());
    tools.push(crate::memory::remember_spec());
    tools.push(crate::memory::forget_spec());
    if flags.knowledge {
        tools.push(crate::knowledge::search_spec());
    }
    tools
}

pub fn calculator_spec() -> ToolSpec {
    ToolSpec {
        name: "calculator".into(),
        title: "Calculator".into(),
        description: "Evaluate one math expression. Use numbers, + - * /, and parentheses.".into(),
        parameters: object(
            serde_json::json!({
                "expression": {"type": "string", "description": "Example: (3 + 4) * 2"}
            }),
            &["expression"],
        ),
        risky: false,
    }
}

pub fn weather_spec() -> ToolSpec {
    ToolSpec {
        name: "weather".into(),
        title: "Weather".into(),
        description: "Current weather for a city or place name.".into(),
        parameters: object(
            serde_json::json!({
                "place": {"type": "string", "description": "City or place, such as Austin"}
            }),
            &["place"],
        ),
        risky: false,
    }
}

fn object(properties: serde_json::Value, required: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

/// Shell, mutating desktop actions, settings changes, and any tool that writes or runs a command
/// wait for the approval card outside Orchestrator Mode. Pure read/inspect tools do not.
pub fn needs_each_call(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if matches!(
        n.as_str(),
        "desktop_screenshot" | "desktop_windows" | "desktop_wait"
    ) {
        return false;
    }
    matches!(
        n.as_str(),
        "shell"
            | "update_settings"
            | "file_write"
            | "file_download"
            | "desktop_click"
            | "desktop_type"
            | "desktop_key"
            | "desktop_scroll"
            | "desktop_open"
    ) || n.contains("write")
        || n.contains("delete")
        || n.contains("shell")
        || n.contains("exec")
        || n.contains("desktop")
}

pub fn approval_label(name: &str) -> &'static str {
    if needs_each_call(name) {
        "Each call"
    } else {
        "No approval"
    }
}

pub fn eval_math(input: &str) -> Result<String, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        index: 0,
    };
    let value = parser.expr()?;
    parser.skip();
    if parser.index != parser.bytes.len() {
        return Err("Could not read that expression.".into());
    }
    if !value.is_finite() {
        return Err("That expression did not produce a number.".into());
    }
    Ok(format_number(value))
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        let text = format!("{value:.6}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl<'a> Parser<'a> {
    fn skip(&mut self) {
        while self.index < self.bytes.len() && self.bytes[self.index].is_ascii_whitespace() {
            self.index += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        self.skip();
        if self.index < self.bytes.len() && self.bytes[self.index] == byte {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<f64, String> {
        let mut value = self.term()?;
        loop {
            if self.eat(b'+') {
                value += self.term()?;
            } else if self.eat(b'-') {
                value -= self.term()?;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut value = self.unary()?;
        loop {
            if self.eat(b'*') {
                value *= self.unary()?;
            } else if self.eat(b'/') {
                let divisor = self.unary()?;
                if divisor == 0.0 {
                    return Err("Division by zero.".into());
                }
                value /= divisor;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<f64, String> {
        if self.eat(b'-') {
            return Ok(-self.unary()?);
        }
        if self.eat(b'+') {
            return self.unary();
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<f64, String> {
        if self.eat(b'(') {
            let value = self.expr()?;
            if !self.eat(b')') {
                return Err("Missing a closing parenthesis.".into());
            }
            return Ok(value);
        }
        self.number()
    }

    fn number(&mut self) -> Result<f64, String> {
        self.skip();
        let start = self.index;
        while self.index < self.bytes.len()
            && (self.bytes[self.index].is_ascii_digit() || self.bytes[self.index] == b'.')
        {
            self.index += 1;
        }
        if start == self.index {
            return Err("Could not read that expression.".into());
        }
        let text = std::str::from_utf8(&self.bytes[start..self.index]).unwrap_or("");
        text.parse::<f64>()
            .map_err(|_| "Could not read that expression.".into())
    }
}

pub fn weather_query(place: &str) -> Result<String, String> {
    let place = place.trim();
    if place.is_empty() {
        return Err("Say which place to look up.".into());
    }
    Ok(place.to_string())
}

pub fn format_weather(place: &str, celsius: f64, code: i64) -> String {
    format!(
        "{place}: {temp}°C, {sky}.",
        temp = format_number(celsius),
        sky = weather_sky(code)
    )
}

fn weather_sky(code: i64) -> &'static str {
    match code {
        0 => "clear",
        1 | 2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51 | 53 | 55 | 61 | 63 | 65 | 80 | 81 | 82 => "rain",
        71 | 73 | 75 | 77 | 85 | 86 => "snow",
        95 | 96 | 99 => "thunderstorms",
        _ => "unknown conditions",
    }
}

/// Keep an agent's chosen tools, and always leave spawn plus memory available.
/// Supports group aliases ("comfy", "code", "mcp", "app") and preserves ComfyUI/Code tools
/// for legacy pre-v0.9.1 agent profiles that only listed the original 6 checkboxes.
pub fn restrict_tools(tools: Vec<ToolSpec>, allow: &[String]) -> Vec<ToolSpec> {
    if allow.is_empty() {
        return tools;
    }
    let has_modern_group = allow.iter().any(|name| {
        matches!(
            name.as_str(),
            "comfy"
                | "code"
                | "mcp"
                | "list_comfy_workflows"
                | "run_comfy_workflow"
                | "code_list"
                | "code_read"
                | "code_search"
                | "code_edit"
        ) || name.starts_with("mcp_")
    });
    let legacy_only = !has_modern_group
        && allow.iter().all(|name| {
            matches!(
                name.as_str(),
                "web_search" | "files" | "shell" | "calculator" | "weather" | "search_knowledge"
            )
        });
    tools
        .into_iter()
        .filter(|tool| {
            if matches!(tool.name.as_str(), "spawn_subagent" | "remember" | "forget") {
                return true;
            }
            if allow.iter().any(|name| name == &tool.name) {
                return true;
            }
            if matches!(tool.name.as_str(), "list_comfy_workflows" | "run_comfy_workflow")
                && (legacy_only || allow.iter().any(|name| name == "comfy"))
            {
                return true;
            }
            if matches!(
                tool.name.as_str(),
                "code_list" | "code_read" | "code_search" | "code_edit"
            ) && (legacy_only || allow.iter().any(|name| name == "code"))
            {
                return true;
            }
            if tool.name.starts_with("mcp_") && allow.iter().any(|name| name == "mcp") {
                return true;
            }
            if matches!(
                tool.name.as_str(),
                "get_app_state"
                    | "list_settings"
                    | "list_models"
                    | "list_threads"
                    | "get_server_status"
                    | "update_settings"
                    | "open_tab"
            ) && (legacy_only || allow.iter().any(|name| name == "app"))
            {
                return true;
            }
            false
        })
        .collect()
}

pub fn approval_of(name: &str) -> Approval {
    if needs_each_call(name) {
        Approval::EachCall
    } else {
        Approval::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_reads_parentheses_and_refuses_a_blank() {
        assert_eq!(eval_math("(3 + 4) * 2").unwrap(), "14");
        assert_eq!(eval_math("10 / 4").unwrap(), "2.5");
        assert!(eval_math("2 +").is_err());
        assert!(eval_math("1 / 0").is_err());
    }

    #[test]
    fn acting_plugins_ask_and_reads_do_not() {
        assert!(needs_each_call("shell"));
        assert!(needs_each_call("desktop_type"));
        assert!(needs_each_call("mcp_files_write_file"));
        assert!(needs_each_call("mcp_shell_run"));
        assert!(!needs_each_call("files"));
        assert!(!needs_each_call("calculator"));
        assert!(!needs_each_call("weather"));
        assert!(!needs_each_call("mcp_search"));
        assert_eq!(approval_of("calculator"), Approval::None);
        assert_eq!(approval_of("desktop_click"), Approval::EachCall);
    }

    #[test]
    fn plugin_rows_list_mcp_with_its_approval_rule() {
        let rows = plugin_rows(
            true,
            false,
            &[crate::McpServerConfig {
                id: "srv".into(),
                name: "filesystem".into(),
                command: "npx".into(),
                args: vec!["server".into()],
                url: String::new(),
                headers: BTreeMap::new(),
                env: BTreeMap::new(),
                approval: "writes".into(),
                enabled: true,
            }],
        );
        assert!(rows.iter().any(|row| row.id == "calculator" && row.enabled));
        assert!(rows.iter().any(|row| row.id == "weather" && !row.enabled));
        let mcp = rows.iter().find(|row| row.id == "srv").unwrap();
        assert!(mcp.approval.contains("writes"));
        assert!(mcp.detail.contains("npx"));
    }

    #[test]
    fn parses_gemini_mcp_config_with_stdio_url_and_server_url() {
        let raw = r#"{
          "mcpServers": {
            "blender-mcp": { "command": "uvx.exe", "args": ["blender-mcp"] },
            "parallel-search": { "url": "https://search.parallel.ai/mcp" },
            "unreal-mcp": { "serverUrl": "http://127.0.0.1:8000/mcp" }
          }
        }"#;
        let found = parse_mcp_config_json(raw, "mcp_config.json");
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].name, "blender-mcp");
        assert_eq!(found[0].transport, "stdio");
        assert_eq!(found[0].command, "uvx.exe");
        assert_eq!(found[1].name, "parallel-search");
        assert_eq!(found[1].transport, "http");
        assert_eq!(found[1].url, "https://search.parallel.ai/mcp");
        assert_eq!(found[2].name, "unreal-mcp");
        assert_eq!(found[2].transport, "http");
        assert_eq!(found[2].url, "http://127.0.0.1:8000/mcp");
    }

    #[test]
    fn parses_mcp_headers_and_env_without_leaking_values_in_plugin_rows() {
        let raw = r#"{
          "mcpServers": {
            "parallel-search": {
              "url": "https://search.parallel.ai/mcp",
              "headers": { "Authorization": "Bearer super-secret-token" }
            },
            "blender-mcp": {
              "command": "uvx.exe",
              "args": ["blender-mcp"],
              "env": { "BLENDER_PORT": "9876", "SECRET_KEY": "do-not-leak" }
            }
          }
        }"#;
        let found = parse_mcp_config_json(raw, "mcp_config.json");
        let blender = found.iter().find(|s| s.name == "blender-mcp").unwrap();
        assert_eq!(blender.env.get("BLENDER_PORT").map(String::as_str), Some("9876"));
        let parallel = found.iter().find(|s| s.name == "parallel-search").unwrap();
        assert_eq!(
            parallel.headers.get("Authorization").map(String::as_str),
            Some("Bearer super-secret-token")
        );
        let rows = plugin_rows(
            true,
            false,
            &[
                crate::McpServerConfig {
                    id: "1".into(),
                    name: parallel.name.clone(),
                    command: String::new(),
                    args: Vec::new(),
                    url: parallel.url.clone(),
                    headers: parallel.headers.clone(),
                    env: BTreeMap::new(),
                    approval: "writes".into(),
                    enabled: true,
                },
                crate::McpServerConfig {
                    id: "2".into(),
                    name: blender.name.clone(),
                    command: blender.command.clone(),
                    args: blender.args.clone(),
                    url: String::new(),
                    headers: BTreeMap::new(),
                    env: blender.env.clone(),
                    approval: "writes".into(),
                    enabled: true,
                },
            ],
        );
        let p_row = rows.iter().find(|r| r.id == "1").unwrap();
        assert!(p_row.detail.contains("1 header"));
        assert!(!p_row.detail.contains("super-secret-token"));
        let b_row = rows.iter().find(|r| r.id == "2").unwrap();
        assert!(b_row.detail.contains("2 env"));
        assert!(!b_row.detail.contains("do-not-leak"));
    }

    #[test]
    fn mcp_approval_modes_respect_server_override() {
        let always = crate::McpServerConfig {
            id: "1".into(),
            name: "unreal".into(),
            command: String::new(),
            args: Vec::new(),
            url: "http://127.0.0.1:8000/mcp".into(),
            headers: BTreeMap::new(),
            env: BTreeMap::new(),
            approval: "always".into(),
            enabled: true,
        };
        let never = crate::McpServerConfig {
            approval: "never".into(),
            ..always.clone()
        };
        assert!(mcp_needs_approval(Some(&always), "mcp_unreal_get_actors"));
        assert!(!mcp_needs_approval(Some(&never), "mcp_unreal_delete_actor"));
    }

    #[test]
    fn restrict_tools_supports_group_aliases_and_legacy_profiles() {
        let mut all = crate::tools::comfy_tools();
        all.extend(crate::tools::code_tools());
        all.push(calculator_spec());

        // Group aliases allow ComfyUI and Code tools cleanly.
        let grouped = restrict_tools(all.clone(), &["comfy".into(), "code".into()]);
        assert!(grouped.iter().any(|t| t.name == "list_comfy_workflows"));
        assert!(grouped.iter().any(|t| t.name == "run_comfy_workflow"));
        assert!(grouped.iter().any(|t| t.name == "code_read"));
        assert!(!grouped.iter().any(|t| t.name == "calculator"));

        // Legacy 6-tool profiles do not silently strip ComfyUI or Code tools.
        let legacy = restrict_tools(all, &["files".into(), "shell".into(), "calculator".into()]);
        assert!(legacy.iter().any(|t| t.name == "list_comfy_workflows"));
        assert!(legacy.iter().any(|t| t.name == "run_comfy_workflow"));
        assert!(legacy.iter().any(|t| t.name == "code_read"));
        assert!(legacy.iter().any(|t| t.name == "calculator"));
    }
}
