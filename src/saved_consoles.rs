//! Consoles kept on disk (#92): each SQL console is a `.sql` file, saved while typing, under
//! `<data dir>/consoles/<data source id>/<title>.sql`. Closing its tab keeps the file; the
//! Database Explorer lists them under each data source. A console opened from (or saved as) a
//! `.sql` elsewhere is linked to that file instead, and saved there.

use crate::worker::ConnId;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The file a console is saved to.
#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleFile {
    pub path: PathBuf,
    /// In DataCraft's consoles folder (moved and renamed with the console), not the user's file.
    pub managed: bool,
    /// Hash of the text last written or read, to save only changes.
    pub saved: u64,
    /// Another program changed it while the tab had changes too: neither is written over the
    /// other until the user chooses.
    pub conflict: bool,
}

/// A console file listed in the Database Explorer.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedConsole {
    pub conn: ConnId,
    pub name: String,
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
}

pub fn root() -> PathBuf {
    crate::config::data_dir().join("consoles")
}

/// The folder of a data source's consoles (`none` for consoles without one).
pub fn dir(conn: Option<ConnId>) -> PathBuf {
    root().join(conn.map_or_else(|| "none".to_string(), |c| c.to_string()))
}

pub fn text_hash(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// A title as a file name: no path separators or characters Windows refuses.
pub fn file_stem(title: &str) -> String {
    let stem: String = title
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let stem = stem.trim_start_matches('.').trim_end_matches(['.', ' ']);
    if stem.is_empty() {
        "console".into()
    } else {
        stem.into()
    }
}

/// A free `<title>.sql` in `dir` (`<title> (2).sql`, … when taken); `current` counts as free.
pub fn free_path(dir: &Path, title: &str, current: Option<&Path>) -> PathBuf {
    let stem = file_stem(title);
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{stem}.sql")
        } else {
            format!("{stem} ({n}).sql")
        };
        let path = dir.join(name);
        if !path.exists() || current == Some(path.as_path()) {
            return path;
        }
        n += 1;
    }
}

/// Writes `text` to `path`, creating its folder.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

/// Moves a console file, creating the target folder.
pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(from, to)
}

/// The saved consoles of every data source, newest first within each.
pub fn list() -> BTreeMap<ConnId, Vec<SavedConsole>> {
    let mut all: BTreeMap<ConnId, Vec<SavedConsole>> = BTreeMap::new();
    for entry in std::fs::read_dir(root()).into_iter().flatten().flatten() {
        let Some(conn) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<ConnId>().ok())
        else {
            continue;
        };
        let mut consoles: Vec<SavedConsole> = std::fs::read_dir(entry.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                if path.extension().is_none_or(|e| e != "sql") || !path.is_file() {
                    return None;
                }
                Some(SavedConsole {
                    conn,
                    name: path.file_stem()?.to_string_lossy().into_owned(),
                    modified: file.metadata().ok().and_then(|m| m.modified().ok()),
                    path,
                })
            })
            .collect();
        consoles.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        if !consoles.is_empty() {
            all.insert(conn, consoles);
        }
    }
    all
}

/// Copies DataGrip's consoles of `data source name → connection` into DataCraft's folders.
/// Returns how many were copied; a console already there with the same text is skipped.
pub fn import(consoles: &[(ConnId, PathBuf)]) -> std::io::Result<usize> {
    let mut copied = 0;
    for (conn, source) in consoles {
        let text = std::fs::read_to_string(source)?;
        let title = source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = dir(Some(*conn));
        let same = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t == text));
        if same || text.trim().is_empty() {
            continue;
        }
        write(&free_path(&dir, &title, None), &text)?;
        copied += 1;
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe_and_unique() {
        assert_eq!(file_stem("a/b:c?"), "a_b_c_");
        assert_eq!(file_stem("  ..hidden. "), "hidden");
        assert_eq!(file_stem(""), "console");
        let dir = std::env::temp_dir().join(format!("datacraft-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = free_path(&dir, "report", None);
        assert_eq!(first, dir.join("report.sql"));
        std::fs::write(&first, "x").unwrap();
        assert_eq!(free_path(&dir, "report", None), dir.join("report (2).sql"));
        assert_eq!(free_path(&dir, "report", Some(&first)), first);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
