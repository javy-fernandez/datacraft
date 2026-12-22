//! The statements run in the consoles, kept between sessions, and the list that inserts them
//! again.

use crate::db::Driver;
use crate::i18n::{tr, trf};
use crate::ui::ConnSummary;
use crate::ui::results;
use crate::ui::theme::{self, pal};
use crate::worker::ConnId;
use chrono::{DateTime, Local};
use egui::{Id, Key, Modifiers, Rect, RichText, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Statements remembered.
const ENTRIES: usize = 2000;
/// A long script leaves only its last statements, not to push out all the others.
const PER_RUN: usize = 50;
/// Longer statements (inserts with their data) are remembered until DataCraft closes.
const SAVED_BYTES: usize = 64 * 1024;
const ROW_H: f32 = 26.0;
const LIST_H: f32 = 13.0 * ROW_H;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub statement: String,
    pub conn: ConnId,
    #[serde(default)]
    pub db: Option<String>,
    /// Milliseconds since 1970.
    pub at: i64,
    #[serde(default)]
    pub milliseconds: u64,
    #[serde(default)]
    pub failed: bool,
    /// Has a password in it: never written to the disk.
    #[serde(skip)]
    pub secret: bool,
}

impl Entry {
    fn line(&self) -> Option<String> {
        if self.secret || self.statement.len() > SAVED_BYTES {
            return None;
        }
        Some(serde_json::to_string(self).ok()? + "\n")
    }
}

type Stamp = (Option<std::time::SystemTime>, u64);

fn stamp(file: &Path) -> Option<Stamp> {
    let about = std::fs::metadata(file).ok()?;
    Some((about.modified().ok(), about.len()))
}

/// The latest last, in memory and one per line in a file. The file only grows while statements
/// run, so that a crash loses nothing, and is written again without repeats when it gets long.
#[derive(Default)]
pub struct QueryHistory {
    entries: Vec<Arc<Entry>>,
    /// `None`: kept only until DataCraft closes.
    file: Option<PathBuf>,
    /// The file as it was read, to see what other windows wrote.
    seen: Option<Stamp>,
}

impl QueryHistory {
    pub fn load(file: PathBuf) -> Self {
        let (mut history, lines) = Self::read(&file);
        history.file = Some(file);
        if lines > 2 * ENTRIES {
            history.write(&[]);
        }
        history
    }

