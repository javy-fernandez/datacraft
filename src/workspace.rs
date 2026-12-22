//! Workspaces: separate sets of tabs and dashboards, each with its own choice of connections.
//!
//! The connections themselves stay in one place (`connections.json` and the keychain), and a
//! workspace holds only their ids, so the same one can be in several. In the data folder:
//! `workspaces.json` lists the workspaces, `workspaces/<id>/` has the tabs (`state.json`) and
//! the dashboards of each, and `settings.json` the settings they share.

use anyhow::Context as _;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// The workspace that gets everything there was before workspaces existed.
pub const FIRST: u64 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: u64,
    pub name: String,
    /// The ids of its connections, in the explorer's order.
    #[serde(default)]
    pub connections: Vec<u64>,
    /// The folders of its files. The first is the project's, which opens the workspace.
    #[serde(default)]
    pub folders: Vec<PathBuf>,
    /// When it was opened last, in milliseconds since 1970.
    #[serde(default)]
    pub opened: i64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct List {
    workspaces: Vec<Workspace>,
    /// The one used last.
    active: u64,
    /// Those open in the window, in the order of their tabs.
    open: Vec<u64>,
    /// The highest id given.
    last_id: u64,
}

/// The list of workspaces and where their files are. There is always at least one.
pub struct Store {
    /// `None`: nothing is read or written (demo mode and tests).
    dir: Option<PathBuf>,
    list: List,
    /// The list as it is in the file.
    written: String,
    /// The recent projects as they are in theirs.
    recent: String,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            dir: None,
            list: List {
                workspaces: vec![first(Vec::new())],
                active: FIRST,
                open: Vec::new(),
                last_id: FIRST,
            },
            written: String::new(),
            recent: String::new(),
        }
    }
}

fn first(connections: Vec<u64>) -> Workspace {
    Workspace {
        id: FIRST,
        name: crate::i18n::tr("Default").into(),
        connections,
        folders: Vec::new(),
        opened: 0,
    }
}

/// Whether two paths are the same folder, also through links or another spelling.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    a == b
        || match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

/// An entry of `recent-projects.json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Recent<'a> {
    path: &'a Path,
    opened_at_ms: i64,
}

impl Store {
    /// The workspaces in `dir`. The first time, `migrate` writes the files of the only one
    /// there is, which gets all the `connections`. The list is written after them, so that
    /// a migration cut in the middle starts again.
    pub fn open(
        dir: PathBuf,
        connections: Vec<u64>,
        migrate: impl FnOnce(&Self) -> anyhow::Result<()>,
    ) -> Self {
        let file = dir.join("workspaces.json");
        let mut store = Self {
            dir: Some(dir),
            ..Default::default()
        };
        let list = match std::fs::read_to_string(&file) {
            Ok(json) => {
                let list = serde_json::from_str::<List>(&json);
                store.written = json;
                list.ok().filter(|l| !l.workspaces.is_empty())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                store.list.workspaces = vec![first(connections)];
                if let Err(e) = migrate(&store).and_then(|()| store.save()) {
                    eprintln!("could not write the first workspace: {e:#}");
                }
                return store;
            }
            Err(_) => None,
        };
        store.list = list.unwrap_or_else(|| {
            set_aside(&file);
            store.recovered(&connections)
        });
        store
    }

    /// A list for the workspaces whose files are there. Which connections each one had is
    /// lost, so they get them all: hiding one again is easier than looking for it.
    fn recovered(&self, connections: &[u64]) -> List {
        let folders = std::fs::read_dir(self.folder()).into_iter().flatten();
        let mut ids: Vec<u64> = folders
            .flatten()
            .filter_map(|f| f.file_name().to_str()?.parse().ok())
            .collect();
        ids.sort_unstable();
        let mut workspaces = vec![first(connections.to_vec())];
        let others = ids.into_iter().filter(|id| *id != FIRST);
        workspaces.extend(others.enumerate().map(|(i, id)| Workspace {
            id,
            name: format!("{} {}", crate::i18n::tr("Workspace"), i + 2),
            connections: connections.to_vec(),
            folders: Vec::new(),
            opened: 0,
        }));
        List {
            last_id: workspaces.iter().map(|w| w.id).max().unwrap_or(FIRST),
            workspaces,
            active: FIRST,
            open: Vec::new(),
        }
    }

    /// Whether the workspaces are kept: not in demo mode.
    pub fn kept(&self) -> bool {
        self.dir.is_some()
    }

    fn folder(&self) -> PathBuf {
        self.dir.clone().unwrap_or_default().join("workspaces")
    }

