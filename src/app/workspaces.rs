//! Workspaces: what the app saves, for all of them and for each, changing from one to another,
//! and the windows that create and manage them.

use super::*;
use crate::workspace::{self, Store};
use std::path::PathBuf;

/// Settings shared by the workspaces.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub editor_settings: Option<console::navigation::Settings>,
    pub object_layout: crate::ui::object_browser::ObjectLayout,
    /// Objects' Information panel is folded away (#91).
    pub object_information_hidden: bool,
    pub save_on_row_change: bool,
    /// Islands Dark theme (Islands Light by default). Replaces the old `dark` (Darcula).
    pub islands_dark: bool,
    /// Name of the imported JetBrains theme in use, instead of Islands.
    pub custom_theme: Option<String>,
    pub font_size: f32,
    /// Interface and editor fonts picked in Settings.
    pub fonts: theme::FontChoice,
    /// Interface text size, in points (`None` = the system's default).
    pub interface_font_size: Option<f32>,
    /// Text drawn with the screen's color stripes (`None` = the system's default).
    pub subpixel_text: Option<bool>,
    /// The size 0.22.0–0.22.2 stored, 13 when untouched; only read, to keep a picked size.
    #[serde(rename = "ui_font_size", skip_serializing)]
    pub legacy_ui_font_size: Option<f32>,
    pub max_rows: usize,
    /// Completion list opens while typing in the console.
    pub auto_complete: bool,
    pub show_explorer: bool,
    pub show_results: bool,
    /// The list of consoles beside the results.
    pub show_console_list: bool,
    /// The Files panel, and whether it has more than `.sql` files.
    pub show_files: bool,
    pub show_all_files: bool,
    /// IDE zoom (1.0 = 100%).
    pub zoom: f32,
    /// Interface language (`None` = the system one).
    pub lang: Option<Lang>,
    pub main_menu: MainMenu,
    pub render_mode: crate::ui::performance::RenderMode,
    pub show_frame_stats: bool,
    /// Look for a newer release on GitHub a little after launch.
    pub check_updates: bool,
    /// "Skip this version": no notice until a newer one.
    pub skipped_version: Option<String>,
    pub grid: crate::ui::grid_settings::GridSettings,
    pub explorer_settings: explorer::ExplorerSettings,
    pub text_weight: theme::TextWeight,
    /// Open the tabs of the last session again.
    pub reopen_tabs: bool,
    /// Keep the statements that ran (`query_history::QueryHistory`) between sessions.
    pub keep_queries: bool,
    /// Where another workspace opens.
    pub open_workspace_in: workspace_tabs::OpenIn,
    /// Where the folders of new workspaces go, if not in the usual place; empty for none.
    pub projects_folder: Option<String>,
}

impl Settings {
    /// The interface text size to use: the one picked, else the system's default. A 13 stored
    /// by 0.22.0–0.22.2 was that default, so it follows the new one.
    pub fn ui_font_size(&self) -> f32 {
        self.interface_font_size
            .or(self
                .legacy_ui_font_size
                .filter(|&size| size != theme::DEFAULT_UI_FONT_SIZE))
            .unwrap_or_else(theme::default_ui_font_size)
            .clamp(UI_FONT_MIN, UI_FONT_MAX)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            editor_settings: None,
            object_layout: Default::default(),
            object_information_hidden: false,
            save_on_row_change: false,
            islands_dark: false,
            custom_theme: None,
            font_size: DEFAULT_FONT_SIZE,
            fonts: Default::default(),
            interface_font_size: None,
            subpixel_text: None,
            legacy_ui_font_size: None,
            max_rows: 1000,
            auto_complete: true,
            show_explorer: true,
            show_results: true,
            show_console_list: true,
            show_files: false,
            show_all_files: false,
            zoom: 1.0,
            lang: None,
            main_menu: Default::default(),
            render_mode: Default::default(),
            show_frame_stats: false,
            check_updates: true,
            skipped_version: None,
            grid: Default::default(),
            explorer_settings: Default::default(),
            text_weight: Default::default(),
            reopen_tabs: true,
            keep_queries: true,
            open_workspace_in: Default::default(),
            projects_folder: None,
        }
    }
}

/// What each workspace keeps: its tabs, and what was done with its connections.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct WorkspaceState {
    pub consoles: Vec<PersistedConsole>,
    pub active: usize,
    pub console_counter: u64,
    /// Open dashboard tabs and the one shown.
    pub open_dashboards: Vec<u64>,
    pub active_dashboard: Option<u64>,
    /// Groups of connections in the explorer and its A–Z order.
    pub connection_layout: explorer::ConnectionLayout,
    pub object_organizations: Vec<crate::ui::object_organization::Organization>,
    pub backups: Vec<crate::db::backup::BackupRecord>,
    pub restores: Vec<crate::db::restore::RestoreRecord>,
    /// Filters used on each table.
    pub filter_history: crate::ui::filter_history::FilterHistory,
    /// The connection and database each file was used with last.
    pub used_with: std::collections::BTreeMap<String, (ConnId, Option<String>)>,
}

impl WorkspaceState {
    /// Versions before the editor had settings kept them in each console.
    pub fn editor_settings(&self) -> Option<console::navigation::Settings> {
        let console = self.consoles.get(self.active).or(self.consoles.first())?;
        Some(console::navigation::Settings::from(
            &console.editor_navigation,
        ))
    }
}

/// The files' contents, to write them only when they change.
#[derive(Default)]
pub(super) struct Written {
    state: String,
    /// The settings as they were when last read or written, by field.
    pub settings: serde_json::Value,
}

/// The saved workspaces. What versions without them saved goes to the first one, and stays
/// where it was, for those versions to find it.
pub(super) fn open_store(storage: Option<&dyn eframe::Storage>) -> Store {
    config::move_leaked_secrets();
    let connections = config::saved_connections().iter().map(|c| c.id).collect();
    let folder = config::data_dir();
    let dashboards = folder.join("dashboards.json");
    Store::open(folder, connections, |store| {
        migrate(store, storage, &dashboards)
    })
}

