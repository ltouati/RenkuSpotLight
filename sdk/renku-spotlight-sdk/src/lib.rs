// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Zero-dependency SDK for creating runtime capability plugins for RenkuSpotLight.
//!
//! Install compiled plugin binaries into:
//! `/boot/home/config/non-packaged/add-ons/RenkuSpotLight/`
//!
//! # Example
//! ```rust,no_run
//! use renku_spotlight_sdk::{CapabilityItem, CapabilityPlugin, run_plugin};
//!
//! struct HelloPlugin;
//!
//! impl CapabilityPlugin for HelloPlugin {
//!     fn search(&self, query: &str) -> Vec<CapabilityItem> {
//!         if query.eq_ignore_ascii_case("hello") {
//!             vec![CapabilityItem::copy("Hello RenkuOS!", "Sample SDK capability", "Hello RenkuOS!")]
//!         } else {
//!             Vec::new()
//!         }
//!     }
//! }
//!
//! fn main() {
//!     run_plugin(HelloPlugin);
//! }
//! ```

#[derive(Debug, Clone)]
pub struct CapabilityItem {
    pub title: String,
    pub subtitle: String,
    pub score: u32,
    pub badges: Vec<String>,
    pub detail_lines: Vec<String>,
    pub open_path: Option<String>,
    pub copy_value: Option<String>,
}

impl CapabilityItem {
    pub fn open_path(title: impl Into<String>, subtitle: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            score: 7500,
            badges: vec!["Plugin".to_string()],
            detail_lines: Vec::new(),
            open_path: Some(path.into()),
            copy_value: None,
        }
    }

    pub fn copy(title: impl Into<String>, subtitle: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            score: 7500,
            badges: vec!["Plugin".to_string()],
            detail_lines: Vec::new(),
            open_path: None,
            copy_value: Some(value.into()),
        }
    }

    pub fn to_json_line(&self) -> String {
        let mut out = String::from("{");
        out.push_str(&format!("\"title\":{},", json_str(&self.title)));
        out.push_str(&format!("\"subtitle\":{},", json_str(&self.subtitle)));
        out.push_str(&format!("\"score\":{},", self.score));
        out.push_str("\"badges\":[");
        for (i, b) in self.badges.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_str(b));
        }
        out.push_str("],\"detail_lines\":[");
        for (i, l) in self.detail_lines.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_str(l));
        }
        out.push(']');
        if let Some(ref p) = self.open_path {
            out.push_str(&format!(",\"open_path\":{}", json_str(p)));
        }
        if let Some(ref c) = self.copy_value {
            out.push_str(&format!(",\"copy_value\":{}", json_str(c)));
        }
        out.push('}');
        out
    }
}

pub trait CapabilityPlugin {
    fn search(&self, query: &str) -> Vec<CapabilityItem>;
}

pub fn run_plugin<P: CapabilityPlugin>(plugin: P) {
    let args: Vec<String> = std::env::args().collect();
    let mut query = String::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--query" && i + 1 < args.len() {
            query = args[i + 1].clone();
            break;
        }
        i += 1;
    }
    for item in plugin.search(&query) {
        println!("{}", item.to_json_line());
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
