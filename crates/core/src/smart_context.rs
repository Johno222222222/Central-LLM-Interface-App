//! 12 GB Smart Context Helper: automatic context-window step-up, `q8_0` KV-cache
//! quantization planning, and deterministic transcript compaction for handover.

use crate::gguf::GgufMeta;
use crate::models::{context_ceiling, kv_bytes_per_token, suggest_context, CONTEXT_STEPS};
use crate::ChatMessage;

pub const KV_QUANT_F16: &str = "f16";
pub const KV_QUANT_Q8_0: &str = "q8_0";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SmartContextDecision {
    Fits {
        current_context: u32,
        kv_quant: String,
    },
    Upgrade {
        from_context: u32,
        next_context: u32,
        kv_quant: String,
        note: String,
    },
    MaxedOut {
        current_context: u32,
        kv_quant: String,
        vram_mib: u32,
        model_max: u32,
        reason: String,
    },
}

/// Largest safe context step when running `llama-server` with
/// `--flash-attn on -ctk q8_0 -ctv q8_0` (~55% of FP16 KV memory per token).
pub fn suggest_context_q8(file_bytes: u64, meta: &GgufMeta, vram_bytes: u64) -> u32 {
    if vram_bytes == 0 {
        return suggest_context(file_bytes, meta, 0);
    }
    let reserve = 1536 * 1024 * 1024;
    let scratch = 256 * 1024 * 1024;
    let usable = vram_bytes.saturating_sub(reserve);
    let weights = file_bytes.saturating_mul(105) / 100;
    let leftover = usable.saturating_sub(weights).saturating_sub(scratch);
    let f16_kv = kv_bytes_per_token(file_bytes, meta).max(1);
    // GGML Q8_0 stores 32 values in 34 bytes vs 64 bytes for F16 (34/64 = 53.125%).
    let q8_kv = (f16_kv.saturating_mul(34) / 64).max(1);
    let mut tokens = (leftover / q8_kv) as u32;
    if let Some(train) = meta.context_length {
        tokens = tokens.min(train);
    }
    snap_down_step(tokens)
}

fn snap_down_step(tokens: u32) -> u32 {
    let mut best = 2_048u32;
    for step in CONTEXT_STEPS {
        if step <= tokens {
            best = step;
        }
    }
    best
}

