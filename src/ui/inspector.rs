//! Shared, compact information pane for objects and table editors.
use crate::db::object_info::ObjectInfo;
use crate::i18n::tr;
use crate::ui::{
    icons::{self, Ico},
    theme::{self, pal},
};
use egui::{Rect, RichText, Ui, Vec2, vec2};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorMode {
    #[default]
    Information,
    Columns,
    Record,
}

pub fn tabs(ui: &mut Ui, mode: &mut InspectorMode, record: bool) {
    for (value, icon, label) in [
        (InspectorMode::Information, Ico::Info, tr("Information")),
        (
            InspectorMode::Columns,
            Ico::Column,
            if record { tr("Column") } else { tr("Columns") },
        ),
        (InspectorMode::Record, Ico::Record, tr("Record")),
    ] {
        if value == InspectorMode::Record && !record {
            continue;
        }
        if theme::icon_tab(ui, icon, label, *mode == value).clicked() {
            *mode = value;
        }
    }
}

/// The object's icon, large, on a tile of its own color.
fn hero(ui: &mut Ui, rect: Rect, icon: Ico) {
    let p = pal(ui);
    let tile = rect.shrink(4.0);
    let color = icons::own_color(icon, &p).unwrap_or(p.icon);
    ui.painter()
        .rect_filled(tile, 8.0, color.gamma_multiply(0.14));
    let icon_rect = Rect::from_center_size(tile.center(), Vec2::splat(32.0));
    icons::paint(ui.painter(), icon_rect, icon, color, &p, true);
}

pub fn header(ui: &mut Ui, name: &str, kind: &str, connection: &str, database: &str, icon: Ico) {
    let p = pal(ui);
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), egui::Sense::hover());
        hero(ui, rect, icon);
        ui.vertical(|ui| {
            ui.add(egui::Label::new(RichText::new(name).font(theme::title(13.0))).truncate())
                .on_hover_text(name);
            ui.label(RichText::new(kind).small().color(p.muted));
        });
    });
    ui.add_space(16.0);
    if !connection.is_empty() {
        ui.label(RichText::new(connection).small().color(p.muted));
    }
    if !database.is_empty() {
        ui.label(RichText::new(database).small().color(p.muted));
    }
    ui.add_space(18.0);
}

/// The space between a field's name and its value, and after the field.
const LABEL_GAP: f32 = 1.0;
pub const FIELD_GAP: f32 = 10.0;

/// A field and its value; fields without a value are left out.
pub fn property(ui: &mut Ui, label: &str, value: Option<&str>) {
    let Some(value) = value else { return };
    let p = pal(ui);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = LABEL_GAP;
        ui.label(
            RichText::new(label)
                .size(crate::ui::theme::ui_px(12.0))
                .color(p.muted),
        );
        ui.add(
            egui::Label::new(
                RichText::new(value)
                    .size(crate::ui::theme::ui_px(12.5))
                    .color(p.text),
            )
            .wrap(),
        );
    });
    ui.add_space(FIELD_GAP);
}

pub fn table_fields(ui: &mut Ui, info: Option<&ObjectInfo>) {
    let rows = info.and_then(|i| i.rows).map(|n| {
        if info.is_some_and(|i| i.rows_exact) {
            n.to_string()
        } else {
            format!("≈ {n}")
        }
    });
    let auto = info.and_then(|i| i.auto_increment).map(|n| n.to_string());
    let bytes = |n: Option<u64>| {
        n.map(|n| {
            if n >= 1_048_576 {
                format!("{:.2} MiB ({n})", n as f64 / 1_048_576.0)
            } else {
                format!("{:.2} KiB ({n})", n as f64 / 1024.0)
            }
        })
    };
    let data = bytes(info.and_then(|i| i.data_bytes));
    let index = bytes(info.and_then(|i| i.index_bytes));
    let max = bytes(info.and_then(|i| i.max_data_bytes));
    let free = bytes(info.and_then(|i| i.free_bytes));
    let average = bytes(info.and_then(|i| i.average_row_bytes));
    for (label, value) in [
        (tr("Rows"), rows.as_deref()),
        (tr("Engine"), info.and_then(|i| i.engine.as_deref())),
        (tr("Auto increment"), auto.as_deref()),
        (tr("Row format"), info.and_then(|i| i.row_format.as_deref())),
        (
            tr("Modified date"),
            info.and_then(|i| i.modified.as_deref()),
        ),
        (tr("Created date"), info.and_then(|i| i.created.as_deref())),
        (tr("Check time"), info.and_then(|i| i.checked.as_deref())),
        (tr("Index length"), index.as_deref()),
        (tr("Data length"), data.as_deref()),
        (tr("Max data length"), max.as_deref()),
        (tr("Data free"), free.as_deref()),
        (tr("Average row length"), average.as_deref()),
        (tr("Collation"), info.and_then(|i| i.collation.as_deref())),
        (
            tr("Create options"),
            info.and_then(|i| i.create_options.as_deref()),
        ),
        (tr("Comment"), info.and_then(|i| i.comment.as_deref())),
    ] {
        property(ui, label, value);
    }
}
