//! Line diffs for Code mode. The desktop shell writes a file only after the user accepts hunks.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Context(String),
    Remove(String),
    Add(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub old_start: usize,
    pub lines: Vec<DiffLine>,
}

pub fn workspace_file(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let raw = relative.trim();
    if raw.is_empty() || matches!(raw, "." | "./" | ".\\") {
        return Ok(root.to_path_buf());
    }
    let stay_inside_err = || {
        "Stay inside the workspace. Pass a path relative to the workspace root (e.g. \"README.md\" or \".\").".to_string()
    };
    let looks_rooted = raw.starts_with('/')
        || raw.starts_with('\\')
        || is_windows_drive_path(raw)
        || Path::new(raw).is_absolute();
    if looks_rooted {
        let root_str = root.to_string_lossy();
        let root_segs = split_path_segments(&root_str);
        let raw_segs = split_path_segments(raw);
        if raw_segs.iter().any(|seg| *seg == "..") {
            return Err(stay_inside_err());
        }
        let prefix_matches = !root_segs.is_empty()
            && raw_segs.len() >= root_segs.len()
            && raw_segs[..root_segs.len()]
                .iter()
                .zip(root_segs.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b));
        if !prefix_matches || !crate::paths_contain(&root_str, raw) {
            return Err(stay_inside_err());
        }
        let mut full = root.to_path_buf();
        for seg in &raw_segs[root_segs.len()..] {
            if *seg != "." {
                full.push(seg);
            }
        }
        if !crate::path_is_inside(root, &full) {
            return Err(stay_inside_err());
        }
        return Ok(full);
    }
    let rel_trimmed = raw.trim_start_matches(['/', '\\']);
    let mut full = root.to_path_buf();
    for seg in rel_trimmed.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(stay_inside_err());
        }
        full.push(seg);
    }
    if !crate::path_is_inside(root, &full) {
        return Err("That path is outside the workspace.".into());
    }
    Ok(full)
}

fn is_windows_drive_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn split_path_segments(raw: &str) -> Vec<&str> {
    let trimmed = raw
        .trim()
        .strip_prefix("\\\\?\\")
        .unwrap_or_else(|| raw.trim());
    trimmed
        .split(['/', '\\'])
        .filter(|seg| !seg.is_empty())
        .collect()
}

pub fn unified_diff(path: &str, old: &str, new: &str) -> (String, Vec<DiffHunk>) {
    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let hunks = hunks_from_ops(&diff_ops(&old_lines, &new_lines), &old_lines, &new_lines);
    let mut text = format!("--- a/{path}\n+++ b/{path}\n");
    for hunk in &hunks {
        let old_count = hunk.lines.iter().filter(|line| !matches!(line, DiffLine::Add(_))).count();
        let new_count = hunk.lines.iter().filter(|line| !matches!(line, DiffLine::Remove(_))).count();
        text.push_str(&format!("@@ -{},{} +{},{} @@\n", hunk.old_start, old_count, hunk.old_start, new_count));
        for line in &hunk.lines {
            match line {
                DiffLine::Context(value) => text.push_str(&format!(" {value}\n")),
                DiffLine::Remove(value) => text.push_str(&format!("-{value}\n")),
                DiffLine::Add(value) => text.push_str(&format!("+{value}\n")),
            }
        }
    }
    (text, hunks)
}

pub fn apply_hunks(old: &str, hunks: &[DiffHunk], accepted: &[usize]) -> Result<String, String> {
    let mut lines = split_lines(old);
    let mut indexes = accepted.to_vec();
    indexes.sort_unstable();
    indexes.dedup();
    for index in indexes.into_iter().rev() {
        let hunk = hunks.get(index).ok_or_else(|| "That hunk is not in the diff.".to_string())?;
        apply_one(&mut lines, hunk)?;
    }
    Ok(join_lines(&lines, old.ends_with('\n') || old.is_empty()))
}

