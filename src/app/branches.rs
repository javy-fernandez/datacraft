//! The menu of the branch, in the title bar: the branches to change to, and what is sent to the
//! server and brought from it.

use super::*;
use crate::git::{Branch, Branches, Repo};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc;

const ROW: f32 = 24.0;

#[derive(Default)]
pub(super) struct Menu {
    query: String,
    focus: bool,
    reading: Option<mpsc::Receiver<Result<Branches, String>>>,
    branches: Option<Result<Branches, String>>,
    /// Folders that are not as they start.
    toggled: HashSet<String>,
}

/// Asked for a new branch.
pub(super) struct NewBranch {
    repo: Repo,
    name: String,
    focus: bool,
}

enum Row<'a> {
    /// A folder of branches: its place, name and whether it is open.
    Folder(String, &'a str, bool),
    Branch(&'a Branch, &'a str),
}

enum Chosen {
    Update,
    Commit,
    Push,
    New,
    Fetch,
    Switch(Branch),
}

/// Branches as a tree, by the parts of their names. `at`: where in the tree they are.
fn tree<'a>(
    branches: Vec<(&'a str, &'a Branch)>,
    at: &str,
    depth: usize,
    toggled: &HashSet<String>,
    rows: &mut Vec<(usize, Row<'a>)>,
) {
    let mut folders: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    let mut leaves = Vec::new();
    for (name, branch) in branches {
        match name.split_once('/') {
            Some((folder, rest)) => folders.entry(folder).or_default().push((rest, branch)),
            None => leaves.push((name, branch)),
        }
    }
    for (name, inside) in folders {
        let place = format!("{at}/{name}");
        let open = !toggled.contains(&place);
        rows.push((depth, Row::Folder(place.clone(), name, open)));
        if open {
            tree(inside, &place, depth + 1, toggled, rows);
        }
    }
    leaves.sort_by_key(|(name, _)| *name);
    rows.extend(leaves.into_iter().map(|(n, b)| (depth, Row::Branch(b, n))));
}

impl Menu {
    fn open(&mut self, ctx: &egui::Context, repo: &Repo) {
        self.query.clear();
        self.focus = true;
        self.branches = None;
        let repo = repo.clone();
        self.reading = Some(commit::in_background(ctx, move || repo.branches()));
    }

    fn rows(&self) -> Vec<(usize, Row<'_>)> {
        let mut rows = Vec::new();
        let Some(Ok(branches)) = &self.branches else {
            return rows;
        };
        let words: Vec<_> = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        if !words.is_empty() {
            let found = branches.all.iter().filter(|b| {
                let name = b.name.to_lowercase();
                words.iter().all(|w| name.contains(w))
            });
            rows.extend(found.map(|b| (0, Row::Branch(b, b.name.as_str()))));
            return rows;
        }
        let recent = (branches.recent.iter())
            .filter_map(|name| branches.all.iter().find(|b| !b.remote && b.name == *name))
            .map(|b| (b.name.as_str(), b))
            .collect::<Vec<_>>();
        let of = |remote: bool| {
            let some = branches.all.iter().filter(move |b| b.remote == remote);
            some.map(|b| (b.name.as_str(), b)).collect::<Vec<_>>()
        };
        for (key, name, of) in [
            ("recent", tr("Recent"), recent),
            ("local", tr("Local branches"), of(false)),
            ("remote", tr("Remote branches"), of(true)),
        ] {
            if of.is_empty() {
                continue;
            }
            // Those of the server are many, and wanted less often.
            let open = self.toggled.contains(key) == (key == "remote");
            rows.push((0, Row::Folder(key.into(), name, open)));
            if !open {
            } else if key == "recent" {
                rows.extend(of.into_iter().map(|(n, b)| (1, Row::Branch(b, n))));
            } else {
                tree(of, key, 1, &self.toggled, &mut rows);
            }
        }
        rows
    }

