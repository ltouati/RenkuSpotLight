// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Pure-Rust inline calculator and binary/SI unit converter for RenkuOS Spotlight.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalcResult {
    pub expression: String,
    pub formatted: String,
}

/// Hard upper bound on calculator input length (bytes) and parser recursion
/// depth so deeply nested pastes (`((((...` or `----...`) cannot overflow the UI stack.
const MAX_CALC_INPUT_BYTES: usize = 512;
const MAX_PARSER_DEPTH: usize = 64;

pub fn evaluate(input: &str) -> Option<CalcResult> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CALC_INPUT_BYTES {
        return None;
    }

    if let Some(conv) = try_unit_conversion(trimmed) {
        return Some(conv);
    }

    // Require at least one digit and one operator (or parentheses) so plain words
    // and bare numbers like "42" don't hijack normal searches unless they are expressions.
    let has_digit = trimmed.chars().any(|c| c.is_ascii_digit());
    let has_op = trimmed
        .chars()
        .any(|c| matches!(c, '+' | '-' | '*' | '/' | '(' | ')'));
    if !has_digit || !has_op {
        return None;
    }

    let tokens = tokenize(trimmed)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        depth: 0,
    };
    let value = parser.parse_expr()?;
    if parser.pos != parser.tokens.len() || !value.is_finite() {
        return None;
    }

    Some(CalcResult {
        expression: trimmed.to_string(),
        formatted: format_number(value),
    })
}

fn try_unit_conversion(input: &str) -> Option<CalcResult> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    // Forms: "<num> <unit>" or "<num> <unit> to|in <target_unit>"
    let (val_str, from_unit, to_unit) = match parts.as_slice() {
        [v, u] => (*v, *u, None),
        [v, u, kw, target] if kw.eq_ignore_ascii_case("to") || kw.eq_ignore_ascii_case("in") => {
            (*v, *u, Some(*target))
        }
        _ => return None,
    };

    let val: f64 = val_str.parse().ok()?;
    if !val.is_finite() {
        return None;
    }

    // Binary / byte units
    if let Some((from_mult, from_canonical)) = byte_unit(from_unit) {
        let bytes = val * from_mult;
        let (target_mult, target_canonical) = match to_unit {
            Some(t) => byte_unit(t)?,
            None => (1.0, "bytes"),
        };
        let converted = bytes / target_mult;
        if !converted.is_finite() {
            return None;
        }
        let formatted = format!(
            "{} {} -> {} {}",
            format_number(val),
            from_canonical,
            format_number(converted),
            target_canonical
        );
        return Some(CalcResult {
            expression: input.to_string(),
            formatted,
        });
    }

    // Length & temperature conversions
    let from_low = from_unit.to_ascii_lowercase();
    let to_low = to_unit.map(|s| s.to_ascii_lowercase());
    match (from_low.as_str(), to_low.as_deref()) {
        ("km", None | Some("mi")) => {
            let mi = val * 0.621_371;
            if !mi.is_finite() {
                return None;
            }
            return Some(CalcResult {
                expression: input.to_string(),
                formatted: format!("{} km -> {} mi", format_number(val), format_number(mi)),
            });
        }
        ("mi", None | Some("km")) => {
            let km = val * 1.609_344;
            if !km.is_finite() {
                return None;
            }
            return Some(CalcResult {
                expression: input.to_string(),
                formatted: format!("{} mi -> {} km", format_number(val), format_number(km)),
            });
        }
        ("c", Some("f")) => {
            let f = val * 9.0 / 5.0 + 32.0;
            if !f.is_finite() {
                return None;
            }
            return Some(CalcResult {
                expression: input.to_string(),
                formatted: format!("{} C -> {} F", format_number(val), format_number(f)),
            });
        }
        ("f", Some("c")) => {
            let c = (val - 32.0) * 5.0 / 9.0;
            if !c.is_finite() {
                return None;
            }
            return Some(CalcResult {
                expression: input.to_string(),
                formatted: format!("{} F -> {} C", format_number(val), format_number(c)),
            });
        }
        _ => {}
    }

    None
}

