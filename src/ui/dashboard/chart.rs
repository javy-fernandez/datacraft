//! Charts painted directly: bars, lines, areas and pies, with a read-out on hover.

use crate::dashboard::{ChartData, ChartKind, group_digits, nice_ticks, pie_slices, short_number};
use crate::i18n::{tr, trf};
use crate::ui::theme::{self, Palette};
use egui::epaint::{CornerRadius, Mesh, PathShape, PathStroke};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};

/// Categorical colors in their fixed order: light and dark steps of the same eight hues.
const LIGHT: [u32; 8] = [
    0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647,
];
const DARK: [u32; 8] = [
    0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263,
];
/// More series would need repeated colors: the rest are left out, with a note.
pub const MAX_SERIES: usize = LIGHT.len();

pub fn series_color(i: usize, dark: bool) -> Color32 {
    let hex = if dark { DARK } else { LIGHT }[i.min(MAX_SERIES - 1)];
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn font(size: f32) -> FontId {
    FontId::proportional(theme::ui_px(size))
}

/// A value as the read-out shows it: whole numbers without decimals, others with two.
fn value_text(v: f64) -> String {
    let text = if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    };
    group_digits(&text)
}

/// `text` cut to `width` points with an ellipsis.
fn fit(ui: &Ui, text: &str, width: f32, size: f32) -> String {
    let measure = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_string(), font(size), Color32::WHITE)
            .size()
            .x
    };
    if measure(text) <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        let candidate: String = chars[..n].iter().collect::<String>() + "…";
        if measure(&candidate) <= width {
            return candidate;
        }
        n -= 1;
    }
    String::new()
}

/// Draws `data` as `kind` in the space left in `ui`.
pub fn show(ui: &mut Ui, data: &ChartData, kind: ChartKind, p: &Palette) {
    let rect = ui.available_rect_before_wrap();
    if rect.width() < 40.0 || rect.height() < 40.0 {
        return;
    }
    if data.labels.is_empty() {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr("The query returned no rows"),
            font(12.0),
            p.muted,
        );
        ui.allocate_rect(rect, Sense::hover());
        return;
    }
    if kind == ChartKind::Pie {
        pie(ui, rect, data, p);
    } else {
        cartesian(ui, rect, data, kind, p);
    }
}

/// The legend row: a swatch and the name of each series. Returns its height.
fn legend(ui: &Ui, rect: Rect, names: &[&str], p: &Palette) -> f32 {
    let painter = ui.painter_at(rect);
    let mut x = rect.left();
    let y = rect.top() + 8.0;
    for (i, name) in names.iter().enumerate() {
        let galley = painter.layout_no_wrap(name.to_string(), font(11.0), p.text_muted);
        if x + 14.0 + galley.size().x > rect.right() && x > rect.left() {
            break;
        }
        painter.rect_filled(
            Rect::from_center_size(pos2(x + 5.0, y), vec2(10.0, 10.0)),
            2.0,
            series_color(i, p.dark),
        );
        painter.galley(
            pos2(x + 14.0, y - galley.size().y / 2.0),
            galley.clone(),
            p.text_muted,
        );
        x += 14.0 + galley.size().x + 14.0;
    }
    18.0
}

