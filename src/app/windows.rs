//! Workspaces in windows of their own. Each is another process (`crate::instance`): what blocks
//! or fails in one leaves the others alone. They agree through the files they share.

use super::workspace_tabs::OpenIn;
use super::*;
use crate::instance::{self, Request as Asked};
use std::time::Duration;

/// How often the settings changed here are written for the other windows.
const EVERY: Duration = Duration::from_millis(500);
/// What each window shows is its own; the next one to open starts as the last changed.
const OF_WINDOW: [&str; 4] = [
    "show_explorer",
    "show_results",
    "show_console_list",
    "show_files",
];

/// Why a window closed without opening: another has the workspace, and was shown.
#[derive(Debug)]
pub struct OpenElsewhere;

impl std::fmt::Display for OpenElsewhere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the workspace is open in another window")
    }
}

impl std::error::Error for OpenElsewhere {}

/// Takes the workspaces to open at startup, leaving out of `open` those of other windows. If
/// the one to show is in another, that window gets what was asked for.
pub(super) fn claim(
    instance: &mut instance::Instance,
    store: &crate::workspace::Store,
    shown: &mut u64,
    open: &mut Vec<u64>,
    asked: &Asked,
) -> Result<(), OpenElsewhere> {
    if !instance.claim(*shown) {
        let mut requests = vec![Asked::Workspace(*shown)];
        match asked {
            Asked::Path(path) if !path.is_dir() => requests.push(asked.clone()),
            Asked::Table(_) => requests.push(asked.clone()),
            _ => {}
        }
        if requests.iter().all(|r| instance.send(*shown, r).is_ok()) {
            return Err(OpenElsewhere);
        }
        // It does not answer: its workspace stays its own, and another opens here.
        let free = store.all().iter().map(|w| w.id);
        if let Some(id) = free.into_iter().find(|id| instance.claim(*id)) {
            *shown = id;
        }
    }
    open.retain(|id| id == shown || instance.claim(*id));
    if !open.contains(shown) {
        open.push(*shown);
    }
    Ok(())
}

impl DataCraftApp {
    /// Whether workspaces can open in other windows: not in demo mode.
    pub(super) fn has_windows(&self) -> bool {
        self.instance.is_some() && self.workspaces.kept()
    }

    /// Whether another window has this workspace.
    pub(super) fn elsewhere(&self, workspace: u64) -> bool {
        (self.instance.as_ref()).is_some_and(|i| i.elsewhere(workspace))
    }

    /// Shows the window that has a workspace, with the table asked for.
    pub(super) fn show_elsewhere(&mut self, id: u64) {
        let mut requests = vec![Asked::Workspace(id)];
        requests.extend(self.table_asked().map(Asked::Table));
        let sent = self.instance.as_ref().is_some_and(|instance| {
            let mut requests = requests.iter();
            requests.all(|r| instance.send(id, r).is_ok())
        });
        if sent {
            self.tabs.left = true;
        } else {
            let name = self.workspaces.get(id).map_or("", |w| w.name.as_str());
            let text = trf(
                "“{name}” is open in another window, which does not answer",
                &[("name", &name)],
            );
            self.error(text);
        }
    }

    /// Opens a workspace in a new window.
    pub(super) fn open_window(&mut self, id: u64) {
        // It starts with the settings and the list as they are here.
        self.save_workspace();
        let table = self.table_asked();
        match instance::open_window(id, table) {
            Ok(()) => self.tabs.left = true,
            Err(e) => self.error(trf("Could not open the window: {error}", &[("error", &e)])),
        }
    }

    /// Takes a workspace out of its tab, to a new window, after the questions of closing it.
    pub(super) fn move_to_window(&mut self, id: u64) {
        self.close_workspace(id);
        // Closed at once, or once it has been shown and has asked.
        if self.tabs.ids.contains(&id) {
            self.tabs.moving = Some(id);
        } else {
            self.open_window(id);
        }
    }

    /// A workspace is not open here any more.
    pub(super) fn left_workspace(&mut self, id: u64) {
        if let Some(instance) = &mut self.instance {
            instance.release(id);
        }
        if self.tabs.moving.take_if(|m| *m == id).is_some() {
            self.open_window(id);
        }
    }

