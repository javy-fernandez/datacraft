//! Dashboards: widgets fed by read-only queries, laid out on a grid of [`COLUMNS`] columns.
//!
//! Saved in `dashboards.json`, next to `connections.json`. A dashboard can be exported to a
//! JSON file and imported on another machine: connections travel by name, and queries from
//! saved consoles are copied into the file.

use crate::db::{Cell, Driver};
use crate::i18n::{tr, trf};
use crate::worker::ConnId;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Width of the grid, in cells.
pub const COLUMNS: u32 = 12;
/// Rows a widget can't go below (and the smallest width).
pub const MIN_W: u32 = 2;
pub const MIN_H: u32 = 2;
/// Tallest widget, in rows.
pub const MAX_H: u32 = 24;
/// Most slices a pie shows; the rest are summed into one.
pub const PIE_SLICES: usize = 8;

/// The auto-refresh choices, in seconds (0 = off).
pub const REFRESH_CHOICES: [u64; 6] = [0, 30, 60, 300, 900, 3600];

const FILE_FORMAT: &str = "datacraft-dashboard";
const FILE_VERSION: u32 = 1;

/// Where a widget sits, in grid cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            w: 4,
            h: 3,
        }
    }
}

impl Place {
    fn overlaps(&self, other: &Place) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    /// Kept inside the grid and within the size limits.
    pub fn clamped(self) -> Place {
        let w = self.w.clamp(MIN_W, COLUMNS);
        Place {
            x: self.x.min(COLUMNS - w),
            y: self.y,
            w,
            h: self.h.clamp(MIN_H, MAX_H),
        }
    }

    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

/// Puts the widgets back on the grid after `fixed` moved or changed size: nothing overlaps,
/// and every widget rises as high as the ones above it allow. `fixed` is placed first, so the
/// others make room for it.
pub fn settle(places: &mut [Place], fixed: Option<usize>) {
    for p in places.iter_mut() {
        *p = p.clamped();
    }
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|&i| (Some(i) != fixed, places[i].y, places[i].x));
    let mut placed: Vec<Place> = Vec::with_capacity(places.len());
    for i in order {
        let mut p = places[i];
        if Some(i) != fixed {
            p.y = 0;
        }
        while placed.iter().any(|q| q.overlaps(&p)) {
            p.y += 1;
        }
        placed.push(p);
        places[i] = p;
    }
    // The moved widget may have left a gap above itself.
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|&i| (places[i].y, places[i].x));
    let mut placed: Vec<Place> = Vec::with_capacity(places.len());
    for i in order {
        let mut p = places[i];
        while p.y > 0 && {
            let up = Place { y: p.y - 1, ..p };
            !placed.iter().any(|q| q.overlaps(&up))
        } {
            p.y -= 1;
        }
        placed.push(p);
        places[i] = p;
    }
}

/// The first free spot of `w` × `h` cells, scanning rows from the top.
pub fn free_place(places: &[Place], w: u32, h: u32) -> Place {
    let w = w.clamp(MIN_W, COLUMNS);
    let mut y = 0;
    loop {
        for x in 0..=(COLUMNS - w) {
            let p = Place { x, y, w, h };
            if !places.iter().any(|q| q.overlaps(&p)) {
                return p;
            }
        }
        y += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WidgetKind {
    #[default]
    Chart,
    Kpi,
    Table,
    Text,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 4] = [
        WidgetKind::Chart,
        WidgetKind::Kpi,
        WidgetKind::Table,
        WidgetKind::Text,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WidgetKind::Chart => tr("Chart"),
            WidgetKind::Kpi => tr("Key figure"),
            WidgetKind::Table => tr("Table"),
            WidgetKind::Text => tr("Text"),
        }
    }

    /// Text widgets don't query anything.
    pub fn queries(self) -> bool {
        self != WidgetKind::Text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Area,
    Pie,
}

impl ChartKind {
    pub const ALL: [ChartKind; 4] = [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Area,
        ChartKind::Pie,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChartKind::Bar => tr("Bars"),
            ChartKind::Line => tr("Lines"),
            ChartKind::Area => tr("Area"),
            ChartKind::Pie => tr("Pie"),
        }
    }
}

