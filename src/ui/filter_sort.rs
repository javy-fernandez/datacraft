//! Structured server-side filters, with an explicit SQL text mode and Apply boundary.
use crate::db::{ColumnInfo, Driver};
use crate::edit::literal;
use crate::i18n::tr;
use crate::ui::{icons::Ico, theme};
use egui::Ui;

/// The text of a toggle: also readable over the selection color.
fn choice(ui: &Ui, text: &str) -> egui::RichText {
    egui::RichText::new(text).color(theme::pal(ui).text)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Contains,
    NotContains,
    Begins,
    NotBegins,
    Ends,
    NotEnds,
    Null,
    NotNull,
    Empty,
    NotEmpty,
    Between,
    NotBetween,
    In,
    NotIn,
}

impl Operator {
    const ALL: [Self; 20] = [
        Self::Equal,
        Self::NotEqual,
        Self::Less,
        Self::LessEqual,
        Self::Greater,
        Self::GreaterEqual,
        Self::Contains,
        Self::NotContains,
        Self::Begins,
        Self::NotBegins,
        Self::Ends,
        Self::NotEnds,
        Self::Null,
        Self::NotNull,
        Self::Empty,
        Self::NotEmpty,
        Self::Between,
        Self::NotBetween,
        Self::In,
        Self::NotIn,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Equal => "=",
            Self::NotEqual => "<>",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::Contains => tr("contains"),
            Self::NotContains => tr("does not contain"),
            Self::Begins => tr("begins with"),
            Self::NotBegins => tr("does not begin with"),
            Self::Ends => tr("ends with"),
            Self::NotEnds => tr("does not end with"),
            Self::Null => tr("is null"),
            Self::NotNull => tr("is not null"),
            Self::Empty => tr("is empty"),
            Self::NotEmpty => tr("is not empty"),
            Self::Between => tr("is between"),
            Self::NotBetween => tr("is not between"),
            Self::In => tr("is in list"),
            Self::NotIn => tr("is not in list"),
        }
    }
}

#[derive(Clone)]
pub struct Condition {
    pub enabled: bool,
    pub column: String,
    pub operator: Operator,
    pub value: String,
    pub second: String,
}

impl Condition {
    fn new(column: String) -> Self {
        Self {
            enabled: true,
            column,
            operator: Operator::Equal,
            value: String::new(),
            second: String::new(),
        }
    }

    /// A comparison of `column` with one value.
    pub fn comparing(column: String, operator: Operator, value: String) -> Self {
        Self {
            operator,
            value,
            ..Self::new(column)
        }
    }

    fn sql(&self, driver: Driver, columns: &[ColumnInfo]) -> Result<Option<String>, &'static str> {
        if !self.enabled {
            return Ok(None);
        }
        if !columns.iter().any(|c| c.name == self.column) {
            return Err(tr("Select an existing column"));
        }
        let col = driver.quote_ident(&self.column);
        let value = |s: &str| literal(driver, &Some(s.into()));
        let v = value(&self.value);
        let predicate = match self.operator {
            Operator::Equal => format!("{col} = {v}"),
            Operator::NotEqual => format!("{col} <> {v}"),
            Operator::Less => format!("{col} < {v}"),
            Operator::LessEqual => format!("{col} <= {v}"),
            Operator::Greater => format!("{col} > {v}"),
            Operator::GreaterEqual => format!("{col} >= {v}"),
            Operator::Null => format!("{col} IS NULL"),
            Operator::NotNull => format!("{col} IS NOT NULL"),
            Operator::Empty if driver == Driver::Oracle => format!("{col} IS NULL"),
            Operator::Empty => format!("{col} = ''"),
            Operator::NotEmpty if driver == Driver::Oracle => format!("{col} IS NOT NULL"),
            Operator::NotEmpty => format!("({col} IS NOT NULL AND {col} <> '')"),
            Operator::Between | Operator::NotBetween => format!(
                "{col} {}BETWEEN {v} AND {}",
                if self.operator == Operator::NotBetween {
                    "NOT "
                } else {
                    ""
                },
                value(&self.second)
            ),
            Operator::In | Operator::NotIn => {
                let values: Vec<_> = self
                    .value
                    .lines()
                    .filter(|s| !s.is_empty())
                    .map(value)
                    .collect();
                if values.is_empty() {
                    return Err(tr("Enter one list value per line"));
                }
                format!(
                    "{col} {}IN ({})",
                    if self.operator == Operator::NotIn {
                        "NOT "
                    } else {
                        ""
                    },
                    values.join(", ")
                )
            }
            operator => {
                let mut text = self
                    .value
                    .replace('!', "!!")
                    .replace('%', "!%")
                    .replace('_', "!_");
                if driver == Driver::MsSql {
                    text = text.replace('[', "![");
                }
                let text = match operator {
                    Operator::Begins | Operator::NotBegins => format!("{text}%"),
                    Operator::Ends | Operator::NotEnds => format!("%{text}"),
                    _ => format!("%{text}%"),
                };
                let not = matches!(
                    operator,
                    Operator::NotContains | Operator::NotBegins | Operator::NotEnds
                );
                let text_col = match driver {
                    Driver::MsSql => format!("CONVERT(nvarchar(max), {col})"),
                    Driver::MySql | Driver::MariaDb => format!("CAST({col} AS CHAR)"),
                    Driver::Oracle => format!("CAST({col} AS VARCHAR2(4000))"),
                    _ => format!("CAST({col} AS TEXT)"),
                };
                format!(
                    "{text_col} {}LIKE {} ESCAPE '!'",
                    if not { "NOT " } else { "" },
                    value(&text)
                )
            }
        };
        Ok(Some(predicate))
    }
}

