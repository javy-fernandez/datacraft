//! The Settings window: pages on the left, their options on the right, and a search over all.

use super::*;
use crate::ui::grid_settings::{self, GridSettings, RowHeight};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Appearance,
    Editor,
    Grid,
    Explorer,
    General,
    Keymap,
}

impl Page {
    const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Editor,
        Self::Grid,
        Self::Explorer,
        Self::General,
        Self::Keymap,
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Appearance => tr("Appearance"),
            Self::Editor => tr("Editor"),
            Self::Grid => tr("Data grid"),
            Self::Explorer => tr("Database Explorer"),
            Self::General => tr("General"),
            Self::Keymap => tr("Keyboard shortcuts"),
        }
    }

    /// What the search looks through: the names of the page's options.
    fn options(self) -> Vec<&'static str> {
        match self {
            Self::Appearance => vec![
                tr("Theme"),
                tr("Language"),
                "Language",
                tr("Zoom"),
                tr("Interface font"),
                tr("Antialiasing"),
                tr("Text weight"),
                tr("Rendering"),
                tr("Show frame statistics"),
            ],
            Self::Editor => vec![
                tr("Editor font"),
                tr("Show completions while typing"),
                tr("Show line numbers"),
                tr("Wrap long lines"),
                tr("Show information on hover"),
                tr("Insert keywords in lowercase"),
            ],
            Self::Grid => vec![
                tr("Font size"),
                tr("Row height"),
                tr("Striped rows"),
                tr("Text for NULL"),
                tr("Rows per page"),
                tr("Open tables with the Information panel"),
                tr("Save on row change"),
            ],
            Self::Explorer => vec![
                tr("Row height"),
                tr("Open tables with a single click"),
                tr("Show the number of objects"),
            ],
            Self::General => vec![
                tr("Reopen the last tabs at startup"),
                tr("Open a workspace in"),
                tr("Keep the query history"),
                tr("Check for updates at startup"),
            ],
            Self::Keymap => shortcut_sections()
                .into_iter()
                .flat_map(|(_, rows)| rows)
                .map(|(label, _)| label)
                .collect(),
        }
    }

    fn matches(self, query: &str) -> bool {
        found(self.title(), query) || self.options().iter().any(|o| found(o, query))
    }
}

/// Every option and its page; the shortcuts are found as actions.
pub(super) fn all_options() -> Vec<(Page, &'static str)> {
    (Page::ALL.into_iter())
        .filter(|page| *page != Page::Keymap)
        .flat_map(|page| page.options().into_iter().map(move |name| (page, name)))
        .collect()
}

#[derive(Default)]
pub(super) struct Window {
    pub page: Page,
    query: String,
}

/// Whether the search is in `text`. An empty search is in everything.
fn found(text: &str, query: &str) -> bool {
    text.to_lowercase().contains(&query.trim().to_lowercase())
}

/// An option: its name on the left, marked when the search finds it, and its control.
fn option(ui: &mut Ui, query: &str, name: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let left = ui.cursor().left();
        label(ui, query, name);
        ui.add_space((left + 190.0 - ui.cursor().left()).max(0.0));
        control(ui);
    });
}

fn label(ui: &mut Ui, query: &str, name: &str) {
    let mut text = RichText::new(name);
    if !query.trim().is_empty() && found(name, query) {
        text = text.background_color(theme::pal(ui).search_match);
    }
    ui.label(text);
}

fn check(ui: &mut Ui, query: &str, value: &mut bool, name: &str) -> egui::Response {
    let mut text = RichText::new(name);
    if !query.trim().is_empty() && found(name, query) {
        text = text.background_color(theme::pal(ui).search_match);
    }
    theme::checkbox(ui, value, text)
}

/// The current choice, opening the menu to change it.
fn picker(ui: &mut Ui, current: &str, menu: impl FnOnce(&mut Ui)) -> egui::Response {
    let arrow = RichText::new("⏷").size(10.0);
    let button = egui::Button::new(current)
        .right_text(arrow)
        .min_size(vec2(160.0, 0.0));
    let resp = ui.add(button);
    egui::Popup::menu(&resp).show(menu);
    resp
}

