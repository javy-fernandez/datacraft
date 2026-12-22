//! Information about the name under the pointer in a SQL editor: at once from the loaded
//! schema, then with what the catalog adds (comments, defaults, rows).

use super::navigation::Definition;
use super::*;
use crate::db::alter::TableDetails;
use crate::db::object_info::ObjectInfo;
use crate::sql::navigation as source;
use crate::ui::console::DdlSource;
use crate::ui::hover_card::{Card, Column};

/// Cards shown for a name with several meanings.
const CARDS: usize = 3;

#[derive(Default)]
struct Extra {
    /// Its request, while it runs. Another reply is a stale one.
    pending: Option<u64>,
    details: Option<TableDetails>,
    info: Option<ObjectInfo>,
}

enum Item {
    Object(Definition),
    /// A `WITH` query of the statement.
    Cte(String),
}

#[derive(Default)]
pub(super) struct State {
    /// The console with the pointer on a name, and what the name stands for.
    shown: Option<(u64, Vec<Item>)>,
    tables: HashMap<TableRef, Extra>,
}

impl State {
    fn forget(&mut self, conn: ConnId, table: Option<(&str, &str, &str)>) {
        self.tables.retain(|t, _| {
            t.conn != conn
                || table.is_some_and(|(db, schema, name)| {
                    (t.db.as_str(), t.schema.as_str(), t.table.as_str()) != (db, schema, name)
                })
        });
    }
}

impl DataCraftApp {
    /// The pointer rests on the character at `position` of a console.
    pub(super) fn hover(&mut self, index: usize, position: usize) {
        let Some(console) = self.consoles.get(index) else {
            return;
        };
        let id = console.id;
        let items = self.hover_items(console, position);
        self.hover.shown = Some((id, items));
        self.request_shown();
    }

    fn request_shown(&mut self) {
        let Some((_, items)) = &self.hover.shown else {
            return;
        };
        let tables: Vec<TableRef> = (items.iter())
            .filter_map(|item| match item {
                Item::Object(Definition::Table(table, _)) => Some(table.clone()),
                _ => None,
            })
            .collect();
        for table in tables {
            self.request_hover_info(table);
        }
    }

    /// Reads tables again (schema refresh, table reload): `table` = (db, schema, table), or all.
    /// Those of a name that still has the pointer at once.
    pub(super) fn forget_hover(&mut self, conn: ConnId, table: Option<(&str, &str, &str)>) {
        self.hover.forget(conn, table);
        let shown = self.hover.shown.as_ref().map(|(id, _)| *id);
        if (self.consoles.iter()).any(|c| Some(c.id) == shown && c.has_hover()) {
            self.request_shown();
        }
    }

    fn hover_items(&self, console: &Console, position: usize) -> Vec<Item> {
        let driver =
            (console.conn.and_then(|id| self.conn(id))).map_or(Driver::Postgres, |c| c.cfg.driver);
        if driver.is_nosql() {
            return Vec::new();
        }
        let text = &console.text;
        let Some(mut reference) = source::reference_at(text, position, driver) else {
            return Vec::new();
        };
        // The definition of a table names its own columns.
        if let Some(DdlSource::Table(table)) = &console.ddl
            && let [name] = reference.parts.as_slice()
            && let Some(info) =
                self.table_info(table.conn, Some(&table.db), &table.schema, &table.table)
            && let Some(column) = info.columns.iter().find(|c| name.matches(&c.name))
        {
            let column = Some(column.name.clone());
            return vec![Item::Object(Definition::Table(table.clone(), column))];
        }
        let statement = sql::statement_at(text, crate::ui::char_to_byte(text, position), driver);
        let statement = statement.as_ref().map_or(text.as_str(), |s| &s.text);
        let uses = source::table_uses(statement, driver);
        if reference.component == 0
            && let Some(table) = uses
                .iter()
                .find(|u| (u.alias.as_ref()).is_some_and(|a| a.matches(&reference.parts[0].name)))
        {
            reference.parts = table.parts.clone();
            reference.component = reference.parts.len() - 1;
        }
        if let [name] = reference.parts.as_slice()
            && (source::cte_declarations(statement, driver).iter())
                .any(|(cte, _)| cte.matches(&name.name))
        {
            return vec![Item::Cte(name.name.clone())];
        }
        (self
            .resolve_reference(console, &reference, &uses, false)
            .into_iter())
        .filter(|d| !matches!(d, Definition::Schema(..)))
        .take(CARDS)
        .map(Item::Object)
        .collect()
    }

