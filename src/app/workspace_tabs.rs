//! Several workspaces in the window, each in a tab.
//!
//! The one shown has the window: its menu, graphics, theme and settings, the list of workspaces
//! and the query history. It holds the other open ones, which go on with what they were running,
//! and all of that passes to the one that takes its place.

use super::workspaces::Settings;
use super::*;

/// Where another workspace opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum OpenIn {
    #[default]
    Ask,
    ThisWindow,
    NewTab,
    NewWindow,
}

impl OpenIn {
    pub fn choices() -> [(Self, &'static str); 4] {
        [
            (Self::Ask, tr("Ask")),
            (Self::ThisWindow, tr("This window")),
            (Self::NewTab, tr("New tab")),
            (Self::NewWindow, tr("New window")),
        ]
    }
}

/// What the workspace shown next does first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    Nothing,
    /// Closes, after its questions, and gives way to this other one.
    CloseFor(u64),
    /// Closes the others.
    CloseOthers,
    /// Asks about its open transactions, and DataCraft quits.
    Quit,
}

/// The workspace to show at the next frame.
pub(super) struct Next {
    pub id: u64,
    /// The one shown now stays open, in its tab.
    pub keep: bool,
    pub then: Then,
}

#[derive(Default)]
pub(super) struct Tabs {
    /// The open workspaces, in the order of their tabs. Those not shown since the start are not
    /// loaded: they are in no other list.
    pub ids: Vec<u64>,
    /// The loaded ones, without the one shown.
    hidden: Vec<DataCraftApp>,
    pub open_in: OpenIn,
    /// The workspace about to open, and whether the answer is for the next times too.
    asking: Option<(u64, bool)>,
    /// The workspace that goes to a new window once it is closed here.
    pub moving: Option<u64>,
    /// What was asked for is in another window: this one does not come to the front.
    pub left: bool,
    /// Not the first window, whose place is remembered.
    pub extra: bool,
    pub shared_at: Option<Instant>,
}

impl Tabs {
    pub fn new(shown: u64, open_in: OpenIn) -> Self {
        Self {
            ids: vec![shown],
            open_in,
            ..Default::default()
        }
    }

    pub fn asking(&self) -> bool {
        self.asking.is_some()
    }
}

impl DataCraftApp {
    /// Opens a workspace where the user wants it, or goes to its tab.
    pub(super) fn open_workspace(&mut self, id: u64) {
        if id == self.workspace {
            return;
        }
        self.tabs.moving = None;
        if self.tabs.ids.contains(&id) {
            return self.show_workspace(id, Then::Nothing);
        }
        if self.elsewhere(id) {
            return self.show_elsewhere(id);
        }
        match self.tabs.open_in {
            OpenIn::Ask => self.tabs.asking = Some((id, false)),
            OpenIn::ThisWindow => self.switch_workspace(id),
            OpenIn::NewWindow if self.has_windows() => self.open_window(id),
            OpenIn::NewTab | OpenIn::NewWindow => self.show_workspace(id, Then::Nothing),
        }
    }

    /// Shows a workspace in its tab; the one shown now stays open.
    pub(super) fn show_workspace(&mut self, id: u64, then: Then) {
        if id != self.workspace {
            self.next_workspace = Some(Next {
                id,
                keep: true,
                then,
            });
        }
    }

