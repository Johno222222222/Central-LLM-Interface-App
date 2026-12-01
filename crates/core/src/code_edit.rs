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
    let relative = relative.trim().trim_start_matches(['/', '\\']);
    if relative.is_empty() {
        return Ok(root.to_path_buf());
    }
    if relative.contains("..") || Path::new(relative).is_absolute() {
        return Err("Stay inside the workspace.".into());
    }
    let full = root.join(relative);
    if !crate::path_is_inside(root, &full) {
        return Err("That path is outside the workspace.".into());
    }
    Ok(full)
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
        assert_eq!(workspace_file(root, "src/main.rs").unwrap(), PathBuf::from("/work/src/main.rs"));
    }
}
