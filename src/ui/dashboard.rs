//! Dashboard tabs: the widget grid, its toolbar and variables, the widget editor and the
//! exports (CSV, PNG and the dashboard as JSON).
//!
//! Widgets run their queries through the worker's `Execute`, on the connection's shared
//! session, under request ids from [`REQUEST_BASE`] up so their replies are told apart from
//! the consoles'.

pub mod chart;

use crate::dashboard::{
    self, COLUMNS, ChartKind, Dashboard, MAX_H, MIN_H, MIN_W, Place, REFRESH_CHOICES, Source,
    Store, Variable, Widget, WidgetKind,
};
use crate::db::{Driver, ResultSet};
use crate::i18n::{tr, trf};
use crate::saved_consoles::SavedConsole;
use crate::sql;
use crate::ui::icons::Ico;
use crate::ui::theme::{self, Palette, palette};
use crate::worker::{ConnId, Request};
use egui::{
    Align2, FontId, Key, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

/// Request ids of widget queries; console ids stay far below.
pub const REQUEST_BASE: u64 = 1 << 60;
/// Height of one grid row and the space between widgets, in points.
const ROW_H: f32 = 72.0;
const GAP: f32 = 10.0;
const HEADER_H: f32 = 30.0;
/// Auto-refresh slows down to this while DataCraft is in the background.
const BACKGROUND_REFRESH: Duration = Duration::from_secs(60);

pub fn is_dashboard_request(id: u64) -> bool {
    id >= REQUEST_BASE
}

/// A connection as the dashboards need it.
pub struct ConnInfo {
    pub id: ConnId,
    pub name: String,
    pub driver: Driver,
    pub link: Link,
    /// Database names, once the connection listed them.
    pub databases: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub enum Link {
    Connected,
    Connecting,
    Disconnected,
    Failed(String),
}

pub struct Cx<'a> {
    pub conns: &'a [ConnInfo],
    pub saved: &'a BTreeMap<ConnId, Vec<SavedConsole>>,
    pub max_rows: usize,
}

impl Cx<'_> {
    fn conn(&self, id: ConnId) -> Option<&ConnInfo> {
        self.conns.iter().find(|c| c.id == id)
    }

    fn conn_name(&self, id: Option<ConnId>) -> String {
        id.and_then(|id| self.conn(id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| tr("Choose a connection").to_string())
    }
}

/// What the app does for the dashboards.
pub enum DashAction {
    Send(Box<Request>),
    Connect(ConnId),
    Message(String, bool),
}

/// Who a widget query is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Widget(u64, u64),
    Preview,
}

/// The last run of a widget.
#[derive(Default)]
struct WidgetData {
    result: Option<ResultSet>,
    error: Option<String>,
    /// Request in flight.
    request: Option<u64>,
    /// Waits for its connection to open.
    waiting: bool,
    updated: Option<chrono::DateTime<chrono::Local>>,
}

impl WidgetData {
    fn busy(&self) -> bool {
        self.request.is_some() || self.waiting
    }
}

/// A widget being moved or resized.
struct Drag {
    dashboard: u64,
    widget: u64,
    resize: bool,
    start: Place,
    origin: Pos2,
}

/// "New Dashboard…", "Rename…" and "Duplicate…".
struct NameDialog {
    /// `None`: a new dashboard; else the one renamed or duplicated.
    dashboard: Option<u64>,
    duplicate: bool,
    name: String,
    focus: bool,
}

/// The widget editor ("Add Widget…" / "Edit Widget…").
struct Editor {
    dashboard: u64,
    /// `None` until saved for a new widget.
    widget: Option<u64>,
    draft: Widget,
    preview: WidgetData,
}

enum Confirm {
    DeleteDashboard(u64),
    RemoveWidget(u64, u64),
}

/// A PNG export waiting for its screenshot.
struct PngShot {
    rect: Rect,
    name: String,
}

#[derive(Default)]
pub struct Dashboards {
    pub store: Store,
    /// Open tabs, in order.
    pub open: Vec<u64>,
    /// The tab shown (`None`: a console or the Objects tab is).
    pub active: Option<u64>,
    /// `(active console, console count)` when the dashboard came to the front: when either
    /// changes, a console was opened or picked and the dashboard steps back.
    pub shown_over: Option<(usize, usize)>,
    data: HashMap<(u64, u64), WidgetData>,
    requests: HashMap<u64, Target>,
    next_request: u64,
    last_refresh: HashMap<u64, Instant>,
    drag: Option<Drag>,
    editor: Option<Editor>,
    name_dialog: Option<NameDialog>,
    confirm: Option<Confirm>,
    new_variable: Option<(u64, String)>,
    /// A variable was typed in and its widgets not refreshed yet.
    variable_typed: bool,
    /// "Export PNG…" of `(dashboard, widget)`, asked on frame `.2`: the screenshot is taken on
    /// a later frame, once the menu has closed.
    png_wanted: Option<(u64, u64, u64)>,
    /// The store changed and must be written.
    dirty: bool,
    /// The workspace's `dashboards.json` (none in demo mode or tests).
    file: Option<std::path::PathBuf>,
}

impl Dashboards {
    /// The saved dashboards, with the tabs that were open.
    pub fn load(file: std::path::PathBuf, open: Vec<u64>, active: Option<u64>) -> Self {
        let store = dashboard::load(&file);
        let open: Vec<u64> = open
            .into_iter()
            .filter(|id| store.get(*id).is_some())
            .collect();
        Self {
            active: active.filter(|id| open.contains(id)),
            open,
            store,
            file: Some(file),
            ..Default::default()
        }
    }

    /// Writes `dashboards.json` if something changed; returns the error to show, if any.
    pub fn save_if_dirty(&mut self) -> Option<String> {
        let dirty = std::mem::take(&mut self.dirty);
        let file = self.file.as_ref().filter(|_| dirty)?;
        dashboard::save(file, &self.store).err().map(|e| {
            trf(
                "Could not save the dashboards: {error}",
                &[("error", &format!("{e:#}"))],
            )
        })
    }

    /// The dashboards for the Database Explorer: id and name, by name.
    pub fn list(&self) -> Vec<(u64, String)> {
        let mut list: Vec<(u64, String)> = self
            .store
            .dashboards
            .iter()
            .map(|d| (d.id, d.name.clone()))
            .collect();
        list.sort_by_key(|(_, n)| n.to_lowercase());
        list
    }

    /// A dialog of the dashboards is open (the app's shortcuts stay off).
    pub fn has_dialog(&self) -> bool {
        self.editor.is_some()
            || self.name_dialog.is_some()
            || self.confirm.is_some()
            || self.new_variable.is_some()
    }

    pub fn name(&self, id: u64) -> Option<&str> {
        self.store.get(id).map(|d| d.name.as_str())
    }

    pub fn open_tab(&mut self, id: u64) {
        if self.store.get(id).is_none() {
            return;
        }
        if !self.open.contains(&id) {
            self.open.push(id);
        }
        self.active = Some(id);
        self.shown_over = None;
    }

    /// Closes the tab; returns the cancels of its queries in flight.
    pub fn close_tab(&mut self, id: u64) -> Vec<DashAction> {
        self.open.retain(|&d| d != id);
        if self.active == Some(id) {
            self.active = None;
        }
        self.last_refresh.remove(&id);
        let mut out = Vec::new();
        self.data.retain(|(d, _), data| {
            if *d == id
                && let Some(request) = data.request
            {
                out.push(DashAction::Send(Box::new(Request::Cancel {
                    console: request,
                })));
            }
            *d != id
        });
        self.requests
            .retain(|_, t| !matches!(t, Target::Widget(d, _) if *d == id));
        out
    }

    pub fn new_dashboard(&mut self) {
        self.name_dialog = Some(NameDialog {
            dashboard: None,
            duplicate: false,
            name: self.store.free_name(tr("Dashboard")),
            focus: true,
        });
    }

    pub fn rename_dashboard(&mut self, id: u64) {
        if let Some(d) = self.store.get(id) {
            self.name_dialog = Some(NameDialog {
                dashboard: Some(id),
                duplicate: false,
                name: d.name.clone(),
                focus: true,
            });
        }
    }

    pub fn duplicate_dashboard(&mut self, id: u64) {
        if let Some(d) = self.store.get(id) {
            self.name_dialog = Some(NameDialog {
                dashboard: Some(id),
                duplicate: true,
                name: self.store.free_name(&d.name),
                focus: true,
            });
        }
    }

    pub fn delete_dashboard(&mut self, id: u64) {
        self.confirm = Some(Confirm::DeleteDashboard(id));
    }

    /// "Export…": the dashboard to a JSON file.
    pub fn export_dashboard(&mut self, id: u64, cx: &Cx) -> Option<DashAction> {
        let d = self.store.get(id)?;
        let path = rfd::FileDialog::new()
            .set_title(tr("Export Dashboard"))
            .add_filter("JSON", &["json"])
            .set_file_name(format!(
                "{}.json",
                crate::saved_consoles::file_stem(&d.name)
            ))
            .save_file()?;
        let result = dashboard::export_json(d, |c| cx.conn(c).map(|c| c.name.clone()))
            .and_then(|json| Ok(std::fs::write(&path, json)?));
        Some(match result {
            Ok(()) => DashAction::Message(
                trf("Dashboard exported to {path}", &[("path", &path.display())]),
                false,
            ),
            Err(e) => DashAction::Message(
                trf("Could not export the dashboard: {error}", &[("error", &e)]),
                true,
            ),
        })
    }