    fn list(&mut self, ui: &mut Ui) -> Option<Branch> {
        let p = theme::pal(ui);
        match &self.branches {
            None => {
                ui.vertical_centered(|ui| ui.spinner());
                return None;
            }
            Some(Err(e)) => {
                ui.add(egui::Label::new(RichText::new(e).color(p.error)).wrap());
                return None;
            }
            Some(Ok(_)) => {}
        }
        let rows = self.rows();
        if rows.is_empty() {
            if self.query.trim().is_empty() {
                return None; // Before the first commit.
            }
            ui.label(RichText::new(tr("No matches")).color(p.muted));
            return None;
        }
        let (mut chosen, mut toggle) = (None, None);
        let room = (ui.ctx().content_rect().height() - 300.0).max(ROW * 4.0);
        let height = (rows.len() as f32 * ROW).min(ROW * 18.0).min(room);
        ui.spacing_mut().item_spacing.y = 0.0;
        // The menu was small while they were read, and would stay so.
        let (_, space) = ui.allocate_space(vec2(ui.available_width(), height));
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(space));
        egui::ScrollArea::vertical()
            .id_salt("branches")
            .max_height(height)
            .show_rows(ui, ROW, rows.len(), |ui, range| {
                for (i, (depth, row)) in rows.iter().enumerate().skip(range.start).take(range.len())
                {
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let resp = ui.interact(rect, ui.id().with(i), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 5.0, p.row_hover);
                    }
                    let y = rect.center().y;
                    let x = rect.left() + 6.0 + *depth as f32 * 16.0;
                    let icon = |x: f32, icon: Ico, color| {
                        let at = Rect::from_center_size(pos2(x + 8.0, y), vec2(16.0, 16.0));
                        icons::paint(ui.painter(), at, icon, color, &p, true);
                    };
                    let font = FontId::proportional(theme::ui_px(13.0));
                    let small = FontId::proportional(theme::ui_px(12.0));
                    let name = match row {
                        Row::Folder(_, name, _) => *name,
                        Row::Branch(_, name) => *name,
                    };
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name)
                    });
                    match row {
                        Row::Folder(place, name, open) => {
                            let arrow = if *open {
                                Ico::ChevronDown
                            } else {
                                Ico::ChevronRight
                            };
                            icon(x, arrow, p.muted);
                            let section = !place.contains('/');
                            if !section {
                                icon(x + 20.0, Ico::Folder, p.icon);
                            }
                            let left = x + if section { 22.0 } else { 42.0 };
                            let color = if section { p.muted } else { p.text };
                            let align = egui::Align2::LEFT_CENTER;
                            (ui.painter_at(rect)).text(pos2(left, y), align, name, font, color);
                            if resp.clicked() {
                                toggle = Some(place.clone());
                            }
                        }
                        Row::Branch(b, name) => {
                            // On the line of the folders' icons.
                            let x = if self.query.trim().is_empty() {
                                x + 20.0
                            } else {
                                x
                            };
                            let mark = if b.current { Ico::Apply } else { Ico::Branch };
                            icon(x, mark, if b.current { p.ok } else { p.icon });
                            let painter = ui.painter_at(rect.shrink2(vec2(6.0, 0.0)));
                            let text = painter.text(
                                pos2(x + 22.0, y),
                                egui::Align2::LEFT_CENTER,
                                name,
                                font,
                                p.text,
                            );
                            let mut right = text.right() + 8.0;
                            for (count, arrow, color) in
                                [(b.ahead, '↑', p.ok), (b.behind, '↓', p.db_icon)]
                            {
                                if count > 0 {
                                    let at = pos2(right, y);
                                    let text = format!("{arrow}{count}");
                                    let align = egui::Align2::LEFT_CENTER;
                                    let shown = painter.text(at, align, text, small.clone(), color);
                                    right = shown.right() + 6.0;
                                }
                            }
                            // Its branch on the server, if it fits.
                            let galley = painter.layout_no_wrap(b.upstream.clone(), small, p.muted);
                            let left = rect.right() - 8.0 - galley.size().x;
                            if left > right + 8.0 {
                                let top = y - galley.size().y / 2.0;
                                painter.galley(pos2(left, top), galley, p.muted);
                            }
                            if resp.clicked() && !b.current {
                                chosen = Some((*b).clone());
                            }
                            let mut about = b.name.clone();
                            if !b.upstream.is_empty() {
                                about = format!("{about}\n{}", b.upstream);
                            }
                            resp.on_hover_text(about);
                        }
                    }
                }
            });
        if let Some(place) = toggle
            && !self.toggled.remove(&place)
        {
            self.toggled.insert(place);
        }
        chosen
    }
}

