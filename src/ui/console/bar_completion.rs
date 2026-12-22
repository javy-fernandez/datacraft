//! Completion in the WHERE and ORDER BY bar above a table: its columns, operators and functions.

use super::{
    Completion, CompletionItem, ItemKind, Prev, completion_list, is_ident_char, matches_prefix,
    scan, take_ctrl_space,
};
use crate::db::Driver;
use crate::ui::{char_to_byte, quote_ident};
use egui::text::{CCursor, CCursorRange};
use egui::{EventFilter, Id, Key, Modifiers, Ui, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Field {
    Where,
    OrderBy,
}

/// The list open in one of the two fields.
#[derive(Default)]
pub(super) struct BarCompletion(Option<(Field, Completion)>);

/// What the list offers.
pub(super) struct Source<'a> {
    pub driver: Driver,
    /// The table's columns and their types.
    pub columns: Vec<(&'a str, &'a str)>,
    /// Open the list while typing (Settings).
    pub auto: bool,
    /// Keywords and functions in lowercase (Settings).
    pub lowercase: bool,
}

impl BarCompletion {
    /// The keys of the open list, taken before the field sees them, and Ctrl+Space.
    pub fn keys(&mut self, ui: &Ui, id: Id, field: Field, text: &mut String, source: &Source<'_>) {
        if !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        let cursor = cursor(ui, id, text);
        if take_ctrl_space(ui) {
            self.open(field, text, cursor, source, false);
        }
        let Some((_, list)) = self.0.as_mut().filter(|(f, _)| *f == field) else {
            return;
        };
        let count = list.items.len().max(1);
        // A word typed whole needs no completing: Enter applies the filter.
        let typed: String = text
            .chars()
            .skip(list.start)
            .take(cursor.saturating_sub(list.start))
            .collect();
        let whole = list
            .items
            .get(list.selected)
            .is_none_or(|item| item.text.eq_ignore_ascii_case(&typed));
        let (accept, close) = ui.input_mut(|i| {
            for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, count - 1)] {
                if i.consume_key(Modifiers::NONE, key) {
                    list.selected = (list.selected + step) % count;
                    list.scroll_to_selected = true;
                }
            }
            let enter = !whole && i.consume_key(Modifiers::NONE, Key::Enter);
            let tab = i.consume_key(Modifiers::NONE, Key::Tab);
            (
                enter || tab,
                i.consume_key(Modifiers::NONE, Key::Escape) || (whole && i.key_pressed(Key::Enter)),
            )
        });
        if accept {
            self.accept(ui, id, text, cursor, source.driver);
        } else if close {
            self.0 = None;
        }
    }

    /// Opens, updates and draws the list, after the field was drawn.
    pub fn show(
        &mut self,
        ui: &Ui,
        output: &egui::text_edit::TextEditOutput,
        field: Field,
        text: &mut String,
        source: &Source<'_>,
    ) {
        let id = output.response.id;
        let popup = Id::new(("bar_completion", id));
        if !output.response.has_focus() {
            // A click on the list takes the focus first.
            let over = ui
                .input(|i| i.pointer.hover_pos())
                .and_then(|pos| ui.ctx().layer_id_at(pos))
                .is_some_and(|layer| layer.id == popup);
            if !over && self.0.as_ref().is_some_and(|(f, _)| *f == field) {
                self.0 = None;
            }
            if self.0.as_ref().is_none_or(|(f, _)| *f != field) {
                return;
            }
        }
        let cursor = cursor(ui, id, text);
        let letter = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Text(t) if t.chars().next_back().is_some_and(is_ident_char))
            })
        });
        if self.0.is_some() {
            self.refresh(text, cursor, source);
        } else if letter && source.auto && output.response.changed() {
            self.open(field, text, cursor, source, true);
        }
        let Some((_, list)) = self.0.as_mut() else {
            return;
        };
        // Tab and Esc are the list's while it is open.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    escape: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                },
            );
        });
        let caret = output.galley.pos_from_cursor(CCursor::new(list.start));
        let anchor = output.galley_pos + caret.left_bottom().to_vec2() + vec2(-28.0, 6.0);
        if completion_list(ui, popup, list, anchor, source.driver) {
            self.accept(ui, id, text, cursor, source.driver);
        }
    }

    fn open(&mut self, field: Field, text: &str, cursor: usize, source: &Source<'_>, auto: bool) {
        let chars: Vec<char> = text.chars().take(cursor).collect();
        let word = chars
            .iter()
            .rev()
            .take_while(|c| is_ident_char(**c))
            .count();
        let start = chars.len() - word;
        if auto && chars.get(start).is_some_and(char::is_ascii_digit) {
            return;
        }
        self.0 = Some((
            field,
            Completion {
                start,
                selected: 0,
                items: Vec::new(),
                scroll_to_selected: false,
                auto,
                joins: None,
            },
        ));
        self.refresh(text, cursor, source);
    }

    fn refresh(&mut self, text: &str, cursor: usize, source: &Source<'_>) {
        let Some((field, list)) = self.0.as_mut() else {
            return;
        };
        let word: Option<String> = cursor
            .checked_sub(list.start)
            .map(|len| text.chars().skip(list.start).take(len).collect());
        let Some(word) = word.filter(|w| w.chars().all(is_ident_char)) else {
            self.0 = None;
            return;
        };
        if word.is_empty() && list.auto {
            self.0 = None;
            return;
        }
        let before: String = text.chars().take(list.start).collect();
        let items = items(*field, &before, &word, source);
        let only_typed = items.len() == 1 && items[0].text.eq_ignore_ascii_case(&word);
        if items.is_empty() || (list.auto && only_typed) {
            self.0 = None;
            return;
        }
        list.selected = list.selected.min(items.len() - 1);
        list.items = items;
    }

    fn accept(&mut self, ui: &Ui, id: Id, text: &mut String, cursor: usize, driver: Driver) {
        let Some((_, list)) = self.0.take() else {
            return;
        };
        let Some(item) = list.items.get(list.selected) else {
            return;
        };
        let plain = |name: &str| {
            name.chars().all(is_ident_char) && !name.starts_with(|c: char| c.is_ascii_digit())
        };
        let (insert, back) = match item.kind {
            // The caret goes between the parentheses.
            ItemKind::Function => (format!("{}()", item.text), 1),
            ItemKind::Column if !plain(&item.text) => (quote_ident(driver, &item.text), 0),
            _ => (item.text.clone(), 0),
        };
        let from = char_to_byte(text, list.start);
        let to = char_to_byte(text, cursor.max(list.start));
        text.replace_range(from..to, &insert);
        let caret = CCursor::new(list.start + insert.chars().count() - back);
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::two(caret, caret)));
        state.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
        ui.ctx().request_repaint();
    }
}