    /// "Import…": a dashboard from a JSON file, opened in a tab.
    pub fn import_dashboard(&mut self, cx: &Cx) -> Option<DashAction> {
        let path = rfd::FileDialog::new()
            .set_title(tr("Import Dashboard"))
            .add_filter("JSON", &["json"])
            .pick_file()?;
        let local: Vec<(ConnId, String)> =
            cx.conns.iter().map(|c| (c.id, c.name.clone())).collect();
        let imported = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|json| dashboard::import_json(&json, &local));
        Some(match imported {
            Ok(d) => {
                let missing = d
                    .widgets
                    .iter()
                    .filter(|w| w.kind.queries() && w.conn.is_none())
                    .count();
                let id = self.store.insert(d);
                self.dirty = true;
                self.open_tab(id);
                if missing > 0 {
                    DashAction::Message(
                        trf(
                            "Dashboard imported. {n} widgets have no matching connection: edit them to choose one",
                            &[("n", &missing)],
                        ),
                        true,
                    )
                } else {
                    DashAction::Message(tr("Dashboard imported").to_string(), false)
                }
            }
            Err(e) => DashAction::Message(
                trf("Could not import the dashboard: {error}", &[("error", &e)]),
                true,
            ),
        })
    }

    /// A widget query finished. `false` if the request isn't a dashboard's.
    pub fn finished(
        &mut self,
        request: u64,
        results: Vec<ResultSet>,
        error: Option<String>,
    ) -> bool {
        if !is_dashboard_request(request) {
            return false;
        }
        let Some(target) = self.requests.remove(&request) else {
            return true;
        };
        let data = match target {
            Target::Widget(d, w) => self.data.get_mut(&(d, w)),
            Target::Preview => self.editor.as_mut().map(|e| &mut e.preview),
        };
        let Some(data) = data.filter(|data| data.request == Some(request)) else {
            return true;
        };
        data.request = None;
        data.updated = Some(chrono::Local::now());
        // The last result with columns: a script may set things up before its query.
        let result = results.into_iter().rev().find(|r| !r.is_command());
        match error {
            Some(e) => {
                data.error = Some(e);
                data.result = None;
            }
            None => {
                data.error = result
                    .is_none()
                    .then(|| tr("The query returned no result set").to_string());
                data.result = result;
            }
        }
        true
    }

    /// Runs the queries waiting for a connection that is now open (or failed).
    fn resume_waiting(&mut self, cx: &Cx, out: &mut Vec<DashAction>) {
        let waiting: Vec<Target> = self
            .data
            .iter()
            .filter(|(_, d)| d.waiting)
            .map(|((d, w), _)| Target::Widget(*d, *w))
            .chain(
                self.editor
                    .as_ref()
                    .filter(|e| e.preview.waiting)
                    .map(|_| Target::Preview),
            )
            .collect();
        for target in waiting {
            let Some(conn) = self.widget_of(target).and_then(|w| w.conn) else {
                continue;
            };
            let link = cx.conn(conn).map(|c| c.link.clone());
            match link {
                Some(Link::Connected) => {
                    if let Some(data) = self.data_of(target) {
                        data.waiting = false;
                    }
                    self.run(target, cx, out);
                }
                Some(Link::Connecting) => {}
                Some(Link::Failed(e)) => {
                    if let Some(data) = self.data_of(target) {
                        data.waiting = false;
                        data.error = Some(e);
                    }
                }
                Some(Link::Disconnected) | None => {
                    if let Some(data) = self.data_of(target) {
                        data.waiting = false;
                    }
                }
            }
        }
    }

    fn widget_of(&self, target: Target) -> Option<&Widget> {
        match target {
            Target::Widget(d, w) => self.store.get(d)?.widget(w),
            Target::Preview => self.editor.as_ref().map(|e| &e.draft),
        }
    }

    fn data_of(&mut self, target: Target) -> Option<&mut WidgetData> {
        match target {
            Target::Widget(d, w) => Some(self.data.entry((d, w)).or_default()),
            Target::Preview => self.editor.as_mut().map(|e| &mut e.preview),
        }
    }

    /// Sends a widget's query, connecting first if needed. Never two at once per widget.
    fn run(&mut self, target: Target, cx: &Cx, out: &mut Vec<DashAction>) {
        let variables = match target {
            Target::Widget(d, _) => self.store.get(d).map(|d| d.variables.clone()),
            Target::Preview => self
                .editor
                .as_ref()
                .and_then(|e| self.store.get(e.dashboard))
                .map(|d| d.variables.clone()),
        }
        .unwrap_or_default();
        let Some(widget) = self.widget_of(target).cloned() else {
            return;
        };
        if !widget.kind.queries() {
            return;
        }
        if self.data_of(target).is_none_or(|d| d.busy()) {
            return;
        }
        let conn = widget.conn.and_then(|id| cx.conn(id));
        let outcome = match conn {
            None => Err(tr("Choose a connection for this widget").to_string()),
            Some(c) if c.link == Link::Connecting => Ok(None),
            Some(c) if c.link != Link::Connected => {
                out.push(DashAction::Connect(c.id));
                Ok(None)
            }
            Some(c) => widget
                .statements(&variables, c.driver)
                .map(|s| Some((c.id, s))),
        };
        let request = match &outcome {
            Ok(Some(_)) => {
                self.next_request += 1;
                Some(REQUEST_BASE + self.next_request)
            }
            _ => None,
        };
        if let Some(request) = request {
            self.requests.insert(request, target);
        }
        let Some(data) = self.data_of(target) else {
            return;
        };
        match outcome {
            Err(e) => {
                data.error = Some(e);
                data.result = None;
            }
            Ok(None) => data.waiting = true,
            Ok(Some((conn, statements))) => {
                data.request = request;
                out.push(DashAction::Send(Box::new(Request::Execute {
                    conn,
                    db: widget.db.clone(),
                    console: request.unwrap_or_default(),
                    statements,
                    parameters: Vec::new(),
                    max_rows: cx.max_rows,
                    manual: false,
                })));
            }
        }
    }

    fn refresh_all(&mut self, id: u64, cx: &Cx, out: &mut Vec<DashAction>) {
        let Some(d) = self.store.get(id) else { return };
        let widgets: Vec<u64> = d
            .widgets
            .iter()
            .filter(|w| w.kind.queries())
            .map(|w| w.id)
            .collect();
        self.last_refresh.insert(id, Instant::now());
        if let Some(d) = self.store.get_mut(id)
            && d.review
        {
            d.review = false;
            self.dirty = true;
        }
        for w in widgets {
            self.run(Target::Widget(id, w), cx, out);
        }
    }

    /// The dashboard tab's contents (toolbar, variables and grid).
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx) -> Vec<DashAction> {
        let mut out = Vec::new();
        self.resume_waiting(cx, &mut out);
        if self
            .png_wanted
            .is_some_and(|(_, _, asked)| ui.ctx().cumulative_frame_nr() > asked + 5)
        {
            // The widget went away (tab switched) before it could be captured.
            self.png_wanted = None;
        }
        let Some(id) = self.active.filter(|id| self.store.get(*id).is_some()) else {
            return out;
        };
        let p = theme::pal(ui);
        self.auto_refresh(ui.ctx(), id, cx, &mut out);
        self.toolbar(ui, id, cx, &p, &mut out);
        self.review_row(ui, id, cx, &p, &mut out);
        self.variables_row(ui, id, cx, &p, &mut out);
        ui.add_space(4.0);
        self.grid(ui, id, cx, &p, &mut out);
        out
    }

    /// An imported dashboard: its queries came from someone else, so they only run once the
    /// user has looked at them and asks for it.
    fn review_row(
        &mut self,
        ui: &mut Ui,
        id: u64,
        cx: &Cx,
        p: &Palette,
        out: &mut Vec<DashAction>,
    ) {
        if !self.store.get(id).is_some_and(|d| d.review) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(10.0);
            ui.label(
                RichText::new(tr(
                    "This dashboard was imported: check its widgets' queries (Edit Widget…) before running them.",
                ))
                .color(p.warn),
            );
            if theme::primary_button(ui, tr("Run Queries")).clicked() {
                self.refresh_all(id, cx, out);
            }
        });
        ui.add_space(4.0);
    }

    /// First run on open, then the dashboard's period; paused while the window is hidden.
    fn auto_refresh(&mut self, ctx: &egui::Context, id: u64, cx: &Cx, out: &mut Vec<DashAction>) {
        let Some(d) = self.store.get(id) else { return };
        if d.review {
            return;
        }
        let busy = self
            .data
            .iter()
            .any(|((dash, _), data)| *dash == id && data.busy());
        let never = d
            .widgets
            .iter()
            .any(|w| w.kind.queries() && !self.data.contains_key(&(id, w.id)));
        if never && !busy {
            self.refresh_all(id, cx, out);
            return;
        }
        if d.refresh == 0 || busy {
            return;
        }
        let (focused, hidden) = ctx.input(|i| {
            (
                i.focused,
                i.viewport().minimized.unwrap_or(false) || i.viewport().occluded.unwrap_or(false),
            )
        });
        if hidden {
            return;
        }
        let mut every = Duration::from_secs(d.refresh);
        if !focused {
            every = every.max(BACKGROUND_REFRESH);
        }
        let last = self.last_refresh.get(&id).copied();
        match last.map(|l| every.checked_sub(l.elapsed())) {
            Some(Some(left)) if !left.is_zero() => ctx.request_repaint_after(left),
            _ => self.refresh_all(id, cx, out),
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, id: u64, cx: &Cx, p: &Palette, out: &mut Vec<DashAction>) {
        let Some(d) = self.store.get(id) else { return };
        let name = d.name.clone();
        let refresh = d.refresh;
        let busy = self
            .data
            .iter()
            .any(|((dash, _), data)| *dash == id && data.busy());
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.add_space(10.0);
            ui.label(RichText::new(&name).font(theme::title(14.0)).color(p.text));
            ui.add_space(10.0);
            if theme::add_button(ui, Ico::Plus, tr("Add Widget")).clicked() {
                self.open_editor(id, None, cx);
            }
            if theme::icon_button(ui, Ico::Refresh, !busy, tr("Refresh all widgets")).clicked() {
                self.refresh_all(id, cx, out);
            }
            if busy {
                ui.add(egui::Spinner::new().size(14.0));
            }
            theme::toolbar_separator(ui);
            ui.label(RichText::new(tr("Auto-refresh")).color(p.text_muted));
            let mut chosen = refresh;
            egui::ComboBox::from_id_salt(("dashboard_refresh", id))
                .selected_text(refresh_label(refresh))
                .width(90.0)
                .show_ui(ui, |ui| {
                    for every in REFRESH_CHOICES {
                        ui.selectable_value(&mut chosen, every, refresh_label(every));
                    }
                });
            if chosen != refresh
                && let Some(d) = self.store.get_mut(id)
            {
                d.refresh = chosen;
                self.dirty = true;
                self.last_refresh.insert(id, Instant::now());
            }
            theme::toolbar_separator(ui);
            if theme::add_button(ui, Ico::Plus, tr("Variable")).clicked() {
                self.new_variable = Some((id, String::new()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                let more = theme::icon_button(ui, Ico::MoreVert, true, tr("Dashboard"));
                egui::Popup::menu(&more).show(|ui| {
                    theme::menu(ui);
                    if ui.button(tr("Rename…")).clicked() {
                        self.rename_dashboard(id);
                        ui.close();
                    }
                    if ui.button(tr("Duplicate…")).clicked() {
                        self.duplicate_dashboard(id);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Export…")).clicked() {
                        ui.close();
                        out.extend(self.export_dashboard(id, cx));
                    }
                    if ui.button(tr("Import…")).clicked() {
                        ui.close();
                        out.extend(self.import_dashboard(cx));
                    }
                    ui.separator();
                    if ui.button(tr("Delete Dashboard…")).clicked() {
                        self.delete_dashboard(id);
                        ui.close();
                    }
                });
            });
        });
    }

    /// One field per variable; a change refreshes the widgets once typing stops (Enter or
    /// leaving the field).
    fn variables_row(
        &mut self,
        ui: &mut Ui,
        id: u64,
        cx: &Cx,
        p: &Palette,
        out: &mut Vec<DashAction>,
    ) {
        let Some(d) = self.store.get_mut(id) else {
            return;
        };
        if d.variables.is_empty() {
            return;
        }
        let mut changed = false;
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.add_space(10.0);
            for (i, var) in d.variables.iter_mut().enumerate() {
                let label = ui
                    .label(RichText::new(format!("{{{{{}}}}}", var.name)).color(p.text_muted))
                    .on_hover_text(tr("Right-click to remove"));
                label.context_menu(|ui| {
                    theme::menu(ui);
                    if ui.button(tr("Remove Variable")).clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
                let field = ui.add(
                    egui::TextEdit::singleline(&mut var.value)
                        .desired_width(130.0)
                        .margin(vec2(6.0, 4.0)),
                );
                if field.changed() {
                    self.variable_typed = true;
                }
                if field.lost_focus() && std::mem::take(&mut self.variable_typed) {
                    self.dirty = true;
                    changed = field.ctx.input(|i| !i.key_pressed(Key::Escape));
                }
                ui.add_space(10.0);
            }
        });
        if let Some(i) = remove {
            d.variables.remove(i);
            self.dirty = true;
        }
        if changed {
            self.refresh_all(id, cx, out);
        }
    }

    fn grid(&mut self, ui: &mut Ui, id: u64, cx: &Cx, p: &Palette, out: &mut Vec<DashAction>) {
        let Some(d) = self.store.get(id) else { return };
        if d.widgets.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                ui.label(RichText::new(tr("This dashboard has no widgets yet")).color(p.muted));
                ui.add_space(8.0);
                if theme::primary_button(ui, tr("Add Widget")).clicked() {
                    self.open_editor(id, None, cx);
                }
            });
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(("dashboard_grid", id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width() - 2.0 * GAP;
                let col = ((width - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32).max(20.0);
                let Some(d) = self.store.get(id).cloned() else {
                    return;
                };
                // Where everything goes while a widget is dragged, before it is dropped.
                let (target, places) = self.drag_layout(ui, &d, col);
                let bottom = places.iter().map(|p| p.bottom()).max().unwrap_or(0);
                let height = bottom as f32 * (ROW_H + GAP) + GAP;
                let (area, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let origin = area.min + vec2(GAP, GAP);
                let to_rect = |pl: &Place| {
                    Rect::from_min_size(
                        origin + vec2(pl.x as f32 * (col + GAP), pl.y as f32 * (ROW_H + GAP)),
                        vec2(
                            pl.w as f32 * col + (pl.w - 1) as f32 * GAP,
                            pl.h as f32 * ROW_H + (pl.h - 1) as f32 * GAP,
                        ),
                    )
                };
                let dragged = self
                    .drag
                    .as_ref()
                    .filter(|g| g.dashboard == id)
                    .map(|g| g.widget);
                if let Some(t) = target {
                    ui.painter().rect(
                        to_rect(&t),
                        8.0,
                        p.selection.gamma_multiply(0.5),
                        Stroke::new(1.0, p.tab_selected_border),
                        egui::StrokeKind::Inside,
                    );
                }
                let widgets: Vec<(u64, Place)> = d
                    .widgets
                    .iter()
                    .zip(&places)
                    .map(|(w, pl)| (w.id, *pl))
                    .collect();
                // The dragged widget last, over the others.
                let mut order: Vec<usize> = (0..widgets.len()).collect();
                order.sort_by_key(|&i| Some(widgets[i].0) == dragged);
                for i in order {
                    let (wid, place) = widgets[i];
                    let mut rect = to_rect(&place);
                    if Some(wid) == dragged
                        && let Some(g) = &self.drag
                        && let Some(pos) = ui.ctx().pointer_latest_pos()
                    {
                        let delta = pos - g.origin;
                        let start = to_rect(&g.start);
                        rect = if g.resize {
                            Rect::from_min_size(
                                start.min,
                                (start.size() + delta).max(vec2(
                                    col * MIN_W as f32 + (MIN_W - 1) as f32 * GAP,
                                    ROW_H * MIN_H as f32 + (MIN_H - 1) as f32 * GAP,
                                )),
                            )
                        } else {
                            start.translate(delta)
                        };
                    }
                    self.widget_card(ui, id, wid, rect, col, cx, p, out);
                }
            });
    }

    /// While a widget is dragged: its snapped place and everyone's places around it.
    fn drag_layout(&mut self, ui: &Ui, d: &Dashboard, col: f32) -> (Option<Place>, Vec<Place>) {
        let mut places: Vec<Place> = d.widgets.iter().map(|w| w.place).collect();
        let Some(g) = self.drag.as_ref().filter(|g| g.dashboard == d.id) else {
            return (None, places);
        };
        let Some(i) = d.widgets.iter().position(|w| w.id == g.widget) else {
            self.drag = None;
            return (None, places);
        };
        let Some(pos) = ui.ctx().pointer_latest_pos() else {
            return (None, places);
        };
        let delta = pos - g.origin;
        let dx = (delta.x / (col + GAP)).round() as i64;
        let dy = (delta.y / (ROW_H + GAP)).round() as i64;
        let s = g.start;
        let shifted =
            |v: u32, by: i64, lo: i64, hi: i64| (v as i64 + by).clamp(lo, hi.max(lo)) as u32;
        let target = if g.resize {
            Place {
                w: shifted(s.w, dx, MIN_W as i64, (COLUMNS - s.x) as i64),
                h: shifted(s.h, dy, MIN_H as i64, MAX_H as i64),
                ..s
            }
        } else {
            Place {
                x: shifted(s.x, dx, 0, (COLUMNS - s.w) as i64),
                y: shifted(s.y, dy, 0, i64::MAX),
                ..s
            }
        };
        places[i] = target;
        dashboard::settle(&mut places, Some(i));
        (Some(places[i]), places)
    }

    #[allow(clippy::too_many_arguments)]
    fn widget_card(
        &mut self,
        ui: &mut Ui,
        dash: u64,
        wid: u64,
        rect: Rect,
        col: f32,
        cx: &Cx,
        p: &Palette,
        out: &mut Vec<DashAction>,
    ) {
        let Some(widget) = self.store.get(dash).and_then(|d| d.widget(wid)).cloned() else {
            return;
        };
        if let Some((d, w, asked)) = self.png_wanted
            && (d, w) == (dash, wid)
            && ui.ctx().cumulative_frame_nr() > asked
        {
            // Only the part on screen can be captured.
            self.png_wanted = None;
            let visible = rect.intersect(ui.clip_rect());
            if visible.is_positive() {
                let name = widget.title.trim();
                let name = if name.is_empty() {
                    widget.kind.label()
                } else {
                    name
                };
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                        PngShot {
                            rect: visible,
                            name: name.to_string(),
                        },
                    )));
            }
        }
        ui.painter().rect(
            rect,
            8.0,
            p.island_bg,
            Stroke::new(1.0, p.control_border),
            egui::StrokeKind::Inside,
        );
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        // The header moves the widget; the corner resizes it.
        let move_resp = ui
            .interact(
                header,
                egui::Id::new(("dash_move", dash, wid)),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        let corner = Rect::from_min_max(rect.max - vec2(14.0, 14.0), rect.max);
        let size_resp = ui
            .interact(
                corner,
                egui::Id::new(("dash_size", dash, wid)),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
        for (resp, resize) in [(&move_resp, false), (&size_resp, true)] {
            if resp.drag_started()
                && let Some(origin) = ui.ctx().pointer_interact_pos()
                && let Some(start) = self
                    .store
                    .get(dash)
                    .and_then(|d| d.widget(wid))
                    .map(|w| w.place)
            {
                self.drag = Some(Drag {
                    dashboard: dash,
                    widget: wid,
                    resize,
                    start,
                    origin,
                });
            }
            if resp.drag_stopped() {
                self.drop_drag(ui, col);
            }
        }
        let painter = ui.painter_at(rect);
        for k in 0..3 {
            let o = 4.0 + k as f32 * 3.5;
            painter.line_segment(
                [
                    pos2(rect.right() - o, rect.bottom() - 3.0),
                    pos2(rect.right() - 3.0, rect.bottom() - o),
                ],
                Stroke::new(1.0, p.disabled),
            );
        }
        let data = self.data.get(&(dash, wid));
        let busy = data.is_some_and(|d| d.busy());
        let updated = data.and_then(|d| d.updated);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(header.shrink2(vec2(10.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.set_clip_rect(header.intersect(ui.clip_rect()));
        let title = if widget.title.trim().is_empty() {
            widget.kind.label().to_string()
        } else {
            widget.title.clone()
        };
        let title_resp = child.add(
            egui::Label::new(RichText::new(&title).font(theme::title(13.0)).color(p.text))
                .truncate()
                .selectable(false)
                .sense(Sense::hover()),
        );
        if let Some(at) = updated {
            title_resp.on_hover_text(trf(
                "Updated at {time}",
                &[("time", &at.format("%H:%M:%S"))],
            ));
        }
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let more = theme::icon_button_sized(ui, Ico::MoreVert, true, tr("Widget"), 22.0);
            egui::Popup::menu(&more).show(|ui| {
                theme::menu(ui);
                if ui.button(tr("Edit Widget…")).clicked() {
                    self.open_editor(dash, Some(wid), cx);
                    ui.close();
                }
                if ui
                    .add_enabled(
                        widget.kind.queries() && !busy,
                        egui::Button::new(tr("Refresh")),
                    )
                    .clicked()
                {
                    self.run(Target::Widget(dash, wid), cx, out);
                    ui.close();
                }
                if ui.button(tr("Duplicate")).clicked() {
                    if let Some(d) = self.store.get_mut(dash) {
                        let mut copy = widget.clone();
                        copy.place = Place {
                            y: widget.place.bottom(),
                            ..widget.place
                        };
                        d.add(copy);
                        self.dirty = true;
                    }
                    ui.close();
                }
                ui.separator();
                let has_rows = self
                    .data
                    .get(&(dash, wid))
                    .is_some_and(|d| d.result.is_some());
                if ui
                    .add_enabled(has_rows, egui::Button::new(tr("Export CSV…")))
                    .clicked()
                {
                    ui.close();
                    out.extend(self.export_csv(dash, wid, &title));
                }
                if ui.button(tr("Export PNG…")).clicked() {
                    ui.close();
                    self.png_wanted = Some((dash, wid, ui.ctx().cumulative_frame_nr()));
                    ui.ctx().request_repaint();
                }
                ui.separator();
                if ui.button(tr("Remove Widget…")).clicked() {
                    self.confirm = Some(Confirm::RemoveWidget(dash, wid));
                    ui.close();
                }
            });
            if widget.kind.queries() {
                if busy {
                    ui.add(egui::Spinner::new().size(12.0));
                } else if theme::icon_button_sized(ui, Ico::Refresh, true, tr("Refresh"), 22.0)
                    .clicked()
                {
                    self.run(Target::Widget(dash, wid), cx, out);
                }
            }
        });
        let body = Rect::from_min_max(
            pos2(rect.left() + 10.0, rect.top() + HEADER_H),
            pos2(rect.right() - 10.0, rect.bottom() - 10.0),
        );
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(body)
                .id_salt(("dash_body", dash, wid))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
        let data = self.data.get(&(dash, wid));
        if let Some(conn) = widget_body(&mut body_ui, &widget, data, cx, p) {
            out.push(DashAction::Connect(conn));
            if let Some(d) = self.data.get_mut(&(dash, wid)) {
                d.waiting = true;
            }
        }
    }

    /// Puts the dragged widget where it was dropped.
    fn drop_drag(&mut self, ui: &Ui, col: f32) {
        let Some(id) = self.drag.as_ref().map(|g| g.dashboard) else {
            return;
        };
        let Some(d) = self.store.get(id).cloned() else {
            self.drag = None;
            return;
        };
        let (target, places) = self.drag_layout(ui, &d, col);
        if target.is_some()
            && let Some(d) = self.store.get_mut(id)
        {
            for (w, pl) in d.widgets.iter_mut().zip(places) {
                w.place = pl;
            }
            self.dirty = true;
        }
        self.drag = None;
    }

    fn export_csv(&self, dash: u64, wid: u64, title: &str) -> Option<DashAction> {
        let rs = self.data.get(&(dash, wid))?.result.as_ref()?;
        let path = rfd::FileDialog::new()
            .set_title(trf("Export to {format}", &[("format", &"CSV")]))
            .add_filter("CSV", &["csv"])
            .set_file_name(format!("{}.csv", crate::saved_consoles::file_stem(title)))
            .save_file()?;
        let rows: Vec<&Vec<crate::db::Cell>> = rs.rows.iter().collect();
        let csv = crate::ui::results::csv_text(&rs.columns, &rows);
        Some(match std::fs::write(&path, csv) {
            Ok(()) => DashAction::Message(
                trf("Exported to {path}", &[("path", &path.display())]),
                false,
            ),
            Err(e) => DashAction::Message(
                trf(
                    "Could not write {path}: {error}",
                    &[("path", &path.display()), ("error", &e)],
                ),
                true,
            ),
        })
    }

    /// Saves the PNG screenshots asked for by "Export PNG…".
    pub fn take_screenshots(&mut self, ctx: &egui::Context) -> Vec<DashAction> {
        let shots: Vec<(PngShot, std::sync::Arc<egui::ColorImage>)> = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot {
                        user_data, image, ..
                    } => {
                        let shot = user_data.data.as_ref()?.downcast_ref::<PngShot>()?;
                        Some((
                            PngShot {
                                rect: shot.rect,
                                name: shot.name.clone(),
                            },
                            image.clone(),
                        ))
                    }
                    _ => None,
                })
                .collect()
        });
        let ppp = ctx.pixels_per_point();
        shots
            .into_iter()
            .filter_map(|(shot, image)| {
                let path = rfd::FileDialog::new()
                    .set_title(tr("Export PNG"))
                    .add_filter("PNG", &["png"])
                    .set_file_name(format!(
                        "{}.png",
                        crate::saved_consoles::file_stem(&shot.name)
                    ))
                    .save_file()?;
                // The window may have shrunk since: keep the region inside the image.
                let bounds = Rect::from_min_size(
                    Pos2::ZERO,
                    vec2(image.width() as f32, image.height() as f32) / ppp,
                );
                let rect = shot.rect.intersect(bounds);
                if !rect.is_positive() {
                    return Some(DashAction::Message(
                        tr("The widget is not on screen").to_string(),
                        true,
                    ));
                }
                let region = image.region(&rect, Some(ppp));
                Some(match write_png(&path, &region) {
                    Ok(()) => DashAction::Message(
                        trf("Exported to {path}", &[("path", &path.display())]),
                        false,
                    ),
                    Err(e) => DashAction::Message(
                        trf(
                            "Could not write {path}: {error}",
                            &[("path", &path.display()), ("error", &e)],
                        ),
                        true,
                    ),
                })
            })
            .collect()
    }

    fn open_editor(&mut self, dash: u64, widget: Option<u64>, cx: &Cx) {
        let draft = match widget {
            Some(w) => match self.store.get(dash).and_then(|d| d.widget(w)) {
                Some(w) => w.clone(),
                None => return,
            },
            None => Widget {
                // The connection of the last widget is a likely choice.
                conn: self
                    .store
                    .get(dash)
                    .and_then(|d| d.widgets.iter().rev().find_map(|w| w.conn))
                    .or_else(|| {
                        cx.conns
                            .iter()
                            .find(|c| c.link == Link::Connected)
                            .map(|c| c.id)
                    }),
                ..Default::default()
            },
        };
        // The current result lets the editor offer the columns right away.
        let preview = WidgetData {
            result: widget
                .and_then(|w| self.data.get(&(dash, w)))
                .and_then(|d| d.result.clone()),
            ..Default::default()
        };
        self.editor = Some(Editor {
            dashboard: dash,
            widget,
            draft,
            preview,
        });
    }

    /// The windows: widget editor, name dialog, confirmations and the new variable.
    pub fn windows(&mut self, ctx: &egui::Context, cx: &Cx) -> Vec<DashAction> {
        let mut out = Vec::new();
        let p = palette(ctx.global_style().visuals.dark_mode);
        let frame = egui::Frame::window(&ctx.global_style())
            .fill(p.popup_bg)
            .stroke(Stroke::new(1.0, p.popup_border))
            .corner_radius(12)
            .inner_margin(Margin::same(16));
        self.editor_window(ctx, cx, &p, frame, &mut out);
        self.name_window(ctx, &p, frame);
        self.confirm_window(ctx, &p, frame, &mut out);
        self.variable_window(ctx, &p, frame);
        out
    }

    fn editor_window(
        &mut self,
        ctx: &egui::Context,
        cx: &Cx,
        p: &Palette,
        frame: egui::Frame,
        out: &mut Vec<DashAction>,
    ) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        let mut run = false;
        let new = editor.widget.is_none();
        let screen = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::new("dashboard_widget_editor"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(640.0_f32.min(screen.width() - 80.0));
                let title = if new {
                    tr("Add Widget")
                } else {
                    tr("Edit Widget")
                };
                ui.label(RichText::new(title).font(theme::bold(15.0)).color(p.text));
                ui.add_space(10.0);
                let max_h = (screen.height() - 200.0).max(200.0);
                egui::ScrollArea::vertical()
                    .max_height(max_h)
                    .show(ui, |ui| {
                        run = editor_form(ui, editor, cx, p);
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary_button(ui, tr("Save")).clicked() {
                            save = true;
                        }
                        if theme::secondary_button(ui, tr("Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if run {
            if let Some(e) = self.editor.as_mut() {
                e.preview.result = None;
                e.preview.error = None;
            }
            self.run(Target::Preview, cx, out);
        }
        if cancel {
            self.close_editor(out);
        } else if save {
            self.save_editor(cx, out);
        }
    }

    fn close_editor(&mut self, out: &mut Vec<DashAction>) {
        if let Some(e) = self.editor.take()
            && let Some(request) = e.preview.request
        {
            self.requests.remove(&request);
            out.push(DashAction::Send(Box::new(Request::Cancel {
                console: request,
            })));
        }
    }

    fn save_editor(&mut self, cx: &Cx, out: &mut Vec<DashAction>) {
        let Some(editor) = self.editor.as_ref() else {
            return;
        };
        let (dash, editing, mut draft) = (editor.dashboard, editor.widget, editor.draft.clone());
        draft.title = draft.title.trim().to_string();
        if let Source::Sql(sql) = &draft.source
            && draft.kind.queries()
            && sql.trim().is_empty()
        {
            if let Some(e) = self.editor.as_mut() {
                e.preview.error = Some(tr("The widget has no query").to_string());
            }
            return;
        }
        let Some(d) = self.store.get_mut(dash) else {
            self.editor = None;
            return;
        };
        let id = match editing {
            Some(w) => {
                if let Some(slot) = d.widget_mut(w) {
                    draft.place = slot.place;
                    *slot = draft;
                }
                w
            }
            None => {
                draft.place = match draft.kind {
                    WidgetKind::Kpi => Place {
                        w: 3,
                        h: 2,
                        ..Place::default()
                    },
                    WidgetKind::Text => Place {
                        w: 4,
                        h: 2,
                        ..Place::default()
                    },
                    WidgetKind::Table => Place {
                        w: 6,
                        h: 4,
                        ..Place::default()
                    },
                    WidgetKind::Chart => Place {
                        w: 6,
                        h: 4,
                        ..Place::default()
                    },
                };
                d.add(draft)
            }
        };
        self.dirty = true;
        self.close_editor(out);
        if let Some(data) = self.data.get_mut(&(dash, id)) {
            if let Some(request) = data.request.take() {
                self.requests.remove(&request);
                out.push(DashAction::Send(Box::new(Request::Cancel {
                    console: request,
                })));
            }
            *data = WidgetData::default();
        }
        self.run(Target::Widget(dash, id), cx, out);
    }

    fn name_window(&mut self, ctx: &egui::Context, p: &Palette, frame: egui::Frame) {
        let Some(dialog) = self.name_dialog.as_mut() else {
            return;
        };
        let mut ok = false;
        let mut cancel = false;
        let title = match (dialog.dashboard, dialog.duplicate) {
            (None, _) => tr("New Dashboard"),
            (Some(_), false) => tr("Rename Dashboard"),
            (Some(_), true) => tr("Duplicate Dashboard"),
        };
        let modal = egui::Modal::new(egui::Id::new("dashboard_name"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new(title).font(theme::bold(15.0)).color(p.text));
                ui.add_space(8.0);
                ui.label(tr("Name"));
                let field = ui.add(
                    egui::TextEdit::singleline(&mut dialog.name)
                        .margin(vec2(8.0, 5.0))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut dialog.focus) {
                    field.request_focus();
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    ok = true;
                }
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if dialog.dashboard.is_none() {
                        tr("Create")
                    } else {
                        tr("OK")
                    };
                    if ui
                        .add_enabled_ui(!dialog.name.trim().is_empty(), |ui| {
                            theme::primary_button(ui, label)
                        })
                        .inner
                        .clicked()
                    {
                        ok = true;
                    }
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        let name = dialog.name.trim().to_string();
        if ok && !name.is_empty() {
            let dialog = self.name_dialog.take();
            match dialog.and_then(|d| d.dashboard.map(|id| (id, d.duplicate))) {
                None => {
                    let id = self.store.insert(Dashboard {
                        name,
                        ..Default::default()
                    });
                    self.open_tab(id);
                }
                Some((id, false)) => {
                    let free = self.store.free_name(&name);
                    if let Some(d) = self.store.get_mut(id)
                        && d.name != name
                    {
                        d.name = free;
                    }
                }
                Some((id, true)) => {
                    if let Some(d) = self.store.get(id).cloned() {
                        let copy = self.store.insert(Dashboard { name, ..d });
                        self.open_tab(copy);
                    }
                }
            }
            self.dirty = true;
        } else if cancel {
            self.name_dialog = None;
        }
    }

    fn confirm_window(
        &mut self,
        ctx: &egui::Context,
        p: &Palette,
        frame: egui::Frame,
        out: &mut Vec<DashAction>,
    ) {
        let Some(confirm) = self.confirm.as_ref() else {
            return;
        };
        let (title, question) = match confirm {
            Confirm::DeleteDashboard(id) => (
                tr("Delete Dashboard"),
                trf(
                    "Delete dashboard “{name}” and its widgets?",
                    &[("name", &self.name(*id).unwrap_or_default())],
                ),
            ),
            Confirm::RemoveWidget(d, w) => {
                let name = self
                    .store
                    .get(*d)
                    .and_then(|d| d.widget(*w))
                    .map(|w| {
                        if w.title.is_empty() {
                            w.kind.label().to_string()
                        } else {
                            w.title.clone()
                        }
                    })
                    .unwrap_or_default();
                (
                    tr("Remove Widget"),
                    trf(
                        "Remove widget “{name}” from the dashboard?",
                        &[("name", &name)],
                    ),
                )
            }
        };
        let mut yes = false;
        let mut no = false;
        let modal = egui::Modal::new(egui::Id::new("dashboard_confirm"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(RichText::new(title).font(theme::bold(15.0)).color(p.text));
                ui.add_space(8.0);
                ui.label(question);
                ui.label(RichText::new(tr("This action cannot be undone.")).color(p.error));
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::primary_button(ui, tr("Delete")).clicked() {
                        yes = true;
                    }
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        no = true;
                    }
                });
            });
        if modal.should_close() {
            no = true;
        }
        if yes {
            match self.confirm.take() {
                Some(Confirm::DeleteDashboard(id)) => {
                    out.extend(self.close_tab(id));
                    self.store.remove(id);
                }
                Some(Confirm::RemoveWidget(d, w)) => {
                    if let Some(dash) = self.store.get_mut(d) {
                        dash.widgets.retain(|x| x.id != w);
                        dash.settle(None);
                    }
                    if let Some(request) = self.data.remove(&(d, w)).and_then(|x| x.request) {
                        self.requests.remove(&request);
                        out.push(DashAction::Send(Box::new(Request::Cancel {
                            console: request,
                        })));
                    }
                }
                None => {}
            }
            self.dirty = true;
        } else if no {
            self.confirm = None;
        }
    }

    fn variable_window(&mut self, ctx: &egui::Context, p: &Palette, frame: egui::Frame) {
        let Some((dash, name)) = self.new_variable.as_mut() else {
            return;
        };
        let dash = *dash;
        let taken = self
            .store
            .get(dash)
            .is_some_and(|d| d.variables.iter().any(|v| v.name == name.trim()));
        let valid = dashboard::valid_variable_name(name.trim()) && !taken;
        let mut ok = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("dashboard_variable"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(
                    RichText::new(tr("New Variable"))
                        .font(theme::bold(15.0))
                        .color(p.text),
                );
                ui.add_space(8.0);
                ui.label(tr("Name"));
                let field = ui.add(
                    egui::TextEdit::singleline(name)
                        .margin(vec2(8.0, 5.0))
                        .desired_width(f32::INFINITY),
                );
                if !field.has_focus() && name.is_empty() {
                    field.request_focus();
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    ok = valid;
                }
                let hint = if taken {
                    RichText::new(tr("A variable with this name already exists")).color(p.error)
                } else if !name.trim().is_empty() && !valid {
                    RichText::new(tr("Use letters, digits and _, not starting with a digit"))
                        .color(p.error)
                } else {
                    RichText::new(trf(
                        "Write {{{name}}} in a widget query to use its value.",
                        &[(
                            "name",
                            &if name.trim().is_empty() {
                                "name"
                            } else {
                                name.trim()
                            },
                        )],
                    ))
                    .color(p.muted)
                };
                ui.label(hint);
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(valid, |ui| theme::primary_button(ui, tr("Add")))
                        .inner
                        .clicked()
                    {
                        ok = true;
                    }
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if ok {
            let name = name.trim().to_string();
            if let Some(d) = self.store.get_mut(dash) {
                d.variables.push(Variable {
                    name,
                    value: String::new(),
                });
                self.dirty = true;
            }
            self.new_variable = None;
        } else if cancel {
            self.new_variable = None;
        }
    }
}

fn refresh_label(seconds: u64) -> String {
    match seconds {
        0 => tr("Off").to_string(),
        s if s < 60 => trf("{n} s", &[("n", &s)]),
        s if s < 3600 => trf("{n} min", &[("n", &(s / 60))]),
        s => trf("{n} h", &[("n", &(s / 3600))]),
    }
}

fn write_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        image.width() as u32,
        image.height() as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(image.as_raw())
        .map_err(|e| e.to_string())
}