impl DataCraftApp {
    /// The branch, in the title bar.
    pub(super) fn branch_button(&mut self, ui: &mut Ui) {
        let Some(repo) = self.shown_repo().cloned() else {
            return;
        };
        let p = theme::pal(ui);
        let busy = self.git_busy();
        let mut name: String = repo.head.chars().take(40).collect();
        if name.len() < repo.head.len() {
            name.push('…');
        }
        if repo.error.is_some() {
            name = "Git".into();
        }
        for (count, arrow) in [(repo.ahead, '↑'), (repo.behind, '↓')] {
            if count > 0 {
                name.push_str(&format!(" {arrow}{count}"));
            }
        }
        let font = FontId::proportional(theme::ui_px(13.0));
        let resp = theme::flat_button(ui, Some(Ico::Branch), &name, font, true, true);
        if busy {
            ui.add(egui::Spinner::new().size(14.0));
        }
        let mut about = vec![if repo.on_branch || repo.error.is_some() {
            tr("Git branch").to_owned()
        } else {
            tr("Git: a commit, not a branch").to_owned()
        }];
        about.push(repo.root.display().to_string());
        if repo.ahead > 0 {
            let count = [("count", &repo.ahead as _)];
            about.push(trf("Commits to push: {count}", &count));
        }
        if repo.behind > 0 {
            let count = [("count", &repo.behind as _)];
            about.push(trf("Commits to pull: {count}", &count));
        }
        let resp = resp.on_hover_text(about.join("\n"));
        if resp.clicked() {
            self.branches.open(ui.ctx(), &repo);
        }
        let menu = &mut self.branches;
        let broken = || Err(tr("Git was not found").into());
        if let Some(branches) = commit::take(&mut menu.reading, broken) {
            menu.branches = Some(branches);
        }
        let mut chosen = None;
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                theme::menu(ui);
                ui.set_width(400.0);
                if let Some(error) = &repo.error {
                    ui.add(egui::Label::new(RichText::new(error).color(p.error)).wrap());
                    return;
                }
                ui.horizontal(|ui| {
                    let hint = RichText::new(tr("Search branches")).color(p.muted);
                    let field = egui::TextEdit::singleline(&mut menu.query)
                        .hint_text(hint)
                        .desired_width(ui.available_width() - 34.0)
                        .margin(vec2(8.0, 5.0));
                    let field = ui.add(field);
                    if std::mem::take(&mut menu.focus) {
                        field.request_focus();
                    }
                    if field.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && !menu.query.trim().is_empty()
                        && !busy
                    {
                        let first = menu.rows().into_iter().find_map(|(_, r)| match r {
                            Row::Branch(b, _) if !b.current => Some(b.clone()),
                            _ => None,
                        });
                        chosen = first.map(Chosen::Switch);
                    }
                    let fetch = tr("Ask the server for news");
                    if theme::icon_button(ui, Ico::Refresh, !busy, fetch).clicked() {
                        chosen = Some(Chosen::Fetch);
                    }
                });
                if menu.query.trim().is_empty() {
                    ui.separator();
                    let mut item = |ui: &mut Ui, enabled, label: &str, keys: &str, what| {
                        let mut button = egui::Button::new(label);
                        if !keys.is_empty() {
                            button = button.shortcut_text(crate::shortcuts::format(keys));
                        }
                        if ui.add_enabled(enabled, button).clicked() {
                            chosen = Some(what);
                        }
                    };
                    let old = !repo.commit.is_empty();
                    let push = repo.on_branch && old && (repo.ahead > 0 || !repo.upstream);
                    let update = repo.upstream && !busy;
                    item(ui, update, tr("Update Project"), "", Chosen::Update);
                    item(ui, true, tr("Commit…"), "⌘K", Chosen::Commit);
                    item(ui, push && !busy, tr("Push"), "", Chosen::Push);
                    ui.separator();
                    item(ui, !busy, tr("New Branch…"), "", Chosen::New);
                }
                ui.separator();
                let branch = ui.scope(|ui| menu.list(ui)).inner;
                if let Some(branch) = branch.filter(|_| !busy) {
                    chosen = Some(Chosen::Switch(branch));
                }
                if chosen.is_some() {
                    ui.close();
                }
            });
        if let Some(chosen) = chosen {
            self.branch_chosen(ui.ctx(), repo, chosen);
        }
    }

    fn branch_chosen(&mut self, ctx: &egui::Context, repo: Repo, chosen: Chosen) {
        match chosen {
            Chosen::Commit => self.open_commit(ctx, repo, None),
            Chosen::Push => self.push(ctx, repo),
            Chosen::New => {
                self.new_branch = Some(NewBranch {
                    repo,
                    name: String::new(),
                    focus: true,
                });
            }
            Chosen::Fetch => self.git_work(ctx, repo, |repo| {
                repo.fetch()?;
                Ok(tr("The branches are up to date with the server").to_owned())
            }),
            Chosen::Update => self.git_work(ctx, repo, |repo| {
                repo.update()?;
                Ok(tr("The project is up to date").to_owned())
            }),
            Chosen::Switch(branch) => self.git_work(ctx, repo, move |repo| {
                let name = repo.switch(&branch)?;
                Ok(trf("Now on {branch}", &[("branch", &name)]))
            }),
        }
    }

    /// Asks for the name of a new branch, and says what Git could not do.
    pub(super) fn branch_dialogs(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        if let Some(problem) = &self.git.problem {
            let resp = egui::Modal::new(egui::Id::new("git_problem"))
                .frame(frame)
                .show(ctx, |ui| {
                    ui.set_width(520.0);
                    ui.label(RichText::new(tr("Git could not do it")).font(theme::title(15.0)));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            let text = RichText::new(problem).font(FontId::monospace(12.0));
                            ui.add(egui::Label::new(text).wrap());
                        });
                    ui.add_space(16.0);
                    let right = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(right, |ui| theme::primary_button(ui, tr("Close")).clicked())
                        .inner
                });
            if resp.inner || resp.should_close() {
                self.git.problem = None;
            }
        }
        let Some(mut dialog) = self.new_branch.take() else {
            return;
        };
        let mut done = None;
        let resp = egui::Modal::new(egui::Id::new("new_branch"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(tr("New Branch")).font(theme::title(15.0)));
                let from = trf("From {branch}", &[("branch", &dialog.repo.head)]);
                ui.label(RichText::new(from).color(theme::pal(ui).muted));
                ui.add_space(8.0);
                let field = egui::TextEdit::singleline(&mut dialog.name)
                    .hint_text(tr("Name"))
                    .desired_width(f32::INFINITY)
                    .margin(vec2(8.0, 5.0));
                let field = ui.add(field);
                if std::mem::take(&mut dialog.focus) {
                    field.request_focus();
                }
                let named = !dialog.name.trim().is_empty();
                if named && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    done = Some(true);
                }
                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_enabled_ui(named, |ui| {
                        if theme::primary_button(ui, tr("Create")).clicked() {
                            done = Some(true);
                        }
                    });
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
            });
        if resp.should_close() {
            done = Some(false);
        }
        match done {
            None => self.new_branch = Some(dialog),
            Some(false) => {}
            Some(true) => {
                let name = dialog.name.trim().to_owned();
                self.git_work(ctx, dialog.repo, move |repo| {
                    repo.create_branch(&name)?;
                    Ok(trf("Now on {branch}", &[("branch", &name)]))
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use crate::git::tests::run;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    fn settle(h: &mut Harness<'_, DataCraftApp>) {
        for _ in 0..500 {
            h.run_steps(1);
            let ctx = h.ctx.clone();
            h.state_mut().poll_commit(&ctx);
            if h.state().branches.reading.is_none() && !h.state().git_busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(2);
    }

    fn head(project: &std::path::Path) -> Repo {
        let folders = [project.to_owned()];
        crate::git::read(&folders).unwrap().remove(0)
    }

    #[test]
    fn the_branch_is_changed_from_the_title_bar() {
        let folder = Folder::new();
        let (mut app, _, _) = app(&folder);
        let project = folder.0.join("shop");
        std::fs::create_dir(&project).unwrap();
        run(&project, &["init", "-q", "-b", "main"]);
        std::fs::write(project.join("a.sql"), "1").unwrap();
        run(&project, &["add", "."]);
        run(&project, &["commit", "-q", "-m", "first"]);
        run(&project, &["branch", "feat/prices"]);
        app.add_folder(project.clone());
        app.files.panel.repos = vec![head(&project)];
        let mut h = navigation::tests::harness(app);
        h.get_by_label("main").click();
        h.run_steps(1);
        settle(&mut h);
        // By folder; a closed one hides its branches.
        h.get_by_label("feat").click();
        h.run_steps(2);
        assert!(h.query_by_label("prices").is_none());
        h.state_mut().branches.query = "PRI".into();
        h.run_steps(2);
        assert!(h.query_by_label("New Branch…").is_none());
        h.get_by_label("feat/prices").click();
        h.run_steps(1);
        settle(&mut h);
        assert_eq!(head(&project).head, "feat/prices");
        assert_eq!(h.state().git.problem, None);

        h.state_mut().files.panel.repos = vec![head(&project)];
        h.run_steps(2);
        h.get_by_label("feat/prices").click();
        h.run_steps(1);
        settle(&mut h);
        h.get_by_label("New Branch…").click();
        h.run_steps(2);
        h.state_mut().new_branch.as_mut().unwrap().name = "bad name".into();
        h.run_steps(2);
        h.get_by_label("Create").click();
        h.run_steps(1);
        settle(&mut h);
        assert!(h.state().git.problem.is_some() && h.state().modal_open());
        assert!(h.query_by_label("Git could not do it").is_some());
        assert_eq!(head(&project).head, "feat/prices");
    }
}
