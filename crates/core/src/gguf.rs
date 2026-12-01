use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GgufMeta {
    pub architecture: Option<String>,
    pub context_length: Option<u32>,
    pub block_count: Option<u32>,
    pub embedding_length: Option<u32>,
    pub head_count: Option<u32>,
    pub head_count_kv: Option<u32>,
    /// `tokenizer.chat_template` is present. Chat vs embedding uses this with architecture.
    pub has_chat_template: bool,
}

/// Read the start of a GGUF for architecture, context, and attention shape.
/// The rest of a multi-gigabyte file is left on disk.
pub fn read_gguf_meta(path: &Path) -> Option<GgufMeta> {
    let mut file = File::open(path).ok()?;
    let mut data = vec![0u8; 32 * 1024 * 1024];
    let read = file.read(&mut data).ok()?;
    data.truncate(read);
    parse_gguf_meta(&data)
}

pub fn parse_gguf_meta(data: &[u8]) -> Option<GgufMeta> {
    if data.len() < 24 {
        return None;
    }
    let magic = u32::from_le_bytes(data[0..4].try_into().ok()?);
    if magic != 0x4655_4747 {
        return None;
    }
    let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
    if version < 2 {
        return None;
    }
    let kv_count = u64::from_le_bytes(data[16..24].try_into().ok()?);
    let mut cursor = 24usize;
    let mut meta = GgufMeta {
        architecture: None,
        context_length: None,
        block_count: None,
        embedding_length: None,
        head_count: None,
        head_count_kv: None,
        has_chat_template: false,
    };
    for _ in 0..kv_count {
        let Some(key) = read_string(data, &mut cursor) else {
            break;
        };
        let Some(value_type) = read_u32(data, &mut cursor) else {
            break;
        };
        let stored = if key == "general.architecture" && value_type == 8 {
            meta.architecture = read_string(data, &mut cursor);
            meta.architecture.is_some()
        } else if key == "tokenizer.chat_template" && value_type == 8 {
            let template = read_string(data, &mut cursor);
            meta.has_chat_template = template
                .as_ref()
                .is_some_and(|text| !text.trim().is_empty());
            template.is_some()
        } else if key.ends_with(".context_length") && (value_type == 4 || value_type == 10) {
            meta.context_length = read_uint(data, &mut cursor, value_type);
            meta.context_length.is_some()
        } else if key.ends_with(".block_count") && (value_type == 4 || value_type == 10) {
            meta.block_count = read_uint(data, &mut cursor, value_type);
            meta.block_count.is_some()
        } else if key.ends_with(".embedding_length") && (value_type == 4 || value_type == 10) {
            meta.embedding_length = read_uint(data, &mut cursor, value_type);
            meta.embedding_length.is_some()
        } else if key.ends_with(".attention.head_count") && (value_type == 4 || value_type == 10) {
            meta.head_count = read_uint(data, &mut cursor, value_type);
            meta.head_count.is_some()
        } else if key.ends_with(".attention.head_count_kv") && (value_type == 4 || value_type == 10)
        {
            meta.head_count_kv = read_uint(data, &mut cursor, value_type);
            meta.head_count_kv.is_some()
        } else {
            skip_value(data, &mut cursor, value_type).is_some()
        };
        if !stored {
            break;
        }
    }
    Some(meta)
}

/// A GGUF whose tensor bytes are past the end of the file.
/// Headers that do not fit in `data` while the file is longer are left undecided.
pub fn gguf_is_truncated(data: &[u8], file_len: u64) -> bool {
    if data.len() < 24 || file_len < 24 {
        return false;
    }
    let Ok(magic) = data[0..4].try_into().map(u32::from_le_bytes) else {
        return false;
    };
    if magic != 0x4655_4747 {
        return false;
    }
    let version = u32::from_le_bytes(data[4..8].try_into().unwrap_or([0; 4]));
    if version < 2 {
        return false;
    }
    let tensor_count = u64::from_le_bytes(data[8..16].try_into().unwrap_or([0; 8]));
    let kv_count = u64::from_le_bytes(data[16..24].try_into().unwrap_or([0; 8]));
    if tensor_count > 100_000 || kv_count > 1_000_000 {
        return false;
    }
    let mut cursor = 24usize;
    let mut alignment = 32u64;
    let file_fits = file_len as usize <= data.len();
    for _ in 0..kv_count {
        let Some(key) = read_string(data, &mut cursor) else {
            return file_fits;
        };
        let Some(value_type) = read_u32(data, &mut cursor) else {
            return file_fits;
        };
        if key == "general.alignment" && (value_type == 4 || value_type == 10) {
            let Some(value) = read_uint(data, &mut cursor, value_type) else {
                return file_fits;
            };
            if value > 0 {
                alignment = u64::from(value);
            }
        } else if skip_value(data, &mut cursor, value_type).is_none() {
            return false;
        }
    }
    let mut furthest = 0u64;
    for _ in 0..tensor_count {
        if read_string(data, &mut cursor).is_none() {
            return file_fits;
        }
        let Some(n_dims) = read_u32(data, &mut cursor) else {
            return file_fits;
        };
        if n_dims > 8 {
            return false;
        }
        let mut elements = 1u64;
        for _ in 0..n_dims {
            let Some(dim) = read_u64(data, &mut cursor) else {
                return file_fits;
            };
            elements = elements.saturating_mul(dim);
        }
        let Some(type_id) = read_u32(data, &mut cursor) else {
            return file_fits;
        };
        let Some(offset) = read_u64(data, &mut cursor) else {
            return file_fits;
        };
        let nbytes = type_nbytes(type_id, elements).unwrap_or(1);
        furthest = furthest.max(offset.saturating_add(nbytes));
    }
    if tensor_count == 0 {
        return false;
    }
    let data_off = align_up(cursor as u64, alignment);
    furthest > file_len.saturating_sub(data_off)
}