/// A widget's contents under its header. Returns a connection to open ("Connect").
fn widget_body(
    ui: &mut Ui,
    widget: &Widget,
    data: Option<&WidgetData>,
    cx: &Cx,
    p: &Palette,
) -> Option<ConnId> {
    if widget.kind == WidgetKind::Text {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&widget.text).color(p.text)).wrap());
            });
        return None;
    }
    let link = widget.conn.and_then(|c| cx.conn(c)).map(|c| &c.link);
    let data = data?;
    if data.waiting {
        centered(ui, |ui| {
            ui.add(egui::Spinner::new().size(16.0));
            ui.label(RichText::new(tr("Connecting…")).color(p.muted));
        });
        return None;
    }
    if let Some(error) = &data.error {
        let mut connect = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(error).color(p.error)).wrap());
                if let (Some(conn), Some(Link::Disconnected | Link::Failed(_))) =
                    (widget.conn, link)
                {
                    ui.add_space(6.0);
                    if theme::secondary_button(ui, tr("Connect")).clicked() {
                        connect = Some(conn);
                    }
                }
            });
        return connect;
    }
    let Some(rs) = &data.result else {
        if data.request.is_some() {
            centered(ui, |ui| {
                ui.add(egui::Spinner::new().size(16.0));
            });
        }
        return None;
    };
    result_body(ui, widget, rs, p);
    None
}