/// Surgical search/replace edit for local and cloud models.
/// Tries exact match first, then `\r\n`-normalized match, then trimmed-line block match.
pub fn apply_search_replace(
    original: &str,
    target: &str,
    replacement: &str,
) -> Result<String, String> {
    if target.is_empty() {
        return Err("Pass non-empty target text to replace.".into());
    }
    if let Some(idx) = original.find(target) {
        let mut out = String::with_capacity(original.len() + replacement.len());
        out.push_str(&original[..idx]);
        out.push_str(replacement);
        out.push_str(&original[idx + target.len()..]);
        return Ok(out);
    }
    let uses_crlf = original.contains("\r\n");
    let norm_orig = original.replace("\r\n", "\n");
    let norm_target = target.replace("\r\n", "\n");
    let norm_repl = replacement.replace("\r\n", "\n");
    if let Some(idx) = norm_orig.find(&norm_target) {
        let mut out = String::with_capacity(norm_orig.len() + norm_repl.len());
        out.push_str(&norm_orig[..idx]);
        out.push_str(&norm_repl);
        out.push_str(&norm_orig[idx + norm_target.len()..]);
        return Ok(if uses_crlf {
            out.replace('\n', "\r\n")
        } else {
            out
        });
    }
    // Line-trimmed fallback for minor indentation drift from small local models.
    let orig_lines: Vec<&str> = norm_orig.lines().collect();
    let target_lines: Vec<&str> = norm_target.lines().collect();
    if !target_lines.is_empty() && target_lines.len() <= orig_lines.len() {
        for start in 0..=(orig_lines.len() - target_lines.len()) {
            let matched = target_lines
                .iter()
                .enumerate()
                .all(|(i, t)| orig_lines[start + i].trim() == t.trim());
            if matched {
                let mut next_lines: Vec<String> = orig_lines[..start]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
                next_lines.extend(norm_repl.lines().map(str::to_string));
                next_lines.extend(
                    orig_lines[start + target_lines.len()..]
                        .iter()
                        .map(|s| (*s).to_string()),
                );
                let mut joined = next_lines.join("\n");
                if norm_orig.ends_with('\n') {
                    joined.push('\n');
                }
                return Ok(if uses_crlf {
                    joined.replace('\n', "\r\n")
                } else {
                    joined
                });
            }
        }
    }
    Err("Target text was not found in the file. Read the exact lines with code_read first.".into())
}

/// Fast structural outline extractor for Rust, C++/UE5, TypeScript/JS, and Python files.
pub fn extract_code_outline(path: &str, text: &str) -> String {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut items = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") {
            continue;
        }
        let keep = match ext.as_str() {
            "rs" => {
                trimmed.starts_with("pub fn ")
                    || trimmed.starts_with("fn ")
                    || trimmed.starts_with("pub async fn ")
                    || trimmed.starts_with("async fn ")
                    || trimmed.starts_with("pub struct ")
                    || trimmed.starts_with("struct ")
                    || trimmed.starts_with("pub enum ")
                    || trimmed.starts_with("enum ")
                    || trimmed.starts_with("pub trait ")
                    || trimmed.starts_with("impl ")
                    || trimmed.starts_with("impl<")
            }
            "ts" | "tsx" | "js" | "jsx" => {
                trimmed.starts_with("export function ")
                    || trimmed.starts_with("export async function ")
                    || trimmed.starts_with("function ")
                    || trimmed.starts_with("async function ")
                    || trimmed.starts_with("export class ")
                    || trimmed.starts_with("class ")
                    || trimmed.starts_with("export interface ")
                    || trimmed.starts_with("interface ")
                    || trimmed.starts_with("export type ")
                    || trimmed.starts_with("export const ")
            }
            "py" => trimmed.starts_with("def ") || trimmed.starts_with("async def ") || trimmed.starts_with("class "),
            "h" | "hh" | "hpp" | "c" | "cc" | "cpp" | "cxx" | "cs" => {
                trimmed.starts_with("UCLASS")
                    || trimmed.starts_with("USTRUCT")
                    || trimmed.starts_with("UENUM")
                    || trimmed.starts_with("UFUNCTION")
                    || trimmed.starts_with("UPROPERTY")
                    || trimmed.starts_with("class ")
                    || trimmed.starts_with("struct ")
                    || trimmed.starts_with("public class ")
                    || (trimmed.contains("::") && trimmed.contains('(') && !trimmed.ends_with(';'))
            }
            _ => trimmed.starts_with("# ") || trimmed.starts_with("## "),
        };
        if keep {
            let short: String = trimmed.chars().take(120).collect();
            items.push(format!("L{}: {short}", idx + 1));
            if items.len() >= 120 {
                break;
            }
        }
    }
    if items.is_empty() {
        format!("No top-level symbols detected in {path}.")
    } else {
        format!("Outline for {path}:\n{}", items.join("\n"))
    }
}

