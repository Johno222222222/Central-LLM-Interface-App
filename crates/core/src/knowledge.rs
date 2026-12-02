//! Named document collections, keyword search, and citations.

use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::ToolSpec;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KbCollection {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KbChunk {
    pub id: String,
    pub collection_id: String,
    pub path: String,
    pub section: String,
    pub text: String,
    #[serde(default)]
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RankedChunk<'a> {
    pub chunk: &'a KbChunk,
    pub score: f32,
}

pub fn search_spec() -> ToolSpec {
    ToolSpec {
        name: "search_knowledge".into(),
        title: "Knowledge".into(),
        description: "Search the attached knowledge collection. Cite the file and the section.".into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "What to look up"}
            },
            "required": ["query"],
            "additionalProperties": false
        }),
        risky: false,
    }
}

pub fn extract_text(name: &str, bytes: &[u8]) -> Result<String, String> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".docx") {
        return extract_docx(bytes);
    }
    if lower.ends_with(".pdf") {
        return extract_pdf(bytes);
    }
    if is_text_name(&lower) {
        return Ok(String::from_utf8_lossy(bytes).to_string());
    }
    Err(format!("{name} is not a text, PDF, Word, or code file."))
}

fn is_text_name(name: &str) -> bool {
    [
        ".txt", ".md", ".markdown", ".h", ".hh", ".hpp", ".hxx", ".c", ".cc", ".cpp", ".cxx", ".cs",
        ".py", ".rs", ".js", ".ts", ".tsx", ".json", ".yaml", ".yml", ".ini", ".toml", ".html",
        ".css",
    ]
    .iter()
    .any(|ext| name.ends_with(ext))
}

fn extract_docx(bytes: &[u8]) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let mut file = archive
        .by_name("word/document.xml")
        .map_err(|_| "That Word file has no document.xml.".to_string())?;
    let mut xml = String::new();
    file.read_to_string(&mut xml)
        .map_err(|error| error.to_string())?;
    Ok(xml_text(&xml))
}

fn xml_text(xml: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in xml.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if out.chars().last().is_some_and(|last| last != ' ' && last != '\n') {
                    out.push(' ');
                }
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_pdf(bytes: &[u8]) -> Result<String, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '(' {
            let mut depth = 1;
            let mut piece = String::new();
            index += 1;
            while index < chars.len() && depth > 0 {
                let ch = chars[index];
                if ch == '\\' && index + 1 < chars.len() {
                    piece.push(chars[index + 1]);
                    index += 2;
                    continue;
                }
                if ch == '(' {
                    depth += 1;
                    piece.push(ch);
                } else if ch == ')' {
                    depth -= 1;
                    if depth > 0 {
                        piece.push(ch);
                    }
                } else {
                    piece.push(ch);
                }
                index += 1;
            }
            if piece.chars().any(|ch| ch.is_alphanumeric()) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(piece.trim());
            }
        } else {
            index += 1;
        }
    }
    if out.trim().is_empty() {
        Err("No text could be read from that PDF.".into())
    } else {
        Ok(out)
    }
}

pub fn chunk_document(path: &str, text: &str) -> Vec<(String, String)> {
    let name = file_name(path);
    let code = name
        .rsplit('.')
        .next()
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "h" | "hpp" | "cpp" | "cc" | "cxx" | "c" | "hh"));
    let mut chunks = Vec::new();
    let mut section = "Document".to_string();
    let mut body = String::new();
    for line in text.lines() {
        let heading = heading_of(line, code);
        if let Some(next) = heading {
            push_chunk(&mut chunks, &section, &body);
            section = next;
            body.clear();
            if !code {
                continue;
            }
        }
        body.push_str(line);
        body.push('\n');
        if body.len() > 900 {
            push_chunk(&mut chunks, &section, &body);
            body.clear();
        }
    }
    push_chunk(&mut chunks, &section, &body);
    if chunks.is_empty() && !text.trim().is_empty() {
        chunks.push(("Document".into(), text.trim().to_string()));
    }
    chunks
        .into_iter()
        .map(|(section, text)| (section, text))
        .collect()
}

fn heading_of(line: &str, code: bool) -> Option<String> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("# ") {
        return Some(rest.trim().to_string());
    }
    if trimmed.starts_with("## ") {
        return Some(trimmed.trim_start_matches('#').trim().to_string());
    }
    if code {
        if let Some(name) = function_name(trimmed) {
            return Some(name);
        }
    }
    None
}

fn function_name(line: &str) -> Option<String> {
    if line.starts_with("//") || line.starts_with('#') || line.ends_with(';') {
        return None;
    }
    let open = line.find('(')?;
    let head = line[..open].trim();
    let name = head.split_whitespace().last()?.trim_matches('*').trim_matches('&');
    let name = name.rsplit("::").next().unwrap_or(name);
    if name.is_empty() || name == "if" || name == "for" || name == "while" || name == "switch" {
        return None;
    }
    Some(name.to_string())
}

fn push_chunk(chunks: &mut Vec<(String, String)>, section: &str, body: &str) {
    let text = body.trim();
    if text.chars().count() < 8 {
        return;
    }
    chunks.push((section.to_string(), text.to_string()));
}

pub fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

pub fn citation(path: &str, section: &str) -> String {
    format!("{} § {}", file_name(path), section)
}