type Section = (&'static str, Vec<(&'static str, &'static str)>);

/// Every shortcut, by area.
fn shortcut_sections() -> Vec<Section> {
    let mut sections = vec![
        (
            tr("General"),
            vec![
                (tr("Search everywhere"), "⇧⇧"),
                (tr("New console"), "⇧⌘N"),
                (tr("Reopen closed tab"), "⇧⌘T"),
                (tr("Settings…"), "⌥⌘S"),
                (tr("Quit"), "⌘Q"),
                (tr("Zoom In"), "⌘+"),
                (tr("Zoom Out"), "⌘-"),
                (tr("Reset (100%)"), "⌘0"),
                (tr("Increase"), "⌥⌘+"),
                (tr("Decrease"), "⌥⌘-"),
            ],
        ),
        (
            tr("Edit"),
            vec![
                (tr("Undo"), "⌘Z"),
                (tr("Redo"), "⇧⌘Z"),
                (tr("Cut"), "⌘X"),
                (tr("Copy"), "⌘C"),
                (tr("Paste"), "⌘V"),
                (tr("Select all"), "⌘A"),
            ],
        ),
        (
            tr("SQL editor"),
            vec![
                (tr("Run statement"), "⌘↩"),
                (tr("Run all"), "⇧⌘↩"),
                (tr("Explain Plan"), "⇧⌘E"),
                (tr("Reformat Code"), "⌥⌘L"),
                (tr("Comment with Line Comment"), "⌘/"),
                (tr("Duplicate Line or Selection"), "⌘D"),
                (
                    tr("Delete Line"),
                    if cfg!(target_os = "macos") {
                        "⌘⌫"
                    } else {
                        "Ctrl+Y"
                    },
                ),
                (tr("Find…"), "⌘F"),
                (tr("Replace…"), "⌘R"),
                (tr("Query History"), "⌥⌘E"),
                (tr("Show completions"), "Ctrl+Space"),
                (tr("Next match"), "⌘G / F3"),
                (tr("Previous match"), "⇧⌘G / ⇧F3"),
            ],
        ),
        (
            tr("Database Explorer"),
            vec![
                (tr("Edit Table Data"), "F4"),
                (tr("Show DDL"), "⌘B"),
                (tr("Rename…"), "F2"),
                (tr("Refresh"), "F5"),
            ],
        ),
        (
            tr("Results panel"),
            vec![
                (tr("Find…"), "⌘F"),
                (tr("Reload data"), "⌘R"),
                (tr("Submit changes"), "⌘S"),
                (tr("Undo"), "⌘Z"),
                (tr("Clone Row"), "⌘D"),
                (tr("Add row"), "⌘N / Insert"),
                (tr("Delete row"), "⌘Delete"),
                (tr("Record View"), "⇧↩"),
                (tr("Edit cell"), "Enter / F2 / ⌘↩"),
                (tr("View Value"), "⌥Click"),
                (tr("Select all"), "⌘A"),
                (tr("Set NULL"), "Delete"),
                (tr("Move between cells"), "Arrows / Tab / ⇧Tab"),
                (tr("Extend selection"), "⇧Arrows"),
                (tr("First or last column"), "⌘Left / ⌘Right / Home / End"),
                (tr("First or last row"), "⌘Up / ⌘Down / ⌘Home / ⌘End"),
                (tr("First or last row"), "⌘Page Up / ⌘Page Down"),
                (tr("Move by page"), "Page Up / Page Down"),
                (tr("Discard current record changes"), "Esc"),
            ],
        ),
    ];
    if !cfg!(target_os = "macos") {
        sections[0].1.insert(2, (tr("Close tab"), "⌘F4"));
    }
    let navigation = console::navigation::ACTIONS
        .iter()
        .filter(|(_, _, keys)| !keys.is_empty())
        .map(|&(_, label, keys)| (tr(label), keys))
        .collect();
    sections.push((tr("Navigation"), navigation));
    if cfg!(target_os = "macos") {
        sections.push((
            "macOS",
            vec![
                (tr("Settings…"), "⌘,"),
                (tr("Open SQL script…"), "⌘O"),
                (tr("Save console as…"), "⇧⌘S"),
                (tr("Close tab"), "⌘W"),
            ],
        ));
    }
    sections
}

impl DataCraftApp {
    pub(super) fn open_settings(&mut self, page: Page) {
        self.settings = Window {
            page,
            query: String::new(),
        };
        self.show_settings = true;
    }

    /// Settings with an option found.
    pub(super) fn open_setting(&mut self, page: Page, name: &str) {
        self.open_settings(page);
        self.settings.query = name.to_string();
    }

    pub(super) fn settings_window(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        if !self.show_settings {
            return;
        }
        let screen = ctx.content_rect();
        let size = vec2(
            760.0_f32.min(screen.width() - 60.0),
            520.0_f32.min(screen.height() - 80.0),
        );
        let resp = egui::Modal::new(egui::Id::new("settings"))
            .frame(frame)
            .show(ctx, |ui| {
                let p = theme::pal(ui);
                ui.set_width(size.x);
                ui.label(RichText::new(tr("Settings")).font(theme::bold(15.0)));
                ui.add_space(8.0);
                let body = vec2(size.x, size.y - 80.0);
                ui.allocate_ui_with_layout(
                    body,
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.allocate_ui_with_layout(
                            vec2(180.0, body.y),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| self.settings_pages(ui),
                        );
                        let x = ui.cursor().left() + 10.0;
                        ui.painter().vline(
                            x,
                            ui.max_rect().y_range(),
                            egui::Stroke::new(1.0, p.separator),
                        );
                        ui.add_space(22.0);
                        let width = ui.available_width();
                        ui.allocate_ui_with_layout(
                            vec2(width, body.y),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                                egui::ScrollArea::vertical()
                                    .id_salt(("settings_page", self.settings.page as u8))
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| self.settings_page(ui));
                            },
                        );
                    },
                );
                ui.add_space(12.0);
                let mut close = false;
                ui.horizontal(|ui| {
                    if self.settings.page != Page::Keymap
                        && theme::secondary_button(ui, tr("Restore defaults")).clicked()
                    {
                        self.restore_settings();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = theme::primary_button(ui, tr("Close")).clicked();
                    });
                });
                close
            });
        if resp.inner || resp.should_close() {
            self.show_settings = false;
        }
    }

    /// The search field and the pages it leaves.
    fn settings_pages(&mut self, ui: &mut Ui) {
        let p = theme::pal(ui);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.settings.query)
                .hint_text(RichText::new(tr("Search settings")).color(p.muted))
                .desired_width(180.0)
                .margin(vec2(8.0, 4.0)),
        );
        ui.add_space(8.0);
        let pages: Vec<Page> = Page::ALL
            .into_iter()
            .filter(|page| page.matches(&self.settings.query))
            .collect();
        if search.changed()
            && !pages.contains(&self.settings.page)
            && let Some(page) = pages.first()
        {
            self.settings.page = *page;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        for page in &pages {
            let (rect, resp) = ui.allocate_exact_size(vec2(180.0, 28.0), Sense::click());
            let selected = self.settings.page == *page;
            if selected {
                ui.painter().rect_filled(rect, 6.0, p.selection);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 6.0, p.row_hover);
            }
            ui.painter().text(
                pos2(rect.left() + 10.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                page.title(),
                theme::title(13.0),
                p.text,
            );
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    true,
                    selected,
                    page.title(),
                )
            });
            if resp.clicked() {
                self.settings.page = *page;
            }
        }
        if pages.is_empty() {
            ui.label(RichText::new(tr("No matches")).color(p.muted));
        }
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        let query = self.settings.query.clone();
        match self.settings.page {
            Page::Appearance => self.appearance_settings(ui, &query),
            Page::Editor => self.editor_settings(ui, &query),
            Page::Grid => self.grid_settings(ui, &query),
            Page::Explorer => {
                let settings = &mut self.explorer.settings;
                row_height(ui, &query, &mut settings.row_height);
                let name = tr("Open tables with a single click");
                check(ui, &query, &mut settings.single_click, name);
                let name = tr("Show the number of objects");
                check(ui, &query, &mut settings.counts, name);
            }
            Page::General => {
                let name = tr("Reopen the last tabs at startup");
                check(ui, &query, &mut self.reopen_tabs, name).on_hover_text(tr(
                    "Consoles whose text is not saved to a file are always reopened",
                ));
                if self.workspaces.kept() {
                    option(ui, &query, tr("Open a workspace in"), |ui| {
                        for (open_in, name) in workspace_tabs::OpenIn::choices() {
                            if open_in == workspace_tabs::OpenIn::NewWindow && !self.has_windows() {
                                continue;
                            }
                            ui.radio_value(&mut self.tabs.open_in, open_in, name);
                        }
                    });
                }
                let name = tr("Keep the query history");
                let mut keep = self.keep_queries;
                check(ui, &query, &mut keep, name).on_hover_text(tr(
                    "On this computer only, without statements that hold a password. When off, the file is deleted and the history lasts until DataCraft closes",
                ));
                self.set_keep_queries(keep);
                check(
                    ui,
                    &query,
                    &mut self.check_updates,
                    tr("Check for updates at startup"),
                );
            }
            Page::Keymap => keymap(ui, &query),
        }
    }

    fn appearance_settings(&mut self, ui: &mut Ui, query: &str) {
        option(ui, query, tr("Theme"), |ui| {
            let theme = match &self.custom_theme {
                Some(name) => name.clone(),
                None if self.dark => "Islands Dark".into(),
                None => "Islands Light".into(),
            };
            picker(ui, &theme, |ui| self.theme_menu(ui));
        });
        // Also in English, so it can be found from a language the user can't read.
        let language = if i18n::lang() == Lang::En {
            "Language".to_string()
        } else {
            format!("{} / Language", tr("Language"))
        };
        option(ui, query, &language, |ui| {
            picker(ui, i18n::lang().native_name(), |ui| self.language_menu(ui));
        });
        if !cfg!(target_os = "macos") {
            option(ui, query, tr("Main menu"), |ui| {
                let choices = MainMenu::choices();
                let current = choices.iter().find(|(menu, _)| *menu == self.main_menu);
                picker(ui, current.map_or("", |(_, name)| name), |ui| {
                    theme::menu(ui);
                    for (menu, name) in choices {
                        if ui.radio(self.main_menu == menu, name).clicked() {
                            self.main_menu = menu;
                            ui.close();
                        }
                    }
                });
            });
        }
        option(ui, query, tr("Zoom"), |ui| {
            picker(ui, &zoom_label(self.zoom), |ui| self.zoom_menu(ui));
        });
        option(ui, query, tr("Interface font"), |ui| {
            let fonts = crate::ui::fonts::families(ui.ctx()).map(|f| &f.all);
            font_combo(
                ui,
                "ui_font",
                &mut self.fonts.ui,
                theme::default_ui_font(),
                &font_names(theme::INTER, fonts),
            );
            ui.add(size_value(
                &mut self.ui_font_size,
                UI_FONT_MIN..=UI_FONT_MAX,
            ));
        });
        self.ui_font_size = self.ui_font_size.round();
        fonts_loading(ui);
        if self.subpixel_supported {
            let before = self.subpixel_text;
            option(ui, query, tr("Antialiasing"), |ui| {
                let names = [(true, tr("Subpixel")), (false, tr("Greyscale"))];
                let current = names[usize::from(!self.subpixel_text)].1;
                picker(ui, current, |ui| {
                    theme::menu(ui);
                    for (subpixel, name) in names {
                        if ui.radio(self.subpixel_text == subpixel, name).clicked() {
                            self.subpixel_text = subpixel;
                            ui.close();
                        }
                    }
                })
                .on_hover_text(tr(
                    "Subpixel text is sharper on screens at 100 % scale, like ClearType on Windows",
                ));
            });
            if self.subpixel_text != before {
                self.subpixel_text_changed();
            }
        }
        let before = self.text_weight;
        option(ui, query, tr("Text weight"), |ui| {
            for (weight, name) in [
                (theme::TextWeight::Light, tr("Light")),
                (theme::TextWeight::Normal, tr("Normal")),
                (theme::TextWeight::Strong, tr("Strong")),
            ] {
                ui.radio_value(&mut self.text_weight, weight, name);
            }
        });
        if self.text_weight != before {
            self.text_weight_changed();
        }
        ui.add_space(4.0);
        ui.separator();
        self.perf.settings_ui(ui);
    }

    fn text_weight_changed(&mut self) {
        theme::set_text_weight(self.text_weight);
        self.applied_dark = None;
    }

    /// The default interface size goes with subpixel text; a picked one stays.
    fn subpixel_text_changed(&mut self) {
        let default = self.ui_font_size == theme::default_ui_font_size();
        theme::set_subpixel_rendering(self.subpixel_text);
        if default {
            self.ui_font_size = theme::default_ui_font_size();
        }
    }

    fn editor_settings(&mut self, ui: &mut Ui, query: &str) {
        option(ui, query, tr("Editor font"), |ui| {
            let fonts = crate::ui::fonts::families(ui.ctx()).map(|f| &f.mono);
            font_combo(
                ui,
                "editor_font",
                &mut self.fonts.editor,
                theme::JETBRAINS_MONO,
                &font_names(theme::JETBRAINS_MONO, fonts),
            );
            ui.add(size_value(&mut self.font_size, 8.0..=32.0));
        });
        self.font_size = self.font_size.round();
        fonts_loading(ui);
        check(
            ui,
            query,
            &mut self.auto_complete,
            tr("Show completions while typing"),
        );
        check(
            ui,
            query,
            &mut self.navigation.settings.line_numbers,
            tr("Show line numbers"),
        );
        let editor = &mut self.navigation.settings;
        check(ui, query, &mut editor.word_wrap, tr("Wrap long lines"));
        let name = tr("Show information on hover");
        check(ui, query, &mut editor.hover, name);
        let name = tr("Insert keywords in lowercase");
        check(ui, query, &mut editor.lowercase_keywords, name);
    }

    fn grid_settings(&mut self, ui: &mut Ui, query: &str) {
        option(ui, query, tr("Font size"), |ui| {
            ui.add(
                egui::DragValue::new(&mut self.grid.font_size)
                    .range(grid_settings::FONT_MIN..=grid_settings::FONT_MAX)
                    .speed(0.05)
                    .fixed_decimals(1)
                    .suffix(" pt"),
            );
        });
        self.grid = std::mem::take(&mut self.grid).valid();
        row_height(ui, query, &mut self.grid.row_height);
        check(ui, query, &mut self.grid.striped, tr("Striped rows"));
        option(ui, query, tr("Text for NULL"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.grid.null_text)
                    .char_limit(20)
                    .desired_width(144.0),
            );
        });
        option(ui, query, tr("Rows per page"), |ui| {
            ui.add(
                egui::DragValue::new(&mut self.max_rows)
                    .range(1..=1_000_000)
                    .speed(10),
            )
            .on_hover_text(tr("Also the most rows a query in a console returns"));
        });
        let name = tr("Open tables with the Information panel");
        check(ui, query, &mut self.grid.information, name);
        let mut save = self.save_on_row_change;
        if check(ui, query, &mut save, tr("Save on row change")).changed() {
            self.set_save_on_row_change(save);
        }
    }

    fn set_save_on_row_change(&mut self, value: bool) {
        self.save_on_row_change = value;
        for tab in self.consoles.iter_mut().filter_map(|c| c.table.as_mut()) {
            tab.save_on_row_change = value;
        }
    }

    /// The defaults of the page shown.
    fn set_keep_queries(&mut self, keep: bool) {
        if self.keep_queries != keep {
            self.keep_queries = keep;
            let demo = std::env::var("DATACRAFT_DEMO").is_ok_and(|v| !v.is_empty());
            if !demo {
                self.query_history.save_to(query_history_file(), keep);
            }
        }
    }

    fn restore_settings(&mut self) {
        let defaults = Settings::default();
        match self.settings.page {
            Page::Appearance => {
                self.pick_theme(defaults.islands_dark, None);
                self.main_menu = defaults.main_menu;
                self.zoom = defaults.zoom;
                self.fonts.ui = None;
                self.subpixel_text = SUBPIXEL_TEXT_DEFAULT && self.subpixel_supported;
                theme::set_subpixel_rendering(self.subpixel_text);
                self.ui_font_size = theme::default_ui_font_size();
                self.text_weight = defaults.text_weight;
                self.text_weight_changed();
                self.perf.mode = defaults.render_mode;
                self.perf.show_stats = defaults.show_frame_stats;
            }
            Page::Editor => {
                self.fonts.editor = None;
                self.font_size = defaults.font_size;
                self.auto_complete = defaults.auto_complete;
                let editor = console::navigation::Settings::default();
                let settings = &mut self.navigation.settings;
                settings.line_numbers = editor.line_numbers;
                settings.word_wrap = editor.word_wrap;
                settings.hover = editor.hover;
                settings.lowercase_keywords = editor.lowercase_keywords;
            }
            Page::Grid => {
                self.grid = GridSettings::default();
                self.max_rows = defaults.max_rows;
                self.set_save_on_row_change(defaults.save_on_row_change);
            }
            Page::Explorer => self.explorer.settings = defaults.explorer_settings,
            Page::General => {
                self.reopen_tabs = defaults.reopen_tabs;
                self.tabs.open_in = defaults.open_workspace_in;
                self.set_keep_queries(defaults.keep_queries);
                self.check_updates = defaults.check_updates;
            }
            Page::Keymap => {}
        }
    }
}