fn centered(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let rect = ui.available_rect_before_wrap();
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::TopDown,
            )),
        |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((rect.height() / 2.0 - 16.0).max(0.0));
                add(ui);
            });
        },
    );
}

/// The result drawn as the widget's kind.
fn result_body(ui: &mut Ui, widget: &Widget, rs: &ResultSet, p: &Palette) {
    match widget.kind {
        WidgetKind::Chart => {
            // Parsing every cell is too slow to redo on each repaint (hover redraws): kept
            // until the result or the chosen columns change.
            let key = egui::Id::new((
                std::ptr::from_ref(rs) as usize,
                rs.rows.len(),
                &widget.x,
                &widget.y,
            ));
            let cache = ui.id().with(("dash_chart", widget.id));
            type Cached = (
                egui::Id,
                std::sync::Arc<Result<dashboard::ChartData, String>>,
            );
            let data = match ui.data(|d| d.get_temp::<Cached>(cache)) {
                Some((k, data)) if k == key => data,
                _ => {
                    let data = std::sync::Arc::new(dashboard::chart_data(
                        &rs.columns,
                        &rs.rows,
                        widget.x.as_deref(),
                        &widget.y,
                    ));
                    ui.data_mut(|d| d.insert_temp::<Cached>(cache, (key, data.clone())));
                    data
                }
            };
            match data.as_ref() {
                Ok(data) => chart::show(ui, data, widget.chart, p),
                Err(e) => {
                    ui.add(egui::Label::new(RichText::new(e).color(p.error)).wrap());
                }
            }
        }
        WidgetKind::Kpi => key_figure(ui, widget, rs, p),
        WidgetKind::Table => table(ui, rs, p),
        WidgetKind::Text => {}
    }
}