/// Everything was in one value of eframe's storage; each half ignores the other's fields.
fn migrate(
    store: &Store,
    storage: Option<&dyn eframe::Storage>,
    dashboards: &std::path::Path,
) -> anyhow::Result<()> {
    let state: WorkspaceState = storage
        .and_then(|s| eframe::get_value(s, STORAGE_KEY))
        .unwrap_or_default();
    let mut settings: Settings = storage
        .and_then(|s| eframe::get_value(s, STORAGE_KEY))
        .unwrap_or_default();
    if settings.editor_settings.is_none() {
        settings.editor_settings = state.editor_settings();
    }
    // Read only: it is what is left of the size old versions kept.
    settings.interface_font_size =
        (settings.ui_font_size() != theme::default_ui_font_size()).then(|| settings.ui_font_size());
    if let Some(file) = store.file(workspace::FIRST, "state.json") {
        workspace::write(&file, &state, &mut String::new())?;
    }
    if let Some(file) = store.file(workspace::FIRST, "dashboards.json")
        && dashboards.exists()
    {
        std::fs::copy(dashboards, file)?;
    }
    if let Some(file) = store.settings_file() {
        workspace::write(&file, &settings, &mut String::new())?;
    }
    Ok(())
}

/// Writes to files the texts of a workspace's saved tabs that are nowhere else.
fn rescue<'a>(tabs: impl Iterator<Item = &'a PersistedConsole>) -> std::io::Result<()> {
    use crate::saved_consoles as saved;
    for tab in tabs.filter(|t| t.only_copy()) {
        let path = saved::free_path(&saved::dir(tab.conn), &tab.title, None);
        saved::write(&path, &tab.text)?;
    }
    Ok(())
}

/// A connection in the lists of the windows.
struct Row {
    id: ConnId,
    name: String,
    driver: Driver,
}

enum View {
    New {
        connections: Vec<ConnId>,
        folder: NewFolder,
    },
    Manage {
        selected: u64,
    },
    Delete {
        workspace: u64,
    },
}

/// The project's folder of a new workspace: named after it, in the place where projects are.
#[derive(Default)]
struct NewFolder {
    /// Empty: the workspace has no folder.
    location: String,
    /// The folder as it was looked at last, and what was found.
    seen: (PathBuf, Found),
}

#[derive(Clone, Default, PartialEq)]
enum Found {
    #[default]
    Free,
    Exists,
    /// It is the folder of this workspace.
    Used(String),
    /// Not a full path, or a file.
    Wrong,
}

impl NewFolder {
    fn path(&self, name: &str) -> Option<PathBuf> {
        let location = self.location.trim();
        (!location.is_empty())
            .then(|| std::path::Path::new(location).join(crate::saved_consoles::file_stem(name)))
    }

    fn look(&mut self, name: &str, store: &Store) -> Option<&(PathBuf, Found)> {
        let path = self.path(name)?;
        if path != self.seen.0 {
            let used = store.all().iter().find(|w| {
                let first = w.folders.first();
                first.is_some_and(|f| workspace::same_folder(f, &path))
            });
            let found = match used {
                _ if !path.is_absolute() || path.is_file() => Found::Wrong,
                Some(w) => Found::Used(w.name.clone()),
                None if path.is_dir() => Found::Exists,
                None => Found::Free,
            };
            self.seen = (path, found);
        }
        Some(&self.seen)
    }
}

/// Where the folders of new workspaces go, unless another place was chosen.
fn projects_folder() -> String {
    let home = dirs::home_dir().map(|home| home.join("DataCraftProjects"));
    home.map_or_else(String::new, |f| f.display().to_string())
}

/// "New Workspace…" and "Manage Workspaces…".
pub(super) struct Window {
    view: View,
    /// The name being typed.
    name: String,
    connections: Vec<Row>,
    /// Why the last change was not made.
    error: Option<String>,
    focus: bool,
}

impl Window {
    fn new(view: View, name: String) -> Self {
        let saved = config::saved_connections().into_iter();
        Self {
            view,
            name,
            connections: saved
                .map(|c| Row {
                    id: c.id,
                    name: c.name,
                    driver: c.driver,
                })
                .collect(),
            error: None,
            focus: true,
        }
    }
}

/// What was done in the window.
enum Act {
    Close,
    Create,
    NewView,
    Select(u64),
    Rename,
    Toggle(u64, ConnId, bool),
    AskDelete(u64),
    Delete(u64),
}

impl DataCraftApp {
    pub(super) fn settings(&self) -> Settings {
        Settings {
            editor_settings: Some(self.navigation.settings.clone()),
            object_layout: self.object_browser.layout,
            object_information_hidden: self.object_browser.hide_information,
            save_on_row_change: self.save_on_row_change,
            islands_dark: self.dark,
            custom_theme: self.custom_theme.clone(),
            font_size: self.font_size,
            fonts: self.fonts.clone(),
            interface_font_size: (self.ui_font_size != theme::default_ui_font_size())
                .then_some(self.ui_font_size),
            subpixel_text: (self.subpixel_text != SUBPIXEL_TEXT_DEFAULT)
                .then_some(self.subpixel_text),
            legacy_ui_font_size: None,
            max_rows: self.max_rows,
            auto_complete: self.auto_complete,
            show_explorer: self.show_explorer,
            show_results: self.show_results,
            show_console_list: self.services.tree,
            show_files: self.show_files,
            show_all_files: self.files.panel.all,
            zoom: self.zoom,
            lang: self.lang,
            main_menu: self.main_menu,
            render_mode: self.perf.mode,
            show_frame_stats: self.perf.show_stats,
            check_updates: self.check_updates,
            skipped_version: self.skipped_version.clone(),
            grid: self.grid.clone(),
            explorer_settings: self.explorer.settings,
            text_weight: self.text_weight,
            reopen_tabs: self.reopen_tabs,
            keep_queries: self.keep_queries,
            open_workspace_in: self.tabs.open_in,
            projects_folder: self.projects_folder.clone(),
        }
    }

    pub(super) fn workspace_state(&self) -> WorkspaceState {
        let mut layout = self.explorer.layout.clone();
        let ids: Vec<u64> = self.conns.iter().map(|c| c.cfg.id).collect();
        layout.retain_connections(&ids);
        WorkspaceState {
            consoles: self.consoles.iter().map(PersistedConsole::of).collect(),
            active: self.active,
            console_counter: self.console_counter,
            open_dashboards: self.dashboards.open.clone(),
            active_dashboard: self.dashboards.active,
            connection_layout: layout,
            object_organizations: self
                .object_browser
                .organizations
                .iter()
                .filter(|o| !o.is_empty())
                .cloned()
                .collect(),
            backups: self.explorer.backups.clone(),
            restores: self.explorer.restores.clone(),
            filter_history: self.filter_history.clone(),
            used_with: self.files_used_with(),
        }
    }

    /// Writes what changed in the workspace and in the settings. Without its tabs written
    /// (`false`) the workspace must stay open.
    pub(super) fn save_workspace(&mut self) -> bool {
        let saved = self.save_state();
        let mut errors = Vec::new();
        errors.extend(self.share_settings().err());
        errors.extend(self.workspaces.save().err());
        self.not_saved(errors);
        saved
    }