#[derive(Clone)]
pub enum Node {
    Condition(Condition),
    Group(Group),
}

#[derive(Clone, Default)]
pub struct Group {
    pub children: Vec<FilterRow>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connector {
    #[default]
    And,
    Or,
}

impl Connector {
    fn keyword(self) -> &'static str {
        match self {
            Self::And => "AND",
            Self::Or => "OR",
        }
    }

    fn show(&mut self, ui: &mut Ui, has_next: bool) {
        if has_next {
            let response = ui.add_sized(
                egui::vec2(48.0, 22.0),
                egui::Button::new(choice(ui, self.keyword())).selected(*self == Self::Or),
            );
            if response
                .on_hover_text(tr(
                    "Joins the next enabled condition. Click to switch AND/OR.",
                ))
                .clicked()
            {
                *self = match self {
                    Self::And => Self::Or,
                    Self::Or => Self::And,
                };
            }
        } else {
            ui.allocate_space(egui::vec2(48.0, 22.0));
        }
    }
}

#[derive(Clone)]
pub struct FilterRow {
    pub node: Node,
    /// Connects this row to the next enabled sibling, using SQL's AND-before-OR precedence.
    pub connector: Connector,
}

impl From<Node> for FilterRow {
    fn from(node: Node) -> Self {
        Self {
            node,
            connector: Connector::And,
        }
    }
}

/// A row's button, no taller than its fields.
fn small_button(ui: &mut egui::Ui, icon: Ico, enabled: bool, tip: &str) -> egui::Response {
    theme::icon_button_sized(ui, icon, enabled, tip, 20.0)
}

