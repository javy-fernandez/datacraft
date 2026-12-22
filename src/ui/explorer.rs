//! "Database Explorer" panel: tree of connections, databases, schemas, tables, columns and indexes
//! (Islands style).

use crate::app::{ConnState, ConnStatus};
use crate::db::routines::{RoutineInfo, RoutineKind, RoutineList, RoutineRef};
use crate::db::{DatabaseInfo, Driver, ObjectKind, SchemaInfo, TableInfo};
use crate::i18n::tr;
use crate::ui::icons::{self, Ico};
use crate::ui::object_browser::ObjectScope;
use crate::ui::theme::{self, pal};
use crate::worker::ConnId;
use egui::{FontId, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};
use std::collections::HashSet;

mod conn_groups;
mod table_structure;
use crate::db::table_structure::Group;
pub use conn_groups::ConnectionLayout;
use conn_groups::Entry;

/// Settings → Database Explorer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExplorerSettings {
    pub row_height: crate::ui::grid_settings::RowHeight,
    /// A single click opens a table, not only selects it.
    pub single_click: bool,
    /// The number of objects next to databases, schemas and folders.
    pub counts: bool,
}

impl Default for ExplorerSettings {
    fn default() -> Self {
        Self {
            row_height: Default::default(),
            single_click: false,
            counts: true,
        }
    }
}

#[derive(Default)]
pub struct ExplorerState {
    /// Connections can be taken out of the workspace.
    pub several_workspaces: bool,
    pub settings: ExplorerSettings,
    pub backups: Vec<crate::db::backup::BackupRecord>,
    /// Finished restores, for the restore dialog's history.
    pub restores: Vec<crate::db::restore::RestoreRecord>,
    pub filter: String,
    pub show_filter: bool,
    pub expanded: HashSet<String>,
    /// Folders that start expanded and were collapsed by the user (a table's Columns).
    pub collapsed: HashSet<String>,
    pub selected: Option<String>,
    /// Scroll a selected reference into view once its parent folders are expanded.
    pub reveal: Option<String>,
    /// Selected table (for the toolbar buttons).
    pub selected_table: Option<TableRef>,
    /// true if the last click was inside the panel ("focused" selection in blue).
    pub focused: bool,
    /// Quick search: what was typed over the tree. Its rows are not filtered, only found.
    search: Option<String>,
    /// The search matches no row.
    search_missed: bool,
    /// The rows of this frame (key, whether the search matches), kept while a key moves the
    /// selection.
    rows: Option<Vec<(String, bool)>>,
    /// The row the keyboard selected, to be scrolled into view.
    follow: Option<String>,
    table_objects: std::collections::HashMap<(TableRef, Group), table_structure::MetadataNode>,
    next_metadata_request: u64,
    /// Width of the tree rows in this frame (the visible one or that of the longest row).
    row_width: f32,
    /// Width needed by the longest row drawn in this frame (horizontal scroll).
    widest_row: f32,
    /// Groups of connections and the A–Z order, saved with the UI state.
    pub layout: ConnectionLayout,
    /// Extra indentation of the rows being drawn (connections inside a group).
    depth_offset: usize,
    group_dialog: Option<GroupDialog>,
    /// Consoles saved on disk, by data source (#92).
    pub saved_consoles:
        std::collections::BTreeMap<ConnId, Vec<crate::saved_consoles::SavedConsole>>,
    /// Dashboards (id, name), listed below the connections.
    pub dashboards: Vec<(u64, String)>,
}

/// "New group" / "Rename group": the name, and the connection to move into a new group.
struct GroupDialog {
    old_name: Option<String>,
    name: String,
    conn: Option<ConnId>,
    focus: bool,
    invalid: bool,
}

/// Drag payload of a connection row: dropped on a group or on a connection, it moves there.
#[derive(Clone, Copy)]
struct ConnDrag(ConnId);

#[derive(
    Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, serde::Serialize, serde::Deserialize,
)]
pub struct TableRef {
    pub conn: ConnId,
    pub db: String,
    pub schema: String,
    pub table: String,
}

pub enum ExplorerAction {
    /// Open a dashboard in its tab.
    OpenDashboard(u64),
    NewDashboard,
    ImportDashboard,
    RenameDashboard(u64),
    DuplicateDashboard(u64),
    ExportDashboard(u64),
    DeleteDashboard(u64),
    /// Open a saved console (or bring its tab to the front).
    OpenSavedConsole(ConnId, std::path::PathBuf),
    RenameSavedConsole(std::path::PathBuf),
    DeleteSavedConsole(std::path::PathBuf),
    Backup(ConnId, String),
    /// "Restore database…": into `db` (None: a new database), optionally from a known backup file.
    Restore {
        conn: ConnId,
        db: Option<String>,
        source: Option<String>,
    },
    /// "Run SQL Script…" on the connection, or on one of its databases.
    RunScript(ConnId, Option<String>),
    /// "Session Monitor…": the server's sessions of the connection.
    SessionMonitor(ConnId),
    NewConnection,
    Connect(ConnId),
    Disconnect(ConnId),
    Refresh(ConnId),
    Edit(ConnId),
    Duplicate(ConnId),
    Delete(ConnId),
    /// The connection stays in the other workspaces.
    RemoveFromWorkspace(ConnId),
    /// New console on the connection (and the database, if opened from a database).
    NewConsole(ConnId, Option<String>),
    /// "New Database" dialog on the connection.
    NewDatabase(ConnId),
    /// "New Table" dialog in a database (and schema, if one was chosen).
    NewTable {
        conn: ConnId,
        db: String,
        schema: Option<String>,
    },
    /// "New View" dialog in a database (and schema, if one was chosen).
    NewView {
        conn: ConnId,
        db: String,
        schema: Option<String>,
    },
    /// "Edit View" dialog, with the view's definition read from the server.
    EditView(TableRef),
    /// "New Procedure" / "New Function" dialog in a database (and schema, if one was chosen).
    NewRoutine {
        conn: ConnId,
        db: String,
        schema: Option<String>,
        kind: RoutineKind,
    },
    /// Routine dialog with the routine's definition read from the server.
    EditRoutine(RoutineRef),
    /// "Execute…": the parameter form, then a console that runs the call.
    ExecuteRoutine(RoutineRef),
    RoutineDdl(RoutineRef),
    DropRoutine(RoutineRef),
    /// Confirm and drop a database.
    DropDatabase(ConnId, String),
    /// Confirm and drop a table or view.
    DropObject(TableRef, ObjectKind),
    TruncateTable(TableRef),
    DuplicateTable(TableRef, bool),
    EmptyTable(TableRef),
    RefreshObject(TableRef),
    ObjectInformation(TableRef),
    ImportData(TableRef),
    ExportTable(TableRef),
    DumpTable(TableRef, bool, bool),
    PrintTable(TableRef),
    /// "Copy Table To…" another connection, database or schema.
    CopyTable(TableRef),
    RenameTable(TableRef),
    TableShortcut(TableRef),
    /// "Modify Table…": columns, primary key, indexes and name.
    ModifyTable(TableRef),
    /// Open a table metadata folder, or load (optionally refresh) its contents.
    ShowTableObjects(TableRef, Group),
    LoadTableObjects(TableRef, Group, bool),
    TablePrivileges(TableRef),
    /// Load a database's schema when it is expanded.
    LoadDatabase(ConnId, String),
    BrowseObjects(ObjectScope),
    BrowseRoutines(ObjectScope, RoutineKind),
    InspectObject(TableRef, ObjectKind),
    OpenTable(TableRef),
    /// Focus the first matching column in a table editor; double-click may open it first.
    NavigateColumn {
        table: TableRef,
        columns: Vec<String>,
        open: bool,
    },
    GenerateSelect(TableRef),
    GenerateInsert(TableRef),
    GenerateDdl(TableRef),
    TableModel(Vec<TableRef>),
    /// "Compare Schemas…" with the connection (and database and schema) as the source.
    CompareSchemas {
        conn: ConnId,
        db: Option<String>,
        schema: Option<String>,
    },
    /// Load (or reload) the "Users" / "Roles" folder.
    LoadUsers(ConnId),
    NewUser(ConnId),
    EditUser(ConnId, crate::db::users::Account),
    DropUser(ConnId, crate::db::users::Account),
    Hide,
}

const INDENT: f32 = 18.0;

struct RowOut {
    resp: egui::Response,
    toggled: bool,
}

struct RowSpec<'a> {
    key: &'a str,
    depth: usize,
    expandable: bool,
    expanded: bool,
    icon: Ico,
    label: &'a str,
    /// Rounded gray badge after the name (e.g. number of tables).
    badge: Option<&'a str>,
    /// Gray secondary text (counters, types).
    detail: Option<(&'a str, egui::Color32)>,
    status: Option<egui::Color32>,
    label_color: Option<egui::Color32>,
}

fn tree_row(ui: &mut Ui, state: &mut ExplorerState, spec: RowSpec<'_>) -> RowOut {
    let row_h = (state.settings.row_height).points(crate::ui::theme::ui_px(13.0));
    let spec = RowSpec {
        depth: spec.depth + state.depth_offset,
        badge: spec.badge.filter(|_| state.settings.counts),
        ..spec
    };
    let p = pal(ui);
    let text_color = spec.label_color.unwrap_or(p.text);
    let label_galley = ui.painter().layout_no_wrap(
        spec.label.to_owned(),
        FontId::proportional(crate::ui::theme::ui_px(13.0)),
        text_color,
    );
    let x_label = 12.0 + spec.depth as f32 * INDENT + 20.0 + 16.0 + 6.0;
    let mut needed = x_label + label_galley.size().x + 6.0;
    if let Some(b) = spec.badge {
        needed += ui
            .painter()
            .layout_no_wrap(
                b.to_owned(),
                FontId::proportional(crate::ui::theme::ui_px(11.0)),
                p.badge_fg,
            )
            .size()
            .x
            + 12.0
            + 6.0;
    }
    if let Some((d, _)) = spec.detail {
        needed += ui
            .painter()
            .layout_no_wrap(
                d.to_owned(),
                FontId::proportional(crate::ui::theme::ui_px(12.0)),
                p.muted,
            )
            .size()
            .x;
    }
    needed += 14.0;
    state.widest_row = state.widest_row.max(needed);
    let width = state.row_width.max(needed);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
    let found = state
        .search
        .as_deref()
        .and_then(|query| find_ignoring_case(spec.label, query));
    if let Some(rows) = state.rows.as_mut() {
        rows.push((spec.key.to_owned(), found.is_some()));
    }
    if state.follow.as_deref() == Some(spec.key) {
        let visible = Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range());
        ui.scroll_to_rect(visible, None);
        state.follow = None;
    }
    let none = egui::Modifiers::NONE;
    let key_toggled = spec.expandable
        && (row_shortcut(ui, state, spec.key, none, egui::Key::Enter)
            || row_shortcut(
                ui,
                state,
                spec.key,
                none,
                if spec.expanded {
                    egui::Key::ArrowLeft
                } else {
                    egui::Key::ArrowRight
                },
            ));
    if state.reveal.as_deref() == Some(spec.key) {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        state.reveal = None;
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            state.selected.as_deref() == Some(spec.key),
            spec.label,
        )
    });
    if !ui.is_rect_visible(rect) {
        let mut toggled = key_toggled;
        if resp.double_clicked() && spec.expandable {
            toggled = true;
        }
        return RowOut { resp, toggled };
    }
    let selected = state.selected.as_deref() == Some(spec.key);
    let bg_rect = Rect::from_min_max(
        pos2(rect.left() + 6.0, rect.top() + 1.0),
        pos2(rect.right() - 6.0, rect.bottom() - 1.0),
    );
    if selected {
        let fill = if state.focused {
            p.selection
        } else {
            p.selection_inactive
        };
        ui.painter().rect_filled(bg_rect, 5.0, fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(bg_rect, 5.0, p.row_hover);
    }
    let x0 = rect.left() + 12.0 + spec.depth as f32 * INDENT;
    let cy = rect.center().y;
    let chevron_rect = Rect::from_min_size(pos2(x0, cy - 8.0), Vec2::splat(16.0));
    let mut toggled = key_toggled;
    if spec.expandable {
        let ico = if spec.expanded {
            Ico::ChevronDown
        } else {
            Ico::ChevronRight
        };
        icons::paint(
            ui.painter(),
            chevron_rect.shrink(1.0),
            ico,
            p.muted,
            &p,
            true,
        );
        if resp.clicked()
            && let Some(pt) = resp.interact_pointer_pos()
            && pt.x < chevron_rect.right() + 2.0
        {
            toggled = true;
        }
    }
    let icon_rect = Rect::from_min_size(pos2(x0 + 20.0, cy - 8.0), Vec2::splat(16.0));
    icons::paint(ui.painter(), icon_rect, spec.icon, p.icon, &p, true);
    if let Some(c) = spec.status {
        let center = pos2(icon_rect.right() - 1.0, icon_rect.bottom() - 2.0);
        ui.painter().circle_filled(center, 3.6, p.island_bg);
        ui.painter().circle_filled(center, 2.6, c);
    }
    let painter = ui.painter_at(rect);
    let label_pos = pos2(icon_rect.right() + 6.0, cy - label_galley.size().y / 2.0);
    let label_right = label_pos.x + label_galley.size().x;
    if let Some((start, end)) = found {
        let width = |chars: usize| {
            let part: String = spec.label.chars().take(chars).collect();
            let font = FontId::proportional(crate::ui::theme::ui_px(13.0));
            painter.layout_no_wrap(part, font, text_color).size().x
        };
        let mark = Rect::from_x_y_ranges(
            label_pos.x + width(start)..=label_pos.x + width(end),
            cy - 9.0..=cy + 9.0,
        );
        painter.rect_filled(mark, 3.0, p.search_match);
    }
    painter.galley(label_pos, label_galley, text_color);
    let mut x = label_right + 6.0;
    if let Some(b) = spec.badge {
        let r = theme::paint_badge(ui, pos2(x, cy), b);
        x = r.right() + 6.0;
    }
    if let Some((d, color)) = spec.detail {
        painter.text(
            pos2(x, cy),
            egui::Align2::LEFT_CENTER,
            d,
            FontId::proportional(crate::ui::theme::ui_px(12.0)),
            color,
        );
    }
    if resp.clicked() || resp.secondary_clicked() {
        state.selected = Some(spec.key.to_string());
    }
    if resp.double_clicked() && spec.expandable {
        toggled = true;
    }
    RowOut { resp, toggled }
}