    // ------------------------------------------------- what the windows share

    /// Writes what changed here and takes what changed in the other windows.
    pub(super) fn share(&mut self) {
        let Some(instance) = &self.instance else {
            return;
        };
        let changed = instance.changed();
        if changed == 0 && self.tabs.shared_at.is_some_and(|t| t.elapsed() < EVERY) {
            return;
        }
        self.tabs.shared_at = Some(Instant::now());
        let ours = serde_json::to_value(self.settings()).unwrap_or_default();
        if (changed & instance::SETTINGS != 0 || ours != self.written.settings)
            && let Err(e) = self.share_settings()
        {
            // Said when the workspace is saved.
            eprintln!("could not write the settings: {e:#}");
        }
        if changed & (instance::WORKSPACES | instance::CONNECTIONS) != 0 {
            self.workspaces.refresh();
            let saved = config::saved_connections();
            self.take_connections(&saved);
            self.with_hidden(|app| app.take_connections(&saved));
        }
    }

    /// Writes the settings changed here over those in the file, and takes the others from it.
    pub(super) fn share_settings(&mut self) -> anyhow::Result<()> {
        let Some(file) = self.workspaces.settings_file() else {
            return Ok(());
        };
        let _lock = crate::workspace::lock(&file)?;
        let ours = serde_json::to_value(self.settings())?;
        let theirs = std::fs::read_to_string(&file).ok();
        let theirs = theirs.and_then(|json| serde_json::from_str::<Settings>(&json).ok());
        let theirs = theirs.map(serde_json::to_value).transpose()?;
        let mut merged = ours.clone();
        if let (Some(merged), Some(theirs)) = (merged.as_object_mut(), &theirs) {
            for (name, value) in merged {
                if self.written.settings.get(name) == Some(value) {
                    *value = theirs[name].clone();
                }
            }
        }
        if theirs.as_ref() != Some(&merged) {
            let settings: Settings = serde_json::from_value(merged.clone())?;
            crate::workspace::write(&file, &settings, &mut String::new())?;
        }
        for name in OF_WINDOW {
            merged[name] = ours[name].clone();
        }
        if merged != ours {
            self.adopt_settings(serde_json::from_value(merged)?);
        }
        self.written.settings = serde_json::to_value(self.settings())?;
        Ok(())
    }

    /// Settings changed in another window.
    fn adopt_settings(&mut self, settings: Settings) {
        let keep = self.keep_queries;
        let lang = self.lang;
        self.take_settings(settings);
        if self.lang != lang {
            self.set_language(self.lang.unwrap_or_else(Lang::system), self.lang);
        }
        if self.keep_queries != keep {
            let file = query_history_file();
            self.query_history.save_to(file, self.keep_queries);
        }
        self.subpixel_text &= self.subpixel_supported;
        theme::set_subpixel_rendering(self.subpixel_text);
        theme::set_text_weight(self.text_weight);
        let custom = self.custom_theme.clone();
        if custom.is_some() && !self.themes.iter().any(|t| Some(&t.name) == custom.as_ref()) {
            self.themes = custom_theme::load();
        }
        self.pick_theme(self.dark, custom);
    }

    /// Connections changed or deleted in another window. Sessions go on, and the next one
    /// connects as it is now.
    fn take_connections(&mut self, saved: &[ConnectionConfig]) {
        let ids = self.workspaces.get(self.workspace);
        let ids = ids.map_or_else(Vec::new, |w| w.connections.clone());
        let mine: Vec<ConnId> = self.conns.iter().map(|c| c.cfg.id).collect();
        // Only what is in neither place was deleted: a file may have failed to be read.
        for id in &mine {
            if !ids.contains(id) && !saved.iter().any(|c| c.id == *id) {
                self.drop_connection(*id);
            }
        }
        for mut cfg in config::load_connections(&mine) {
            let id = cfg.id;
            let Some(c) = self.conn_mut(id) else {
                continue;
            };
            if cfg.password.is_empty() {
                // The keychain may have refused it.
                cfg.password = c.cfg.password.clone();
            }
            if c.cfg != cfg {
                let read_only = cfg.read_only;
                c.cfg = cfg;
                if read_only {
                    self.revoke_editing(id);
                }
            }
        }
    }

