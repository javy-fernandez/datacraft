//! "Search everywhere" (Shift twice): one window for objects, consoles, tabs and actions.

use super::*;
use crate::native_menu::MenuCommand;
use crate::ui::name_match::Query;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Vec2};
use std::ops::Range;

const WIDTH: f32 = 680.0;
const ROW: f32 = 28.0;
const ROWS: f32 = 13.0;
/// Results shown at most.
const LIMIT: usize = 200;
/// Longest press of Shift, and longest pause between the two, in seconds.
const TAP: f64 = 0.35;

/// Tells Shift pressed twice, alone, from Shift used with something else.
#[derive(Default)]
pub(super) struct ShiftTaps {
    down: Option<f64>,
    /// When the first press ended.
    first: Option<f64>,
}

impl ShiftTaps {
    fn twice(&mut self, events: &[egui::Event], now: f64) -> bool {
        let mut twice = false;
        for event in events {
            match event {
                egui::Event::ModifiersChanged(m) => {
                    if m.ctrl || m.alt || m.command || m.mac_cmd {
                        *self = Self::default();
                    } else if m.shift {
                        self.down.get_or_insert(now);
                    } else if let Some(down) = self.down.take() {
                        let quick = now - down < TAP;
                        let second = self.first.is_some_and(|end| down - end < TAP);
                        twice |= quick && second;
                        self.first = (quick && !second).then_some(now);
                    }
                }
                egui::Event::Key {
                    key: Key::ShiftLeft | Key::ShiftRight,
                    ..
                }
                | egui::Event::PointerMoved(_)
                | egui::Event::MouseMoved(_)
                | egui::Event::PointerGone => {}
                // The release of a letter typed just before is not a use of Shift.
                egui::Event::Key { pressed: false, .. } => {}
                _ => *self = Self::default(),
            }
        }
        twice
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Category {
    #[default]
    All,
    Tables,
    Columns,
    Routines,
    Consoles,
    Actions,
}

impl Category {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Tables,
        Self::Columns,
        Self::Routines,
        Self::Consoles,
        Self::Actions,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::All => tr("All"),
            Self::Tables => tr("Tables"),
            Self::Columns => tr("Columns"),
            Self::Routines => tr("Routines"),
            Self::Consoles => tr("Consoles"),
            Self::Actions => tr("Actions"),
        }
    }