fn toggle(state: &mut ExplorerState, key: &str, open: bool) {
    if open {
        state.expanded.remove(key);
    } else {
        state.expanded.insert(key.to_string());
    }
}

fn table_matches(t: &TableInfo, f: &str) -> bool {
    f.is_empty() || t.name.to_lowercase().contains(f)
}

/// Database of the selected row (if it is a database or something inside one).
fn selected_db(state: &ExplorerState, conns: &[ConnState]) -> Option<String> {
    let key = state.selected.as_deref()?;
    let (kind, rest) = key.split_once(':')?;
    if kind == "c" {
        return None;
    }
    let conn = conn_of_key(key)?;
    let c = conns.iter().find(|c| c.cfg.id == conn)?;
    let after = rest.split_once(':')?.1;
    // The database name may contain ':'; the longest match wins.
    c.databases
        .iter()
        .filter(|d| after == d.name || after.starts_with(&format!("{}:", d.name)))
        .max_by_key(|d| d.name.len())
        .map(|d| d.name.clone())
}

/// The first place where `query` is in `text`, in characters.
fn find_ignoring_case(text: &str, query: &str) -> Option<(usize, usize)> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let text: Vec<char> = text.chars().map(lower).collect();
    let query: Vec<char> = query.chars().map(lower).collect();
    if query.is_empty() {
        return None;
    }
    text.windows(query.len())
        .position(|w| w == query)
        .map(|start| (start, start + query.len()))
}

/// The tree has the keyboard: the last click was in the explorer, and no text field, menu or
/// dialog takes the keys.
fn has_keyboard(ui: &Ui, state: &ExplorerState) -> bool {
    state.focused
        && ui.is_enabled()
        && !ui.ctx().text_edit_focused()
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.memory(|m| m.top_modal_layer().is_none())
}

/// Where the keyboard moves the selection.
#[derive(Clone, Copy)]
enum Step {
    /// The search changed: stay on a row that still matches, else go to the next one.
    Search,
    Next,
    Previous,
}

/// Typing over the tree searches it, as in DataGrip: arrows go through the matches, Esc ends.
/// Without a search the arrows go through the rows. Taken before the grid sees the keys.
fn tree_keys(ui: &Ui, state: &mut ExplorerState) -> Option<Step> {
    if !has_keyboard(ui, state) || ui.input(|i| i.pointer.any_pressed()) {
        state.search = None;
        return None;
    }
    ui.input_mut(|i| {
        let none = egui::Modifiers::NONE;
        if i.consume_key(egui::Modifiers::COMMAND, egui::Key::F) {
            state.search.get_or_insert_default();
        }
        if state.search.is_some() && i.consume_key(none, egui::Key::Escape) {
            state.search = None;
        }
        let mut step = None;
        i.events.retain(|event| {
            let egui::Event::Text(text) = event else {
                return true;
            };
            // A space alone doesn't start a search.
            if state.search.is_some() || !text.trim().is_empty() {
                state.search.get_or_insert_default().push_str(text);
                step = Some(Step::Search);
            }
            false
        });
        if let Some(search) = state.search.as_mut()
            && i.consume_key(none, egui::Key::Backspace)
        {
            search.pop();
            step = Some(Step::Search);
            if search.is_empty() {
                state.search = None;
                step = None;
            }
        }
        if i.consume_key(none, egui::Key::ArrowDown) {
            step = Some(Step::Next);
        }
        if i.consume_key(none, egui::Key::ArrowUp) {
            step = Some(Step::Previous);
        }
        step
    })
}

impl ExplorerState {
    /// Selects the row a key leads to, once the rows of the frame are known.
    fn step(&mut self, ctx: &egui::Context, step: Step) {
        let rows = self.rows.take().unwrap_or_default();
        let searching = self.search.as_ref().is_some_and(|s| !s.is_empty());
        let current = rows
            .iter()
            .position(|(key, _)| self.selected.as_deref() == Some(key));
        let count = rows.len();
        let fits = |i: &usize| !searching || rows[*i].1;
        let target = match (step, current) {
            (Step::Search, at) => {
                let from = at.unwrap_or(0);
                (0..count).map(|n| (from + n) % count).find(fits)
            }
            // Matches go round; plain rows end at the edges.
            (Step::Next, at) if searching => {
                let from = at.map_or(0, |i| i + 1);
                (0..count).map(|n| (from + n) % count).find(fits)
            }
            (Step::Previous, at) if searching => {
                let from = at.unwrap_or(0) + count;
                (1..=count).map(|n| (from - n) % count).find(fits)
            }
            (Step::Next, at) => at.map_or(Some(0), |i| Some(i + 1)),
            (Step::Previous, at) => at.map_or(Some(0), |i| i.checked_sub(1)),
        };
        self.search_missed = searching && target.is_none();
        if let Some((key, _)) = target.and_then(|i| rows.into_iter().nth(i)) {
            self.selected_table = None;
            self.follow = Some(key.clone());
            self.selected = Some(key);
            ctx.request_repaint();
        }
    }

    /// The typed search, over the title of the panel so that no row is hidden.
    fn search_box(&self, ui: &Ui, panel: Rect) {
        let Some(search) = &self.search else {
            return;
        };
        let p = pal(ui);
        let painter = ui.painter();
        let color = if self.search_missed { p.error } else { p.text };
        let (shown, shown_color) = if search.is_empty() {
            (tr("Search").to_owned(), p.muted)
        } else {
            (search.clone(), color)
        };
        let font = FontId::proportional(crate::ui::theme::ui_px(13.0));
        let galley = painter.layout_no_wrap(shown, font, shown_color);
        let size = vec2((galley.size().x + 40.0).max(140.0), 28.0);
        let rect = Rect::from_min_size(panel.left_top() + vec2(8.0, 5.0), size);
        painter.rect(
            rect,
            6.0,
            p.popup_bg,
            egui::Stroke::new(
                1.0,
                if self.search_missed {
                    p.error
                } else {
                    p.accent
                },
            ),
            egui::StrokeKind::Inside,
        );
        let icon =
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0));
        icons::paint(painter, icon, Ico::Search, p.icon, &p, true);
        let at = pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, shown_color);
    }
}

/// Whether a shortcut of the selected row was pressed while the tree has the keyboard.
fn row_shortcut(
    ui: &Ui,
    state: &ExplorerState,
    key: &str,
    modifiers: egui::Modifiers,
    shortcut: egui::Key,
) -> bool {
    state.selected.as_deref() == Some(key)
        && has_keyboard(ui, state)
        && ui.input_mut(|i| i.consume_key(modifiers, shortcut))
}

/// F5 (#88): the schema of the selected row's database, or else the selected data source (or
/// every connected one when nothing is selected) like the toolbar's Refresh.
fn refresh_selection(
    state: &ExplorerState,
    conns: &[ConnState],
    actions: &mut Vec<ExplorerAction>,
) {
    let sel_conn = selected_conn(state);
    if let (Some(id), Some(db)) = (sel_conn, selected_db(state, conns)) {
        actions.push(ExplorerAction::LoadDatabase(id, db));
        return;
    }
    for c in conns {
        if matches!(c.status, ConnStatus::Connected) && sel_conn.is_none_or(|id| id == c.cfg.id) {
            actions.push(ExplorerAction::Refresh(c.cfg.id));
        }
    }
}

/// Connection of the selected row (if any).
fn selected_conn(state: &ExplorerState) -> Option<ConnId> {
    state.selected.as_deref().and_then(conn_of_key)
}

