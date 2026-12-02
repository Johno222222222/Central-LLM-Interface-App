//! Long-term facts and full-text search across chats.

use serde::{Deserialize, Serialize};

use crate::ToolSpec;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFact {
    pub id: String,
    pub agent_id: String,
    pub text: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Persona {
    pub id: String,
    pub name: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RememberChoice {
    Store,
    Ask,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSearchHit {
    pub chat_id: String,
    pub title: String,
    pub snippet: String,
}

pub fn remember_spec() -> ToolSpec {
    ToolSpec {
        name: "remember".into(),
        title: "Remember".into(),
        description: "Save one lasting fact about the user. The user confirms it unless automatic memory is on.".into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "fact": {"type": "string", "description": "One short fact"}
            },
            "required": ["fact"],
            "additionalProperties": false
        }),
        risky: false,
    }
}

pub fn forget_spec() -> ToolSpec {
    ToolSpec {
        name: "forget".into(),
        title: "Forget".into(),
        description: "Remove saved facts that match this text.".into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "fact": {"type": "string", "description": "Text of the fact to remove"}
            },
            "required": ["fact"],
            "additionalProperties": false
        }),
        risky: false,
    }
}

pub fn fact_text(arguments: &str) -> Result<String, String> {
    let value: serde_json::Value = serde_json::from_str(arguments).unwrap_or(serde_json::Value::Null);
    let fact = value
        .get("fact")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim();
    if fact.is_empty() {
        Err("Say what to remember.".into())
    } else {
        Ok(fact.to_string())
    }
}

pub fn remember_choice(auto: bool) -> RememberChoice {
    if auto {
        RememberChoice::Store
    } else {
        RememberChoice::Ask
    }
}

pub fn forget_matching(facts: &mut Vec<MemoryFact>, query: &str) -> usize {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return 0;
    }
    let before = facts.len();
    facts.retain(|fact| !fact.text.to_ascii_lowercase().contains(&needle));
    before - facts.len()
}

/// A short block for the system prompt. At most 20 facts and about 800 characters.
pub fn memory_block(facts: &[MemoryFact]) -> String {
    if facts.is_empty() {
        return String::new();
    }
    let mut lines = vec!["Known facts:".to_string()];
    let mut used = lines[0].len();
    for fact in facts.iter().take(20) {
        let line = format!("- {}", fact.text.trim());
        if used + line.len() + 1 > 800 {
            break;
        }
        used += line.len() + 1;
        lines.push(line);
    }
    lines.join("\n")
}

pub fn search_chats(rows: &[(String, String, String)], query: &str) -> Vec<ChatSearchHit> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (chat_id, title, body) in rows {
        let hay = format!("{title}\n{body}").to_ascii_lowercase();
        let Some(index) = hay.find(&needle) else {
            continue;
        };
        hits.push(ChatSearchHit {
            chat_id: chat_id.clone(),
            title: title.clone(),
            snippet: snippet(&format!("{title}\n{body}"), index, needle.len()),
        });
        if hits.len() == 20 {
            break;
        }
    }
    hits
}

fn snippet(text: &str, index: usize, len: usize) -> String {
    let start = index.saturating_sub(24);
    let end = (index + len + 36).min(text.len());
    let mut slice = text[start..end].replace(['\n', '\r'], " ");
    if start > 0 {
        slice.insert_str(0, "…");
    }
    if end < text.len() {
        slice.push('…');
    }
    slice
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(text: &str) -> MemoryFact {
        MemoryFact {
            id: text.into(),
            agent_id: String::new(),
            text: text.into(),
            created_at: String::new(),
        }
    }

    #[test]
    fn new_facts_ask_unless_auto_and_forget_removes_a_match() {
        assert_eq!(remember_choice(false), RememberChoice::Ask);
        assert_eq!(remember_choice(true), RememberChoice::Store);
        let mut facts = vec![fact("Uses Unreal 5.4"), fact("Prefers dark theme")];
        assert_eq!(forget_matching(&mut facts, "unreal"), 1);
        assert_eq!(facts.len(), 1);
        assert!(memory_block(&facts).contains("dark theme"));
    }

    #[test]
    fn the_prompt_stays_short_and_search_finds_a_chat() {
        let facts: Vec<_> = (0..30).map(|index| fact(&format!("fact {index}"))).collect();
        let block = memory_block(&facts);
        assert!(block.chars().count() <= 800);
        assert!(block.lines().count() <= 21);
        let hits = search_chats(
            &[
                ("c1".into(), "Shopping".into(), "eggs, butter, salmon".into()),
                ("c2".into(), "Other".into(), "nothing here".into()),
            ],
            "Salmon",
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].chat_id, "c1");
        assert!(hits[0].snippet.to_ascii_lowercase().contains("salmon"));
    }
}