    /// The window closes: what it had open is what the next start opens.
    pub(super) fn leave(&mut self) {
        self.workspaces
            .set_last(self.workspace, self.tabs.ids.clone());
        if let Err(e) = self.workspaces.save() {
            eprintln!("{e:#}");
        }
    }

    /// Opens a workspace where it was said this time.
    pub(super) fn open_workspace_in(&mut self, id: u64, open_in: OpenIn) {
        let preferred = std::mem::replace(&mut self.tabs.open_in, open_in);
        self.open_workspace(id);
        self.tabs.open_in = preferred;
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;

    #[test]
    fn two_windows_share_settings_and_connections() {
        let folder = Folder::new();
        let (mut a, [_, both], shop) = app(&folder);
        a.share_settings().unwrap();
        let ctx = egui::Context::default();
        let settings = || crate::workspace::read(&folder.0.join("settings.json"));
        let mut b = DataCraftApp::open(&ctx, settings(), folder.reopen(), shop, false);
        b.written.settings = serde_json::to_value(b.settings()).unwrap();

        // Each changes another thing.
        (a.max_rows, a.show_explorer, a.zoom) = (50, false, 1.1);
        a.share_settings().unwrap();
        b.font_size = 20.0;
        b.save_workspace();
        assert_eq!((b.max_rows, b.zoom), (50, 1.1));
        assert!(b.show_explorer, "what a window shows is its own");
        a.share_settings().unwrap();
        assert_eq!(
            (a.font_size, a.max_rows, a.show_explorer),
            (20.0, 50, false)
        );
        let saved: Settings = settings();
        assert_eq!((saved.font_size, saved.max_rows), (20.0, 50));
        assert!(!saved.show_explorer);
        let before = std::fs::metadata(folder.0.join("settings.json")).unwrap();
        a.share_settings().unwrap();
        let after = std::fs::metadata(folder.0.join("settings.json")).unwrap();
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());

        let mut cfg = a.conn(both).unwrap().cfg.clone();
        cfg.name = "renamed".into();
        a.save_connection(cfg);
        let take = |app: &mut DataCraftApp| {
            app.workspaces.refresh();
            app.take_connections(&config::saved_connections());
        };
        take(&mut b);
        assert_eq!(b.conn(both).unwrap().cfg.name, "renamed");
        b.take_connections(&[]);
        assert!(b.conn(both).is_some(), "a file not read deletes nothing");
        a.delete_connection(both);
        take(&mut b);
        assert!(b.conn(both).is_none());
        b.save_workspace();
        let store = folder.reopen();
        assert!(store.with_connection(both).next().is_none());
    }

    #[test]
    fn a_workspace_open_in_another_window_is_shown_there() {
        let folder = Folder::new();
        let (mut app, [_, both], shop) = app(&folder);
        let mut other = instance::window(&folder.0).unwrap();
        assert!(other.claim(shop));
        app.instance = instance::window(&folder.0);
        assert!(app.instance.as_mut().unwrap().claim(1));
        app.tabs.open_in = OpenIn::ThisWindow;
        app.open_workspace(shop);
        assert!(app.next_workspace.is_none() && app.tabs.left);
        assert_eq!(other.requests(), [Asked::Workspace(shop)]);
        assert!(app.delete_workspace(shop).is_err());
        assert!(app.set_connection(shop, both, false).is_some());

        // Taken between the choice and the change.
        app.switch_workspace(shop);
        app.change_workspace(&egui::Context::default());
        assert_eq!(app.workspace, 1);
        assert_eq!(other.requests(), [Asked::Workspace(shop)]);

        // At startup too.
        let mut late = instance::window(&folder.0).unwrap();
        let (mut shown, mut open) = (shop, vec![1, shop]);
        let asked = Asked::Show;
        let claimed = claim(&mut late, &app.workspaces, &mut shown, &mut open, &asked);
        assert!(claimed.is_err());
        assert_eq!(other.requests(), [Asked::Workspace(shop)]);

        other.release(shop);
        app.open_workspace(shop);
        app.change_workspace(&egui::Context::default());
        assert_eq!(app.workspace, shop);
        assert!(other.elsewhere(shop) && !other.elsewhere(1));
    }
}
