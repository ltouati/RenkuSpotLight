// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Zero-dependency pure-Rust productivity & developer tools provider for RenkuSpotLight:
//! - Color preview & converter (`#RGB`, `#RRGGBB`, `rgb(r, g, b)` -> Hex, CSS, Haiku `rgb_color`)
//! - Base converter (`0xff`, `0b101010`, `0o755`, `255 to hex`, `42 to bin`)
//! - UUIDv4 generator (`uuid`, `guid`)
//! - Timestamp / Epoch clock & converter (`now`, `epoch`, `iso`, or Unix seconds/millis)
//! - Quick Terminal command (`> <cmd>`)
//! - Web / GitHub / Haiku Docs search (`web <q>`, `g <q>`, `gh <q>`, `haiku <q>`)

use crate::providers::{ResultAction, ResultCategory, SearchProvider, SearchResult};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static UUID_FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(1);
/// Valid UTC range for 4-digit ISO-8601 formatting (`0001-01-01T00:00:00Z`..=`9999-12-31T23:59:59Z`).
const MIN_ISO_SECS: i64 = -62_135_596_800;
const MAX_ISO_SECS: i64 = 253_402_300_799;

pub struct DevToolsProvider;

impl SearchProvider for DevToolsProvider {
    fn search(&self, query: &str, max_results: usize) -> Vec<SearchResult> {
        let trimmed = query.trim();
        if trimmed.is_empty() || max_results == 0 {
            return Vec::new();
        }
        let mut results = Vec::new();

        if let Some(cmd_res) = eval_shell_command(trimmed) {
            results.push(cmd_res);
        }
        if let Some(web_res) = eval_web_search(trimmed) {
            results.push(web_res);
        }
        if let Some(color_res) = eval_color(trimmed) {
            results.push(color_res);
        }
        if let Some(base_res) = eval_base_conversion(trimmed) {
            results.push(base_res);
        }
        if let Some(uuid_res) = eval_uuid(trimmed) {
            results.push(uuid_res);
        }
        if let Some(ts_res) = eval_timestamp(trimmed) {
            results.push(ts_res);
        }

        results.truncate(max_results);
        results
    }
}

/// Parses `#RGB`, `#RRGGBB`, or `rgb(r, g, b)` into `(r, g, b)` and whether
/// the user explicitly entered an `rgb(...)` expression.
pub fn parse_color_query(input: &str) -> Option<(u8, u8, u8, bool)> {
    let s = input.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            return Some((r, g, b, false));
        }
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some((r, g, b, false));
        }
        return None;
    }

    let lower = s.to_ascii_lowercase();
    let inner = lower.strip_prefix("rgb(")?.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return None;
    }
    let r = parts[0].parse::<u8>().ok()?;
    let g = parts[1].parse::<u8>().ok()?;
    let b = parts[2].parse::<u8>().ok()?;
    Some((r, g, b, true))
}

fn eval_color(input: &str) -> Option<SearchResult> {
    let (r, g, b, from_rgb) = parse_color_query(input)?;
    let rgb_u32 = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    let hex = format!("#{r:02X}{g:02X}{b:02X}");
    let css = format!("rgb({r}, {g}, {b})");
    let haiku = format!("{{{r}, {g}, {b}, 255}}");
    let copy_val = if from_rgb { hex.clone() } else { haiku.clone() };
    let title = if from_rgb {
        format!("{hex}  ·  rgb_color {haiku}")
    } else {
        format!("{css}  ·  rgb_color {haiku}")
    };

    Some(SearchResult {
        title,
        subtitle: format!("Hex: {hex} · CSS: {css} · Haiku: {haiku}"),
        category: ResultCategory::Calculator,
        score: 21_000,
        path: None,
        preview_swatch: Some(rgb_u32),
        detail_heading: hex.clone(),
        detail_lines: vec![
            format!("Hex: {hex}"),
            format!("CSS: {css}"),
            format!("Haiku rgb_color: {haiku}"),
            format!("Normalized: ({:.3}, {:.3}, {:.3})", r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0),
        ],
        badges: vec!["Color".to_string()],
        action: ResultAction::CopyValue(copy_val),
    })
}

