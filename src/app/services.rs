//! "Services": along the bottom of the window, the open consoles by connection and, beside
//! them, the results of the one in use.

use super::*;
use crate::ui::icons;
use egui::{Rect, Vec2, pos2};
use std::collections::HashSet;

const INDENT: f32 = 16.0;

/// The list of consoles.
pub(super) struct Services {
    pub tree: bool,
    /// Connections whose consoles are hidden; `None` has those without one.
    pub collapsed: HashSet<Option<ConnId>>,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            tree: true,
            collapsed: HashSet::new(),
        }
    }
}

pub(super) enum Act {
    HideTree,
    Show(u64),
    Close(u64),
    Stop(u64),
    NewConsole(ConnId),
}

enum Row {
    /// A connection and its number of consoles.
    Source(Option<ConnId>, usize),
    /// The index of a console.
    Console(usize),
}

/// What one row shows.
struct Look<'a> {
    icon: Ico,
    label: &'a str,
    detail: Option<(String, egui::Color32)>,
    status: Option<egui::Color32>,
    right: Option<(String, egui::Color32)>,
    /// Open or closed, of a row with others in it.
    open: Option<bool>,
    selected: bool,
}

fn is_console(c: &Console) -> bool {
    c.table.is_none() && c.routine.is_none() && c.ddl.is_none()
}

/// How the last run of a console went, or how the one under way goes.
fn progress(ui: &Ui, c: &Console) -> Option<(String, egui::Color32)> {
    let p = theme::pal(ui);
    if c.pending.is_some() {
        return Some((tr("Connecting…").into(), p.muted));
    }
    if c.running {
        // Slowly: it may run for hours behind other tabs.
        let tick = std::time::Duration::from_millis(250);
        ui.ctx().request_repaint_after(tick);
        let time = c.run_started.map(|t| t.elapsed()).unwrap_or_default();
        return Some((format!("{:.0} s", time.as_secs_f32()), p.accent));
    }
    let (time, failed) = c.last_run?;
    let color = if failed { p.error } else { p.muted };
    Some((results::format_duration(time), color))
}

impl DataCraftApp {
    /// The panel, when a console is in use; what was clicked goes to `central` and `services_acts`.
    pub(super) fn services_panel(
        &mut self,
        ui: &mut Ui,
        bar: egui::Frame,
    ) -> (Vec<ConsoleAction>, Vec<Act>) {
        let mut actions = Vec::new();
        let mut acts = Vec::new();
        self.sync_dashboard_focus();
        if !self.show_results
            || !self.console_shown()
            || !self.consoles.get(self.active).is_some_and(is_console)
        {
            return (actions, acts);
        }
        let p = palette(self.dark);
        // The editor (tabs + toolbar + a few lines) always keeps its room: the results
        // panel cannot grow past what is left, even with short windows.
        let avail = ui.available_height();
        let max_results = (avail - 170.0).max(avail * 0.45).max(60.0);
        let min_results = 120.0_f32.min(max_results);
        egui::Panel::bottom(egui::Id::new("results_island"))
            .resizable(true)
            .default_size(300.0_f32.min(max_results))
            .size_range(min_results..=max_results)
            .show_separator_line(false)
            .frame(bar.inner_margin(Margin {
                top: 2 * theme::ISLAND_GAP,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                ui.add_enabled_ui(!self.navigation.is_open(), |ui| {
                    theme::fixed_island(ui, &p, |ui| {
                        if self.services.tree {
                            let widest = (ui.available_width() * 0.5).max(140.0);
                            egui::Panel::left("services_tree")
                                .resizable(true)
                                .default_size(230.0_f32.min(widest))
                                .size_range(140.0..=widest)
                                .frame(egui::Frame::NONE)
                                .show(ui, |ui| self.console_tree(ui, &mut acts));
                        }
                        self.active_results(ui, &mut actions);
                    });
                });
            });
        (actions, acts)
    }

    fn active_results(&mut self, ui: &mut Ui, actions: &mut Vec<ConsoleAction>) {
        let conn_list = self.conn_list();
        let idx = self.active;
        let console = &self.consoles[idx];
        let conn = console
            .conn
            .and_then(|id| self.conns.iter().find(|c| c.cfg.id == id));
        let cx = ConsoleCtx {
            connections: &conn_list,
            schemas: conn.and_then(|c| c.schemas(console.db.as_deref())),
            driver: conn.map(|c| c.cfg.driver).unwrap_or(Driver::Postgres),
            dark: self.dark,
            font_size: self.font_size,
            columns: None,
            auto_complete: self.auto_complete,
        };
        let tree = &mut self.services.tree;
        actions.extend(self.consoles[idx].show_results(ui, &cx, tree));
    }

    fn service_rows(&self) -> Vec<Row> {
        let sources = self.conns.iter().map(|c| Some(c.cfg.id)).chain([None]);
        let mut rows = Vec::new();
        for source in sources {
            let consoles = self.consoles.iter().enumerate();
            let consoles = consoles.filter(|(_, c)| is_console(c) && c.conn == source);
            let consoles: Vec<Row> = consoles.map(|(i, _)| Row::Console(i)).collect();
            if consoles.is_empty() {
                continue;
            }
            rows.push(Row::Source(source, consoles.len()));
            if !self.services.collapsed.contains(&source) {
                rows.extend(consoles);
            }
        }
        rows
    }

    fn console_tree(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = theme::pal(ui);
        theme::clipped_row(ui, 36.0, |ui| {
            ui.add_space(14.0);
            let title = RichText::new(tr("Services")).font(theme::title(13.0));
            ui.label(title.color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                let hide = tr("Hide the list of consoles");
                if theme::icon_button(ui, Ico::ChevronLeft, true, hide).clicked() {
                    acts.push(Act::HideTree);
                }
            });
        });
        let rows = self.service_rows();
        let height = (self.explorer.settings.row_height).points(theme::ui_px(13.0));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("services_consoles")
            .auto_shrink([false, false])
            .show_rows(ui, height, rows.len(), |ui, range| {
                for row in &rows[range] {
                    match *row {
                        Row::Source(conn, count) => self.source_row(ui, height, conn, count, acts),
                        Row::Console(i) => self.console_row(ui, height, i, acts),
                    }
                }
            });
    }