/// The caret of the field, in characters.
fn cursor(ui: &Ui, id: Id, text: &str) -> usize {
    egui::text_edit::TextEditState::load(ui.ctx(), id)
        .and_then(|state| state.cursor.char_range())
        .map_or(usize::MAX, |range| range.primary.index.0)
        .min(text.chars().count())
}

/// What fits after `before`: a column or function where a value goes, an operator after one.
fn items(field: Field, before: &str, word: &str, source: &Source<'_>) -> Vec<CompletionItem> {
    let scan = scan(before);
    if scan.in_literal {
        return Vec::new();
    }
    let keyword = |w: &str| {
        crate::sql::KEYWORDS
            .iter()
            .any(|k| k.eq_ignore_ascii_case(w))
            && !source
                .columns
                .iter()
                .any(|(c, _)| c.eq_ignore_ascii_case(w))
    };
    let after_is = matches!(&scan.prev, Prev::Word(w) if w.eq_ignore_ascii_case("IS"));
    let after_value = match &scan.prev {
        Prev::Start => false,
        Prev::Word(w) => !keyword(w) || w.eq_ignore_ascii_case("NULL"),
        Prev::Punct(c) => *c == ')',
    };
    let mut items = Vec::new();
    let mut add = |text: &str, kind, detail: &str| {
        if matches_prefix(text, word) {
            items.push(CompletionItem {
                text: if source.lowercase && kind != ItemKind::Column {
                    text.to_lowercase()
                } else {
                    text.into()
                },
                kind,
                detail: detail.into(),
                rank: 0,
            });
        }
    };
    let words: &[&str] = match field {
        _ if after_is => &["NULL", "NOT NULL"],
        Field::Where if after_value => &[
            "AND",
            "OR",
            "LIKE",
            "IN",
            "BETWEEN",
            "IS NULL",
            "IS NOT NULL",
            "NOT LIKE",
            "NOT IN",
            "NOT BETWEEN",
        ],
        Field::Where => &["NOT", "NULL", "EXISTS", "CASE"],
        Field::OrderBy if after_value => &["ASC", "DESC"],
        Field::OrderBy => &["CASE"],
    };
    // Also for names typed right after another: what is listed must fit there.
    if !after_value && !after_is {
        for (name, data_type) in &source.columns {
            add(name, ItemKind::Column, data_type);
        }
    }
    for text in words {
        add(text, ItemKind::Keyword, "");
    }
    if !after_value && !after_is {
        for name in functions(source.driver) {
            add(name, ItemKind::Function, "");
        }
    }
    // A word typed whole goes first, so Enter doesn't change it.
    items.sort_by_key(|item| !item.text.eq_ignore_ascii_case(word));
    items
}