fn key_figure(ui: &mut Ui, widget: &Widget, rs: &ResultSet, p: &Palette) {
    let rect = ui.available_rect_before_wrap();
    let Some(cell) = dashboard::key_figure(&rs.columns, &rs.rows, widget.value.as_deref()) else {
        let text = if rs.rows.is_empty() {
            tr("The query returned no rows").to_string()
        } else {
            trf(
                "Column {column} is not in the result",
                &[("column", &widget.value.clone().unwrap_or_default())],
            )
        };
        ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
        return;
    };
    let value = cell
        .map(|v| dashboard::group_digits(&v))
        .unwrap_or_else(|| "NULL".into());
    let text = format!("{}{}{}", widget.prefix, value, widget.suffix);
    let caption = widget
        .value
        .clone()
        .or_else(|| rs.columns.first().cloned())
        .unwrap_or_default();
    // As large as the widget allows, from 14 to 44 points.
    let painter = ui.painter_at(rect);
    let mut size = 44.0_f32;
    let galley = loop {
        let g = painter.layout_no_wrap(text.clone(), theme::bold(size), p.text);
        if (g.size().x <= rect.width() && g.size().y <= rect.height() - 18.0) || size <= 14.0 {
            break g;
        }
        size -= 2.0;
    };
    let top = rect.top() + ((rect.height() - 18.0 - galley.size().y) / 2.0).max(0.0);
    painter.galley(pos2(rect.left(), top), galley.clone(), p.text);
    painter.text(
        pos2(rect.left(), top + galley.size().y + 2.0),
        Align2::LEFT_TOP,
        caption,
        FontId::proportional(theme::ui_px(11.0)),
        p.muted,
    );
    ui.allocate_rect(rect, Sense::hover());
}