/// Tool window header + icon bar.
fn header(
    ui: &mut Ui,
    state: &mut ExplorerState,
    conns: &[ConnState],
    actions: &mut Vec<ExplorerAction>,
) {
    let p = pal(ui);
    ui.add_space(4.0);
    // Clipped rows: with a narrow panel they cannot widen the island.
    theme::clipped_row(ui, 30.0, |ui| {
        ui.add_space(14.0);
        let title_w = (ui.available_width() - 66.0).max(0.0);
        ui.allocate_ui_with_layout(
            vec2(title_w, 30.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(tr("Database Explorer"))
                            .font(theme::title(13.0))
                            .color(p.text),
                    )
                    .truncate(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            if theme::icon_button(ui, Ico::Minus, true, tr("Hide")).clicked() {
                actions.push(ExplorerAction::Hide);
            }
            let more = theme::icon_button(ui, Ico::MoreVert, true, tr("Options"));
            egui::Popup::menu(&more).show(|ui| {
                crate::ui::theme::menu(ui);
                if ui.button(tr("New Connection…")).clicked() {
                    actions.push(ExplorerAction::NewConnection);
                    ui.close();
                }
                if ui.button(tr("Expand Connections")).clicked() {
                    for c in conns {
                        state.expanded.insert(format!("c:{}", c.cfg.id));
                    }
                    for g in state.layout.groups.clone() {
                        state.layout.set_collapsed(&g, false);
                    }
                    ui.close();
                }
                if ui.button(tr("Collapse All")).clicked() {
                    state.expanded.clear();
                    for g in state.layout.groups.clone() {
                        state.layout.set_collapsed(&g, true);
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button(tr("New Group…")).clicked() {
                    state.open_group_dialog(None, None);
                    ui.close();
                }
                let mut sorted = state.layout.sort_by_name;
                if ui
                    .checkbox(&mut sorted, tr("Sort Connections by Name (A–Z)"))
                    .clicked()
                {
                    state.layout.sort_by_name = sorted;
                    ui.close();
                }
            });
        });
    });
    ui.add_space(2.0);

    let sel_conn = selected_conn(state);
    let sel_state = sel_conn.and_then(|id| conns.iter().find(|c| c.cfg.id == id));
    let connected = sel_state.is_some_and(|c| matches!(c.status, ConnStatus::Connected));
    let active = sel_state
        .is_some_and(|c| matches!(c.status, ConnStatus::Connected | ConnStatus::Connecting));
    let table = state
        .selected_table
        .clone()
        .filter(|t| Some(t.conn) == sel_conn);

    theme::clipped_row(ui, 30.0, |ui| {
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.x = 1.0;
        let plus = theme::icon_button(ui, Ico::Plus, true, tr("New"));
        let sel_driver = sel_state.map(|c| c.cfg.driver);
        let sel_db = sel_conn
            .and_then(|_| selected_db(state, conns))
            .or_else(|| sel_state.and_then(|c| c.default_db().map(str::to_string)));
        egui::Popup::menu(&plus).show(|ui| {
            crate::ui::theme::menu(ui);
            if ui.button(tr("New Connection…")).clicked() {
                actions.push(ExplorerAction::NewConnection);
                ui.close();
            }
            let sql = !sel_driver.is_some_and(|d| d.is_nosql());
            let can_db = connected && sel_driver.is_some_and(|d| d.can_create_databases());
            if ui
                .add_enabled(can_db, egui::Button::new(tr("New Database…")))
                .clicked()
                && let Some(id) = sel_conn
            {
                actions.push(ExplorerAction::NewDatabase(id));
                ui.close();
            }
            if ui
                .add_enabled(
                    connected && sql && sel_db.is_some(),
                    egui::Button::new(tr("New Table…")),
                )
                .clicked()
                && let (Some(conn), Some(db)) = (sel_conn, sel_db.clone())
            {
                let schema = table
                    .as_ref()
                    .filter(|t| t.db == db)
                    .map(|t| t.schema.clone());
                actions.push(ExplorerAction::NewTable { conn, db, schema });
                ui.close();
            }
            if ui
                .add_enabled(
                    connected && sql && sel_db.is_some(),
                    egui::Button::new(tr("New View…")),
                )
                .clicked()
                && let (Some(conn), Some(db)) = (sel_conn, sel_db.clone())
            {
                let schema = table
                    .as_ref()
                    .filter(|t| t.db == db)
                    .map(|t| t.schema.clone());
                actions.push(ExplorerAction::NewView { conn, db, schema });
                ui.close();
            }
        });
        if theme::icon_button(
            ui,
            Ico::Properties,
            sel_conn.is_some(),
            tr("Data Source Properties"),
        )
        .clicked()
            && let Some(id) = sel_conn
        {
            actions.push(ExplorerAction::Edit(id));
        }
        theme::toolbar_separator(ui);
        if theme::icon_button(ui, Ico::Refresh, !conns.is_empty(), tr("Refresh")).clicked() {
            for c in conns {
                if matches!(c.status, ConnStatus::Connected)
                    && sel_conn.is_none_or(|id| id == c.cfg.id)
                {
                    actions.push(ExplorerAction::Refresh(c.cfg.id));
                }
            }
        }
        if theme::icon_button(ui, Ico::Disconnect, active, tr("Disconnect")).clicked()
            && let Some(id) = sel_conn
        {
            actions.push(ExplorerAction::Disconnect(id));
        }
        theme::toolbar_separator(ui);
        if theme::icon_button(
            ui,
            Ico::JumpToConsole,
            sel_conn.is_some(),
            tr("Jump to Console"),
        )
        .clicked()
            && let Some(id) = sel_conn
        {
            actions.push(ExplorerAction::NewConsole(id, selected_db(state, conns)));
        }
        if theme::icon_button(ui, Ico::EditData, table.is_some(), tr("Edit Table Data")).clicked()
            && let Some(t) = table.clone()
        {
            actions.push(ExplorerAction::OpenTable(t));
        }
        if theme::icon_button(
            ui,
            Ico::Ddl,
            table.is_some() && connected,
            tr("Generate DDL"),
        )
        .clicked()
            && let Some(t) = table.clone()
        {
            actions.push(ExplorerAction::GenerateDdl(t));
        }
        theme::toolbar_separator(ui);
        let eye = theme::icon_button(ui, Ico::Filter, true, tr("Filter Tables"));
        if state.show_filter {
            ui.painter().rect_stroke(
                eye.rect,
                6.0,
                Stroke::new(1.0, p.control_border),
                egui::StrokeKind::Inside,
            );
        }
        if eye.clicked() {
            state.show_filter = !state.show_filter;
            if !state.show_filter {
                state.filter.clear();
            }
        }
    });
    if state.show_filter {
        ui.add_space(2.0);
        theme::clipped_row(ui, 28.0, |ui| {
            ui.add_space(12.0);
            let w = (ui.available_width() - 12.0).max(40.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.filter)
                    .hint_text(tr("Filter tables…"))
                    .desired_width(w)
                    .margin(vec2(8.0, 4.0)),
            );
        });
    }
    ui.add_space(4.0);
}

pub fn show(ui: &mut Ui, state: &mut ExplorerState, conns: &[ConnState]) -> Vec<ExplorerAction> {
    let mut actions = Vec::new();
    let p = pal(ui);
    let panel_rect = ui.max_rect();
    if ui.input(|i| i.pointer.any_pressed())
        && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
    {
        state.focused = panel_rect.contains(pos);
    }

    header(ui, state, conns, &mut actions);
    if state.focused
        && !ui.ctx().text_edit_focused()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5))
    {
        refresh_selection(state, conns, &mut actions);
    }

    let step = tree_keys(ui, state);
    state.rows = step.map(|_| Vec::new());

    let filter = state.filter.trim().to_lowercase();

    // The tree fills everything below the header, with vertical and horizontal scroll.
    // It reaches the island's edge, like the grid, so the horizontal bars of both panels
    // line up.
    let max_h = ui.available_height().max(0.0);
    let viewport_w = ui.available_width();
    egui::ScrollArea::both()
        .id_salt("explorer_tree")
        .auto_shrink([false, false])
        .max_height(max_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // All rows share the same width: the visible one or that of the longest row in
            // the previous frame, so the highlight covers the whole row when scrolling.
            state.row_width = viewport_w.max(state.widest_row);
            state.widest_row = 0.0;
            if conns.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(tr("Create a data source with Alt+Insert")).color(p.muted),
                    );
                    ui.add_space(6.0);
                    if theme::primary_button(ui, tr("New Connection…")).clicked() {
                        actions.push(ExplorerAction::NewConnection);
                    }
                });
            }
            connection_list(ui, state, &mut actions, conns, &filter);
            dashboard_rows(ui, state, &mut actions, &filter);
            ui.add_space(8.0);
            // The empty space below the rows takes a dragged connection out of its group.
            let rest = ui.available_size().max(vec2(0.0, 24.0));
            let (_, below) = ui.allocate_exact_size(rest, Sense::hover());
            if let Some(drag) = below.dnd_release_payload::<ConnDrag>() {
                state.layout.assign(drag.0, None);
            }
        });
    if let Some(step) = step {
        state.step(ui.ctx(), step);
    }
    state.search_box(ui, panel_rect);
    state.group_dialog_ui(ui.ctx());
    if (state.row_width - viewport_w.max(state.widest_row)).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    actions
}

/// The dashboards, in a folder below the connections (open unless collapsed).
fn dashboard_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    filter: &str,
) {
    let list: Vec<(u64, String)> = state
        .dashboards
        .iter()
        .filter(|(_, name)| filter.is_empty() || name.to_lowercase().contains(filter))
        .cloned()
        .collect();
    if !filter.is_empty() && list.is_empty() {
        return;
    }
    let key = "dashboards";
    let open = !filter.is_empty() || !state.collapsed.contains(key);
    let count = list.len().to_string();
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key,
            depth: 0,
            expandable: true,
            expanded: open,
            icon: Ico::Dashboard,
            label: tr("Dashboards"),
            badge: Some(&count),
            detail: None,
            status: None,
            label_color: None,
        },
    );
    if row.toggled {
        if open {
            state.collapsed.insert(key.to_string());
        } else {
            state.collapsed.remove(key);
        }
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(tr("New Dashboard…")).clicked() {
            actions.push(ExplorerAction::NewDashboard);
            ui.close();
        }
        if ui.button(tr("Import Dashboard…")).clicked() {
            actions.push(ExplorerAction::ImportDashboard);
            ui.close();
        }
    });
    if !open {
        return;
    }
    for (id, name) in list {
        let dkey = format!("dashboard:{id}");
        let row = tree_row(
            ui,
            state,
            RowSpec {
                key: &dkey,
                depth: 1,
                expandable: false,
                expanded: false,
                icon: Ico::Dashboard,
                label: &name,
                badge: None,
                detail: None,
                status: None,
                label_color: None,
            },
        );
        if row.resp.double_clicked() {
            actions.push(ExplorerAction::OpenDashboard(id));
        }
        row.resp.context_menu(|ui| {
            crate::ui::theme::menu(ui);
            for (label, action) in [
                (tr("Open"), ExplorerAction::OpenDashboard(id)),
                (tr("Rename…"), ExplorerAction::RenameDashboard(id)),
                (tr("Duplicate…"), ExplorerAction::DuplicateDashboard(id)),
                (tr("Export…"), ExplorerAction::ExportDashboard(id)),
                (tr("Delete…"), ExplorerAction::DeleteDashboard(id)),
            ] {
                if ui.button(label).clicked() {
                    actions.push(action);
                    ui.close();
                }
            }
        });
    }
}

/// The top level: groups with their connections, then the connections without a group.
fn connection_list(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    conns: &[ConnState],
    filter: &str,
) {
    let ids: Vec<ConnId> = conns.iter().map(|c| c.cfg.id).collect();
    let names: Vec<&str> = conns.iter().map(|c| c.cfg.name.as_str()).collect();
    let layout = state.layout.clone();
    for entry in layout.arrange(&ids, &names) {
        match entry {
            Entry::Connection(i) => connection_rows(ui, state, actions, &conns[i], filter),
            Entry::Group(name, members) => {
                let visible: Vec<&ConnState> = members
                    .iter()
                    .map(|&i| &conns[i])
                    .filter(|c| connection_visible(c, filter))
                    .collect();
                if !filter.is_empty() && visible.is_empty() {
                    continue;
                }
                let open = !filter.is_empty() || !state.layout.is_collapsed(name);
                if group_row(ui, state, name, members.len(), open) {
                    state.layout.set_collapsed(name, open);
                }
                if open {
                    state.depth_offset = 1;
                    for c in visible {
                        connection_rows(ui, state, actions, c, filter);
                    }
                    state.depth_offset = 0;
                }
            }
        }
    }
}

/// Whether the filter leaves the connection in the tree (its name or one of its objects match).
fn connection_visible(c: &ConnState, filter: &str) -> bool {
    filter.is_empty()
        || c.cfg.name.to_lowercase().contains(filter)
        || c.databases
            .iter()
            .any(|d| db_has_match(d, filter) || db_routines_match(c, d, filter))
}

/// A group's row; returns true when it was toggled.
fn group_row(ui: &mut Ui, state: &mut ExplorerState, name: &str, count: usize, open: bool) -> bool {
    let key = format!("g:{name}");
    let badge = count.to_string();
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &key,
            depth: 0,
            expandable: true,
            expanded: open,
            icon: Ico::Folder,
            label: name,
            badge: Some(&badge),
            detail: None,
            status: None,
            label_color: None,
        },
    );
    if let Some(drag) = row.resp.dnd_release_payload::<ConnDrag>() {
        state.layout.assign(drag.0, Some(name));
        state.layout.set_collapsed(name, false);
    }
    drop_highlight(ui, &row.resp);
    let p = pal(ui);
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(tr("Rename Group…")).clicked() {
            state.open_group_dialog(Some(name.to_string()), None);
            ui.close();
        }
        if ui
            .button(RichText::new(tr("Delete Group")).color(p.error))
            .on_hover_text(tr("Its connections move out of the group"))
            .clicked()
        {
            state.layout.delete(name);
            ui.close();
        }
    });
    row.toggled
}

/// A connection row can be dragged onto a group, onto another connection (into its group) or
/// below the rows (out of any group).
fn connection_drag(
    ui: &mut Ui,
    state: &mut ExplorerState,
    resp: egui::Response,
    id: ConnId,
) -> egui::Response {
    // The row senses drags too; a click is still a click.
    let resp = resp.interact(Sense::drag());
    resp.dnd_set_drag_payload(ConnDrag(id));
    if let Some(dropped) = resp.dnd_release_payload::<ConnDrag>()
        && dropped.0 != id
    {
        let group = state.layout.group_of(id).map(str::to_string);
        state.layout.assign(dropped.0, group.as_deref());
    }
    drop_highlight(ui, &resp);
    resp
}

