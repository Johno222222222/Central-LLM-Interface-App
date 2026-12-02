//! Named document collections, compressed PDF extraction, polyglot symbol chunking,
//! hybrid FTS5/BM25 + embedding Reciprocal Rank Fusion (RRF), and citations.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use flate2::read::{DeflateDecoder, ZlibDecoder};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::ToolSpec;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KbCollection {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub watched_paths: Vec<String>,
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
    #[serde(default)]
    pub file_mtime: u64,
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
        description: "Search the attached knowledge collection using hybrid keyword + semantic search. Cite the file and the section.".into(),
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

pub fn is_indexable_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".docx") || lower.ends_with(".pdf") || is_text_name(&lower)
}

fn is_text_name(name: &str) -> bool {
    [
        ".txt", ".md", ".markdown", ".rst", ".h", ".hh", ".hpp", ".hxx", ".c", ".cc", ".cpp",
        ".cxx", ".cs", ".py", ".rs", ".js", ".ts", ".tsx", ".jsx", ".json", ".yaml", ".yml",
        ".ini", ".toml", ".html", ".css", ".uproject", ".uplugin", ".usf", ".ush", ".ps1", ".sql",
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
                if out
                    .chars()
                    .last()
                    .is_some_and(|last| last != ' ' && last != '\n')
                {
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

/// Extract text from uncompressed AND `FlateDecode` compressed PDF streams.
fn extract_pdf(bytes: &[u8]) -> Result<String, String> {
    let mut pieces: Vec<String> = Vec::new();
    // 1. Decompress FlateDecode / raw deflate `stream`...`endstream` payloads
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let Some(rel_start) = find_bytes(&bytes[cursor..], b"stream") else {
            break;
        };
        let mut s_start = cursor + rel_start + b"stream".len();
        if bytes.get(s_start) == Some(&b'\r') && bytes.get(s_start + 1) == Some(&b'\n') {
            s_start += 2;
        } else if bytes.get(s_start) == Some(&b'\n') || bytes.get(s_start) == Some(&b'\r') {
            s_start += 1;
        }
        let Some(rel_end) = find_bytes(&bytes[s_start..], b"endstream") else {
            break;
        };
        let raw_stream = &bytes[s_start..s_start + rel_end];
        let trimmed_stream = trim_trailing_eol(raw_stream);
        if let Some(inflated) = inflate_pdf_stream(trimmed_stream) {
            let extracted = extract_pdf_operators(&String::from_utf8_lossy(&inflated));
            if !extracted.is_empty() {
                pieces.push(extracted);
            }
        } else {
            let extracted = extract_pdf_operators(&String::from_utf8_lossy(trimmed_stream));
            if !extracted.is_empty() {
                pieces.push(extracted);
            }
        }
        cursor = s_start + rel_end + b"endstream".len();
    }

    // 2. Fallback scan over raw document bytes for simple/uncompressed PDFs
    if pieces.is_empty() {
        let raw_text = extract_pdf_operators(&String::from_utf8_lossy(bytes));
        if !raw_text.is_empty() {
            pieces.push(raw_text);
        }
    }

    let joined = pieces
        .join("\n")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if joined.trim().is_empty() {
        Err("No text could be read from that PDF.".into())
    } else {
        Ok(joined)
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn trim_trailing_eol(slice: &[u8]) -> &[u8] {
    let mut end = slice.len();
    while end > 0 && matches!(slice[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    &slice[..end]
}

fn inflate_pdf_stream(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 4 || data.len() > 8_000_000 {
        return None;
    }
    let mut out = Vec::new();
    if ZlibDecoder::new(data).take(4_000_000).read_to_end(&mut out).is_ok() && !out.is_empty() {
        return Some(out);
    }
    out.clear();
    if DeflateDecoder::new(data).take(4_000_000).read_to_end(&mut out).is_ok() && !out.is_empty() {
        return Some(out);
    }
    None
}

fn extract_pdf_operators(text: &str) -> String {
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
                    match chars[index + 1] {
                        'n' => piece.push('\n'),
                        'r' => piece.push(' '),
                        't' => piece.push(' '),
                        other => piece.push(other),
                    }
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
        } else if chars[index] == '<'
            && chars.get(index + 1).is_some_and(|c| c.is_ascii_hexdigit())
        {
            index += 1;
            let mut hex = String::new();
            while index < chars.len() && chars[index] != '>' {
                if chars[index].is_ascii_hexdigit() {
                    hex.push(chars[index]);
                } else if !chars[index].is_whitespace() {
                    hex.clear();
                    break;
                }
                index += 1;
            }
            if hex.len() >= 4 && hex.len() % 2 == 0 {
                let mut decoded = Vec::new();
                for pair in hex.as_bytes().chunks(2) {
                    if let Ok(s) = std::str::from_utf8(pair) {
                        if let Ok(byte) = u8::from_str_radix(s, 16) {
                            decoded.push(byte);
                        }
                    }
                }
                let ascii: String = decoded
                    .into_iter()
                    .filter(|b| *b >= 32 && *b < 127)
                    .map(|b| b as char)
                    .collect();
                if ascii.chars().filter(|c| c.is_alphanumeric()).count() >= 2 {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(ascii.trim());
                }
            }
            if index < chars.len() && chars[index] == '>' {
                index += 1;
            }
        } else {
            index += 1;
        }
    }
    out
}

pub fn chunk_document(path: &str, text: &str) -> Vec<(String, String)> {
    let name = file_name(path);
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let code = matches!(
        ext.as_str(),
        "h" | "hpp" | "cpp" | "cc" | "cxx" | "c" | "hh" | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "cs"
    );
    let mut chunks = Vec::new();
    let mut section = "Document".to_string();
    let mut body = String::new();
    for line in text.lines() {
        let heading = heading_of(line, &ext, code);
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
        if body.len() > 1_100 {
            push_chunk(&mut chunks, &section, &body);
            // Retain ~150-char trailing context overlap across split chunks
            let overlap: String = body
                .chars()
                .rev()
                .take(150)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            body = overlap;
        }
    }
    push_chunk(&mut chunks, &section, &body);
    if chunks.is_empty() && !text.trim().is_empty() {
        chunks.push(("Document".into(), text.trim().to_string()));
    }
    chunks
}

fn heading_of(line: &str, ext: &str, code: bool) -> Option<String> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("# ") {
        return Some(rest.trim().to_string());
    }
    if trimmed.starts_with("## ") || trimmed.starts_with("### ") {
        return Some(trimmed.trim_start_matches('#').trim().to_string());
    }
    if code {
        match ext {
            "rs" => {
                for prefix in ["pub async fn ", "pub fn ", "async fn ", "fn ", "pub struct ", "struct ", "pub enum ", "enum ", "impl "] {
                    if let Some(rest) = trimmed.strip_prefix(prefix) {
                        let ident = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("");
                        if !ident.is_empty() {
                            return Some(ident.to_string());
                        }
                    }
                }
            }
            "ts" | "tsx" | "js" | "jsx" => {
                for prefix in ["export async function ", "export function ", "async function ", "function ", "export class ", "class ", "export interface ", "interface "] {
                    if let Some(rest) = trimmed.strip_prefix(prefix) {
                        let ident = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("");
                        if !ident.is_empty() {
                            return Some(ident.to_string());
                        }
                    }
                }
            }
            "py" => {
                for prefix in ["async def ", "def ", "class "] {
                    if let Some(rest) = trimmed.strip_prefix(prefix) {
                        let ident = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("");
                        if !ident.is_empty() {
                            return Some(ident.to_string());
                        }
                    }
                }
            }
            _ => {
                if let Some(name) = function_name(trimmed) {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn function_name(line: &str) -> Option<String> {
    if line.starts_with("//") || line.starts_with('#') || line.ends_with(';') {
        return None;
    }
    if let Some(rest) = line.strip_prefix("class ").or_else(|| line.strip_prefix("struct ")) {
        let ident = rest
            .split_whitespace()
            .find(|tok| !tok.ends_with("_API"))
            .unwrap_or("")
            .trim_matches([':', '{', ';']);
        if !ident.is_empty() {
            return Some(ident.to_string());
        }
    }
    let open = line.find('(')?;
    let head = line[..open].trim();
    let name = head
        .split_whitespace()
        .last()?
        .trim_matches('*')
        .trim_matches('&');
    let name = name.rsplit("::").next().unwrap_or(name);
    if name.is_empty() || matches!(name, "if" | "for" | "while" | "switch" | "catch" | "return") {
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

/// Reciprocal Rank Fusion (RRF, k=60) combining SQLite FTS5/BM25 lexical ranks with
/// Nemotron-1B / dense embedding cosine similarity ranks.
pub fn rank_chunks_hybrid<'a>(
    query: &str,
    query_vector: Option<&[f32]>,
    fts_ids: &[String],
    chunks: &'a [KbChunk],
    limit: usize,
) -> Vec<RankedChunk<'a>> {
    if chunks.is_empty() || limit == 0 {
        return Vec::new();
    }
    const RRF_K: f32 = 60.0;
    let mut scores: HashMap<&str, f32> = HashMap::new();

    // 1. Lexical ranking: prefer SQLite FTS5 BM25 IDs when available, else in-memory BM25
    if !fts_ids.is_empty() {
        for (rank, id) in fts_ids.iter().enumerate() {
            if let Some(chunk) = chunks.iter().find(|c| c.id == *id) {
                *scores.entry(chunk.id.as_str()).or_insert(0.0) += 1.0 / (RRF_K + (rank + 1) as f32);
            }
        }
    } else {
        let lexical = bm25(query, chunks, limit.saturating_mul(4).max(16));
        for (rank, hit) in lexical.iter().enumerate() {
            *scores.entry(hit.chunk.id.as_str()).or_insert(0.0) += 1.0 / (RRF_K + (rank + 1) as f32);
        }
    }

    // 2. Semantic embedding cosine ranking (when vectors exist and dimensions match)
    if let Some(vector) = query_vector {
        if !vector.is_empty() && chunks.iter().any(|c| c.embedding.len() == vector.len()) {
            let mut dense: Vec<(&KbChunk, f32)> = chunks
                .iter()
                .filter(|c| c.embedding.len() == vector.len())
                .map(|c| (c, cosine(vector, &c.embedding)))
                .filter(|(_, sim)| *sim > 0.0)
                .collect();
            dense.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (rank, (chunk, _)) in dense.into_iter().take(limit.saturating_mul(4).max(16)).enumerate() {
                *scores.entry(chunk.id.as_str()).or_insert(0.0) += 1.0 / (RRF_K + (rank + 1) as f32);
            }
        }
    }

    let by_id: HashMap<&str, &'a KbChunk> = chunks.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut fused: Vec<RankedChunk<'a>> = scores
        .into_iter()
        .filter_map(|(id, score)| by_id.get(id).map(|chunk| RankedChunk { chunk, score }))
        .collect();
    fused.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    fused.truncate(limit);
    fused
}

pub fn rank_chunks<'a>(
    query: &str,
    query_vector: Option<&[f32]>,
    chunks: &'a [KbChunk],
    limit: usize,
) -> Vec<RankedChunk<'a>> {
    rank_chunks_hybrid(query, query_vector, &[], chunks, limit)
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
            let docs_with = docs
                .iter()
                .filter(|item| item.iter().any(|token| token == term))
                .count() as f32;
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
    let mut lines =
        vec!["Knowledge. Cite the file and section, for example Player.cpp § Tick.".to_string()];
    for hit in hits.iter().take(4) {
        let cite = citation(&hit.chunk.path, &hit.chunk.section);
        let excerpt: String = hit.chunk.text.chars().take(550).collect();
        lines.push(format!("[{cite}]\n{excerpt}"));
    }
    lines.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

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
        assert!(code
            .iter()
            .any(|(section, text)| section == "Tick" && text.contains("Move")));
        assert_eq!(
            citation(r"C:\game\Source\Player.cpp", "Tick"),
            "Player.cpp § Tick"
        );
    }

    #[test]
    fn keyword_search_and_hybrid_rrf_rank_correctly() {
        let chunks = vec![
            KbChunk {
                id: "1".into(),
                collection_id: "ue".into(),
                path: "Player.cpp".into(),
                section: "Tick".into(),
                text: "UAbilitySystemComponent moves the character every frame.".into(),
                embedding: vec![0.1, 0.9],
                file_mtime: 0,
            },
            KbChunk {
                id: "2".into(),
                collection_id: "ue".into(),
                path: "README.md".into(),
                section: "License".into(),
                text: "This project is private.".into(),
                embedding: vec![0.9, 0.1],
                file_mtime: 0,
            },
        ];
        let hits = rank_chunks("every frame", None, &chunks, 2);
        assert_eq!(hits[0].chunk.section, "Tick");
        assert!(knowledge_block(&hits).contains("Player.cpp § Tick"));

        let hybrid = rank_chunks_hybrid(
            "UAbilitySystemComponent",
            Some(&[0.1, 0.9]),
            &["1".into()],
            &chunks,
            2,
        );
        assert_eq!(hybrid[0].chunk.id, "1");
    }

    #[test]
    fn docx_uncompressed_and_flatedecode_pdf_extract_cleanly() {
        let docx = sample_docx("Hello from Word");
        assert!(extract_text("note.docx", &docx)
            .unwrap()
            .contains("Hello from Word"));

        let pdf = b"BT (Tick the player) Tj ET";
        assert!(extract_text("page.pdf", pdf)
            .unwrap()
            .contains("Tick the player"));

        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(b"BT /F1 12 Tf (Compressed Unreal GAS Guide) Tj ET")
            .unwrap();
        let compressed = encoder.finish().unwrap();
        let mut pdf_bytes = b"%PDF-1.4\n1 0 obj << /Filter /FlateDecode >>\nstream\n".to_vec();
        pdf_bytes.extend_from_slice(&compressed);
        pdf_bytes.extend_from_slice(b"\nendstream\nendobj\n%%EOF");
        let extracted = extract_text("gas.pdf", &pdf_bytes).unwrap();
        assert!(extracted.contains("Compressed Unreal GAS Guide"));
    }

    fn sample_docx(text: &str) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            writer
                .start_file(
                    "word/document.xml",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            write!(writer, "<w:document><w:t>{text}</w:t></w:document>").unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }
}
