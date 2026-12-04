//! File and folder names derived from what a person typed.

use std::collections::HashMap;
use std::fmt::{Display, Write as _};

/// The longest slug, in characters.
const MAX_SLUG_CHARS: usize = 50;

/// Lower-case letters and digits of `text` joined by single hyphens, so it is
/// safe as part of a file name: no separators, no dots, no spaces, no control
/// characters. Falls back to `fallback` when nothing usable is left.
pub fn slug(text: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut pending_hyphen = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if pending_hyphen && !out.is_empty() {
                out.push('-');
            }
            pending_hyphen = false;
            out.extend(ch.to_lowercase());
        } else {
            pending_hyphen = true;
        }
    }
    let shortened: String = out.chars().take(MAX_SLUG_CHARS).collect();
    let trimmed = shortened.trim_end_matches('-');
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The last eight characters of an identifier's text: the random part of a
/// time-ordered UUID, so it tells records apart.
pub fn short_id(id: &impl Display) -> String {
    let text = id.to_string();
    let skip = text.chars().count().saturating_sub(8);
    text.chars().skip(skip).collect()
}

/// A folder name for each `(key, name)` pair. A name shared by several keys
/// gets each key's short id added to it, so the result does not depend on the
/// order of the input and stays the same when unrelated items are added.
pub fn folder_names<K: Copy + Eq + std::hash::Hash + Display>(
    items: &[(K, String)],
) -> HashMap<K, String> {
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for (_, name) in items {
        *uses.entry(name.as_str()).or_default() += 1;
    }
    items
        .iter()
        .map(|(key, name)| {
            let shared = uses.get(name.as_str()).copied().unwrap_or(0) > 1;
            let full = if shared {
                format!("{name}-{}", short_id(key))
            } else {
                name.clone()
            };
            (*key, full)
        })
        .collect()
}

/// Percent-encodes a relative path for use as a Markdown link destination.
/// `/` is kept; everything but ASCII letters, digits and `-._~` is encoded.
pub fn link_path(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The link from the file at `from` to the file at `to` (both relative to the
/// export folder), percent-encoded.
pub fn relative_link(from: &str, to: &str) -> String {
    let from_dirs: Vec<&str> = from.split('/').collect();
    let from_dirs = &from_dirs[..from_dirs.len().saturating_sub(1)];
    let to_parts: Vec<&str> = to.split('/').collect();
    let common = from_dirs
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<&str> = vec![".."; from_dirs.len() - common];
    parts.extend(&to_parts[common..]);
    link_path(&parts.join("/"))
}

/// Backslash-escapes the characters that would make `text` format itself,
/// link somewhere or insert markup when read as Markdown, and flattens line
/// breaks. Used for titles and names that are shown in Markdown the export
/// writes itself (a person's own Markdown bodies are left exactly as typed).
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '&' | '~' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// `text` as a double-quoted front-matter value. JSON strings are valid YAML
/// double-quoted scalars, so one escaping routine serves both formats.
pub fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}
