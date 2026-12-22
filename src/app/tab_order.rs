//! Order of the editor tabs: dragging, pinning and reopening closed ones.

use super::*;
use crate::ui::filter_sort::FilterSort;

/// Closed tabs that can come back, at most.
const CLOSED: usize = 50;

/// A tab being dragged along the bar; a line shows where it would land.
#[derive(Default)]
pub(super) struct Drag {
    /// Every console tab, in order.
    pub(super) tabs: Vec<egui::Rect>,
    /// The tab dragged, its pointer and whether it was dropped.
    dragged: Option<(usize, egui::Pos2, bool)>,
}

impl Drag {
    pub(super) fn tab(&mut self, index: usize, response: &egui::Response) {
        self.tabs.push(response.rect);
        let dropped = response.drag_stopped();
        if (dropped || response.dragged())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            self.dragged = Some((index, pointer, dropped));
        }
    }

    /// Draws the line; the move (from, to) once the tab is dropped. Pinned tabs, the first
    /// `pinned`, stay before the others.
    pub(super) fn show(&self, ui: &mut Ui, pinned: usize) -> Option<(usize, usize)> {
        let (from, pointer, dropped) = self.dragged?;
        let before = (self.tabs.iter())
            .filter(|r| r.center().x < pointer.x)
            .count();
        let gap = if from < pinned {
            before.min(pinned)
        } else {
            before.max(pinned)
        };
        let to = if gap > from { gap - 1 } else { gap };
        if dropped {
            // Esc ends the drag too.
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            return (to != from && !cancelled).then_some((from, to));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // Near an end of the bar, the tabs beyond it come into sight.
        let bar = ui.clip_rect();
        let past = (pointer.x - (bar.right() - 24.0)).max(0.0)
            + (pointer.x - (bar.left() + 24.0)).min(0.0);
        if past != 0.0 {
            ui.scroll_with_delta(vec2(-past.clamp(-12.0, 12.0), 0.0));
            ui.ctx().request_repaint();
        }
        if to != from {
            let x = match self.tabs.get(gap) {
                Some(tab) => tab.left() - 1.0,
                None => self.tabs.last()?.right() + 1.0,
            };
            let accent = theme::pal(ui).accent;
            ui.painter().vline(
                x.max(bar.left() + 1.0),
                self.tabs[from].y_range(),
                egui::Stroke::new(2.0, accent),
            );
        }
        None
    }
}

struct Closed {
    index: usize,
    tab: PersistedConsole,
    /// WHERE, its values, ORDER BY and the panel they came from.
    filter: Option<(
        String,
        Option<crate::db::fk_nav::BoundFilter>,
        String,
        FilterSort,
    )>,
}

/// Tabs closed since DataCraft started, the last one at the end.
#[derive(Default)]
pub(super) struct ClosedTabs(Vec<Closed>);

impl ClosedTabs {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn remember(&mut self, index: usize, c: &Console) {
        if c.table.is_none() && c.ddl.is_none() && c.text.trim().is_empty() {
            return;
        }
        if self.0.len() == CLOSED {
            self.0.remove(0);
        }
        self.0.push(Closed {
            index,
            tab: PersistedConsole::of(c),
            filter: c.table.as_ref().map(|t| {
                (
                    t.where_clause.clone(),
                    t.bound_filter.clone(),
                    t.order_by.clone(),
                    t.filter_sort.clone(),
                )
            }),
        });
    }

    /// Its consoles stay, without a connection; ids are given again to new connections.
    pub(super) fn forget_connection(&mut self, conn: ConnId) {
        self.0.retain_mut(|closed| {
            let tab = &mut closed.tab;
            if tab.conn != Some(conn) {
                return true;
            }
            tab.conn = None;
            tab.db = None;
            tab.table.is_none() && tab.ddl.is_none()
        });
    }

    /// A deleted console must not come back.
    pub(super) fn forget_file(&mut self, path: &std::path::Path) {
        (self.0).retain(|c| c.tab.file.as_ref().is_none_or(|(file, _)| file != path));
    }

    pub(super) fn rename_file(&mut self, from: &std::path::Path, to: &std::path::Path, name: &str) {
        for closed in &mut self.0 {
            if let Some((file, _)) = &mut closed.tab.file
                && file == from
            {
                *file = to.to_path_buf();
                closed.tab.title = name.to_string();
            }
        }
    }
}

impl DataCraftApp {
    pub(super) fn pinned_tabs(&self) -> usize {
        self.consoles.iter().filter(|c| c.pinned).count()
    }

    /// The tabs that "Close all" closes.
    pub(super) fn unpinned_tabs(&self) -> Vec<usize> {
        (0..self.consoles.len())
            .filter(|&i| !self.consoles[i].pinned)
            .collect()
    }