fn table(ui: &mut Ui, rs: &ResultSet, p: &Palette) {
    use egui_extras::{Column, TableBuilder};
    if rs.columns.is_empty() {
        return;
    }
    let footer = rs.truncated || rs.rows.is_empty();
    let height = ui.available_height() - if footer { 18.0 } else { 0.0 };
    ui.push_id("table", |ui| {
        let mut builder = TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .auto_shrink([false, false])
            .max_scroll_height(height.max(20.0))
            .min_scrolled_height(height.max(20.0));
        for i in 0..rs.columns.len() {
            builder = if i + 1 == rs.columns.len() {
                builder.column(Column::remainder().at_least(60.0).clip(true))
            } else {
                builder.column(Column::auto().at_least(60.0).at_most(320.0).clip(true))
            };
        }
        builder
            .header(22.0, |mut header| {
                for c in &rs.columns {
                    header.col(|ui| {
                        ui.label(RichText::new(c).strong().color(p.text));
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, rs.rows.len(), |mut row| {
                    let r = &rs.rows[row.index()];
                    for cell in r {
                        row.col(|ui| match cell {
                            Some(v) => {
                                ui.add(egui::Label::new(v.as_str()).truncate());
                            }
                            None => {
                                ui.label(RichText::new("NULL").color(p.disabled).italics());
                            }
                        });
                    }
                });
            });
    });
    if rs.rows.is_empty() {
        ui.label(RichText::new(tr("The query returned no rows")).color(p.muted));
    } else if rs.truncated {
        ui.label(
            RichText::new(trf(
                "First {n} rows shown (row limit in Settings)",
                &[("n", &rs.rows.len())],
            ))
            .color(p.muted)
            .size(theme::ui_px(11.0)),
        );
    }
}

/// The editor's fields; true when "Run Query" was clicked.
fn editor_form(ui: &mut Ui, editor: &mut Editor, cx: &Cx, p: &Palette) -> bool {
    let mut run = false;
    let w = &mut editor.draft;
    let dark = p.dark;
    egui::Grid::new("dashboard_widget_form")
        .num_columns(2)
        .spacing(vec2(12.0, 8.0))
        .show(ui, |ui| {
            ui.label(tr("Title"));
            ui.add(
                egui::TextEdit::singleline(&mut w.title)
                    .hint_text(w.kind.label())
                    .margin(vec2(8.0, 5.0))
                    .desired_width(f32::INFINITY),
            );
            ui.end_row();
            ui.label(tr("Type"));
            ui.horizontal(|ui| {
                for kind in WidgetKind::ALL {
                    ui.selectable_value(&mut w.kind, kind, kind.label());
                }
            });
            ui.end_row();
            if w.kind.queries() {
                ui.label(tr("Connection"));
                egui::ComboBox::from_id_salt("dashboard_widget_conn")
                    .selected_text(cx.conn_name(w.conn))
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        for c in cx.conns {
                            if ui.selectable_label(w.conn == Some(c.id), &c.name).clicked() {
                                if w.conn != Some(c.id) {
                                    w.db = None;
                                    if matches!(w.source, Source::SavedConsole(_)) {
                                        w.source = Source::Sql(String::new());
                                    }
                                }
                                w.conn = Some(c.id);
                            }
                        }
                    });
                ui.end_row();
                ui.label(tr("Database"));
                let databases = w
                    .conn
                    .and_then(|c| cx.conn(c))
                    .map(|c| c.databases.clone())
                    .unwrap_or_default();
                let default = tr("Connection default");
                egui::ComboBox::from_id_salt("dashboard_widget_db")
                    .selected_text(w.db.clone().unwrap_or_else(|| default.to_string()))
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut w.db, None, default);
                        for db in databases {
                            let selected = w.db.as_deref() == Some(db.as_str());
                            if ui.selectable_label(selected, &db).clicked() {
                                w.db = Some(db);
                            }
                        }
                    });
                ui.end_row();
                ui.label(tr("Query"));
                ui.horizontal(|ui| {
                    let saved = matches!(w.source, Source::SavedConsole(_));
                    if ui.selectable_label(!saved, tr("SQL")).clicked() && saved {
                        w.source = Source::Sql(w.query_text().unwrap_or_default());
                    }
                    if ui.selectable_label(saved, tr("Saved console")).clicked() && !saved {
                        let first = w
                            .conn
                            .and_then(|c| cx.saved.get(&c))
                            .and_then(|list| list.first())
                            .map(|s| s.path.clone());
                        match first {
                            Some(path) => w.source = Source::SavedConsole(path),
                            None => {
                                editor.preview.error =
                                    Some(tr("This connection has no saved consoles").to_string())
                            }
                        }
                    }
                });
                ui.end_row();
            }
        });
    if w.kind.queries() {
        ui.add_space(6.0);
        let driver = w
            .conn
            .and_then(|c| cx.conn(c))
            .map(|c| c.driver)
            .unwrap_or(Driver::Postgres);
        match &mut w.source {
            Source::Sql(text) => {
                let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _w: f32| {
                    let mut job =
                        sql::highlight_for(buf.as_str(), driver, dark, FontId::monospace(12.5));
                    job.wrap.max_width = f32::INFINITY;
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                egui::Frame::new()
                    .stroke(Stroke::new(1.0, p.control_border))
                    .corner_radius(6)
                    .show(ui, |ui| {
                        egui::ScrollArea::both()
                            .id_salt("dashboard_widget_sql")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(text)
                                        .code_editor()
                                        .desired_rows(7)
                                        .desired_width(f32::INFINITY)
                                        .frame(egui::Frame::NONE)
                                        .margin(vec2(8.0, 6.0))
                                        .hint_text("SELECT month, sum(total) AS revenue FROM orders GROUP BY month")
                                        .layouter(&mut layouter),
                                );
                            });
                    });
            }
            Source::SavedConsole(path) => {
                let list = w
                    .conn
                    .and_then(|c| cx.saved.get(&c))
                    .cloned()
                    .unwrap_or_default();
                let current = list
                    .iter()
                    .find(|s| &s.path == path)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| path.display().to_string());
                egui::ComboBox::from_id_salt("dashboard_widget_saved")
                    .selected_text(current)
                    .width(300.0)
                    .show_ui(ui, |ui| {
                        for s in &list {
                            if ui.selectable_label(&s.path == path, &s.name).clicked() {
                                *path = s.path.clone();
                            }
                        }
                    });
                ui.label(
                    RichText::new(tr("The widget reads the console's file on every refresh."))
                        .color(p.muted),
                );
            }
        }
        ui.label(
            RichText::new(tr(
                "Write {{name}} to use a dashboard variable. Only queries that read data run.",
            ))
            .color(p.muted)
            .size(theme::ui_px(11.0)),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let busy = editor.preview.busy();
            if ui
                .add_enabled_ui(!busy, |ui| {
                    theme::add_button(ui, Ico::Play, tr("Run Query"))
                })
                .inner
                .clicked()
            {
                run = true;
            }
            if busy {
                ui.add(egui::Spinner::new().size(14.0));
            } else if let Some(rs) = &editor.preview.result {
                ui.label(
                    RichText::new(trf(
                        "{rows} rows, {columns} columns",
                        &[("rows", &rs.rows.len()), ("columns", &rs.columns.len())],
                    ))
                    .color(p.muted),
                );
            }
        });
        if let Some(e) = &editor.preview.error {
            ui.add(egui::Label::new(RichText::new(e).color(p.error)).wrap());
        }
        let columns: Vec<String> = editor
            .preview
            .result
            .as_ref()
            .map(|r| r.columns.clone())
            .unwrap_or_default();
        let w = &mut editor.draft;
        ui.add_space(6.0);
        match w.kind {
            WidgetKind::Chart => {
                egui::Grid::new("dashboard_chart_form")
                    .num_columns(2)
                    .spacing(vec2(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(tr("Chart"));
                        ui.horizontal(|ui| {
                            for kind in ChartKind::ALL {
                                ui.selectable_value(&mut w.chart, kind, kind.label());
                            }
                        });
                        ui.end_row();
                        ui.label(tr("Labels"));
                        column_combo(ui, "dashboard_chart_x", &mut w.x, &columns);
                        ui.end_row();
                        ui.label(if w.chart == ChartKind::Pie {
                            tr("Value")
                        } else {
                            tr("Values")
                        });
                        ui.horizontal_wrapped(|ui| {
                            if columns.is_empty() {
                                ui.label(
                                    RichText::new(tr(
                                        "Every numeric column (run the query to choose)",
                                    ))
                                    .color(p.muted),
                                );
                            }
                            // The labels' column (the first one when automatic) isn't a value.
                            let labels = w.x.clone().or_else(|| columns.first().cloned());
                            for c in &columns {
                                if Some(c) == labels.as_ref() {
                                    continue;
                                }
                                let mut on = w.y.contains(c);
                                if ui.checkbox(&mut on, c).changed() {
                                    if on {
                                        w.y.push(c.clone());
                                    } else {
                                        w.y.retain(|x| x != c);
                                    }
                                }
                            }
                        });
                        ui.end_row();
                    });
                if w.y.is_empty() && !columns.is_empty() {
                    ui.label(
                        RichText::new(tr("No column checked: every numeric column is drawn."))
                            .color(p.muted)
                            .size(theme::ui_px(11.0)),
                    );
                }
            }
            WidgetKind::Kpi => {
                egui::Grid::new("dashboard_kpi_form")
                    .num_columns(2)
                    .spacing(vec2(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(tr("Value"));
                        column_combo(ui, "dashboard_kpi_value", &mut w.value, &columns);
                        ui.end_row();
                        ui.label(tr("Before"));
                        ui.add(egui::TextEdit::singleline(&mut w.prefix).desired_width(120.0));
                        ui.end_row();
                        ui.label(tr("After"));
                        ui.add(egui::TextEdit::singleline(&mut w.suffix).desired_width(120.0));
                        ui.end_row();
                    });
                ui.label(
                    RichText::new(tr("The key figure shows the first row of the result."))
                        .color(p.muted)
                        .size(theme::ui_px(11.0)),
                );
            }
            WidgetKind::Table | WidgetKind::Text => {}
        }
        if let Some(rs) = &editor.preview.result {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Preview")).color(p.text_muted));
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::hover());
            ui.painter().rect_stroke(
                rect,
                6.0,
                Stroke::new(1.0, p.control_border),
                egui::StrokeKind::Inside,
            );
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink(10.0))
                    .id_salt("dashboard_preview")
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
            result_body(&mut child, &editor.draft, rs, p);
        }
    } else {
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::multiline(&mut w.text)
                .desired_rows(6)
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 6.0))
                .hint_text(tr("Notes shown on the dashboard")),
        );
    }
    run
}