    fn not_saved(&mut self, errors: Vec<anyhow::Error>) {
        for e in &errors {
            eprintln!("{e:#}");
        }
        if let Some(e) = errors.first() {
            self.error(trf(
                "Could not save: {error}",
                &[("error", &format!("{e:#}"))],
            ));
        }
    }

    /// Writes what changed in the workspace alone.
    pub(super) fn save_state(&mut self) -> bool {
        self.autosave_consoles(None, true);
        let mut saved = true;
        let mut errors = Vec::new();
        if let Some(file) = self.workspaces.file(self.workspace, "state.json") {
            let state = self.workspace_state();
            if let Err(e) = workspace::write(&file, &state, &mut self.written.state) {
                saved = false;
                errors.push(e);
            }
        }
        self.not_saved(errors);
        if let Some(e) = self.dashboards.save_if_dirty() {
            eprintln!("{e}");
            saved = false;
            self.error(e);
        }
        saved
    }

    /// Saves a connection of the workspace, new or changed.
    pub(super) fn persist_connection(&mut self, id: ConnId) {
        let ids = self.conns.iter().map(|c| c.cfg.id).collect();
        if let Some(w) = self.workspaces.get_mut(self.workspace) {
            w.connections = ids;
        }
        let cfg: Vec<ConnectionConfig> = self.conn(id).map(|c| c.cfg.clone()).into_iter().collect();
        self.write_connections(&cfg, &[]);
    }

    pub(super) fn write_connections(&mut self, save: &[ConnectionConfig], delete: &[ConnId]) {
        if !self.workspaces.kept() {
            return;
        }
        let written = config::update_connections(save, delete);
        if let Err(e) = written.and_then(|()| self.workspaces.save()) {
            self.error(trf(
                "Could not save the connections: {error}",
                &[("error", &format!("{e:#}"))],
            ));
        }
    }

    /// The names of the other workspaces with this connection.
    pub(super) fn other_workspaces_with(&self, conn: ConnId) -> Option<String> {
        let others: Vec<&str> = (self.workspaces.with_connection(conn))
            .filter(|w| w.id != self.workspace)
            .map(|w| w.name.as_str())
            .collect();
        (!others.is_empty()).then(|| others.join(", "))
    }

    // ------------------------------------------------------------- changing

    /// Shows another workspace here, asking first about what would be lost.
    pub(super) fn switch_workspace(&mut self, id: u64) {
        if id != self.workspace && self.guard(Discard::Workspace(id)) {
            self.leave_for(id);
        }
    }

    /// Closes this workspace for another.
    pub(super) fn give_way(&mut self, id: u64) {
        self.next_workspace = Some(workspace_tabs::Next {
            id,
            keep: false,
            then: workspace_tabs::Then::Nothing,
        });
    }

    /// Changes once nothing runs and no transaction is open.
    pub(super) fn leave_for(&mut self, id: u64) {
        if let Some(c) = self.consoles.iter().find(|c| c.is_busy() && !c.ending_tx) {
            self.error(trf(
                "“{console}” is still running: wait for it or stop it to change the workspace",
                &[("console", &c.title)],
            ));
            return;
        }
        let consoles = self.consoles.iter().map(|c| c.id).collect();
        if self.tx_guard(consoles, transactions::TxThen::Workspace(id)) {
            self.give_way(id);
        }
    }

    // ---------------------------------------------------------- connections

    /// Takes a connection out of this workspace, with its tabs. Their texts are in files.
    pub(super) fn hide_connection(&mut self, id: ConnId) {
        let tabs = || self.consoles.iter().filter(|c| c.conn == Some(id));
        if let Some(c) = tabs().find(|c| c.has_pending_edits() || c.is_busy() && !c.ending_tx) {
            self.error(trf(
                "“{console}” has unsaved changes or is still running",
                &[("console", &c.title)],
            ));
            return;
        }
        let tabs = self.consoles_on(id);
        if !self.tx_guard(tabs.clone(), transactions::TxThen::HideConnection(id)) {
            return;
        }
        self.autosave_consoles(None, true);
        let unsaved = |c: &Console| {
            let sql = c.table.is_none() && c.ddl.is_none() && c.routine.is_none();
            let saved = c.file.as_ref().map(|f| f.saved);
            sql && !c.text.trim().is_empty()
                && saved != Some(crate::saved_consoles::text_hash(&c.text))
        };
        if (self.consoles.iter()).any(|c| c.conn == Some(id) && unsaved(c)) {
            return; // Autosave said why.
        }
        for tab in tabs {
            if let Some(i) = self.consoles.iter().position(|c| c.id == tab) {
                self.remove_console(i, true);
            }
        }
        self.closed_tabs.forget_connection(id);
        self.cancel_startup_table(id);
        self.worker.send(Request::Disconnect(id));
        let name = self.conn(id).map(|c| c.cfg.name.clone());
        self.conns.retain(|c| c.cfg.id != id);
        self.session_monitors.retain(|m| m.conn != id);
        if (self.object_browser.scope.as_ref()).is_some_and(|s| s.conn == id) {
            self.object_browser.scope = None;
        }
        if let Some(w) = self.workspaces.get_mut(self.workspace) {
            w.connections.retain(|c| *c != id);
        }
        self.write_connections(&[], &[]);
        if self.workspaces.with_connection(id).next().is_none() {
            self.info(trf(
                "“{name}” is in no workspace now. It can be added again in Manage Workspaces…",
                &[("name", &name.unwrap_or_default())],
            ));
        }
    }

    /// Adds a connection to a workspace or takes it out; says why it cannot.
    pub(super) fn set_connection(
        &mut self,
        workspace: u64,
        conn: ConnId,
        on: bool,
    ) -> Option<String> {
        if self.elsewhere(workspace) {
            return Some(tr("It is open in another window: change it there").into());
        }
        if workspace != self.workspace
            && let Some(error) = self.in_hidden(workspace, |app| {
                // A question would be asked where nobody sees it.
                let tab = app
                    .consoles
                    .iter()
                    .find(|c| c.conn == Some(conn) && c.may_hold_tx());
                match tab.filter(|_| !on) {
                    Some(c) => Some(trf(
                        "“{console}” has unsaved changes or is still running",
                        &[("console", &c.title)],
                    )),
                    None => app.set_connection(workspace, conn, on),
                }
            })
        {
            return error;
        }
        if workspace == self.workspace {
            if !on {
                self.status_msg = None;
                self.hide_connection(conn);
                let failed = self.status_msg.as_ref().filter(|(_, error)| *error);
                return failed.map(|(message, _)| message.clone());
            }
            if self.conn(conn).is_none() {
                let cfg = config::load_connections(&[conn]);
                self.conns.extend(cfg.into_iter().map(ConnState::new));
            }
        } else if !on && let Err(e) = self.drop_saved_tabs(workspace, conn) {
            return Some(trf(
                "Could not save: {error}",
                &[("error", &format!("{e:#}"))],
            ));
        }
        if let Some(w) = self.workspaces.get_mut(workspace) {
            w.connections.retain(|c| *c != conn);
            if on {
                w.connections.push(conn);
            }
        }
        self.write_connections(&[], &[]);
        None
    }