/// Outlines the row under a dragged connection.
fn drop_highlight(ui: &Ui, resp: &egui::Response) {
    if resp.dnd_hover_payload::<ConnDrag>().is_some() {
        let p = pal(ui);
        ui.painter().rect_stroke(
            resp.rect.shrink2(vec2(6.0, 1.0)),
            5.0,
            Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// "Move to Group" in a connection's menu.
fn move_to_group_menu(ui: &mut Ui, state: &mut ExplorerState, id: ConnId) {
    ui.menu_button(tr("Move to Group"), |ui| {
        crate::ui::theme::menu(ui);
        let current = state.layout.group_of(id).map(str::to_string);
        if ui
            .add_enabled(current.is_some(), egui::Button::new(tr("No Group")))
            .clicked()
        {
            state.layout.assign(id, None);
            ui.close();
        }
        if !state.layout.groups.is_empty() {
            ui.separator();
        }
        for g in state.layout.groups.clone() {
            if ui
                .add(egui::Button::selectable(current.as_deref() == Some(&g), &g))
                .clicked()
            {
                state.layout.assign(id, Some(&g));
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tr("New Group…")).clicked() {
            state.open_group_dialog(None, Some(id));
            ui.close();
        }
    });
}

impl ExplorerState {
    fn open_group_dialog(&mut self, old_name: Option<String>, conn: Option<ConnId>) {
        self.group_dialog = Some(GroupDialog {
            name: old_name.clone().unwrap_or_default(),
            old_name,
            conn,
            focus: true,
            invalid: false,
        });
    }

    /// Whether a dialog of the explorer is open (the app's shortcuts stay off).
    pub fn has_dialog(&self) -> bool {
        self.group_dialog.is_some()
    }

    fn group_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.group_dialog else {
            return;
        };
        let mut close = false;
        egui::Modal::new(egui::Id::new("connection_group_dialog")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading(if dialog.old_name.is_some() {
                tr("Rename group")
            } else {
                tr("New group")
            });
            let response = ui.add(
                egui::TextEdit::singleline(&mut dialog.name)
                    .char_limit(120)
                    .hint_text(tr("Group name")),
            );
            if std::mem::take(&mut dialog.focus) {
                response.request_focus();
            }
            if dialog.invalid {
                ui.colored_label(ui.visuals().error_fg_color, tr("Enter a unique group name"));
            }
            ui.horizontal(|ui| {
                let enter = (response.has_focus() || response.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(tr("Save")).clicked() || enter {
                    let name = dialog.name.trim().to_string();
                    let valid = match &dialog.old_name {
                        Some(old) => self.layout.rename(old, &name),
                        None => self.layout.create(&name),
                    };
                    if valid {
                        if let Some(conn) = dialog.conn {
                            self.layout.assign(conn, Some(&name));
                        }
                        close = true;
                    } else {
                        dialog.invalid = true;
                    }
                }
                if ui.button(tr("Cancel")).clicked() {
                    close = true;
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        });
        if close {
            self.group_dialog = None;
        }
    }
}

fn db_has_match(d: &DatabaseInfo, filter: &str) -> bool {
    d.schemas.as_ref().is_some_and(|ss| {
        ss.iter()
            .any(|s| s.tables.iter().any(|t| table_matches(t, filter)))
    })
}

fn routine_matches(r: &RoutineInfo, f: &str) -> bool {
    f.is_empty() || r.name.to_lowercase().contains(f)
}

/// Routines of `schema` (all of them when the database has a single schema).
fn schema_routines<'a>(
    routines: Option<&'a RoutineList>,
    schema: Option<&'a str>,
) -> impl Iterator<Item = &'a RoutineInfo> {
    routines
        .and_then(|l| l.items.as_deref())
        .unwrap_or_default()
        .iter()
        .filter(move |r| schema.is_none_or(|s| r.schema == s))
}

/// Filtering by name also finds routines (once they are loaded).
fn db_routines_match(c: &ConnState, d: &DatabaseInfo, filter: &str) -> bool {
    !filter.is_empty()
        && schema_routines(c.routines.get(&d.name), None).any(|r| routine_matches(r, filter))
}

fn connection_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    c: &ConnState,
    filter: &str,
) {
    let p = pal(ui);
    let filtering = !filter.is_empty();
    let id = c.cfg.id;
    let name_match = filtering && c.cfg.name.to_lowercase().contains(filter);
    let any_table = c
        .databases
        .iter()
        .any(|d| db_has_match(d, filter) || db_routines_match(c, d, filter));
    if !connection_visible(c, filter) {
        return;
    }
    let ckey = format!("c:{id}");
    let open = state.expanded.contains(&ckey) || (filtering && any_table);
    let (dot, detail) = match &c.status {
        ConnStatus::Disconnected => (None, None),
        ConnStatus::Connecting => (Some(p.warn), Some((tr("connecting…"), p.muted))),
        ConnStatus::Connected => (Some(p.ok), None),
        ConnStatus::Error(_) => (Some(p.error), Some((tr("error"), p.error))),
    };
    let environment = theme::environment(&c.cfg);
    let detail = detail.or(environment.map(|(env, color)| (theme::environment_name(env), color)));
    let badge = (!c.databases.is_empty()).then(|| c.databases.len().to_string());
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &ckey,
            depth: 0,
            expandable: true,
            expanded: open,
            icon: Ico::Driver(c.cfg.driver),
            label: &c.cfg.name,
            badge: badge.as_deref(),
            detail,
            status: dot,
            label_color: None,
        },
    );
    let mut resp = connection_drag(ui, state, row.resp, id);
    if let Some((_, color)) = environment {
        let r = resp.rect;
        ui.painter().vline(
            r.left() + 1.5,
            egui::Rangef::new(r.top() + 4.0, r.bottom() - 4.0),
            egui::Stroke::new(3.0, color),
        );
    }
    if let ConnStatus::Error(e) = &c.status {
        resp = resp.on_hover_text(RichText::new(e).color(p.error));
    } else {
        resp = resp.on_hover_text(connection_summary(c));
    }
    if row.toggled {
        toggle(state, &ckey, open);
        if !open && matches!(c.status, ConnStatus::Disconnected | ConnStatus::Error(_)) {
            actions.push(ExplorerAction::Connect(id));
        }
    }
    resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        let connected = matches!(c.status, ConnStatus::Connected);
        if ui
            .add_enabled(!connected, egui::Button::new(tr("Connect")))
            .clicked()
        {
            actions.push(ExplorerAction::Connect(id));
            state.expanded.insert(ckey.clone());
            ui.close();
        }
        if ui
            .add_enabled(
                !matches!(c.status, ConnStatus::Disconnected),
                egui::Button::new(tr("Disconnect")),
            )
            .clicked()
        {
            actions.push(ExplorerAction::Disconnect(id));
            ui.close();
        }
        if ui
            .add_enabled(
                connected,
                egui::Button::new(tr("Refresh")).shortcut_text("F5"),
            )
            .clicked()
        {
            actions.push(ExplorerAction::Refresh(id));
            ui.close();
        }
        ui.separator();
        if c.cfg.driver.can_create_databases()
            && ui
                .add_enabled(connected, egui::Button::new(tr("New Database…")))
                .clicked()
        {
            actions.push(ExplorerAction::NewDatabase(id));
            ui.close();
        }
        if crate::db::restore::supported(c.cfg.driver)
            && ui
                .add_enabled(
                    connected && !c.cfg.read_only,
                    egui::Button::new(tr("Restore database…")),
                )
                .clicked()
        {
            actions.push(ExplorerAction::Restore {
                conn: id,
                db: None,
                source: None,
            });
            ui.close();
        }
        if ui.button(tr("New Console")).clicked() {
            actions.push(ExplorerAction::NewConsole(id, None));
            ui.close();
        }
        if crate::db::script::supported(c.cfg.driver)
            && ui
                .add_enabled(
                    connected && !c.cfg.read_only,
                    egui::Button::new(tr("Run SQL Script…")),
                )
                .clicked()
        {
            actions.push(ExplorerAction::RunScript(id, None));
            ui.close();
        }
        if crate::db::schema_compare::supported(c.cfg.driver)
            && ui
                .add_enabled(connected, egui::Button::new(tr("Compare Schemas…")))
                .clicked()
        {
            actions.push(ExplorerAction::CompareSchemas {
                conn: id,
                db: None,
                schema: None,
            });
            ui.close();
        }
        if crate::db::sessions::supported(c.cfg.driver)
            && ui
                .add_enabled(connected, egui::Button::new(tr("Session Monitor…")))
                .clicked()
        {
            actions.push(ExplorerAction::SessionMonitor(id));
            ui.close();
        }
        ui.separator();
        move_to_group_menu(ui, state, id);
        if ui.button(tr("Properties…")).clicked() {
            actions.push(ExplorerAction::Edit(id));
            ui.close();
        }
        if ui.button(tr("Duplicate")).clicked() {
            actions.push(ExplorerAction::Duplicate(id));
            ui.close();
        }
        if ui
            .button(tr("Copy as URL"))
            .on_hover_text(tr(
                "The connection's URL for other tools, without the password",
            ))
            .clicked()
        {
            ui.ctx().copy_text(crate::db::url::connection_url(&c.cfg));
            ui.close();
        }
        if state.several_workspaces && ui.button(tr("Remove from workspace")).clicked() {
            actions.push(ExplorerAction::RemoveFromWorkspace(id));
            ui.close();
        }
        if ui
            .button(RichText::new(tr("Delete…")).color(p.error))
            .clicked()
        {
            actions.push(ExplorerAction::Delete(id));
            ui.close();
        }
    });
    if !open {
        return;
    }
    if let ConnStatus::Error(e) = &c.status {
        error_line(ui, state.depth_offset + 1, e);
    }
    for d in &c.databases {
        database_rows(ui, state, actions, c, d, filter, name_match);
    }
    if !filtering
        && matches!(c.status, ConnStatus::Connected)
        && crate::db::users::UserModel::of(c.cfg.driver).is_some()
    {
        users_rows(ui, state, actions, c);
    }
    if !filtering {
        console_rows(ui, state, actions, c);
    }
}

/// "Consoles" folder at server level: the data source's consoles saved on disk (#92).
fn console_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    c: &ConnState,
) {
    let id = c.cfg.id;
    let Some(consoles) = state.saved_consoles.get(&id).cloned() else {
        return;
    };
    let key = format!("consoles:{id}");
    let open = state.expanded.contains(&key);
    let count = consoles.len().to_string();
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &key,
            depth: 1,
            expandable: true,
            expanded: open,
            icon: Ico::Folder,
            label: tr("Consoles"),
            badge: Some(&count),
            detail: None,
            status: None,
            label_color: None,
        },
    );
    if row.toggled {
        toggle(state, &key, open);
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(tr("New console")).clicked() {
            actions.push(ExplorerAction::NewConsole(id, None));
            ui.close();
        }
    });
    if !open {
        return;
    }
    let p = pal(ui);
    for console in &consoles {
        let ckey = format!("console:{id}:{}", console.path.display());
        let row = tree_row(
            ui,
            state,
            RowSpec {
                key: &ckey,
                depth: 2,
                expandable: false,
                expanded: false,
                icon: Ico::Console,
                label: &console.name,
                badge: None,
                detail: None,
                status: None,
                label_color: None,
            },
        );
        if row.resp.double_clicked() {
            actions.push(ExplorerAction::OpenSavedConsole(id, console.path.clone()));
        }
        row.resp.context_menu(|ui| {
            crate::ui::theme::menu(ui);
            if ui.button(tr("Open")).clicked() {
                actions.push(ExplorerAction::OpenSavedConsole(id, console.path.clone()));
                ui.close();
            }
            if ui.button(tr("Rename…")).clicked() {
                actions.push(ExplorerAction::RenameSavedConsole(console.path.clone()));
                ui.close();
            }
            ui.separator();
            if ui
                .button(RichText::new(tr("Delete…")).color(p.error))
                .clicked()
            {
                actions.push(ExplorerAction::DeleteSavedConsole(console.path.clone()));
                ui.close();
            }
        });
    }
}

/// "Users" (MySQL / MariaDB) or "Roles" (PostgreSQL) folder at server level, after the databases.
fn users_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    c: &ConnState,
) {
    let p = pal(ui);
    let id = c.cfg.id;
    let driver = c.cfg.driver;
    let roles = driver == Driver::Postgres;
    let ukey = format!("u:{id}");
    let open = state.expanded.contains(&ukey);
    let node = &c.users;
    let badge = node.list.as_ref().map(|l| l.accounts.len().to_string());
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &ukey,
            depth: 1,
            expandable: true,
            expanded: open,
            icon: Ico::Folder,
            label: if roles { tr("Roles") } else { tr("Users") },
            badge: badge.as_deref(),
            detail: node.loading.then(|| (tr("loading…"), p.muted)),
            status: None,
            label_color: None,
        },
    );
    if row.toggled {
        toggle(state, &ukey, open);
    }
    if (row.toggled && !open || row.resp.clicked()) && node.list.is_none() && !node.loading {
        actions.push(ExplorerAction::LoadUsers(id));
    }
    let new_label = if roles {
        tr("New Role…")
    } else {
        tr("New User…")
    };
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(new_label).clicked() {
            actions.push(ExplorerAction::NewUser(id));
            ui.close();
        }
        if ui
            .add_enabled(!node.loading, egui::Button::new(tr("Refresh")))
            .clicked()
        {
            actions.push(ExplorerAction::LoadUsers(id));
            ui.close();
        }
    });
    if !open {
        return;
    }
    if let Some(e) = &node.error {
        error_line(ui, state.depth_offset + 2, e);
    }
    let Some(list) = &node.list else { return };
    for a in &list.accounts {
        let label = if a.account.name.is_empty() {
            format!("{}{}", tr("(anonymous)"), a.account.label(driver))
        } else {
            a.account.label(driver)
        };
        let akey = format!("ua:{id}:{label}");
        let row = tree_row(
            ui,
            state,
            RowSpec {
                key: &akey,
                depth: 2,
                expandable: false,
                expanded: false,
                icon: Ico::User,
                label: &label,
                badge: None,
                detail: (roles && !a.can_login).then(|| (tr("no login"), p.muted)),
                status: None,
                label_color: None,
            },
        );
        if row.resp.double_clicked() {
            actions.push(ExplorerAction::EditUser(id, a.account.clone()));
        }
        row.resp.context_menu(|ui| {
            crate::ui::theme::menu(ui);
            if ui
                .button(if roles {
                    tr("Edit Role…")
                } else {
                    tr("Edit User…")
                })
                .clicked()
            {
                actions.push(ExplorerAction::EditUser(id, a.account.clone()));
                ui.close();
            }
            if ui.button(new_label).clicked() {
                actions.push(ExplorerAction::NewUser(id));
                ui.close();
            }
            ui.separator();
            if ui
                .button(
                    RichText::new(if roles {
                        tr("Drop Role…")
                    } else {
                        tr("Drop User…")
                    })
                    .color(p.error),
                )
                .clicked()
            {
                actions.push(ExplorerAction::DropUser(id, a.account.clone()));
                ui.close();
            }
        });
    }
}

