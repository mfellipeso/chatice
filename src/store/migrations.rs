//! Schema migrations (goose-style): `migrations/NN-name/{up,down}.sql`, embedded in the binary.
//! The applied version lives in SQLite's `user_version`.

use include_dir::{Dir, include_dir};
use rusqlite::Connection;
use rusqlite_migration::{Migrations, SchemaVersion};
use std::path::{Path, PathBuf};

static DIR: Dir = include_dir!("$CARGO_MANIFEST_DIR/migrations");

pub fn all() -> Migrations<'static> {
    Migrations::from_directory(&DIR).expect("migrations directory is malformed")
}

/// (applied version, latest version)
pub fn status(c: &Connection) -> Result<(usize, usize), String> {
    let applied = match all().current_version(c).map_err(|e| e.to_string())? {
        SchemaVersion::NoneSet => 0,
        SchemaVersion::Inside(v) | SchemaVersion::Outside(v) => v.get(),
    };
    Ok((applied, DIR.dirs().count()))
}

pub fn up(c: &mut Connection) -> Result<usize, String> {
    all().to_latest(c).map_err(|e| e.to_string())?;
    Ok(status(c)?.0)
}

/// Rolls back the newest applied migration; returns the new version.
pub fn down(c: &mut Connection) -> Result<usize, String> {
    let (applied, _) = status(c)?;
    if applied == 0 {
        return Err("nothing to roll back".into());
    }
    all()
        .to_version(c, applied - 1)
        .map_err(|e| e.to_string())?;
    Ok(applied - 1)
}

/// Creates `dir/NN-name/{up,down}.sql` with the next number; returns the new directory.
pub fn create(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let slug: String = name
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    if slug.is_empty() {
        return Err("migration name is empty".into());
    }
    let last = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .split('-')
                .next()?
                .parse::<usize>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    let path = dir.join(format!("{:02}-{slug}", last + 1));
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    std::fs::write(path.join("up.sql"), "-- Forward migration.\n").map_err(|e| e.to_string())?;
    std::fs::write(path.join("down.sql"), "-- Undo of up.sql.\n").map_err(|e| e.to_string())?;
    Ok(path)
}

/// A fresh, fully migrated in-memory connection for tests.
#[cfg(test)]
pub fn test_conn() -> Connection {
    let mut c = Connection::open_in_memory().unwrap();
    up(&mut c).unwrap();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_valid() {
        all().validate().unwrap();
    }

    #[test]
    fn up_down_roundtrip() {
        let mut c = Connection::open_in_memory().unwrap();
        let (applied, latest) = status(&c).unwrap();
        assert_eq!(applied, 0);
        assert!(latest >= 1);
        assert_eq!(up(&mut c).unwrap(), latest);
        assert_eq!(status(&c).unwrap(), (latest, latest));
        for v in (0..latest).rev() {
            assert_eq!(down(&mut c).unwrap(), v);
        }
        let tables: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0, "down migrations drop everything");
        assert!(down(&mut c).is_err(), "nothing left to roll back");
        assert_eq!(up(&mut c).unwrap(), latest);
    }

    #[test]
    fn create_numbers_the_next_migration() {
        let dir = std::env::temp_dir().join(format!("chatice-migrations-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("01-initial")).unwrap();
        std::fs::create_dir_all(dir.join("09-other")).unwrap();
        let path = create(&dir, "Add Budget Table").unwrap();
        assert_eq!(path.file_name().unwrap(), "10-add_budget_table");
        assert!(path.join("up.sql").exists());
        assert!(path.join("down.sql").exists());
        assert!(create(&dir, "  ").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