    /// Moves a tab to `to`, its index afterwards. The active tab stays active.
    pub(super) fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.consoles.len() || to >= self.consoles.len() {
            return;
        }
        let active = self.consoles.get(self.active).map(|c| c.id);
        let tab = self.consoles.remove(from);
        self.consoles.insert(to, tab);
        if let Some(i) = (self.consoles.iter()).position(|c| Some(c.id) == active) {
            self.active = i;
        }
    }

    /// Pinned tabs are the first ones: the tab goes to the border between the two groups.
    pub(super) fn pin_tab(&mut self, id: u64, pinned: bool) {
        let Some(i) = self.consoles.iter().position(|c| c.id == id) else {
            return;
        };
        if self.consoles[i].pinned != pinned {
            self.consoles[i].pinned = pinned;
            let last = self.pinned_tabs() - usize::from(pinned);
            self.move_tab(i, last);
        }
    }

    /// Closes the tab on screen, whatever it shows.
    pub(super) fn close_active_tab(&mut self) {
        if self.commit.diff_shown() {
            self.close_diff();
        } else if let Some(id) = self.dashboards.active {
            self.close_dashboard(id);
        } else if self.object_browser.active {
            self.object_browser.active = false;
            self.object_browser.scope = None;
        } else if !self.consoles.is_empty() {
            self.close_console(self.active);
        }
    }

    /// Brings back the last closed tab that isn't open again, in its place.
    pub(super) fn reopen_closed_tab(&mut self) {
        while let Some(closed) = self.closed_tabs.0.pop() {
            if self.is_open(&closed.tab) || !self.restore_tab(closed.tab) {
                continue;
            }
            let last = self.consoles.len() - 1;
            let tab = &mut self.consoles[last];
            if let (Some(t), Some((filter, bound, order, panel))) = (&mut tab.table, closed.filter)
            {
                t.where_clause = filter;
                t.bound_filter = bound;
                t.order_by = order;
                t.filter_sort = panel;
            }
            let (id, pinned) = (tab.id, tab.pinned);
            let others = self.pinned_tabs() - usize::from(pinned);
            let index = if pinned {
                closed.index.min(others)
            } else {
                closed.index.clamp(others, last)
            };
            self.move_tab(last, index);
            self.active = index;
            self.object_browser.active = false;
            self.dashboards.active = None;
            self.commit.hide_diff();
            self.navigation.reveal_tab = Some(id);
            return;
        }
    }

    fn is_open(&self, tab: &PersistedConsole) -> bool {
        if let Some((path, _)) = &tab.file {
            return self.console_of_file(path).is_some();
        }
        (self.consoles.iter()).any(|c| match (&tab.table, &tab.ddl) {
            (Some((schema, table)), _) => {
                c.conn == tab.conn
                    && c.db == tab.db
                    && (c.table.as_ref()).is_some_and(|t| t.schema == *schema && t.table == *table)
            }
            (None, Some(ddl)) => c.ddl.as_ref() == Some(ddl),
            (None, None) => tab.routine.as_ref().is_some_and(|(routine, ..)| {
                (c.routine.as_ref()).is_some_and(|r| r.reference == *routine)
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{table_menu_app, tabs_app};
    use egui::accesskit::Role;
    use egui_kittest::{Harness, kittest::Queryable};

    fn ids(app: &DataCraftApp) -> Vec<u64> {
        app.consoles.iter().map(|c| c.id).collect()
    }

    fn harness(app: DataCraftApp) -> Harness<'static, DataCraftApp> {
        let mut first = true;
        let mut h = Harness::builder()
            .with_size(vec2(900.0, 300.0))
            .build_ui_state(
                move |ui, app: &mut DataCraftApp| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), true);
                        return;
                    }
                    app.shortcuts(&ui.ctx().clone());
                    app.editor_tabs(ui);
                },
                app,
            );
        h.run_steps(4);
        h
    }

    /// Drags a tab onto the right half of another.
    fn drag(h: &mut Harness<'static, DataCraftApp>, from: &str, to: &str, cancel: bool) {
        let from = h.get_by_role_and_label(Role::Button, from).rect().center();
        let to = h.get_by_role_and_label(Role::Button, to).rect();
        let to = to.center() + vec2(to.width() / 4.0, 0.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.event(egui::Event::PointerMoved(from));
        h.event(press(from, true));
        h.run_steps(2);
        h.event(egui::Event::PointerMoved(from.lerp(to, 0.5)));
        h.run_steps(2);
        h.event(egui::Event::PointerMoved(to));
        h.run_steps(2);
        if cancel {
            h.key_press(Key::Escape);
            h.run_steps(2);
        }
        h.event(press(to, false));
        h.run_steps(3);
    }

    #[test]
    fn dragging_reorders_tabs_within_their_group() {
        let mut h = harness(tabs_app());
        assert_eq!(h.state().active, 1);
        drag(&mut h, "Query 1", "Query 3", false);
        assert_eq!(ids(h.state()), [2, 3, 1, 4]);
        assert_eq!(h.state().active, 0, "the same tab stays active");
        drag(&mut h, "Query 1", "Query 4", true);
        assert_eq!(ids(h.state()), [2, 3, 1, 4], "Esc cancels");
        h.state_mut().pin_tab(3, true);
        h.run_steps(3);
        assert_eq!(ids(h.state()), [3, 2, 1, 4]);
        drag(&mut h, "Query 3", "Query 4", false);
        assert_eq!(ids(h.state()), [3, 2, 1, 4], "a pinned tab stays first");
        h.get_by_label("Query 4").click();
        h.run_steps(3);
        assert_eq!(h.state().active, 3, "a click still selects");
    }

    #[test]
    fn pinned_tabs_stay_first_and_out_of_bulk_closing() {
        let mut app = tabs_app();
        app.pin_tab(3, true);
        app.pin_tab(4, true);
        assert_eq!(ids(&app), [3, 4, 1, 2]);
        assert_eq!(app.consoles[app.active].id, 2);
        app.close_tabs_now(1, CloseResults::Others(2));
        assert_eq!(ids(&app), [3, 4, 1]);
        app.close_tabs_now(1, CloseResults::Left(2));
        assert_eq!(ids(&app), [3, 4, 1]);
        app.discard_and_do(Discard::CloseAll);
        assert_eq!(ids(&app), [3, 4]);
        assert!(app.active < 2);
        app.pin_tab(3, false);
        assert_eq!(ids(&app), [4, 3]);
        // Saved with the tab.
        let saved = serde_json::to_string(&PersistedConsole::of(&app.consoles[0])).unwrap();
        let tab: PersistedConsole = serde_json::from_str(&saved).unwrap();
        assert!(tab.pinned && app.restore_tab(tab));
        assert!(app.consoles[2].pinned);
        // The button of a pinned tab unpins it.
        app.consoles.pop();
        let mut h = harness(app);
        h.get_by_label("Unpin tab").click();
        h.run_steps(3);
        assert_eq!(h.state().consoles.len(), 2);
        assert_eq!(h.state().pinned_tabs(), 0);
    }

    #[test]
    fn closed_tabs_come_back_in_place_with_their_filter() {
        let (mut app, notes) = table_menu_app(Driver::Sqlite, false);
        app.open_table(&notes);
        app.move_tab(4, 1);
        let table = app.consoles[1].table.as_mut().unwrap();
        table.where_clause = "id > 3".into();
        table.order_by = "id DESC".into();
        // Empty consoles have nothing to bring back.
        app.close_console_now(4);
        app.close_console_now(1);
        assert_eq!(ids(&app), [1, 2, 3]);
        let mut h = harness(app);
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
        h.run_steps(3);
        let app = h.state_mut();
        assert_eq!((app.consoles.len(), app.active), (4, 1));
        let table = app.consoles[1].table.as_ref().unwrap();
        assert_eq!(table.where_clause, "id > 3");
        assert_eq!(table.order_by, "id DESC");
        assert!(app.closed_tabs.is_empty());
        // Opened again by hand: not twice.
        app.close_console_now(1);
        app.open_table(&notes);
        app.reopen_closed_tab();
        assert_eq!(app.consoles.len(), 4);
        // Gone with its connection.
        app.close_console_now(3);
        app.closed_tabs.forget_connection(notes.conn);
        assert!(app.closed_tabs.is_empty());
    }

    #[test]
    fn closed_consoles_follow_their_file() {
        let mut app = tabs_app();
        let path = std::path::PathBuf::from("/nowhere/a.sql");
        app.consoles[0].text = "SELECT 1".into();
        let mut tab = PersistedConsole::of(&app.consoles[0]);
        tab.file = Some((path.clone(), true));
        let closed = |tab: PersistedConsole| Closed {
            index: 0,
            tab,
            filter: None,
        };
        app.closed_tabs.0.push(closed(tab));
        let to = std::path::PathBuf::from("/nowhere/b.sql");
        app.closed_tabs.rename_file(&path, &to, "b");
        assert_eq!(app.closed_tabs.0[0].tab.title, "b");
        app.closed_tabs.forget_file(&path);
        assert!(!app.closed_tabs.is_empty());
        app.closed_tabs.forget_file(&to);
        assert!(app.closed_tabs.is_empty());
    }
}