/// Red error message below a node.
fn error_line(ui: &mut Ui, depth: usize, msg: &str) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.add_space(12.0 + depth as f32 * INDENT + 20.0);
        ui.add(egui::Label::new(RichText::new(msg).small().color(p.error)).wrap());
    });
}

#[allow(clippy::too_many_arguments)]
fn database_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    c: &ConnState,
    d: &DatabaseInfo,
    filter: &str,
    name_match: bool,
) {
    let p = pal(ui);
    let filtering = !filter.is_empty();
    let id = c.cfg.id;
    let has_match = db_has_match(d, filter) || db_routines_match(c, d, filter);
    let routines = c.routines.get(&d.name);
    if filtering && !has_match && !name_match {
        return;
    }
    let dkey = format!("d:{id}:{}", d.name);
    let open = state.expanded.contains(&dkey) || (filtering && has_match);
    let loading = c.loading.contains(&d.name);
    let multi_db = c.cfg.driver.has_databases();
    // Show the default schema directly when it is the only one.
    let flat = d
        .schemas
        .as_ref()
        .is_some_and(|schemas| match schemas.as_slice() {
            [schema] => {
                c.cfg.driver.flat_schema()
                    || (c.cfg.driver == Driver::MsSql && schema.name == "dbo")
            }
            _ => false,
        });
    let badge = d.schemas.as_ref().map(|ss| {
        if flat {
            ss.iter().map(|s| s.tables.len()).sum::<usize>().to_string()
        } else {
            ss.len().to_string()
        }
    });
    let detail = if loading {
        Some((tr("loading…"), p.muted))
    } else if d.current && multi_db {
        Some((tr("default"), p.muted))
    } else {
        None
    };
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &dkey,
            depth: 1,
            expandable: true,
            expanded: open,
            icon: Ico::Database,
            label: &d.name,
            badge: badge.as_deref(),
            detail,
            status: None,
            label_color: None,
        },
    );
    if row.toggled {
        toggle(state, &dkey, open);
        if !open && d.schemas.is_none() && !loading && matches!(c.status, ConnStatus::Connected) {
            actions.push(ExplorerAction::LoadDatabase(id, d.name.clone()));
        }
    }
    let db_name = d.name.clone();
    if row.resp.clicked() {
        actions.push(ExplorerAction::BrowseObjects(ObjectScope {
            conn: id,
            db: db_name.clone(),
            schema: None,
            kind: None,
        }));
        if d.schemas.is_none() && !loading && matches!(c.status, ConnStatus::Connected) {
            actions.push(ExplorerAction::LoadDatabase(id, db_name.clone()));
        }
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if !c.cfg.driver.is_nosql()
            && ui
                .add_enabled(
                    c.status == ConnStatus::Connected,
                    egui::Button::new(tr("Back up database…")),
                )
                .clicked()
        {
            actions.push(ExplorerAction::Backup(id, db_name.clone()));
            ui.close();
        }
        if crate::db::restore::supported(c.cfg.driver)
            && ui
                .add_enabled(
                    c.status == ConnStatus::Connected && !c.cfg.read_only,
                    egui::Button::new(tr("Restore database…")),
                )
                .clicked()
        {
            actions.push(ExplorerAction::Restore {
                conn: id,
                db: Some(db_name.clone()),
                source: None,
            });
            ui.close();
        }
        if ui.button(tr("New Console")).clicked() {
            actions.push(ExplorerAction::NewConsole(id, Some(db_name.clone())));
            ui.close();
        }
        let connected = matches!(c.status, ConnStatus::Connected);
        if crate::db::script::supported(c.cfg.driver)
            && ui
                .add_enabled(
                    connected && !c.cfg.read_only,
                    egui::Button::new(tr("Run SQL Script…")),
                )
                .clicked()
        {
            actions.push(ExplorerAction::RunScript(id, Some(db_name.clone())));
            ui.close();
        }
        if crate::db::schema_compare::supported(c.cfg.driver)
            && ui
                .add_enabled(connected, egui::Button::new(tr("Compare Schemas…")))
                .clicked()
        {
            actions.push(ExplorerAction::CompareSchemas {
                conn: id,
                db: Some(db_name.clone()),
                schema: None,
            });
            ui.close();
        }
        let sql = !c.cfg.driver.is_nosql();
        if sql
            && ui
                .add_enabled(connected, egui::Button::new(tr("New Table…")))
                .clicked()
        {
            actions.push(ExplorerAction::NewTable {
                conn: id,
                db: db_name.clone(),
                schema: None,
            });
            ui.close();
        }
        if sql
            && ui
                .add_enabled(connected, egui::Button::new(tr("New View…")))
                .clicked()
        {
            actions.push(ExplorerAction::NewView {
                conn: id,
                db: db_name.clone(),
                schema: None,
            });
            ui.close();
        }
        if routines.is_some() {
            new_routine_buttons(ui, actions, id, &db_name, None, connected);
        }
        if c.cfg.driver.can_create_databases()
            && ui
                .add_enabled(connected, egui::Button::new(tr("New Database…")))
                .clicked()
        {
            actions.push(ExplorerAction::NewDatabase(id));
            ui.close();
        }
        ui.separator();
        if ui
            .add_enabled(
                connected && !loading,
                egui::Button::new(tr("Refresh")).shortcut_text("F5"),
            )
            .clicked()
        {
            actions.push(ExplorerAction::LoadDatabase(id, db_name.clone()));
            ui.close();
        }
        if ui.button(tr("Copy Name")).clicked() {
            ui.ctx().copy_text(db_name.clone());
            ui.close();
        }
        if c.cfg.driver.can_create_databases() {
            ui.separator();
            // The connection's default database cannot be dropped from its own session.
            let btn = egui::Button::new(RichText::new(tr("Drop…")).color(p.error));
            let resp = ui.add_enabled(connected && !d.current, btn);
            let resp = if d.current {
                resp.on_disabled_hover_text(tr("It is the connection's default database"))
            } else {
                resp
            };
            if resp.clicked() {
                actions.push(ExplorerAction::DropDatabase(id, db_name.clone()));
                ui.close();
            }
        }
    });
    if !open {
        return;
    }
    if let Some(e) = c.db_errors.get(&d.name) {
        error_line(ui, state.depth_offset + 2, e);
    }
    let Some(schemas) = &d.schemas else {
        if loading {
            ui.horizontal(|ui| {
                ui.add_space(12.0 + 2.0 * INDENT + 20.0);
                ui.add(egui::Spinner::new().size(12.0).color(p.muted));
                ui.label(RichText::new(tr("loading…")).small().color(p.muted));
            });
        }
        return;
    };
    if flat {
        if let Some(s) = schemas.first() {
            object_groups(
                ui,
                state,
                actions,
                id,
                &d.name,
                s,
                routines,
                filter,
                2,
                crate::ui::table_menu::TableContext {
                    driver: c.cfg.driver,
                    connected: c.status == ConnStatus::Connected,
                    read_only: c.cfg.read_only,
                },
            );
        }
        if !c.cfg.driver.is_nosql() {
            backup_rows(
                ui,
                state,
                actions,
                id,
                &d.name,
                2,
                crate::db::restore::supported(c.cfg.driver)
                    && c.status == ConnStatus::Connected
                    && !c.cfg.read_only,
            );
        }
        return;
    }
    for s in schemas {
        schema_rows(
            ui,
            state,
            actions,
            id,
            &d.name,
            schemas,
            s,
            routines,
            filter,
            name_match,
            crate::ui::table_menu::TableContext {
                driver: c.cfg.driver,
                connected: c.status == ConnStatus::Connected,
                read_only: c.cfg.read_only,
            },
        );
    }
    if !c.cfg.driver.is_nosql() {
        backup_rows(
            ui,
            state,
            actions,
            id,
            &d.name,
            2,
            crate::db::restore::supported(c.cfg.driver)
                && c.status == ConnStatus::Connected
                && !c.cfg.read_only,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn schema_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    conn: ConnId,
    db: &str,
    _all: &[SchemaInfo],
    s: &SchemaInfo,
    routines: Option<&RoutineList>,
    filter: &str,
    name_match: bool,
    table_context: crate::ui::table_menu::TableContext,
) {
    let filtering = !filter.is_empty();
    let skey = format!("s:{conn}:{db}:{}", s.name);
    let s_any = s.tables.iter().any(|t| table_matches(t, filter))
        || (filtering
            && schema_routines(routines, Some(&s.name)).any(|r| routine_matches(r, filter)));
    if filtering && !s_any && !name_match {
        return;
    }
    let s_open = state.expanded.contains(&skey) || (filtering && s_any);
    let n = s.tables.len().to_string();
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &skey,
            depth: 2,
            expandable: true,
            expanded: s_open,
            icon: Ico::Schema,
            label: &s.name,
            badge: None,
            detail: (state.settings.counts && !s.tables.is_empty())
                .then_some((n.as_str(), pal(ui).muted)),
            status: None,
            label_color: None,
        },
    );
    if row.resp.clicked() {
        actions.push(ExplorerAction::BrowseObjects(ObjectScope {
            conn,
            db: db.to_string(),
            schema: Some(s.name.clone()),
            kind: None,
        }));
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(tr("New Table…")).clicked() {
            actions.push(ExplorerAction::NewTable {
                conn,
                db: db.to_string(),
                schema: Some(s.name.clone()),
            });
            ui.close();
        }
        if ui.button(tr("New View…")).clicked() {
            actions.push(ExplorerAction::NewView {
                conn,
                db: db.to_string(),
                schema: Some(s.name.clone()),
            });
            ui.close();
        }
        if routines.is_some() {
            new_routine_buttons(ui, actions, conn, db, Some(&s.name), true);
        }
        if crate::db::schema_compare::supported(table_context.driver)
            && ui
                .add_enabled(
                    table_context.connected,
                    egui::Button::new(tr("Compare Schemas…")),
                )
                .clicked()
        {
            actions.push(ExplorerAction::CompareSchemas {
                conn,
                db: Some(db.to_string()),
                schema: Some(s.name.clone()),
            });
            ui.close();
        }
        if ui.button(tr("Copy Name")).clicked() {
            ui.ctx().copy_text(s.name.clone());
            ui.close();
        }
    });
    if row.toggled {
        toggle(state, &skey, s_open);
    }
    if s_open {
        object_groups(
            ui,
            state,
            actions,
            conn,
            db,
            s,
            routines,
            filter,
            3,
            table_context,
        );
    }
}

