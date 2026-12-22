//! The query history from a run in a console to the list that inserts it again.

use super::*;
use crate::worker::{StatementError, StatementExecution};
use egui::Key;
use egui_kittest::kittest::Queryable as _;

fn ran(statement: &str, failed: bool) -> StatementExecution {
    StatementExecution {
        statement: statement.into(),
        results: 0..0,
        elapsed: std::time::Duration::from_millis(12),
        failed,
        error: failed.then(|| StatementError {
            message: "no".into(),
            at: None,
        }),
    }
}

/// A console on connection 7, which ran statements, and another connection's.
fn app() -> DataCraftApp {
    let mut app = navigation::tests::metadata_app("");
    let id = app.consoles[0].id;
    app.record_queries(id, &[ran("SELECT * FROM users", false)]);
    app.record_queries(id, &[ran("DELETE FROM orders WHERE id = 5", true)]);
    let mut other = app.query_history.entries()[0].as_ref().clone();
    other.conn = 8;
    other.statement = "SELECT 'elsewhere'".into();
    app.query_history.record(vec![other]);
    app.conns
        .push(ConnState::new(ConnectionConfig::new(8, Driver::Sqlite)));
    app
}

fn open(app: DataCraftApp) -> egui_kittest::Harness<'static, DataCraftApp> {
    let mut h = navigation::tests::harness(app);
    h.run_steps(3);
    let button = crate::shortcuts::format(tr("Query history (⌥⌘E)"));
    h.get_by_label(&button).click();
    h.run_steps(4);
    h
}

#[test]
fn the_list_inserts_a_statement_with_the_keyboard() {
    let mut h = open(app());
    h.get_by_label("SELECT * FROM users");
    assert!(h.query_by_label("SELECT 'elsewhere'").is_none());
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().consoles[0].text, "SELECT * FROM users");
    assert!(!h.state().consoles[0].shows_history());
}

#[test]
fn the_list_shows_other_connections_and_clears_only_its_own() {
    let mut h = open(app());
    h.get_by_label(tr("All connections")).click();
    h.run_steps(3);
    h.get_by_label("SELECT 'elsewhere'");
    h.get_by_label(tr("All connections")).click();
    h.run_steps(3);
    h.get_by_label(tr("Clear history")).click();
    h.run_steps(3);
    h.get_by_label(tr("No queries executed yet"));
    let left = h.state().query_history.entries();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].conn, 8);
}

#[test]
fn tables_and_passwords() {
    let mut app = app();
    let id = app.consoles[0].id;
    app.record_queries(id, &[ran("CREATE ROLE a PASSWORD 'x'", false)]);
    assert!(app.query_history.entries().last().unwrap().secret);
    let count = app.query_history.entries().len();
    app.open_table(&TableRef {
        conn: 7,
        db: "shop".into(),
        schema: "public".into(),
        table: "users".into(),
    });
    let id = app.consoles[app.active].id;
    assert!(app.consoles[app.active].table.is_some());
    app.record_queries(id, &[ran("SELECT 9", false)]);
    assert_eq!(app.query_history.entries().len(), count);
}