fn apply_one(lines: &mut Vec<String>, hunk: &DiffHunk) -> Result<(), String> {
    let start = hunk.old_start.saturating_sub(1);
    let mut cursor = start;
    let mut replacement = Vec::new();
    for line in &hunk.lines {
        match line {
            DiffLine::Context(value) | DiffLine::Remove(value) => {
                let current = lines.get(cursor).map(String::as_str).unwrap_or("");
                if current != value.as_str() {
                    return Err("The file changed since this diff was made.".into());
                }
                if matches!(line, DiffLine::Context(_)) {
                    replacement.push(value.clone());
                }
                cursor += 1;
            }
            DiffLine::Add(value) => replacement.push(value.clone()),
        }
    }
    lines.splice(start..cursor, replacement);
    Ok(())
}

fn hunks_from_ops(ops: &[Op], old: &[String], new: &[String]) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut index = 0usize;
    while index < ops.len() {
        if matches!(ops[index], Op::Equal) {
            index += 1;
            continue;
        }
        let change_start = index;
        while index < ops.len() && !matches!(ops[index], Op::Equal) {
            index += 1;
        }
        let change_end = index;
        let mut context_before = change_start;
        let mut taken = 0usize;
        while context_before > 0 && taken < 3 && matches!(ops[context_before - 1], Op::Equal) {
            context_before -= 1;
            taken += 1;
        }
        let mut context_after = change_end;
        while context_after < ops.len() && context_after < change_end + 3 && matches!(ops[context_after], Op::Equal) {
            context_after += 1;
        }
        let mut old_line = 1usize;
        let mut new_line = 1usize;
        for op in &ops[..context_before] {
            match op {
                Op::Equal => {
                    old_line += 1;
                    new_line += 1;
                }
                Op::Remove => old_line += 1,
                Op::Add => new_line += 1,
            }
        }
        let mut lines = Vec::new();
        let mut old_cursor = old_line.saturating_sub(1);
        let mut new_cursor = new_line.saturating_sub(1);
        for op in &ops[context_before..context_after] {
            match op {
                Op::Equal => {
                    lines.push(DiffLine::Context(old.get(old_cursor).cloned().unwrap_or_default()));
                    old_cursor += 1;
                    new_cursor += 1;
                }
                Op::Remove => {
                    lines.push(DiffLine::Remove(old.get(old_cursor).cloned().unwrap_or_default()));
                    old_cursor += 1;
                }
                Op::Add => {
                    lines.push(DiffLine::Add(new.get(new_cursor).cloned().unwrap_or_default()));
                    new_cursor += 1;
                }
            }
        }
        hunks.push(DiffHunk { old_start: old_line, lines });
        index = change_end;
    }
    hunks
}

#[derive(Clone, Copy)]
enum Op {
    Equal,
    Remove,
    Add,
}

fn diff_ops(old: &[String], new: &[String]) -> Vec<Op> {
    if old.len().saturating_mul(new.len()) > 160_000 {
        let mut ops = Vec::new();
        ops.extend(std::iter::repeat(Op::Remove).take(old.len()));
        ops.extend(std::iter::repeat(Op::Add).take(new.len()));
        return ops;
    }
    let rows = old.len() + 1;
    let cols = new.len() + 1;
    let mut score = vec![0u32; rows * cols];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            score[i * cols + j] = if old[i] == new[j] {
                score[(i + 1) * cols + j + 1] + 1
            } else {
                score[(i + 1) * cols + j].max(score[i * cols + j + 1])
            };
        }
    }
    let mut ops = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            ops.push(Op::Equal);
            i += 1;
            j += 1;
        } else if score[(i + 1) * cols + j] >= score[i * cols + j + 1] {
            ops.push(Op::Remove);
            i += 1;
        } else {
            ops.push(Op::Add);
            j += 1;
        }
    }
    ops.extend(std::iter::repeat(Op::Remove).take(old.len() - i));
    ops.extend(std::iter::repeat(Op::Add).take(new.len() - j));
    ops
}

