//! What Git says of the workspace's folders: the branch and the files that changed. It is asked
//! through the installed `git`, so what it shows is what the command line would.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Modified,
    Added,
    Deleted,
    /// Changed on both sides of a merge.
    Conflict,
    /// Not in Git. A folder stands for everything in it.
    Untracked,
}

/// A repository with folders of the workspace in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repo {
    pub root: PathBuf,
    /// The branch, or the start of the commit when it is not on one.
    pub head: String,
    pub on_branch: bool,
    /// Commits to push and to pull.
    pub ahead: u32,
    pub behind: u32,
    /// The changed files of the workspace's folders.
    pub changes: BTreeMap<PathBuf, Change>,
    /// Those with a changed file somewhere in them.
    folders: HashSet<PathBuf>,
    /// Why Git could not say.
    pub error: Option<String>,
}

impl Repo {
    /// How a file changed, or what is in a folder.
    pub fn change(&self, path: &Path) -> Option<Change> {
        if let Some(change) = self.changes.get(path) {
            return Some(*change);
        }
        if self.folders.contains(path) {
            return Some(Change::Modified);
        }
        let mut above = path.ancestors().skip(1);
        let mut above = above.by_ref().take_while(|a| a.starts_with(&self.root));
        above
            .any(|a| self.changes.get(a) == Some(&Change::Untracked))
            .then_some(Change::Untracked)
    }

    /// Reads what `git status --porcelain=v2 --branch -z` says.
    fn parse(root: PathBuf, status: &[u8]) -> Self {
        let mut repo = Self {
            root,
            ..Default::default()
        };
        let mut commit = String::new();
        let status = String::from_utf8_lossy(status);
        let mut lines = status.split('\0');
        while let Some(line) = lines.next() {
            let Some((kind, rest)) = line.split_once(' ') else {
                continue;
            };
            // The path comes last, after a fixed number of fields: it may have spaces.
            let path = |fields: usize| rest.splitn(fields + 1, ' ').nth(fields);
            let (path, change) = match kind {
                "#" => {
                    match rest.split_once(' ') {
                        Some(("branch.oid", id)) => commit = id.chars().take(8).collect(),
                        Some(("branch.head", "(detached)")) => {}
                        Some(("branch.head", name)) => {
                            repo.head = name.to_owned();
                            repo.on_branch = true;
                        }
                        Some(("branch.ab", counts)) => {
                            let mut counts = counts.split(' ').map(|n| n[1..].parse().unwrap_or(0));
                            repo.ahead = counts.next().unwrap_or(0);
                            repo.behind = counts.next().unwrap_or(0);
                        }
                        _ => {}
                    }
                    continue;
                }
                "1" => (path(7), of_letters(rest)),
                "2" => {
                    lines.next(); // Where it was before.
                    (path(8), of_letters(rest))
                }
                "u" => (path(9), Change::Conflict),
                "?" => (Some(rest), Change::Untracked),
                _ => continue,
            };
            if let Some(path) = path {
                let path = repo.root.join(path.trim_end_matches('/'));
                let above = path.ancestors().skip(1);
                let above = above.take_while(|a| a.starts_with(&repo.root));
                repo.folders.extend(above.map(Path::to_owned));
                repo.changes.insert(path, change);
            }
        }
        if !repo.on_branch {
            repo.head = commit;
        }
        repo
    }
}

/// The two letters of an entry: what is staged, and what is not.
fn of_letters(entry: &str) -> Change {
    let mut letters = entry.chars();
    match (letters.next(), letters.next()) {
        (_, Some('D')) | (Some('D'), _) => Change::Deleted,
        (Some('A'), _) | (_, Some('A')) => Change::Added,
        _ => Change::Modified,
    }
}

/// Runs `git` in a repository, without a window or a question.
fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    // `core.fsmonitor` may name a program to run, and opening a folder must not run its own.
    command.arg("-C").arg(root);
    command.args(["-c", "core.fsmonitor=false"]);
    // Somebody else's index would be locked while they commit.
    command.env("GIT_OPTIONAL_LOCKS", "0");
    command.env("GIT_TERMINAL_PROMPT", "0");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
        command.env_remove(name);
    }
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// The repository a folder is in, without running anything.
fn root_of(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|f| f.join(".git").exists())
}