    /// The entries of a file, and how many lines it has.
    fn read(file: &Path) -> (Self, usize) {
        let mut history = Self {
            seen: stamp(file),
            ..Default::default()
        };
        let bytes = std::fs::read(file).unwrap_or_default();
        let mut lines = 0;
        for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
            lines += 1;
            // A line cut by a crash is left out.
            if let Ok(entry) = serde_json::from_slice(line) {
                history.add(entry);
            }
        }
        (history, lines)
    }

    /// Takes what other windows ran, or cleared.
    pub fn refresh(&mut self) {
        let Some(file) = self.file.clone() else {
            return;
        };
        if stamp(&file) == self.seen {
            return;
        }
        let (mut history, _) = Self::read(&file);
        // Those in no file are only here.
        history.take(self.entries.iter().filter(|e| e.line().is_none()));
        history.file = Some(file);
        *self = history;
    }

    /// Adds entries of others, each in its place in time.
    fn take<'a>(&mut self, others: impl Iterator<Item = &'a Arc<Entry>>) {
        let mut all = std::mem::take(&mut self.entries);
        all.extend(others.cloned());
        all.sort_by_key(|e| e.at);
        for entry in all {
            self.add(Arc::unwrap_or_clone(entry));
        }
    }

    /// Whether statements go to `file`. Without it, what was there is deleted.
    pub fn save_to(&mut self, file: PathBuf, save: bool) {
        if save {
            self.file = Some(file);
            self.write(&[]);
        } else {
            self.file = None;
            let _ = std::fs::remove_file(file);
        }
    }

    #[cfg(test)]
    pub fn entries(&self) -> &[Arc<Entry>] {
        &self.entries
    }

    /// The statements of these connections.
    pub fn of(&self, conns: &[ConnId]) -> Vec<Arc<Entry>> {
        let entries = self.entries.iter();
        entries
            .filter(|e| conns.contains(&e.conn))
            .cloned()
            .collect()
    }

    pub fn record(&mut self, run: Vec<Entry>) {
        let mut lines = String::new();
        let skipped = run.len().saturating_sub(PER_RUN);
        for entry in run.into_iter().skip(skipped) {
            if !entry.statement.trim().is_empty() {
                lines.extend(entry.line());
                self.add(entry);
            }
        }
        if let Some(file) = &self.file
            && !lines.is_empty()
        {
            let _lock = crate::workspace::lock(file);
            let _ = open(file, false).and_then(|mut f| f.write_all(lines.as_bytes()));
        }
    }

    /// The same statement of the same place is there once, where it ran last.
    fn add(&mut self, mut entry: Entry) {
        entry.statement = entry.statement.trim().to_owned();
        self.entries.retain(|e| {
            e.statement != entry.statement || (e.conn, &e.db) != (entry.conn, &entry.db)
        });
        self.entries.push(Arc::new(entry));
        let extra = self.entries.len().saturating_sub(ENTRIES);
        self.entries.drain(..extra);
    }

    /// Forgets the statements of these connections.
    pub fn clear(&mut self, conns: &[ConnId]) {
        self.refresh();
        self.entries.retain(|e| !conns.contains(&e.conn));
        self.write(conns);
    }

    /// Writes the file again, with what other windows added to it but without the statements
    /// of the `cleared` connections.
    fn write(&self, cleared: &[ConnId]) {
        let Some(file) = &self.file else {
            return;
        };
        let _lock = crate::workspace::lock(file);
        let (mut all, _) = Self::read(file);
        all.entries.retain(|e| !cleared.contains(&e.conn));
        all.take(self.entries.iter());
        let lines: String = all.entries.iter().filter_map(|e| e.line()).collect();
        // Through another file, for the history to survive a failure in the middle.
        let new = file.with_extension("new");
        let written = open(&new, true).and_then(|mut f| f.write_all(lines.as_bytes()));
        let _ = written.and_then(|()| std::fs::rename(&new, file));
    }
}

/// Opens a file only its owner can read.
fn open(path: &Path, replace: bool) -> std::io::Result<std::fs::File> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true);
    if replace {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Statements with every word of `search`, the latest first; of one connection or of all.
fn found<'a>(entries: &'a [Arc<Entry>], conn: Option<ConnId>, search: &str) -> Vec<&'a Entry> {
    let search = search.to_lowercase();
    let words: Vec<&str> = search.split_whitespace().collect();
    (entries.iter().rev())
        .filter(|e| conn.is_none_or(|c| c == e.conn))
        .filter(|e| {
            words.is_empty() || {
                let statement = e.statement.to_lowercase();
                words.iter().all(|w| statement.contains(w))
            }
        })
        .map(|e| &**e)
        .collect()
}

fn local(at: i64) -> DateTime<Local> {
    DateTime::from_timestamp_millis(at)
        .unwrap_or_default()
        .with_timezone(&Local)
}

/// The hour of today's statements, the day of the others.
fn when(at: i64, now: DateTime<Local>) -> String {
    let at = local(at);
    let format = if at.date_naive() == now.date_naive() {
        "%H:%M"
    } else {
        "%Y-%m-%d"
    };
    at.format(format).to_string()
}

/// What was done in the list.
#[derive(Debug, PartialEq)]
pub enum Picked {
    Insert(String),
    /// Forget the statements of a connection, or all of them.
    Clear(Option<ConnId>),
    Close,
}

/// The open list.
pub struct Popup {
    search: String,
    focus: bool,
    /// The row the keyboard is on.
    selected: usize,
    scroll: bool,
    all_connections: bool,
}

impl Popup {
    pub fn new() -> Self {
        Self {
            search: String::new(),
            focus: true,
            selected: 0,
            scroll: false,
            all_connections: false,
        }
    }

