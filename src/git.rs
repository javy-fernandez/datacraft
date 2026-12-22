//! What Git says of the workspace's folders: the branch and the files that changed. It is asked
//! through the installed `git`, so what it shows is what the command line would.

use crate::i18n::tr;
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
    /// The workspace's folders in it, from the root.
    within: Vec<PathBuf>,
    /// The branch, or the start of the commit when it is not on one.
    pub head: String,
    pub on_branch: bool,
    /// The last commit; empty before the first one.
    pub commit: String,
    /// The branch is linked to one on a server.
    pub upstream: bool,
    /// Commits to push and to pull.
    pub ahead: u32,
    pub behind: u32,
    /// The changed files of the workspace's folders.
    pub changes: BTreeMap<PathBuf, Change>,
    /// Where a renamed file was before.
    renamed: BTreeMap<PathBuf, PathBuf>,
    /// Those with a changed file somewhere in them.
    folders: HashSet<PathBuf>,
    /// Why Git could not say.
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Branch {
    /// With the server's name before it, if it is of one.
    pub name: String,
    pub remote: bool,
    /// The one it is linked to on a server.
    pub upstream: String,
    pub ahead: u32,
    pub behind: u32,
    pub current: bool,
}

#[derive(Debug, Default)]
pub struct Branches {
    pub all: Vec<Branch>,
    /// The names of the last ones used here, without the current one.
    pub recent: Vec<String>,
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
                        Some(("branch.oid", "(initial)")) => {}
                        Some(("branch.oid", id)) => repo.commit = id.to_owned(),
                        Some(("branch.upstream", _)) => repo.upstream = true,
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
                    let before = lines.next();
                    let path = path(8);
                    if let (Some(path), Some(before)) = (path, before)
                        && rest.starts_with('R')
                    {
                        let before = repo.root.join(before);
                        repo.renamed.insert(repo.root.join(path), before);
                    }
                    (path, of_letters(rest))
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
            repo.head = repo.commit.chars().take(8).collect();
        }
        repo
    }
}