fn backup_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    conn: ConnId,
    db: &str,
    depth: usize,
    restore: bool,
) {
    let records: Vec<_> = state
        .backups
        .iter()
        .filter(|r| r.conn == conn && r.db == db)
        .cloned()
        .collect();
    let key = format!("backups:{conn}:{db}");
    let open = state.expanded.contains(&key);
    let count = records.len().to_string();
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &key,
            depth,
            expandable: true,
            expanded: open,
            icon: Ico::Backup,
            label: tr("Backups"),
            badge: None,
            detail: state
                .settings
                .counts
                .then_some((count.as_str(), pal(ui).muted)),
            status: None,
            label_color: None,
        },
    );
    if row.toggled {
        toggle(state, &key, open);
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(tr("Back up database…")).clicked() {
            actions.push(ExplorerAction::Backup(conn, db.into()));
            ui.close();
        }
        if ui
            .add_enabled(restore, egui::Button::new(tr("Restore database…")))
            .clicked()
        {
            actions.push(ExplorerAction::Restore {
                conn,
                db: Some(db.into()),
                source: None,
            });
            ui.close();
        }
    });
    if open {
        if records.is_empty() {
            ui.indent(&key, |ui| {
                ui.label(tr("No backups yet"));
            });
        }
        for (index, record) in records.iter().enumerate().rev() {
            let label = format!("{} · {}", record.created, record.mode.label());
            let row = tree_row(
                ui,
                state,
                RowSpec {
                    key: &format!("{key}:{index}"),
                    depth: depth + 1,
                    expandable: false,
                    expanded: false,
                    icon: Ico::Backup,
                    label: &label,
                    badge: None,
                    detail: None,
                    status: None,
                    label_color: None,
                },
            );
            let response = row.resp.on_hover_text(&record.destination);
            if response.double_clicked() {
                actions.push(ExplorerAction::Backup(conn, db.into()));
            }
            response.context_menu(|ui| {
                crate::ui::theme::menu(ui);
                if ui
                    .add_enabled(restore, egui::Button::new(tr("Restore from this backup…")))
                    .clicked()
                {
                    actions.push(ExplorerAction::Restore {
                        conn,
                        db: Some(db.into()),
                        source: Some(record.destination.clone()),
                    });
                    ui.close();
                }
                if ui.button(tr("Copy path")).clicked() {
                    ui.ctx().copy_text(record.destination.clone());
                    ui.close();
                }
            });
        }
    }
}

/// "tables" / "views" folders of a schema and their objects.
#[allow(clippy::too_many_arguments)]
fn object_groups(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    conn: ConnId,
    db: &str,
    s: &SchemaInfo,
    // Procedures and functions of the database (`None` on engines without them).
    routines: Option<&RoutineList>,
    filter: &str,
    depth: usize,
    // Redis and MongoDB: their own folder names, and no DDL or import (MongoDB can copy). Schema-level
    // callers (only SQL engines get there) pass any SQL driver.
    table_context: crate::ui::table_menu::TableContext,
) {
    let driver = table_context.driver;
    let p = pal(ui);
    let filtering = !filter.is_empty();
    let sql = !driver.is_nosql();
    let groups: &[(ObjectKind, &str, &str)] = match driver {
        Driver::Redis => &[(ObjectKind::Table, tr("key groups"), "t")],
        Driver::MongoDb => &[
            (ObjectKind::Table, tr("collections"), "t"),
            (ObjectKind::View, tr("views"), "v"),
        ],
        Driver::InfluxDb => &[(ObjectKind::Table, tr("measurements"), "t")],
        Driver::Kusto => &[
            (ObjectKind::Table, tr("Tables"), "t"),
            (ObjectKind::View, tr("Materialized views"), "v"),
        ],
        Driver::Prometheus => &[(ObjectKind::Table, tr("metrics"), "t")],
        _ => &[
            (ObjectKind::Table, tr("Tables"), "t"),
            (ObjectKind::View, tr("Views"), "v"),
        ],
    };
    for &(kind, label, gk) in groups {
        let tables: Vec<&TableInfo> = s
            .tables
            .iter()
            .filter(|t| t.kind == kind && table_matches(t, filter))
            .collect();
        if filtering && tables.is_empty() {
            continue;
        }
        let gkey = format!("g:{conn}:{db}:{}:{gk}", s.name);
        let g_open = state.expanded.contains(&gkey) || filtering;
        let n = tables.len().to_string();
        let row = tree_row(
            ui,
            state,
            RowSpec {
                key: &gkey,
                depth,
                expandable: true,
                expanded: g_open,
                icon: Ico::Folder,
                label,
                badge: None,
                detail: state.settings.counts.then_some((n.as_str(), p.muted)),
                status: None,
                label_color: None,
            },
        );
        if row.resp.clicked() {
            state.selected_table = None;
            actions.push(ExplorerAction::BrowseObjects(ObjectScope {
                conn,
                db: db.to_string(),
                schema: Some(s.name.clone()),
                kind: Some(kind),
            }));
        }
        if kind == ObjectKind::Table && sql {
            row.resp.context_menu(|ui| {
                crate::ui::theme::menu(ui);
                if ui.button(tr("New Table…")).clicked() {
                    actions.push(ExplorerAction::NewTable {
                        conn,
                        db: db.to_string(),
                        schema: Some(s.name.clone()),
                    });
                    ui.close();
                }
            });
        } else if sql {
            row.resp.context_menu(|ui| {
                crate::ui::theme::menu(ui);
                if ui.button(tr("New View…")).clicked() {
                    actions.push(ExplorerAction::NewView {
                        conn,
                        db: db.to_string(),
                        schema: Some(s.name.clone()),
                    });
                    ui.close();
                }
            });
        }
        if row.toggled {
            toggle(state, &gkey, g_open);
        }
        if !g_open {
            continue;
        }
        for t in tables {
            let tref = TableRef {
                conn,
                db: db.to_string(),
                schema: s.name.clone(),
                table: t.name.clone(),
            };
            table_rows(ui, state, actions, tref, t, depth + 1, table_context);
        }
    }
    if let Some(list) = routines {
        for kind in [RoutineKind::Procedure, RoutineKind::Function] {
            routine_group(
                ui, state, actions, conn, db, &s.name, list, kind, filter, depth,
            );
        }
    }
}

fn new_routine_buttons(
    ui: &mut Ui,
    actions: &mut Vec<ExplorerAction>,
    conn: ConnId,
    db: &str,
    schema: Option<&str>,
    enabled: bool,
) {
    for (kind, label) in [
        (RoutineKind::Procedure, tr("New Procedure…")),
        (RoutineKind::Function, tr("New Function…")),
    ] {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            actions.push(ExplorerAction::NewRoutine {
                conn,
                db: db.to_string(),
                schema: schema.map(str::to_string),
                kind,
            });
            ui.close();
        }
    }
}

/// "Procedures" / "Functions" folder of a schema and its routines.
#[allow(clippy::too_many_arguments)]
fn routine_group(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    conn: ConnId,
    db: &str,
    schema: &str,
    list: &RoutineList,
    kind: RoutineKind,
    filter: &str,
    depth: usize,
) {
    let p = pal(ui);
    let filtering = !filter.is_empty();
    let items: Vec<&RoutineInfo> = schema_routines(Some(list), Some(schema))
        .filter(|r| r.kind == kind && routine_matches(r, filter))
        .collect();
    if filtering && items.is_empty() {
        return;
    }
    let (label, gk) = match kind {
        RoutineKind::Procedure => (tr("Procedures"), "p"),
        RoutineKind::Function => (tr("Functions"), "f"),
    };
    let gkey = format!("g:{conn}:{db}:{schema}:{gk}");
    let open = state.expanded.contains(&gkey) || filtering;
    let n = if list.items.is_some() {
        items.len().to_string()
    } else if list.loading {
        tr("loading…").to_string()
    } else {
        String::new()
    };
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &gkey,
            depth,
            expandable: true,
            expanded: open,
            icon: Ico::Folder,
            label,
            badge: None,
            detail: state.settings.counts.then_some((n.as_str(), p.muted)),
            status: None,
            label_color: None,
        },
    );
    if row.resp.clicked() {
        state.selected_table = None;
        actions.push(ExplorerAction::BrowseRoutines(
            ObjectScope {
                conn,
                db: db.to_string(),
                schema: Some(schema.to_string()),
                kind: None,
            },
            kind,
        ));
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        let text = if kind == RoutineKind::Procedure {
            tr("New Procedure…")
        } else {
            tr("New Function…")
        };
        if ui.button(text).clicked() {
            actions.push(ExplorerAction::NewRoutine {
                conn,
                db: db.to_string(),
                schema: Some(schema.to_string()),
                kind,
            });
            ui.close();
        }
    });
    if row.toggled {
        toggle(state, &gkey, open);
    }
    if !open {
        return;
    }
    if let Some(e) = &list.error {
        error_line(ui, state.depth_offset + depth + 1, e);
    }
    for r in items {
        routine_row(
            ui,
            state,
            actions,
            RoutineRef::new(conn, db, r),
            r,
            depth + 1,
        );
    }
}

/// Tree key of a routine.
pub fn routine_key(r: &RoutineRef) -> String {
    format!(
        "r:{}:{}:{}:{}({}):{:?}",
        r.conn, r.db, r.schema, r.name, r.signature, r.kind
    )
}

fn routine_row(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    rref: RoutineRef,
    r: &RoutineInfo,
    depth: usize,
) {
    let p = pal(ui);
    let key = routine_key(&rref);
    let mut detail: String = r.arguments.chars().take(40).collect();
    if r.arguments.chars().count() > 40 {
        detail.push('…');
    }
    let detail = format!("({detail})");
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &key,
            depth,
            expandable: false,
            expanded: false,
            icon: if r.kind == RoutineKind::Procedure {
                Ico::Procedure
            } else {
                Ico::Function
            },
            label: &r.name,
            badge: None,
            detail: Some((&detail, p.muted)),
            status: None,
            label_color: (!r.valid).then_some(p.error),
        },
    );
    let mut tip = r.display();
    if !r.returns.is_empty() {
        tip.push_str(&format!("\n→ {}", r.returns));
    }
    if !r.language.is_empty() {
        tip.push_str(&format!("\n{}", r.language));
    }
    if !r.valid {
        tip.push_str(&format!("\n{}", tr("Invalid: it has compilation errors")));
    }
    let resp = row.resp.on_hover_text(tip);
    if resp.clicked() || resp.secondary_clicked() {
        state.selected_table = None;
    }
    if resp.double_clicked() {
        actions.push(ExplorerAction::EditRoutine(rref.clone()));
    }
    if resp.middle_clicked()
        || row_shortcut(ui, state, &key, egui::Modifiers::COMMAND, egui::Key::B)
    {
        actions.push(ExplorerAction::RoutineDdl(rref.clone()));
    }
    resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        if ui.button(tr("Execute…")).clicked() {
            actions.push(ExplorerAction::ExecuteRoutine(rref.clone()));
            ui.close();
        }
        let edit = if r.kind == RoutineKind::Procedure {
            tr("Edit Procedure…")
        } else {
            tr("Edit Function…")
        };
        if ui.button(edit).clicked() {
            actions.push(ExplorerAction::EditRoutine(rref.clone()));
            ui.close();
        }
        if ui.button(tr("Generate DDL")).clicked() {
            actions.push(ExplorerAction::RoutineDdl(rref.clone()));
            ui.close();
        }
        if ui.button(tr("Copy Name")).clicked() {
            ui.ctx().copy_text(r.name.clone());
            ui.close();
        }
        ui.separator();
        new_routine_buttons(ui, actions, rref.conn, &rref.db, Some(&rref.schema), true);
        ui.separator();
        if ui
            .button(RichText::new(tr("Drop…")).color(p.error))
            .clicked()
        {
            actions.push(ExplorerAction::DropRoutine(rref.clone()));
            ui.close();
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn table_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    tref: TableRef,
    t: &TableInfo,
    depth: usize,
    table_context: crate::ui::table_menu::TableContext,
) {
    let tkey = table_key(&tref);
    let open = state.expanded.contains(&tkey);
    let icon = if t.kind == ObjectKind::Table {
        Ico::Table
    } else {
        Ico::View
    };
    let has_structure =
        t.kind == ObjectKind::Table && Group::ALL.iter().any(|g| g.supported(table_context.driver));
    if state.follow.as_deref() == Some(tkey.as_str()) {
        state.selected_table = Some(tref.clone());
    }
    // Enter opens the data, it doesn't unfold the columns as in other rows.
    let none = egui::Modifiers::NONE;
    if row_shortcut(ui, state, &tkey, none, egui::Key::Enter)
        || row_shortcut(ui, state, &tkey, none, egui::Key::F4)
    {
        state.search = None;
        actions.push(ExplorerAction::OpenTable(tref.clone()));
    }
    let row = tree_row(
        ui,
        state,
        RowSpec {
            key: &tkey,
            depth,
            expandable: !t.columns.is_empty() || has_structure,
            expanded: open,
            icon,
            label: &t.name,
            badge: None,
            detail: None,
            status: None,
            label_color: None,
        },
    );
    if row.resp.clicked() || row.resp.secondary_clicked() {
        state.selected_table = Some(tref.clone());
        actions.push(ExplorerAction::InspectObject(tref.clone(), t.kind));
    }
    let opened = if state.settings.single_click {
        // The second click of a double click would load it again.
        row.resp.clicked() && !row.resp.double_clicked() && !row.toggled
    } else {
        row.resp.double_clicked()
    };
    if opened {
        actions.push(ExplorerAction::OpenTable(tref.clone()));
    } else if row.toggled {
        toggle(state, &tkey, open);
    }
    if t.kind == ObjectKind::Table
        && table_context.can_change()
        && row_shortcut(ui, state, &tkey, egui::Modifiers::NONE, egui::Key::F2)
    {
        actions.push(ExplorerAction::RenameTable(tref.clone()));
    }
    if crate::ui::table_menu::has_ddl(table_context.driver)
        && (row.resp.middle_clicked()
            || row_shortcut(ui, state, &tkey, egui::Modifiers::COMMAND, egui::Key::B))
    {
        state.selected_table = Some(tref.clone());
        actions.push(ExplorerAction::GenerateDdl(tref.clone()));
    }
    row.resp.context_menu(|ui| {
        crate::ui::theme::menu(ui);
        crate::ui::table_menu::show(
            ui,
            std::slice::from_ref(&tref),
            Some(t.kind),
            table_context,
            actions,
        );
    });
    if !open {
        return;
    }
    if table_context.driver.is_nosql() {
        column_rows(ui, state, actions, &tref, &tkey, &t.columns, depth + 1);
    } else {
        table_structure::columns(ui, state, actions, &tref, t, depth + 1);
    }
    if has_structure {
        for group in Group::ALL
            .into_iter()
            .filter(|g| g.supported(table_context.driver))
        {
            table_structure::show(
                ui,
                state,
                actions,
                &tref,
                group,
                depth + 1,
                table_context.connected,
            );
        }
    }
}