pub fn gguf_file_is_truncated(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    let file_len = meta.len();
    let mut data = vec![0u8; (32 * 1024 * 1024).min(file_len as usize)];
    let Ok(read) = file.read(&mut data) else {
        return false;
    };
    data.truncate(read);
    gguf_is_truncated(&data, file_len)
}

fn align_up(value: u64, alignment: u64) -> u64 {
    let alignment = alignment.max(1);
    value.saturating_add(alignment - 1) / alignment * alignment
}

fn type_nbytes(type_id: u32, elements: u64) -> Option<u64> {
    let (type_size, block) = match type_id {
        0 => (4u64, 1u64),
        1 | 30 => (2, 1),
        2 => (18, 32),
        3 => (20, 32),
        6 => (22, 32),
        7 => (24, 32),
        8 => (34, 32),
        9 => (40, 32),
        10 => (84, 256),
        11 => (110, 256),
        12 => (144, 256),
        13 => (176, 256),
        14 => (210, 256),
        15 => (292, 256),
        24 => (1, 1),
        25 => (2, 1),
        26 => (4, 1),
        27 | 28 => (8, 1),
        _ => return None,
    };
    let blocks = elements.div_ceil(block.max(1));
    Some(blocks.saturating_mul(type_size))
}

fn read_u32(data: &[u8], cursor: &mut usize) -> Option<u32> {
    let end = cursor.checked_add(4)?;
    let bytes: [u8; 4] = data.get(*cursor..end)?.try_into().ok()?;
    *cursor = end;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64(data: &[u8], cursor: &mut usize) -> Option<u64> {
    let end = cursor.checked_add(8)?;
    let bytes: [u8; 8] = data.get(*cursor..end)?.try_into().ok()?;
    *cursor = end;
    Some(u64::from_le_bytes(bytes))
}

fn read_string(data: &[u8], cursor: &mut usize) -> Option<String> {
    let len = read_u64(data, cursor)? as usize;
    let end = cursor.checked_add(len)?;
    let bytes = data.get(*cursor..end)?;
    *cursor = end;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn read_uint(data: &[u8], cursor: &mut usize, value_type: u32) -> Option<u32> {
    match value_type {
        4 => read_u32(data, cursor),
        10 => {
            let value = read_u64(data, cursor)?;
            Some(u32::try_from(value).unwrap_or(u32::MAX))
        }
        _ => None,
    }
}

fn skip_value(data: &[u8], cursor: &mut usize, value_type: u32) -> Option<()> {
    match value_type {
        0 | 1 | 7 => advance(data, cursor, 1),
        2 | 3 => advance(data, cursor, 2),
        4 | 5 | 6 => advance(data, cursor, 4),
        10 | 11 | 12 => advance(data, cursor, 8),
        8 => {
            let len = read_u64(data, cursor)? as usize;
            advance(data, cursor, len)
        }
        9 => {
            let element = read_u32(data, cursor)?;
            let len = read_u64(data, cursor)?;
            for _ in 0..len {
                skip_value(data, cursor, element)?;
            }
            Some(())
        }
        _ => None,
    }
}

fn advance(data: &[u8], cursor: &mut usize, len: usize) -> Option<()> {
    let end = cursor.checked_add(len)?;
    if end > data.len() {
        return None;
    }
    *cursor = end;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_str(buf: &mut Vec<u8>, value: &str) {
        buf.extend_from_slice(&(value.len() as u64).to_le_bytes());
        buf.extend_from_slice(value.as_bytes());
    }

    #[test]
    fn reads_architecture_and_context() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x4655_4747u32.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&2u64.to_le_bytes());
        push_str(&mut buf, "general.architecture");
        buf.extend_from_slice(&8u32.to_le_bytes());
        push_str(&mut buf, "qwen3");
        push_str(&mut buf, "qwen3.context_length");
        buf.extend_from_slice(&4u32.to_le_bytes());
        buf.extend_from_slice(&32_768u32.to_le_bytes());

        let meta = parse_gguf_meta(&buf).unwrap();
        assert_eq!(meta.architecture.as_deref(), Some("qwen3"));
        assert_eq!(meta.context_length, Some(32_768));
    }

    #[test]
    fn rejects_a_non_gguf_file() {
        assert!(parse_gguf_meta(b"not a model").is_none());
    }

    #[test]
    fn a_tensor_past_the_end_of_the_file_is_truncated() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x4655_4747u32.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&1u64.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        push_str(&mut buf, "blk.7.ffn_gate.weight");
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&4u64.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        let file_len = buf.len() as u64;
        assert!(gguf_is_truncated(&buf, file_len));
        let mut padded = buf.clone();
        padded.resize(padded.len() + 64, 0);
        assert!(!gguf_is_truncated(&padded, padded.len() as u64));
    }
}