    /// Between frames: another workspace takes the place of this one, which is saved and, unless
    /// it stays in its tab, closed.
    pub(super) fn change_workspace(&mut self, ctx: &egui::Context) {
        let Some(Next { id, keep, then }) = self.next_workspace.take() else {
            return;
        };
        if id == self.workspace || self.workspaces.get(id).is_none() {
            return;
        }
        if !self.save_workspace() && !keep {
            return;
        }
        if let Some(instance) = &mut self.instance
            && !instance.claim(id)
        {
            return self.show_elsewhere(id);
        }
        let settings = self.settings();
        let loaded = (self.tabs.hidden.iter()).position(|app| app.workspace == id);
        let mut next = match loaded {
            Some(i) => {
                let mut next = self.tabs.hidden.remove(i);
                next.take_settings(settings);
                next.refresh_saved_consoles();
                std::mem::swap(&mut next.workspaces, &mut self.workspaces);
                next
            }
            None => {
                let store = std::mem::take(&mut self.workspaces);
                let custom_theme = settings.custom_theme.clone();
                let mut next = Self::open(ctx, settings, store, id, self.subpixel_supported);
                next.custom_theme = custom_theme;
                next
            }
        };
        // What belongs to the window stays.
        std::mem::swap(&mut next.perf, &mut self.perf);
        std::mem::swap(&mut next.native_menu, &mut self.native_menu);
        std::mem::swap(&mut next.themes, &mut self.themes);
        std::mem::swap(&mut next.query_history, &mut self.query_history);
        std::mem::swap(&mut next.update_check, &mut self.update_check);
        std::mem::swap(&mut next.update, &mut self.update);
        std::mem::swap(&mut next.instance, &mut self.instance);
        std::mem::swap(&mut next.tabs, &mut self.tabs);
        next.subpixel_text = self.subpixel_text;
        next.applied_dark = self.applied_dark;
        next.applied_zoom = self.applied_zoom;
        next.applied_fonts = self.applied_fonts.take();
        std::mem::swap(&mut next.written.settings, &mut self.written.settings);
        self.pass_on_asked(&mut next);

        let ids = &mut next.tabs.ids;
        let here = ids.iter().position(|t| *t == self.workspace);
        if !ids.contains(&id) {
            ids.insert(here.map_or(ids.len(), |i| i + 1), id);
        }
        if !keep {
            ids.retain(|t| *t != self.workspace);
        }
        let mut old = std::mem::replace(self, next);
        if keep {
            old.search = None;
            // Its transactions were dealt with, but it may begin others.
            old.quit_confirmed = false;
            self.tabs.hidden.push(old);
            self.workspaces.set_active(id);
            self.save_open_workspaces();
        } else {
            let left = old.workspace;
            drop(old);
            self.workspaces.set_active(id);
            self.save_open_workspaces();
            self.left_workspace(left);
        }
        match then {
            Then::Nothing => {}
            Then::CloseFor(other) => self.switch_workspace(other),
            Then::CloseOthers => self.close_other_workspaces(),
            Then::Quit => {
                let all = self.consoles.iter().map(|c| c.id).collect();
                if self.tx_guard(all, transactions::TxThen::Quit) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        ctx.request_repaint();
    }

    fn save_open_workspaces(&mut self) {
        self.workspaces.set_open(self.tabs.ids.clone());
        if let Err(e) = self.workspaces.save() {
            eprintln!("{e:#}");
        }
    }

    /// Closes the tab of a workspace, which asks first about what would be lost.
    pub(super) fn close_workspace(&mut self, id: u64) {
        let Some(at) = self.tabs.ids.iter().position(|t| *t == id) else {
            return;
        };
        if self.tabs.ids.len() < 2 {
            return;
        }
        if id == self.workspace {
            let other = if at > 0 { at - 1 } else { 1 };
            return self.switch_workspace(self.tabs.ids[other]);
        }
        if let Some(i) = self.tabs.hidden.iter().position(|a| a.workspace == id) {
            let mut hidden = self.tabs.hidden.remove(i);
            let ask = (hidden.consoles.iter())
                .any(|c| c.is_busy() || c.may_hold_tx() || c.has_pending_edits());
            self.lend(&mut hidden);
            let saved = !ask && hidden.save_state();
            self.lend(&mut hidden);
            if !saved {
                self.tabs.hidden.push(hidden);
                return self.show_workspace(id, Then::CloseFor(self.workspace));
            }
        }
        self.tabs.ids.retain(|t| *t != id);
        self.save_open_workspaces();
        self.left_workspace(id);
    }

    /// Closes the tabs of the other workspaces, but those that would have to ask.
    fn close_other_workspaces(&mut self) {
        for id in self.tabs.ids.clone() {
            if id != self.workspace && self.next_workspace.is_none() {
                self.close_workspace(id);
            }
        }
    }

    // --------------------------------------------------------- those not shown

    /// Exchanges what the workspaces share, for `other` to use it; again, to take it back.
    fn lend(&mut self, other: &mut Self) {
        std::mem::swap(&mut self.workspaces, &mut other.workspaces);
        std::mem::swap(&mut self.query_history, &mut other.query_history);
        // Settings it uses while it isn't shown.
        other.keep_queries = self.keep_queries;
        other.max_rows = self.max_rows;
    }

    /// Does something in each of the loaded workspaces that are not shown.
    pub(super) fn with_hidden(&mut self, mut f: impl FnMut(&mut Self)) {
        let mut hidden = std::mem::take(&mut self.tabs.hidden);
        for other in &mut hidden {
            self.lend(other);
            f(other);
            self.lend(other);
        }
        self.tabs.hidden = hidden;
    }

    /// The results of what they run, and their files.
    pub(super) fn run_hidden(&mut self, ctx: &egui::Context) {
        self.with_hidden(|app| {
            app.check_open_files(ctx);
            app.handle_responses();
            app.autosave_consoles(Some(ctx), false);
        });
    }

    /// Something in a loaded workspace that isn't shown.
    pub(super) fn in_hidden<R>(&mut self, id: u64, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let (mut f, mut result) = (Some(f), None);
        self.with_hidden(|app| {
            if app.workspace == id
                && let Some(f) = f.take()
            {
                result = Some(f(app));
            }
        });
        result
    }

    /// One of those not shown that would lose a transaction if DataCraft quit.
    pub(super) fn hidden_with_tx(&self) -> Option<u64> {
        let open = |app: &&Self| (app.consoles.iter()).any(|c| c.may_hold_tx() || c.ending_tx);
        self.tabs.hidden.iter().find(open).map(|app| app.workspace)
    }

    /// The settings of the window, in a workspace that was opened with others.
    pub(super) fn take_settings(&mut self, settings: Settings) {
        self.ui_font_size = settings.ui_font_size();
        self.navigation.settings = settings.editor_settings.unwrap_or_default();
        self.object_browser.layout = settings.object_layout;
        self.object_browser.hide_information = settings.object_information_hidden;
        self.save_on_row_change = settings.save_on_row_change;
        self.dark = settings.islands_dark;
        self.custom_theme = settings.custom_theme;
        self.font_size = settings.font_size;
        self.fonts = settings.fonts;
        self.subpixel_text = settings.subpixel_text.unwrap_or(SUBPIXEL_TEXT_DEFAULT);
        self.max_rows = settings.max_rows;
        self.auto_complete = settings.auto_complete;
        self.show_explorer = settings.show_explorer;
        self.show_results = settings.show_results;
        self.services.tree = settings.show_console_list;
        self.show_files = settings.show_files;
        self.files.panel.all = settings.show_all_files;
        self.zoom = settings.zoom;
        self.lang = settings.lang;
        self.main_menu = settings.main_menu;
        self.projects_folder = settings.projects_folder;
        self.perf.mode = settings.render_mode;
        self.perf.show_stats = settings.show_frame_stats;
        self.check_updates = settings.check_updates;
        self.skipped_version = settings.skipped_version;
        self.grid = settings.grid;
        self.explorer.settings = settings.explorer_settings;
        self.text_weight = settings.text_weight;
        self.reopen_tabs = settings.reopen_tabs;
        self.keep_queries = settings.keep_queries;
        self.tabs.open_in = settings.open_workspace_in;
        for c in &mut self.consoles {
            if let Some(t) = &mut c.table {
                t.save_on_row_change = settings.save_on_row_change;
            }
        }
    }

    // ---------------------------------------------------------------- drawing

    /// The tabs of the open workspaces, under the title bar when there are several.
    pub(super) fn workspace_tabs(&mut self, ui: &mut Ui, bar: egui::Frame) {
        if self.tabs.ids.len() < 2 {
            return;
        }
        let (mut show, mut close, mut others, mut detach) = (None, None, None, None);
        egui::Panel::top("workspace_tabs")
            .exact_size(34.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(bar)
            .show(ui, |ui| {
                // As wide as the window, all the same; many of them scroll.
                let count = self.tabs.ids.len() as f32;
                let room = ui.available_width() - 4.0 - 2.0 * (count - 1.0);
                let width = (room / count).max(110.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                egui::ScrollArea::horizontal()
                    .id_salt("workspace_tabs")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(2.0);
                            for &id in &self.tabs.ids {
                                let (resp, closed, detached) = self.workspace_tab(ui, id, width);
                                if detached {
                                    detach = Some(id);
                                } else if closed || resp.middle_clicked() {
                                    close = Some(id);
                                } else if resp.clicked() {
                                    show = Some(id);
                                }
                                resp.context_menu(|ui| {
                                    theme::menu(ui);
                                    if self.has_windows()
                                        && ui.button(tr("Move to a new window")).clicked()
                                    {
                                        detach = Some(id);
                                        ui.close();
                                    }
                                    if ui.button(tr("Close")).clicked() {
                                        close = Some(id);
                                        ui.close();
                                    }
                                    if ui.button(tr("Close others")).clicked() {
                                        others = Some(id);
                                        ui.close();
                                    }
                                });
                            }
                        });
                    });
            });
        if [show, close, others, detach]
            .iter()
            .any(|act| act.is_some())
        {
            self.tabs.moving = None;
        }
        if let Some(id) = detach {
            self.move_to_window(id);
        } else if let Some(id) = close {
            self.close_workspace(id);
        } else if others == Some(self.workspace) {
            self.close_other_workspaces();
        } else if let Some(id) = others {
            self.show_workspace(id, Then::CloseOthers);
        } else if let Some(id) = show {
            self.show_workspace(id, Then::Nothing);
        }
    }