pub fn rank_chunks<'a>(
    query: &str,
    query_vector: Option<&[f32]>,
    chunks: &'a [KbChunk],
    limit: usize,
) -> Vec<RankedChunk<'a>> {
    if let Some(vector) = query_vector {
        if chunks.iter().any(|chunk| chunk.embedding.len() == vector.len() && !vector.is_empty())
        {
            let mut ranked: Vec<_> = chunks
                .iter()
                .map(|chunk| RankedChunk {
                    score: cosine(vector, &chunk.embedding),
                    chunk,
                })
                .filter(|hit| hit.score > 0.0)
                .collect();
            ranked.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
            ranked.truncate(limit);
            if !ranked.is_empty() {
                return ranked;
            }
        }
    }
    bm25(query, chunks, limit)
}

fn cosine(left: &[f32], right: &[f32]) -> f32 {
    if left.len() != right.len() || left.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0;
    let mut a = 0.0;
    let mut b = 0.0;
    for (x, y) in left.iter().zip(right) {
        dot += x * y;
        a += x * x;
        b += y * y;
    }
    if a == 0.0 || b == 0.0 {
        0.0
    } else {
        dot / (a.sqrt() * b.sqrt())
    }
}

fn bm25<'a>(query: &str, chunks: &'a [KbChunk], limit: usize) -> Vec<RankedChunk<'a>> {
    let terms = tokens(query);
    if terms.is_empty() || chunks.is_empty() {
        return Vec::new();
    }
    let docs: Vec<Vec<String>> = chunks
        .iter()
        .map(|chunk| tokens(&format!("{} {} {}", file_name(&chunk.path), chunk.section, chunk.text)))
        .collect();
    let avg = docs.iter().map(|doc| doc.len()).sum::<usize>() as f32 / docs.len() as f32;
    let mut ranked = Vec::new();
    for (index, doc) in docs.iter().enumerate() {
        let mut score = 0.0;
        for term in &terms {
            let tf = doc.iter().filter(|token| *token == term).count() as f32;
            if tf == 0.0 {
                continue;
            }
            let docs_with = docs.iter().filter(|item| item.iter().any(|token| token == term)).count() as f32;
            let idf = ((docs.len() as f32 - docs_with + 0.5) / (docs_with + 0.5) + 1.0).ln();
            let denom = tf + 1.2 * (1.0 - 0.75 + 0.75 * doc.len() as f32 / avg.max(1.0));
            score += idf * (tf * 2.2) / denom;
        }
        if score > 0.0 {
            ranked.push(RankedChunk {
                chunk: &chunks[index],
                score,
            });
        }
    }
    ranked.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    ranked.truncate(limit);
    ranked
}

fn tokens(text: &str) -> Vec<String> {
    text.to_ascii_lowercase()
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| token.len() > 1)
        .map(|token| token.to_string())
        .collect()
}

pub fn knowledge_block(hits: &[RankedChunk<'_>]) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let mut lines = vec!["Knowledge. Cite the file and section, for example Player.cpp § Tick.".to_string()];
    for hit in hits.iter().take(4) {
        let cite = citation(&hit.chunk.path, &hit.chunk.section);
        let excerpt: String = hit.chunk.text.chars().take(500).collect();
        lines.push(format!("[{cite}]\n{excerpt}"));
    }
    lines.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_and_cpp_keep_their_sections_and_citations() {
        let chunks = chunk_document(
            "Notes.md",
            "# Setup\nInstall the editor first.\n# Lighting\nUse a skylight.",
        );
        assert_eq!(chunks[0].0, "Setup");
        assert!(chunks.iter().any(|(section, _)| section == "Lighting"));
        let code = chunk_document(
            r"C:\game\Source\Player.cpp",
            "void Player::Tick(float dt) {\n    Move(dt);\n}\nvoid Player::Jump() {\n    velocity = 1;\n}\n",
        );
        assert!(code.iter().any(|(section, text)| section == "Tick" && text.contains("Move")));
        assert_eq!(citation(r"C:\game\Source\Player.cpp", "Tick"), "Player.cpp § Tick");
    }

    #[test]
    fn keyword_search_picks_the_matching_section_without_embeddings() {
        let chunks = vec![
            KbChunk {
                id: "1".into(),
                collection_id: "ue".into(),
                path: "Player.cpp".into(),
                section: "Tick".into(),
                text: "Tick moves the character every frame.".into(),
                embedding: Vec::new(),
            },
            KbChunk {
                id: "2".into(),
                collection_id: "ue".into(),
                path: "README.md".into(),
                section: "License".into(),
                text: "This project is private.".into(),
                embedding: Vec::new(),
            },
        ];
        let hits = rank_chunks("every frame", None, &chunks, 2);
        assert_eq!(hits[0].chunk.section, "Tick");
        assert!(knowledge_block(&hits).contains("Player.cpp § Tick"));
    }

    #[test]
    fn docx_and_pdf_text_can_be_read() {
        let docx = sample_docx("Hello from Word");
        assert!(extract_text("note.docx", &docx).unwrap().contains("Hello from Word"));
        let pdf = b"BT (Tick the player) Tj ET";
        assert!(extract_text("page.pdf", pdf).unwrap().contains("Tick the player"));
        assert!(extract_text("Player.h", b"class Player {};").unwrap().contains("Player"));
    }

    fn sample_docx(text: &str) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            writer
                .start_file("word/document.xml", zip::write::SimpleFileOptions::default())
                .unwrap();
            use std::io::Write;
            write!(
                writer,
                "<w:document><w:t>{text}</w:t></w:document>"
            )
            .unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }
}