impl Group {
    fn sql(&self, driver: Driver, columns: &[ColumnInfo]) -> Result<Option<String>, &'static str> {
        let mut clauses = Vec::new();
        let mut previous = Connector::And;
        for row in &self.children {
            let sql = match &row.node {
                Node::Condition(c) => c.sql(driver, columns)?,
                Node::Group(g) => g.sql(driver, columns)?,
            };
            if let Some(sql) = sql {
                if !clauses.is_empty() {
                    clauses.push(previous.keyword().into());
                }
                clauses.push(sql);
                previous = row.connector;
            }
        }
        Ok((!clauses.is_empty()).then(|| format!("({})", clauses.join(" "))))
    }

    fn show(&mut self, ui: &mut Ui, columns: &[ColumnInfo], depth: usize) {
        ui.horizontal(|ui| {
            if theme::tool_button(ui, Ico::Plus, tr("Add condition"), false).clicked() {
                self.children.push(
                    Node::Condition(Condition::new(
                        columns.first().map(|c| c.name.clone()).unwrap_or_default(),
                    ))
                    .into(),
                );
            }
            if ui
                .add_enabled_ui(depth < 8, |ui| {
                    theme::tool_button(ui, Ico::Group, tr("Add group"), false)
                })
                .inner
                .clicked()
            {
                self.children.push(Node::Group(Group::default()).into());
            }
        });
        let mut remove = None;
        let len = self.children.len();
        for (index, row) in self.children.iter_mut().enumerate() {
            ui.push_id(index, |ui| match &mut row.node {
                Node::Group(group) => {
                    ui.horizontal(|ui| {
                        ui.strong("(");
                        ui.label(tr("Condition group"));
                    });
                    ui.indent("nested", |ui| group.show(ui, columns, depth + 1));
                    ui.horizontal(|ui| {
                        ui.strong(")");
                        row.connector.show(ui, index + 1 < len);
                        if small_button(ui, Ico::Close, true, tr("Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                }
                Node::Condition(c) => {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut c.enabled, "");
                        column_picker(ui, "column", &mut c.column, columns);
                        egui::ComboBox::from_id_salt("operator")
                            .width(130.0)
                            .selected_text(c.operator.label())
                            .show_ui(ui, |ui| {
                                for op in Operator::ALL {
                                    ui.selectable_value(&mut c.operator, op, op.label());
                                }
                            });
                        if !matches!(
                            c.operator,
                            Operator::Null
                                | Operator::NotNull
                                | Operator::Empty
                                | Operator::NotEmpty
                        ) {
                            if matches!(c.operator, Operator::In | Operator::NotIn) {
                                ui.add(
                                    egui::TextEdit::multiline(&mut c.value)
                                        .desired_rows(2)
                                        .desired_width(220.0)
                                        .hint_text(tr("Enter one list value per line")),
                                );
                            } else {
                                ui.add(
                                    egui::TextEdit::singleline(&mut c.value)
                                        .desired_width(160.0)
                                        .hint_text(tr("Value")),
                                );
                            }
                        } else {
                            ui.allocate_space(egui::vec2(160.0, 22.0));
                        }
                        if matches!(c.operator, Operator::Between | Operator::NotBetween) {
                            ui.label(tr("and"));
                            ui.add(egui::TextEdit::singleline(&mut c.second).desired_width(140.0));
                        }
                        row.connector.show(ui, index + 1 < len);
                        if small_button(ui, Ico::Close, true, tr("Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                }
            });
        }
        if let Some(index) = remove {
            self.remove_row(index);
        }
    }

    /// Removes a row. When it was the last one, the row before it becomes the last and its
    /// connector, no longer shown, goes back to AND, so a row added later doesn't join it with
    /// a hidden OR.
    fn remove_row(&mut self, index: usize) {
        self.children.remove(index);
        if index == self.children.len()
            && let Some(last) = self.children.last_mut()
        {
            last.connector = Connector::And;
        }
    }
}

#[derive(Clone)]
pub struct SortRule {
    pub enabled: bool,
    pub column: String,
    pub descending: bool,
}

#[derive(Clone, Default)]
pub struct FilterSort {
    pub text_mode: bool,
    pub filter: Group,
    pub sort: Vec<SortRule>,
    pub where_text: String,
    pub order_text: String,
    pub pending: Option<(String, String)>,
    pub bar: FilterBar,
    error: Option<String>,
}

/// The WHERE / ORDER BY row above the grid: a draft of the filter the table is showing.
#[derive(Clone, Default)]
pub struct FilterBar {
    pub where_text: String,
    pub order_text: String,
    /// The table's filter when the draft was last taken from it.
    applied: (String, String),
    pub error: Option<String>,
}

/// `text` can't end the query it is put into or start another statement.
fn check_expression(
    driver: Driver,
    where_text: &str,
    order_text: &str,
) -> Result<(), &'static str> {
    for (keyword, text) in [("WHERE", where_text), ("ORDER BY", order_text)] {
        if !text.trim().is_empty()
            && crate::sql::split_statements(
                &format!("SELECT * FROM dc_filter {keyword} {text}"),
                driver,
            )
            .len()
                != 1
        {
            return Err(tr("Filter text must be a single SQL expression"));
        }
    }
    Ok(())
}

impl FilterSort {
    /// Shows the table's filter in the bar when something else changed it (the builder, a
    /// foreign-key jump), keeping what is being typed otherwise.
    pub fn sync_bar(&mut self, where_clause: &str, order_by: &str) {
        if self.bar.applied.0 != where_clause || self.bar.applied.1 != order_by {
            self.bar.applied = (where_clause.into(), order_by.into());
            self.revert_bar();
        }
    }

    pub fn revert_bar(&mut self) {
        (self.bar.where_text, self.bar.order_text) = self.bar.applied.clone();
        self.bar.error = None;
    }

    /// Leaves the bar's text pending, to be applied. The Filter & Sort panel follows it: it
    /// stays on Builder while its conditions still say the same, else it shows the text.
    pub fn apply_bar(&mut self, driver: Driver, columns: &[ColumnInfo]) -> bool {
        let sql = (self.bar.where_text.clone(), self.bar.order_text.clone());
        if let Err(error) = check_expression(driver, &sql.0, &sql.1) {
            self.bar.error = Some(error.into());
            return false;
        }
        self.bar.error = None;
        if self.text_mode || self.builder_sql(driver, columns).as_ref() != Ok(&sql) {
            self.text_mode = true;
            (self.where_text, self.order_text) = sql.clone();
        }
        self.pending = Some(sql);
        true
    }

    /// Narrows the bar's filter with one more condition and leaves it pending. The builder gets
    /// it as a row of its own while it still says the same as the bar.
    pub fn add_condition(
        &mut self,
        driver: Driver,
        columns: &[ColumnInfo],
        condition: Condition,
    ) -> bool {
        let predicate = match condition.sql(driver, columns) {
            Ok(sql) => sql.unwrap_or_default(),
            Err(error) => {
                self.bar.error = Some(error.into());
                return false;
            }
        };
        let current = self.bar.where_text.trim().to_owned();
        let builder = !self.text_mode
            && self
                .builder_sql(driver, columns)
                .is_ok_and(|(filter, _)| filter == current);
        if builder {
            // AND binds tighter than OR: the conditions so far go into a group.
            if self
                .filter
                .children
                .iter()
                .any(|row| row.connector == Connector::Or)
            {
                let group = std::mem::take(&mut self.filter);
                self.filter.children.push(Node::Group(group).into());
            }
            self.filter.children.push(Node::Condition(condition).into());
            if let Ok((filter, _)) = self.builder_sql(driver, columns) {
                self.bar.where_text = filter;
            }
        } else if current.is_empty() {
            self.bar.where_text = predicate;
        } else {
            // The new condition goes first: a comment at the end of the text can't swallow it.
            let or = current
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word.eq_ignore_ascii_case("or"));
            self.bar.where_text = if or || current.contains("||") {
                format!("{predicate} AND ({current})")
            } else {
                format!("{predicate} AND {current}")
            };
        }
        self.apply_bar(driver, columns)
    }

    pub fn sql(
        &self,
        driver: Driver,
        columns: &[ColumnInfo],
    ) -> Result<(String, String), &'static str> {
        if self.text_mode {
            check_expression(driver, &self.where_text, &self.order_text)?;
            return Ok((self.where_text.clone(), self.order_text.clone()));
        }
        self.builder_sql(driver, columns)
    }

    fn builder_sql(
        &self,
        driver: Driver,
        columns: &[ColumnInfo],
    ) -> Result<(String, String), &'static str> {
        let mut sorts = Vec::new();
        for rule in self.sort.iter().filter(|r| r.enabled) {
            if !columns.iter().any(|c| c.name == rule.column) {
                return Err(tr("Select an existing column"));
            }
            sorts.push(format!(
                "{} {}",
                driver.quote_ident(&rule.column),
                if rule.descending { "DESC" } else { "ASC" }
            ));
        }
        Ok((
            self.filter.sql(driver, columns)?.unwrap_or_default(),
            sorts.join(", "),
        ))
    }

    pub fn show(&mut self, ui: &mut Ui, driver: Driver, columns: &[ColumnInfo]) -> bool {
        let mut apply = false;
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 3.0);
                ui.spacing_mut().interact_size.y = 22.0;
                ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                egui::ScrollArea::vertical()
                    .id_salt("filter_sort_builder")
                    .max_height((ui.available_height() * 0.5).clamp(200.0, 440.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(tr("Filter"));
                            if ui
                                .selectable_label(!self.text_mode, choice(ui, tr("Builder")))
                                .clicked()
                            {
                                if self.text_mode
                                    && self.builder_sql(driver, columns).is_ok_and(|sql| {
                                        sql != (self.where_text.clone(), self.order_text.clone())
                                    })
                                {
                                    self.error = Some(
                                        tr("Clear custom SQL before switching to Builder").into(),
                                    );
                                } else {
                                    self.text_mode = false;
                                }
                            }
                            if ui
                                .selectable_label(self.text_mode, choice(ui, tr("Text")))
                                .clicked()
                            {
                                if !self.text_mode
                                    && let Ok((w, o)) = self.sql(driver, columns)
                                {
                                    self.where_text = w;
                                    self.order_text = o;
                                }
                                self.text_mode = true;
                            }
                        });
                        if self.text_mode {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.where_text)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(2)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("WHERE"),
                            );
                        } else {
                            egui::ScrollArea::horizontal()
                                .id_salt("filter_condition_rows")
                                .auto_shrink([false, true])
                                .show(ui, |ui| self.filter.show(ui, columns, 0));
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong(tr("Sort By"));
                            if !self.text_mode
                                && theme::tool_button(ui, Ico::Plus, tr("Add sort column"), false)
                                    .clicked()
                            {
                                self.sort.push(SortRule {
                                    enabled: true,
                                    column: columns
                                        .first()
                                        .map(|c| c.name.clone())
                                        .unwrap_or_default(),
                                    descending: false,
                                });
                            }
                        });
                        if self.text_mode {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.order_text)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("ORDER BY"),
                            );
                        } else {
                            let mut remove = None;
                            let mut swap = None;
                            let len = self.sort.len();
                            for (index, rule) in self.sort.iter_mut().enumerate() {
                                ui.push_id(("sort", index), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut rule.enabled, "");
                                        column_picker(ui, "sort_column", &mut rule.column, columns);
                                        egui::ComboBox::from_id_salt("sort_direction")
                                            .width(110.0)
                                            .selected_text(if rule.descending {
                                                tr("Descending")
                                            } else {
                                                tr("Ascending")
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut rule.descending,
                                                    false,
                                                    tr("Ascending"),
                                                );
                                                ui.selectable_value(
                                                    &mut rule.descending,
                                                    true,
                                                    tr("Descending"),
                                                );
                                            });
                                        if small_button(ui, Ico::MoveUp, index > 0, tr("Move up"))
                                            .clicked()
                                        {
                                            swap = Some((index, index - 1));
                                        }
                                        if small_button(
                                            ui,
                                            Ico::MoveDown,
                                            index + 1 < len,
                                            tr("Move down"),
                                        )
                                        .clicked()
                                        {
                                            swap = Some((index, index + 1));
                                        }
                                        if small_button(ui, Ico::Close, true, tr("Remove"))
                                            .clicked()
                                        {
                                            remove = Some(index);
                                        }
                                    });
                                });
                            }
                            if let Some(index) = remove {
                                self.sort.remove(index);
                            } else if let Some((a, b)) = swap {
                                self.sort.swap(a, b);
                            }
                        }
                        ui.horizontal(|ui| {
                            if theme::tool_button(ui, Ico::Apply, tr("Apply"), false).clicked() {
                                match self.sql(driver, columns) {
                                    Ok(sql) => {
                                        self.pending = Some(sql);
                                        self.error = None;
                                        apply = true;
                                    }
                                    Err(error) => self.error = Some(error.into()),
                                }
                            }
                            if theme::tool_button(ui, Ico::ClearFilter, tr("Clear"), false)
                                .clicked()
                            {
                                self.filter = Group::default();
                                self.sort.clear();
                                self.where_text.clear();
                                self.order_text.clear();
                                self.error = None;
                            }
                            if let Some(error) = &self.error {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                        });
                    });
            });
        apply
    }
}