fn column_rows(
    ui: &mut Ui,
    state: &mut ExplorerState,
    actions: &mut Vec<ExplorerAction>,
    table: &TableRef,
    tkey: &str,
    columns: &[crate::db::ColumnInfo],
    depth: usize,
) {
    let p = pal(ui);
    for col in columns {
        let ckey = format!("{tkey}:{}", col.name);
        let mut detail = col.data_type.to_lowercase();
        if !col.nullable {
            detail.push_str(" not null");
        }
        let row = tree_row(
            ui,
            state,
            RowSpec {
                key: &ckey,
                depth,
                expandable: false,
                expanded: false,
                icon: if col.primary_key {
                    Ico::Key
                } else {
                    Ico::Column
                },
                label: &col.name,
                badge: None,
                detail: Some((&detail, p.muted)),
                status: None,
                label_color: None,
            },
        );
        if row.resp.clicked() {
            state.selected_table = Some(table.clone());
            actions.push(ExplorerAction::NavigateColumn {
                table: table.clone(),
                columns: vec![col.name.clone()],
                open: row.resp.double_clicked(),
            });
        }
        row.resp.context_menu(|ui| {
            crate::ui::theme::menu(ui);
            if ui.button(tr("Copy Name")).clicked() {
                ui.ctx().copy_text(col.name.clone());
                ui.close();
            }
        });
    }
}

pub fn columns_key(table: &TableRef) -> String {
    format!(
        "cols:{}:{}:{}:{}",
        table.conn, table.db, table.schema, table.table
    )
}

/// Tree key of a table's keys, indexes or foreign keys folder.
pub fn table_group_key(table: &TableRef, group: Group) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        group.prefix(),
        table.conn,
        table.db,
        table.schema,
        table.table
    )
}

/// Tree key of a table (to expand or select it from outside).
pub fn table_key(t: &TableRef) -> String {
    format!("t:{}:{}:{}:{}", t.conn, t.db, t.schema, t.table)
}

/// Tree key of a database.
pub fn db_key(conn: ConnId, db: &str) -> String {
    format!("d:{conn}:{db}")
}

fn conn_of_key(key: &str) -> Option<ConnId> {
    // A group's row ("g:<name>") belongs to no connection, even when the name is a number.
    if key.starts_with("g:") {
        return None;
    }
    let rest = key.split_once(':')?.1;
    rest.split(':').next()?.parse().ok()
}