    fn source_row(
        &mut self,
        ui: &mut Ui,
        height: f32,
        conn: Option<ConnId>,
        count: usize,
        acts: &mut Vec<Act>,
    ) {
        let p = theme::pal(ui);
        let source = conn.and_then(|id| self.conn(id));
        let open = !self.services.collapsed.contains(&conn);
        let environment = source.and_then(|s| theme::environment(&s.cfg));
        let look = Look {
            icon: source.map_or(Ico::Database, |s| Ico::Driver(s.cfg.driver)),
            label: source.map_or(tr("<no connection>"), |s| &s.cfg.name),
            detail: environment.map(|(e, color)| (theme::environment_name(e).into(), color)),
            status: source.and_then(|s| match s.status {
                ConnStatus::Disconnected => None,
                ConnStatus::Connecting => Some(p.warn),
                ConnStatus::Connected => Some(p.ok),
                ConnStatus::Error(_) => Some(p.error),
            }),
            right: Some((count.to_string(), p.muted)),
            open: Some(open),
            selected: false,
        };
        let resp = tree_row(ui, ("source", conn), 0, height, look);
        if resp.clicked() {
            if open {
                self.services.collapsed.insert(conn);
            } else {
                self.services.collapsed.remove(&conn);
            }
        }
        if let Some(conn) = conn {
            resp.context_menu(|ui| {
                theme::menu(ui);
                if ui.button(tr("New console")).clicked() {
                    acts.push(Act::NewConsole(conn));
                    ui.close();
                }
            });
        }
    }

    fn console_row(&self, ui: &mut Ui, height: f32, index: usize, acts: &mut Vec<Act>) {
        let p = theme::pal(ui);
        let c = &self.consoles[index];
        // An open transaction is easy to forget in another console.
        let tx = c.tx.map(|_| (tr("open transaction").to_owned(), p.warn));
        let look = Look {
            icon: c.icon(),
            label: &c.title,
            detail: tx.or(c.db.clone().map(|db| (db, p.muted))),
            status: None,
            right: progress(ui, c),
            open: None,
            selected: index == self.active,
        };
        let resp = tree_row(ui, ("console", c.id), 1, height, look);
        if resp.clicked() {
            acts.push(Act::Show(c.id));
        } else if resp.middle_clicked() {
            acts.push(Act::Close(c.id));
        }
        resp.context_menu(|ui| {
            theme::menu(ui);
            let stop = egui::Button::new(tr("Stop"));
            if ui.add_enabled(c.running, stop).clicked() {
                acts.push(Act::Stop(c.id));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Close tab")).clicked() {
                acts.push(Act::Close(c.id));
                ui.close();
            }
        });
    }

    /// After the tabs were drawn, which must be the same all through the frame.
    pub(super) fn services_acts(&mut self, ctx: &egui::Context, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::HideTree => self.services.tree = false,
                Act::Show(id) => self.show_tab(ctx, id),
                Act::Close(id) => {
                    if let Some(i) = self.consoles.iter().position(|c| c.id == id) {
                        self.close_console(i);
                    }
                }
                Act::Stop(console) => self.worker.send(Request::Cancel { console }),
                Act::NewConsole(conn) => {
                    self.new_console(Some(conn), None, String::new());
                }
            }
        }
    }
}