/// Where a widget's query comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Sql(String),
    /// A console saved on disk, read again on every refresh.
    SavedConsole(PathBuf),
}

impl Default for Source {
    fn default() -> Self {
        Source::Sql(String::new())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Widget {
    pub id: u64,
    pub title: String,
    pub kind: WidgetKind,
    pub source: Source,
    pub conn: Option<ConnId>,
    /// Database to run in (`None` = the connection's default).
    pub db: Option<String>,
    pub place: Place,
    pub chart: ChartKind,
    /// Chart: the column of the labels (`None` = the first one).
    pub x: Option<String>,
    /// Chart: the columns of the values (empty = every numeric column but the labels).
    pub y: Vec<String>,
    /// Key figure: the column shown (`None` = the first one), and the text around it.
    pub value: Option<String>,
    pub prefix: String,
    pub suffix: String,
    /// Text widget: its contents.
    pub text: String,
}

impl Widget {
    /// The query as written (a saved console is read from disk).
    pub fn query_text(&self) -> Result<String, String> {
        match &self.source {
            Source::Sql(sql) => Ok(sql.clone()),
            Source::SavedConsole(path) => std::fs::read_to_string(path).map_err(|e| {
                trf(
                    "Could not read the saved console {path}: {error}",
                    &[("path", &path.display()), ("error", &e)],
                )
            }),
        }
    }

    /// The statements to run: variables replaced, and only statements that read allowed (the
    /// same check as read-only connections), so an auto-refresh doesn't run writes.
    pub fn statements(
        &self,
        variables: &[Variable],
        driver: Driver,
    ) -> Result<Vec<String>, String> {
        let text = substitute(&self.query_text()?, variables)?;
        let statements: Vec<String> = crate::sql::split_statements(&text, driver)
            .into_iter()
            .map(|s| s.text)
            .filter(|s| !s.trim().is_empty())
            .collect();
        if statements.is_empty() {
            return Err(tr("The widget has no query").to_string());
        }
        if let Some(write) = statements
            .iter()
            .find(|s| !crate::app::is_read_statement(driver, s))
        {
            return Err(trf(
                "Dashboards only run queries that read data: {statement}",
                &[("statement", &first_line(write))],
            ));
        }
        Ok(statements)
    }
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    if line.chars().count() > 80 {
        format!("{}…", line.chars().take(80).collect::<String>())
    } else {
        line.to_string()
    }
}

/// A value typed once and used in every query as `{{name}}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Variable {
    pub name: String,
    pub value: String,
}

/// Valid variable name: letters, digits and `_`, not starting with a digit.
pub fn valid_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Replaces every `{{name}}` with the variable's value, as typed (quotes are the query's job:
/// `WHERE status = '{{status}}'`). An unknown name is an error.
pub fn substitute(text: &str, variables: &[Variable]) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start + 2..].find("}}") else {
            break;
        };
        let name = rest[start + 2..start + 2 + len].trim();
        if !valid_variable_name(name) {
            out.push_str(&rest[..start + 2]);
            rest = &rest[start + 2..];
            continue;
        }
        let Some(var) = variables.iter().find(|v| v.name == name) else {
            return Err(trf("Unknown variable {{{name}}}", &[("name", &name)]));
        };
        out.push_str(&rest[..start]);
        out.push_str(&var.value);
        rest = &rest[start + 2 + len + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Dashboard {
    pub id: u64,
    pub name: String,
    pub widgets: Vec<Widget>,
    pub variables: Vec<Variable>,
    /// Auto-refresh period in seconds (0 = off).
    pub refresh: u64,
    /// Imported and not run yet: its queries wait until they are reviewed and run by hand.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
}

impl Dashboard {
    pub fn widget(&self, id: u64) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: u64) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    pub fn next_widget_id(&self) -> u64 {
        self.widgets.iter().map(|w| w.id).max().unwrap_or(0) + 1
    }

    /// Settles the layout after widget `id` moved, was resized or was added.
    pub fn settle(&mut self, id: Option<u64>) {
        let fixed = id.and_then(|id| self.widgets.iter().position(|w| w.id == id));
        let mut places: Vec<Place> = self.widgets.iter().map(|w| w.place).collect();
        settle(&mut places, fixed);
        for (w, p) in self.widgets.iter_mut().zip(places) {
            w.place = p;
        }
    }

    /// Adds `widget` in the first free spot of its size.
    pub fn add(&mut self, mut widget: Widget) -> u64 {
        widget.id = self.next_widget_id();
        let places: Vec<Place> = self.widgets.iter().map(|w| w.place).collect();
        widget.place = free_place(&places, widget.place.w, widget.place.h.clamp(MIN_H, MAX_H));
        let id = widget.id;
        self.widgets.push(widget);
        self.settle(Some(id));
        id
    }
}