    /// Takes a connection's tabs out of a workspace that is not open. Left there without it,
    /// they would take their files out of the connection's folder.
    fn drop_saved_tabs(&self, workspace: u64, conn: ConnId) -> anyhow::Result<()> {
        let Some(file) = self.workspaces.file(workspace, "state.json") else {
            return Ok(());
        };
        let mut state: WorkspaceState = workspace::read(&file);
        rescue(state.consoles.iter().filter(|t| t.conn == Some(conn)))?;
        state.consoles.retain(|t| t.conn != Some(conn));
        workspace::write(&file, &state, &mut String::new())
    }

    pub(super) fn delete_workspace(&mut self, id: u64) -> anyhow::Result<()> {
        if let Some(instance) = &mut self.instance {
            let free = instance.claim(id);
            anyhow::ensure!(free, tr("Close its window to delete it"));
        }
        let deleted = self.delete_files(id);
        if let Some(instance) = &mut self.instance {
            match deleted {
                Ok(()) => instance.forget(id),
                Err(_) => instance.release(id),
            }
        }
        deleted
    }

    fn delete_files(&mut self, id: u64) -> anyhow::Result<()> {
        if let Some(file) = self.workspaces.file(id, "state.json") {
            let state: WorkspaceState = workspace::read(&file);
            rescue(state.consoles.iter())?;
        }
        self.workspaces.delete(id)?;
        self.refresh_saved_consoles();
        Ok(())
    }

    // -------------------------------------------------------------- windows

    /// The workspace's name in the title bar, with the menu to change it.
    pub(super) fn workspace_button(&mut self, ui: &mut Ui) {
        let Some(current) = self.workspaces.get(self.workspace) else {
            return;
        };
        let mut name: String = current.name.chars().take(32).collect();
        if name.len() < current.name.len() {
            name.push('…');
        }
        let resp = workspace_widget(ui, current.id, &current.name, &name);
        let resp = resp.on_hover_text(tr("Workspace"));
        egui::Popup::menu(&resp).show(|ui| {
            crate::ui::theme::menu(ui);
            ui.set_min_width(220.0);
            let (mut chosen, mut in_tab, mut in_window) = (None, None, None);
            let hint = if self.has_windows() {
                tr("Middle click: in a new tab. Shift+click: in a new window")
            } else {
                tr("Middle click: in a new tab")
            };
            egui::ScrollArea::vertical()
                .max_height(400.0)
                .show(ui, |ui| {
                    for w in self.workspaces.all() {
                        let mut row = workspace_row(ui, w, w.id == self.workspace);
                        if w.id != self.workspace {
                            row = row.on_hover_text(hint);
                        }
                        if row.clicked() && ui.input(|i| i.modifiers.shift) {
                            in_window = Some(w.id);
                        } else if row.clicked() {
                            chosen = Some(w.id);
                        } else if row.middle_clicked() {
                            in_tab = Some(w.id);
                        }
                    }
                });
            ui.separator();
            if ui.button(tr("Open Folder…")).clicked() {
                ui.close();
                self.pick_workspace_folder();
            }
            if ui.button(tr("New Workspace…")).clicked() {
                self.new_workspace();
                ui.close();
            }
            if ui.button(tr("Manage Workspaces…")).clicked() {
                self.manage_workspaces();
                ui.close();
            }
            if let Some(id) = chosen {
                ui.close();
                self.open_workspace(id);
            }
            if let Some(id) = in_tab {
                ui.close();
                self.open_workspace_in(id, workspace_tabs::OpenIn::NewTab);
            }
            if let Some(id) = in_window {
                ui.close();
                self.open_workspace_in(id, workspace_tabs::OpenIn::NewWindow);
            }
        });
    }

    pub(super) fn new_workspace(&mut self) {
        self.workspace_window = Some(Window::new(self.new_workspace_view(), String::new()));
    }

    fn new_workspace_view(&self) -> View {
        let location = self.projects_folder.clone();
        View::New {
            connections: Vec::new(),
            folder: NewFolder {
                location: location.unwrap_or_else(projects_folder),
                ..Default::default()
            },
        }
    }

    pub(super) fn manage_workspaces(&mut self) {
        let selected = self.workspace;
        let name = self
            .workspaces
            .get(selected)
            .map_or_else(String::new, |w| w.name.clone());
        self.workspace_window = Some(Window::new(View::Manage { selected }, name));
    }

    pub(super) fn show_workspace_window(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        let Some(mut window) = self.workspace_window.take() else {
            return;
        };
        let width = 560.0_f32.min(ctx.content_rect().width() - 60.0);
        let resp = egui::Modal::new(egui::Id::new("workspaces"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(match window.view {
                    View::Manage { .. } => width,
                    _ => width.min(420.0),
                });
                let act = match window.view {
                    View::New { .. } => new_view(ui, &mut window, &self.workspaces),
                    View::Manage { selected } => self.manage_view(ui, &mut window, selected),
                    View::Delete { workspace } => self.delete_view(ui, workspace),
                };
                if let Some(error) = &window.error {
                    ui.add_space(8.0);
                    ui.label(RichText::new(error).color(theme::pal(ui).error));
                }
                act
            });
        // Another question is asked over this window: its keys are not for this one.
        let asking = self.tx_prompt.is_some();
        let closed = resp.should_close() && !asking;
        let act = resp.inner.or(closed.then_some(Act::Close));
        if self.workspace_act(&mut window, act) {
            self.workspace_window = Some(window);
        }
    }

