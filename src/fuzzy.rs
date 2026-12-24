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
    let q_low: Vec<char> = q.to_lowercase().chars().collect();
    let c_orig: Vec<char> = candidate.chars().collect();
    let c_low: Vec<char> = candidate.to_lowercase().chars().collect();

    if q_low.len() > c_low.len() {
        return None;
    }

    let length_bonus = 200u32.saturating_sub((c_low.len().saturating_sub(q_low.len()) * 2) as u32);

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
        let is_boundary = pos == 0
            || matches!(c_orig[pos - 1], '_' | '-' | ' ' | '/' | '.')
            || (c_orig[pos].is_uppercase() && c_orig[pos - 1].is_lowercase());
        let base = if is_boundary { 6_000 } else { 4_000 };
        let pos_penalty = (pos as u32).min(500) * 2;
        return Some(base + length_bonus - pos_penalty);
    }

    // 5. Ordered subsequence match
    let mut qi = 0usize;
    let mut gaps = 0u32;
    let mut last_match: Option<usize> = None;
    for (ci, &ch) in c_low.iter().enumerate() {
        if ch == q_low[qi] {
            if let Some(prev) = last_match {
                gaps = gaps.saturating_add((ci - prev - 1) as u32);
            }
            last_match = Some(ci);
            qi += 1;
            if qi == q_low.len() {
                break;
            }
        }
    }

    if qi == q_low.len() {
        let score = 2_000u32.saturating_sub(gaps * 15) + length_bonus / 4;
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
    fn matching_is_case_insensitive() {
        assert!(fuzzy_score("MeDiA", "MediaPlayer").is_some());
    }
}
