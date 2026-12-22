//! What changed in a text, on two sides: before on the left, now on the right. Only the changed
//! lines are shown, with a few around them.

use crate::i18n::trf;
use crate::ui::theme::{self, pal};
use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use similar::{ChangeTag, DiffOp, TextDiff};
use std::ops::Range;
use std::time::Duration;

/// Lines shown around a change.
const AROUND: usize = 3;
/// Longer texts are not colored as SQL.
const COLORED: usize = 1024 * 1024;
/// Longer lines are cut, and not compared word by word.
const LONG: usize = 2000;

/// A line of one side.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    number: usize,
    /// Where it is in the text, without the line's end.
    at: Range<usize>,
    /// The changed parts of a line that is on both sides, from its start.
    parts: Vec<Range<usize>>,
}

#[derive(Debug, PartialEq)]
enum Row {
    /// Lines that are the same and not shown.
    Same(usize),
    Lines {
        before: Option<Line>,
        now: Option<Line>,
        changed: bool,
    },
}

#[derive(Default)]
pub struct Diff {
    before: String,
    now: String,
    rows: Vec<Row>,
    pub added: usize,
    pub removed: usize,
    /// The longest line, in characters.
    longest: usize,
    /// The colors of both sides, and what they were made for.
    colors: Option<((bool, u64, bool), [LayoutJob; 2])>,
    scrolled: f32,
}

/// Where the lines are, without their ends.
fn lines(text: &str) -> Vec<Range<usize>> {
    let mut at = 0;
    let lines = text.split_inclusive('\n').map(|line| {
        let start = at;
        at += line.len();
        start..start + line.trim_end_matches('\n').len()
    });
    lines.collect()
}

/// The parts of two lines that differ, if they are the same line changed.
fn parts(before: &str, now: &str) -> [Vec<Range<usize>>; 2] {
    let mut parts = [Vec::new(), Vec::new()];
    if before.len() > LONG || now.len() > LONG {
        return parts;
    }
    let diff = TextDiff::from_words(before, now);
    if diff.ratio() < 0.4 {
        return parts;
    }
    let mut at = [0, 0];
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        let side = match change.tag() {
            ChangeTag::Equal => {
                at = [at[0] + len, at[1] + len];
                continue;
            }
            ChangeTag::Delete => 0,
            ChangeTag::Insert => 1,
        };
        let range = at[side]..at[side] + len;
        at[side] = range.end;
        match parts[side].last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => parts[side].push(range),
        }
    }
    parts
}

impl Diff {
    /// Compares two texts. It may take long: not for the thread that paints.
    pub fn new(before: &str, now: &str) -> Self {
        // Git may keep other line ends than the ones on the disk.
        let mut new = Self {
            before: before.replace("\r\n", "\n"),
            now: now.replace("\r\n", "\n"),
            ..Default::default()
        };
        let (left, right) = (lines(&new.before), lines(&new.now));
        let mut config = TextDiff::configure();
        config.timeout(Duration::from_secs(2));
        let diff = config.diff_lines(&*new.before, &*new.now);
        let (old, now) = (&new.before, &new.now);
        let line = |lines: &[Range<usize>], i: usize| Line {
            number: i + 1,
            at: lines[i].clone(),
            parts: Vec::new(),
        };
        let mut rows = Vec::new();
        let mut shown = 0;
        for group in diff.grouped_ops(AROUND) {
            for op in group {
                let (b, n) = (op.old_range(), op.new_range());
                if b.start > shown {
                    rows.push(Row::Same(b.start - shown));
                }
                shown = b.end;
                let changed = !matches!(op, DiffOp::Equal { .. });
                if changed {
                    new.removed += b.len();
                    new.added += n.len();
                }
                for i in 0..b.len().max(n.len()) {
                    let mut before = (i < b.len()).then(|| line(&left, b.start + i));
                    let mut after = (i < n.len()).then(|| line(&right, n.start + i));
                    if changed && let (Some(b), Some(n)) = (&mut before, &mut after) {
                        [b.parts, n.parts] = parts(&old[b.at.clone()], &now[n.at.clone()]);
                    }
                    rows.push(Row::Lines {
                        before,
                        now: after,
                        changed,
                    });
                }
            }
        }
        if !rows.is_empty() && shown < left.len() {
            rows.push(Row::Same(left.len() - shown));
        }
        new.longest = (rows.iter())
            .map(|row| match row {
                Row::Same(_) => 0,
                Row::Lines { before, now: n, .. } => {
                    let len = |text: &str, line: &Option<Line>| {
                        let line = line.as_ref();
                        line.map_or(0, |l| text[l.at.clone()].chars().take(LONG).count())
                    };
                    len(old, before).max(len(now, n))
                }
            })
            .max()
            .unwrap_or(0);
        new.rows = rows;
        new
    }

