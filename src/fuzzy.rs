// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Fuzzy string scorer for Spotlight search results.
//!
//! Ranking tiers (higher is better):
//! 1. Exact match (case-insensitive)
//! 2. Prefix match
//! 3. Substring at word boundary (`_`, `-`, ` `, `/`, `.`, camelCase)
//! 4. General substring match
//! 5. Ordered subsequence match

pub fn fuzzy_score(query: &str, candidate: &str) -> Option<u32> {
    let q = query.trim();
    if q.is_empty() {
        return Some(100);
    }

    // Zero-allocation ASCII fast path for common filenames and app names.
    if q.is_ascii() && candidate.is_ascii() {
        return fuzzy_score_ascii(q.as_bytes(), candidate.as_bytes());
    }

    let q_low: Vec<char> = q.to_lowercase().chars().collect();
    let c_orig: Vec<char> = candidate.chars().collect();
    let mut c_low: Vec<char> = Vec::with_capacity(c_orig.len());
    // Maps each lowercased char index back to its original char index in `c_orig`
    // so multi-char Unicode case-folding expansions (e.g. `'İ'` -> `i` + `\u{0307}`)
    // never index out of bounds into `c_orig`.
    let mut c_low_to_orig: Vec<usize> = Vec::with_capacity(c_orig.len());
    for (orig_idx, &ch) in c_orig.iter().enumerate() {
        for lch in ch.to_lowercase() {
            c_low.push(lch);
            c_low_to_orig.push(orig_idx);
        }
    }

    if q_low.is_empty() || q_low.len() > c_low.len() {
        return None;
    }

    let len_diff = c_low.len().saturating_sub(q_low.len()).saturating_mul(2);
    let length_bonus = 200u32.saturating_sub(len_diff.min(u32::MAX as usize) as u32);

    // 1. Exact match
    if q_low == c_low {
        return Some(10_000 + length_bonus);
    }

    // 2. Prefix match
    if c_low.starts_with(&q_low) {
        return Some(8_000 + length_bonus);
    }

    // 3 & 4. Contiguous substring match (word-boundary vs mid-word)
    if let Some(pos) = find_subslice(&c_low, &q_low) {
        let orig_pos = c_low_to_orig[pos];
        let is_boundary = orig_pos == 0
            || c_orig
                .get(orig_pos.saturating_sub(1))
                .is_some_and(|&prev| matches!(prev, '_' | '-' | ' ' | '/' | '.'))
            || (c_orig.get(orig_pos).is_some_and(|c| c.is_uppercase())
                && c_orig
                    .get(orig_pos.saturating_sub(1))
                    .is_some_and(|c| c.is_lowercase()));
        let base = if is_boundary { 6_000u32 } else { 4_000u32 };
        let pos_penalty = (pos.min(500) as u32).saturating_mul(2);
        return Some(base.saturating_add(length_bonus).saturating_sub(pos_penalty));
    }

    // 5. Ordered subsequence match
    let mut qi = 0usize;
    let mut gaps = 0u32;
    let mut last_match: Option<usize> = None;
    for (ci, &ch) in c_low.iter().enumerate() {
        if ch == q_low[qi] {
            if let Some(prev) = last_match {
                gaps = gaps.saturating_add((ci.saturating_sub(prev).saturating_sub(1)).min(u32::MAX as usize) as u32);
            }
            last_match = Some(ci);
            qi += 1;
            if qi == q_low.len() {
                break;
            }
        }
    }

    if qi == q_low.len() {
        let score = 2_000u32
            .saturating_sub(gaps.saturating_mul(15))
            .saturating_add(length_bonus / 4);
        Some(score.max(1))
    } else {
        None
    }
}

fn fuzzy_score_ascii(q: &[u8], c: &[u8]) -> Option<u32> {
    if q.len() > c.len() {
        return None;
    }
    let len_diff = c.len().saturating_sub(q.len()).saturating_mul(2);
    let length_bonus = 200u32.saturating_sub(len_diff.min(u32::MAX as usize) as u32);

    if q.len() == c.len() && q.eq_ignore_ascii_case(c) {
        return Some(10_000 + length_bonus);
    }
    if c[..q.len()].eq_ignore_ascii_case(q) {
        return Some(8_000 + length_bonus);
    }
    if let Some(pos) = c.windows(q.len()).position(|w| w.eq_ignore_ascii_case(q)) {
        let is_boundary = pos == 0
            || matches!(c[pos - 1], b'_' | b'-' | b' ' | b'/' | b'.')
            || (c[pos].is_ascii_uppercase() && c[pos - 1].is_ascii_lowercase());
        let base = if is_boundary { 6_000u32 } else { 4_000u32 };
        let pos_penalty = (pos.min(500) as u32).saturating_mul(2);
        return Some(base.saturating_add(length_bonus).saturating_sub(pos_penalty));
    }

    let mut qi = 0usize;
    let mut gaps = 0u32;
    let mut last_match: Option<usize> = None;
    for (ci, &b) in c.iter().enumerate() {
        if b.eq_ignore_ascii_case(&q[qi]) {
            if let Some(prev) = last_match {
                gaps = gaps.saturating_add((ci - prev - 1).min(u32::MAX as usize) as u32);
            }
            last_match = Some(ci);
            qi += 1;
            if qi == q.len() {
                break;
            }
        }
    }
    if qi == q.len() {
        let score = 2_000u32
            .saturating_sub(gaps.saturating_mul(15))
            .saturating_add(length_bonus / 4);
        Some(score.max(1))
    } else {
        None
    }
}

fn find_subslice(haystack: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_prefix_rank_higher_than_subsequence() {
        let exact = fuzzy_score("venus", "venus").expect("exact match");
        let prefix = fuzzy_score("venus", "venus_vkbench").expect("prefix match");
        let word = fuzzy_score("venus", "renku_venus_bench").expect("word match");
        let subseq = fuzzy_score("venus", "v_e_n_u_s").expect("subseq match");

        assert!(exact > prefix);
        assert!(prefix > word);
        assert!(word > subseq);
        assert_eq!(fuzzy_score("venus", "terminal"), None);
    }

    #[test]
    fn matching_is_case_insensitive_and_handles_unicode_case_folding_expansion() {
        assert!(fuzzy_score("MeDiA", "MediaPlayer").is_some());
        // SL-H1: Turkish 'İ' (U+0130) expands to 2 lowercase chars; must NEVER panic.
        assert!(fuzzy_score("a", "İa").is_some());
        assert!(fuzzy_score("b", "İİİ_B").is_some());
        assert!(fuzzy_score("bar", "İfooBar").is_some());
        assert!(fuzzy_score("z", "İstanbul_Zip").is_some());
    }
}