    fn workspace_tab(&self, ui: &mut Ui, id: u64, width: f32) -> (egui::Response, bool, bool) {
        let p = theme::pal(ui);
        let selected = id == self.workspace;
        let name = self.workspaces.get(id).map_or("", |w| w.name.as_str());
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name)
        });
        // The one shown is of the color of what is under it.
        let fill = if selected {
            p.island_bg
        } else if resp.hovered() {
            p.pressed
        } else {
            p.hover
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        let y = rect.center().y;
        let square = |x: f32| Rect::from_center_size(pos2(x, y), vec2(16.0, 16.0));
        let button = square(rect.left() + 14.0);
        let close = ui.interact(button, resp.id.with("close"), Sense::click());
        close.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Close workspace"))
        });
        let corner = square(rect.right() - 14.0);
        let detach = self.has_windows().then(|| {
            let detach = ui.interact(corner, resp.id.with("window"), Sense::click());
            detach.widget_info(|| {
                let name = tr("Move to a new window");
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name)
            });
            detach.on_hover_text(tr("Move to a new window"))
        });
        let on_detach = detach.as_ref().is_some_and(|d| d.hovered());
        let hovered = resp.hovered() || close.hovered() || on_detach;
        if hovered && detach.is_some() {
            if on_detach {
                ui.painter().rect_filled(corner.expand(1.0), 4.0, p.pressed);
            }
            let arrow = corner.shrink(1.0);
            icons::paint(ui.painter(), arrow, Ico::NewWindow, p.muted, &p, true);
        }
        if hovered {
            if close.hovered() {
                ui.painter().rect_filled(button.expand(1.0), 4.0, p.pressed);
            }
            let cross = button.shrink(2.0);
            icons::paint(ui.painter(), cross, Ico::Close, p.muted, &p, true);
        }
        let hidden = self.tabs.hidden.iter().find(|a| a.workspace == id);
        // What goes on where it can't be seen: a transaction, or something running.
        let color = hidden.and_then(|app| {
            if app.consoles.iter().any(|c| c.tx.is_some()) {
                return Some(p.warn);
            }
            let busy = app.consoles.iter().any(|c| c.is_busy());
            busy.then_some(p.accent)
        });
        if let Some(color) = color.filter(|_| !hovered || detach.is_none()) {
            ui.painter().circle_filled(corner.center(), 3.5, color);
        }
        let color = if selected { p.text } else { p.muted };
        let text = egui::WidgetText::from(RichText::new(name).color(color)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (width - 56.0).max(0.0),
            FontId::proportional(theme::ui_px(13.0)),
        );
        let at = rect.center() - text.size() / 2.0;
        ui.painter().galley(at, text, color);
        let detached = detach.is_some_and(|d| d.clicked());
        (resp, close.clicked(), detached)
    }

    /// "Open workspace in": this window, a new tab or a new window.
    pub(super) fn open_in_dialog(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        let Some((id, mut always)) = self.tabs.asking.take() else {
            return;
        };
        let name = self.workspaces.get(id).map_or("", |w| w.name.as_str());
        let windows = self.has_windows();
        let mut chosen = None;
        let resp = egui::Modal::new(egui::Id::new("open_workspace_in"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(if windows { 460.0 } else { 400.0 });
                ui.label(RichText::new(tr("Open workspace")).font(theme::bold(15.0)));
                ui.add_space(8.0);
                ui.label(trf(
                    "Where do you want to open “{name}”?",
                    &[("name", &name)],
                ));
                ui.add_space(10.0);
                theme::checkbox(ui, &mut always, tr("Don't ask again"))
                    .on_hover_text(tr("It can be changed in Settings → General"));
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if theme::primary_button(ui, tr("New tab")).clicked() {
                        chosen = Some(OpenIn::NewTab);
                    }
                    if windows && theme::secondary_button(ui, tr("New window")).clicked() {
                        chosen = Some(OpenIn::NewWindow);
                    }
                    if theme::secondary_button(ui, tr("This window")).clicked() {
                        chosen = Some(OpenIn::ThisWindow);
                    }
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        chosen = Some(OpenIn::Ask);
                    }
                });
            });
        let chosen = chosen.or(resp.should_close().then_some(OpenIn::Ask));
        match chosen {
            None => self.tabs.asking = Some((id, always)),
            Some(OpenIn::Ask) => self.files.forget_asked(),
            Some(open_in) => {
                if always {
                    self.tabs.open_in = open_in;
                }
                match open_in {
                    OpenIn::NewTab => self.show_workspace(id, Then::Nothing),
                    OpenIn::NewWindow => self.open_window(id),
                    _ => self.switch_workspace(id),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use egui_kittest::kittest::Queryable as _;

    fn frame(app: &mut DataCraftApp) {
        let ctx = egui::Context::default();
        app.change_workspace(&ctx);
        app.run_hidden(&ctx);
    }

    fn open(app: &mut DataCraftApp, id: u64) {
        app.open_workspace(id);
        frame(app);
    }

    #[test]
    fn a_workspace_in_another_tab_goes_on() {
        let folder = Folder::new();
        let (mut app, [first, _], shop) = app(&folder);
        app.tabs.open_in = OpenIn::NewTab;
        app.new_console(Some(first), None, "SELECT 'here'".into());
        let console = app.consoles[0].id;
        // As if it were running, with changes not sent: nothing of it is asked about.
        app.consoles[0].running = true;
        app.consoles[0].manual_tx = true;
        open(&mut app, shop);
        assert_eq!(
            (app.workspace, app.tabs.ids.as_slice()),
            (shop, &[1, shop][..])
        );
        assert_eq!(app.hidden_with_tx(), Some(1));
        app.max_rows = 5;
        app.dark = !app.dark;
        let dark = app.dark;
        app.new_console(None, None, "SELECT 'shop'".into());

        // It is saved while it isn't shown, with the list of workspaces of the window.
        app.with_hidden(|hidden| {
            hidden.consoles[0].text = "SELECT 'more'".into();
            assert!(hidden.workspaces.kept() && hidden.max_rows == 5);
            assert!(hidden.save_state());
        });
        let state = app.workspaces.file(1, "state.json").unwrap();
        assert!(std::fs::read_to_string(state).unwrap().contains("'more'"));

        app.open_workspace(1);
        frame(&mut app);
        assert_eq!(
            app.consoles[0].id, console,
            "the same tab, not a copy read again"
        );
        assert!(app.consoles[0].running && app.workspaces.kept());
        assert_eq!(
            (app.max_rows, app.dark),
            (5, dark),
            "the settings are the window's"
        );
        assert_eq!(app.tabs.hidden[0].consoles[0].text, "SELECT 'shop'");
        assert_eq!(folder.reopen().open_at_start(), [1, shop]);
    }

    #[test]
    fn closing_asks_in_the_workspace_that_would_lose_something() {
        let folder = Folder::new();
        let (mut app, _, shop) = app(&folder);
        app.tabs.open_in = OpenIn::NewTab;
        open(&mut app, shop);
        app.new_console(None, None, "SELECT 'shop'".into());
        app.consoles[0].running = true;
        open(&mut app, 1);
        app.close_workspace(shop);
        frame(&mut app);
        assert_eq!(
            (app.workspace, app.tabs.ids.len()),
            (shop, 2),
            "it says why"
        );
        assert!(app.status_msg.as_ref().is_some_and(|(_, error)| *error));

        app.consoles[0].running = false;
        open(&mut app, 1);
        app.close_workspace(shop);
        assert_eq!((app.workspace, app.tabs.ids.as_slice()), (1, &[1][..]));
        assert!(app.tabs.hidden.is_empty());
        app.close_workspace(1);
        assert!(app.next_workspace.is_none(), "the last one stays");
        open(&mut app, shop);
        assert_eq!(app.consoles[0].text, "SELECT 'shop'");
        app.close_workspace(shop);
        frame(&mut app);
        assert_eq!((app.workspace, app.tabs.ids.as_slice()), (1, &[1][..]));
    }

    #[test]
    fn quitting_asks_about_transactions_in_every_tab() {
        let folder = Folder::new();
        let (mut app, [first, _], shop) = app(&folder);
        app.tabs.open_in = OpenIn::NewTab;
        app.new_console(Some(first), None, "UPDATE t SET a = 1".into());
        app.consoles[0].manual_tx = true;
        app.consoles[0].running = true;
        open(&mut app, shop);
        let quit = |app: &mut DataCraftApp| {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            let window = input.viewports.entry(input.viewport_id).or_default();
            window.events.push(egui::ViewportEvent::Close);
            let mut out = ctx.run_ui(input, |ui| app.guard_quit(ui.ctx()));
            out.textures_delta.clear();
            app.change_workspace(&ctx);
        };
        quit(&mut app);
        assert_eq!(app.workspace, 1);
        assert!(app.tx_prompt.is_some() && !app.quit_confirmed);

        // Without it, nothing is asked.
        app.tx_prompt = None;
        app.consoles[0].running = false;
        open(&mut app, shop);
        quit(&mut app);
        assert!(app.workspace == shop && app.tx_prompt.is_none());
    }

    #[test]
    fn a_connection_changes_in_every_open_workspace() {
        let folder = Folder::new();
        let (mut app, [_, both], shop) = app(&folder);
        app.tabs.open_in = OpenIn::NewTab;
        open(&mut app, shop);
        app.new_console(Some(both), None, "SELECT 1".into());
        open(&mut app, 1);
        let mut cfg = app.conn(both).unwrap().cfg.clone();
        cfg.name = "renamed".into();
        app.save_connection(cfg);
        let name = |app: &DataCraftApp| app.tabs.hidden[0].conn(both).map(|c| c.cfg.name.clone());
        assert_eq!(name(&app).as_deref(), Some("renamed"));
        app.delete_connection(both);
        assert_eq!(name(&app), None);
        assert_eq!(app.tabs.hidden[0].consoles[0].conn, None);
        assert_eq!(app.tabs.hidden[0].consoles[0].text, "SELECT 1");
    }

    #[test]
    fn every_setting_goes_to_the_workspace_shown() {
        let settings = Settings {
            save_on_row_change: true,
            object_information_hidden: true,
            islands_dark: true,
            custom_theme: Some("Mine".into()),
            font_size: 17.0,
            interface_font_size: Some(18.0),
            subpixel_text: Some(!SUBPIXEL_TEXT_DEFAULT),
            max_rows: 7,
            auto_complete: false,
            show_explorer: false,
            show_results: false,
            show_console_list: false,
            show_files: true,
            show_all_files: true,
            zoom: 1.5,
            lang: Some(Lang::Es),
            show_frame_stats: true,
            check_updates: false,
            skipped_version: Some("9".into()),
            reopen_tabs: false,
            keep_queries: false,
            open_workspace_in: OpenIn::NewTab,
            ..Default::default()
        };
        let json = |s: &Settings| serde_json::to_value(s).unwrap();
        let mut app = super::super::tests::tabs_app();
        let before = json(&app.settings());
        let mut wanted = json(&settings);
        // Not the default of the app in the tests, but not changed here either.
        wanted["editor_settings"] = json(&Settings {
            editor_settings: Some(Default::default()),
            ..Default::default()
        })["editor_settings"]
            .clone();
        app.take_settings(settings);
        let after = json(&app.settings());
        assert_eq!(after, wanted);
        assert_ne!(after, before);
    }

    #[test]
    fn it_asks_where_to_open_and_remembers() {
        let folder = Folder::new();
        let (mut app, _, shop) = app(&folder);
        app.open_workspace(shop);
        assert!(app.modal_open() && app.next_workspace.is_none());
        let mut h = navigation::tests::harness(app);
        h.run_steps(3);
        h.get_by_label(tr("Don't ask again")).click();
        h.run_steps(2);
        h.get_by_label(tr("New tab")).click();
        h.run_steps(2);
        let ctx = h.ctx.clone();
        h.state_mut().change_workspace(&ctx);
        assert_eq!(h.state().workspace, shop);
        assert_eq!(h.state().tabs.open_in, OpenIn::NewTab);
        h.run_steps(3);
        h.get_by_label("Default").click();
        h.run_steps(2);
        h.state_mut().change_workspace(&ctx);
        assert_eq!(h.state().workspace, 1);
        h.run_steps(3);
    }
}