/// Every dashboard, as saved in `dashboards.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub dashboards: Vec<Dashboard>,
}

impl Store {
    pub fn get(&self, id: u64) -> Option<&Dashboard> {
        self.dashboards.iter().find(|d| d.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Dashboard> {
        self.dashboards.iter_mut().find(|d| d.id == id)
    }

    fn next_id(&self) -> u64 {
        self.dashboards.iter().map(|d| d.id).max().unwrap_or(0) + 1
    }

    /// A name not used by another dashboard: `base`, then `base 2`, `base 3`…
    pub fn free_name(&self, base: &str) -> String {
        let taken = |name: &str| self.dashboards.iter().any(|d| d.name == name);
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// Adds `dashboard` under a new id (and a free name); returns the id.
    pub fn insert(&mut self, mut dashboard: Dashboard) -> u64 {
        dashboard.id = self.next_id();
        dashboard.name = self.free_name(dashboard.name.trim());
        let id = dashboard.id;
        self.dashboards.push(dashboard);
        id
    }

    pub fn remove(&mut self, id: u64) {
        self.dashboards.retain(|d| d.id != id);
    }
}

fn store_file() -> PathBuf {
    crate::config::data_dir().join("dashboards.json")
}

pub fn load() -> Store {
    let file = store_file();
    let Ok(json) = std::fs::read_to_string(&file) else {
        return Store::default();
    };
    let mut store: Store = match serde_json::from_str(&json) {
        Ok(store) => store,
        Err(e) => {
            // Don't lose the dashboards: set the unreadable file aside before it gets overwritten.
            let backup = file.with_extension("json.bak");
            let _ = std::fs::copy(&file, &backup);
            eprintln!(
                "unreadable dashboards.json ({e}); copy at {}",
                backup.display()
            );
            return Store::default();
        }
    };
    // A file edited by hand may have widgets off the grid or on top of each other.
    for d in &mut store.dashboards {
        d.settle(None);
    }
    store
}

pub fn save(store: &Store) -> anyhow::Result<()> {
    std::fs::create_dir_all(crate::config::data_dir())?;
    // Atomic write: quitting halfway doesn't leave a truncated file.
    let file = store_file();
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(store)?)?;
    std::fs::rename(&tmp, &file)?;
    Ok(())
}

/// An exported dashboard: the dashboard and the names of the connections it uses.
#[derive(Serialize, Deserialize)]
struct ExportFile {
    format: String,
    version: u32,
    dashboard: Dashboard,
    connections: Vec<(ConnId, String)>,
}

/// The dashboard as a JSON file. Saved console queries are copied in (the file may be opened
/// where the console doesn't exist); `conn_name` names the connections.
pub fn export_json(
    dashboard: &Dashboard,
    conn_name: impl Fn(ConnId) -> Option<String>,
) -> anyhow::Result<String> {
    let mut dashboard = dashboard.clone();
    dashboard.review = false;
    let mut connections: Vec<(ConnId, String)> = Vec::new();
    for w in &mut dashboard.widgets {
        if let Source::SavedConsole(_) = w.source {
            w.source = Source::Sql(w.query_text().unwrap_or_default());
        }
        if let Some(id) = w.conn
            && !connections.iter().any(|(c, _)| *c == id)
            && let Some(name) = conn_name(id)
        {
            connections.push((id, name));
        }
    }
    Ok(serde_json::to_string_pretty(&ExportFile {
        format: FILE_FORMAT.into(),
        version: FILE_VERSION,
        dashboard,
        connections,
    })?)
}

/// Reads an exported dashboard. Its widgets use the local connection with the same name
/// (`local`: id and name of each connection); without one they have no connection. The file
/// comes from someone else: its queries are kept inline (never a path on this machine) and
/// wait for a review before they run.
pub fn import_json(json: &str, local: &[(ConnId, String)]) -> Result<Dashboard, String> {
    let file: ExportFile = serde_json::from_str(json)
        .map_err(|e| trf("Not a DataCraft dashboard file: {error}", &[("error", &e)]))?;
    if file.format != FILE_FORMAT {
        return Err(tr("Not a DataCraft dashboard file").to_string());
    }
    if file.version > FILE_VERSION {
        return Err(tr("This dashboard was saved by a newer version of DataCraft").to_string());
    }
    let mut dashboard = file.dashboard;
    dashboard.review = true;
    for (i, w) in dashboard.widgets.iter_mut().enumerate() {
        w.id = i as u64 + 1;
        if let Source::SavedConsole(_) = w.source {
            w.source = Source::Sql(String::new());
        }
        w.conn = w.conn.and_then(|id| {
            let name = file.connections.iter().find(|(c, _)| *c == id)?.1.as_str();
            local.iter().find(|(_, n)| n == name).map(|(c, _)| *c)
        });
    }
    dashboard.settle(None);
    Ok(dashboard)
}

// ------------------------------------------------------------------ data for the widgets

/// One line of values of a chart (`None`: not a number).
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub values: Vec<Option<f64>>,
}

/// What a chart draws: one label per row and one series per value column.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ChartData {
    pub labels: Vec<String>,
    pub series: Vec<Series>,
}