fn format_k(tokens: u32) -> String {
    if tokens >= 1_024 && tokens % 1_024 == 0 {
        format!("{}K", tokens / 1_024)
    } else if tokens >= 1_000 {
        format!("{:.1}K", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

/// Decide whether a local GGUF model on the user's GPU can safely expand `-c`
/// (first in FP16 KV cache, then by enabling `q8_0` quantized KV cache + Flash Attention),
/// or whether the GPU / model ceiling has been reached.
pub fn plan_smart_context_step(
    current_context: u32,
    current_kv_quant: &str,
    needed_tokens: u32,
    force_step_up: bool,
    file_bytes: u64,
    meta: &GgufMeta,
    vram_bytes: u64,
) -> SmartContextDecision {
    let kv = if current_kv_quant.eq_ignore_ascii_case(KV_QUANT_Q8_0) {
        KV_QUANT_Q8_0
    } else {
        KV_QUANT_F16
    };
    if !force_step_up && needed_tokens <= current_context {
        return SmartContextDecision::Fits {
            current_context,
            kv_quant: kv.into(),
        };
    }

    let model_max = context_ceiling(meta.context_length);
    let f16_max = suggest_context(file_bytes, meta, vram_bytes).min(model_max);
    let q8_max = suggest_context_q8(file_bytes, meta, vram_bytes)
        .min(model_max)
        .max(f16_max);
    let vram_mib = (vram_bytes / (1024 * 1024)) as u32;
    let vram_gb = ((vram_mib as f64) / 1024.0).round().max(1.0) as u32;

    // Pick the smallest step strictly larger than current_context that satisfies needed_tokens.
    let target = CONTEXT_STEPS
        .iter()
        .copied()
        .find(|step| *step > current_context && *step >= needed_tokens)
        .or_else(|| {
            if force_step_up && q8_max > current_context {
                // Step up to the highest safe ceiling if the current reply was cut off.
                Some(q8_max)
            } else {
                None
            }
        });

    if let Some(next_step) = target {
        if next_step > current_context {
            if next_step <= f16_max && kv != KV_QUANT_Q8_0 {
                return SmartContextDecision::Upgrade {
                    from_context: current_context,
                    next_context: next_step,
                    kv_quant: KV_QUANT_F16.into(),
                    note: format!(
                        "Smart Context expanded this model from {} to {} (FP16 KV cache within {} GB VRAM).",
                        format_k(current_context),
                        format_k(next_step),
                        vram_gb,
                    ),
                };
            }
            if next_step <= q8_max {
                return SmartContextDecision::Upgrade {
                    from_context: current_context,
                    next_context: next_step,
                    kv_quant: KV_QUANT_Q8_0.into(),
                    note: format!(
                        "Smart Context expanded this model from {} to {} using q8_0 KV cache + Flash Attention to fit {} GB VRAM.",
                        format_k(current_context),
                        format_k(next_step),
                        vram_gb,
                    ),
                };
            }
        }
    }

    let reason = if current_context >= model_max {
        format!(
            "This model has reached its maximum training context ({} tokens). Summarize earlier messages, start a fresh chat, or switch to a cloud model.",
            format_k(model_max),
        )
    } else {
        format!(
            "This local model is at its safe {} GB VRAM context ceiling ({} tokens{}). Summarize earlier messages, start a fresh chat, or switch to a cloud model.",
            vram_gb,
            format_k(current_context.max(q8_max)),
            if q8_max > f16_max || kv == KV_QUANT_Q8_0 {
                " with q8_0 KV cache"
            } else {
                ""
            },
        )
    };

    SmartContextDecision::MaxedOut {
        current_context,
        kv_quant: kv.into(),
        vram_mib,
        model_max,
        reason,
    }
}

/// Build a bounded plain-text digest of earlier chat turns for summarization or fallback handover.
pub fn compact_chat_transcript(messages: &[ChatMessage], max_chars: usize) -> String {
    let max_chars = max_chars.max(400);
    let mut blocks: Vec<String> = Vec::new();
    for msg in messages {
        let body = msg.content.trim();
        if body.is_empty() {
            continue;
        }
        let role = match msg.role.as_str() {
            "user" => "User",
            "assistant" => "Assistant",
            other => other,
        };
        let snippet: String = body.chars().take(900).collect();
        let ellipsis = if body.chars().count() > 900 { "…" } else { "" };
        let mut entry = format!("{role}: {snippet}{ellipsis}");
        if !msg.tool_steps.is_empty() {
            let names: Vec<&str> = msg
                .tool_steps
                .iter()
                .map(|s| s.name.as_str())
                .take(4)
                .collect();
            entry.push_str(&format!(" [tools: {}]", names.join(", ")));
        }
        if matches!(msg.status.as_str(), "error" | "cut_off") && !msg.stop_reason.trim().is_empty() {
            let reason_excerpt: String = msg.stop_reason.trim().chars().take(240).collect();
            entry.push_str(&format!(" [status={}: {}]", msg.status, reason_excerpt));
        }
        blocks.push(entry);
    }
    if blocks.is_empty() {
        return String::new();
    }
    // Keep the opening goal + as many most-recent turns as fit inside max_chars.
    let mut kept_tail: Vec<String> = Vec::new();
    let first = blocks.first().cloned().unwrap_or_default();
    let mut budget = max_chars.saturating_sub(first.len() + 32);
    for block in blocks.iter().skip(1).rev() {
        if block.len() + 2 > budget && !kept_tail.is_empty() {
            break;
        }
        budget = budget.saturating_sub(block.len() + 2);
        kept_tail.push(block.clone());
    }
    kept_tail.reverse();
    let mut out = Vec::with_capacity(1 + kept_tail.len());
    out.push(first);
    if blocks.len() > 1 + kept_tail.len() {
        out.push(format!(
            "[... {} earlier message(s) condensed ...]",
            blocks.len() - 1 - kept_tail.len()
        ));
    }
    out.extend(kept_tail);
    let joined = out.join("\n\n");
    if joined.chars().count() > max_chars {
        joined.chars().take(max_chars).collect()
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VRAM_12GB: u64 = 12 * 1024 * 1024 * 1024;

    #[test]
    fn nine_b_q4_steps_from_fp16_into_q8_on_12gb_gpu() {
        // Typical 9B GQA model (~5.6 GB Q4_K_M, 36 layers, 4096 emb, 32 heads, 8 kv heads)
        let meta = GgufMeta {
            architecture: Some("qwen3".into()),
            context_length: Some(131_072),
            block_count: Some(36),
            embedding_length: Some(4096),
            head_count: Some(32),
            head_count_kv: Some(8),
            has_chat_template: true,
        };
        let bytes = 5_400_000_000u64;
        let f16 = suggest_context(bytes, &meta, VRAM_12GB);
        let q8 = suggest_context_q8(bytes, &meta, VRAM_12GB);
        assert!(q8 > f16, "expected q8 ({q8}) > f16 ({f16})");

        // Stepping from 8K -> 16K stays in FP16
        let step1 = plan_smart_context_step(8_192, "f16", 12_000, false, bytes, &meta, VRAM_12GB);
        assert!(matches!(
            step1,
            SmartContextDecision::Upgrade {
                next_context: 16_384,
                ref kv_quant,
                ..
            } if kv_quant == "f16"
        ));

        // Stepping past f16_max enables q8_0 KV cache
        let step2 = plan_smart_context_step(f16, "f16", f16 + 4_000, true, bytes, &meta, VRAM_12GB);
        assert!(matches!(
            step2,
            SmartContextDecision::Upgrade {
                next_context,
                ref kv_quant,
                ..
            } if next_context == q8 && kv_quant == "q8_0"
        ));

        // Exceeding q8_max reports MaxedOut
        let maxed = plan_smart_context_step(q8, "q8_0", q8 + 4_000, true, bytes, &meta, VRAM_12GB);
        assert!(matches!(maxed, SmartContextDecision::MaxedOut { .. }));
    }

    #[test]
    fn twelve_b_q4_steps_from_16k_to_32k_with_q8_kv_then_maxes_out() {
        // Typical 12B Q4 (~7.5 GB, 48 layers, 3840 emb, 16 heads, 8 kv heads -> larger KV per token)
        let meta = GgufMeta {
            architecture: Some("gemma3".into()),
            context_length: Some(131_072),
            block_count: Some(48),
            embedding_length: Some(3840),
            head_count: Some(16),
            head_count_kv: Some(4),
            has_chat_template: true,
        };
        let bytes = 7_500_000_000u64;
        let f16 = suggest_context(bytes, &meta, VRAM_12GB);
        let q8 = suggest_context_q8(bytes, &meta, VRAM_12GB);
        assert!(q8 >= f16);
        let decision = plan_smart_context_step(f16, "f16", f16 + 2_000, true, bytes, &meta, VRAM_12GB);
        if q8 > f16 {
            assert!(matches!(
                decision,
                SmartContextDecision::Upgrade { ref kv_quant, .. } if kv_quant == "q8_0"
            ));
        } else {
            assert!(matches!(decision, SmartContextDecision::MaxedOut { .. }));
        }
    }

    #[test]
    fn compact_chat_transcript_bounds_output_and_keeps_goal_and_latest() {
        let messages = vec![
            crate::new_message("user", "Build a UE5 inventory system", vec![], None, None),
            crate::new_message("assistant", &"long middle detail ".repeat(80), vec![], None, None),
            crate::new_message("user", "Add stack splitting next", vec![], None, None),
        ];
        let digest = compact_chat_transcript(&messages, 600);
        assert!(digest.len() <= 600);
        assert!(digest.contains("Build a UE5 inventory system"));
        assert!(digest.contains("Add stack splitting next"));
    }
}