fn row_height(ui: &mut Ui, query: &str, value: &mut RowHeight) {
    option(ui, query, tr("Row height"), |ui| {
        for (height, name) in [
            (RowHeight::Compact, tr("Compact")),
            (RowHeight::Normal, tr("Normal")),
            (RowHeight::Comfortable, tr("Comfortable")),
        ] {
            ui.radio_value(value, height, name);
        }
    });
}

/// The bundled font and the installed ones.
fn font_names(bundled: &str, installed: Option<&Vec<String>>) -> Vec<String> {
    let mut names = vec![bundled.to_owned()];
    names.extend(installed.into_iter().flatten().cloned());
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn size_value(value: &mut f32, range: std::ops::RangeInclusive<f32>) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .range(range)
        .speed(0.1)
        .fixed_decimals(0)
        .suffix(" pt")
}

fn fonts_loading(ui: &mut Ui) {
    if crate::ui::fonts::families(ui.ctx()).is_none() {
        let muted = theme::pal(ui).muted;
        ui.label(
            RichText::new(tr("Reading the installed fonts…"))
                .small()
                .color(muted),
        );
    }
}

/// The shortcuts, or only the ones the search finds.
fn keymap(ui: &mut Ui, query: &str) {
    let muted = theme::pal(ui).muted;
    // The page's own name shows it whole.
    let query = if found(Page::Keymap.title(), query) {
        ""
    } else {
        query
    };
    for (section, rows) in shortcut_sections() {
        let rows: Vec<_> = rows.iter().filter(|(name, _)| found(name, query)).collect();
        if rows.is_empty() {
            continue;
        }
        ui.label(RichText::new(section).color(muted));
        for (name, keys) in rows {
            ui.horizontal(|ui| {
                label(ui, query, name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(18.0);
                    ui.label(
                        RichText::new(crate::shortcuts::format(keys))
                            .monospace()
                            .color(muted),
                    );
                });
            });
        }
        ui.add_space(8.0);
    }
    if query.trim().is_empty() {
        ui.label(tr("Numbered bookmarks: Ctrl+Shift+0…9. On Windows/Linux, Ctrl+G also opens Go to Line when Find is closed."));
    }
}