/// The repositories of these folders, in their order. It may take long: not for the thread that
/// paints. `None`: there is no `git` to ask.
pub fn read(folders: &[PathBuf]) -> Option<Vec<Repo>> {
    let mut roots: Vec<(&Path, Vec<PathBuf>)> = Vec::new();
    for folder in folders {
        let Some(root) = root_of(folder) else {
            continue;
        };
        let within = folder.strip_prefix(root).unwrap_or(Path::new(""));
        match roots.iter_mut().find(|(r, _)| *r == root) {
            Some((_, all)) => all.push(within.to_owned()),
            None => roots.push((root, vec![within.to_owned()])),
        }
    }
    let repos = roots.into_iter().map(|(root, within)| {
        let mut command = git(root);
        command.args(["status", "--porcelain=v2", "--branch", "-z", "--"]);
        for folder in within {
            // Not a pattern, whatever its name has.
            let mut path = std::ffi::OsString::from(":(top,literal)");
            path.push(folder);
            command.arg(path);
        }
        let output = match command.output() {
            Ok(output) => output,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                return Some(Repo {
                    root: root.to_owned(),
                    error: Some(e.to_string()),
                    ..Default::default()
                });
            }
        };
        let mut repo = Repo::parse(root.to_owned(), &output.stdout);
        if !output.status.success() {
            repo.error = Some(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        Some(repo)
    });
    repos.collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Runs `git` in a test's folder, away from the settings of who runs it.
    pub fn run(root: &Path, args: &[&str]) {
        let mut command = git(root);
        command.env("GIT_CONFIG_GLOBAL", root.join("none"));
        command.args(["-c", "user.name=Test", "-c", "user.email=test@example.com"]);
        let output = command.args(args).output().unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {error}");
    }

    #[test]
    fn the_status_is_read() {
        let status = "# branch.oid 1234567890abcdef\0# branch.head feat/a b\0\
            # branch.upstream origin/x\0# branch.ab +2 -13\0\
            1 .M N... 100644 100644 100644 aa bb dir/with space.sql\0\
            1 A. N... 000000 100644 100644 00 bb new.sql\0\
            1 .D N... 100644 100644 000000 aa aa gone.sql\0\
            2 R. N... 100644 100644 100644 aa aa R100 to.sql\0from.sql\0\
            u UU N... 100644 100644 100644 100644 aa bb cc both.sql\0\
            ? drafts/\0";
        let root = PathBuf::from("/repo");
        let repo = Repo::parse(root.clone(), status.as_bytes());
        assert_eq!((repo.head.as_str(), repo.on_branch), ("feat/a b", true));
        assert_eq!((repo.ahead, repo.behind), (2, 13));
        let change = |path: &str| repo.change(&root.join(path));
        assert_eq!(change("dir/with space.sql"), Some(Change::Modified));
        assert_eq!(change("dir"), Some(Change::Modified));
        assert_eq!(change("dir/other.sql"), None);
        assert_eq!(change("new.sql"), Some(Change::Added));
        assert_eq!(change("gone.sql"), Some(Change::Deleted));
        assert_eq!(change("to.sql"), Some(Change::Modified));
        assert_eq!(change("from.sql"), None);
        assert_eq!(change("both.sql"), Some(Change::Conflict));
        assert_eq!(change("drafts/deep/a.sql"), Some(Change::Untracked));
        assert_eq!(repo.changes.len(), 6);

        let status = b"# branch.oid 1234567890abcdef\0# branch.head (detached)\0";
        let repo = Repo::parse(root, status);
        assert_eq!((repo.head.as_str(), repo.on_branch), ("12345678", false));
    }

    #[test]
    fn a_real_repository_is_asked() {
        let dir = std::env::temp_dir().join(format!("datacraft-git-{}", uuid::Uuid::new_v4()));
        let folder = dir.join("sql [1]");
        std::fs::create_dir_all(&folder).unwrap();
        run(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(folder.join("a.sql"), "1").unwrap();
        std::fs::write(dir.join("outside.sql"), "1").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-q", "-m", "first"]);
        let read = |folders: &[PathBuf]| read(folders).unwrap();
        let repos = read(&[folder.clone(), std::env::temp_dir()]);
        assert_eq!(repos.len(), 1);
        assert_eq!(
            (repos[0].head.as_str(), repos[0].changes.len()),
            ("main", 0)
        );

        std::fs::write(folder.join("a.sql"), "22").unwrap();
        std::fs::write(folder.join("ț.sql"), "").unwrap();
        std::fs::write(dir.join("outside.sql"), "22").unwrap();
        let repo = read(std::slice::from_ref(&folder)).remove(0);
        assert_eq!(repo.changes.len(), 2, "only what is in the folder");
        assert_eq!(repo.change(&folder.join("a.sql")), Some(Change::Modified));
        assert_eq!(repo.change(&folder.join("ț.sql")), Some(Change::Untracked));
        let both = read(&[folder, dir.clone()]);
        assert_eq!((both.len(), both[0].changes.len()), (1, 3));

        std::fs::write(dir.join(".git/HEAD"), "broken").unwrap();
        assert!(read(std::slice::from_ref(&dir))[0].error.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