    /// Draws the list below the toolbar.
    pub fn show(
        &mut self,
        ui: &Ui,
        id: Id,
        anchor: egui::Pos2,
        entries: &[Arc<Entry>],
        conn: Option<ConnId>,
        connections: &[ConnSummary],
    ) -> Option<Picked> {
        let p = pal(ui);
        // A console without a connection has nothing of its own.
        let scope = conn.filter(|_| !self.all_connections);
        let list = found(entries, scope, &self.search);
        let mut picked = None;
        ui.input_mut(|i| {
            let count = list.len().max(1);
            for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, count - 1)] {
                while i.consume_key(Modifiers::NONE, key) {
                    self.selected = (self.selected + step) % count;
                    self.scroll = true;
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Enter)
                && let Some(entry) = list.get(self.selected)
            {
                picked = Some(Picked::Insert(entry.statement.clone()));
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                picked = Some(Picked::Close);
            }
        });
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.set_width(620.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr("Query History"))
                                    .font(theme::title(13.0))
                                    .color(p.text),
                            );
                            if conn.is_some() {
                                let right = egui::Layout::right_to_left(egui::Align::Center);
                                ui.with_layout(right, |ui| {
                                    let all = &mut self.all_connections;
                                    if theme::checkbox(ui, all, tr("All connections")).changed() {
                                        self.selected = 0;
                                    }
                                });
                            }
                        });
                        ui.add_space(4.0);
                        let search = ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text(RichText::new(tr("Filter queries")).color(p.disabled))
                                .margin(vec2(8.0, 4.0))
                                .desired_width(f32::INFINITY),
                        );
                        if std::mem::take(&mut self.focus) {
                            search.request_focus();
                        }
                        if search.changed() {
                            self.selected = 0;
                            self.scroll = true;
                        }
                        ui.add_space(4.0);
                        if list.is_empty() {
                            let msg = if self.search.trim().is_empty() {
                                tr("No queries executed yet")
                            } else {
                                tr("No matches")
                            };
                            ui.label(RichText::new(msg).color(p.muted));
                            return;
                        }
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if let Some(entry) = self.rows(ui, &list, scope.is_none(), connections) {
                            picked = Some(Picked::Insert(entry.statement.clone()));
                        }
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let link = |text| {
                                egui::Button::new(RichText::new(text).color(p.text)).frame(false)
                            };
                            ui.add_space(6.0);
                            if ui.add(link(tr("Copy all queries"))).clicked() {
                                let all: Vec<&str> =
                                    list.iter().rev().map(|e| e.statement.as_str()).collect();
                                ui.ctx().copy_text(all.join(";\n\n") + ";\n");
                            }
                            ui.add_space(12.0);
                            if ui.add(link(tr("Clear history"))).clicked() {
                                picked = Some(Picked::Clear(scope));
                            }
                        });
                    });
            });
        let area = area.response.rect;
        let outside = ui.input(|i| {
            i.pointer.any_pressed()
                && (i.pointer.interact_pos())
                    .is_some_and(|pos| !area.contains(pos) && pos.distance(anchor) > 30.0)
        });
        picked.or(outside.then_some(Picked::Close))
    }

    /// Returns the entry clicked.
    fn rows<'a>(
        &mut self,
        ui: &mut Ui,
        list: &[&'a Entry],
        with_connection: bool,
        connections: &[ConnSummary],
    ) -> Option<&'a Entry> {
        let name = |entry: &Entry| {
            (connections.iter().find(|c| c.id == entry.conn)).map_or("", |c| c.name.as_str())
        };
        let mut clicked = None;
        let now = Local::now();
        self.selected = self.selected.min(list.len() - 1);
        let mut area = egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .min_scrolled_height(LIST_H)
            .max_height(LIST_H);
        if std::mem::take(&mut self.scroll) {
            // The row may not be drawn yet: it goes to the middle.
            let middle = self.selected as f32 * ROW_H - (LIST_H - ROW_H) / 2.0;
            area = area.vertical_scroll_offset(middle.max(0.0));
        }
        area.show_rows(ui, ROW_H, list.len(), |ui, rows| {
            for i in rows {
                let entry = list[i];
                let mut place = String::new();
                if with_connection {
                    place = name(entry).to_owned();
                }
                let driver = (connections.iter().find(|c| c.id == entry.conn))
                    .map_or(Driver::Postgres, |c| c.driver);
                let row = self.row(ui, i, entry, &place, driver, now);
                if row.clicked() {
                    clicked = Some(entry);
                }
                row.on_hover_ui(|ui| details(ui, entry, name(entry)));
            }
        });
        clicked
    }

    fn row(
        &self,
        ui: &mut Ui,
        index: usize,
        entry: &Entry,
        place: &str,
        driver: Driver,
        now: DateTime<Local>,
    ) -> egui::Response {
        let p = pal(ui);
        let size = vec2(ui.available_width(), ROW_H);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        if index == self.selected {
            ui.painter().rect_filled(rect, 5.0, p.selection);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 5.0, p.row_hover);
        }
        let small = egui::FontId::proportional(theme::ui_px(11.5));
        let text = |x: f32, align, text: String, color| {
            let at = pos2(x, rect.center().y);
            ui.painter().text(at, align, text, small.clone(), color)
        };
        let time = if entry.failed { p.error } else { p.muted };
        text(
            rect.left() + 6.0,
            egui::Align2::LEFT_CENTER,
            when(entry.at, now),
            time,
        );
        let right = text(
            rect.right() - 6.0,
            egui::Align2::RIGHT_CENTER,
            place.into(),
            p.muted,
        );
        let area = Rect::from_x_y_ranges(
            rect.left() + 80.0..=right.left() - 8.0,
            rect.top()..=rect.bottom(),
        );
        // Only what may fit: a statement can be thousands of lines.
        let mut line = String::new();
        for word in entry.statement.split_whitespace() {
            if line.len() > 160 {
                break;
            }
            line.push_str(word);
            line.push(' ');
        }
        let line: String = line.trim_end().chars().take(200).collect();
        let job = crate::sql::highlight_for(&line, driver, p.dark, theme::mono(ui, 12.5));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let at = pos2(area.left(), rect.center().y - galley.size().y / 2.0);
        ui.painter()
            .with_clip_rect(area.intersect(ui.clip_rect()))
            .galley(at, galley, p.text);
        // Painted text: spelled out for screen readers (and UI tests).
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &entry.statement)
        });
        resp
    }
}