fn tree_row(
    ui: &mut Ui,
    key: impl egui::AsIdSalt,
    depth: usize,
    height: f32,
    look: Look<'_>,
) -> egui::Response {
    let p = theme::pal(ui);
    let size = vec2(ui.available_width(), height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let resp = ui.interact(rect, ui.id().with(key), Sense::click());
    resp.widget_info(|| {
        let kind = egui::WidgetType::SelectableLabel;
        egui::WidgetInfo::selected(kind, true, look.selected, look.label)
    });
    let back = rect.shrink2(vec2(6.0, 1.0));
    if look.selected {
        ui.painter().rect_filled(back, 5.0, p.selection_inactive);
    } else if resp.hovered() {
        ui.painter().rect_filled(back, 5.0, p.row_hover);
    }
    let y = rect.center().y;
    let x = rect.left() + 12.0 + depth as f32 * INDENT;
    let painter = ui.painter_at(back);
    if let Some(open) = look.open {
        let icon = if open {
            Ico::ChevronDown
        } else {
            Ico::ChevronRight
        };
        let arrow = Rect::from_min_size(pos2(x, y - 8.0), Vec2::splat(16.0));
        icons::paint(&painter, arrow.shrink(1.0), icon, p.muted, &p, true);
    }
    let icon = Rect::from_min_size(pos2(x + 20.0, y - 8.0), Vec2::splat(16.0));
    icons::paint(&painter, icon, look.icon, p.icon, &p, true);
    if let Some(color) = look.status {
        let center = pos2(icon.right() - 1.0, icon.bottom() - 2.0);
        painter.circle_filled(center, 3.6, p.island_bg);
        painter.circle_filled(center, 2.6, color);
    }
    let small = FontId::proportional(theme::ui_px(12.0));
    let mut end = back.right() - 8.0;
    if let Some((text, color)) = look.right {
        let at = pos2(end, y);
        let drawn = painter.text(at, egui::Align2::RIGHT_CENTER, text, small.clone(), color);
        end = drawn.left() - 8.0;
    }
    // The name never runs into the time.
    let clip = Rect::from_x_y_ranges(back.left()..=end.max(back.left()), back.y_range());
    let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
    let name = painter.text(
        pos2(icon.right() + 6.0, y),
        egui::Align2::LEFT_CENTER,
        look.label,
        FontId::proportional(theme::ui_px(13.0)),
        p.text,
    );
    if let Some((text, color)) = look.detail {
        let at = pos2(name.right() + 8.0, y);
        painter.text(at, egui::Align2::LEFT_CENTER, text, small, color);
    }
    resp.on_hover_text(look.label)
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use egui_kittest::kittest::Queryable as _;

    #[test]
    fn consoles_are_listed_by_connection_with_their_time() {
        let folder = Folder::new();
        let (mut app, [first, second], _) = app(&folder);
        app.show_results = true;
        for (conn, name) in [(Some(second), "b1"), (None, "loose"), (Some(first), "a1")] {
            app.new_console(conn, Some(name.into()), "SELECT 1".into());
        }
        let time = std::time::Duration::from_millis(35);
        apply_execution(&mut app.consoles[0], Vec::new(), None, time, 0);
        apply_execution(&mut app.consoles[1], Vec::new(), Some("no".into()), time, 0);
        assert_eq!(app.consoles[0].last_run, Some((time, false)));
        assert_eq!(app.consoles[1].last_run, Some((time, true)));
        let names = |app: &DataCraftApp| -> Vec<String> {
            let rows = app.service_rows().into_iter();
            rows.map(|row| match row {
                Row::Source(conn, n) => format!("{} {n}", conn.is_some()),
                Row::Console(i) => app.consoles[i].title.clone(),
            })
            .collect()
        };
        assert_eq!(
            names(&app),
            ["true 1", "a1", "true 1", "b1", "false 1", "loose"]
        );
        app.services.collapsed.insert(Some(first));
        assert_eq!(names(&app)[1], "true 1");
        app.services.collapsed.clear();

        let mut h = navigation::tests::harness(app);
        h.run_steps(3);
        let row = |h: &egui_kittest::Harness<'static, DataCraftApp>, name: &str| {
            // The tab has the same name, further up.
            let all = h.get_all_by_label(name).map(|n| n.rect());
            let lowest = |a: &Rect, b: &Rect| a.top().total_cmp(&b.top());
            all.max_by(lowest).unwrap().center()
        };
        let at = row(&h, "b1");
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(3);
        assert_eq!(h.state().consoles[h.state().active].title, "b1");
        h.get_by_label(tr("Hide the list of consoles")).click();
        h.run_steps(3);
        assert!(!h.state().services.tree);
        h.get_by_label(tr("Show the list of consoles")).click();
        h.run_steps(3);
        assert!(h.state().services.tree);
    }
}
