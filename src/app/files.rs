//! The "Files" panel's actions, what other programs do to the files that are open, and what
//! DataCraft is asked to open from outside.

use super::*;
use crate::instance::Request as Asked;
use crate::saved_consoles::{ConsoleFile, text_hash};
use crate::ui::files::{Files, FilesAction, is_sql};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

/// How often open files are compared with the disk.
const EVERY: Duration = Duration::from_secs(2);

/// When a file was written and its size: a sign that it changed.
type Stamp = (Option<SystemTime>, u64);

/// A file that is not as it was.
struct Changed {
    path: PathBuf,
    stamp: Stamp,
    text: String,
    /// `ConsoleFile::saved` when it was looked at.
    saved: u64,
}

#[derive(Default)]
pub(super) struct State {
    pub panel: Files,
    pub dialog: Option<Dialog>,
    /// The connection and database each file was used with last.
    pub used_with: std::collections::BTreeMap<String, (ConnId, Option<String>)>,
    seen: HashMap<PathBuf, Stamp>,
    checking: Option<mpsc::Receiver<Vec<Changed>>>,
    checked_at: Option<Instant>,
    /// Asked for from outside, waiting for the open window to close.
    asked: Vec<Asked>,
    /// A table to open once its workspace is.
    table: Option<crate::table_shortcut::Target>,
}

impl State {
    /// The workspace was not opened, so what was asked of it is not done.
    pub fn forget_asked(&mut self) {
        self.table = None;
    }
}

pub(super) enum Kind {
    NewFile,
    NewFolder,
    Rename,
    Delete,
}

pub(super) struct Dialog {
    kind: Kind,
    /// The file, or the folder of a new one.
    path: PathBuf,
    name: String,
    error: Option<String>,
    focus: bool,
}

