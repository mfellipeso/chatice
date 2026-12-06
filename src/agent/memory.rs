//! Long-term memory: a markdown file the agent reads and rewrites to learn over time.

use schemars::JsonSchema;
use serde::Deserialize;
use std::path::Path;

/// Keeps the file small enough to always fit in the system prompt.
pub const MAX_CHARS: usize = 2000;

#[derive(Deserialize, JsonSchema)]
pub struct MemoryWrite {
    /// The complete new memory file (markdown). Replaces the previous content.
    pub content: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct MemoryRead {}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

pub fn write(path: &Path, content: &str) -> Result<(), String> {
    if content.chars().count() > MAX_CHARS {
        return Err(format!(
            "memory too long (max {MAX_CHARS} chars): condense it, keep only what still matters"
        ));
    }
    std::fs::write(path, content).map_err(|e| format!("cannot write memory: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("chatice-memory-{}-{name}.md", std::process::id()))
    }

    #[test]
    fn missing_file_reads_as_empty() {
        assert_eq!(read(&tmp("missing")), "");
    }

    #[test]
    fn write_replaces_content() {
        let p = tmp("replace");
        write(&p, "first").unwrap();
        write(&p, "second").unwrap();
        assert_eq!(read(&p), "second");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn oversized_write_is_rejected_and_keeps_old_content() {
        let p = tmp("oversized");
        write(&p, "keep").unwrap();
        let err = write(&p, &"x".repeat(MAX_CHARS + 1)).unwrap_err();
        assert!(err.contains("too long"));
        assert_eq!(read(&p), "keep");
        std::fs::remove_file(p).unwrap();
    }
}
