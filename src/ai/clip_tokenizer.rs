use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use anyhow::{Context, Result};
use regex::Regex;
use serde::Deserialize;

pub const BOS_TOKEN_ID: i64 = 49406;
pub const EOS_TOKEN_ID: i64 = 49407;
pub const MAX_CONTEXT_LENGTH: usize = 77;

#[derive(Deserialize)]
struct TokenizerJson {
    model: TokenizerModel,
}

#[derive(Deserialize)]
struct TokenizerModel {
    vocab: HashMap<String, i64>,
    merges: Vec<String>,
}

pub struct ClipTokenizer {
    vocab: HashMap<String, i64>,
    bpe_ranks: HashMap<(String, String), usize>,
    byte_encoder: [char; 256],
    ws_regex: Regex,
    pat_regex: Regex,
    cache: Mutex<HashMap<String, Vec<i64>>>,
}

impl ClipTokenizer {
    pub fn from_file(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read CLIP tokenizer at {:?}", path))?;
        let parsed: TokenizerJson =
            serde_json::from_str(&raw).context("Failed to parse clip/tokenizer.json")?;

        let mut bpe_ranks = HashMap::with_capacity(parsed.model.merges.len());
        for (rank, line) in parsed.model.merges.into_iter().enumerate() {
            if let Some((a, b)) = line.split_once(' ') {
                bpe_ranks.insert((a.to_string(), b.to_string()), rank);
            }
        }

        let byte_encoder = build_byte_encoder();
        let ws_regex = Regex::new(r"\s+")?;
        let pat_regex = Regex::new(
            r"<\|startoftext\|>|<\|endoftext\|>|'s|'t|'re|'ve|'m|'ll|'d|[\p{L}]+|[\p{N}]|[^\s\p{L}\p{N}]+",
        )?;

        Ok(Self {
            vocab: parsed.model.vocab,
            bpe_ranks,
            byte_encoder,
            ws_regex,
            pat_regex,
            cache: Mutex::new(HashMap::new()),
        })
    }

    pub fn encode(&self, text: &str) -> Vec<i64> {
        let mut ids = Vec::with_capacity(16);
        ids.push(BOS_TOKEN_ID);

        let cleaned = self.ws_regex.replace_all(text, " ").to_lowercase();
        for m in self.pat_regex.find_iter(&cleaned) {
            let chunk = m.as_str();
            if chunk == "<|startoftext|>" {
                if ids.len() < MAX_CONTEXT_LENGTH - 1 {
                    ids.push(BOS_TOKEN_ID);
                }
                continue;
            }
            if chunk == "<|endoftext|>" {
                if ids.len() < MAX_CONTEXT_LENGTH - 1 {
                    ids.push(EOS_TOKEN_ID);
                }
                continue;
            }

            let mut encoded_word = String::with_capacity(chunk.len() * 2);
            for &b in chunk.as_bytes() {
                encoded_word.push(self.byte_encoder[b as usize]);
            }

            for tid in self.bpe_encode_word(&encoded_word) {
                if ids.len() >= MAX_CONTEXT_LENGTH - 1 {
                    break;
                }
                ids.push(tid);
            }
            if ids.len() >= MAX_CONTEXT_LENGTH - 1 {
                break;
            }
        }

        ids.push(EOS_TOKEN_ID);
        ids
    }

    /// Encodes a batch of prompts and right-pads to the longest sequence in the batch (up to 77)
    /// using EOS_TOKEN_ID (49407), matching CLIPTokenizerFast.
    pub fn encode_batch(&self, texts: &[&str]) -> (Vec<i64>, usize, usize) {
        let batch_size = texts.len();
        if batch_size == 0 {
            return (Vec::new(), 0, 0);
        }

        let seqs: Vec<Vec<i64>> = texts.iter().map(|t| self.encode(t)).collect();
        let seq_len = seqs
            .iter()
            .map(|s| s.len())
            .max()
            .unwrap_or(2)
            .min(MAX_CONTEXT_LENGTH);

        let mut flat = vec![EOS_TOKEN_ID; batch_size * seq_len];
        for (row, seq) in seqs.iter().enumerate() {
            let copy_len = seq.len().min(seq_len);
            let offset = row * seq_len;
            flat[offset..offset + copy_len].copy_from_slice(&seq[..copy_len]);
        }

        (flat, batch_size, seq_len)
    }

