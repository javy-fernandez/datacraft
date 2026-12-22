//! The filters used lately on each table, and the list the WHERE / ORDER BY bar opens with them.

use crate::db::Driver;
use crate::i18n::tr;
use crate::sql;
use crate::ui::theme::{self, pal};
use crate::worker::ConnId;
use egui::{Id, Key, Modifiers, Rect, RichText, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

/// Filters kept for a table, and tables remembered.
const PER_TABLE: usize = 20;
const TABLES: usize = 200;
const ROW_H: f32 = 24.0;

/// WHERE and ORDER BY, as typed.
pub type Filter = (String, String);

#[derive(Clone, Serialize, Deserialize)]
struct Table {
    conn: ConnId,
    db: Option<String>,
    schema: String,
    table: String,
    /// The latest first.
    filters: Vec<Filter>,
}

/// Tables in the order they were last filtered.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FilterHistory(Vec<Table>);

impl FilterHistory {
    fn position(&self, conn: ConnId, db: Option<&str>, name: (&str, &str)) -> Option<usize> {
        self.0.iter().position(|t| {
            t.conn == conn && t.db.as_deref() == db && (t.schema.as_str(), t.table.as_str()) == name
        })
    }

    /// The filters of a table (`name`: schema and table), the latest first.
    pub fn of(&self, conn: ConnId, db: Option<&str>, name: (&str, &str)) -> &[Filter] {
        self.position(conn, db, name)
            .map_or(&[], |i| &self.0[i].filters)
    }

    /// Puts a filter that worked at the top of its table's list.
    pub fn record(&mut self, conn: ConnId, db: Option<&str>, name: (&str, &str), filter: Filter) {
        let filter = (filter.0.trim().to_owned(), filter.1.trim().to_owned());
        if filter.0.is_empty() && filter.1.is_empty() {
            return;
        }
        let mut table = match self.position(conn, db, name) {
            Some(i) => self.0.remove(i),
            None => Table {
                conn,
                db: db.map(str::to_owned),
                schema: name.0.into(),
                table: name.1.into(),
                filters: Vec::new(),
            },
        };
        table.filters.retain(|f| *f != filter);
        table.filters.insert(0, filter);
        table.filters.truncate(PER_TABLE);
        self.0.push(table);
        let extra = self.0.len().saturating_sub(TABLES);
        self.0.drain(..extra);
    }

    pub fn clear(&mut self, conn: ConnId, db: Option<&str>, name: (&str, &str)) {
        if let Some(i) = self.position(conn, db, name) {
            self.0.remove(i);
        }
    }

    pub fn forget_connection(&mut self, conn: ConnId) {
        self.0.retain(|t| t.conn != conn);
    }
}

/// What was done in the list.
pub enum Picked {
    Filter(Filter),
    Clear,
}

/// The open list: the row the keyboard is on.
#[derive(Default)]
pub struct Popup {
    selected: usize,
    scroll: bool,
}

impl Popup {
    /// The keys of the open list, taken before the fields and the grid see them. `Some(None)`
    /// closes it.
    pub fn keys(&mut self, ui: &Ui, filters: &[Filter]) -> Option<Option<Picked>> {
        let count = filters.len().max(1);
        ui.input_mut(|i| {
            for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, count - 1)] {
                if i.consume_key(Modifiers::NONE, key) {
                    self.selected = (self.selected + step) % count;
                    self.scroll = true;
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                return Some(filters.get(self.selected).cloned().map(Picked::Filter));
            }
            i.consume_key(Modifiers::NONE, Key::Escape).then_some(None)
        })
    }

    pub fn id(console: u64) -> Id {
        Id::new(("filter_history", console))
    }

    /// Draws the list below the bar; returns the row clicked.
    pub fn show(
        &mut self,
        ui: &Ui,
        id: Id,
        anchor: egui::Pos2,
        filters: &[Filter],
        columns: &[(&str, &str)],
        driver: Driver,
    ) -> Option<Picked> {
        let p = pal(ui);
        let mut picked = None;
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(4)
                    .show(ui, |ui| {
                        ui.set_width(520.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if filters.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(tr("No filters used on this table yet"))
                                        .color(p.muted),
                                );
                            });
                            ui.add_space(4.0);
                            return;
                        }
                        let height = (filters.len() as f32 * ROW_H).min(10.0 * ROW_H);
                        egui::ScrollArea::vertical()
                            .min_scrolled_height(height)
                            .max_height(height)
                            .show(ui, |ui| {
                                for (i, filter) in filters.iter().enumerate() {
                                    let row = self.row(ui, i, filter, columns, driver);
                                    if row.clicked() {
                                        picked = Some(Picked::Filter(filter.clone()));
                                    }
                                }
                            });
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(4.0);
                        let clear = RichText::new(tr("Clear history")).color(p.text);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            if ui.add(egui::Button::new(clear).frame(false)).clicked() {
                                picked = Some(Picked::Clear);
                            }
                        });
                    });
            });
        self.scroll = false;
        picked
    }

    fn row(
        &self,
        ui: &mut Ui,
        index: usize,
        filter: &Filter,
        columns: &[(&str, &str)],
        driver: Driver,
    ) -> egui::Response {
        let p = pal(ui);
        let size = vec2(ui.available_width(), ROW_H);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        if index == self.selected {
            ui.painter().rect_filled(rect, 5.0, p.selection);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 5.0, p.row_hover);
        }
        if index == self.selected && self.scroll {
            resp.scroll_to_me(None);
        }
        // One line, in the colors of the bar: the condition, then the order.
        let font = theme::mono(ui, 13.0);
        let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (condition, order) = (one_line(&filter.0), one_line(&filter.1));
        let mut parts = Vec::new();
        if !condition.is_empty() {
            parts.push(("SELECT * FROM t WHERE ", "", condition));
        }
        if !order.is_empty() {
            parts.push(("SELECT * FROM t ", "ORDER BY ", order));
        }
        let mut x = rect.left() + 6.0;
        let painter = ui
            .painter()
            .with_clip_rect(rect.shrink2(vec2(6.0, 0.0)).intersect(ui.clip_rect()));
        for (before, keyword, text) in parts {
            let text = format!("{keyword}{text}");
            let job = sql::highlight_clause(before, &text, columns, driver, p.dark, font.clone());
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let at = pos2(x, rect.center().y - galley.size().y / 2.0);
            x += galley.size().x + 16.0;
            painter.galley(at, galley, p.text);
        }
        let label = match (filter.0.trim(), filter.1.trim()) {
            (condition, "") => condition.to_owned(),
            ("", order) => format!("ORDER BY {order}"),
            (condition, order) => format!("{condition}\nORDER BY {order}"),
        };
        // Painted text: spelled out for screen readers (and UI tests).
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.as_str())
        });
        if x - 16.0 > rect.right() - 6.0 {
            return resp.on_hover_text(RichText::new(label).monospace());
        }
        resp
    }
}

