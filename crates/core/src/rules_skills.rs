//! Layered Rules (Global, Project, File-Glob, Workspace `.cllm/rules.md` / `AGENTS.md`)
//! and progressive-disclosure `SKILL.md` library discovery.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleEntry {
    pub id: String,
    pub name: String,
    /// "global", "project", or "glob"
    pub scope: String,
    #[serde(default)]
    pub project_id: String,
    /// Comma-separated file globs such as "*.cpp, *.h, Source/**/*.cs"
    #[serde(default)]
    pub glob_pattern: String,
    pub content: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub created_at: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SkillSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: String,
    pub source: String,
}

/// Match a simple glob pattern supporting `*`, `**`, and `?` (case-insensitive, `/` normalized).
pub fn glob_match(pattern: &str, candidate: &str) -> bool {
    let pat = pattern.trim().replace('\\', "/").to_ascii_lowercase();
    let cand = candidate.trim().replace('\\', "/").to_ascii_lowercase();
    if pat.is_empty() || cand.is_empty() {
        return false;
    }
    let file_only = cand.rsplit('/').next().unwrap_or(&cand);
    let target = if pat.contains('/') { cand.as_str() } else { file_only };
    wildcard_match(pat.as_bytes(), target.as_bytes())
}

fn wildcard_match(pat: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0usize, 0usize);
    let mut star_p: Option<usize> = None;
    let mut star_t: usize = 0;
    while t < text.len() {
        if p < pat.len() && (pat[p] == b'?' || pat[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == b'*' {
            while p < pat.len() && pat[p] == b'*' {
                p += 1;
            }
            star_p = Some(p);
            star_t = t;
        } else if let Some(sp) = star_p {
            star_t += 1;
            t = star_t;
            p = sp;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == b'*' {
        p += 1;
    }
    p == pat.len()
}

pub fn matches_any_glob(patterns: &str, candidate_paths: &[String]) -> bool {
    let globs: Vec<&str> = patterns
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if globs.is_empty() || candidate_paths.is_empty() {
        return false;
    }
    candidate_paths
        .iter()
        .any(|path| globs.iter().any(|g| glob_match(g, path)))
}

/// Read `.cllm/rules.md`, `AGENTS.md`, or `CLAUDE.md` from a workspace root (read-only, capped).
pub fn load_workspace_rule_files(workspace: &Path) -> Vec<(String, String)> {
    if !workspace.is_dir() {
        return Vec::new();
    }
    let candidates = [
        workspace.join(".cllm").join("rules.md"),
        workspace.join("AGENTS.md"),
        workspace.join("CLAUDE.md"),
    ];
    let mut out = Vec::new();
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let label = path
            .strip_prefix(workspace)
            .unwrap_or(&path)
            .display()
            .to_string()
            .replace('\\', "/");
        let excerpt: String = trimmed.chars().take(4_000).collect();
        out.push((label, excerpt));
    }
    out
}

/// Assemble active Global + Project + File-Glob + Workspace file rules for system prompt injection.
pub fn active_rules_block(
    rules: &[RuleEntry],
    project_id: &str,
    workspace: &str,
    candidate_paths: &[String],
) -> String {
    let mut sections: Vec<String> = Vec::new();
    for rule in rules.iter().filter(|r| r.enabled && !r.content.trim().is_empty()) {
        let include = match rule.scope.as_str() {
            "global" => true,
            "project" => !project_id.trim().is_empty() && rule.project_id == project_id,
            "glob" => matches_any_glob(&rule.glob_pattern, candidate_paths),
            _ => false,
        };
        if include {
            sections.push(format!("- [{} · {}] {}", rule.scope, rule.name, rule.content.trim()));
        }
    }
    let ws = workspace.trim();
    if !ws.is_empty() {
        for (label, excerpt) in load_workspace_rule_files(Path::new(ws)) {
            sections.push(format!("Workspace rule file ({label}):\n{excerpt}"));
        }
    }
    if sections.is_empty() {
        return String::new();
    }
    format!(
        "Active Rules (follow these constraints):\n{}",
        sections.join("\n")
    )
}

/// Discover `SKILL.md` files under the given root folders (each root contains `<skill-name>/SKILL.md`).
pub fn discover_skills(roots: &[(String, PathBuf)]) -> Vec<SkillSummary> {
    let mut found: Vec<SkillSummary> = Vec::new();
    for (source, root) in roots {
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let skill_file = dir.join("SKILL.md");
            if !skill_file.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&skill_file) else {
                continue;
            };
            let folder_name = dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("skill")
                .to_string();
            let (name, description) = parse_skill_frontmatter(&raw, &folder_name);
            if found
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(&name))
            {
                continue;
            }
            found.push(SkillSummary {
                id: format!("{source}:{name}"),
                name,
                description,
                path: skill_file.display().to_string(),
                source: source.clone(),
            });
        }
    }
    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found
}