    /// Does what was chosen; `false` closes the window.
    fn workspace_act(&mut self, window: &mut Window, act: Option<Act>) -> bool {
        let Some(act) = act else {
            return true;
        };
        window.error = None;
        match act {
            Act::Close => match window.view {
                View::Delete { workspace } => {
                    window.view = View::Manage {
                        selected: workspace,
                    };
                }
                _ => {
                    self.write_connections(&[], &[]);
                    return false;
                }
            },
            Act::NewView => *window = Window::new(self.new_workspace_view(), String::new()),
            Act::Create => {
                let View::New {
                    connections,
                    folder,
                } = &mut window.view
                else {
                    return false;
                };
                let path = folder.path(&window.name);
                if let Some(path) = &path
                    && let Err(e) = std::fs::create_dir_all(path)
                {
                    window.error = Some(trf(
                        "Could not create {path}: {error}",
                        &[("path", &path.display()), ("error", &e)],
                    ));
                    return true;
                }
                let location = folder.location.trim().to_owned();
                self.projects_folder = Some(location).filter(|l| *l != projects_folder());
                let connections = std::mem::take(connections);
                let id = self.workspaces.add(&window.name, connections);
                if let Some(path) = path
                    && let Some(w) = self.workspaces.get_mut(id)
                {
                    w.folders.push(path);
                    self.show_files = true;
                }
                self.write_connections(&[], &[]);
                self.open_workspace(id);
                return false;
            }
            Act::Select(id) => {
                window.view = View::Manage { selected: id };
                window.name = self
                    .workspaces
                    .get(id)
                    .map_or_else(String::new, |w| w.name.clone());
            }
            Act::Rename => {
                if let View::Manage { selected } = window.view
                    && !window.name.trim().is_empty()
                    && let Some(w) = self.workspaces.get_mut(selected)
                {
                    w.name = window.name.trim().to_owned();
                }
            }
            Act::Toggle(id, conn, on) => window.error = self.set_connection(id, conn, on),
            Act::AskDelete(id) => window.view = View::Delete { workspace: id },
            Act::Delete(id) => {
                let deleted = self.delete_workspace(id);
                window.error = deleted.err().map(|e| {
                    trf(
                        "Could not delete the workspace: {error}",
                        &[("error", &format!("{e:#}"))],
                    )
                });
                let shown = if window.error.is_none() {
                    self.workspace
                } else {
                    id
                };
                window.view = View::Manage { selected: shown };
                window.name = self
                    .workspaces
                    .get(shown)
                    .map_or_else(String::new, |w| w.name.clone());
            }
        }
        true
    }

    fn manage_view(&self, ui: &mut Ui, window: &mut Window, selected: u64) -> Option<Act> {
        let p = theme::pal(ui);
        let mut act = None;
        ui.label(RichText::new(tr("Workspaces")).font(theme::bold(15.0)));
        ui.add_space(10.0);
        let size = vec2(ui.available_width(), 300.0);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.set_min_height(size.y);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                vec2(180.0, size.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let list = egui::ScrollArea::vertical().id_salt("workspaces");
                    list.auto_shrink([false, false]).show(ui, |ui| {
                        for w in self.workspaces.all() {
                            if workspace_row(ui, w, w.id == selected).clicked() {
                                act = Some(Act::Select(w.id));
                            }
                        }
                    });
                },
            );
            let x = ui.cursor().left() + 10.0;
            let line = egui::Stroke::new(1.0, p.separator);
            ui.painter().vline(x, ui.max_rect().y_range(), line);
            ui.add_space(22.0);
            let right = vec2(ui.available_width(), size.y);
            ui.allocate_ui_with_layout(right, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if name_field(ui, window).changed() {
                    act = Some(Act::Rename);
                }
                ui.add_space(6.0);
                let chosen = self
                    .workspaces
                    .get(selected)
                    .map_or(&[][..], |w| &w.connections);
                let used = |id| self.workspaces.with_connection(id).next().is_some();
                if let Some((id, on)) = connection_list(ui, &window.connections, chosen, used) {
                    act = Some(Act::Toggle(selected, id, on));
                }
            });
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if theme::secondary_button(ui, tr("New Workspace…")).clicked() {
                act = Some(Act::NewView);
            }
            let elsewhere = self.elsewhere(selected);
            let here = self.tabs.ids.contains(&selected);
            ui.add_enabled_ui(!here && !elsewhere, |ui| {
                let button = theme::secondary_button(ui, tr("Delete…"));
                let button = button.on_disabled_hover_text(if selected == self.workspace {
                    tr("Change to another workspace to delete it")
                } else if elsewhere {
                    tr("Close its window to delete it")
                } else {
                    tr("Close its tab to delete it")
                });
                if button.clicked() {
                    act = Some(Act::AskDelete(selected));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::primary_button(ui, tr("Close")).clicked() {
                    act = Some(Act::Close);
                }
            });
        });
        act
    }

    fn delete_view(&self, ui: &mut Ui, id: u64) -> Option<Act> {
        let name = self.workspaces.get(id).map_or("", |w| &w.name);
        ui.label(RichText::new(tr("Delete workspace")).font(theme::bold(15.0)));
        ui.add_space(8.0);
        ui.label(trf(
            "Delete “{name}” with its tabs and dashboards? This action cannot be undone.",
            &[("name", &name)],
        ));
        ui.add_space(6.0);
        ui.label(tr(
            "Its connections, their passwords and the .sql files are kept.",
        ));
        ui.add_space(16.0);
        let mut act = None;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if theme::primary_button(ui, tr("Delete")).clicked() {
                act = Some(Act::Delete(id));
            }
            if theme::secondary_button(ui, tr("Cancel")).clicked() {
                act = Some(Act::Close);
            }
        });
        act
    }
}

fn new_view(ui: &mut Ui, window: &mut Window, store: &Store) -> Option<Act> {
    let mut act = None;
    ui.label(RichText::new(tr("New workspace")).font(theme::bold(15.0)));
    ui.add_space(10.0);
    let field = name_field(ui, window);
    let mut ready = !window.name.trim().is_empty();
    if let View::New { folder, .. } = &mut window.view {
        ui.add_space(8.0);
        ready &= folder_field(ui, folder, &window.name, store);
    }
    if field.lost_focus() && ready && ui.input(|i| i.key_pressed(Key::Enter)) {
        act = Some(Act::Create);
    }
    ui.add_space(10.0);
    if let View::New { connections, .. } = &mut window.view
        && !window.connections.is_empty()
    {
        ui.allocate_ui(vec2(ui.available_width(), 220.0), |ui| {
            let list = connection_list(ui, &window.connections, connections, |_| true);
            if let Some((id, on)) = list {
                connections.retain(|c| *c != id);
                if on {
                    connections.push(id);
                }
            }
        });
    }
    ui.add_space(14.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_enabled_ui(ready, |ui| {
            if theme::primary_button(ui, tr("Create")).clicked() {
                act = Some(Act::Create);
            }
        });
        if theme::secondary_button(ui, tr("Cancel")).clicked() {
            act = Some(Act::Close);
        }
    });
    act
}