    fn request_hover_info(&mut self, table: TableRef) {
        if !(self.conn(table.conn)).is_some_and(|c| c.status == ConnStatus::Connected) {
            return;
        }
        self.request_keys(&table);
        if self.hover.tables.contains_key(&table) {
            return;
        }
        let request_id = uuid::Uuid::new_v4().as_u128() as u64;
        self.worker.send(Request::HoverInfo {
            conn: table.conn,
            db: table.db.clone(),
            schema: table.schema.clone(),
            table: table.table.clone(),
            request_id,
        });
        let extra = Extra {
            pending: Some(request_id),
            ..Default::default()
        };
        self.hover.tables.insert(table, extra);
    }

    /// What could not be read is left out: the pointer passing over a name reports no errors.
    pub(super) fn hover_info_received(
        &mut self,
        request_id: u64,
        details: Option<TableDetails>,
        info: Option<ObjectInfo>,
    ) {
        if let Some(extra) =
            (self.hover.tables.values_mut()).find(|extra| extra.pending == Some(request_id))
        {
            *extra = Extra {
                pending: None,
                details,
                info,
            };
        }
    }

    /// The cards of the name under the pointer in this console, with what is known by now.
    pub(super) fn hover_cards(&self, console: u64) -> Vec<Card> {
        match &self.hover.shown {
            Some((id, items)) if *id == console => {
                items.iter().filter_map(|i| self.hover_card(i)).collect()
            }
            _ => Vec::new(),
        }
    }

    fn hover_card(&self, item: &Item) -> Option<Card> {
        match item {
            Item::Cte(name) => {
                let mut card = Card::new(Ico::Table, name);
                card.facts.push(tr("Defined in this query").into());
                Some(card)
            }
            Item::Object(Definition::Table(table, None)) => self.table_card(table),
            Item::Object(Definition::Table(table, Some(column))) => self.column_card(table, column),
            Item::Object(Definition::Routine(routine)) => {
                let list = self.conn(routine.conn)?.routines.get(&routine.db)?;
                let info = list.items.as_ref()?.iter().find(|r| {
                    (r.kind, &r.schema, &r.name, &r.signature)
                        == (
                            routine.kind,
                            &routine.schema,
                            &routine.name,
                            &routine.signature,
                        )
                })?;
                let icon = match routine.kind {
                    crate::db::routines::RoutineKind::Function => Ico::Function,
                    crate::db::routines::RoutineKind::Procedure => Ico::Procedure,
                };
                let mut card = Card::new(icon, qualified(&routine.schema, &routine.name));
                card.facts.push(format!("({})", info.arguments));
                if !info.returns.is_empty() {
                    card.facts
                        .push(format!("{}: {}", tr("Returns"), info.returns));
                }
                card.ddl = Some(DdlSource::Routine(routine.clone()));
                Some(card)
            }
            Item::Object(Definition::Schema(..)) => None,
        }
    }

    fn table_card(&self, table: &TableRef) -> Option<Card> {
        let info = self.table_info(table.conn, Some(&table.db), &table.schema, &table.table)?;
        let view = info.kind == crate::db::ObjectKind::View;
        let icon = if view { Ico::View } else { Ico::Table };
        let mut card = Card::new(icon, qualified(&table.schema, &table.table));
        let extra = self.hover.tables.get(table);
        if let Some(catalog) = extra.and_then(|e| e.info.as_ref()) {
            if let Some(rows) = catalog.rows {
                let rows = crate::dashboard::group_digits(&rows.to_string());
                card.facts.push(if catalog.rows_exact {
                    trf("{n} rows", &[("n", &rows)])
                } else {
                    trf("≈ {n} rows", &[("n", &rows)])
                });
            }
            card.facts.extend(catalog.engine.clone());
            // MySQL says "VIEW" there.
            if !view {
                card.comment = catalog.comment.clone().unwrap_or_default();
            }
        }
        let details = extra.and_then(|e| e.details.as_ref());
        let keys = self.outgoing_keys(table);
        card.columns = (info.columns.iter())
            .map(|c| Column {
                name: c.name.clone(),
                data_type: (details.and_then(|d| d.columns.iter().find(|x| x.name == c.name)))
                    .map_or(&c.data_type, |x| &x.data_type)
                    .clone(),
                icon: if c.primary_key {
                    Ico::Key
                } else if keys.iter().any(|k| k.columns.contains(&c.name)) {
                    Ico::ForeignKey
                } else {
                    Ico::Column
                },
            })
            .collect();
        card.table = Some(table.clone());
        card.ddl = Some(DdlSource::Table(table.clone()));
        Some(card)
    }