    fn bpe_encode_word(&self, token: &str) -> Vec<i64> {
        if let Ok(cache) = self.cache.lock() {
            if let Some(hit) = cache.get(token) {
                return hit.clone();
            }
        }

        let chars: Vec<char> = token.chars().collect();
        if chars.is_empty() {
            return Vec::new();
        }

        let mut word: Vec<String> = Vec::with_capacity(chars.len());
        for (i, ch) in chars.iter().enumerate() {
            if i + 1 == chars.len() {
                word.push(format!("{}</w>", ch));
            } else {
                word.push(ch.to_string());
            }
        }

        while word.len() > 1 {
            let mut best_rank = usize::MAX;
            let mut best_pair: Option<(String, String)> = None;

            for pair in word.windows(2) {
                if let Some(&rank) = self
                    .bpe_ranks
                    .get(&(pair[0].clone(), pair[1].clone()))
                {
                    if rank < best_rank {
                        best_rank = rank;
                        best_pair = Some((pair[0].clone(), pair[1].clone()));
                    }
                }
            }

            let Some((first, second)) = best_pair else {
                break;
            };

            let mut new_word = Vec::with_capacity(word.len());
            let mut i = 0;
            while i < word.len() {
                if i + 1 < word.len() && word[i] == first && word[i + 1] == second {
                    let mut merged = String::with_capacity(first.len() + second.len());
                    merged.push_str(&first);
                    merged.push_str(&second);
                    new_word.push(merged);
                    i += 2;
                } else {
                    new_word.push(word[i].clone());
                    i += 1;
                }
            }
            word = new_word;
        }

        let ids: Vec<i64> = word
            .into_iter()
            .map(|piece| *self.vocab.get(&piece).unwrap_or(&EOS_TOKEN_ID))
            .collect();

        if let Ok(mut cache) = self.cache.lock() {
            if cache.len() < 16384 {
                cache.insert(token.to_string(), ids.clone());
            }
        }

        ids
    }
}

/// GPT-2 / CLIP byte-to-unicode reversible mapping table.
fn build_byte_encoder() -> [char; 256] {
    let mut table = ['\0'; 256];
    let mut assigned = [false; 256];

    for b in b'!'..=b'~' {
        assigned[b as usize] = true;
        table[b as usize] = b as char;
    }
    for b in 0xA1u8..=0xACu8 {
        assigned[b as usize] = true;
        table[b as usize] = char::from_u32(b as u32).unwrap();
    }
    for b in 0xAEu8..=0xFFu8 {
        assigned[b as usize] = true;
        table[b as usize] = char::from_u32(b as u32).unwrap();
    }

    let mut extra = 0u32;
    for b in 0u16..=255u16 {
        if !assigned[b as usize] {
            table[b as usize] = char::from_u32(256 + extra).unwrap();
            extra += 1;
        }
    }

    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clip_tokenizer_matches_huggingface_ids() {
        let tok_path = Path::new("assets/models/clip/tokenizer.json");
        if !tok_path.exists() {
            return;
        }
        let tok = ClipTokenizer::from_file(tok_path).expect("load clip tokenizer");
        assert_eq!(
            tok.encode("a photo of a cat"),
            vec![49406, 320, 1125, 539, 320, 2368, 49407]
        );
        assert_eq!(tok.encode("sunset"), vec![49406, 3424, 49407]);

        let (batch, rows, cols) = tok.encode_batch(&["a photo of a cat", "sunset"]);
        assert_eq!(rows, 2);
        assert_eq!(cols, 7);
        assert_eq!(
            batch,
            vec![
                49406, 320, 1125, 539, 320, 2368, 49407,
                49406, 3424, 49407, 49407, 49407, 49407, 49407,
            ]
        );
    }
}