fn connection_summary(c: &ConnState) -> String {
    let cfg = &c.cfg;
    match cfg.driver {
        crate::db::Driver::Sqlite => format!("SQLite: {}", cfg.file_path),
        crate::db::Driver::DuckDb if cfg.file_path.trim().is_empty() => "DuckDB: :memory:".into(),
        crate::db::Driver::DuckDb => format!("DuckDB: {}", cfg.file_path),
        d => format!(
            "{}: {}@{}:{}/{}",
            d.label(),
            cfg.user,
            cfg.host,
            cfg.port,
            cfg.database
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ConnectionConfig;
    use egui_kittest::kittest::Queryable;

    fn grouped_connections() -> Vec<ConnState> {
        [
            (1, "zeta-prod", Driver::Postgres),
            (2, "alpha-dev", Driver::MySql),
            (3, "Beta-stage", Driver::MsSql),
            (4, "orders@oracle", Driver::Oracle),
        ]
        .into_iter()
        .map(|(id, name, driver)| {
            let mut cfg = ConnectionConfig::new(id, driver);
            cfg.name = name.into();
            ConnState::new(cfg)
        })
        .collect()
    }

    fn explorer_harness(
        explorer: ExplorerState,
        size: Vec2,
        ppp: f32,
    ) -> egui_kittest::Harness<'static, ExplorerState> {
        let conns = grouped_connections();
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(size)
            .with_pixels_per_point(ppp)
            .build_ui_state(
                move |ui, state: &mut ExplorerState| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    show(ui, state, &conns);
                },
                explorer,
            );
        h.run_steps(3);
        h
    }

    /// Issue #80 through the real widgets: a new group from a connection's menu, Move to Group,
    /// dragging a connection onto a group and out of it, collapsing and deleting the group.
    #[test]
    fn connections_go_into_groups_from_the_menu_and_by_dragging() {
        let mut h = explorer_harness(ExplorerState::default(), vec2(400.0, 600.0), 1.0);
        h.get_by_label("zeta-prod").click_secondary();
        h.run_steps(2);
        h.get_by_label("Move to Group ⏵").click();
        h.run_steps(2);
        h.get_by_label("New Group…").click();
        h.run_steps(2);
        assert!(h.state().has_dialog());
        h.get_by_role(egui::accesskit::Role::TextInput)
            .type_text("Production");
        h.run_steps(1);
        h.get_by_label("Save").click();
        h.run_steps(3);
        assert_eq!(h.state().layout.group_of(1), Some("Production"));
        assert!(h.query_by_label("Production").is_some());

        // Into the group by dragging alpha-dev onto it.
        let from = h.get_by_label("alpha-dev").rect().center();
        let to = h.get_by_label("Production").rect().center();
        h.drag_at(from);
        h.run_steps(1);
        for t in [0.3, 0.6, 1.0] {
            h.hover_at(from + (to - from) * t);
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(3);
        assert_eq!(h.state().layout.group_of(2), Some("Production"));

        // And out of it, onto a connection without a group.
        let from = h.get_by_label("alpha-dev").rect().center();
        let to = h.get_by_label("Beta-stage").rect().center();
        h.drag_at(from);
        h.run_steps(1);
        for t in [0.3, 0.6, 1.0] {
            h.hover_at(from + (to - from) * t);
            h.run_steps(1);
        }
        h.drop_at(to);
        h.run_steps(3);
        assert_eq!(h.state().layout.group_of(2), None);

        // Collapsing hides its connections; deleting it keeps them.
        let chevron = h.get_by_label("Production").rect().left_center() + vec2(20.0, 0.0);
        h.drag_at(chevron);
        h.drop_at(chevron);
        h.run_steps(3);
        assert!(h.state().layout.is_collapsed("Production"));
        assert!(h.query_by_label("zeta-prod").is_none());
        h.get_by_label("Production").click_secondary();
        h.run_steps(2);
        h.get_by_label("Delete Group").click();
        h.run_steps(3);
        assert!(h.state().layout.groups.is_empty());
        assert_eq!(conn_of_key("g:1"), None);
        assert_eq!(conn_of_key("c:1"), Some(1));
        assert_eq!(h.state().layout.group_of(1), None);
        assert!(h.query_by_label("zeta-prod").is_some());
    }

    /// The README picture of groups and A–Z order: `cargo test render_connection_groups -- --ignored`
    /// writes target/dialog-snapshots/connection_groups.png.
    #[test]
    #[ignore]
    fn render_connection_groups() {
        let mut explorer = ExplorerState::default();
        for g in ["Production", "Development"] {
            explorer.layout.create(g);
        }
        explorer.layout.assign(1, Some("Production"));
        explorer.layout.assign(4, Some("Production"));
        explorer.layout.assign(2, Some("Development"));
        explorer.layout.sort_by_name = true;
        let mut h = explorer_harness(explorer, vec2(340.0, 300.0), 2.0);
        h.run_steps(4);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/dialog-snapshots");
        std::fs::create_dir_all(&dir).unwrap();
        h.render()
            .expect("render")
            .save(dir.join("connection_groups.png"))
            .unwrap();
    }

    #[test]
    fn single_dbo_schema_shows_object_folders_directly() {
        let mut connection = ConnState::new(ConnectionConfig::new(1, Driver::MsSql));
        connection.status = ConnStatus::Connected;
        connection.databases.push(DatabaseInfo {
            name: "shop".into(),
            current: true,
            schemas: Some(vec![SchemaInfo {
                name: "dbo".into(),
                tables: Vec::new(),
            }]),
        });
        let mut explorer = ExplorerState::default();
        for key in ["c:1", "d:1:shop"] {
            explorer.expanded.insert(key.into());
        }
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 600.0))
            .build_ui_state(
                move |ui, state: &mut ExplorerState| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    show(ui, state, std::slice::from_ref(&connection));
                },
                explorer,
            );
        h.run_steps(3);
        assert!(h.query_by_label("Tables").is_some());
        assert!(h.query_by_label("dbo").is_none());
    }

    /// #88: F5 reloads the selected database's schema, or the selected data source.
    #[test]
    fn f5_refreshes_the_selected_database_or_connection() {
        let mut connection = ConnState::new(ConnectionConfig::new(1, Driver::MariaDb));
        connection.status = ConnStatus::Connected;
        connection.databases.push(DatabaseInfo {
            name: "shop".into(),
            current: true,
            schemas: Some(Vec::new()),
        });
        let mut explorer = ExplorerState::default();
        explorer.expanded.insert("c:1".into());
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 600.0))
            .build_ui_state(
                move |ui, state: &mut (ExplorerState, Vec<String>)| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    for action in show(ui, &mut state.0, std::slice::from_ref(&connection)) {
                        match action {
                            ExplorerAction::LoadDatabase(1, db) => state.1.push(db),
                            ExplorerAction::Refresh(1) => state.1.push("*".into()),
                            _ => {}
                        }
                    }
                },
                (explorer, Vec::new()),
            );
        h.run_steps(3);
        h.get_by_label("shop").click();
        h.run_steps(2);
        h.key_press(egui::Key::F5);
        h.run_steps(2);
        assert_eq!(h.state().1, ["shop"]);
        h.state_mut().0.selected = Some("c:1".into());
        h.key_press(egui::Key::F5);
        h.run_steps(2);
        assert_eq!(h.state().1, ["shop", "*"]);
    }

    #[test]
    fn typing_searches_the_tree_and_keys_act_on_the_selected_row() {
        let mut connection = ConnState::new(ConnectionConfig::new(1, Driver::MariaDb));
        connection.status = ConnStatus::Connected;
        let table = |name: &str| TableInfo {
            name: name.into(),
            kind: ObjectKind::Table,
            columns: Vec::new(),
        };
        connection.databases.push(DatabaseInfo {
            name: "shop".into(),
            current: true,
            schemas: Some(vec![SchemaInfo {
                name: "shop".into(),
                tables: ["clients", "order_items", "orders", "payments"]
                    .map(table)
                    .into(),
            }]),
        });
        let mut explorer = ExplorerState::default();
        for key in ["c:1", "d:1:shop", "g:1:shop:shop:t"] {
            explorer.expanded.insert(key.into());
        }
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 600.0))
            .build_ui_state(
                move |ui, state: &mut (ExplorerState, Vec<String>)| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    for action in show(ui, &mut state.0, std::slice::from_ref(&connection)) {
                        state.1.push(match action {
                            ExplorerAction::OpenTable(t) => format!("open {}", t.table),
                            ExplorerAction::GenerateDdl(t) => format!("ddl {}", t.table),
                            ExplorerAction::RenameTable(t) => format!("rename {}", t.table),
                            _ => continue,
                        });
                    }
                    // Nothing typed over the tree may reach the grid.
                    if state.0.focused {
                        assert!(ui.input(|i| {
                            !i.events.iter().any(|e| matches!(e, egui::Event::Text(_)))
                        }));
                    }
                },
                (explorer, Vec::new()),
            );
        let selected = |h: &egui_kittest::Harness<'_, (ExplorerState, Vec<String>)>| {
            h.state().0.selected_table.as_ref().map(|t| t.table.clone())
        };
        let press = |h: &mut egui_kittest::Harness<'_, _>, key| {
            h.key_press(key);
            h.run_steps(3);
        };
        h.run_steps(3);
        h.get_by_label("clients").click();
        h.run_steps(3);
        for text in ["o", "R", "d"] {
            h.event(egui::Event::Text(text.into()));
            h.run_steps(3);
        }
        assert_eq!(h.state().0.search.as_deref(), Some("oRd"));
        assert_eq!(selected(&h).as_deref(), Some("order_items"));
        press(&mut h, egui::Key::ArrowDown);
        assert_eq!(selected(&h).as_deref(), Some("orders"));
        press(&mut h, egui::Key::ArrowDown);
        assert_eq!(selected(&h).as_deref(), Some("order_items"), "goes round");
        press(&mut h, egui::Key::ArrowUp);
        assert_eq!(selected(&h).as_deref(), Some("orders"));
        // All the rows stay listed.
        assert!(h.query_by_label("payments").is_some());
        h.event(egui::Event::Text("x".into()));
        h.run_steps(3);
        assert!(h.state().0.search_missed);
        assert_eq!(selected(&h).as_deref(), Some("orders"));
        press(&mut h, egui::Key::Backspace);
        assert!(!h.state().0.search_missed);
        press(&mut h, egui::Key::Escape);
        assert!(h.state().0.search.is_none());
        press(&mut h, egui::Key::ArrowDown);
        assert_eq!(selected(&h).as_deref(), Some("payments"));
        press(&mut h, egui::Key::Enter);
        press(&mut h, egui::Key::F4);
        press(&mut h, egui::Key::F2);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::B);
        h.run_steps(3);
        assert_eq!(
            h.state().1,
            [
                "open payments",
                "open payments",
                "rename payments",
                "ddl payments"
            ]
        );
        // One click opens a table when Settings says so.
        h.state_mut().1.clear();
        h.get_by_label("orders").click();
        h.run_steps(3);
        assert!(h.state().1.is_empty());
        h.state_mut().0.settings.single_click = true;
        h.get_by_label("clients").click();
        h.run_steps(3);
        assert_eq!(h.state().1, ["open clients"]);
        // Ctrl+F belongs to the tree while it has the keyboard, and to others after that.
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        h.run_steps(3);
        assert_eq!(h.state().0.search.as_deref(), Some(""));
        h.state_mut().0.focused = false;
        h.run_steps(2);
        assert!(h.state().0.search.is_none());
        h.event(egui::Event::Text("o".into()));
        h.run_steps(2);
        assert!(h.state().0.search.is_none());
    }

    #[test]
    fn database_folders_start_collapsed_and_backup_targets_the_context_database() {
        let mut connection = ConnState::new(ConnectionConfig::new(1, Driver::MariaDb));
        connection.status = ConnStatus::Connected;
        connection.databases.push(DatabaseInfo {
            name: "shop".into(),
            current: true,
            schemas: Some(vec![SchemaInfo {
                name: "shop".into(),
                tables: vec![TableInfo {
                    name: "orders".into(),
                    kind: ObjectKind::Table,
                    columns: Vec::new(),
                }],
            }]),
        });
        let mut explorer = ExplorerState::default();
        explorer.expanded.insert("c:1".into());
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 600.0))
            .build_ui_state(
                move |ui, state: &mut (ExplorerState, Option<String>)| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    for action in show(ui, &mut state.0, std::slice::from_ref(&connection)) {
                        if let ExplorerAction::Backup(1, db) = action {
                            state.1 = Some(db);
                        }
                    }
                },
                (explorer, None),
            );
        h.run_steps(3);
        assert!(h.query_by_label("Backups").is_none());
        h.state_mut().0.expanded.insert("d:1:shop".into());
        h.run_steps(2);
        assert!(h.query_by_label("Tables").is_some());
        assert!(h.query_by_label("Views").is_some());
        assert!(h.query_by_label("Backups").is_some());
        assert!(h.query_by_label("orders").is_none());
        h.get_by_label("shop").click_secondary();
        h.run_steps(2);
        h.get_by_label("Back up database…").click();
        h.run_steps(2);
        assert_eq!(h.state().1.as_deref(), Some("shop"));
    }

    #[test]
    fn restore_targets_the_context_database_and_is_disabled_on_read_only_sources() {
        type Requested = Vec<(Option<String>, Option<String>)>;
        for read_only in [false, true] {
            let mut cfg = ConnectionConfig::new(1, Driver::Postgres);
            cfg.read_only = read_only;
            let mut connection = ConnState::new(cfg);
            connection.status = ConnStatus::Connected;
            connection.databases.push(DatabaseInfo {
                name: "shop".into(),
                current: true,
                schemas: None,
            });
            let mut explorer = ExplorerState::default();
            explorer.expanded.insert("c:1".into());
            let mut first = true;
            let mut h = egui_kittest::Harness::builder()
                .with_size(vec2(400.0, 600.0))
                .build_ui_state(
                    move |ui, state: &mut (ExplorerState, Requested)| {
                        if std::mem::take(&mut first) {
                            theme::install_fonts(ui.ctx());
                            theme::apply(ui.ctx(), true);
                            return;
                        }
                        for action in show(ui, &mut state.0, std::slice::from_ref(&connection)) {
                            if let ExplorerAction::Restore {
                                conn: 1,
                                db,
                                source,
                            } = action
                            {
                                state.1.push((db, source));
                            }
                        }
                    },
                    (explorer, Vec::new()),
                );
            h.run_steps(3);
            h.get_by_label("shop").click_secondary();
            h.run_steps(2);
            h.get_by_label("Restore database…").click();
            h.run_steps(2);
            let expected = if read_only {
                Vec::new()
            } else {
                vec![(Some("shop".to_string()), None)]
            };
            assert_eq!(h.state().1, expected);
        }
    }

    /// A data source's saved consoles are listed under "Consoles" (#92): double-click opens one,
    /// and its menu renames or deletes it.
    #[test]
    fn saved_consoles_are_listed_under_their_data_source() {
        let connection = ConnState::new(ConnectionConfig::new(1, Driver::Postgres));
        let path = std::path::PathBuf::from("/consoles/1/report.sql");
        let mut explorer = ExplorerState::default();
        explorer.saved_consoles.insert(
            1,
            vec![crate::saved_consoles::SavedConsole {
                conn: 1,
                name: "report".into(),
                path: path.clone(),
                modified: None,
            }],
        );
        explorer.expanded.insert("c:1".into());
        explorer.expanded.insert("consoles:1".into());
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 400.0))
            .build_ui_state(
                move |ui, state: &mut (ExplorerState, Vec<String>)| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    for action in show(ui, &mut state.0, std::slice::from_ref(&connection)) {
                        state.1.push(match action {
                            ExplorerAction::OpenSavedConsole(c, p) => format!("open {c} {p:?}"),
                            ExplorerAction::RenameSavedConsole(p) => format!("rename {p:?}"),
                            ExplorerAction::DeleteSavedConsole(p) => format!("delete {p:?}"),
                            _ => continue,
                        });
                    }
                },
                (explorer, Vec::new()),
            );
        h.run_steps(3);
        assert!(h.query_by_label("Consoles").is_some());
        let pos = h.get_by_label("report").rect().center();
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
        h.get_by_label("report").click_secondary();
        h.run_steps(2);
        h.get_by_label("Rename…").click();
        h.run_steps(2);
        h.get_by_label("report").click_secondary();
        h.run_steps(2);
        h.get_by_label("Delete…").click();
        h.run_steps(2);
        assert_eq!(
            h.state().1,
            [
                format!("open 1 {path:?}"),
                format!("rename {path:?}"),
                format!("delete {path:?}")
            ]
        );
    }

    #[test]
    fn routine_folders_list_routines_and_offer_their_actions() {
        let mut connection = ConnState::new(ConnectionConfig::new(1, Driver::Postgres));
        connection.status = ConnStatus::Connected;
        connection.databases.push(DatabaseInfo {
            name: "shop".into(),
            current: true,
            schemas: Some(vec![SchemaInfo {
                name: "public".into(),
                tables: vec![TableInfo {
                    name: "orders".into(),
                    kind: ObjectKind::Table,
                    columns: Vec::new(),
                }],
            }]),
        });
        let routine = |name: &str, kind| RoutineInfo {
            schema: "public".into(),
            name: name.into(),
            kind,
            signature: "a integer".into(),
            arguments: "a integer".into(),
            valid: true,
            ..Default::default()
        };
        connection.routines.insert(
            "shop".into(),
            RoutineList {
                items: Some(vec![
                    routine("add_tax", RoutineKind::Function),
                    routine("archive_orders", RoutineKind::Procedure),
                ]),
                ..Default::default()
            },
        );
        let mut explorer = ExplorerState::default();
        for key in ["c:1", "d:1:shop", "s:1:shop:public"] {
            explorer.expanded.insert(key.into());
        }
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(400.0, 600.0))
            .build_ui_state(
                move |ui, state: &mut (ExplorerState, Vec<String>)| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    for action in show(ui, &mut state.0, std::slice::from_ref(&connection)) {
                        let text = match action {
                            ExplorerAction::ExecuteRoutine(r) => {
                                format!("execute {}({})", r.name, r.signature)
                            }
                            ExplorerAction::EditRoutine(r) => format!("edit {}", r.name),
                            ExplorerAction::RoutineDdl(r) => format!("ddl {}", r.name),
                            ExplorerAction::GenerateDdl(t) => format!("ddl {}", t.table),
                            ExplorerAction::DropRoutine(r) => {
                                format!("drop {:?} {}", r.kind, r.name)
                            }
                            ExplorerAction::NewRoutine { schema, kind, .. } => {
                                format!("new {kind:?} in {schema:?}")
                            }
                            ExplorerAction::BrowseRoutines(scope, kind) => {
                                format!("browse {kind:?} in {:?}", scope.schema)
                            }
                            _ => continue,
                        };
                        state.1.push(text);
                    }
                },
                (explorer, Vec::new()),
            );
        h.run_steps(3);
        assert!(
            h.query_by_label("Procedures").is_some() && h.query_by_label("Functions").is_some()
        );
        h.get_by_label("Procedures").click();
        h.run_steps(2);
        h.get_by_label("Functions").click();
        h.run_steps(2);
        assert_eq!(
            h.state().1,
            [
                "browse Procedure in Some(\"public\")",
                "browse Function in Some(\"public\")"
            ]
        );
        h.state_mut().1.clear();
        assert!(
            h.query_by_label("add_tax").is_none(),
            "folders start collapsed"
        );
        h.get_by_label("Functions").click_secondary();
        h.run_steps(2);
        h.get_by_label("New Function…").click();
        h.run_steps(2);
        h.state_mut().0.expanded.insert("g:1:shop:public:f".into());
        h.run_steps(2);
        assert!(
            h.query_by_label("archive_orders").is_none(),
            "procedures live in their own folder"
        );
        h.get_by_label("add_tax").click_secondary();
        h.run_steps(2);
        h.get_by_label("Execute…").click();
        h.run_steps(2);
        h.get_by_label("add_tax").click_secondary();
        h.run_steps(2);
        h.get_by_label("Edit Function…").click();
        h.run_steps(2);
        assert_eq!(
            h.state().1,
            [
                "new Function in Some(\"public\")",
                "execute add_tax(a integer)",
                "edit add_tax"
            ]
        );

        // A middle click opens the DDL without the menu.
        h.state_mut().1.clear();
        h.state_mut().0.expanded.insert("g:1:shop:public:t".into());
        h.run_steps(2);
        for name in ["add_tax", "orders"] {
            h.get_by_label(name)
                .click_button(egui::PointerButton::Middle);
            h.run_steps(2);
        }
        assert_eq!(h.state().1, ["ddl add_tax", "ddl orders"]);

        // Filtering by name finds routines too.
        h.state_mut().0.expanded.clear();
        h.state_mut().0.filter = "archive".into();
        h.run_steps(3);
        assert!(h.query_by_label("archive_orders").is_some());
    }
}