    fn column_card(&self, table: &TableRef, column: &str) -> Option<Card> {
        let info = self.table_info(table.conn, Some(&table.db), &table.schema, &table.table)?;
        let known = info.columns.iter().find(|c| c.name == column)?;
        let extra = self.hover.tables.get(table);
        let details = (extra.and_then(|e| e.details.as_ref()))
            .and_then(|d| d.columns.iter().find(|c| c.name == column));
        let mut card = Card::new(Ico::Column, format!("{}.{column}", table.table));
        let data_type = details.map_or(&known.data_type, |d| &d.data_type);
        card.facts.push(data_type.clone());
        let nullable = details.map_or(known.nullable, |d| d.nullable);
        card.facts
            .push(if nullable { "NULL" } else { "NOT NULL" }.into());
        if let Some(details) = details {
            if let Some(default) = &details.default {
                card.facts.push(format!("DEFAULT {default}"));
            }
            if !details.extra.is_empty() {
                card.facts.push(details.extra.clone());
            }
            card.comment = details.comment.clone();
        }
        if known.primary_key {
            card.lines.push((Ico::Key, tr("Primary key").into()));
        }
        for key in self.outgoing_keys(table) {
            if let Some(i) = key.columns.iter().position(|c| c == column)
                && let Some(target) = key.ref_columns.get(i)
            {
                let mut parent = format!("{}.{target}", key.ref_table);
                if key.ref_schema != table.schema {
                    parent = format!("{}.{parent}", key.ref_schema);
                }
                card.lines.push((Ico::ForeignKey, format!("→ {parent}")));
            }
        }
        card.table = Some(table.clone());
        card.ddl = Some(DdlSource::Table(table.clone()));
        Some(card)
    }
}