    /// A file of a workspace.
    pub fn file(&self, id: u64, name: &str) -> Option<PathBuf> {
        self.kept()
            .then(|| self.folder().join(id.to_string()).join(name))
    }

    pub fn settings_file(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("settings.json"))
    }

    pub fn all(&self) -> &[Workspace] {
        &self.list.workspaces
    }

    pub fn get(&self, id: u64) -> Option<&Workspace> {
        self.list.workspaces.iter().find(|w| w.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Workspace> {
        self.list.workspaces.iter_mut().find(|w| w.id == id)
    }

    /// The workspaces a connection is in.
    pub fn with_connection(&self, conn: u64) -> impl Iterator<Item = &Workspace> {
        (self.list.workspaces.iter()).filter(move |w| w.connections.contains(&conn))
    }

    /// The one to open at startup: the last used, or one with the connection asked for.
    pub fn startup(&self, conn: Option<u64>) -> u64 {
        let last = self.get(self.list.active).or(self.list.workspaces.first());
        let has = |w: &&Workspace| conn.is_none_or(|c| w.connections.contains(&c));
        last.filter(has)
            .or_else(|| self.list.workspaces.iter().find(has))
            .or(last)
            .map_or(FIRST, |w| w.id)
    }

    pub fn set_active(&mut self, id: u64) {
        self.list.active = id;
        if let Some(w) = self.get_mut(id) {
            w.opened = chrono::Utc::now().timestamp_millis();
        }
    }

    pub fn set_open(&mut self, ids: Vec<u64>) {
        self.list.open = ids;
    }

    /// Those that were open the last time.
    pub fn open_at_start(&self) -> Vec<u64> {
        let open = self.list.open.iter().copied();
        open.filter(|id| self.get(*id).is_some()).collect()
    }

    /// The workspace of a project's folder; made, with its name, if there is none.
    pub fn of_folder(&mut self, folder: &Path) -> u64 {
        let has = |w: &&Workspace, only_first: bool| {
            let folders = w
                .folders
                .iter()
                .take(if only_first { 1 } else { usize::MAX });
            folders.into_iter().any(|f| same_folder(f, folder))
        };
        let all = &self.list.workspaces;
        let found = all.iter().find(|w| has(w, true));
        if let Some(w) = found.or_else(|| all.iter().find(|w| has(w, false))) {
            return w.id;
        }
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        let id = self.add(&name.to_string_lossy(), Vec::new());
        if let Some(w) = self.get_mut(id) {
            w.folders.push(folder.to_owned());
        }
        id
    }

    /// Adds a workspace after the others. Ids are never used twice, as for connections: what
    /// is left of a deleted workspace must not come back in another.
    pub fn add(&mut self, name: &str, connections: Vec<u64>) -> u64 {
        let used = self.list.workspaces.iter().map(|w| w.id).max();
        let id = self.list.last_id.max(used.unwrap_or(FIRST)) + 1;
        self.list.last_id = id;
        self.list.workspaces.push(Workspace {
            id,
            name: name.trim().to_owned(),
            connections,
            folders: Vec::new(),
            opened: 0,
        });
        id
    }

    /// Deletes a workspace and its files. The last one stays.
    pub fn delete(&mut self, id: u64) -> anyhow::Result<()> {
        let Some(at) = self.list.workspaces.iter().position(|w| w.id == id) else {
            return Ok(());
        };
        anyhow::ensure!(self.list.workspaces.len() > 1, "the last workspace");
        let removed = self.list.workspaces.remove(at);
        if let Err(e) = self.save() {
            self.list.workspaces.insert(at, removed);
            return Err(e);
        }
        if self.kept() {
            let _ = std::fs::remove_dir_all(self.folder().join(id.to_string()));
        }
        Ok(())
    }

    /// Takes a deleted connection out of every workspace.
    pub fn forget_connection(&mut self, conn: u64) {
        for w in &mut self.list.workspaces {
            w.connections.retain(|c| *c != conn);
        }
    }

    /// Writes the list if it changed.
    pub fn save(&mut self) -> anyhow::Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        write(&dir.join("workspaces.json"), &self.list, &mut self.written)?;
        // For launchers, such as OpenIDEA Toolbox: what `datacraft <folder>` opens.
        let mut recent: Vec<Recent> = (self.list.workspaces.iter())
            .filter_map(|w| {
                Some(Recent {
                    path: w.folders.first()?,
                    opened_at_ms: w.opened,
                })
            })
            .collect();
        recent.sort_by_key(|r| std::cmp::Reverse(r.opened_at_ms));
        let file = dir.join("recent-projects.json");
        if let Err(e) = write(&file, &recent, &mut self.recent) {
            eprintln!("could not write the recent projects: {e:#}");
        }
        Ok(())
    }
}