/// Evaluates base literals (`0xFF`, `0b1010`, `0o755`) and explicit conversions
/// (`255 to hex`, `42 to bin`, `0xff to dec`, `64 to oct`).
pub fn eval_base_conversion(input: &str) -> Option<SearchResult> {
    let lower = input.trim().to_ascii_lowercase();

    // Explicit `<value> to <radix>` form
    if let Some((lhs, rhs)) = lower.split_once(" to ") {
        let val = parse_prefixed_u64(lhs.trim())?;
        let target = rhs.trim();
        let (converted, target_label) = match target {
            "hex" | "hexadecimal" | "16" => (format!("0x{val:X}"), "Hex"),
            "bin" | "binary" | "2" => (format!("0b{val:b}"), "Binary"),
            "oct" | "octal" | "8" => (format!("0o{val:o}"), "Octal"),
            "dec" | "decimal" | "10" => (val.to_string(), "Decimal"),
            _ => return None,
        };
        return Some(SearchResult {
            title: converted.clone(),
            subtitle: format!("{lhs} -> {target_label}"),
            category: ResultCategory::Calculator,
            score: 20_500,
            path: None,
            preview_swatch: None,
            detail_heading: converted.clone(),
            detail_lines: format_all_bases(val),
            badges: vec!["Base".to_string(), target_label.to_string()],
            action: ResultAction::CopyValue(converted),
        });
    }

    // Direct radix literal (`0x...`, `0b...`, `0o...`)
    let (val, src_label) = if let Some(h) = lower.strip_prefix("0x") {
        (u64::from_str_radix(h, 16).ok()?, "Hex")
    } else if let Some(b) = lower.strip_prefix("0b") {
        (u64::from_str_radix(b, 2).ok()?, "Binary")
    } else {
        let o = lower.strip_prefix("0o")?;
        (u64::from_str_radix(o, 8).ok()?, "Octal")
    };

    let dec = val.to_string();
    Some(SearchResult {
        title: format!("{dec}  (0x{val:X})"),
        subtitle: format!("{src_label} {input} -> Decimal {dec}"),
        category: ResultCategory::Calculator,
        score: 20_400,
        path: None,
        preview_swatch: None,
        detail_heading: dec.clone(),
        detail_lines: format_all_bases(val),
        badges: vec!["Base".to_string(), src_label.to_string()],
        action: ResultAction::CopyValue(dec),
    })
}

fn parse_prefixed_u64(s: &str) -> Option<u64> {
    if let Some(h) = s.strip_prefix("0x") {
        u64::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix("0b") {
        u64::from_str_radix(b, 2).ok()
    } else if let Some(o) = s.strip_prefix("0o") {
        u64::from_str_radix(o, 8).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

fn format_all_bases(val: u64) -> Vec<String> {
    vec![
        format!("Decimal: {val}"),
        format!("Hex:     0x{val:X}"),
        format!("Binary:  0b{val:b}"),
        format!("Octal:   0o{val:o}"),
    ]
}

/// Generates an RFC 4122 UUIDv4 using `/dev/urandom` (with a monotonic/PID fallback).
pub fn generate_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes))
        .is_ok();
    if !filled {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u128;
        let seq = UUID_FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed) as u128;
        let mut state = nanos ^ (pid << 64) ^ (seq.wrapping_mul(0x9e37_79b9_7f4a_7c15)) ^ 0x9e37_79b9_7f4a_7c15_u128;
        for chunk in bytes.chunks_mut(8) {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            chunk.copy_from_slice(&(state as u64).to_le_bytes());
        }
    }
    // RFC 4122 version 4 and variant 10xx
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

fn eval_uuid(input: &str) -> Option<SearchResult> {
    let lower = input.to_ascii_lowercase();
    if !matches!(lower.as_str(), "uuid" | "uuid4" | "guid") {
        return None;
    }
    let id = generate_uuid_v4();
    Some(SearchResult {
        title: id.clone(),
        subtitle: "Generated RFC 4122 UUIDv4 · Enter to copy".to_string(),
        category: ResultCategory::Calculator,
        score: 20_300,
        path: None,
        preview_swatch: None,
        detail_heading: "UUIDv4".to_string(),
        detail_lines: vec![
            id.clone(),
            id.to_ascii_uppercase(),
        ],
        badges: vec!["UUID".to_string()],
        action: ResultAction::CopyValue(id),
    })
}