/// A cell as a number: integers, decimals and exponents, with surrounding spaces.
pub fn number(cell: &Cell) -> Option<f64> {
    let text = cell.as_deref()?.trim();
    if text.is_empty() {
        return None;
    }
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The labels and series of a chart over a result. Without chosen values, every column but
/// the labels' whose non-empty cells are all numbers is used.
pub fn chart_data(
    columns: &[String],
    rows: &[Vec<Cell>],
    x: Option<&str>,
    y: &[String],
) -> Result<ChartData, String> {
    if columns.is_empty() {
        return Err(tr("The query returned no columns").to_string());
    }
    let index = |name: &str| columns.iter().position(|c| c == name);
    let label_col = match x {
        Some(name) => index(name)
            .ok_or_else(|| trf("Column {column} is not in the result", &[("column", &name)]))?,
        None => 0,
    };
    let value_cols: Vec<usize> = if y.is_empty() {
        (0..columns.len())
            .filter(|&i| i != label_col)
            .filter(|&i| {
                let mut cells = rows
                    .iter()
                    .filter_map(|r| r.get(i))
                    .filter(|c| c.as_deref().is_some_and(|t| !t.trim().is_empty()));
                let mut any = false;
                let all = cells.all(|c| {
                    any = true;
                    number(c).is_some()
                });
                any && all
            })
            .collect()
    } else {
        y.iter()
            .map(|name| {
                index(name)
                    .ok_or_else(|| trf("Column {column} is not in the result", &[("column", name)]))
            })
            .collect::<Result<_, _>>()?
    };
    if value_cols.is_empty() {
        return Err(tr("No numeric column to draw").to_string());
    }
    let labels = rows
        .iter()
        .map(|r| {
            r.get(label_col)
                .and_then(|c| c.clone())
                .unwrap_or_else(|| "NULL".into())
        })
        .collect();
    let series = value_cols
        .into_iter()
        .map(|i| Series {
            name: columns[i].clone(),
            values: rows.iter().map(|r| r.get(i).and_then(number)).collect(),
        })
        .collect();
    Ok(ChartData { labels, series })
}

/// Pie slices from the first series: positive values only, the largest [`PIE_SLICES`] - 1
/// and the rest summed under `other`.
pub fn pie_slices(data: &ChartData, other: &str) -> Vec<(String, f64)> {
    let Some(series) = data.series.first() else {
        return Vec::new();
    };
    let mut slices: Vec<(String, f64)> = data
        .labels
        .iter()
        .zip(&series.values)
        .filter_map(|(l, v)| v.filter(|v| *v > 0.0).map(|v| (l.clone(), v)))
        .collect();
    if slices.len() > PIE_SLICES {
        slices.sort_by(|a, b| b.1.total_cmp(&a.1));
        let rest: f64 = slices[PIE_SLICES - 1..].iter().map(|(_, v)| v).sum();
        slices.truncate(PIE_SLICES - 1);
        slices.push((other.to_string(), rest));
    }
    slices
}

/// The cell a key figure shows: the first row's value of `column` (or of the first column).
pub fn key_figure(columns: &[String], rows: &[Vec<Cell>], column: Option<&str>) -> Option<Cell> {
    let i = match column {
        Some(name) => columns.iter().position(|c| c == name)?,
        None => 0,
    };
    rows.first()?.get(i).cloned()
}

/// A number with its thousands grouped by narrow spaces (`1 234 567.89`), which reads the same
/// in every language. Other text is returned as is.
pub fn group_digits(text: &str) -> String {
    let t = text.trim();
    if number(&Some(t.to_string())).is_none() || t.contains(['e', 'E']) {
        return text.to_string();
    }
    let (sign, digits) = match t.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", t.strip_prefix('+').unwrap_or(t)),
    };
    let (int, frac) = match digits.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (digits, None),
    };
    if !int.chars().all(|c| c.is_ascii_digit()) {
        return text.to_string();
    }
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push('\u{202F}');
        }
        grouped.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// Round axis steps covering `min..=max` (about `count` of them).