/// Where the folder goes, and what is there; `false` if it cannot go there.
fn folder_field(ui: &mut Ui, folder: &mut NewFolder, name: &str, store: &Store) -> bool {
    let p = theme::pal(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let field = egui::TextEdit::singleline(&mut folder.location)
            .hint_text(tr("Location: none, without a folder"))
            .desired_width(ui.available_width() - 32.0)
            .margin(vec2(8.0, 5.0));
        ui.add(field).on_hover_text(tr("Location"));
        let browse =
            theme::icon_button_sized(ui, Ico::Folder, true, tr("Choose the location"), 28.0);
        if browse.clicked() {
            let mut dialog = rfd::FileDialog::new().set_title(tr("Choose the location"));
            // The place may not have been made yet.
            let there = std::path::Path::new(folder.location.trim());
            if let Some(there) = there.ancestors().find(|f| f.is_dir()) {
                dialog = dialog.set_directory(there);
            }
            if let Some(picked) = dialog.pick_folder() {
                folder.location = picked.display().to_string();
            }
        }
    });
    ui.add_space(4.0);
    let small = |text: String, color| RichText::new(text).size(theme::ui_px(12.0)).color(color);
    if name.trim().is_empty() && !folder.location.trim().is_empty() {
        // The line stays, for the window not to jump at the first letter.
        ui.label(small(" ".into(), p.muted));
        return true;
    }
    let Some((path, found)) = folder.look(name, store) else {
        let text =
            tr("Files can be added later. Without a folder it is not in the recent projects");
        ui.label(small(text.into(), p.muted));
        return true;
    };
    let at = path.display();
    let (text, color) = match found {
        Found::Free => (trf("{path} will be created", &[("path", &at)]), p.muted),
        Found::Exists => (
            trf("{path} exists and will be used", &[("path", &at)]),
            p.muted,
        ),
        Found::Used(name) => (
            trf("“{name}” already has this folder", &[("name", name)]),
            p.error,
        ),
        Found::Wrong => (
            trf("{path} is not a full path to a folder", &[("path", &at)]),
            p.error,
        ),
    };
    ui.label(small(text, color));
    !matches!(found, Found::Used(_) | Found::Wrong)
}

fn name_field(ui: &mut Ui, window: &mut Window) -> egui::Response {
    let field = ui.add(
        egui::TextEdit::singleline(&mut window.name)
            .hint_text(tr("Name"))
            .desired_width(f32::INFINITY)
            .margin(vec2(8.0, 5.0)),
    );
    if std::mem::take(&mut window.focus) {
        field.request_focus();
    }
    field
}

/// The first letters of the name's first two words, or of its only one.
fn initials(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric());
    let first = |w: &str| w.chars().next();
    let letters = words.filter_map(first).take(2);
    letters.flat_map(char::to_uppercase).collect()
}

/// The workspace's mark: its initials on a color of its own, the same in every theme.
fn badge(ui: &Ui, rect: Rect, id: u64, name: &str) {
    const COLORS: [(u8, u8, u8); 8] = [
        (0x3B, 0x7A, 0x57),
        (0x35, 0x6F, 0xB3),
        (0x8A, 0x55, 0xA8),
        (0xB3, 0x5C, 0x2E),
        (0x2B, 0x7F, 0x8C),
        (0xB0, 0x47, 0x6B),
        (0x5C, 0x62, 0xB5),
        (0x7D, 0x72, 0x2A),
    ];
    let (r, g, b) = COLORS[(id.saturating_sub(1) % COLORS.len() as u64) as usize];
    ui.painter()
        .rect_filled(rect, 4.0, egui::Color32::from_rgb(r, g, b));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initials(name),
        theme::title(rect.height() * 0.5),
        egui::Color32::WHITE,
    );
}

/// The workspace in the title bar: its mark, its name (`shown`, shortened) and an arrow.
fn workspace_widget(ui: &mut Ui, id: u64, name: &str, shown: &str) -> egui::Response {
    let p = theme::pal(ui);
    let text = (ui.painter()).layout_no_wrap(shown.to_owned(), theme::title(13.0), p.text);
    let width = 6.0 + 20.0 + 8.0 + text.size().x + 4.0 + 14.0 + 6.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 6.0, p.pressed);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    let y = rect.center().y;
    let mark = Rect::from_min_size(pos2(rect.left() + 6.0, y - 10.0), vec2(20.0, 20.0));
    badge(ui, mark, id, name);
    let x = mark.right() + 8.0;
    let arrow = pos2(x + text.size().x + 4.0, y - 7.0);
    ui.painter()
        .galley(pos2(x, y - text.size().y / 2.0), text, p.text);
    icons::paint(
        ui.painter(),
        Rect::from_min_size(arrow, vec2(14.0, 14.0)),
        Ico::ChevronDown,
        p.muted,
        &p,
        true,
    );
    resp
}

fn workspace_row(ui: &mut Ui, workspace: &workspace::Workspace, selected: bool) -> egui::Response {
    let name = workspace.name.as_str();
    let p = theme::pal(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, 6.0, p.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.row_hover);
    }
    let text = egui::WidgetText::from(name).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        rect.width() - 42.0,
        FontId::proportional(crate::ui::theme::ui_px(13.0)),
    );
    let mark = pos2(rect.left() + 8.0, rect.center().y - 9.0);
    let mark = Rect::from_min_size(mark, vec2(18.0, 18.0));
    badge(ui, mark, workspace.id, name);
    let at = pos2(mark.right() + 8.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, p.text);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name)
    });
    resp
}