fn cartesian(ui: &mut Ui, rect: Rect, data: &ChartData, kind: ChartKind, p: &Palette) {
    let series: Vec<_> = data.series.iter().take(MAX_SERIES).collect();
    let mut top = rect.top();
    if series.len() > 1 {
        let names: Vec<&str> = series.iter().map(|s| s.name.as_str()).collect();
        top += legend(ui, rect, &names, p) + 4.0;
    }
    if data.series.len() > MAX_SERIES {
        ui.painter().text(
            pos2(rect.right(), rect.bottom()),
            Align2::RIGHT_BOTTOM,
            trf("First {n} value columns shown", &[("n", &MAX_SERIES)]),
            font(10.0),
            p.muted,
        );
    }
    let values = series.iter().flat_map(|s| s.values.iter().flatten());
    let (lo, hi) = values.fold((0.0_f64, 0.0_f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let ticks = nice_ticks(lo, hi, 4);
    let (Some(&y0), Some(&y1)) = (ticks.first(), ticks.last()) else {
        return;
    };
    let tick_labels: Vec<String> = ticks.iter().map(|t| short_number(*t)).collect();
    let label_w = tick_labels
        .iter()
        .map(|t| {
            ui.painter()
                .layout_no_wrap(t.clone(), font(10.0), p.muted)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let bottom_pad = 18.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + label_w + 8.0, top + 4.0),
        pos2(rect.right() - 4.0, rect.bottom() - bottom_pad),
    );
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }
    let resp = ui.allocate_rect(rect, Sense::hover());
    let painter = ui.painter_at(rect);
    let to_y = |v: f64| {
        let t = ((v - y0) / (y1 - y0)) as f32;
        plot.bottom() - t * plot.height()
    };
    // Recessive grid and labels.
    for (t, label) in ticks.iter().zip(&tick_labels) {
        let y = to_y(*t);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, p.grid));
        painter.text(
            pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            label,
            font(10.0),
            p.muted,
        );
    }
    let zero = to_y(0.0);
    painter.hline(plot.x_range(), zero, Stroke::new(1.0, p.control_border));

    let n = data.labels.len();
    let slot = plot.width() / n as f32;
    let center = |i: usize| plot.left() + slot * (i as f32 + 0.5);
    let hovered = resp
        .hover_pos()
        .filter(|pos| plot.x_range().contains(pos.x) && pos.y <= plot.bottom() + bottom_pad)
        .map(|pos| (((pos.x - plot.left()) / slot) as usize).min(n - 1));

    if let Some(i) = hovered {
        if kind == ChartKind::Bar {
            painter.rect_filled(
                Rect::from_x_y_ranges(
                    center(i) - slot / 2.0..=center(i) + slot / 2.0,
                    plot.y_range(),
                ),
                0.0,
                p.row_hover,
            );
        } else {
            painter.vline(
                center(i),
                plot.y_range(),
                Stroke::new(1.0, p.control_border),
            );
        }
    }

    // Category labels, thinned so they never overlap.
    let widest = data
        .labels
        .iter()
        .take(200)
        .map(|l| {
            painter
                .layout_no_wrap(l.clone(), font(10.0), p.muted)
                .size()
                .x
        })
        .fold(0.0, f32::max)
        .min(120.0);
    let every = ((widest + 10.0) / slot).ceil().max(1.0) as usize;
    let room = slot * every as f32 - 6.0;
    for i in (0..n).step_by(every) {
        painter.text(
            pos2(center(i), plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            fit(ui, &data.labels[i], room, 10.0),
            font(10.0),
            p.muted,
        );
    }

    match kind {
        ChartKind::Bar => {
            let group = slot * 0.72;
            let gap = if series.len() > 1 { 2.0 } else { 0.0 };
            let bar = ((group - gap * (series.len() - 1) as f32) / series.len() as f32).max(1.0);
            let radius = (bar / 2.0).min(4.0) as u8;
            for (s, line) in series.iter().enumerate() {
                let color = series_color(s, p.dark);
                for (i, v) in line.values.iter().enumerate() {
                    let Some(v) = v else { continue };
                    let left = center(i) - group / 2.0 + s as f32 * (bar + gap);
                    let y = to_y(*v);
                    let r = Rect::from_x_y_ranges(left..=left + bar, y.min(zero)..=y.max(zero));
                    // Rounded at the data end, square on the baseline.
                    let corners = if *v >= 0.0 {
                        CornerRadius {
                            nw: radius,
                            ne: radius,
                            sw: 0,
                            se: 0,
                        }
                    } else {
                        CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: radius,
                            se: radius,
                        }
                    };
                    painter.rect_filled(r, corners, color);
                }
            }
        }
        ChartKind::Line | ChartKind::Area => {
            for (s, line) in series.iter().enumerate() {
                let color = series_color(s, p.dark);
                // A missing value breaks the line.
                let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
                for (i, v) in line.values.iter().enumerate() {
                    match v {
                        Some(v) => runs
                            .last_mut()
                            .expect("runs starts with one")
                            .push(pos2(center(i), to_y(*v))),
                        None => runs.push(Vec::new()),
                    }
                }
                for run in runs.iter().filter(|r| !r.is_empty()) {
                    if kind == ChartKind::Area && run.len() > 1 {
                        let fill = color.gamma_multiply(0.22);
                        let mut mesh = Mesh::default();
                        for w in run.windows(2) {
                            let base = mesh.vertices.len() as u32;
                            mesh.colored_vertex(w[0], fill);
                            mesh.colored_vertex(w[1], fill);
                            mesh.colored_vertex(pos2(w[1].x, zero), fill);
                            mesh.colored_vertex(pos2(w[0].x, zero), fill);
                            mesh.add_triangle(base, base + 1, base + 2);
                            mesh.add_triangle(base, base + 2, base + 3);
                        }
                        painter.add(Shape::mesh(mesh));
                    }
                    if run.len() == 1 {
                        painter.circle_filled(run[0], 2.5, color);
                    } else {
                        painter.add(PathShape::line(run.clone(), PathStroke::new(2.0, color)));
                    }
                }
                if let Some(i) = hovered
                    && let Some(Some(v)) = line.values.get(i)
                {
                    let at = pos2(center(i), to_y(*v));
                    painter.circle(at, 4.0, color, Stroke::new(2.0, p.island_bg));
                }
            }
        }
        ChartKind::Pie => {}
    }

    if let Some(i) = hovered {
        resp.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(&data.labels[i]).strong());
            for (s, line) in series.iter().enumerate() {
                let value = line.values[i]
                    .map(value_text)
                    .unwrap_or_else(|| "NULL".into());
                read_out_row(ui, series_color(s, p.dark), &line.name, &value);
            }
        });
    }
}

