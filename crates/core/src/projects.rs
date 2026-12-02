//! Project hubs grouping chats, a default Code workspace, a Knowledge Base collection,
//! custom project instructions, and a ComfyUI output subfolder.

use serde::{Deserialize, Serialize};

use crate::ChatSettings;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub kb_collection_id: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub comfy_subfolder: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

/// Sanitize a project's ComfyUI subfolder so it stays a safe single/nested relative segment.
pub fn sanitize_subfolder(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .split('/')
        .filter_map(|segment| {
            let cleaned: String = segment
                .trim()
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ' '))
                .collect();
            let cleaned = cleaned.trim().to_string();
            if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
                None
            } else {
                Some(cleaned)
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Format project instructions into a system note for Chat & Code Mode.
pub fn project_prompt_block(project: &Project) -> String {
    let instructions = project.instructions.trim();
    let description = project.description.trim();
    if instructions.is_empty() && description.is_empty() {
        return String::new();
    }
    let mut out = format!("Project: {}", project.name.trim());
    if !description.is_empty() {
        out.push_str(&format!("\nOverview: {description}"));
    }
    if !instructions.is_empty() {
        out.push_str(&format!("\nInstructions:\n{instructions}"));
    }
    if !project.workspace.trim().is_empty() {
        out.push_str(&format!("\nDefault workspace: {}", project.workspace.trim()));
    }
    if !project.comfy_subfolder.trim().is_empty() {
        out.push_str(&format!(
            "\nComfyUI output subfolder: {}",
            sanitize_subfolder(&project.comfy_subfolder)
        ));
    }
    out
}

/// Apply a project's default workspace and KB collection to a chat when not already set.
pub fn apply_project_defaults(settings: &mut ChatSettings, project: &Project) {
    if settings.workspace.trim().is_empty() && !project.workspace.trim().is_empty() {
        settings.workspace = project.workspace.trim().to_string();
        settings.code = true;
    }
    if settings.kb_collection_id.trim().is_empty() && !project.kb_collection_id.trim().is_empty() {
        settings.kb_collection_id = project.kb_collection_id.trim().to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_subfolder_strips_traversal_and_keeps_safe_segments() {
        assert_eq!(sanitize_subfolder("..\\..\\UE5 Fantasy/RPG_Assets"), "UE5 Fantasy/RPG_Assets");
        assert_eq!(sanitize_subfolder("///"), "");
        assert_eq!(sanitize_subfolder("JOHNO-FPS/characters"), "JOHNO-FPS/characters");
    }

    #[test]
    fn project_defaults_and_prompt_block_apply_cleanly() {
        let project = Project {
            id: "proj-1".into(),
            name: "UE5 Fantasy RPG".into(),
            description: "Dark fantasy action RPG in UE 5.8".into(),
            workspace: r"C:\Unreal Projects\FantasyRPG".into(),
            kb_collection_id: "kb-lore".into(),
            instructions: "Always cite UPROPERTY macros and GAS GameplayTags.".into(),
            comfy_subfolder: "FantasyRPG/concept".into(),
            created_at: "2026-12-02T00:00:00Z".into(),
            updated_at: "2026-12-02T00:00:00Z".into(),
        };
        let mut settings = ChatSettings::default();
        apply_project_defaults(&mut settings, &project);
        assert_eq!(settings.workspace, r"C:\Unreal Projects\FantasyRPG");
        assert!(settings.code);
        assert_eq!(settings.kb_collection_id, "kb-lore");

        let block = project_prompt_block(&project);
        assert!(block.contains("UE5 Fantasy RPG"));
        assert!(block.contains("GAS GameplayTags"));
        assert!(block.contains("FantasyRPG/concept"));
    }
}