fn qualified(schema: &str, name: &str) -> String {
    match schema {
        "" => name.to_string(),
        _ => format!("{schema}.{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::navigation::tests::{harness, metadata_app};
    use crate::db::alter::ColumnDef;
    use crate::db::{ColumnInfo, TableInfo};
    use egui_kittest::kittest::Queryable;

    fn app(text: &str) -> DataCraftApp {
        let mut app = metadata_app(text);
        let tables = &mut app.conns.last_mut().unwrap().databases[0]
            .schemas
            .as_mut()
            .unwrap()[0]
            .tables;
        tables.push(TableInfo {
            name: "orders".into(),
            kind: crate::db::ObjectKind::Table,
            columns: (["id", "user_id", "Total Sum"].iter())
                .map(|name| ColumnInfo {
                    name: name.to_string(),
                    data_type: "integer".into(),
                    nullable: *name != "id",
                    primary_key: *name == "id",
                })
                .collect(),
        });
        app
    }

    /// Titles of the cards for the first `word` of the text.
    fn titles(text: &str, word: &str) -> Vec<String> {
        let mut app = app(text);
        let at = text[..text.find(word).unwrap()].chars().count();
        app.hover(0, at);
        let id = app.consoles[0].id;
        app.hover_cards(id).into_iter().map(|c| c.title).collect()
    }

    #[test]
    fn names_resolve_to_what_they_stand_for() {
        let join = "SELECT o.user_id, u.id FROM orders o JOIN public.users u ON u.id = o.id";
        assert_eq!(titles(join, "o.user"), ["public.orders"]);
        assert_eq!(titles(join, "user_id"), ["orders.user_id"]);
        assert_eq!(titles(join, "o JOIN"), ["public.orders"]);
        assert_eq!(titles(join, "users"), ["public.users"]);
        assert_eq!(titles(join, "orders"), ["public.orders"]);
        // Both tables have it.
        let both = "SELECT id FROM orders, users";
        assert_eq!(titles(both, "id"), ["users.id", "orders.id"]);
        let quoted = "SELECT \"Total Sum\" FROM orders";
        assert_eq!(titles(quoted, "Sum"), ["orders.Total Sum"]);
        let cte = "WITH users AS (SELECT 1) SELECT * FROM users";
        assert_eq!(titles(cte, "users AS"), ["users"]);
        let nothing = "SELECT 'users', missing FROM orders -- users";
        for word in ["SELECT", "users", "missing", "users\0"] {
            let word = word.trim_end_matches('\0');
            assert!(titles(nothing, word).is_empty(), "{word}");
        }
    }

    fn orders() -> TableRef {
        TableRef {
            conn: 7,
            db: "shop".into(),
            schema: "public".into(),
            table: "orders".into(),
        }
    }

    #[test]
    fn a_table_is_read_once_until_the_schema_is_refreshed() {
        let mut app = app("SELECT user_id FROM orders");
        app.hover(0, 8);
        // Not connected: only what is loaded.
        assert!(app.hover.tables.is_empty());
        app.conns.last_mut().unwrap().status = ConnStatus::Connected;
        app.hover(0, 8);
        let request = app.hover.tables[&orders()].pending.unwrap();
        app.hover(0, 22);
        assert_eq!(app.hover.tables[&orders()].pending, Some(request));
        let details = TableDetails {
            columns: vec![ColumnDef {
                name: "user_id".into(),
                data_type: "bigint(20)".into(),
                default: Some("0".into()),
                comment: "Who ordered".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        app.hover_info_received(request + 1, None, None);
        assert_eq!(app.hover.tables[&orders()].pending, Some(request));
        app.hover_info_received(request, Some(details), None);
        app.hover(0, 8);
        let card = &app.hover_cards(app.consoles[0].id)[0];
        assert_eq!(card.facts, ["bigint(20)", "NOT NULL", "DEFAULT 0"]);
        assert_eq!(card.comment, "Who ordered");
        assert!(app.hover_cards(app.consoles[1].id).is_empty());
        app.forget_keys(7, None);
        assert!(app.hover.tables.is_empty());
        // The keys of a table under the pointer fail in silence.
        app.status_msg = None;
        app.request_keys(&orders());
        let id = app.fk_nav.last_request();
        let (schema, table) = ("public".into(), "orders".into());
        app.foreign_keys_received(7, "shop".into(), schema, table, id, Err("denied".into()));
        assert!(app.status_msg.is_none());
    }

    #[test]
    fn information_follows_the_pointer_and_the_keyboard_closes_it() {
        use egui::accesskit::Role;
        let mut h = harness(app("SELECT 1 FROM users"));
        let editor = h
            .get_all_by_role(Role::MultilineTextInput)
            .next()
            .unwrap()
            .rect();
        let rest = |h: &mut egui_kittest::Harness<'static, DataCraftApp>, x: f32, y: f32| {
            h.event(egui::Event::PointerMoved(editor.min + vec2(x, y)));
            h.run_steps(60);
        };
        let shown = |h: &egui_kittest::Harness<'static, DataCraftApp>| {
            h.query_by_label("public.users").is_some()
        };
        h.event(egui::Event::PointerMoved(editor.min + vec2(122.0, 14.0)));
        h.run_steps(3);
        assert!(!shown(&h), "too early");
        h.run_steps(60);
        assert!(shown(&h));
        // Over it, on the way to its buttons.
        let button = h.get_by_label("Open table").rect().center() - editor.min;
        rest(&mut h, button.x, button.y);
        assert!(shown(&h));
        // Past the end of the line.
        rest(&mut h, 500.0, 14.0);
        assert!(!shown(&h));
        rest(&mut h, 122.0, 14.0);
        assert!(shown(&h));
        h.key_press(Key::Escape);
        h.run_steps(60);
        assert!(!shown(&h));
        rest(&mut h, 500.0, 14.0);
        rest(&mut h, 122.0, 14.0);
        h.get_by_label("Open table").click();
        h.run_steps(3);
        let app = h.state();
        assert!(app.consoles[app.active].table.is_some());

        let mut h = harness(app_without_hover());
        rest(&mut h, 122.0, 14.0);
        assert!(!shown(&h));
    }

    fn app_without_hover() -> DataCraftApp {
        let mut app = app("SELECT 1 FROM users");
        app.navigation.settings.hover = false;
        app
    }

    #[test]
    #[ignore = "Requires a disposable MySQL / MariaDB server: set DATACRAFT_MY_HOST (_PORT, _USER, _PASSWORD)"]
    fn live_mysql_information_and_ddl() {
        let env = |key: &str| std::env::var(format!("DATACRAFT_MY_{key}")).unwrap_or_default();
        let mut cfg = ConnectionConfig::new(7, Driver::MariaDb);
        cfg.host = env("HOST");
        cfg.port = env("PORT").parse().unwrap_or(3306);
        cfg.user = env("USER");
        cfg.password = env("PASSWORD");
        cfg.database = "dc_hover".into();
        let setup = [
            "DROP DATABASE IF EXISTS dc_hover",
            "CREATE DATABASE dc_hover",
            "CREATE TABLE dc_hover.users (id bigint unsigned NOT NULL AUTO_INCREMENT PRIMARY KEY, \
             name varchar(40)) COMMENT='People'",
            "CREATE TABLE dc_hover.orders (id int NOT NULL PRIMARY KEY, \
             user_id bigint unsigned NOT NULL DEFAULT 5 COMMENT 'Who ordered', \
             FOREIGN KEY (user_id) REFERENCES dc_hover.users (id))",
        ];
        let mut admin = cfg.clone();
        admin.database = String::new();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let run = |statements: &[&str]| {
            rt.block_on(async {
                let mut session = Session::connect(&admin).await.unwrap();
                for sql in statements {
                    session.execute(sql, 1).await.unwrap();
                }
            })
        };
        run(&setup);
        let mut app = crate::app::tests::tabs_app();
        app.conns.push(ConnState::new(cfg));
        app.active = 0;
        let sql = "SELECT u.id, o.user_id FROM users u JOIN orders o ON o.user_id = u.id";
        app.consoles[0].text = sql.into();
        app.consoles[0].conn = Some(7);
        app.consoles[0].db = Some("dc_hover".into());
        app.connect(7);
        let wait = |app: &mut DataCraftApp, done: &dyn Fn(&DataCraftApp) -> bool| {
            let deadline = Instant::now() + std::time::Duration::from_secs(20);
            while !done(app) {
                assert!(Instant::now() < deadline, "{:?}", app.status_msg);
                app.handle_responses();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        wait(&mut app, &|a| {
            a.conns[a.conns.len() - 1].status == ConnStatus::Connected
        });
        app.ensure_db_loaded(7, Some("dc_hover"));
        wait(&mut app, &|a| {
            let conn = a.conn(7).unwrap();
            conn.schemas(Some("dc_hover")).is_some() && conn.loading.is_empty()
        });
        let at = |word: &str| sql.find(word).unwrap();
        let id = app.consoles[0].id;
        let card = |app: &mut DataCraftApp, position: usize| {
            app.hover(0, position);
            wait(app, &|a| {
                a.hover
                    .tables
                    .values()
                    .all(|t| t.pending.is_none() && t.details.is_some())
            });
            let deadline = Instant::now() + std::time::Duration::from_secs(2);
            while Instant::now() < deadline {
                app.handle_responses();
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            app.hover_cards(id).remove(0)
        };
        let column = card(&mut app, at("user_id"));
        eprintln!("{column:#?}");
        assert_eq!(column.title, "orders.user_id");
        assert_eq!(column.facts[1..], ["NOT NULL", "DEFAULT 5"]);
        assert_eq!(column.comment, "Who ordered");
        assert_eq!(column.lines, [(Ico::ForeignKey, "→ users.id".to_string())]);
        let key = card(&mut app, at("id"));
        assert!(key.facts.iter().any(|f| f == "auto_increment"), "{key:?}");
        assert_eq!(key.lines[0].0, Ico::Key);
        let table = card(&mut app, at("users"));
        eprintln!("{table:#?}");
        assert_eq!(table.comment, "People");
        assert!(table.facts.iter().any(|f| f == "InnoDB"));
        // The read-only tab, from the server.
        let tabs = app.consoles.len();
        let users = table.table.unwrap();
        app.generate(&egui::Context::default(), &users, Generate::Ddl);
        wait(&mut app, &|a| a.consoles.len() > tabs);
        let ddl = &app.consoles[app.active];
        assert!(
            ddl.ddl.is_some() && ddl.text.contains("COMMENT='People'"),
            "{}",
            ddl.text
        );
        run(&["DROP DATABASE dc_hover"]);
    }
}
