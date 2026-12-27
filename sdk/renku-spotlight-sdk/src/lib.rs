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

#![forbid(unsafe_code)]

use std::fmt::Write;

#[derive(Debug, Clone)]
pub struct CapabilityItem {
    pub title: String,
    pub subtitle: String,
    pub score: u32,
    pub badges: Vec<String>,
    pub detail_lines: Vec<String>,
    pub open_path: Option<String>,
    pub copy_value: Option<String>,
    pub execute_action: Option<String>,
}

impl CapabilityItem {
    pub fn open_path(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        path: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            score: 7500,
            badges: vec!["Plugin".to_string()],
            detail_lines: Vec::new(),
            open_path: Some(path.into()),
            copy_value: None,
            execute_action: None,
        }
    }

    pub fn copy(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            score: 7500,
            badges: vec!["Plugin".to_string()],
            detail_lines: Vec::new(),
            open_path: None,
            copy_value: Some(value.into()),
            execute_action: None,
        }
    }

    pub fn execute(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        action_id: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            score: 7500,
            badges: vec!["Plugin".to_string()],
            detail_lines: Vec::new(),
            open_path: None,
            copy_value: None,
            execute_action: Some(action_id.into()),
        }
    }

    pub fn to_json_line(&self) -> String {
        let mut out = String::with_capacity(
            self.title.len() + self.subtitle.len() + 96,
        );
        out.push_str("{\"title\":");
        push_json_str(&mut out, &self.title);
        out.push_str(",\"subtitle\":");
        push_json_str(&mut out, &self.subtitle);
        let _ = write!(out, ",\"score\":{},\"badges\":[", self.score);
        for (i, b) in self.badges.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_json_str(&mut out, b);
        }
        out.push_str("],\"detail_lines\":[");
        for (i, l) in self.detail_lines.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_json_str(&mut out, l);
        }
        out.push(']');
        if let Some(ref p) = self.open_path {
            out.push_str(",\"open_path\":");
            push_json_str(&mut out, p);
        }
        if let Some(ref c) = self.copy_value {
            out.push_str(",\"copy_value\":");
            push_json_str(&mut out, c);
        }
        if let Some(ref act) = self.execute_action {
            out.push_str(",\"execute_action\":");
            push_json_str(&mut out, act);
        }
        out.push('}');
        out
    }
}

pub trait CapabilityPlugin {
    fn search(&self, query: &str) -> Vec<CapabilityItem>;

    /// Executes a custom `action_id` returned via `CapabilityItem::execute(...)`.
    /// Returns optional status feedback shown in Spotlight's preview banner.
    fn execute(&self, action_id: &str) -> Result<String, String> {
        Err(format!("unsupported action: {action_id}"))
    }
}

/// Dispatches CLI arguments (`--query <text>` or `--execute <action_id>`)
/// against `plugin` and returns output lines or an error message.
pub fn dispatch_plugin<P: CapabilityPlugin>(
    plugin: &P,
    args: &[String],
) -> Result<Vec<String>, String> {
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--execute" && i + 1 < args.len() {
            let msg = plugin.execute(&args[i + 1])?;
            return Ok(if msg.is_empty() {
                Vec::new()
            } else {
                vec![msg]
            });
        }
        if args[i] == "--query" && i + 1 < args.len() {
            let lines = plugin
                .search(&args[i + 1])
                .into_iter()
                .map(|item| item.to_json_line())
                .collect();
            return Ok(lines);
        }
        i += 1;
    }
    Ok(plugin
        .search("")
        .into_iter()
        .map(|item| item.to_json_line())
        .collect())
}

pub fn run_plugin<P: CapabilityPlugin>(plugin: P) {
    let args: Vec<String> = std::env::args().collect();
    match dispatch_plugin(&plugin, &args) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
        }
        Err(err) => {
            eprintln!("{err}");
            drop(plugin);
            std::process::exit(1);
        }
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestPlugin;

    impl CapabilityPlugin for TestPlugin {
        fn search(&self, query: &str) -> Vec<CapabilityItem> {
            if query == "greet" {
                vec![CapabilityItem::execute(
                    "Greet",
                    "Run custom action",
                    "say-hi",
                )]
            } else {
                Vec::new()
            }
        }

        fn execute(&self, action_id: &str) -> Result<String, String> {
            match action_id {
                "say-hi" => Ok("Hello from plugin!".to_string()),
                other => Err(format!("unknown action: {other}")),
            }
        }
    }

    #[test]
    fn serializes_execute_action_and_dispatches_plugin_commands() {
        let item = CapabilityItem::execute("Greet", "Run custom action", "say-hi");
        let json = item.to_json_line();
        assert!(json.contains("\"execute_action\":\"say-hi\""));

        let out = dispatch_plugin(
            &TestPlugin,
            &["plugin".into(), "--execute".into(), "say-hi".into()],
        );
        assert_eq!(out, Ok(vec!["Hello from plugin!".to_string()]));

        let err = dispatch_plugin(
            &TestPlugin,
            &["plugin".into(), "--execute".into(), "bad".into()],
        );
        assert!(err.is_err());

        let hits = dispatch_plugin(
            &TestPlugin,
            &["plugin".into(), "--query".into(), "greet".into()],
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].contains("\"execute_action\":\"say-hi\""));
    }

    #[test]
    fn escapes_rfc8259_control_chars_without_data_loss() {
        let item = CapabilityItem::copy("a\x00b\x07c\x1fd", "sub\"\\line\nnext", "val");
        let json = item.to_json_line();
        assert!(json.contains("\"title\":\"a\\u0000b\\u0007c\\u001fd\""));
        assert!(json.contains("\"subtitle\":\"sub\\\"\\\\line\\nnext\""));
    }
}