/// Reads a JSON file, or gives the defaults without one. One that cannot be read is set
/// aside, not lost.
pub fn read<T: DeserializeOwned + Default>(file: &Path) -> T {
    let json = match std::fs::read_to_string(file) {
        Ok(json) => json,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            eprintln!("could not read {}: {e}", file.display());
            set_aside(file);
            return T::default();
        }
    };
    serde_json::from_str(&json).unwrap_or_else(|e| {
        eprintln!("unreadable {}: {e}", file.display());
        set_aside(file);
        T::default()
    })
}

/// Copies a file about to be written over, next to it.
fn set_aside(file: &Path) {
    let _ = std::fs::copy(file, file.with_extension("json.bak"));
}

/// Writes a JSON file, unless it would be as it was `written` last. Through another file, for
/// the old one to survive a failure in the middle.
pub fn write(file: &Path, value: &impl Serialize, written: &mut String) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(value)?;
    if json == *written {
        return Ok(());
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("json.tmp");
    std::fs::write(&new, &json)
        .and_then(|()| std::fs::rename(&new, file))
        .with_context(|| file.display().to_string())?;
    *written = json;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let name = format!("datacraft-workspaces-{}", uuid::Uuid::new_v4());
            Self(std::env::temp_dir().join(name))
        }

        fn open(&self) -> Store {
            Store::open(self.0.clone(), vec![1, 2], |_| panic!("already migrated"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn everything_goes_to_the_first_workspace_once() {
        let folder = Folder::new();
        // Cut before the end: it starts again.
        let failed = Store::open(folder.0.clone(), vec![1, 2], |_| anyhow::bail!("disk full"));
        assert_eq!(failed.all()[0].connections, [1, 2]);
        assert!(!folder.0.join("workspaces.json").exists());

        let mut migrated = false;
        let store = Store::open(folder.0.clone(), vec![1, 2], |_| {
            migrated = true;
            Ok(())
        });
        assert!(migrated);
        assert_eq!(store.all().len(), 1);
        assert_eq!(store.startup(None), FIRST);
        assert_eq!(folder.open().all(), store.all());
    }

    #[test]
    fn workspaces_are_kept_and_deleted_with_their_files() {
        let folder = Folder::new();
        let mut store = Store::open(folder.0.clone(), vec![1, 2], |_| Ok(()));
        assert!(store.delete(FIRST).is_err(), "the last one stays");
        let shop = store.add(" Shop ", vec![2, 3]);
        store.set_active(shop);
        store.save().unwrap();
        let state = store.file(shop, "state.json").unwrap();
        write(&state, &1, &mut String::new()).unwrap();

        let mut store = folder.open();
        assert_eq!(store.get(shop).unwrap().name, "Shop");
        assert_eq!(store.startup(None), shop);
        assert_eq!(store.startup(Some(1)), FIRST, "the one with the connection");
        assert_eq!(store.startup(Some(2)), shop, "the last used of both");
        assert_eq!(store.startup(Some(9)), shop);
        assert_eq!(store.with_connection(2).count(), 2);
        store.forget_connection(2);
        assert_eq!(store.get(shop).unwrap().connections, [3]);
        store.delete(shop).unwrap();
        assert!(!state.exists());

        let mut store = folder.open();
        assert_eq!(store.all().len(), 1);
        assert_eq!(store.startup(None), FIRST);
        assert_ne!(store.add("Shop", Vec::new()), shop);
    }

    #[test]
    fn an_unreadable_list_is_set_aside_and_made_again() {
        let folder = Folder::new();
        let mut store = Store::open(folder.0.clone(), vec![1], |_| Ok(()));
        let shop = store.add("Shop", Vec::new());
        store.save().unwrap();
        for id in [FIRST, shop] {
            let state = store.file(id, "state.json").unwrap();
            write(&state, &id, &mut String::new()).unwrap();
        }
        let file = folder.0.join("workspaces.json");
        std::fs::write(&file, "{ cut").unwrap();
        let store = folder.open();
        let ids: Vec<u64> = store.all().iter().map(|w| w.id).collect();
        assert_eq!(ids, [FIRST, shop]);
        assert!(store.all().iter().all(|w| w.connections == [1, 2]));
        let aside = std::fs::read_to_string(folder.0.join("workspaces.json.bak")).unwrap();
        assert_eq!(aside, "{ cut");
        assert_eq!(read::<u64>(&store.file(shop, "state.json").unwrap()), shop);
    }
}
