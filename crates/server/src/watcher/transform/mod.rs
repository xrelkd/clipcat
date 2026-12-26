mod error;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use clipcat_base::ClipboardContent;
use regex::Regex;
use serde::{Deserialize, Serialize};

pub use self::error::Error;

impl TextTransformer {
    /// # Errors
    pub fn try_from_rules(rules: &[TransformRule]) -> Result<Self, Error> {
        let mut compiled = Vec::with_capacity(rules.len());
        for rule in rules {
            let rule = match rule {
                TransformRule::Trim => CompiledRule::Trim,
                TransformRule::NormalizeLineEndings => CompiledRule::NormalizeLineEndings,
                TransformRule::StripUrlTrackingParams { denylist } => {
                    CompiledRule::StripUrlTrackingParams {
                        denylist: UrlTrackingDenylist::new(denylist),
                    }
                }
                TransformRule::ReplaceRegex { pattern, replacement } => {
                    let pattern = Regex::new(pattern)
                        .map_err(|source| Error::ParseRegex { pattern: pattern.clone(), source })?;
                    CompiledRule::ReplaceRegex { pattern, replacement: replacement.clone() }
                }
            };
            compiled.push(rule);
        }
        Ok(Self { rules: compiled })
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool { self.rules.is_empty() }

    #[must_use]
    pub fn apply(&self, content: ClipboardContent) -> ClipboardContent {
        if self.rules.is_empty() {
            return content;
        }
        match content {
            ClipboardContent::Plaintext(text) => {
                ClipboardContent::Plaintext(self.apply_to_text(text))
            }
            content @ ClipboardContent::Image { .. } => content,
        }
    }

    #[must_use]
    pub fn apply_to_text(&self, mut text: String) -> String {
        for rule in &self.rules {
            text = apply_rule(rule, &text);
        }
        text
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TransformRule {
    #[default]
    Trim,
    NormalizeLineEndings,
    StripUrlTrackingParams {
        #[serde(default = "default_url_tracking_denylist")]
        denylist: Vec<String>,
    },
    ReplaceRegex {
        pattern: String,
        #[serde(default)]
        replacement: String,
    },
}

#[must_use]
fn default_url_tracking_denylist() -> Vec<String> {
    [
        "utm_*", "fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "igshid", "yclid",
        "_hsenc", "_hsmi", "vero_id", "wickedid",
    ]
    .into_iter()
    .map(ToOwned::to_owned)
    .collect()
}

#[derive(Clone, Debug)]
pub struct TextTransformer {
    rules: Vec<CompiledRule>,
}

#[derive(Clone, Debug)]
enum CompiledRule {
    Trim,
    NormalizeLineEndings,
    StripUrlTrackingParams { denylist: UrlTrackingDenylist },
    ReplaceRegex { pattern: Regex, replacement: String },
}

#[derive(Clone, Debug)]
struct UrlTrackingDenylist {
    exact: BTreeSet<String>,
    prefixes: Vec<String>,
}

impl UrlTrackingDenylist {
    fn new(items: &[String]) -> Self {
        let mut exact = BTreeSet::new();
        let mut prefixes = Vec::new();
        for item in items {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let lower = item.to_ascii_lowercase();
            if let Some(prefix) = lower.strip_suffix('*') {
                if !prefix.is_empty() {
                    prefixes.push(prefix.to_owned());
                }
            } else {
                let _ = exact.insert(lower);
            }
        }
        prefixes.sort();
        prefixes.dedup();
        Self { exact, prefixes }
    }

    fn matches(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        if self.exact.contains(&lower) {
            return true;
        }
        self.prefixes.iter().any(|prefix| lower.starts_with(prefix))
    }
}

fn apply_rule(rule: &CompiledRule, text: &str) -> String {
    match rule {
        CompiledRule::Trim => text.trim().to_owned(),
        CompiledRule::NormalizeLineEndings => normalize_line_endings(text),
        CompiledRule::StripUrlTrackingParams { denylist } => {
            strip_url_tracking_params(text, denylist)
        }
        CompiledRule::ReplaceRegex { pattern, replacement } => {
            pattern.replace_all(text, replacement.as_str()).into_owned()
        }
    }
}

fn normalize_line_endings(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if matches!(chars.peek(), Some('\n')) {
                    let _ = chars.next();
                }
                out.push('\n');
            }
            _ => out.push(ch),
        }
    }
    out
}

fn strip_url_tracking_params(text: &str, denylist: &UrlTrackingDenylist) -> String {
    let Some((before_query, query_and_after)) = text.split_once('?') else {
        return text.to_owned();
    };
    if !is_http_url_prefix(before_query) {
        return text.to_owned();
    }

    let (query, fragment) = match query_and_after.split_once('#') {
        Some((query, fragment)) => (query, Some(fragment)),
        None => (query_and_after, None),
    };

    if query.is_empty() {
        return text.to_owned();
    }

    let mut kept = Vec::new();
    let mut changed = false;
    for part in query.split('&') {
        if part.is_empty() {
            changed = true;
            continue;
        }
        let name = part.split_once('=').map_or(part, |(name, _)| name);
        if denylist.matches(name) {
            changed = true;
        } else {
            kept.push(part);
        }
    }

    if !changed {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len());
    out.push_str(before_query);
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

fn is_http_url_prefix(prefix: &str) -> bool {
    let Some(rest) = prefix
        .strip_prefix("https://")
        .or_else(|| prefix.strip_prefix("http://"))
        .or_else(|| prefix.strip_prefix("HTTPS://"))
        .or_else(|| prefix.strip_prefix("HTTP://"))
    else {
        return false;
    };
    !rest.is_empty()
}