/// Moves to the system's trash, from where it can be brought back.
fn to_trash(path: &Path) -> anyhow::Result<()> {
    #[cfg(not(test))]
    trash::delete(path)?;
    #[cfg(test)]
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// Shows a file in the system's file manager.
fn reveal(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // Explorer reads the path itself, up to the end: a name cannot have quotes.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    crate::worker::open_outside(path.parent().unwrap_or(path))?;
    Ok(())
}

/// Whether two names differ only in case, which is the same file on some systems.
fn same_but_case(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

impl DataCraftApp {
    pub(super) fn folders(&self) -> Vec<PathBuf> {
        self.workspaces
            .get(self.workspace)
            .map_or_else(Vec::new, |w| w.folders.clone())
    }

    /// The panel, on the right.
    pub(super) fn files_panel(&mut self, ui: &mut Ui, bar: egui::Frame) {
        if !self.show_files || !self.workspaces.kept() {
            return;
        }
        let p = palette(self.dark);
        let panel = egui::Panel::right("files")
            .resizable(true)
            .default_size(260.0)
            .size_range(150.0..=700.0)
            .show_separator_line(false)
            .frame(bar.inner_margin(Margin {
                left: theme::ISLAND_GAP,
                ..Margin::ZERO
            }));
        let folders = self.folders();
        let explorer = self.explorer.settings;
        let height = explorer.row_height.points(theme::ui_px(13.0));
        let actions = panel.show(ui, |ui| {
            theme::fixed_island(ui, &p, |ui| {
                (self.files.panel).show(ui, &folders, explorer.single_click, height)
            })
        });
        for action in actions.inner {
            self.files_action(ui.ctx(), action);
        }
    }

    fn files_action(&mut self, ctx: &egui::Context, action: FilesAction) {
        let dialog = |kind, path: PathBuf, name: String| Dialog {
            kind,
            path,
            name,
            error: None,
            focus: true,
        };
        let name_of = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let opened = |app: &mut Self, path: &Path, result: Result<(), String>| {
            if let Err(e) = result {
                app.error(trf(
                    "Could not open {path}: {error}",
                    &[("path", &path.display()), ("error", &e)],
                ));
            }
        };
        match action {
            FilesAction::Hide => self.show_files = false,
            FilesAction::AddFolder => {
                let picked = rfd::FileDialog::new()
                    .set_title(tr("Add folder"))
                    .pick_folder();
                if let Some(folder) = picked {
                    self.add_folder(folder);
                }
            }
            FilesAction::RemoveFolder(folder) => {
                if let Some(w) = self.workspaces.get_mut(self.workspace) {
                    w.folders.retain(|f| *f != folder);
                }
                self.write_connections(&[], &[]);
            }
            FilesAction::Changes(path) => self.commit_at(ctx, Some(path)),
            FilesAction::Open(path) => self.open_file(&path),
            FilesAction::OpenOutside(path) => {
                let result = crate::worker::open_outside(&path).map_err(|e| e.to_string());
                opened(self, &path, result);
            }
            FilesAction::Reveal(path) => {
                let result = reveal(&path).map_err(|e| e.to_string());
                opened(self, &path, result);
            }
            FilesAction::NewFile(folder) => {
                self.files.dialog = Some(dialog(Kind::NewFile, folder, String::new()));
            }
            FilesAction::NewFolder(folder) => {
                self.files.dialog = Some(dialog(Kind::NewFolder, folder, String::new()));
            }
            FilesAction::Rename(path) => {
                let name = name_of(&path);
                self.files.dialog = Some(dialog(Kind::Rename, path, name));
            }
            FilesAction::Delete(path) => {
                let name = name_of(&path);
                self.files.dialog = Some(dialog(Kind::Delete, path, name));
            }
        }
    }

    pub(super) fn add_folder(&mut self, folder: PathBuf) {
        if folder.to_str().is_none() {
            return; // It could not be saved.
        }
        if let Some(w) = self.workspaces.get_mut(self.workspace)
            && !(w.folders.iter()).any(|f| crate::workspace::same_folder(f, &folder))
        {
            w.folders.push(folder);
        }
        self.show_files = true;
        self.write_connections(&[], &[]);
    }

    // ---------------------------------------------------------------- opening

    /// Opens a file in a tab, or shows the one it has, with the connection it was used with.
    pub(super) fn open_file(&mut self, path: &Path) {
        if let Some(i) = self.console_of_file(path) {
            self.active = i;
            self.object_browser.active = false;
            self.dashboards.active = None;
            self.commit.hide_diff();
            return;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                return self.error(trf(
                    "Could not open {path}: {error}",
                    &[("path", &path.display()), ("error", &e)],
                ));
            }
        };
        let used = self.files.used_with.get(&*path.to_string_lossy()).cloned();
        let used = used.filter(|(conn, _)| self.conn(*conn).is_some());
        let shown = self.consoles.get(self.active);
        let (conn, db) = match used {
            Some((conn, db)) => (Some(conn), db),
            None => shown.map(|c| (c.conn, c.db.clone())).unwrap_or_default(),
        };
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        let saved = text_hash(&text);
        let i = self.new_console(conn, title, text);
        self.consoles[i].db = db;
        self.consoles[i].file = Some(ConsoleFile {
            path: path.to_owned(),
            managed: false,
            saved,
            conflict: false,
        });
        let folders = self.folders();
        if folders.iter().any(|f| path.starts_with(f)) {
            self.files.panel.reveal(&folders, path);
        }
    }

    /// The connections of the user's files, those of open tabs as they are now.
    pub(super) fn files_used_with(
        &self,
    ) -> std::collections::BTreeMap<String, (ConnId, Option<String>)> {
        let mut used = self.files.used_with.clone();
        for c in &self.consoles {
            used.extend(used_with(c));
        }
        used.retain(|_, (conn, _)| self.conn(*conn).is_some());
        used
    }

    /// "Open Folder…": the workspace of a folder, made the first time.
    pub(super) fn pick_workspace_folder(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title(tr("Open Folder"))
            .pick_folder();
        if let Some(folder) = picked {
            self.open_folder(folder);
        }
    }

    pub(super) fn open_folder(&mut self, folder: PathBuf) {
        if folder.to_str().is_none() {
            return;
        }
        let id = self.workspaces.of_folder(&folder);
        self.show_files = true;
        self.write_connections(&[], &[]);
        self.open_workspace(id);
    }

    /// Takes what other starts of DataCraft asked for, and comes to the front.
    pub(super) fn asked_from_outside(&mut self, ctx: &egui::Context) {
        let asked = self
            .instance
            .as_ref()
            .map_or_else(Vec::new, |i| i.requests());
        let new = !asked.is_empty();
        self.files.asked.extend(asked);
        self.tabs.left = false;
        if !self.files.asked.is_empty() && !self.modal_open() && self.next_workspace.is_none() {
            let asked = self.files.asked.remove(0);
            self.open_asked(asked);
            ctx.request_repaint();
        }
        // Unless it was for another window, which comes to the front instead.
        if new && !self.tabs.left {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// The table waiting for its workspace, for another window to open it.
    pub(super) fn table_asked(&mut self) -> Option<String> {
        let target = self.files.table.take()?;
        crate::table_shortcut::encode(&target).ok()
    }

    pub(super) fn open_asked(&mut self, asked: Asked) {
        match asked {
            Asked::Show => {}
            Asked::Workspace(id) => self.open_workspace(id),
            Asked::Path(path) if path.is_dir() => self.open_folder(path),
            Asked::Path(path) if is_sql(&path) => self.open_file(&path),
            Asked::Path(path) => self.error(trf(
                "“{path}” is not a folder or a .sql file",
                &[("path", &path.display())],
            )),
            Asked::Table(payload) => match crate::table_shortcut::decode(&payload) {
                Ok(target) => {
                    let id = self.workspaces.startup(Some(target.connection));
                    let there = self.workspaces.get(id);
                    if self.conn(target.connection).is_none()
                        && there.is_some_and(|w| w.connections.contains(&target.connection))
                    {
                        self.files.table = Some(target);
                        self.open_workspace(id);
                    } else {
                        self.start_table_shortcut(target);
                    }
                }
                Err(e) => self.error(format!("{e:#}")),
            },
        }
    }

    /// What was asked for goes on in the workspace that takes the place of this one.
    pub(super) fn pass_on_asked(&mut self, next: &mut Self) {
        next.files.asked = std::mem::take(&mut self.files.asked);
        if let Some(target) = self.files.table.take()
            && next.conn(target.connection).is_some()
        {
            next.start_table_shortcut(target);
        }
    }

    // ------------------------------------------------- changed by other programs

    /// Compares the open files with the disk, in the background.
    pub(super) fn check_open_files(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.files.checking {
            match rx.try_recv() {
                Ok(changed) => {
                    self.files.checking = None;
                    for c in changed {
                        // Saved from here meanwhile: that text is older than the file.
                        let i = self.console_of_file(&c.path);
                        let file = i.and_then(|i| self.consoles[i].file.as_ref());
                        if file.is_some_and(|f| f.saved == c.saved) {
                            self.file_changed(&c.path, c.text);
                            self.files.seen.insert(c.path, c.stamp);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.files.checking = None,
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        if (self.files.checked_at).is_some_and(|t| t.elapsed() < EVERY) {
            return;
        }
        self.files.checked_at = Some(Instant::now());
        let files = self.consoles.iter().filter_map(|c| c.file.as_ref());
        let files: Vec<(PathBuf, u64, Option<Stamp>)> = files
            .map(|f| {
                (
                    f.path.clone(),
                    f.saved,
                    self.files.seen.get(&f.path).copied(),
                )
            })
            .collect();
        if files.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.files.checking = Some(rx);
        ctx.request_repaint_after(EVERY);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let changed: Vec<Changed> = files
                .into_iter()
                .filter_map(|(path, saved, seen)| {
                    let about = std::fs::metadata(&path).ok()?;
                    let stamp = (about.modified().ok(), about.len());
                    if seen == Some(stamp) {
                        return None;
                    }
                    let text = std::fs::read_to_string(&path).ok()?;
                    Some(Changed {
                        path,
                        stamp,
                        text,
                        saved,
                    })
                })
                .collect();
            let any = !changed.is_empty();
            let _ = tx.send(changed);
            if any {
                ctx.request_repaint();
            }
        });
    }

    /// A file has this text now: its tab takes it, unless it was changed there too.
    pub(super) fn file_changed(&mut self, path: &Path, text: String) {
        let on_disk = text_hash(&text);
        for c in &mut self.consoles {
            let Some(file) = c.file.as_mut().filter(|f| f.path == path) else {
                continue;
            };
            let here = text_hash(&c.text);
            if on_disk == file.saved {
                continue;
            }
            if here == file.saved || here == on_disk {
                file.saved = on_disk;
                file.conflict = false;
                c.text.clone_from(&text);
                c.navigation.sync_text(&c.text);
            } else {
                file.conflict = true;
            }
        }
    }

    pub(super) fn has_file_conflict(&self) -> bool {
        (self.consoles.iter()).any(|c| c.file.as_ref().is_some_and(|f| f.conflict))
    }

    fn conflict_dialog(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        let conflict = |c: &&mut Console| c.file.as_ref().is_some_and(|f| f.conflict);
        let Some(c) = self.consoles.iter_mut().find(conflict) else {
            return;
        };
        let mut mine = None;
        egui::Modal::new(egui::Id::new("file_conflict"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(tr("The file has changed")).font(theme::bold(15.0)));
                ui.add_space(8.0);
                ui.label(trf(
                    "“{name}” was changed here and by another program. Which one do you keep?",
                    &[("name", &c.title)],
                ));
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if theme::primary_button(ui, tr("Keep mine")).clicked() {
                        mine = Some(true);
                    }
                    if theme::secondary_button(ui, tr("Load the file")).clicked() {
                        mine = Some(false);
                    }
                });
            });
        let (Some(mine), Some(file)) = (mine, c.file.as_mut()) else {
            return;
        };
        match std::fs::read_to_string(&file.path) {
            Ok(text) => {
                file.saved = text_hash(&text);
                if !mine {
                    c.text = text;
                    c.navigation.sync_text(&c.text);
                }
            }
            // It is gone or cannot be read: only this one is left.
            Err(_) => file.saved = 0,
        }
        file.conflict = false;
        self.autosave_consoles(None, true);
    }

    // ---------------------------------------------------------------- windows

    pub(super) fn files_dialogs(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        self.conflict_dialog(ctx, frame);
        let Some(mut dialog) = self.files.dialog.take() else {
            return;
        };
        let mut done = None;
        let title = match dialog.kind {
            Kind::NewFile => tr("New SQL file"),
            Kind::NewFolder => tr("New folder"),
            Kind::Rename => tr("Rename"),
            Kind::Delete => tr("Delete"),
        };
        let resp = egui::Modal::new(egui::Id::new("files_dialog"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(title).font(theme::bold(15.0)));
                ui.add_space(8.0);
                if matches!(dialog.kind, Kind::Delete) {
                    ui.label(trf(
                        "Move “{name}” to the trash? Its open tabs are closed.",
                        &[("name", &dialog.name)],
                    ));
                } else {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut dialog.name)
                            .hint_text(tr("Name"))
                            .desired_width(f32::INFINITY)
                            .margin(vec2(8.0, 5.0)),
                    );
                    if std::mem::take(&mut dialog.focus) {
                        field.request_focus();
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        done = Some(true);
                    }
                }
                if let Some(error) = &dialog.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(error).color(theme::pal(ui).error));
                }
                ui.add_space(16.0);
                let label = match dialog.kind {
                    Kind::NewFile | Kind::NewFolder => tr("Create"),
                    Kind::Rename => tr("Rename"),
                    Kind::Delete => tr("Delete"),
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if theme::primary_button(ui, label).clicked() {
                        done = Some(true);
                    }
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
            });
        if resp.should_close() {
            done = Some(false);
        }
        if done == Some(true) {
            match self.apply_files_dialog(&dialog) {
                Ok(()) => self.files.panel.refresh(),
                Err(e) => {
                    dialog.error = Some(format!("{e:#}"));
                    done = None;
                }
            }
        }
        if done.is_none() {
            self.files.dialog = Some(dialog);
        }
    }

    fn apply_files_dialog(&mut self, dialog: &Dialog) -> anyhow::Result<()> {
        if let Kind::Delete = dialog.kind {
            return self.delete_file(&dialog.path);
        }
        let mut name = dialog.name.trim().to_owned();
        let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
        anyhow::ensure!(
            !name.is_empty() && !name.contains(bad) && name != "." && name != "..",
            tr("This name cannot be used for a file")
        );
        if matches!(dialog.kind, Kind::NewFile) && !is_sql(Path::new(&name)) {
            name.push_str(".sql");
        }
        let folder = match dialog.kind {
            Kind::Rename => dialog.path.parent().unwrap_or(&dialog.path),
            _ => &dialog.path,
        };
        let path = folder.join(&name);
        let recased = matches!(dialog.kind, Kind::Rename) && same_but_case(&dialog.path, &path);
        anyhow::ensure!(
            recased || !path.exists(),
            tr("There is already a file with this name")
        );
        match dialog.kind {
            Kind::NewFile => {
                std::fs::File::create_new(&path)?;
                self.open_file(&path);
            }
            Kind::NewFolder => std::fs::create_dir(&path)?,
            Kind::Rename => self.rename_file(&dialog.path, &path)?,
            Kind::Delete => {}
        }
        Ok(())
    }

    /// Renames a file or a folder; the tabs of what is in it follow.
    fn rename_file(&mut self, from: &Path, to: &Path) -> anyhow::Result<()> {
        self.autosave_consoles(None, true);
        std::fs::rename(from, to)?;
        let moved = |path: &Path| -> Option<PathBuf> {
            let rest = path.strip_prefix(from).ok()?;
            // Joining nothing would leave a separator at the end.
            Some(if rest.as_os_str().is_empty() {
                to.to_owned()
            } else {
                to.join(rest)
            })
        };
        let title = to.file_stem().unwrap_or_default().to_string_lossy();
        for c in &mut self.consoles {
            let Some(file) = &mut c.file else { continue };
            if let Some(path) = moved(&file.path) {
                if file.path == from {
                    c.title = title.clone().into_owned();
                }
                file.path = path;
            }
        }
        self.closed_tabs.rename_file(from, to, &title);
        self.files.used_with = std::mem::take(&mut self.files.used_with)
            .into_iter()
            .map(|(path, used)| {
                let new = moved(Path::new(&path)).map(|p| p.to_string_lossy().into_owned());
                (new.unwrap_or(path), used)
            })
            .collect();
        Ok(())
    }

    fn delete_file(&mut self, path: &Path) -> anyhow::Result<()> {
        let inside = |c: &Console| (c.file.as_ref()).is_some_and(|f| f.path.starts_with(path));
        anyhow::ensure!(
            !self
                .consoles
                .iter()
                .any(|c| inside(c) && (c.is_busy() || c.may_hold_tx())),
            tr("A tab of this file is still running or has an open transaction")
        );
        // What is in the trash is the text as it was last.
        self.autosave_consoles(None, true);
        to_trash(path)?;
        while let Some(i) = self.consoles.iter().position(inside) {
            self.remove_console(i, false);
        }
        self.closed_tabs.forget_file(path);
        Ok(())
    }
}