    fn has(self, other: Self) -> bool {
        self == Self::All || self == other
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Object(navigation::Definition),
    Tab(u64),
    SavedConsole(ConnId, std::path::PathBuf),
    File(std::path::PathBuf),
    Dashboard(u64),
    Connection(ConnId),
    Database(ConnId, String),
    Command(MenuCommand),
    Setting(settings::Page, &'static str),
}

struct Hit {
    item: Item,
    icon: Ico,
    name: String,
    marks: Vec<Range<usize>>,
    /// Where it is.
    place: String,
    /// Its type or shortcut, on the right.
    detail: String,
}

#[derive(Default)]
pub(super) struct Search {
    query: String,
    category: Category,
    hits: Vec<Hit>,
    more: bool,
    selected: usize,
    reveal: bool,
    /// What the hits were looked up with: query, category and the size of the loaded schemas.
    looked_up: Option<(String, Category, usize)>,
    /// Takes the focus back when nothing is chosen.
    focus_before: Option<egui::Id>,
}

/// Collects what matches, the best first.
struct Finder {
    query: Query,
    /// The connection in use: its objects come before those of others.
    conn: Option<ConnId>,
    found: Vec<(Order, Hit)>,
    /// The last one that still has a place in the list, once it is full.
    last: Option<Order>,
    more: bool,
}

/// Match, kind of item, whether it is of another connection, length of the name.
type Order = (u8, u8, bool, usize);

impl Finder {
    fn new(text: &str, conn: Option<ConnId>) -> Self {
        Self {
            query: Query::new(text),
            conn,
            found: Vec::new(),
            last: None,
            more: false,
        }
    }

    /// Sorts and drops what doesn't fit in the list.
    fn trim(&mut self) {
        self.found.sort_by(|(a, x), (b, y)| {
            a.cmp(b)
                .then_with(|| x.name.cmp(&y.name))
                .then_with(|| x.place.cmp(&y.place))
        });
        if self.found.len() > LIMIT {
            self.more = true;
            self.found.truncate(LIMIT);
            self.last = self.found.last().map(|(order, _)| *order);
        }
    }

    /// `kind` orders equal matches; `hit` gives the item, its icon, place and detail.
    fn add(
        &mut self,
        kind: u8,
        conn: Option<ConnId>,
        name: &str,
        parents: &[&str],
        hit: impl FnOnce() -> (Item, Ico, String, String),
    ) {
        let (rank, marks) = if self.query.is_empty() {
            (0, Vec::new())
        } else {
            match self.query.find(name, parents) {
                Some(found) => (found.rank, found.marks),
                None => return,
            }
        };
        let other = conn.is_some() && conn != self.conn;
        let order = (rank, kind, other, name.len());
        // A big schema has far more matches than the list shows.
        if self.last.is_some_and(|last| order > last) {
            return;
        }
        if self.found.len() == 10 * LIMIT {
            self.trim();
        }
        let (item, icon, place, detail) = hit();
        self.found.push((
            order,
            Hit {
                item,
                icon,
                name: name.to_string(),
                marks,
                place,
                detail,
            },
        ));
    }
}

/// The app's actions: command, name and shortcut.
fn actions() -> Vec<(MenuCommand, &'static str, &'static str)> {
    use MenuCommand as M;
    let mut actions = vec![
        (M::NewConnection, tr("New data source…"), ""),
        (M::NewConsole, tr("New console"), "⇧⌘N"),
        (M::NewDashboard, tr("New Dashboard…"), ""),
        (M::OpenFolder, tr("Open Folder…"), ""),
        (M::NewWorkspace, tr("New Workspace…"), ""),
        (M::ManageWorkspaces, tr("Manage Workspaces…"), ""),
        (M::Commit, tr("Commit…"), ""),
        (M::OpenSql, tr("Open SQL script…"), ""),
        (
            M::ImportDataGripConsoles,
            tr("Import DataGrip consoles…"),
            "",
        ),
        (
            M::CloseTab,
            tr("Close tab"),
            if cfg!(target_os = "macos") {
                "⌘W"
            } else {
                "⌘F4"
            },
        ),
        (M::ReopenTab, tr("Reopen closed tab"), "⇧⌘T"),
        (M::Settings, tr("Settings…"), "⌥⌘S"),
        (M::Shortcuts, tr("Keyboard shortcuts…"), ""),
        (M::ToggleExplorer, tr("Database Explorer"), ""),
        (M::ToggleResults, tr("Results panel"), ""),
        (M::ThemeLight, "Islands Light", ""),
        (M::ThemeDark, "Islands Dark", ""),
        (M::ZoomIn, tr("Zoom In"), "⌘+"),
        (M::ZoomOut, tr("Zoom Out"), "⌘-"),
        (M::ZoomReset, tr("Reset (100%)"), "⌘0"),
        (M::CheckUpdates, tr("Check for Updates…"), ""),
        (M::About, tr("About DataCraft"), ""),
        (M::Quit, tr("Quit"), "⌘Q"),
    ];
    for &(command, label, keys) in console::navigation::ACTIONS {
        actions.push((M::Navigate(command), tr(label), keys));
    }
    actions
}

impl DataCraftApp {
    /// Opens the window on Shift pressed twice. Reads every frame, to know what came between.
    pub(super) fn search_shortcut(&mut self, ctx: &egui::Context) -> bool {
        let taps = &mut self.shift_taps;
        let twice = ctx.input(|i| taps.twice(&i.events, i.time));
        if twice && !self.modal_open() {
            self.open_search(ctx);
        }
        twice
    }

    pub(super) fn open_search(&mut self, ctx: &egui::Context) {
        self.files.panel.look_for_files(ctx, &self.folders());
        self.search = Some(Search {
            focus_before: ctx.memory(|m| m.focused()),
            ..Default::default()
        });
    }

    /// Changes when a schema is loaded or forgotten.
    fn loaded_objects(&self) -> usize {
        (self.conns.iter())
            .map(|c| {
                let schemas = (c.databases.iter()).filter_map(|d| d.schemas.as_ref());
                let tables = schemas.flatten().map(|s| 1 + s.tables.len());
                let routines = c.routines.values().filter_map(|r| r.items.as_ref());
                1 + c.databases.len()
                    + tables.sum::<usize>()
                    + routines.map(Vec::len).sum::<usize>()
            })
            .sum()
    }

    /// Whether a connected server has databases that were not read yet.
    fn unread_databases(&self) -> bool {
        (self.conns.iter()).any(|c| c.databases.iter().any(|d| d.schemas.is_none()))
    }

    fn look_up(&self, text: &str, category: Category) -> (Vec<Hit>, bool) {
        let shown = self.consoles.get(self.active);
        let mut f = Finder::new(text, shown.and_then(|c| c.conn));
        let recent = category == Category::All && f.query.is_empty();
        self.find_tabs(&mut f, category, recent);
        if !recent {
            self.find_objects(&mut f, category);
            self.find_consoles(&mut f, category);
            if category.has(Category::Actions) {
                self.find_actions(&mut f);
            }
            f.trim();
        }
        let more = f.more;
        (f.found.into_iter().map(|(_, hit)| hit).collect(), more)
    }

    /// Open tabs; those of tables are found as tables, unless the `recent` ones are listed.
    fn find_tabs(&self, f: &mut Finder, category: Category, recent: bool) {
        if !category.has(Category::Consoles) {
            return;
        }
        let mut tabs: Vec<&Console> = self.consoles.iter().collect();
        if recent {
            let order = self.recent_tabs();
            tabs.sort_by_key(|c| {
                order
                    .iter()
                    .position(|id| *id == c.id)
                    .unwrap_or(usize::MAX)
            });
            // The one on screen is where the user already is.
            let current = self.console_shown().then_some(self.active);
            let current = current.and_then(|i| self.consoles.get(i)).map(|c| c.id);
            tabs.retain(|c| Some(c.id) != current);
        } else {
            tabs.retain(|c| c.table.is_none());
        }
        for c in tabs {
            let source = c.conn.and_then(|id| self.conn(id));
            let source = source.map_or("", |s| s.cfg.name.as_str());
            f.add(1, c.conn, &c.title, &[source], || {
                let place = [source, c.db.as_deref().unwrap_or_default()];
                let place = place.into_iter().filter(|p| !p.is_empty());
                let place = place.collect::<Vec<_>>().join(" / ");
                (Item::Tab(c.id), c.icon(), place, String::new())
            });
        }
    }

    fn find_objects(&self, f: &mut Finder, category: Category) {
        let tables = category.has(Category::Tables);
        let columns = category.has(Category::Columns);
        for c in &self.conns {
            let id = c.cfg.id;
            let source = c.cfg.name.as_str();
            if category == Category::All {
                f.add(4, Some(id), source, &[], || {
                    let icon = Ico::Driver(c.cfg.driver);
                    (
                        Item::Connection(id),
                        icon,
                        String::new(),
                        tr("Data source").into(),
                    )
                });
            }
            for db in &c.databases {
                if category == Category::All {
                    f.add(4, Some(id), &db.name, &[source], || {
                        let item = Item::Database(id, db.name.clone());
                        (item, Ico::Database, source.into(), tr("Database").into())
                    });
                }
                for schema in db.schemas.iter().flatten() {
                    if !tables && !columns {
                        break;
                    }
                    let place = if schema.name == db.name || schema.name.is_empty() {
                        format!("{source} / {}", db.name)
                    } else {
                        format!("{source} / {} / {}", db.name, schema.name)
                    };
                    for table in &schema.tables {
                        let target = || TableRef {
                            conn: id,
                            db: db.name.clone(),
                            schema: schema.name.clone(),
                            table: table.name.clone(),
                        };
                        let parents = [source, &db.name, &schema.name, &table.name];
                        if tables {
                            f.add(0, Some(id), &table.name, &parents[..3], || {
                                let icon = match table.kind {
                                    crate::db::ObjectKind::Table => Ico::Table,
                                    crate::db::ObjectKind::View => Ico::View,
                                };
                                let item = navigation::Definition::Table(target(), None);
                                (Item::Object(item), icon, place.clone(), String::new())
                            });
                        }
                        // With the others, columns only answer to what was typed.
                        if !columns {
                            continue;
                        }
                        for column in &table.columns {
                            f.add(6, Some(id), &column.name, &parents, || {
                                let name = Some(column.name.clone());
                                let item = navigation::Definition::Table(target(), name);
                                let icon = if column.primary_key {
                                    Ico::Key
                                } else {
                                    Ico::Column
                                };
                                let place = format!("{} · {place}", table.name);
                                (Item::Object(item), icon, place, column.data_type.clone())
                            });
                        }
                    }
                }
            }
            if !category.has(Category::Routines) {
                continue;
            }
            for (db, list) in &c.routines {
                for r in list.items.iter().flatten() {
                    let parents = [source, db, &r.schema];
                    f.add(2, Some(id), &r.name, &parents, || {
                        let icon = match r.kind {
                            crate::db::routines::RoutineKind::Function => Ico::Function,
                            crate::db::routines::RoutineKind::Procedure => Ico::Procedure,
                        };
                        let place = if r.schema == *db || r.schema.is_empty() {
                            format!("{source} / {db}")
                        } else {
                            format!("{source} / {db} / {}", r.schema)
                        };
                        let reference = crate::db::routines::RoutineRef::new(id, db, r);
                        let item = Item::Object(navigation::Definition::Routine(reference));
                        (item, icon, place, format!("({})", r.arguments))
                    });
                }
            }
        }
    }

    /// Saved consoles that aren't open, and dashboards.
    fn find_consoles(&self, f: &mut Finder, category: Category) {
        if !category.has(Category::Consoles) {
            return;
        }
        for (conn, saved) in &self.explorer.saved_consoles {
            let Some(source) = self.conn(*conn).map(|c| c.cfg.name.as_str()) else {
                continue;
            };
            for console in saved {
                if self.console_of_file(&console.path).is_some() {
                    continue;
                }
                f.add(1, Some(*conn), &console.name, &[source], || {
                    let item = Item::SavedConsole(*conn, console.path.clone());
                    (item, Ico::Console, source.into(), String::new())
                });
            }
        }
        let folders = self.folders();
        for path in &self.files.panel.index {
            if self.console_of_file(path).is_some() {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            f.add(1, None, &name, &[], || {
                // From the project's folder on.
                let from = folders.iter().find(|d| path.starts_with(d));
                let from = from.and_then(|d| d.parent());
                let place = from.and_then(|d| path.strip_prefix(d).ok()).unwrap_or(path);
                let place = place.parent().unwrap_or(place).display().to_string();
                (Item::File(path.clone()), Ico::Console, place, String::new())
            });
        }
        for (id, name) in self.dashboards.list() {
            f.add(3, None, &name, &[], || {
                let item = Item::Dashboard(id);
                (item, Ico::Dashboard, String::new(), String::new())
            });
        }
    }

    fn find_actions(&self, f: &mut Finder) {
        let shown = self.consoles.get(self.active);
        let editor = shown.filter(|c| self.console_shown() && c.table.is_none());
        for (command, name, keys) in actions() {
            // Those of the editor need one.
            if matches!(command, MenuCommand::Navigate(_)) && editor.is_none() {
                continue;
            }
            f.add(5, None, name, &[], || {
                let keys = crate::shortcuts::format(keys);
                (Item::Command(command), Ico::Play, String::new(), keys)
            });
        }
        for (page, name) in settings::all_options() {
            f.add(7, None, name, &[], || {
                let place = format!("{} / {}", tr("Settings"), page.title());
                (Item::Setting(page, name), Ico::Gear, place, String::new())
            });
        }
    }

    /// Opens what was chosen, or shows it in the explorer (`reveal`).
    fn open_hit(&mut self, ctx: &egui::Context, item: Item, reveal: bool) {
        use navigation::Definition;
        match item {
            Item::Object(object) if reveal => self.open_definition(ctx, object, false),
            Item::Object(Definition::Table(table, column)) => {
                self.open_table(&table);
                let tab = self.consoles.get_mut(self.active);
                if let Some(t) = tab.and_then(|c| c.table.as_mut()) {
                    t.pending_column = column.map(|c| vec![c]);
                }
            }
            Item::Object(object) => self.open_definition(ctx, object, true),
            Item::Tab(id) => self.show_tab(ctx, id),
            Item::File(path) => self.open_file(&path),
            Item::SavedConsole(conn, path) => self.open_saved_console(conn, path),
            Item::Dashboard(id) => self.open_dashboard(id),
            Item::Connection(id) => {
                self.reveal_in_explorer(format!("c:{id}"));
                let idle = |c: &ConnState| {
                    !matches!(c.status, ConnStatus::Connected | ConnStatus::Connecting)
                };
                if !reveal && self.conn(id).is_some_and(idle) {
                    self.connect(id);
                }
            }
            Item::Database(conn, db) => {
                self.explorer.expanded.insert(format!("c:{conn}"));
                let key = explorer::db_key(conn, &db);
                self.explorer.expanded.insert(key.clone());
                self.reveal_in_explorer(key);
                self.ensure_db_loaded(conn, Some(&db));
            }
            Item::Command(command) => self.menu_command(ctx, command),
            Item::Setting(page, name) => self.open_setting(page, name),
        }
    }

    fn reveal_in_explorer(&mut self, key: String) {
        self.show_explorer = true;
        self.explorer.filter.clear();
        self.explorer.selected_table = None;
        self.explorer.selected = Some(key.clone());
        self.explorer.reveal = Some(key);
    }

    pub(super) fn search_ui(&mut self, ctx: &egui::Context) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        self.files.panel.poll_index();
        let loaded = self.loaded_objects() + self.files.panel.index.len();
        let input = (search.query.clone(), search.category, loaded);
        if search.looked_up.as_ref() != Some(&input) {
            (search.hits, search.more) = self.look_up(&search.query, search.category);
            // More of the same results keep the choice.
            let same = search.looked_up.as_ref();
            if !same.is_some_and(|(q, c, _)| *q == input.0 && *c == input.1) {
                search.selected = 0;
                search.reveal = true;
            }
            search.selected = search.selected.min(search.hits.len().saturating_sub(1));
            search.looked_up = Some(input);
        }
        let mut chosen = search.keys(ctx);
        let unread = self.unread_databases();
        let id = egui::Id::new("search_everywhere");
        let top = (ctx.content_rect().height() * 0.12).min(110.0);
        let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(Margin::same(10));
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::TRANSPARENT)
            .show(ctx, |ui| search.show(ui, unread));
        chosen = chosen.or(modal.inner);
        if let Some((index, reveal)) = chosen {
            if index < search.hits.len() {
                let item = search.hits.swap_remove(index).item;
                self.open_hit(ctx, item, reveal);
                return;
            }
        } else if modal.should_close() {
            if let Some(id) = search.focus_before {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            return;
        }
        self.search = Some(search);
    }
}

impl Search {
    /// Keys of the list; the hit chosen with Enter, and whether to show it in the explorer.
    fn keys(&mut self, ctx: &egui::Context) -> Option<(usize, bool)> {
        let last = self.hits.len().saturating_sub(1);
        let page = ROWS as usize - 1;
        ctx.input_mut(|i| {
            let mut key = |m, key| i.consume_key(m, key);
            let at = self.selected;
            let to = if key(Modifiers::NONE, Key::ArrowDown) {
                if at == last { 0 } else { at + 1 }
            } else if key(Modifiers::NONE, Key::ArrowUp) {
                if at == 0 { last } else { at - 1 }
            } else if key(Modifiers::NONE, Key::PageDown) {
                (at + page).min(last)
            } else if key(Modifiers::NONE, Key::PageUp) {
                at.saturating_sub(page)
            } else {
                at
            };
            if to != at {
                self.selected = to;
                self.reveal = true;
            }
            let back = key(Modifiers::SHIFT, Key::Tab);
            if back || key(Modifiers::NONE, Key::Tab) {
                let all = Category::ALL;
                let at = all.iter().position(|c| *c == self.category).unwrap_or(0);
                let step = if back { all.len() - 1 } else { 1 };
                self.category = all[(at + step) % all.len()];
            }
            if key(Modifiers::COMMAND, Key::Enter) {
                Some((self.selected, true))
            } else {
                key(Modifiers::NONE, Key::Enter).then_some((self.selected, false))
            }
        })
    }

    fn show(&mut self, ui: &mut Ui, unread: bool) -> Option<(usize, bool)> {
        let p = theme::pal(ui);
        let mut chosen = None;
        ui.set_width(WIDTH.min(ui.ctx().content_rect().width() - 40.0));
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for category in Category::ALL {
                let selected = self.category == category;
                if theme::tab(ui, selected, None, category.title(), false)
                    .0
                    .clicked()
                {
                    self.category = category;
                }
            }
        });
        let field = egui::TextEdit::singleline(&mut self.query)
            .hint_text(tr("Search tables, columns, routines, consoles and actions"))
            .margin(vec2(8.0, 6.0))
            // Tab goes to the next category.
            .lock_focus(true)
            .desired_width(f32::INFINITY);
        let field = ui.add(field);
        if !field.has_focus() {
            field.request_focus();
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = ROW * ROWS;
        if self.hits.is_empty() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let text = if self.query.trim().is_empty() {
                tr("Type to search")
            } else {
                tr("Nothing found")
            };
            let font = egui::FontId::proportional(theme::ui_px(13.0));
            let center = egui::Align2::CENTER_CENTER;
            ui.painter()
                .text(rect.center(), center, text, font, p.text_muted);
        } else {
            let mut list = egui::ScrollArea::vertical()
                .id_salt(("search_hits", self.category.title()))
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false]);
            if std::mem::take(&mut self.reveal) {
                // The row in the middle, unless it is at an end.
                let offset = self.selected as f32 * ROW - (height - ROW) / 2.0;
                list = list.vertical_scroll_offset(offset.max(0.0));
            }
            list.show_rows(ui, ROW, self.hits.len(), |ui, rows| {
                for index in rows {
                    let row = self.hits[index].show(ui, index == self.selected);
                    if row.clicked() {
                        chosen = Some((index, ui.input(|i| i.modifiers.command)));
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let small = |text: &str| {
                RichText::new(text)
                    .size(theme::ui_px(12.0))
                    .color(p.text_muted)
            };
            let keys = crate::shortcuts::format("⌘↩");
            ui.label(small(&format!(
                "Enter: {}   {keys}: {}",
                tr("Open"),
                tr("Select in Database Explorer")
            )));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.more {
                    let count = LIMIT.to_string();
                    let text = trf("First {count} results", &[("count", &count)]);
                    ui.label(small(&text));
                } else if unread && !self.query.trim().is_empty() {
                    let text = tr("Only databases already opened in the explorer are searched");
                    ui.add(egui::Label::new(small(text)).truncate());
                }
            });
        });
        chosen
    }
}