pub fn parse_skill_frontmatter(raw: &str, fallback_name: &str) -> (String, String) {
    let trimmed = raw.trim_start();
    let mut name = fallback_name.to_string();
    let mut description = String::new();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let yaml = &rest[..end];
            for line in yaml.lines() {
                let line = line.trim();
                if let Some(val) = line.strip_prefix("name:") {
                    let clean = val.trim().trim_matches(['"', '\'']);
                    if !clean.is_empty() {
                        name = clean.to_string();
                    }
                } else if let Some(val) = line.strip_prefix("description:") {
                    let clean = val.trim().trim_matches(['"', '\'']);
                    if !clean.is_empty() {
                        description = clean.to_string();
                    }
                }
            }
        }
    }
    if description.is_empty() {
        description = raw
            .lines()
            .find(|line| {
                let l = line.trim();
                !l.is_empty() && !l.starts_with("---") && !l.starts_with('#')
            })
            .unwrap_or("On-demand skill instructions")
            .trim()
            .chars()
            .take(180)
            .collect();
    }
    (name, description)
}

pub fn skills_index_block(skills: &[SkillSummary]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut lines = vec![
        "Available On-Demand Skills (call read_skill with a skill name whenever relevant; do not guess skill details):"
            .to_string(),
    ];
    for skill in skills.iter().take(24) {
        let short_desc: String = skill.description.chars().take(160).collect();
        lines.push(format!("- {}: {}", skill.name, short_desc));
    }
    lines.join("\n")
}

pub fn read_skill_by_name(skills: &[SkillSummary], query: &str) -> Result<String, String> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Err("Pass a skill name from list_skills.".into());
    }
    let found = skills
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(&needle))
        .or_else(|| {
            skills
                .iter()
                .find(|s| s.name.to_ascii_lowercase().contains(&needle))
        })
        .ok_or_else(|| format!("No skill matched \"{query}\". Call list_skills to see available skills."))?;
    let raw = fs::read_to_string(&found.path)
        .map_err(|err| format!("Could not read skill {}: {err}", found.name))?;
    let excerpt: String = raw.chars().take(14_000).collect();
    Ok(format!("# Skill: {} ({})\n\n{}", found.name, found.source, excerpt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_and_layered_rules_filter_by_scope_and_workspace_files() {
        assert!(glob_match("*.cpp", "Source/Game/Player.cpp"));
        assert!(glob_match("Source/**/*.h", "Source/Game/Player.h"));
        assert!(!glob_match("*.rs", "Source/Game/Player.cpp"));

        let dir = std::env::temp_dir().join(format!("cllm-rules-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".cllm")).unwrap();
        fs::write(dir.join(".cllm").join("rules.md"), "Always use UE 5.8 UPROPERTY specs.").unwrap();

        let rules = vec![
            RuleEntry {
                id: "1".into(),
                name: "Concise".into(),
                scope: "global".into(),
                project_id: String::new(),
                glob_pattern: String::new(),
                content: "Be concise.".into(),
                enabled: true,
                created_at: String::new(),
            },
            RuleEntry {
                id: "2".into(),
                name: "FPS Weapons".into(),
                scope: "project".into(),
                project_id: "proj-fps".into(),
                glob_pattern: String::new(),
                content: "Keep weapon stats in DataTables.".into(),
                enabled: true,
                created_at: String::new(),
            },
            RuleEntry {
                id: "3".into(),
                name: "C++ GAS".into(),
                scope: "glob".into(),
                project_id: String::new(),
                glob_pattern: "*.cpp, *.h".into(),
                content: "Use FGameplayTag::RequestGameplayTag safely.".into(),
                enabled: true,
                created_at: String::new(),
            },
        ];

        let block = active_rules_block(
            &rules,
            "proj-fps",
            &dir.display().to_string(),
            &["Source/Player.cpp".into()],
        );
        let _ = fs::remove_dir_all(&dir);
        assert!(block.contains("Be concise."));
        assert!(block.contains("Keep weapon stats in DataTables."));
        assert!(block.contains("FGameplayTag"));
        assert!(block.contains("Always use UE 5.8 UPROPERTY specs."));
    }

    #[test]
    fn discovers_and_reads_skill_frontmatter() {
        let dir = std::env::temp_dir().join(format!("cllm-skills-{}", uuid::Uuid::new_v4()));
        let skill_dir = dir.join("ue5-gas");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: ue5-gas\ndescription: Guides Unreal Engine 5.8 GAS setup.\n---\n# Body\nUse UAbilitySystemComponent.",
        )
        .unwrap();

        let skills = discover_skills(&[("App".into(), dir.clone())]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "ue5-gas");
        assert!(skills[0].description.contains("Unreal Engine 5.8"));
        let idx = skills_index_block(&skills);
        assert!(idx.contains("ue5-gas"));
        let full = read_skill_by_name(&skills, "ue5-gas").unwrap();
        assert!(full.contains("UAbilitySystemComponent"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discovers_local_antigravity_skills_when_present() {
        let root = PathBuf::from(r"C:\Users\borna\.gemini\config\skills");
        if root.is_dir() {
            let has_skill_md = fs::read_dir(&root)
                .ok()
                .map(|entries| {
                    entries
                        .flatten()
                        .any(|e| e.path().join("SKILL.md").is_file())
                })
                .unwrap_or(false);
            let skills = discover_skills(&[("Antigravity".into(), root)]);
            if has_skill_md {
                assert!(!skills.is_empty());
                assert!(skills.iter().all(|s| !s.name.trim().is_empty()));
            }
        }
    }
}