/// Functions useful in a filter, as each engine calls them.
fn functions(driver: Driver) -> impl Iterator<Item = &'static str> {
    const COMMON: &[&str] = &[
        "COALESCE", "NULLIF", "LOWER", "UPPER", "TRIM", "ABS", "ROUND", "CAST",
    ];
    let own: &[&str] = match driver {
        Driver::MySql | Driver::MariaDb => &[
            "NOW",
            "CURDATE",
            "DATE",
            "YEAR",
            "MONTH",
            "DAY",
            "DATE_ADD",
            "DATE_SUB",
            "DATEDIFF",
            "DATE_FORMAT",
            "IFNULL",
            "CONCAT",
            "SUBSTRING",
            "CHAR_LENGTH",
            "FIND_IN_SET",
        ],
        Driver::Postgres | Driver::DuckDb => &[
            "NOW",
            "DATE_TRUNC",
            "DATE_PART",
            "AGE",
            "TO_CHAR",
            "TO_DATE",
            "CONCAT",
            "SUBSTRING",
            "LENGTH",
        ],
        Driver::MsSql => &[
            "GETDATE",
            "YEAR",
            "MONTH",
            "DAY",
            "DATEADD",
            "DATEDIFF",
            "CONVERT",
            "ISNULL",
            "CONCAT",
            "SUBSTRING",
            "LEN",
            "CHARINDEX",
        ],
        Driver::Oracle => &[
            "TRUNC",
            "TO_CHAR",
            "TO_DATE",
            "ADD_MONTHS",
            "NVL",
            "SUBSTR",
            "INSTR",
            "LENGTH",
        ],
        Driver::Sqlite => &[
            "DATE",
            "DATETIME",
            "STRFTIME",
            "JULIANDAY",
            "IFNULL",
            "SUBSTR",
            "INSTR",
            "LENGTH",
        ],
        _ => &[],
    };
    COMMON.iter().chain(own).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Source<'static> {
        Source {
            driver: Driver::MariaDb,
            columns: vec![("id", "int"), ("status", "text"), ("order no", "int")],
            auto: true,
            lowercase: false,
        }
    }

    fn texts(field: Field, before: &str, word: &str) -> Vec<String> {
        items(field, before, word, &source())
            .into_iter()
            .map(|item| item.text)
            .collect()
    }

    #[test]
    fn the_list_follows_the_position() {
        assert_eq!(texts(Field::Where, "", "st"), ["status"]);
        assert_eq!(texts(Field::Where, "id = 1 AND ", "i"), ["id", "IFNULL"]);
        assert_eq!(texts(Field::Where, "status ", "l"), ["LIKE"]);
        assert_eq!(texts(Field::Where, "id = 1 ", "a"), ["AND"]);
        assert_eq!(texts(Field::Where, "LOWER(status) ", "l"), ["LIKE"]);
        assert_eq!(texts(Field::Where, "status IS ", ""), ["NULL", "NOT NULL"]);
        assert!(texts(Field::Where, "status = 'pa", "i").is_empty());
        assert_eq!(texts(Field::OrderBy, "id ", "d"), ["DESC"]);
        assert_eq!(texts(Field::OrderBy, "id DESC, ", "st"), ["status"]);
        let mut lower = source();
        lower.lowercase = true;
        let words = items(Field::Where, "status ", "l", &lower);
        assert_eq!(words[0].text, "like");
        // The typed word first: Enter must not turn it into another.
        assert_eq!(texts(Field::Where, "", "date")[0], "DATE");
    }
}
