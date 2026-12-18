//! Dashboard tabs: opening them, their worker requests and replies.

use super::*;
use crate::ui::dashboard::{ConnInfo, Cx, DashAction, Link};

impl DataCraftApp {
    /// The connections as the dashboards see them.
    fn dashboard_conns(&self) -> Vec<ConnInfo> {
        self.conns
            .iter()
            .map(|c| ConnInfo {
                id: c.cfg.id,
                name: c.cfg.name.clone(),
                driver: c.cfg.driver,
                link: match &c.status {
                    ConnStatus::Connected => Link::Connected,
                    ConnStatus::Connecting => Link::Connecting,
                    ConnStatus::Disconnected => Link::Disconnected,
                    ConnStatus::Error(e) => Link::Failed(e.clone()),
                },
                databases: c.databases.iter().map(|d| d.name.clone()).collect(),
            })
            .collect()
    }

    pub(super) fn open_dashboard(&mut self, id: u64) {
        self.dashboards.open_tab(id);
        self.sync_dashboard_focus();
    }

    /// A dashboard tab is shown over the consoles until one of them, or the Objects tab, is
    /// brought forward. One just opened (`shown_over` not set yet) comes to the front.
    pub(super) fn sync_dashboard_focus(&mut self) {
        if self.dashboards.active.is_none() {
            return;
        }
        let now = (self.active, self.consoles.len());
        match self.dashboards.shown_over {
            None => {
                self.object_browser.active = false;
                self.dashboards.shown_over = Some(now);
            }
            Some(_) if self.object_browser.active => self.dashboards.active = None,
            Some(was) if was != now => self.dashboards.active = None,
            Some(_) => {}
        }
    }

    pub(super) fn dashboard_actions(&mut self, actions: Vec<DashAction>) {
        for action in actions {
            match action {
                DashAction::Send(request) => self.worker.send(*request),
                DashAction::Connect(id) => self.connect(id),
                DashAction::Message(text, true) => self.error(text),
                DashAction::Message(text, false) => self.info(text),
            }
        }
        if let Some(e) = self.dashboards.save_if_dirty() {
            self.error(e);
        }
    }

    /// The central area while a dashboard tab is shown.
    pub(super) fn show_dashboard(&mut self, ui: &mut Ui) {
        let p = palette(self.dark);
        let conns = self.dashboard_conns();
        let mut actions = Vec::new();
        theme::island_frame(&p).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            self.editor_tabs(ui);
            separator(ui, p.island_border);
            let cx = Cx {
                conns: &conns,
                saved: &self.explorer.saved_consoles,
                max_rows: self.max_rows,
            };
            actions = self.dashboards.show(ui, &cx);
        });
        self.dashboard_actions(actions);
    }

    /// The dashboards' dialogs and the PNG exports waiting for their screenshot.
    pub(super) fn dashboard_windows(&mut self, ctx: &egui::Context) {
        let conns = self.dashboard_conns();
        let cx = Cx {
            conns: &conns,
            saved: &self.explorer.saved_consoles,
            max_rows: self.max_rows,
        };
        let mut actions = self.dashboards.windows(ctx, &cx);
        actions.extend(self.dashboards.take_screenshots(ctx));
        self.dashboard_actions(actions);
    }

    pub(super) fn close_dashboard(&mut self, id: u64) {
        let actions = self.dashboards.close_tab(id);
        self.dashboard_actions(actions);
    }

    pub(super) fn export_dashboard(&mut self, id: u64) {
        let conns = self.dashboard_conns();
        let cx = Cx {
            conns: &conns,
            saved: &self.explorer.saved_consoles,
            max_rows: self.max_rows,
        };
        let action = self.dashboards.export_dashboard(id, &cx);
        self.dashboard_actions(action.into_iter().collect());
    }

    pub(super) fn import_dashboard(&mut self) {
        let conns = self.dashboard_conns();
        let cx = Cx {
            conns: &conns,
            saved: &self.explorer.saved_consoles,
            max_rows: self.max_rows,
        };
        let action = self.dashboards.import_dashboard(&cx);
        self.sync_dashboard_focus();
        self.dashboard_actions(action.into_iter().collect());
    }

    /// The Database Explorer's dashboard actions.
    pub(super) fn dashboard_explorer_action(&mut self, action: &ExplorerAction) {
        match action {
            ExplorerAction::OpenDashboard(id) => self.open_dashboard(*id),
            ExplorerAction::NewDashboard => self.dashboards.new_dashboard(),
            ExplorerAction::ImportDashboard => self.import_dashboard(),
            ExplorerAction::RenameDashboard(id) => self.dashboards.rename_dashboard(*id),
            ExplorerAction::DuplicateDashboard(id) => self.dashboards.duplicate_dashboard(*id),
            ExplorerAction::ExportDashboard(id) => self.export_dashboard(*id),
            ExplorerAction::DeleteDashboard(id) => self.dashboards.delete_dashboard(*id),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::dashboard::Dashboard;

    #[test]
    fn a_dashboard_stays_in_front_until_a_console_is() {
        let mut app = super::super::tests::tabs_app();
        app.object_browser.active = true;
        let id = app.dashboards.store.insert(Dashboard {
            name: "Sales".into(),
            ..Default::default()
        });
        app.open_dashboard(id);
        assert_eq!(app.dashboards.active, Some(id));
        assert!(
            !app.object_browser.active,
            "the dashboard replaces the Objects tab"
        );
        assert!(!app.console_shown());
        app.sync_dashboard_focus();
        assert_eq!(app.dashboards.active, Some(id));

        // A new console comes to the front; the dashboard tab stays open behind it.
        app.new_console(None, None, String::new());
        app.sync_dashboard_focus();
        assert_eq!(app.dashboards.active, None);
        assert_eq!(app.dashboards.open, [id]);
        assert!(app.console_shown());

        // Picking the active console again, from anywhere, hides the dashboard too.
        app.open_dashboard(id);
        app.active = 0;
        app.sync_dashboard_focus();
        assert_eq!(app.dashboards.active, None);

        app.open_dashboard(id);
        app.close_dashboard(id);
        assert!(app.dashboards.open.is_empty());
        assert_eq!(app.dashboards.active, None);
    }
}
