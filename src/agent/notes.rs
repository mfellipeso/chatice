//! Notes: long-term knowledge, one markdown file per topic. The memory file stays a short
//! index that links to them as [[slug]].

use schemars::JsonSchema;
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const MAX_CHARS: usize = 8000;

#[derive(Deserialize, JsonSchema)]
pub struct NoteList {}

#[derive(Deserialize, JsonSchema)]
pub struct NoteRead {
    /// Note name: lowercase letters, digits and dashes (e.g. "recurring-bills").
    pub slug: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct NoteWrite {
    /// Note name: lowercase letters, digits and dashes (e.g. "recurring-bills").
    pub slug: String,
    /// The complete note (markdown, first line a "# Title"). Replaces the note; empty deletes it.
    pub content: String,
}

fn path(dir: &Path, slug: &str) -> Result<PathBuf, String> {
    let valid = !slug.is_empty()
        && slug.len() <= 64
        && !slug.starts_with('-')
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        return Err(format!(
            "invalid note slug {slug:?}: use lowercase letters, digits and dashes"
        ));
    }
    Ok(dir.join(format!("{slug}.md")))
}

pub fn read(dir: &Path, slug: &str) -> Result<String, String> {
    std::fs::read_to_string(path(dir, slug)?)
        .map_err(|_| format!("no note named {slug:?}; use note_list to see the notes"))
}

/// Replaces a note; empty content deletes it.
pub fn write(dir: &Path, slug: &str, content: &str) -> Result<(), String> {
    let p = path(dir, slug)?;
    if content.trim().is_empty() {
        return match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("cannot delete note: {e}"))
            }
            _ => Ok(()),
        };
    }
    if content.chars().count() > MAX_CHARS {
        return Err(format!(
            "note too long (max {MAX_CHARS} chars): split it into smaller topics"
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create notes dir: {e}"))?;
    std::fs::write(p, content).map_err(|e| format!("cannot write note: {e}"))
}

/// Every note as (slug, first line), sorted by slug.
pub fn list(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("cannot list notes: {e}")),
    };
    let mut notes: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| {
            let slug = e.file_name().to_str()?.strip_suffix(".md")?.to_string();
            let title = read(dir, &slug)
                .ok()?
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            Some((slug, title))
        })
        .collect();
    notes.sort();
    Ok(notes)
}

/// [[slug]] links in `text` that do not point to an existing note.
pub fn missing_links<'a>(dir: &Path, text: &'a str) -> Vec<&'a str> {
    text.split("[[")
        .skip(1)
        .filter_map(|s| s.split_once("]]").map(|(slug, _)| slug))
        .filter(|slug| path(dir, slug).map_or(true, |p| !p.exists()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("chatice-notes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn write_read_list_and_delete() {
        let d = dir("crud");
        assert!(list(&d).unwrap().is_empty());
        write(&d, "market", "# Market names\nAssai is the big market").unwrap();
        write(&d, "bills", "# Recurring bills\nInternet: Bob").unwrap();
        assert_eq!(
            read(&d, "market").unwrap(),
            "# Market names\nAssai is the big market"
        );
        assert_eq!(
            list(&d).unwrap(),
            vec![
                ("bills".to_string(), "# Recurring bills".to_string()),
                ("market".to_string(), "# Market names".to_string())
            ]
        );
        write(&d, "market", "").unwrap();
        assert!(read(&d, "market").unwrap_err().contains("note_list"));
        assert_eq!(list(&d).unwrap().len(), 1);
    }

    #[test]
    fn slugs_cannot_escape_the_directory() {
        let d = dir("slug");
        for bad in ["../x", "a/b", "", "Big", "-x", "a b", &"x".repeat(65)] {
            assert!(write(&d, bad, "x").is_err(), "{bad}");
            assert!(read(&d, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn oversized_notes_are_rejected() {
        let d = dir("size");
        assert!(
            write(&d, "big", &"x".repeat(MAX_CHARS + 1))
                .unwrap_err()
                .contains("split")
        );
    }

    #[test]
    fn finds_dangling_links() {
        let d = dir("links");
        write(&d, "market", "x").unwrap();
        assert!(missing_links(&d, "- see [[market]]").is_empty());
        assert_eq!(
            missing_links(&d, "[[market]] and [[gone]] and [[../x]]"),
            vec!["gone", "../x"]
        );
    }
}