fn details(ui: &mut Ui, entry: &Entry, connection: &str) {
    let p = pal(ui);
    let at = local(entry.at).format("%Y-%m-%d %H:%M:%S");
    let elapsed = std::time::Duration::from_millis(entry.milliseconds);
    let place = match entry.db.as_deref() {
        Some(db) if !connection.is_empty() => format!("{connection} · {db}"),
        Some(db) => db.to_owned(),
        None => connection.to_owned(),
    };
    ui.label(RichText::new(format!("{at}   {place}")).color(p.muted));
    let time = results::format_duration(elapsed);
    if entry.failed {
        ui.label(RichText::new(trf("Failed after {time}", &[("time", &time)])).color(p.error));
    } else {
        ui.label(RichText::new(time).color(p.muted));
    }
    ui.add_space(4.0);
    let mut lines = entry.statement.lines();
    let mut start: String = lines.by_ref().take(20).collect::<Vec<_>>().join("\n");
    if lines.next().is_some() || start.len() > 2000 {
        start = start.chars().take(2000).collect::<String>() + "\n…";
    }
    ui.label(RichText::new(start).monospace());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(statement: &str, conn: ConnId) -> Entry {
        Entry {
            statement: statement.into(),
            conn,
            db: None,
            at: Local::now().timestamp_millis(),
            milliseconds: 12,
            failed: false,
            secret: false,
        }
    }

    fn statements(history: &QueryHistory) -> Vec<&str> {
        (history.entries.iter())
            .map(|e| e.statement.as_str())
            .collect()
    }

    fn file(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("datacraft-history-{}", std::process::id()));
        let _ = std::fs::remove_file(folder.join(name));
        folder.join(name)
    }

    #[test]
    fn statements_come_back_after_a_restart() {
        let file = file("restart.jsonl");
        let mut history = QueryHistory::load(file.clone());
        history.record(vec![
            entry(" SELECT 'ță'\n FROM a ", 1),
            entry("SELECT 2", 1),
        ]);
        history.record(vec![
            entry("SELECT 'ță'\n FROM a", 1),
            entry("SELECT 2", 2),
            entry("  ", 1),
        ]);
        let expected = ["SELECT 2", "SELECT 'ță'\n FROM a", "SELECT 2"];
        assert_eq!(statements(&history), expected);
        // A crash in the middle of a line.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        f.write_all(b"{\"statement\":\"SEL").unwrap();
        drop(f);
        let mut again = QueryHistory::load(file.clone());
        assert_eq!(again.entries, history.entries);

        again.clear(&[1]);
        assert_eq!(statements(&QueryHistory::load(file.clone())), ["SELECT 2"]);
        again.save_to(file.clone(), false);
        assert!(!file.exists());
        again.record(vec![entry("SELECT 3", 1)]);
        assert!(!file.exists());
        again.save_to(file.clone(), true);
        assert_eq!(QueryHistory::load(file).entries.len(), 2);
    }

    #[test]
    fn two_windows_share_the_history() {
        let file = file("shared.jsonl");
        let mut a = QueryHistory::load(file.clone());
        let mut b = QueryHistory::load(file.clone());
        let mut secret = entry("SET PASSWORD = 'x'", 1);
        secret.secret = true;
        a.record(vec![entry("SELECT 'a'", 1), secret]);
        b.record(vec![entry("SELECT 'b'", 2)]);
        a.refresh();
        assert_eq!(a.entries.len(), 3, "with the one that is in no file");
        a.clear(&[1]);
        b.refresh();
        assert_eq!(statements(&a), ["SELECT 'b'"]);
        assert_eq!(statements(&b), ["SELECT 'b'"]);
    }

    #[test]
    fn passwords_and_huge_statements_stay_in_memory() {
        let file = file("secrets.jsonl");
        let mut history = QueryHistory::load(file.clone());
        let mut secret = entry("CREATE USER a IDENTIFIED BY 'x'", 1);
        secret.secret = true;
        let huge = format!("INSERT INTO t VALUES ('{}')", "x".repeat(SAVED_BYTES));
        history.record(vec![secret, entry(&huge, 1), entry("SELECT 1", 1)]);
        assert_eq!(history.entries.len(), 3);
        history.write(&[]);
        assert_eq!(statements(&QueryHistory::load(file.clone())), ["SELECT 1"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn the_history_and_its_file_do_not_grow_forever() {
        let file = file("long.jsonl");
        let mut history = QueryHistory::load(file.clone());
        let script = (0..PER_RUN + 10).map(|i| entry(&format!("SELECT {i}"), 1));
        history.record(script.collect());
        assert_eq!(statements(&history)[0], "SELECT 10");
        assert_eq!(history.entries.len(), PER_RUN);
        let lines: String = (0..2 * ENTRIES + 1)
            .map(|i| entry(&format!("SELECT {i}"), 1).line().unwrap())
            .collect();
        std::fs::write(&file, lines).unwrap();
        assert_eq!(QueryHistory::load(file.clone()).entries.len(), ENTRIES);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().count(), ENTRIES);
    }

    #[test]
    fn search_takes_every_word_and_one_connection() {
        let mut history = QueryHistory::default();
        history.record(vec![
            entry("SELECT * FROM users WHERE id = 1", 1),
            entry("SELECT * FROM orders", 1),
            entry("DELETE FROM users", 2),
        ]);
        let found = |conn, search: &str| -> Vec<String> {
            (super::found(&history.entries, conn, search).iter())
                .map(|e| e.statement.clone())
                .collect()
        };
        assert_eq!(
            found(Some(1), ""),
            ["SELECT * FROM orders", "SELECT * FROM users WHERE id = 1"]
        );
        assert_eq!(
            found(None, " USERS from"),
            ["DELETE FROM users", "SELECT * FROM users WHERE id = 1"]
        );
        assert!(found(Some(2), "select").is_empty());
    }

    #[test]
    fn today_shows_the_hour_and_other_days_the_date() {
        let now = Local::now();
        assert!(when(now.timestamp_millis(), now).contains(':'));
        let before = now - chrono::Duration::days(2);
        assert_eq!(
            when(before.timestamp_millis(), now),
            before.format("%Y-%m-%d").to_string()
        );
    }
}