    /// Nothing but the line ends differs.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn color(&mut self, dark: bool, sql: bool, font: &FontId) {
        let key = (dark, theme::revision(), sql);
        if self.colors.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let text = theme::palette(dark).text;
        let colored = [&self.before, &self.now].map(|t| {
            if sql && t.len() <= COLORED {
                crate::sql::highlight(t, dark, font.clone())
            } else {
                let format = TextFormat::simple(font.clone(), text);
                LayoutJob::single_section(t.clone(), format)
            }
        });
        self.colors = Some((key, colored));
    }

    /// Shows it in all the space there is. `sql`: colored as SQL.
    pub fn show(&mut self, ui: &mut Ui, sql: bool) {
        let p = pal(ui);
        let font = FontId::monospace(12.5);
        self.color(p.dark, sql, &font);
        let height = 19.0;
        let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let digits = (self.before.lines().count()).max(self.now.lines().count());
        let gutter = digit * digits.max(100).to_string().len() as f32 + 16.0;
        let area = ui.available_rect_before_wrap();
        let half = (area.width() / 2.0).floor();
        let widest = self.longest as f32 * digit + 24.0;
        let hidden = (widest - (half - gutter)).max(0.0);
        let bar = if hidden > 0.0 { 12.0 } else { 0.0 };
        if ui.rect_contains_pointer(area) {
            self.scrolled -= ui.input(|i| i.smooth_scroll_delta().x);
        }
        self.scrolled = self.scrolled.clamp(0.0, hidden);
        let Some((_, colors)) = &self.colors else {
            return;
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = egui::ScrollArea::vertical()
            .id_salt("diff")
            .auto_shrink([false, false])
            .max_height(area.height() - bar);
        rows.show_rows(ui, height, self.rows.len(), |ui, range| {
            for row in &self.rows[range] {
                let size = vec2(area.width(), height);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let (before, now, changed) = match row {
                    Row::Same(count) => {
                        ui.painter().rect_filled(rect, 0.0, p.header_bg);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            trf("{count} unchanged lines", &[("count", count)]),
                            FontId::proportional(theme::ui_px(12.0)),
                            p.muted,
                        );
                        continue;
                    }
                    Row::Lines {
                        before,
                        now,
                        changed,
                    } => (before, now, *changed),
                };
                let fills = [p.row_deleted, p.row_added];
                for (side, line) in [before, now].into_iter().enumerate() {
                    let left = rect.left() + half * side as f32;
                    let rect = Rect::from_min_size(pos2(left, rect.top()), vec2(half, height));
                    let painter = ui.painter_at(rect);
                    let Some(line) = line else {
                        // Nothing here: it is only on the other side.
                        painter.rect_filled(rect, 0.0, p.header_bg);
                        continue;
                    };
                    if changed {
                        painter.rect_filled(rect, 0.0, fills[side]);
                    }
                    painter.text(
                        pos2(left + gutter - 10.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        line.number,
                        font.clone(),
                        p.gutter_fg,
                    );
                    let text = Rect::from_min_max(pos2(left + gutter, rect.top()), rect.max);
                    let painter = ui.painter_at(text);
                    let job = cut(&colors[side], &line.at);
                    let galley = painter.layout_job(job);
                    let at = pos2(
                        text.left() - self.scrolled,
                        rect.center().y - galley.size().y / 2.0,
                    );
                    let mark = if side == 0 { p.error } else { p.ok }.gamma_multiply(0.28);
                    for part in &line.parts {
                        let string = &galley.job.text;
                        let x = |byte: usize| {
                            let chars = string.get(..byte).unwrap_or(string).chars().count();
                            let cursor = egui::text::CCursor::new(chars);
                            at.x + galley.pos_from_cursor(cursor).left()
                        };
                        let part = Rect::from_x_y_ranges(
                            x(part.start)..=x(part.end),
                            rect.y_range().shrink(1.0),
                        );
                        painter.rect_filled(part, 2.0, mark);
                    }
                    painter.galley(at, galley, p.text);
                }
                let line = egui::Stroke::new(1.0, p.separator);
                ui.painter().vline(rect.left() + half, rect.y_range(), line);
            }
        });
        if hidden > 0.0 {
            // One bar for both sides.
            let scroll = egui::ScrollArea::horizontal()
                .id_salt("diff_across")
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .horizontal_scroll_offset(self.scrolled);
            let shown = scroll.show(ui, |ui| {
                ui.allocate_space(vec2(area.width() + hidden, 1.0));
            });
            self.scrolled = shown.state.offset.x;
        }
    }
}