/// The user's file of a tab, with its connection.
pub(super) fn used_with(c: &Console) -> Option<(String, (ConnId, Option<String>))> {
    let file = c.file.as_ref().filter(|f| !f.managed)?;
    let path = file.path.to_string_lossy().into_owned();
    Some((path, (c.conn?, c.db.clone())))
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use egui_kittest::kittest::Queryable as _;

    fn project(folder: &Folder) -> PathBuf {
        let project = folder.0.join("my shop");
        std::fs::create_dir_all(project.join("reports")).unwrap();
        std::fs::write(project.join("reports/daily.sql"), "SELECT 'daily'").unwrap();
        std::fs::write(project.join("notes.txt"), "x").unwrap();
        project
    }

    fn change(app: &mut DataCraftApp) {
        app.change_workspace(&egui::Context::default());
    }

    #[test]
    fn a_folder_opens_its_own_workspace() {
        let folder = Folder::new();
        let project = project(&folder);
        let (mut app, _, _) = app(&folder);
        app.tabs.open_in = workspace_tabs::OpenIn::ThisWindow;
        app.open_asked(Asked::Path(project.clone()));
        change(&mut app);
        let id = app.workspace;
        let w = app.workspaces.get(id).unwrap();
        assert_eq!(
            (w.name.as_str(), &w.folders),
            ("my shop", &vec![project.clone()])
        );
        assert!(app.show_files);
        let recent = std::fs::read_to_string(folder.0.join("recent-projects.json")).unwrap();
        let recent: serde_json::Value = serde_json::from_str(&recent).unwrap();
        assert_eq!(recent[0]["path"], project.to_str().unwrap());
        assert!(recent[0]["openedAtMs"].as_i64().unwrap() > 1_700_000_000_000);
        assert_eq!(
            recent.as_array().unwrap().len(),
            1,
            "those without a folder are not there"
        );

        app.switch_workspace(crate::workspace::FIRST);
        change(&mut app);
        let count = app.workspaces.all().len();
        app.open_asked(Asked::Path(project.join("reports/..")));
        change(&mut app);
        assert_eq!((app.workspace, app.workspaces.all().len()), (id, count));
    }

    #[test]
    fn a_file_keeps_its_connection_and_follows_the_disk() {
        let folder = Folder::new();
        let project = project(&folder);
        let (mut app, [first, second], _) = app(&folder);
        app.add_folder(project.clone());
        let path = project.join("reports/daily.sql");
        app.new_console(Some(first), None, "SELECT 1".into());
        app.open_file(&path);
        assert_eq!(app.consoles[1].conn, Some(first), "that of the tab in use");
        app.consoles[1].conn = Some(second);
        app.close_console_now(1);
        app.open_file(&path);
        assert_eq!(app.consoles[1].conn, Some(second), "the last one used");

        // Changed elsewhere only: it is loaded.
        std::fs::write(&path, "SELECT 'new'").unwrap();
        app.file_changed(&path, "SELECT 'new'".into());
        assert_eq!(app.consoles[1].text, "SELECT 'new'");
        // Looked at before it was saved from here: the old text does not come back.
        std::fs::write(&path, "SELECT 'old'").unwrap();
        let ctx = egui::Context::default();
        app.check_open_files(&ctx);
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(&path, "SELECT 'new'").unwrap();
        app.consoles[1].text = "SELECT 'saved here'".into();
        app.autosave_consoles(None, true);
        app.check_open_files(&ctx);
        assert_eq!(app.consoles[1].text, "SELECT 'saved here'");
        assert!(!app.has_file_conflict());

        // In both places: neither is lost.
        app.consoles[1].text = "SELECT 'mine'".into();
        std::fs::write(&path, "SELECT 'theirs'").unwrap();
        app.autosave_consoles(None, true);
        assert!(app.has_file_conflict() && app.modal_open());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "SELECT 'theirs'");
        app.close_console_now(1);
        assert_eq!(app.consoles.len(), 2, "closing would lose one");
        let tab = PersistedConsole::of(&app.consoles[1]);
        app.consoles.remove(1);
        app.restore_tab(tab);
        assert!(app.has_file_conflict(), "also after a restart");
        assert_eq!(app.consoles[1].text, "SELECT 'mine'");

        let mut h = navigation::tests::harness(app);
        h.run_steps(3);
        h.get_by_label(tr("Keep mine")).click();
        h.run_steps(3);
        assert!(!h.state().has_file_conflict());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "SELECT 'mine'");
    }

    #[test]
    fn files_are_created_renamed_and_deleted_with_their_tabs() {
        let folder = Folder::new();
        let project = project(&folder);
        let (mut app, _, _) = app(&folder);
        app.add_folder(project.clone());
        let dialog = |kind, path: &Path, name: &str| Dialog {
            kind,
            path: path.to_owned(),
            name: name.into(),
            error: None,
            focus: false,
        };
        app.apply_files_dialog(&dialog(Kind::NewFile, &project, "orders"))
            .unwrap();
        assert_eq!(app.consoles[0].title, "orders");
        app.consoles[0].text = "SELECT 'orders'".into();
        for bad in ["", "a/b", "..", "ORDERS.sql"] {
            let result = app.apply_files_dialog(&dialog(Kind::NewFile, &project, bad));
            assert!(result.is_err() || bad == "ORDERS.sql", "{bad}");
        }
        let again = app.apply_files_dialog(&dialog(Kind::NewFile, &project, "orders.sql"));
        assert!(again.is_err());
        let reports = project.join("reports");
        app.open_file(&reports.join("daily.sql"));
        app.apply_files_dialog(&dialog(Kind::Rename, &reports, "all reports"))
            .unwrap();
        let moved = project.join("all reports/daily.sql");
        assert!(app.console_of_file(&moved).is_some() && moved.exists());
        let orders = project.join("orders.sql");
        app.apply_files_dialog(&dialog(Kind::Rename, &orders, "sales.sql"))
            .unwrap();
        let sales = project.join("sales.sql");
        assert_eq!(std::fs::read_to_string(&sales).unwrap(), "SELECT 'orders'");
        let i = app.console_of_file(&sales).unwrap();
        assert_eq!(app.consoles[i].title, "sales");
        app.apply_files_dialog(&dialog(Kind::Delete, &project.join("all reports"), ""))
            .unwrap();
        assert!(app.console_of_file(&moved).is_none() && !moved.exists());
    }

    #[test]
    fn the_panel_shows_the_folders_and_opens_a_file() {
        let folder = Folder::new();
        let project = project(&folder);
        let (mut app, _, _) = app(&folder);
        app.add_folder(project.clone());
        let mut h = navigation::tests::harness(app);
        let wait = |h: &mut egui_kittest::Harness<'static, DataCraftApp>, label: &str| {
            for _ in 0..200 {
                h.run_steps(1);
                if h.query_by_label(label).is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{label} is not shown");
        };
        wait(&mut h, "reports");
        assert!(h.query_by_label("notes.txt").is_none());
        let double = |h: &mut egui_kittest::Harness<'static, DataCraftApp>, label: &str| {
            let pos = h.get_by_label(label).rect().center();
            let events = &mut h.input_mut().events;
            events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false, true, false] {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            h.run_steps(2);
        };
        double(&mut h, "reports");
        wait(&mut h, "daily.sql");
        double(&mut h, "daily.sql");
        let shown = &h.state().consoles[h.state().active];
        assert_eq!(shown.text, "SELECT 'daily'");
    }
}