/// Converts Unix epoch seconds into exact UTC `(year, month, day, hour, min, sec)`
/// using Howard Hinnant's civil-from-days algorithm (handles leap years accurately).
pub fn unix_secs_to_utc_iso(secs: i64) -> String {
    let clamped = secs.clamp(MIN_ISO_SECS, MAX_ISO_SECS);
    let days = clamped.div_euclid(86_400);
    let rem = clamped.rem_euclid(86_400);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn eval_timestamp(input: &str) -> Option<SearchResult> {
    let lower = input.to_ascii_lowercase();
    if matches!(lower.as_str(), "now" | "epoch" | "timestamp" | "iso") {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let iso = unix_secs_to_utc_iso(secs);
        let copy_val = if lower == "epoch" || lower == "timestamp" {
            secs.to_string()
        } else {
            iso.clone()
        };
        return Some(SearchResult {
            title: if lower == "epoch" || lower == "timestamp" {
                secs.to_string()
            } else {
                iso.clone()
            },
            subtitle: format!("UTC: {iso} · Unix: {secs}"),
            category: ResultCategory::Calculator,
            score: 20_200,
            path: None,
            preview_swatch: None,
            detail_heading: iso.clone(),
            detail_lines: vec![
                format!("ISO-8601 (UTC): {iso}"),
                format!("Unix seconds:   {secs}"),
                format!("Unix millis:    {}", secs.saturating_mul(1000)),
            ],
            badges: vec!["Timestamp".to_string()],
            action: ResultAction::CopyValue(copy_val),
        });
    }

    // 9..=13 digit numeric Unix timestamp (seconds or milliseconds)
    if (9..=13).contains(&input.len()) && input.chars().all(|c| c.is_ascii_digit()) {
        let raw = input.parse::<i64>().ok()?;
        let (secs, unit) = if input.len() >= 12 {
            (raw / 1000, "ms")
        } else {
            (raw, "s")
        };
        let iso = unix_secs_to_utc_iso(secs);
        return Some(SearchResult {
            title: iso.clone(),
            subtitle: format!("Unix ({unit}) {raw} -> UTC"),
            category: ResultCategory::Calculator,
            score: 20_100,
            path: None,
            preview_swatch: None,
            detail_heading: iso.clone(),
            detail_lines: vec![
                format!("ISO-8601 (UTC): {iso}"),
                format!("Unix seconds:   {secs}"),
            ],
            badges: vec!["Timestamp".to_string()],
            action: ResultAction::CopyValue(iso),
        });
    }
    None
}

fn eval_shell_command(input: &str) -> Option<SearchResult> {
    let cmd = input.strip_prefix('>')?.trim();
    if cmd.is_empty() {
        return None;
    }
    Some(SearchResult {
        title: format!("Run: {cmd}"),
        subtitle: "Execute command in a new Terminal window".to_string(),
        category: ResultCategory::Actions,
        score: 22_000,
        path: None,
        preview_swatch: None,
        detail_heading: format!("$ {cmd}"),
        detail_lines: vec![
            "Opens /boot/system/apps/Terminal and runs this command.".to_string(),
        ],
        badges: vec!["Terminal".to_string()],
        action: ResultAction::ShellCommand(cmd.to_string()),
    })
}

/// RFC 3986 percent-encoding for URL query strings.
pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn eval_web_search(input: &str) -> Option<SearchResult> {
    let (prefix, rest) = input.split_once(' ')?;
    let query = rest.trim();
    if query.is_empty() {
        return None;
    }
    let encoded = percent_encode(query);
    let (label, url, badge) = match prefix.to_ascii_lowercase().as_str() {
        "web" | "g" | "ddg" | "?" => (
            format!("Search Web for \"{query}\""),
            format!("https://duckduckgo.com/?q={encoded}"),
            "Web",
        ),
        "gh" | "github" => (
            format!("Search GitHub for \"{query}\""),
            format!("https://github.com/search?q={encoded}"),
            "GitHub",
        ),
        "haiku" | "docs" => (
            format!("Search Haiku API Docs for \"{query}\""),
            format!("https://www.haiku-os.org/docs/api/search.php?query={encoded}"),
            "Docs",
        ),
        _ => return None,
    };

    Some(SearchResult {
        title: label.clone(),
        subtitle: url.clone(),
        category: ResultCategory::Actions,
        score: 21_500,
        path: None,
        preview_swatch: None,
        detail_heading: label,
        detail_lines: vec![
            "Opens in WebPositive:".to_string(),
            url.clone(),
        ],
        badges: vec![badge.to_string()],
        action: ResultAction::OpenUrl(url),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_rgb_colors_with_live_swatch() {
        let p = DevToolsProvider;
        let hex_hits = p.search("#336698", 5);
        assert_eq!(hex_hits.len(), 1);
        assert_eq!(hex_hits[0].preview_swatch, Some(0x336698));
        assert_eq!(
            hex_hits[0].action,
            ResultAction::CopyValue("{51, 102, 152, 255}".to_string())
        );

        let short_hits = p.search("#f0a", 5);
        assert_eq!(short_hits[0].preview_swatch, Some(0xff00aa));

        let rgb_hits = p.search("rgb(51, 102, 152)", 5);
        assert_eq!(rgb_hits[0].preview_swatch, Some(0x336698));
        assert_eq!(
            rgb_hits[0].action,
            ResultAction::CopyValue("#336698".to_string())
        );
        assert!(parse_color_query("rgb(300, 0, 0)").is_none());
    }

    #[test]
    fn converts_hex_binary_octal_and_explicit_bases() {
        let p = DevToolsProvider;
        let h = p.search("0xff", 5);
        assert_eq!(h[0].action, ResultAction::CopyValue("255".to_string()));

        let b = p.search("0b101010", 5);
        assert_eq!(b[0].action, ResultAction::CopyValue("42".to_string()));

        let to_hex = p.search("255 to hex", 5);
        assert_eq!(to_hex[0].action, ResultAction::CopyValue("0xFF".to_string()));

        let to_bin = p.search("10 to bin", 5);
        assert_eq!(to_bin[0].action, ResultAction::CopyValue("0b1010".to_string()));
    }

    #[test]
    fn generates_valid_uuid_v4_and_converts_utc_epochs() {
        let id = generate_uuid_v4();
        assert_eq!(id.len(), 36);
        assert_eq!(id.chars().nth(14), Some('4'));
        assert!(matches!(id.chars().nth(19), Some('8' | '9' | 'a' | 'b')));

        assert_eq!(unix_secs_to_utc_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(unix_secs_to_utc_iso(1_709_164_800), "2024-02-29T00:00:00Z"); // leap day
        assert_eq!(unix_secs_to_utc_iso(1_766_677_200), "2025-12-25T15:40:00Z");
        assert_eq!(unix_secs_to_utc_iso(i64::MIN), "0001-01-01T00:00:00Z");
        assert_eq!(unix_secs_to_utc_iso(i64::MAX), "9999-12-31T23:59:59Z");

        let p = DevToolsProvider;
        let ts_hits = p.search("1766677200", 5);
        assert_eq!(
            ts_hits[0].action,
            ResultAction::CopyValue("2025-12-25T15:40:00Z".to_string())
        );
        let ms_hits = p.search("1766677200000", 5);
        assert_eq!(
            ms_hits[0].action,
            ResultAction::CopyValue("2025-12-25T15:40:00Z".to_string())
        );
    }

    #[test]
    fn handles_shell_prefix_and_percent_encoded_web_searches() {
        let p = DevToolsProvider;
        let sh = p.search("> uname -a", 5);
        assert_eq!(
            sh[0].action,
            ResultAction::ShellCommand("uname -a".to_string())
        );

        let web = p.search("web renku os & haiku", 5);
        assert_eq!(
            web[0].action,
            ResultAction::OpenUrl("https://duckduckgo.com/?q=renku+os+%26+haiku".to_string())
        );

        let qmark = p.search("? haiku", 5);
        assert_eq!(
            qmark[0].action,
            ResultAction::OpenUrl("https://duckduckgo.com/?q=haiku".to_string())
        );

        let gh = p.search("gh renku-gpui", 5);
        assert_eq!(
            gh[0].action,
            ResultAction::OpenUrl("https://github.com/search?q=renku-gpui".to_string())
        );

        let docs = p.search("haiku BWindow", 5);
        assert_eq!(
            docs[0].action,
            ResultAction::OpenUrl(
                "https://www.haiku-os.org/docs/api/search.php?query=BWindow".to_string()
            )
        );
    }
}