fn byte_unit(unit: &str) -> Option<(f64, &'static str)> {
    match unit.to_ascii_lowercase().as_str() {
        "b" | "byte" | "bytes" => Some((1.0, "bytes")),
        "kb" => Some((1_000.0, "KB")),
        "mb" => Some((1_000_000.0, "MB")),
        "gb" => Some((1_000_000_000.0, "GB")),
        "kib" => Some((1_024.0, "KiB")),
        "mib" => Some((1_048_576.0, "MiB")),
        "gib" => Some((1_073_741_824.0, "GiB")),
        "tib" => Some((1_099_511_627_776.0, "TiB")),
        _ => None,
    }
}

pub fn format_number(val: f64) -> String {
    if !val.is_finite() {
        return String::new();
    }
    if (val.fract()).abs() < 1e-9 && val.abs() < 1e15 {
        format_with_commas(val.round() as i64)
    } else if val.abs() >= 1e15 {
        format!("{val:.4e}")
    } else {
        let s = format!("{:.4}", val);
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if let Some((int_part, frac_part)) = trimmed.split_once('.')
            && let Ok(int_val) = int_part.parse::<i64>()
        {
            return format!("{}.{}", format_with_commas(int_val), frac_part);
        }
        trimmed.to_string()
    }
}

fn format_with_commas(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if neg {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[derive(Debug, Clone, Copy)]
enum Token {
    Num(f64),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
}

fn tokenize(s: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            ' ' | '\t' => i += 1,
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            '/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '0'..='9' | '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let num_str: String = chars[start..i].iter().collect();
                let val: f64 = num_str.parse().ok()?;
                tokens.push(Token::Num(val));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Plus => {
                    self.pos += 1;
                    lhs += self.parse_term()?;
                }
                Token::Minus => {
                    self.pos += 1;
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Star => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                Token::Slash => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs.abs() < f64::EPSILON {
                        return None;
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        if self.depth >= MAX_PARSER_DEPTH {
            return None;
        }
        match self.peek()? {
            Token::Minus => {
                self.pos += 1;
                self.depth += 1;
                let res = self.parse_unary().map(|v| -v);
                self.depth -= 1;
                res
            }
            Token::Plus => {
                self.pos += 1;
                self.depth += 1;
                let res = self.parse_unary();
                self.depth -= 1;
                res
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        if self.depth >= MAX_PARSER_DEPTH {
            return None;
        }
        match self.peek()? {
            Token::Num(v) => {
                self.pos += 1;
                Some(v)
            }
            Token::LParen => {
                self.pos += 1;
                self.depth += 1;
                let inner = self.parse_expr();
                self.depth -= 1;
                let inner = inner?;
                match self.peek()? {
                    Token::RParen => {
                        self.pos += 1;
                        Some(inner)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_arithmetic_with_precedence_and_parentheses() {
        let r1 = evaluate("2 + 3 * 4").expect("basic precedence");
        assert_eq!(r1.formatted, "14");

        let r2 = evaluate("(2 + 3) * 4").expect("parentheses");
        assert_eq!(r2.formatted, "20");

        let r3 = evaluate("100 / 4 - 5").expect("div and sub");
        assert_eq!(r3.formatted, "20");
    }

    #[test]
    fn converts_binary_byte_units() {
        let r = evaluate("128 MiB").expect("MiB conversion");
        assert_eq!(r.formatted, "128 MiB -> 134,217,728 bytes");

        let r2 = evaluate("2 GiB to MiB").expect("GiB to MiB");
        assert_eq!(r2.formatted, "2 GiB -> 2,048 MiB");
    }

    #[test]
    fn ignores_plain_words() {
        assert_eq!(evaluate("venus"), None);
        assert_eq!(evaluate("MediaPlayer"), None);
    }

    #[test]
    fn rejects_deep_recursion_oversized_input_and_non_finite_unit_conversions() {
        let deep_parens = format!("{}1{}", "(".repeat(200), ")".repeat(200));
        assert_eq!(evaluate(&deep_parens), None);

        let huge_parens = format!("{}1{}", "(".repeat(20_000), ")".repeat(20_000));
        assert_eq!(evaluate(&huge_parens), None);

        let deep_unary = format!("{}1", "-".repeat(128));
        assert_eq!(evaluate(&deep_unary), None);

        assert_eq!(evaluate("1e308 TiB"), None);
        assert_eq!(evaluate("1.5e308 mi to km"), None);
        assert_eq!(evaluate("1e308 c to f"), None);
        let huge_finite = evaluate("1e308 km to mi").expect("finite km->mi conversion");
        assert!(huge_finite.formatted.len() < 48, "got {}", huge_finite.formatted);
    }
}