fn split_lines(value: &str) -> Vec<String> {
    if value.is_empty() {
        return Vec::new();
    }
    value.trim_end_matches('\n').split('\n').map(str::to_string).collect()
}

fn join_lines(lines: &[String], trailing_newline: bool) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut text = lines.join("\n");
    if trailing_newline {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepting_every_hunk_reproduces_the_new_file() {
        let old = "alpha\nbeta\ngamma\n";
        let new = "alpha\nBETA\ngamma\nomega\n";
        let (_text, hunks) = unified_diff("src/main.rs", old, new);
        assert!(!hunks.is_empty());
        let all: Vec<usize> = (0..hunks.len()).collect();
        let applied = apply_hunks(old, &hunks, &all).unwrap();
        assert_eq!(applied, new);
    }

    #[test]
    fn rejecting_a_hunk_keeps_the_original_lines() {
        let old = "one\ntwo\nthree\n";
        let new = "one\nTWO\nthree\n";
        let (_text, hunks) = unified_diff("a.txt", old, new);
        let applied = apply_hunks(old, &hunks, &[]).unwrap();
        assert_eq!(applied, old);
        let two = "a\nb\nc\nd\ne\nf\n";
        let changed = "a\nB\nc\nd\nE\nf\n";
        let (_text, parts) = unified_diff("b.txt", two, changed);
        assert!(parts.len() >= 2);
        let both: Vec<usize> = (0..parts.len()).collect();
        assert_eq!(apply_hunks(two, &parts, &both).unwrap(), changed);
    }

    #[test]
    fn a_relative_path_stays_in_the_workspace() {
        let root = Path::new("/work");
        assert!(workspace_file(root, "../secret").is_err());
        assert_eq!(workspace_file(root, ".").unwrap(), root);
        assert_eq!(workspace_file(root, "src/main.rs").unwrap(), PathBuf::from("/work").join("src").join("main.rs"));
        assert_eq!(workspace_file(root, "/work/src/main.rs").unwrap(), PathBuf::from("/work").join("src").join("main.rs"));
        assert!(workspace_file(root, "/etc/passwd").is_err());

        let win_root = Path::new(r"C:\Users\borna\Desktop\Manga concept");
        assert_eq!(workspace_file(win_root, r"C:\Users\borna\Desktop\Manga concept").unwrap(), win_root);
        assert_eq!(
            workspace_file(win_root, r"c:/users/borna/desktop/manga concept/").unwrap(),
            win_root
        );
        assert_eq!(
            workspace_file(win_root, r"C:\Users\borna\Desktop\Manga concept\Chapter 00\Script.md").unwrap(),
            win_root.join("Chapter 00").join("Script.md")
        );
        assert!(workspace_file(win_root, r"C:\Users\borna\Desktop\Manga concept 2\secret.md").is_err());
        assert!(workspace_file(win_root, r"C:\Windows\System32\cmd.exe").is_err());
    }

    #[test]
    fn search_replace_handles_crlf_and_extract_code_outline_finds_symbols() {
        let orig = "void AHero::Tick(float dt)\r\n{\r\n    Speed = 100.f;\r\n}\r\n";
        let patched = apply_search_replace(orig, "Speed = 100.f;", "Speed = 250.f;").unwrap();
        assert!(patched.contains("Speed = 250.f;"));
        assert!(patched.contains("\r\n"));
        let outline = extract_code_outline(
            "Source/Hero.h",
            "UCLASS()\nclass AHero : public ACharacter {\n    UFUNCTION(BlueprintCallable)\n    void Jump();\n};\n",
        );
        assert!(outline.contains("L1: UCLASS()"));
        assert!(outline.contains("L2: class AHero"));
        assert!(outline.contains("L3: UFUNCTION"));
    }
}