fn column_picker(ui: &mut Ui, id: &str, column: &mut String, columns: &[ColumnInfo]) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(column.as_str())
        .width(150.0)
        .show_ui(ui, |ui| {
            for c in columns {
                ui.selectable_value(column, c.name.clone(), &c.name);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn columns() -> Vec<ColumnInfo> {
        vec![ColumnInfo {
            name: "odd]name".into(),
            data_type: "text".into(),
            nullable: true,
            primary_key: false,
        }]
    }
    #[test]
    fn builder_executes_literal_filters_and_multi_column_order_in_sqlite() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE sample (id INTEGER, value TEXT); INSERT INTO sample VALUES (1, '50%'), (2, '50x'), (3, '50%');").unwrap();
        let columns = vec![
            ColumnInfo {
                name: "id".into(),
                data_type: "integer".into(),
                nullable: false,
                primary_key: true,
            },
            ColumnInfo {
                name: "value".into(),
                data_type: "text".into(),
                nullable: true,
                primary_key: false,
            },
        ];
        let mut c = Condition::new("value".into());
        c.operator = Operator::Contains;
        c.value = "50%".into();
        let builder = FilterSort {
            filter: Group {
                children: vec![Node::Condition(c).into()],
            },
            sort: vec![
                SortRule {
                    enabled: true,
                    column: "value".into(),
                    descending: false,
                },
                SortRule {
                    enabled: true,
                    column: "id".into(),
                    descending: true,
                },
            ],
            ..Default::default()
        };
        let (w, o) = builder.sql(Driver::Sqlite, &columns).unwrap();
        let rows: Vec<i64> = db
            .prepare(&format!("SELECT id FROM sample WHERE {w} ORDER BY {o}"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows, vec![3, 1]);
        let raw = FilterSort {
            text_mode: true,
            where_text: "1=1; DROP TABLE sample".into(),
            ..Default::default()
        };
        assert!(raw.sql(Driver::Sqlite, &columns).is_err());
    }

    #[test]
    fn the_bar_follows_the_table_and_keeps_a_draft() {
        let columns = [ColumnInfo {
            name: "id".into(),
            data_type: "int".into(),
            nullable: false,
            primary_key: true,
        }];
        let mut f = FilterSort::default();
        f.sync_bar("id > 1", "id DESC");
        assert_eq!(f.bar.where_text, "id > 1");
        // Typing survives the next frames; Esc restores what is applied.
        f.bar.where_text = "id > 2".into();
        f.sync_bar("id > 1", "id DESC");
        assert_eq!(f.bar.where_text, "id > 2");
        f.revert_bar();
        assert_eq!(f.bar.where_text, "id > 1");
        // Another statement is refused, semicolons inside a string are not.
        f.bar.where_text = "1=1; DROP TABLE t".into();
        assert!(!f.apply_bar(Driver::MariaDb, &columns));
        assert!(f.bar.error.is_some() && f.pending.is_none());
        f.bar.where_text = "note = 'a;b'".into();
        assert!(f.apply_bar(Driver::MariaDb, &columns));
        assert!(f.bar.error.is_none() && f.text_mode);
        assert_eq!(f.where_text, "note = 'a;b'");
        assert_eq!(f.pending, Some(("note = 'a;b'".into(), "id DESC".into())));
    }

    #[test]
    fn a_cell_condition_narrows_the_filter() {
        let columns = ["id", "status"].map(|name| ColumnInfo {
            name: name.into(),
            data_type: "text".into(),
            nullable: true,
            primary_key: false,
        });
        let driver = Driver::MariaDb;
        let paid = || Condition::comparing("status".into(), Operator::Equal, "pa'id".into());
        // Rows of the builder, which keeps showing them.
        let mut f = FilterSort::default();
        assert!(f.add_condition(driver, &columns, paid()));
        assert_eq!(f.bar.where_text, "(`status` = 'pa''id')");
        let null = Condition::comparing("id".into(), Operator::Null, String::new());
        assert!(f.add_condition(driver, &columns, null.clone()));
        assert_eq!(f.bar.where_text, "(`status` = 'pa''id' AND `id` IS NULL)");
        assert!(!f.text_mode && f.filter.children.len() == 2);
        assert_eq!(f.pending.as_ref().unwrap().0, f.bar.where_text);
        // An OR stays together.
        f.filter.children[0].connector = Connector::Or;
        let (filter, _) = f.builder_sql(driver, &columns).unwrap();
        f.sync_bar(&filter, "");
        assert!(f.add_condition(driver, &columns, paid()));
        assert_eq!(
            f.bar.where_text,
            "((`status` = 'pa''id' OR `id` IS NULL) AND `status` = 'pa''id')"
        );
        // Text written by hand is kept, also when it isn't applied yet.
        for (text, expected) in [
            ("id > 1", "`id` IS NULL AND id > 1"),
            ("id > 1 or id < 0", "`id` IS NULL AND (id > 1 or id < 0)"),
            ("order_id = 1", "`id` IS NULL AND order_id = 1"),
        ] {
            f.bar.where_text = text.into();
            assert!(f.add_condition(driver, &columns, null.clone()));
            assert_eq!(f.bar.where_text, expected);
            assert!(f.text_mode);
        }
        // A column the table doesn't have changes nothing.
        let other = Condition::comparing("x".into(), Operator::Null, String::new());
        f.pending = None;
        assert!(!f.add_condition(driver, &columns, other));
        assert!(f.bar.error.is_some() && f.pending.is_none());
    }

    #[test]
    fn an_unchanged_bar_keeps_the_builder() {
        let columns = [ColumnInfo {
            name: "id".into(),
            data_type: "int".into(),
            nullable: false,
            primary_key: true,
        }];
        let mut f = FilterSort {
            sort: vec![SortRule {
                enabled: true,
                column: "id".into(),
                descending: true,
            }],
            ..Default::default()
        };
        let (w, o) = f.sql(Driver::MariaDb, &columns).unwrap();
        f.sync_bar(&w, &o);
        assert!(f.apply_bar(Driver::MariaDb, &columns));
        assert!(!f.text_mode);
    }

    #[test]
    fn nested_filters_escape_values_and_preserve_disabled_nodes_and_sort_order() {
        let mut c = Condition::new("odd]name".into());
        c.operator = Operator::Contains;
        c.value = "O'Reilly_50%[".into();
        let filter = FilterSort {
            filter: Group {
                children: vec![
                    Node::Condition(c.clone()).into(),
                    Node::Group(Group {
                        children: vec![
                            FilterRow {
                                connector: Connector::Or,
                                node: Node::Condition(Condition {
                                    operator: Operator::Null,
                                    ..c.clone()
                                }),
                            },
                            Node::Condition(Condition {
                                enabled: false,
                                ..c
                            })
                            .into(),
                        ],
                    })
                    .into(),
                ],
            },
            sort: vec![SortRule {
                enabled: true,
                column: "odd]name".into(),
                descending: true,
            }],
            ..Default::default()
        };
        let (w, o) = filter.sql(Driver::MsSql, &columns()).unwrap();
        assert_eq!(
            w,
            "(CONVERT(nvarchar(max), [odd]]name]) LIKE N'%O''Reilly!_50!%![%' ESCAPE '!' AND ([odd]]name] IS NULL))"
        );
        assert_eq!(o, "[odd]]name] DESC");
    }
    fn flag(name: &str, connector: Connector) -> FilterRow {
        FilterRow {
            node: Node::Condition(Condition {
                value: "1".into(),
                ..Condition::new(name.into())
            }),
            connector,
        }
    }

    #[test]
    fn mixed_row_connectors_obey_sql_precedence_and_explicit_groups() {
        let columns: Vec<_> = ["a", "b", "c", "d", "e"]
            .into_iter()
            .map(|name| ColumnInfo {
                name: name.into(),
                data_type: "integer".into(),
                nullable: true,
                primary_key: false,
            })
            .collect();
        let flat = Group {
            children: vec![
                flag("a", Connector::And),
                flag("b", Connector::And),
                flag("c", Connector::Or),
                flag("d", Connector::And),
                flag("e", Connector::Or),
            ],
        };
        let grouped = Group {
            children: vec![
                FilterRow {
                    connector: Connector::And,
                    node: Node::Group(Group {
                        children: vec![flag("a", Connector::Or), flag("b", Connector::And)],
                    }),
                },
                flag("c", Connector::And),
            ],
        };
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE flags (a INTEGER, b INTEGER, c INTEGER, d INTEGER, e INTEGER)",
        )
        .unwrap();
        for bits in 0..32 {
            let values: Vec<_> = (0..5).map(|index| (bits >> index) & 1).collect();
            db.execute("DELETE FROM flags", []).unwrap();
            db.execute(
                "INSERT INTO flags VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params_from_iter(&values),
            )
            .unwrap();
            for (group, expected) in [
                (
                    &flat,
                    (values[0] == 1 && values[1] == 1 && values[2] == 1)
                        || (values[3] == 1 && values[4] == 1),
                ),
                (
                    &grouped,
                    (values[0] == 1 || values[1] == 1) && values[2] == 1,
                ),
            ] {
                let predicate = group.sql(Driver::Sqlite, &columns).unwrap().unwrap();
                let actual: bool = db
                    .query_row(
                        &format!("SELECT EXISTS(SELECT 1 FROM flags WHERE {predicate})"),
                        [],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(actual, expected, "{predicate}, input {values:?}");
            }
        }
        for driver in Driver::ALL.into_iter().filter(|d| !d.is_nosql()) {
            let sql = flat.sql(driver, &columns).unwrap().unwrap();
            assert!(sql.contains(" AND ") && sql.contains(" OR "));
            assert!(!sql.ends_with("OR)"), "last connector must not be emitted");
        }
    }

    #[test]
    fn disabled_rows_and_empty_groups_do_not_supply_connectors() {
        let columns: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .map(|name| ColumnInfo {
                name: name.into(),
                data_type: "integer".into(),
                nullable: true,
                primary_key: false,
            })
            .collect();
        let mut disabled = flag("b", Connector::And);
        if let Node::Condition(condition) = &mut disabled.node {
            condition.enabled = false;
        }
        let mut group = Group {
            children: vec![
                flag("a", Connector::Or),
                disabled,
                FilterRow {
                    node: Node::Group(Group::default()),
                    connector: Connector::And,
                },
                flag("c", Connector::Or),
            ],
        };
        assert_eq!(
            group.sql(Driver::Sqlite, &columns).unwrap().unwrap(),
            "(\"a\" = '1' OR \"c\" = '1')"
        );
        group.children.remove(0);
        assert_eq!(
            group.sql(Driver::Sqlite, &columns).unwrap().unwrap(),
            "(\"c\" = '1')"
        );
        group.children.pop();
        assert_eq!(group.sql(Driver::Sqlite, &columns).unwrap(), None);
    }

    #[test]
    fn removing_the_last_row_resets_the_hidden_connector() {
        let row = |connector| flag("odd]name", connector);
        let mut group = Group {
            children: vec![row(Connector::Or), row(Connector::Or), row(Connector::And)],
        };
        group.remove_row(2);
        assert_eq!(group.children[1].connector, Connector::And);
        // A row in the middle keeps the connectors around it.
        group.children.push(row(Connector::And));
        group.remove_row(1);
        assert_eq!(group.children[0].connector, Connector::Or);
        group.children.push(row(Connector::And));
        assert_eq!(
            group.sql(Driver::Sqlite, &columns()).unwrap().unwrap(),
            "(\"odd]name\" = '1' OR \"odd]name\" = '1' AND \"odd]name\" = '1')"
        );
    }

    #[test]
    fn inline_logic_stays_before_remove_and_applies_only_on_request() {
        use egui_kittest::kittest::Queryable;
        let mut first = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1000.0, 500.0))
            .build_ui_state(
                move |ui, state: &mut FilterSort| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        return;
                    }
                    state.show(ui, Driver::Sqlite, &columns());
                },
                FilterSort {
                    filter: Group {
                        children: (0..5).map(|_| flag("odd]name", Connector::And)).collect(),
                    },
                    ..Default::default()
                },
            );
        h.run_steps(3);
        assert!(h.query_by_label("All (AND)").is_none());
        assert!(h.query_by_label("Any (OR)").is_none());
        let connector = h.get_all_by_label("AND").nth(2).unwrap();
        let remove = h.get_all_by_label("Remove").nth(2).unwrap();
        assert!(connector.rect().right() <= remove.rect().left());
        assert!((connector.rect().center().y - remove.rect().center().y).abs() < 2.0);
        connector.click();
        h.run_steps(3);
        assert_eq!(h.state().filter.children[2].connector, Connector::Or);
        assert!(h.state().pending.is_none());
        h.get_by_label("Apply").click();
        h.run_steps(3);
        let expected = "(\"odd]name\" = '1' AND \"odd]name\" = '1' AND \"odd]name\" = '1' OR \"odd]name\" = '1' AND \"odd]name\" = '1')";
        assert_eq!(h.state().pending.as_ref().unwrap().0, expected);
        h.get_by_label("Text").click();
        h.run_steps(3);
        assert_eq!(h.state().where_text, expected);
    }

    #[test]
    fn lists_are_literals_and_unknown_columns_are_rejected() {
        let mut c = Condition::new("odd]name".into());
        c.operator = Operator::In;
        c.value = "a\nx'); DROP TABLE x; --".into();
        let sql = c.sql(Driver::Sqlite, &columns()).unwrap().unwrap();
        assert_eq!(sql, "\"odd]name\" IN ('a', 'x''); DROP TABLE x; --')");
        c.column = "missing".into();
        assert!(c.sql(Driver::Sqlite, &columns()).is_err());
    }
}