/// Every connection, with those `chosen` checked. Returns the one just changed.
fn connection_list(
    ui: &mut Ui,
    all: &[Row],
    chosen: &[ConnId],
    used: impl Fn(ConnId) -> bool,
) -> Option<(ConnId, bool)> {
    let p = theme::pal(ui);
    let mut changed = None;
    ui.label(RichText::new(tr("Connections")).color(p.muted));
    egui::ScrollArea::vertical()
        .id_salt("workspace_connections")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for c in all {
                ui.horizontal(|ui| {
                    let mut on = chosen.contains(&c.id);
                    if theme::checkbox(ui, &mut on, &c.name).changed() {
                        changed = Some((c.id, on));
                    }
                    let mut about = c.driver.label().to_owned();
                    if !used(c.id) {
                        about = format!("{about} · {}", tr("in no workspace"));
                    }
                    ui.label(RichText::new(about).color(p.muted));
                });
            }
        });
    changed
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ui::console::navigation::{Binding, Command};
    use egui_kittest::kittest::Queryable as _;

    #[derive(Default)]
    struct Storage(HashMap<String, String>);

    impl eframe::Storage for Storage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    pub(in crate::app) struct Folder(pub std::path::PathBuf);

    impl Folder {
        pub fn new() -> Self {
            let name = format!("datacraft-app-workspaces-{}", uuid::Uuid::new_v4());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        pub fn reopen(&self) -> Store {
            self.store(&[])
        }

        fn store(&self, connections: &[ConnId]) -> Store {
            Store::open(self.0.clone(), connections.to_vec(), |_| Ok(()))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Two connections in the first workspace, the second one also in "Shop".
    pub(in crate::app) fn app(folder: &Folder) -> (DataCraftApp, [ConnId; 2], u64) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let base = NEXT.fetch_add(10, std::sync::atomic::Ordering::Relaxed) + 700_000;
        let conns = [base, base + 1];
        let configs = conns.map(|id| {
            let mut cfg = ConnectionConfig::new(id, Driver::Sqlite);
            cfg.name = format!("db {}", id - base);
            cfg.file_path = ":memory:".into();
            cfg
        });
        config::update_connections(&configs, &[]).unwrap();
        let mut store = folder.store(&conns);
        let shop = store.add("Shop", vec![conns[1]]);
        store.save().unwrap();
        let ctx = egui::Context::default();
        let mut app = DataCraftApp::open(&ctx, Settings::default(), store, workspace::FIRST, false);
        app.projects_folder = Some(folder.0.join("projects").display().to_string());
        (app, conns, shop)
    }

    fn change(app: &mut DataCraftApp, id: u64) {
        app.switch_workspace(id);
        app.change_workspace(&egui::Context::default());
    }

    fn texts(app: &DataCraftApp) -> Vec<&str> {
        app.consoles.iter().map(|c| c.text.as_str()).collect()
    }

    /// As every version before workspaces saved it: one value with all the fields.
    fn old_value(state: &WorkspaceState, settings: &Settings) -> String {
        let mut storage = Storage::default();
        eframe::set_value(&mut storage, "state", state);
        eframe::set_value(&mut storage, "settings", settings);
        let state = storage.0["state"].strip_suffix(')').unwrap().to_owned();
        let settings = storage.0["settings"].strip_prefix('(').unwrap();
        format!("{state},{settings}")
    }

    #[test]
    fn an_older_version_leaves_everything_to_the_first_workspace() {
        let mut app = super::super::tests::tabs_app();
        app.consoles[0].text = "SELECT 42;".into();
        app.consoles[1].pinned = true;
        app.max_rows = 77;
        app.dark = true;
        app.navigation.settings.line_numbers = !app.navigation.settings.line_numbers;
        let lines = app.navigation.settings.line_numbers;
        let mut storage = Storage::default();
        let value = old_value(&app.workspace_state(), &app.settings());
        storage.0.insert(STORAGE_KEY.into(), value.clone());

        let folder = Folder::new();
        let old = folder.0.join("dashboards.json");
        std::fs::write(&old, "{}").unwrap();
        let store = Store::open(folder.0.clone(), vec![], |s| {
            std::fs::create_dir_all(folder.0.join("workspaces/1")).unwrap();
            migrate(s, Some(&storage), &old)
        });
        let settings: Settings = workspace::read(&store.settings_file().unwrap());
        assert_eq!((settings.max_rows, settings.islands_dark), (77, true));
        assert!(store.file(1, "dashboards.json").unwrap().exists());
        assert!(old.exists() && storage.0[STORAGE_KEY] == value, "both stay");
        let ctx = egui::Context::default();
        let app = DataCraftApp::open(&ctx, settings, store, 1, false);
        assert_eq!(texts(&app), ["SELECT 42;", "", "", ""]);
        assert!(app.consoles[1].pinned && app.active == 1);
        assert_eq!(app.navigation.settings.line_numbers, lines);
        assert_eq!(app.workspaces.get(1).unwrap().name, tr("Default"));
    }

    #[test]
    fn unknown_navigation_bindings_preserve_saved_tabs() {
        let mut app = super::super::tests::tabs_app();
        app.consoles[0].text = "SELECT 42;".into();
        for (command, key) in [
            (Command::Context, Key::J),
            (Command::Structure, Key::K),
            (Command::Bookmarks, Key::H),
        ] {
            app.consoles[0].navigation.saved.bindings.push(Binding {
                command,
                shortcut: egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, key),
            });
        }
        app.active = 0;
        app.navigation.settings =
            console::navigation::Settings::from(&app.consoles[0].navigation.saved);
        let mut storage = Storage::default();
        eframe::set_value(&mut storage, "legacy", &app.consoles[0].navigation.saved);
        let state = app.workspace_state();
        for legacy in [false, true] {
            let mut settings = app.settings();
            if legacy {
                settings.editor_settings = None;
            }
            let mut value = old_value(&state, &settings);
            if legacy {
                let saved = format!("editor_navigation:{}", storage.0["legacy"]);
                value = value.replace("editor_navigation:(bookmarks:[])", &saved);
            }
            value = value
                .replace("command:Context", "command:RemovedCommand")
                .replace("logical_key:K", "logical_key:RemovedKey");
            storage.0.insert(STORAGE_KEY.into(), value);
            let folder = Folder::new();
            let none = folder.0.join("none.json");
            let store = Store::open(folder.0.clone(), vec![], |s| {
                migrate(s, Some(&storage), &none)
            });
            let state: WorkspaceState = workspace::read(&store.file(1, "state.json").unwrap());
            assert_eq!(state.consoles.len(), 4);
            assert_eq!(state.consoles[0].text, "SELECT 42;");
            let settings: Settings = workspace::read(&store.settings_file().unwrap());
            let bindings = settings.editor_settings.unwrap().bindings;
            assert_eq!(bindings.len(), 1, "legacy: {legacy}");
            assert_eq!(bindings[0].command, Command::Bookmarks);
        }
    }

    #[test]
    fn each_workspace_has_its_tabs_and_connections() {
        let folder = Folder::new();
        let (mut app, [first, both], shop) = app(&folder);
        assert_eq!(app.conns.len(), 2);
        app.new_console(Some(first), None, "SELECT 1".into());
        app.new_console(Some(both), None, "SELECT 2".into());
        app.dashboards.new_dashboard();
        app.max_rows = 55;
        let ids: Vec<u64> = app.consoles.iter().map(|c| c.id).collect();

        change(&mut app, shop);
        assert_eq!(app.workspace, shop);
        assert_eq!(app.conns.len(), 1);
        assert_eq!(app.conns[0].cfg.id, both);
        assert!(app.consoles.is_empty());
        assert_eq!(app.max_rows, 55, "settings are shared");
        app.new_console(Some(both), None, "SELECT 3".into());
        assert!(!ids.contains(&app.consoles[0].id), "egui knows tabs by id");
        // A change to the shared connection is there for both.
        let mut cfg = app.conns[0].cfg.clone();
        cfg.name = "renamed".into();
        app.save_connection(cfg);

        change(&mut app, workspace::FIRST);
        assert_eq!(texts(&app), ["SELECT 1", "SELECT 2"]);
        assert_eq!(app.conn(both).unwrap().cfg.name, "renamed");
        assert!(app.conn(first).is_some(), "not lost by the other workspace");
        change(&mut app, shop);
        assert_eq!(texts(&app), ["SELECT 3"]);

        // The one open last opens at the next start.
        assert!(app.save_workspace());
        assert_eq!(folder.store(&[]).startup(None), shop);
        app.delete_connection(both);
        assert!(app.workspaces.with_connection(both).next().is_none());
        let saved = config::saved_connections();
        assert!(saved.iter().any(|c| c.id == first) && saved.iter().all(|c| c.id != both));
    }

    #[test]
    fn a_running_statement_or_an_open_transaction_keeps_the_workspace() {
        let folder = Folder::new();
        let (mut app, [first, _], shop) = app(&folder);
        app.new_console(Some(first), None, "SELECT 1".into());
        app.consoles[0].running = true;
        change(&mut app, shop);
        assert_eq!(app.workspace, workspace::FIRST);
        assert!(app.status_msg.as_ref().unwrap().1);
        app.consoles[0].running = false;
        app.consoles[0].manual_tx = true;
        app.consoles[0].tx = Some(crate::worker::TxInfo {
            began: Instant::now(),
            statements: 1,
            aborted: false,
        });
        change(&mut app, shop);
        assert_eq!(app.workspace, workspace::FIRST);
        let prompt = app.tx_prompt.take().unwrap();
        assert_eq!(prompt.then, transactions::TxThen::Workspace(shop));
        app.consoles[0].tx = None;
        app.consoles[0].manual_tx = false;
        change(&mut app, shop);
        assert_eq!(app.workspace, shop);
    }

    #[test]
    fn taking_a_connection_out_keeps_it_and_its_files() {
        let folder = Folder::new();
        let (mut app, [first, both], shop) = app(&folder);
        app.new_console(Some(first), None, "SELECT 'one'".into());
        app.new_console(Some(both), None, "SELECT 'two'".into());
        app.autosave_consoles(None, true);
        let file = |app: &DataCraftApp, i: usize| app.consoles[i].file.clone().unwrap().path;
        let one = file(&app, 0);
        assert_eq!(app.set_connection(workspace::FIRST, first, false), None);
        assert_eq!(texts(&app), ["SELECT 'two'"]);
        assert!(app.conn(first).is_none());
        assert_eq!(std::fs::read_to_string(&one).unwrap(), "SELECT 'one'");
        assert!(config::saved_connections().iter().any(|c| c.id == first));
        assert_eq!(app.set_connection(workspace::FIRST, first, true), None);
        assert!(app.conn(first).is_some());

        // From one that is not open: its tab must not take the file along.
        let two = file(&app, 0);
        change(&mut app, shop);
        assert_eq!(app.set_connection(workspace::FIRST, both, false), None);
        change(&mut app, workspace::FIRST);
        assert!(app.consoles.is_empty() && app.conn(both).is_none());
        app.autosave_consoles(None, true);
        assert!(two.exists());
    }

    #[test]
    fn deleting_a_workspace_keeps_its_connections_and_texts() {
        let folder = Folder::new();
        let (mut app, [_, both], shop) = app(&folder);
        change(&mut app, shop);
        app.new_console(Some(both), Some("only here".into()), "SELECT 'text'".into());
        change(&mut app, workspace::FIRST);
        let path = crate::saved_consoles::dir(Some(both)).join("only here.sql");
        std::fs::remove_file(&path).unwrap();
        app.delete_workspace(shop).unwrap();
        assert_eq!(app.workspaces.all().len(), 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "SELECT 'text'");
        assert!(app.conn(both).is_some());
        assert!(app.delete_workspace(workspace::FIRST).is_err());
    }

    #[test]
    fn a_workspace_is_marked_with_its_initials() {
        assert_eq!(initials("demo project"), "DP");
        assert_eq!(initials("shop_live (old)"), "SL");
        assert_eq!(initials("Default"), "D");
        assert_eq!(initials("ștefan"), "Ș");
        assert_eq!(initials("--"), "");
    }

    #[test]
    fn a_workspace_is_created_and_managed_in_its_windows() {
        let folder = Folder::new();
        let (mut app, _, shop) = app(&folder);
        app.tabs.open_in = workspace_tabs::OpenIn::ThisWindow;
        app.new_workspace();
        let mut h = navigation::tests::harness(app);
        h.run_steps(3);
        h.event(egui::Event::Text("Billing".into()));
        h.run_steps(2);
        h.get_by_label(tr("Create")).click();
        h.run_steps(2);
        let ctx = h.ctx.clone();
        h.state_mut().change_workspace(&ctx); // The harness has no `logic`.
        h.run_steps(2);
        let billing = h.state().workspace;
        assert_eq!(h.state().workspaces.get(billing).unwrap().name, "Billing");
        assert!(h.state().conns.is_empty() && h.state().workspace_window.is_none());
        let made = folder.0.join("projects").join("Billing");
        assert!(made.is_dir());
        assert_eq!(h.state().folders(), [made]);

        h.state_mut().manage_workspaces();
        h.run_steps(3);
        h.get_by_label("Shop").click();
        h.run_steps(3);
        h.get_by_label(tr("Delete…")).click();
        h.run_steps(3);
        h.get_by_label(tr("Delete")).click();
        h.run_steps(3);
        assert!(h.state().workspaces.get(shop).is_none());
        assert_eq!(h.state().workspace, billing);
        h.get_by_label(tr("Close")).click();
        h.run_steps(3);
        assert!(h.state().workspace_window.is_none());
    }

    #[test]
    fn a_new_workspace_says_what_is_in_its_folder() {
        let dir = Folder::new();
        let mut store = dir.store(&[]);
        let mut folder = NewFolder {
            location: dir.0.display().to_string(),
            ..Default::default()
        };
        let mut found = |name: &str, store: &Store| folder.look(name, store).cloned().unwrap();
        assert!(found("a/b", &store) == (dir.0.join("a_b"), Found::Free));
        std::fs::create_dir(dir.0.join("shop")).unwrap();
        assert!(found("shop", &store).1 == Found::Exists);
        store.of_folder(&dir.0.join("store"));
        assert!(found("store", &store).1 == Found::Used("store".into()));
        std::fs::write(dir.0.join("file"), "").unwrap();
        assert!(found("file", &store).1 == Found::Wrong);
        folder.location = "projects".into();
        assert!(folder.look("shop", &store).unwrap().1 == Found::Wrong);
        folder.location = " ".into();
        assert!(folder.look("shop", &store).is_none());
    }
}