/// A line out of a colored text.
fn cut(job: &LayoutJob, at: &Range<usize>) -> LayoutJob {
    let mut line = LayoutJob::default();
    line.wrap.max_width = f32::INFINITY;
    let mut end = at.end.min(at.start + LONG);
    while !job.text.is_char_boundary(end) {
        end -= 1;
    }
    let first = (job.sections).partition_point(|s| s.byte_range.end.0 <= at.start);
    for section in &job.sections[first..] {
        let range = section.byte_range.start.0.max(at.start)..section.byte_range.end.0.min(end);
        if range.is_empty() {
            break;
        }
        line.append(&job.text[range], 0.0, section.format.clone());
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sides as text, with the changed parts between brackets.
    fn shown(diff: &Diff) -> Vec<String> {
        let line = |text: &str, line: &Option<Line>| {
            let Some(line) = line else {
                return "-".to_owned();
            };
            let mut shown = text[line.at.clone()].to_owned();
            for part in line.parts.iter().rev() {
                shown.insert(part.end, ']');
                shown.insert(part.start, '[');
            }
            format!("{} {shown}", line.number)
        };
        (diff.rows.iter())
            .map(|row| match row {
                Row::Same(count) => format!("..{count}"),
                Row::Lines {
                    before,
                    now,
                    changed,
                } => {
                    let sides = [line(&diff.before, before), line(&diff.now, now)];
                    format!("{}{}", if *changed { "!" } else { " " }, sides.join(" | "))
                }
            })
            .collect()
    }

    #[test]
    fn changed_lines_are_side_by_side() {
        let before: Vec<String> = (1..=20).map(|i| format!("line {i}")).collect();
        let mut now = before.clone();
        now[9] = "line ten".into();
        now.insert(10, "ț new".into());
        let diff = Diff::new(&before.join("\r\n"), &now.join("\n"));
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(
            shown(&diff),
            [
                "..6",
                " 7 line 7 | 7 line 7",
                " 8 line 8 | 8 line 8",
                " 9 line 9 | 9 line 9",
                "!10 line [10] | 10 line [ten]",
                "!- | 11 ț new",
                " 11 line 11 | 12 line 11",
                " 12 line 12 | 13 line 12",
                " 13 line 13 | 14 line 13",
                "..7",
            ]
        );
        assert!(Diff::new("a\r\nb", "a\nb").is_empty());
        assert_eq!(shown(&Diff::new("", "a\n")), ["!- | 1 a"]);
        assert_eq!(shown(&Diff::new("a\n", "")), ["!1 a | -"]);
        assert_eq!(shown(&Diff::new("a", "a\n")), ["!1 a | 1 a"]);
    }

    #[test]
    fn a_line_keeps_the_colors_of_the_text() {
        let text = "SELECT 1 /* a\nțb */ FROM t";
        let job = crate::sql::highlight(text, true, FontId::monospace(12.0));
        let line = cut(&job, &lines(text)[1]);
        assert_eq!(line.text, "țb */ FROM t");
        let comment = crate::ui::theme::syntax(true).comment;
        assert_eq!(line.sections[0].format.color, comment);
    }
}