impl Hit {
    fn show(&self, ui: &mut Ui, selected: bool) -> egui::Response {
        let p = theme::pal(ui);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                &self.name,
            )
        });
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let fill = if selected {
            Some(p.selection)
        } else {
            resp.hovered().then_some(p.row_hover)
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 5.0, fill);
        }
        let icon =
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0));
        crate::ui::icons::paint(ui.painter(), icon, self.icon, p.icon, &p, true);
        let font = egui::FontId::proportional(theme::ui_px(13.0));
        let small = egui::FontId::proportional(theme::ui_px(12.0));
        let line = |ui: &Ui, mut job: LayoutJob, width: f32| {
            job.wrap.max_width = width.max(0.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let text = |text: &str, color| {
            LayoutJob::simple_singleline(text.to_string(), small.clone(), color)
        };
        let right = rect.right() - 12.0;
        let left = rect.left() + 32.0;
        let middle = |height: f32| rect.center().y - height / 2.0;
        // The detail takes a third at most; the name goes before the place.
        let detail = line(ui, text(&self.detail, p.text_muted), rect.width() / 3.0);
        let at = pos2(right - detail.size().x, middle(detail.size().y));
        let right = at.x - 12.0;
        ui.painter().galley(at, detail, p.text_muted);
        let mut job = LayoutJob::default();
        let mut end = 0;
        let mut part = |range: Range<usize>, background| {
            let format = TextFormat {
                font_id: font.clone(),
                color: p.text,
                background,
                ..Default::default()
            };
            job.append(&self.name[range], 0.0, format);
        };
        for mark in &self.marks {
            part(end..mark.start, Color32::TRANSPARENT);
            part(mark.clone(), p.search_match);
            end = mark.end;
        }
        part(end..self.name.len(), Color32::TRANSPARENT);
        let name = line(ui, job, right - left);
        let place_x = left + name.size().x + 10.0;
        ui.painter()
            .galley(pos2(left, middle(name.size().y)), name, p.text);
        if right - place_x > 30.0 {
            let place = line(ui, text(&self.place, p.text_muted), right - place_x);
            let at = pos2(place_x, middle(place.size().y));
            ui.painter().galley(at, place, p.text_muted);
        }
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::navigation::tests::{harness, metadata_app};
    use crate::db::routines::{RoutineInfo, RoutineKind, RoutineList};
    use egui_kittest::kittest::Queryable;

    fn app() -> DataCraftApp {
        let mut app = metadata_app("SELECT 1;");
        let conn = &mut app.conns[0];
        conn.cfg.name = "server".into();
        let tables = &mut conn.databases[0].schemas.as_mut().unwrap()[0].tables;
        let mut other = tables[0].clone();
        other.name = "order_items".into();
        other.columns[0].name = "user_id".into();
        tables.push(other);
        let mut view = tables[0].clone();
        view.name = "active_users".into();
        view.kind = crate::db::ObjectKind::View;
        tables.push(view);
        conn.routines.insert(
            "shop".into(),
            RoutineList {
                items: Some(vec![RoutineInfo {
                    schema: "public".into(),
                    name: "user_total".into(),
                    kind: RoutineKind::Function,
                    signature: "integer".into(),
                    arguments: "id integer".into(),
                    returns: "numeric".into(),
                    language: "sql".into(),
                    valid: true,
                }]),
                ..Default::default()
            },
        );
        app
    }

    fn names(app: &DataCraftApp, query: &str, category: Category) -> Vec<String> {
        let (hits, _) = app.look_up(query, category);
        hits.into_iter().map(|h| h.name).collect()
    }

    #[test]
    fn shift_twice_alone() {
        let shift = |on: bool| {
            egui::Event::ModifiersChanged(if on {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            })
        };
        let tap = |taps: &mut ShiftTaps, at: f64| {
            taps.twice(&[shift(true)], at);
            taps.twice(&[shift(false)], at + 0.1)
        };
        let mut taps = ShiftTaps::default();
        assert!(!tap(&mut taps, 1.0));
        assert!(tap(&mut taps, 1.3));
        assert!(!tap(&mut taps, 1.5), "a third press starts again");
        // Too slow, or held.
        assert!(!tap(&mut taps, 3.0));
        assert!(!tap(&mut taps, 4.0));
        taps.twice(&[shift(true)], 4.2);
        assert!(!taps.twice(&[shift(false)], 5.0));
        // Capitals, shortcuts and clicks.
        let key = egui::Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        };
        for between in [key, egui::Event::Text("A".into()), egui::Event::Copy] {
            let mut taps = ShiftTaps::default();
            assert!(!tap(&mut taps, 1.0));
            taps.twice(&[shift(true), between], 1.2);
            assert!(!taps.twice(&[shift(false)], 1.3));
        }
        let mut taps = ShiftTaps::default();
        tap(&mut taps, 1.0);
        taps.twice(&[egui::Event::ModifiersChanged(Modifiers::CTRL)], 1.15);
        assert!(!tap(&mut taps, 1.2));
    }

    #[test]
    fn finds_objects_tabs_and_actions() {
        let app = app();
        let all = names(&app, "user", Category::All);
        assert_eq!(all[0], "users");
        for name in ["active_users", "user_total", "user_id"] {
            assert!(all.iter().any(|n| n == name), "{name}: {all:?}");
        }
        assert_eq!(names(&app, "oi", Category::All)[0], "order_items");
        assert_eq!(names(&app, "users.id", Category::Columns), ["id", "id"]);
        assert_eq!(
            names(&app, "server.shop.users", Category::Tables),
            ["users", "active_users"]
        );
        assert_eq!(names(&app, "", Category::Routines), ["user_total"]);
        assert_eq!(names(&app, "query 3", Category::Consoles), ["Query 3"]);
        assert_eq!(
            names(&app, "reopen", Category::Actions)[0],
            "Reopen closed tab"
        );
        assert!(names(&app, "row height", Category::All).contains(&"Row height".to_string()));
        assert!(names(&app, "zzz", Category::All).is_empty());
        // Nothing typed: the other tabs.
        assert_eq!(names(&app, "", Category::All).len(), 3);
    }

    #[test]
    fn the_window_opens_what_is_chosen() {
        let mut h = harness(app());
        for _ in 0..2 {
            for modifiers in [Modifiers::SHIFT, Modifiers::NONE] {
                h.event(egui::Event::ModifiersChanged(modifiers));
                h.run_steps(1);
            }
        }
        h.run_steps(3);
        assert!(h.state().search.is_some());
        h.event(egui::Event::Text("user".into()));
        h.run_steps(3);
        assert!(
            h.state().consoles[0].text == "SELECT 1;",
            "the editor is left alone"
        );
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
        assert_eq!(h.state().search.as_ref().unwrap().selected, 1);
        h.key_press(Key::Tab);
        h.run_steps(3);
        let search = h.state().search.as_ref().unwrap();
        assert_eq!((search.category, search.selected), (Category::Tables, 0));
        h.key_press(Key::Enter);
        h.run_steps(3);
        let app = h.state();
        assert!(app.search.is_none());
        let table = app.consoles[app.active].table.as_ref().unwrap();
        assert_eq!(table.table, "users");
        // Esc closes it; a click opens too.
        let ctx = h.ctx.clone();
        h.state_mut().open_search(&ctx);
        h.run_steps(3);
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().search.is_none());
        h.state_mut().open_search(&ctx);
        h.run_steps(3);
        h.event(egui::Event::Text("Keyboard shortcuts…".into()));
        h.run_steps(3);
        h.get_by_label("Keyboard shortcuts…").click();
        h.run_steps(3);
        assert!(h.state().search.is_none() && h.state().show_settings);
    }

    #[test]
    fn a_big_schema_keeps_the_best() {
        let mut app = app();
        let tables = &mut app.conns[0].databases[0].schemas.as_mut().unwrap()[0].tables;
        let base = tables[0].clone();
        for i in (0..3000).rev() {
            let mut table = base.clone();
            table.name = format!("log_{i}");
            tables.push(table);
        }
        let (hits, more) = app.look_up("log", Category::Tables);
        assert!(more && hits.len() == LIMIT);
        assert_eq!(
            (hits[0].name.as_str(), hits[10].name.as_str()),
            ("log_0", "log_10")
        );
        assert!(!app.look_up("user", Category::Tables).1);
    }

    #[test]
    fn columns_and_control_enter() {
        let mut app = app();
        let ctx = egui::Context::default();
        let hit = |app: &DataCraftApp, query: &str, category| {
            app.look_up(query, category).0.swap_remove(0).item
        };
        let column = hit(&app, "order_items.user_id", Category::All);
        app.open_hit(&ctx, column.clone(), false);
        let table = app.consoles[app.active].table.as_ref().unwrap();
        assert_eq!(table.table, "order_items");
        assert_eq!(table.pending_column, Some(vec!["user_id".to_string()]));
        let tabs = app.consoles.len();
        app.open_hit(&ctx, column, true);
        assert_eq!(app.consoles.len(), tabs);
        assert!(
            app.explorer
                .selected
                .as_ref()
                .unwrap()
                .ends_with(":user_id")
        );
        let setting = hit(&app, "striped", Category::Actions);
        app.open_hit(&ctx, setting, false);
        assert!(app.show_settings);
    }
}