/// A result column, or "Automatic" (`None`).
fn column_combo(ui: &mut Ui, id: &str, value: &mut Option<String>, columns: &[String]) {
    let auto = tr("Automatic");
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.clone().unwrap_or_else(|| auto.to_string()))
        .width(220.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, auto);
            for c in columns {
                let selected = value.as_deref() == Some(c.as_str());
                if ui.selectable_label(selected, c).clicked() {
                    *value = Some(c.clone());
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    fn result(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
        let rows = rows
            .iter()
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect();
        owned_result(columns, rows)
    }

    fn owned_result(columns: &[&str], rows: Vec<Vec<String>>) -> ResultSet {
        ResultSet {
            statement: "select".into(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(Some).collect())
                .collect(),
            affected: None,
            truncated: false,
            elapsed: Duration::ZERO,
        }
    }

    fn conns() -> Vec<ConnInfo> {
        vec![ConnInfo {
            id: 1,
            name: "Shop (synthetic)".into(),
            driver: Driver::Postgres,
            link: Link::Connected,
            databases: vec!["shop".into()],
        }]
    }

    fn query(title: &str, kind: WidgetKind, place: Place) -> Widget {
        Widget {
            title: title.into(),
            kind,
            conn: Some(1),
            source: Source::Sql("select 1".into()),
            place,
            ..Default::default()
        }
    }

    fn sends(actions: &[DashAction]) -> Vec<u64> {
        actions
            .iter()
            .filter_map(|a| match a {
                DashAction::Send(r) => match r.as_ref() {
                    Request::Execute { console, .. } => Some(*console),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn queries_run_once_and_replies_reach_their_widget() {
        let mut dashboards = Dashboards::default();
        let id = dashboards.store.insert(Dashboard {
            name: "Sales".into(),
            ..Default::default()
        });
        let d = dashboards.store.get_mut(id).unwrap();
        let a = d.add(query("Orders", WidgetKind::Kpi, Place::default()));
        let b = d.add(query("Revenue", WidgetKind::Chart, Place::default()));
        d.add(Widget {
            kind: WidgetKind::Text,
            text: "Notes".into(),
            ..Default::default()
        });
        let conns = conns();
        let saved = BTreeMap::new();
        let cx = Cx {
            conns: &conns,
            saved: &saved,
            max_rows: 100,
        };
        let mut out = Vec::new();
        dashboards.refresh_all(id, &cx, &mut out);
        let requests = sends(&out);
        assert_eq!(requests.len(), 2, "text widgets don't query");
        assert!(requests.iter().all(|r| is_dashboard_request(*r)));
        // Never two at once per widget.
        let mut again = Vec::new();
        dashboards.refresh_all(id, &cx, &mut again);
        assert!(sends(&again).is_empty());

        assert!(dashboards.finished(requests[0], vec![result(&["n"], &[&["42"]])], None));
        assert!(dashboards.finished(requests[1], Vec::new(), Some("boom".into())));
        let first = &dashboards.data[&(id, a)];
        assert_eq!(
            first.result.as_ref().unwrap().rows[0][0].as_deref(),
            Some("42")
        );
        assert!(!first.busy());
        assert_eq!(dashboards.data[&(id, b)].error.as_deref(), Some("boom"));
        // Console replies are not the dashboards'.
        assert!(!dashboards.finished(3, Vec::new(), None));
    }

    #[test]
    fn closed_connections_open_first_and_writes_never_run() {
        let mut dashboards = Dashboards::default();
        let id = dashboards.store.insert(Dashboard::default());
        let d = dashboards.store.get_mut(id).unwrap();
        let w = d.add(query("Orders", WidgetKind::Table, Place::default()));
        let mut conns = conns();
        conns[0].link = Link::Disconnected;
        let saved = BTreeMap::new();
        let cx = Cx {
            conns: &conns,
            saved: &saved,
            max_rows: 100,
        };
        let mut out = Vec::new();
        dashboards.run(Target::Widget(id, w), &cx, &mut out);
        assert!(matches!(out.as_slice(), [DashAction::Connect(1)]));
        assert!(dashboards.data[&(id, w)].waiting);

        conns[0].link = Link::Connected;
        let cx = Cx {
            conns: &conns,
            saved: &saved,
            max_rows: 100,
        };
        let mut out = Vec::new();
        dashboards.resume_waiting(&cx, &mut out);
        assert_eq!(sends(&out).len(), 1);

        let mut dashboards = Dashboards::default();
        let id = dashboards.store.insert(Dashboard::default());
        let w = dashboards.store.get_mut(id).unwrap().add(Widget {
            source: Source::Sql("delete from orders".into()),
            ..query("Orders", WidgetKind::Table, Place::default())
        });
        let mut out = Vec::new();
        dashboards.run(Target::Widget(id, w), &cx, &mut out);
        assert!(sends(&out).is_empty());
        assert!(dashboards.data[&(id, w)].error.is_some());
    }

    /// A widget's query goes through the real worker to a SQLite file and back to the widget.
    #[test]
    fn widget_queries_run_on_the_worker() {
        use crate::db::ConnectionConfig;
        use crate::worker::{Response, Worker};
        let path =
            std::env::temp_dir().join(format!("datacraft-dashboard-{}.db", uuid::Uuid::new_v4()));
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "create table orders (month text, total real);
             insert into orders values ('Jan', 10), ('Jan', 5), ('Feb', 7);",
        )
        .unwrap();
        drop(db);
        let mut cfg = ConnectionConfig::new(1, Driver::Sqlite);
        cfg.file_path = path.display().to_string();
        let worker = Worker::start(egui::Context::default());
        worker.send(Request::Connect(cfg));
        let deadline = Instant::now() + Duration::from_secs(20);
        let wait = |pred: &dyn Fn(&Response) -> bool| loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the worker"
            );
            if let Some(r) = worker.poll().into_iter().find(|r| pred(r)) {
                return r;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if let Response::ConnectFailed { error, .. } = wait(&|r| {
            matches!(
                r,
                Response::Connected { .. } | Response::ConnectFailed { .. }
            )
        }) {
            panic!("{error}");
        }

        let mut dashboards = Dashboards::default();
        let id = dashboards.store.insert(Dashboard {
            variables: vec![Variable {
                name: "min".into(),
                value: "6".into(),
            }],
            ..Default::default()
        });
        let w = dashboards.store.get_mut(id).unwrap().add(Widget {
            source: Source::Sql(
                "select month, sum(total) as revenue from orders \
                 where total > {{min}} group by month order by month"
                    .into(),
            ),
            ..query("Revenue", WidgetKind::Chart, Place::default())
        });
        let mut conns = conns();
        conns[0].driver = Driver::Sqlite;
        let saved = BTreeMap::new();
        let cx = Cx {
            conns: &conns,
            saved: &saved,
            max_rows: 100,
        };
        let mut out = Vec::new();
        dashboards.refresh_all(id, &cx, &mut out);
        for action in out {
            if let DashAction::Send(request) = action {
                worker.send(*request);
            }
        }
        let Response::Executed {
            console,
            results,
            error,
            ..
        } = wait(
            &|r| matches!(r, Response::Executed { console, .. } if is_dashboard_request(*console)),
        )
        else {
            unreachable!()
        };
        assert!(dashboards.finished(console, results, error));
        let data = &dashboards.data[&(id, w)];
        assert_eq!(data.error, None);
        let rs = data.result.as_ref().unwrap();
        let chart = dashboard::chart_data(&rs.columns, &rs.rows, None, &[]).unwrap();
        // 'Jan' 5 is under the variable's minimum.
        assert_eq!(chart.labels, ["Feb", "Jan"]);
        assert_eq!(chart.series[0].values, [Some(7.0), Some(10.0)]);
        let _ = std::fs::remove_file(&path);
    }

    /// A dashboard with every kind of widget, filled with synthetic results.
    fn sample() -> Dashboards {
        let mut dashboards = Dashboards::default();
        let id = dashboards.store.insert(Dashboard {
            name: "Sales overview".into(),
            variables: vec![Variable {
                name: "region".into(),
                value: "North".into(),
            }],
            refresh: 300,
            ..Default::default()
        });
        let p = |x, y, w, h| Place { x, y, w, h };
        let widgets = [
            (
                Widget {
                    prefix: "".into(),
                    ..query("Orders today", WidgetKind::Kpi, p(0, 0, 3, 2))
                },
                result(&["orders"], &[&["1284"]]),
            ),
            (
                Widget {
                    suffix: " EUR".into(),
                    ..query("Revenue this month", WidgetKind::Kpi, p(3, 0, 3, 2))
                },
                result(&["revenue"], &[&["48210.50"]]),
            ),
            (
                query("Average basket", WidgetKind::Kpi, p(6, 0, 3, 2)),
                result(&["basket"], &[&["37.55"]]),
            ),
            (
                Widget {
                    kind: WidgetKind::Text,
                    title: "Notes".into(),
                    text: "Synthetic data. Revenue excludes refunds.".into(),
                    place: p(9, 0, 3, 2),
                    ..Default::default()
                },
                result(&[], &[]),
            ),
            (
                query(
                    "Revenue and cost by month",
                    WidgetKind::Chart,
                    p(0, 2, 8, 4),
                ),
                result(
                    &["month", "revenue", "cost"],
                    &[
                        &["Jan", "32000", "21000"],
                        &["Feb", "35500", "22800"],
                        &["Mar", "41200", "25100"],
                        &["Apr", "39800", "24900"],
                        &["May", "45100", "27300"],
                        &["Jun", "48210", "28800"],
                    ],
                ),
            ),
            (
                Widget {
                    chart: ChartKind::Pie,
                    ..query("Orders by channel", WidgetKind::Chart, p(8, 2, 4, 4))
                },
                result(
                    &["channel", "orders"],
                    &[
                        &["Web", "640"],
                        &["Mobile", "410"],
                        &["Store", "180"],
                        &["Phone", "54"],
                    ],
                ),
            ),
            (
                Widget {
                    chart: ChartKind::Area,
                    ..query("Daily signups", WidgetKind::Chart, p(0, 6, 6, 4))
                },
                owned_result(
                    &["day", "signups"],
                    (1..=14)
                        .map(|d| vec![format!("Jun {d}"), (20 + (d * 7) % 23).to_string()])
                        .collect(),
                ),
            ),
            (
                query("Latest orders", WidgetKind::Table, p(6, 6, 6, 4)),
                result(
                    &["id", "customer", "total", "status"],
                    &[
                        &["1042", "Customer 18", "84.20", "paid"],
                        &["1041", "Customer 7", "12.00", "paid"],
                        &["1040", "Customer 31", "230.75", "shipped"],
                        &["1039", "Customer 2", "45.10", "refunded"],
                    ],
                ),
            ),
        ];
        let d = dashboards.store.get_mut(id).unwrap();
        for (w, rs) in widgets {
            let place = w.place;
            let kind = w.kind;
            let wid = d.add(w);
            d.widget_mut(wid).unwrap().place = place;
            if kind.queries() {
                dashboards.data.insert(
                    (id, wid),
                    WidgetData {
                        result: Some(rs),
                        updated: Some(chrono::Local::now()),
                        ..Default::default()
                    },
                );
            }
        }
        dashboards.open_tab(id);
        dashboards.last_refresh.insert(id, Instant::now());
        dashboards
    }

    fn harness(dark: bool) -> egui_kittest::Harness<'static, Dashboards> {
        let conns = conns();
        let saved = BTreeMap::new();
        let mut first = true;
        egui_kittest::Harness::builder()
            .with_size(vec2(1400.0, 900.0))
            .build_ui_state(
                move |ui, dashboards: &mut Dashboards| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), dark);
                        return;
                    }
                    let cx = Cx {
                        conns: &conns,
                        saved: &saved,
                        max_rows: 100,
                    };
                    egui::CentralPanel::default().show(ui, |ui| {
                        let actions = dashboards.show(ui, &cx);
                        assert!(
                            actions.iter().all(|a| !matches!(a, DashAction::Send(_))),
                            "filled widgets don't query again"
                        );
                    });
                    dashboards.windows(ui.ctx(), &cx);
                },
                sample(),
            )
    }

    #[test]
    fn every_widget_kind_is_shown() {
        let mut h = harness(false);
        h.run_steps(3);
        for title in [
            "Sales overview",
            "Orders today",
            "Revenue and cost by month",
            "Orders by channel",
            "Latest orders",
            "Synthetic data. Revenue excludes refunds.",
            "Customer 18",
        ] {
            assert!(h.query_by_label(title).is_some(), "{title} is missing");
        }
    }

    #[test]
    #[ignore = "Requires a GPU; writes dashboard previews to target/dashboard-snapshots"]
    fn render_dashboard() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/dashboard-snapshots");
        std::fs::create_dir_all(&dir).unwrap();
        for (dark, name) in [(false, "dashboard-light.png"), (true, "dashboard-dark.png")] {
            let mut h = harness(dark);
            h.run_steps(4);
            h.render().unwrap().save(dir.join(name)).unwrap();
        }
        // The editor of the bar chart, with its last result as the preview.
        let mut h = harness(false);
        h.run_steps(2);
        let state = h.state_mut();
        let id = state.active.unwrap();
        let (wid, draft) = state
            .store
            .get(id)
            .and_then(|d| {
                d.widgets
                    .iter()
                    .find(|w| w.title.starts_with("Revenue and"))
            })
            .map(|w| (w.id, w.clone()))
            .unwrap();
        state.editor = Some(Editor {
            dashboard: id,
            widget: Some(wid),
            draft,
            preview: WidgetData {
                result: state.data[&(id, wid)].result.clone(),
                ..Default::default()
            },
        });
        h.run_steps(4);
        h.render()
            .unwrap()
            .save(dir.join("dashboard-editor.png"))
            .unwrap();
    }
}