/// The place of the button that opens the list, at the end of the WHERE field.
pub fn button_rect(field: Rect) -> Rect {
    Rect::from_center_size(
        pos2(field.right() - 18.0, field.center().y),
        vec2(22.0, 22.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(text: &str) -> Filter {
        (text.into(), String::new())
    }

    #[test]
    fn each_table_keeps_its_latest_filters() {
        let mut history = FilterHistory::default();
        let orders = ("shop", "orders");
        for text in ["a = 1", "b = 2", " a = 1 ", ""] {
            history.record(1, None, orders, filter(text));
        }
        assert_eq!(
            history.of(1, None, orders),
            [filter("a = 1"), filter("b = 2")]
        );
        assert!(history.of(2, None, orders).is_empty());
        assert!(history.of(1, Some("other"), orders).is_empty());
        for i in 0..PER_TABLE + 5 {
            history.record(1, None, orders, filter(&format!("id = {i}")));
        }
        assert_eq!(history.of(1, None, orders).len(), PER_TABLE);
        for i in 0..TABLES {
            history.record(2, None, ("shop", &format!("t{i}")), filter("x = 1"));
        }
        assert_eq!(history.0.len(), TABLES);
        assert!(
            history.of(1, None, orders).is_empty(),
            "the oldest table left"
        );
        history.clear(2, None, ("shop", "t5"));
        assert!(history.of(2, None, ("shop", "t5")).is_empty());
        history.forget_connection(2);
        assert!(history.0.is_empty());
    }
}
