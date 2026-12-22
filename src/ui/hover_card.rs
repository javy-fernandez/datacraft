//! What the SQL editor shows for the database object under the pointer.

use super::console::DdlSource;
use super::explorer::TableRef;
use super::icons::{self, Ico};
use super::theme;
use crate::i18n::{tr, trf};
use egui::{FontId, Rect, RichText, Sense, Ui, pos2, vec2};

/// Columns listed for a table.
const COLUMNS: usize = 15;
const WIDTH: f32 = 420.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub data_type: String,
    pub icon: Ico,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub icon: Ico,
    pub title: String,
    /// Facts in short: a column's type, a table's rows and engine.
    pub facts: Vec<String>,
    /// Further lines: an icon and a text.
    pub lines: Vec<(Ico, String)>,
    pub comment: String,
    pub columns: Vec<Column>,
    pub table: Option<TableRef>,
    pub ddl: Option<DdlSource>,
}

impl Card {
    pub fn new(icon: Ico, title: impl Into<String>) -> Self {
        Self {
            icon,
            title: title.into(),
            facts: Vec::new(),
            lines: Vec::new(),
            comment: String::new(),
            columns: Vec::new(),
            table: None,
            ddl: None,
        }
    }
}

pub enum Click {
    Ddl(DdlSource),
    Open(TableRef),
}

/// Shows the cards under `word`, or above when there is no room, given the space they took on
/// the last frame. Returns the space taken and what was clicked.
pub fn show(
    ui: &Ui,
    id: egui::Id,
    cards: &[Card],
    word: Rect,
    last: Option<Rect>,
) -> (Rect, Option<Click>) {
    let mut click = None;
    let screen = ui.ctx().content_rect();
    let above = last.is_some_and(|r| {
        word.bottom() + r.height() + 6.0 > screen.bottom() && word.top() - r.height() > screen.top()
    });
    let (pivot, at) = if above {
        (egui::Align2::LEFT_BOTTOM, word.left_top() - vec2(0.0, 2.0))
    } else {
        (egui::Align2::LEFT_TOP, word.left_bottom() + vec2(0.0, 2.0))
    };
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .pivot(pivot)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_max_width(WIDTH);
                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                    for (i, card) in cards.iter().enumerate() {
                        if i > 0 {
                            ui.separator();
                        }
                        if let Some(clicked) = show_card(ui, card) {
                            click = Some(clicked);
                        }
                    }
                });
        });
    (area.response.rect, click)
}

fn icon(ui: &mut Ui, ico: Ico) {
    let p = theme::pal(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
        ico,
        p.text_muted,
        &p,
        true,
    );
}

fn show_card(ui: &mut Ui, card: &Card) -> Option<Click> {
    let p = theme::pal(ui);
    ui.horizontal(|ui| {
        icon(ui, card.icon);
        let title = RichText::new(&card.title).font(theme::title(13.5));
        ui.add(egui::Label::new(title.color(p.text)).truncate());
    });
    if !card.facts.is_empty() {
        let facts = RichText::new(card.facts.join("  ·  ")).color(p.text_muted);
        ui.add(egui::Label::new(facts).wrap());
    }
    for (ico, text) in &card.lines {
        ui.horizontal(|ui| {
            icon(ui, *ico);
            ui.add(egui::Label::new(RichText::new(text).color(p.text)).truncate());
        });
    }
    if !card.comment.is_empty() {
        let short: String = card.comment.chars().take(400).collect();
        ui.add(egui::Label::new(RichText::new(short).color(p.text)).wrap());
    }
    if !card.columns.is_empty() {
        ui.add_space(2.0);
        columns(ui, &card.columns);
    }
    let mut click = None;
    if card.ddl.is_some() || card.table.is_some() {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // The icon in line with those above; a button starts with a margin.
            ui.add_space(-7.0);
            let font = FontId::proportional(theme::ui_px(12.5));
            if let Some(source) = &card.ddl
                && theme::flat_button(ui, Some(Ico::Ddl), "DDL", font.clone(), false, true)
                    .clicked()
            {
                click = Some(Click::Ddl(source.clone()));
            }
            if let Some(table) = &card.table
                && theme::flat_button(ui, Some(Ico::Table), tr("Open table"), font, false, true)
                    .clicked()
            {
                click = Some(Click::Open(table.clone()));
            }
        });
    }
    click
}

/// Names and types, aligned.
fn columns(ui: &mut Ui, columns: &[Column]) {
    let p = theme::pal(ui);
    let font = FontId::monospace(12.5);
    let row = 20.0;
    let shown = &columns[..columns.len().min(COLUMNS)];
    let layout = |ui: &Ui, text: &str, width: f32, color| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.to_owned(), font.clone(), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let names: Vec<_> = (shown.iter())
        .map(|c| layout(ui, &c.name, 200.0, p.text))
        .collect();
    let name_w = names.iter().map(|g| g.size().x).fold(0.0, f32::max);
    for (column, name) in shown.iter().zip(names) {
        let types_w = WIDTH - 24.0 - name_w - 20.0;
        let data_type = layout(ui, &column.data_type, types_w, p.text_muted);
        let size = vec2(24.0 + name_w + 20.0 + data_type.size().x, row);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &column.name));
        let y = rect.center().y;
        let at = Rect::from_center_size(pos2(rect.left() + 8.0, y), vec2(14.0, 14.0));
        icons::paint(ui.painter(), at, column.icon, p.text_muted, &p, true);
        let mut x = rect.left() + 24.0;
        for galley in [name, data_type] {
            let top = y - galley.size().y / 2.0;
            ui.painter().galley(pos2(x, top), galley, p.text);
            x += name_w + 20.0;
        }
    }
    if columns.len() > shown.len() {
        let n = (columns.len() - shown.len()).to_string();
        let more = trf("…and {n} more", &[("n", &n)]);
        ui.label(RichText::new(more).color(p.text_muted));
    }
}