pub fn nice_ticks(min: f64, max: f64, count: usize) -> Vec<f64> {
    if !min.is_finite() || !max.is_finite() || count == 0 {
        return Vec::new();
    }
    let (min, max) = if (max - min).abs() < f64::EPSILON {
        (min - 1.0, max + 1.0)
    } else {
        (min, max)
    };
    let raw = (max - min) / count as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * magnitude);
    let start = (min / step).floor() * step;
    // The last tick reaches `max`, so the tallest mark stays inside the axis.
    let steps = ((max - start) / step - 1e-9).ceil().max(1.0) as usize;
    (0..=steps.min(50))
        .map(|k| {
            let v = start + step * k as f64;
            if v.abs() < step * 1e-9 { 0.0 } else { v }
        })
        .collect()
}

/// A short axis label: `1.5k`, `2M`, `0.25`.
pub fn short_number(v: f64) -> String {
    let a = v.abs();
    let (scaled, unit) = if a >= 1e12 {
        (v / 1e12, "T")
    } else if a >= 1e9 {
        (v / 1e9, "B")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e4 {
        (v / 1e3, "k")
    } else {
        (v, "")
    };
    let text = format!("{scaled:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: u32, y: u32, w: u32, h: u32) -> Place {
        Place { x, y, w, h }
    }

    fn no_overlap(places: &[Place]) -> bool {
        places
            .iter()
            .enumerate()
            .all(|(i, a)| places[i + 1..].iter().all(|b| !a.overlaps(b)))
    }

    #[test]
    fn settle_pushes_others_out_of_the_way() {
        let mut places = vec![p(0, 0, 6, 3), p(6, 0, 6, 3), p(0, 3, 12, 2)];
        // The second widget is dropped over the first one.
        places[1] = p(0, 0, 6, 3);
        settle(&mut places, Some(1));
        assert!(no_overlap(&places));
        assert_eq!(places[1], p(0, 0, 6, 3));
        assert_eq!(places[0].y, 3);
        assert_eq!(places[2].y, 6);
    }

    #[test]
    fn settle_closes_gaps_and_clamps() {
        let mut places = vec![p(0, 5, 4, 3), p(10, 0, 6, 1)];
        settle(&mut places, None);
        assert_eq!(places[0], p(0, 0, 4, 3));
        // Kept inside the grid, at least MIN_H tall.
        assert_eq!(places[1], p(6, 0, 6, MIN_H));
    }

    #[test]
    fn free_place_fills_the_first_row_first() {
        let places = vec![p(0, 0, 4, 3), p(4, 0, 4, 3)];
        assert_eq!(free_place(&places, 4, 3), p(8, 0, 4, 3));
        assert_eq!(free_place(&places, 6, 2), p(0, 3, 6, 2));
    }

    #[test]
    fn variables_are_replaced_and_unknown_ones_refused() {
        let vars = vec![
            Variable {
                name: "status".into(),
                value: "paid".into(),
            },
            Variable {
                name: "days".into(),
                value: "30".into(),
            },
        ];
        assert_eq!(
            substitute("where s = '{{status}}' and d < {{ days }}", &vars).unwrap(),
            "where s = 'paid' and d < 30"
        );
        assert!(substitute("{{missing}}", &vars).is_err());
        // Not a variable name: left alone (JSON, templates).
        assert_eq!(substitute("{{ 1 + 2 }}", &vars).unwrap(), "{{ 1 + 2 }}");
        assert!(valid_variable_name("_from2"));
        assert!(!valid_variable_name("2from"));
        assert!(!valid_variable_name("a-b"));
    }

    #[test]
    fn widgets_only_run_reads() {
        let mut w = Widget {
            source: Source::Sql("select 1; select 2".into()),
            ..Default::default()
        };
        assert_eq!(w.statements(&[], Driver::Postgres).unwrap().len(), 2);
        w.source = Source::Sql("select 1; delete from orders".into());
        assert!(w.statements(&[], Driver::Postgres).is_err());
        // A variable can't smuggle a write in.
        w.source = Source::Sql("select * from t where a = {{v}}".into());
        let vars = [Variable {
            name: "v".into(),
            value: "1; drop table t".into(),
        }];
        assert!(w.statements(&vars, Driver::Postgres).is_err());
        w.source = Source::Sql("  ".into());
        assert!(w.statements(&[], Driver::Postgres).is_err());
    }

    fn row(cells: &[&str]) -> Vec<Cell> {
        cells
            .iter()
            .map(|c| (*c != "NULL").then(|| c.to_string()))
            .collect()
    }

    #[test]
    fn chart_data_picks_numeric_columns() {
        let columns: Vec<String> = ["month", "orders", "note", "revenue"]
            .map(String::from)
            .to_vec();
        let rows = vec![
            row(&["Jan", "10", "a", "100.5"]),
            row(&["Feb", "NULL", "b", "80"]),
        ];
        let data = chart_data(&columns, &rows, None, &[]).unwrap();
        assert_eq!(data.labels, ["Jan", "Feb"]);
        let names: Vec<&str> = data.series.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["orders", "revenue"]);
        assert_eq!(data.series[0].values, [Some(10.0), None]);
        let chosen = chart_data(&columns, &rows, Some("note"), &["revenue".into()]).unwrap();
        assert_eq!(chosen.labels, ["a", "b"]);
        assert_eq!(chosen.series.len(), 1);
        assert!(chart_data(&columns, &rows, Some("nope"), &[]).is_err());
        assert!(chart_data(&columns[..1], &rows, None, &[]).is_err());
    }

    #[test]
    fn pie_keeps_the_largest_slices() {
        let data = ChartData {
            labels: (0..10).map(|i| i.to_string()).collect(),
            series: vec![Series {
                name: "v".into(),
                values: (0..10).map(|i| Some(i as f64)).collect(),
            }],
        };
        let slices = pie_slices(&data, "Other");
        assert_eq!(slices.len(), PIE_SLICES);
        assert_eq!(slices[0], ("9".to_string(), 9.0));
        // 0 is dropped (not positive); 1 + 2 = 3 go to "Other".
        assert_eq!(slices.last().unwrap(), &("Other".to_string(), 3.0));
    }

    #[test]
    fn numbers_are_formatted_for_reading() {
        assert_eq!(group_digits("1234567"), "1\u{202F}234\u{202F}567");
        assert_eq!(group_digits("-1234.50"), "-1\u{202F}234.50");
        assert_eq!(group_digits("123"), "123");
        assert_eq!(group_digits("abc"), "abc");
        assert_eq!(short_number(1500.0), "1500");
        assert_eq!(short_number(15000.0), "15k");
        assert_eq!(short_number(2_500_000.0), "2.5M");
        assert_eq!(short_number(0.25), "0.25");
        assert_eq!(
            nice_ticks(0.0, 100.0, 5),
            [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]
        );
        assert_eq!(nice_ticks(5.0, 5.0, 4).first(), Some(&4.0));
        // The axis always reaches the largest value.
        assert_eq!(nice_ticks(0.0, 48210.0, 4).last(), Some(&60000.0));
        assert_eq!(nice_ticks(-5.0, 42.0, 4), [-20.0, 0.0, 20.0, 40.0, 60.0]);
    }

    #[test]
    fn export_and_import_follow_connections_by_name() {
        let mut d = Dashboard {
            name: "Sales".into(),
            ..Default::default()
        };
        d.add(Widget {
            title: "Orders".into(),
            conn: Some(7),
            source: Source::Sql("select 1".into()),
            ..Default::default()
        });
        d.add(Widget {
            conn: Some(8),
            ..Default::default()
        });
        let json = export_json(&d, |id| (id == 7).then(|| "shop".to_string())).unwrap();
        let back = import_json(&json, &[(42, "shop".into()), (8, "other".into())]).unwrap();
        assert_eq!(back.name, "Sales");
        assert_eq!(back.widgets[0].conn, Some(42));
        // Connection 8 had no name in the file: no local match.
        assert_eq!(back.widgets[1].conn, None);
        assert!(import_json("{}", &[]).is_err());
        assert!(import_json("not json", &[]).is_err());
        // An imported dashboard waits for a review; an exported one doesn't carry the flag.
        assert!(back.review);
        assert!(!export_json(&back, |_| None).unwrap().contains("review"));
    }

    #[test]
    fn imported_files_cannot_point_at_local_files() {
        let json = serde_json::json!({
            "format": FILE_FORMAT,
            "version": FILE_VERSION,
            "dashboard": {
                "name": "Crafted",
                "widgets": [
                    {"id": 5, "source": {"SavedConsole": "/etc/passwd"}, "place": {"x": 30, "y": 0, "w": 0, "h": 999}},
                    {"id": 5, "source": {"Sql": "select 1"}},
                ],
            },
            "connections": [],
        })
        .to_string();
        let d = import_json(&json, &[]).unwrap();
        assert_eq!(d.widgets[0].source, Source::Sql(String::new()));
        // Ids are numbered again, and places put back on the grid.
        assert_eq!(d.widgets[0].id, 1);
        assert_eq!(d.widgets[1].id, 2);
        let p = d.widgets[0].place;
        assert!(p.x + p.w <= COLUMNS && p.w >= MIN_W && p.h <= MAX_H);
    }

    #[test]
    fn store_names_and_ids_are_unique() {
        let mut store = Store::default();
        let a = store.insert(Dashboard {
            name: "Sales".into(),
            ..Default::default()
        });
        let b = store.insert(Dashboard {
            name: "Sales".into(),
            ..Default::default()
        });
        assert_ne!(a, b);
        assert_eq!(store.get(b).unwrap().name, "Sales 2");
        store.remove(a);
        assert!(store.get(a).is_none());
    }
}