fn read_out_row(ui: &mut Ui, color: Color32, name: &str, value: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().rect_filled(r, 2.0, color);
        ui.label(name);
        ui.label(RichText::new(value).strong());
    });
}

fn pie(ui: &mut Ui, rect: Rect, data: &ChartData, p: &Palette) {
    let slices = pie_slices(data, tr("Other"));
    let total: f64 = slices.iter().map(|(_, v)| v).sum();
    let resp = ui.allocate_rect(rect, Sense::hover());
    let painter = ui.painter_at(rect);
    if slices.is_empty() || total <= 0.0 {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr("No positive values to draw"),
            font(12.0),
            p.muted,
        );
        return;
    }
    // The legend goes on the right when there is room, else under the pie.
    let row_h = 20.0;
    let side = rect.width() > rect.height() * 1.25;
    let legend_w = if side {
        (rect.width() * 0.42).min(240.0)
    } else {
        0.0
    };
    let legend_h = if side {
        0.0
    } else {
        (slices.len() as f32 * row_h).min(rect.height() * 0.45)
    };
    let area = Rect::from_min_max(
        rect.min,
        pos2(rect.right() - legend_w, rect.bottom() - legend_h),
    );
    let radius = (area.width().min(area.height()) / 2.0 - 4.0).max(10.0);
    let c = area.center();
    let tau = std::f32::consts::TAU;
    let mut start = -tau / 4.0;
    let mut angles = Vec::with_capacity(slices.len());
    for (i, (_, v)) in slices.iter().enumerate() {
        let sweep = (*v / total) as f32 * tau;
        let color = series_color(i, p.dark);
        let steps = ((sweep / tau) * 96.0).ceil().max(2.0) as usize;
        let mut mesh = Mesh::default();
        mesh.colored_vertex(c, color);
        for k in 0..=steps {
            let a = start + sweep * k as f32 / steps as f32;
            mesh.colored_vertex(c + radius * vec2(a.cos(), a.sin()), color);
        }
        for k in 1..=steps as u32 {
            mesh.add_triangle(0, k, k + 1);
        }
        painter.add(Shape::mesh(mesh));
        angles.push((start, start + sweep));
        start += sweep;
    }
    // A surface-colored gap between the slices.
    if slices.len() > 1 {
        for (a, _) in &angles {
            painter.line_segment(
                [c, c + radius * vec2(a.cos(), a.sin())],
                Stroke::new(2.0, p.island_bg),
            );
        }
    }
    let percent = |v: f64| format!("{:.1}%", v / total * 100.0);
    let (legend_left, legend_right, mut y) = if side {
        (
            rect.right() - legend_w + 8.0,
            rect.right() - 4.0,
            rect.top() + (rect.height() - slices.len() as f32 * row_h).max(0.0) / 2.0,
        )
    } else {
        (
            rect.left() + 4.0,
            rect.right() - 4.0,
            rect.bottom() - legend_h,
        )
    };
    for (i, (label, v)) in slices.iter().enumerate() {
        if y + row_h - 2.0 > rect.bottom() {
            break;
        }
        painter.rect_filled(
            Rect::from_min_size(pos2(legend_left, y + 4.0), vec2(10.0, 10.0)),
            2.0,
            series_color(i, p.dark),
        );
        let pct = percent(*v);
        let pct_w = painter
            .layout_no_wrap(pct.clone(), font(11.0), p.text)
            .size()
            .x;
        painter.text(
            pos2(legend_right, y + 9.0),
            Align2::RIGHT_CENTER,
            &pct,
            font(11.0),
            p.text,
        );
        let room = legend_right - pct_w - 8.0 - (legend_left + 16.0);
        painter.text(
            pos2(legend_left + 16.0, y + 9.0),
            Align2::LEFT_CENTER,
            fit(ui, label, room.max(0.0), 11.0),
            font(11.0),
            p.text_muted,
        );
        y += row_h;
    }
    if let Some(pos) = resp.hover_pos()
        && (pos - c).length() <= radius
    {
        let mut a = (pos - c).angle();
        if a < -tau / 4.0 {
            a += tau;
        }
        if let Some(i) = angles.iter().position(|(s, e)| a >= *s && a < *e) {
            let (label, v) = &slices[i];
            let color = series_color(i, p.dark);
            resp.on_hover_ui_at_pointer(|ui| {
                read_out_row(
                    ui,
                    color,
                    label,
                    &format!("{} ({})", value_text(*v), percent(*v)),
                );
            });
        }
    }
}