/// The two letters of an entry: what is staged, and what is not.
fn of_letters(entry: &str) -> Change {
    let mut letters = entry.chars();
    match (letters.next(), letters.next()) {
        (_, Some('D')) | (Some('D'), _) => Change::Deleted,
        // A copy is another file too.
        (Some('A' | 'C'), _) | (_, Some('A' | 'C')) => Change::Added,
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
    let repos = roots.into_iter();
    repos.map(|(root, w)| status(root, w, false)).collect()
}

/// `each`: the files of a folder that is not in Git, one by one.
fn status(root: &Path, within: Vec<PathBuf>, each: bool) -> Option<Repo> {
    let mut command = git(root);
    command.args(["status", "--porcelain=v2", "--branch", "-z"]);
    if each {
        command.arg("--untracked-files=all");
    }
    command.arg("--");
    for folder in &within {
        // Not a pattern, whatever its name has.
        let mut path = std::ffi::OsString::from(":(top,literal)");
        path.push(folder);
        command.arg(path);
    }
    let mut repo = match command.output() {
        Ok(output) => {
            let mut repo = Repo::parse(root.to_owned(), &output.stdout);
            if !output.status.success() {
                repo.error = Some(said(&output));
            }
            repo
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => Repo {
            root: root.to_owned(),
            error: Some(e.to_string()),
            ..Default::default()
        },
    };
    repo.within = within;
    Some(repo)
}

/// Why it did not work: a hook may say it on either.
fn said(output: &std::process::Output) -> String {
    let text = |bytes| String::from_utf8_lossy(bytes).trim().to_owned();
    let texts = [text(&output.stderr), text(&output.stdout)];
    let texts: Vec<_> = texts.into_iter().filter(|t| !t.is_empty()).collect();
    if texts.is_empty() {
        return output.status.to_string();
    }
    texts.join("\n")
}

impl Repo {
    /// Asks again, with every file that is not in Git.
    pub fn every_file(&self) -> Option<Self> {
        status(&self.root, self.within.clone(), true)
    }

    /// The file as it is in the last commit; empty when it is not there.
    pub fn committed(&self, path: &Path) -> Result<Vec<u8>, String> {
        let before = self.renamed.get(path).map_or(path, |p| p);
        if self.changes.get(path) == Some(&Change::Untracked) {
            return Ok(Vec::new());
        }
        let mut command = git(&self.root);
        command.args(["ls-tree", "-z", "--object-only", "HEAD", "--"]);
        let output = command.arg(self.name(before)).output();
        let output = output.map_err(|e| e.to_string())?;
        let id = String::from_utf8_lossy(&output.stdout);
        let id = id.trim_matches('\0');
        if id.is_empty() {
            return Ok(Vec::new()); // New, or nothing was committed yet.
        }
        let mut command = git(&self.root);
        let output = command.args(["cat-file", "blob", id]).output();
        let output = output.map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(said(&output));
        }
        Ok(output.stdout)
    }

    /// As Git writes it, from the root.
    fn name(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.root).unwrap_or(path);
        let name = path.to_string_lossy();
        if cfg!(windows) {
            name.replace('\\', "/")
        } else {
            name.into_owned()
        }
    }

    /// Commits these files as they are on the disk, and nothing else, even if it is staged.
    /// `amend`: together with the last commit, in its place. Gives the start of the commit.
    pub fn commit(&self, paths: &[PathBuf], message: &str, amend: bool) -> Result<String, String> {
        let new: Vec<_> = (paths.iter())
            .filter(|p| self.changes.get(*p) == Some(&Change::Untracked))
            .map(|p| self.name(p))
            .collect();
        let mut names: Vec<_> = paths.iter().map(|p| self.name(p)).collect();
        // Of a renamed file, that it is no longer where it was.
        let before = paths.iter().filter_map(|p| self.renamed.get(p));
        names.extend(before.map(|p| self.name(p)));
        if !new.is_empty() {
            self.with_names(&["add", "--intent-to-add"], &new)?;
        }
        let message = format!("--message={message}");
        // `--only` is what leaves the rest of what is staged as it is.
        let mut args = vec!["commit", "--quiet", "--only", &message];
        if amend {
            args.push("--amend");
        }
        let done = if names.is_empty() {
            self.run(&args).map(|_| ()) // Only another message.
        } else {
            self.with_names(&args, &names)
        };
        if let Err(e) = done {
            if !new.is_empty() {
                // Not in Git, as before. The files stay.
                let _ = self.with_names(&["rm", "--cached", "--quiet", "--force"], &new);
            }
            return Err(e);
        }
        self.run(&["rev-parse", "--short", "HEAD"])
    }

    /// Whether there is something in the last commit to bring a file back to.
    pub fn can_roll_back(&self, path: &Path) -> bool {
        let change = self.changes.get(path);
        change.is_some_and(|c| !matches!(c, Change::Untracked | Change::Conflict))
    }

    /// Brings files back to the last commit; what changed in them is lost. New ones are only
    /// taken out of Git, and stay on the disk.
    pub fn roll_back(&self, paths: &[PathBuf]) -> Result<(), String> {
        let paths = paths.iter().filter(|p| self.can_roll_back(p));
        let (new, old): (Vec<_>, Vec<_>) =
            paths.partition(|p| self.changes.get(*p) == Some(&Change::Added));
        let mut names: Vec<_> = old.iter().map(|p| self.name(p)).collect();
        // A renamed file goes back to where it was.
        let before = old.iter().filter_map(|p| self.renamed.get(*p));
        names.extend(before.map(|p| self.name(p)));
        if !names.is_empty() {
            let args = ["restore", "--source=HEAD", "--staged", "--worktree"];
            self.with_names(&args, &names)?;
        }
        let names: Vec<_> = new.iter().map(|p| self.name(p)).collect();
        if !names.is_empty() {
            self.with_names(&["rm", "--cached", "--quiet", "--force"], &names)?;
        }
        Ok(())
    }

    /// What the last commit says.
    pub fn last_message(&self) -> Result<String, String> {
        self.run(&["log", "-1", "--format=%B"])
    }

    /// Sends the branch to its server, never over what is there. A new one is linked to the
    /// server's branch of the same name.
    pub fn push(&self) -> Result<(), String> {
        if self.upstream {
            return self.run(&["push", "--quiet"]).map(|_| ());
        }
        let remotes = self.run(&["remote"])?;
        let mut names = remotes.lines();
        let first = names
            .next()
            .ok_or_else(|| tr("The repository has no remote"))?;
        let remote = names.find(|r| *r == "origin").unwrap_or(first);
        let args = ["push", "--quiet", "--set-upstream", remote, "HEAD"];
        self.run(&args).map(|_| ())
    }

    /// Asks the servers for their branches, without changing any here.
    pub fn fetch(&self) -> Result<(), String> {
        self.run(&["fetch", "--quiet", "--all"]).map(|_| ())
    }

    /// Brings the branch to where it is on the server, if nothing was committed here meanwhile:
    /// joining the two may need more than a click.
    pub fn update(&self) -> Result<(), String> {
        self.run(&["pull", "--quiet", "--ff-only"]).map(|_| ())
    }

    /// The branches here and on the servers.
    pub fn branches(&self) -> Result<Branches, String> {
        let mut command = git(&self.root);
        // Its words are read below.
        command.env("LC_ALL", "C");
        command.args(["for-each-ref", "refs/heads", "refs/remotes"]);
        command.arg(
            "--format=%(refname)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(symref)",
        );
        let output = command.output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(said(&output));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let all: Vec<Branch> = text.lines().filter_map(|l| self.branch(l)).collect();
        // "checkout: moving from one to other", the last one first.
        let log = self.run(&["log", "--walk-reflogs", "--format=%gs", "-n", "300", "HEAD"]);
        let mut recent: Vec<String> = Vec::new();
        for line in log.unwrap_or_default().lines() {
            let moved = line.strip_prefix("checkout: moving from ");
            let Some((from, _)) = moved.and_then(|l| l.split_once(" to ")) else {
                continue;
            };
            let known = all
                .iter()
                .any(|b| !b.remote && !b.current && b.name == from);
            if known && !recent.iter().any(|r| r == from) {
                recent.push(from.to_owned());
                if recent.len() == 5 {
                    break;
                }
            }
        }
        Ok(Branches { all, recent })
    }

    /// A branch from its line of `git for-each-ref`.
    fn branch(&self, line: &str) -> Option<Branch> {
        let mut fields = line.split('\0');
        let name = fields.next()?;
        let (upstream, track) = (fields.next()?, fields.next()?);
        if !fields.next()?.is_empty() {
            return None; // Another name of a branch, as origin/HEAD.
        }
        let local = name.strip_prefix("refs/heads/");
        let count = |what: &str| {
            let counts = track.split(", ").find_map(|t| t.strip_prefix(what));
            counts.and_then(|n| n.trim().parse().ok()).unwrap_or(0)
        };
        Some(Branch {
            name: local.or(name.strip_prefix("refs/remotes/"))?.to_owned(),
            remote: local.is_none(),
            upstream: upstream.to_owned(),
            ahead: count("ahead"),
            behind: count("behind"),
            current: self.on_branch && local == Some(&self.head),
        })
    }

    /// Changes to a branch; to one of a server, through the one here with its name. The changes
    /// not committed come along, and if they cannot, nothing is changed. Gives its name.
    pub fn switch(&self, branch: &Branch) -> Result<String, String> {
        let mut name = branch.name.as_str();
        if branch.remote {
            let remotes = self.run(&["remote"])?;
            let inside = |r: &str| branch.name.strip_prefix(r)?.strip_prefix('/');
            name = remotes.lines().find_map(inside).unwrap_or(name);
            let here = format!("refs/heads/{name}");
            if self
                .run(&["show-ref", "--verify", "--quiet", &here])
                .is_err()
            {
                let args = [
                    "switch",
                    "--quiet",
                    "--track",
                    "--create",
                    name,
                    &branch.name,
                ];
                return self.run(&args).map(|_| name.to_owned());
            }
        }
        self.run(&["switch", "--quiet", "--no-guess", name])?;
        Ok(name.to_owned())
    }

    /// Makes a branch from where it is now, and changes to it.
    pub fn create_branch(&self, name: &str) -> Result<(), String> {
        self.run(&["switch", "--quiet", "--create", name])
            .map(|_| ())
    }

    /// Runs `git` and gives what it says.
    fn run(&self, args: &[&str]) -> Result<String, String> {
        let output = git(&self.root).args(args).output();
        let output = output.map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(said(&output));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    /// Runs `git` on files, given apart: there may be more than a command line can have.
    fn with_names(&self, args: &[&str], names: &[String]) -> Result<(), String> {
        use std::io::Write as _;
        let mut command = git(&self.root);
        command.arg("--literal-pathspecs").args(args);
        command.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        command.stdin(Stdio::piped());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let input = child.stdin.take();
        // It reads all the names before it says anything.
        let written = input.map_or(Ok(()), |mut i| i.write_all(names.join("\0").as_bytes()));
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(said(&output));
        }
        written.map_err(|e| e.to_string())
    }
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

    #[test]
    fn only_the_files_asked_for_are_committed() {
        let dir = std::env::temp_dir().join(format!("datacraft-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("new")).unwrap();
        run(&dir, &["init", "-q", "-b", "main"]);
        run(&dir, &["config", "user.name", "Test"]);
        run(&dir, &["config", "user.email", "test@example.com"]);
        run(&dir, &["config", "commit.gpgsign", "false"]);
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        let at = |name: &str| dir.join(name);
        let every = || {
            let repo = read(std::slice::from_ref(&dir)).unwrap().remove(0);
            repo.every_file().unwrap()
        };
        write("a.sql", "1");
        write("*.sql", "1");
        // The first commit, of one of the two.
        assert_eq!(every().committed(&at("a.sql")), Ok(Vec::new()));
        every().commit(&[at("*.sql")], "# first", false).unwrap();
        assert_eq!(every().change(&at("*.sql")), None);
        assert_eq!(every().change(&at("a.sql")), Some(Change::Untracked));
        every().commit(&[at("a.sql")], "second", false).unwrap();

        write("a.sql", "2");
        write("staged.sql", "s");
        run(&dir, &["add", "staged.sql"]);
        run(&dir, &["mv", "*.sql", "ț.sql"]);
        write("new/one.sql", "1");
        write("new/two.sql", "2");
        let repo = every();
        assert_eq!(repo.changes.len(), 5);
        assert_eq!(repo.committed(&at("a.sql")), Ok(b"1".to_vec()));
        assert_eq!(repo.committed(&at("ț.sql")), Ok(b"1".to_vec()));
        assert_eq!(repo.committed(&at("staged.sql")), Ok(Vec::new()));
        // One that cannot be done changes nothing.
        let one = [at("new/one.sql")];
        assert!(repo.commit(&one, "", false).is_err());
        assert_eq!(every().changes, repo.changes);

        let id = repo
            .commit(&[at("new/one.sql"), at("ț.sql")], "third\n\nmore", false)
            .unwrap();
        assert!(!id.is_empty());
        let left = every().changes;
        let expected = [
            (at("a.sql"), Change::Modified),
            (at("new/two.sql"), Change::Untracked),
            (at("staged.sql"), Change::Added),
        ];
        assert_eq!(left, BTreeMap::from(expected));

        // With the last commit, and then only its message.
        repo.commit(&[at("new/two.sql")], "fourth", true).unwrap();
        every().commit(&[], "fifth", true).unwrap();
        let repo = every();
        assert_eq!(repo.last_message(), Ok("fifth".into()));
        assert_eq!(repo.run(&["rev-list", "--count", "HEAD"]), Ok("3".into()));
        let left = repo.changes;
        assert_eq!(left.len(), 2);

        std::fs::remove_file(at("ț.sql")).unwrap();
        let repo = every();
        assert_eq!(repo.change(&at("ț.sql")), Some(Change::Deleted));
        repo.commit(&[at("ț.sql")], "gone", false).unwrap();
        assert_eq!(every().changes, left);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_go_back_to_the_last_commit() {
        let dir = std::env::temp_dir().join(format!("datacraft-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "-q", "-b", "main"]);
        let at = |name: &str| dir.join(name);
        let write = |name: &str, text: &str| std::fs::write(at(name), text).unwrap();
        let text = |name: &str| std::fs::read_to_string(at(name)).ok();
        for name in ["changed.sql", "gone.sql", "before.sql", "other.sql"] {
            write(name, name);
        }
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-q", "-m", "first"]);
        for name in ["changed.sql", "other.sql"] {
            write(name, "2");
        }
        std::fs::remove_file(at("gone.sql")).unwrap();
        run(&dir, &["mv", "before.sql", "after.sql"]);
        write("staged.sql", "new");
        write("lost.sql", "new");
        run(&dir, &["add", "staged.sql", "lost.sql", "changed.sql"]);
        std::fs::remove_file(at("lost.sql")).unwrap();
        write("mine.sql", "new");
        let every = || {
            let repo = read(std::slice::from_ref(&dir)).unwrap().remove(0);
            repo.every_file().unwrap()
        };
        let repo = every();
        let mut all: Vec<_> = repo.changes.keys().cloned().collect();
        all.retain(|p| *p != at("other.sql"));
        assert_eq!(all.len(), 6);
        repo.roll_back(&all).unwrap();
        assert_eq!(text("changed.sql").as_deref(), Some("changed.sql"));
        assert_eq!(text("gone.sql").as_deref(), Some("gone.sql"));
        assert_eq!(text("before.sql").as_deref(), Some("before.sql"));
        assert_eq!(text("after.sql"), None);
        assert_eq!(text("staged.sql").as_deref(), Some("new"));
        assert_eq!(text("mine.sql").as_deref(), Some("new"));
        let expected = [
            (at("mine.sql"), Change::Untracked),
            (at("other.sql"), Change::Modified),
            (at("staged.sql"), Change::Untracked),
        ];
        assert_eq!(every().changes, BTreeMap::from(expected));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_branch_is_pushed_and_linked() {
        let dir = std::env::temp_dir().join(format!("datacraft-git-{}", uuid::Uuid::new_v4()));
        let (server, work) = (dir.join("server"), dir.join("work"));
        std::fs::create_dir_all(&server).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        run(&server, &["init", "-q", "--bare"]);
        run(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("a.sql"), "1").unwrap();
        run(&work, &["add", "."]);
        run(&work, &["commit", "-q", "-m", "first"]);
        let repo = || read(std::slice::from_ref(&work)).unwrap().remove(0);
        assert!(repo().push().is_err(), "there is nowhere to push");
        run(&work, &["remote", "add", "origin", "../server"]);
        repo().push().unwrap();
        assert!(repo().upstream);
        run(&work, &["commit", "-q", "--allow-empty", "-m", "second"]);
        assert_eq!(repo().ahead, 1);
        repo().push().unwrap();
        assert_eq!(repo().ahead, 0);
        // Another copy sends one more, and the first is brought up to it.
        let other = dir.join("other");
        run(&dir, &["clone", "-q", "-b", "main", "server", "other"]);
        run(&other, &["switch", "-q", "-c", "feat/ț"]);
        run(&other, &["push", "-q", "origin", "feat/ț"]);
        run(&other, &["switch", "-q", "main"]);
        run(&other, &["commit", "-q", "--allow-empty", "-m", "third"]);
        run(&other, &["push", "-q"]);
        repo().fetch().unwrap();
        assert_eq!(repo().behind, 1);
        let branches = repo().branches().unwrap();
        let names: Vec<_> = branches.all.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["main", "origin/feat/ț", "origin/main"]);
        let main = &branches.all[0];
        assert!(main.current && main.behind == 1 && main.upstream == "origin/main");
        repo().update().unwrap();
        assert_eq!(repo().behind, 0);
        assert_eq!(repo().switch(&branches.all[1]), Ok("feat/ț".into()));
        assert!(repo().upstream);
        assert_eq!(repo().branches().unwrap().recent, ["main"]);
        // The one of the server is the one here.
        assert_eq!(repo().switch(&branches.all[2]), Ok("main".into()));
        assert_eq!(repo().head, "main");
        // A change that would be lost keeps the branch.
        repo().create_branch("other").unwrap();
        std::fs::write(work.join("a.sql"), "2").unwrap();
        run(&work, &["commit", "-q", "-a", "-m", "change"]);
        std::fs::write(work.join("a.sql"), "3").unwrap();
        assert!(repo().switch(&branches.all[0]).is_err());
        assert_eq!(repo().head, "other");
        run(&work, &["checkout", "-q", "--", "a.sql"]);
        repo().switch(&branches.all[0]).unwrap();
        // What is on the server is not replaced.
        run(
            &work,
            &["commit", "-q", "--amend", "--allow-empty", "-m", "other"],
        );
        assert!(repo().push().is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
