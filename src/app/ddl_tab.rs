//! Tabs with the definition of a table, view or routine: read-only, one per object.

use super::*;
use crate::ui::console::DdlSource;

impl DataCraftApp {
    /// Shows `text` in the object's DDL tab, a new one unless it is already open.
    pub(super) fn open_ddl(&mut self, source: DdlSource, text: String) {
        let index = match (self.consoles.iter()).position(|c| c.ddl.as_ref() == Some(&source)) {
            Some(index) => {
                self.object_browser.active = false;
                self.dashboards.active = None;
                self.commit.hide_diff();
                self.active = index;
                index
            }
            None => {
                let title = format!("{} [DDL]", source.name());
                self.new_console(Some(source.conn()), Some(title), String::new())
            }
        };
        let console = &mut self.consoles[index];
        console.db = Some(source.db().to_string());
        console.ddl = Some(source);
        console.set_ddl(text);
    }

    /// Reads the definition again, as "Show DDL" does.
    pub(super) fn refresh_ddl(&mut self, ctx: &egui::Context, index: usize) {
        let Some(source) = self.consoles.get(index).and_then(|c| c.ddl.clone()) else {
            return;
        };
        if !self
            .conn(source.conn())
            .is_some_and(|c| c.status == ConnStatus::Connected)
        {
            self.error(tr("The connection is not open"));
            return;
        }
        match source {
            DdlSource::Table(table) => self.generate(ctx, &table, Generate::Ddl),
            DdlSource::Routine(routine) => self.request_routine_ddl(routine),
        }
    }

    /// A copy of the definition to edit and run.
    pub(super) fn ddl_to_console(&mut self, index: usize) {
        let Some(tab) = self.consoles.get(index) else {
            return;
        };
        let Some(source) = &tab.ddl else { return };
        let title = format!("{}.sql", source.name());
        let (conn, db, text) = (tab.conn, tab.db.clone(), tab.text.clone());
        let new = self.new_console(conn, Some(title), text);
        self.consoles[new].db = db;
    }

    /// Whether the active tab is a DDL tab on screen.
    pub(super) fn ddl_shown(&self) -> bool {
        self.console_shown() && (self.consoles.get(self.active)).is_some_and(|c| c.ddl.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;

    fn table(name: &str) -> DdlSource {
        DdlSource::Table(TableRef {
            conn: 7,
            db: "main".into(),
            schema: "main".into(),
            table: name.into(),
        })
    }

    fn app() -> DataCraftApp {
        crate::app::tests::table_menu_app(Driver::Sqlite, true).0
    }

    #[test]
    fn each_object_has_one_tab() {
        let mut app = app();
        let count = app.consoles.len();
        app.open_ddl(table("a"), "CREATE TABLE a (id int);".into());
        app.open_ddl(table("b"), "CREATE TABLE b (id int);".into());
        assert_eq!(app.consoles.len(), count + 2);
        app.open_ddl(table("a"), "CREATE TABLE a (id bigint);".into());
        assert_eq!(app.consoles.len(), count + 2);
        assert_eq!(app.active, count);
        assert_eq!(app.consoles[count].text, "CREATE TABLE a (id bigint);");
        assert_eq!(app.consoles[count].title, "a [DDL]");
        // Not a console: nothing runs and no file is written.
        app.run_console(count, true);
        app.run_selected_statements(count, vec!["DROP TABLE a".into()]);
        assert!(!app.consoles[count].is_busy());
        app.autosave_consoles(None, true);
        app.save_active_changes();
        assert!(app.consoles[count].file.is_none());
        // Its copy is one.
        app.ddl_to_console(count);
        let copy = &app.consoles[app.active];
        assert!(copy.ddl.is_none() && copy.title == "a.sql");
        assert_eq!(copy.text, "CREATE TABLE a (id bigint);");
    }

    #[test]
    fn tabs_come_back_as_ddl_tabs_and_go_with_their_connection() {
        let mut app = app();
        let saved = |conn| {
            let mut tab: PersistedConsole = serde_json::from_str(
                r#"{"title":"a [DDL]","text":"CREATE TABLE a (id int);","conn":null}"#,
            )
            .unwrap();
            (tab.conn, tab.ddl) = (Some(conn), Some(table("a")));
            let json = serde_json::to_string(&tab).unwrap();
            serde_json::from_str::<PersistedConsole>(&json).unwrap()
        };
        app.consoles.clear();
        app.restore_tabs(vec![saved(7), saved(99)], 0);
        assert_eq!(app.consoles.len(), 1);
        assert_eq!(app.consoles[0].ddl, Some(table("a")));
        assert!(!saved(7).only_copy());
    }

    #[test]
    fn typing_cutting_and_commands_leave_the_text_alone() {
        const SQL: &str = "create table a (id int);\nselect 1;";
        let mut app = app();
        app.object_browser.active = false;
        app.open_ddl(table("a"), SQL.into());
        let index = app.active;
        let mut first = true;
        let mut frame = eframe::Frame::_new_kittest();
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1280.0, 860.0))
            .build_ui_state(
                move |ui, app: &mut DataCraftApp| {
                    if std::mem::take(&mut first) {
                        theme::install_fonts(ui.ctx());
                        theme::apply(ui.ctx(), app.dark);
                        return;
                    }
                    let bounds = ui.ctx().content_rect();
                    let mut root = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
                    root.set_clip_rect(bounds);
                    eframe::App::ui(app, &mut root, &mut frame);
                },
                app,
            );
        h.run_steps(3);
        assert!(h.query_by_label("Execute this statement").is_none());
        h.get_by_role(Role::MultilineTextInput).focus();
        h.run_steps(2);
        let command = Modifiers::COMMAND;
        h.key_press_modifiers(command, Key::A);
        h.run_steps(1);
        // The editor does have the focus.
        let selected = h.state().consoles[index].cursor;
        assert_eq!(selected, Some((0, SQL.chars().count())));
        for event in [
            egui::Event::Text("x".into()),
            egui::Event::Paste("DROP".into()),
            egui::Event::Cut,
        ] {
            h.event(event);
            h.run_steps(2);
        }
        for (modifiers, key) in [
            (Modifiers::NONE, Key::Backspace),
            (Modifiers::NONE, Key::Enter),
            (command, Key::Slash),
            (command, Key::D),
            (command, Key::Y),
            (command, Key::Enter),
            (command | Modifiers::ALT, Key::L),
        ] {
            h.key_press_modifiers(modifiers, key);
            h.run_steps(2);
        }
        let app = h.state();
        assert_eq!(app.consoles[index].text, SQL);
        assert!(!app.consoles[index].is_busy() && !app.consoles[index].has_pending_edits());
        // The toolbar has what the tab can do.
        for label in ["Copy SQL", "Open in console"] {
            assert!(h.query_by_label(label).is_some(), "{label}");
        }
        h.get_by_label("Open in console").click();
        h.run_steps(3);
        assert!(h.state().consoles[h.state().active].ddl.is_none());
    }
}
