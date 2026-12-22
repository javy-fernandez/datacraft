//! The "Commit" window: the changed files of a repository, what changed in each, and the message.

use super::*;
use crate::git::{Change, Repo};
use crate::ui::diff::Diff;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// Bigger files are not compared.
const BIGGEST: u64 = 8 * 1024 * 1024;

type Compared = Result<Diff, String>;

#[derive(Default)]
pub(super) struct State {
    window: Option<Window>,
    /// What was written for a commit not made yet, of each repository.
    messages: HashMap<PathBuf, String>,
    /// One being made. It goes on if the window is closed.
    committing: Option<mpsc::Receiver<Result<String, String>>>,
}

struct Window {
    repo: Repo,
    /// Every changed file, once Git gave them.
    listing: Option<mpsc::Receiver<Option<Repo>>>,
    checked: BTreeSet<PathBuf>,
    selected: Option<PathBuf>,
    comparing: Option<mpsc::Receiver<Compared>>,
    compared: Option<Compared>,
    message: String,
    error: Option<String>,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.window.is_some()
    }
}

fn in_background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// What came from the background, once. `None`: not yet. A thread that broke gives `broken`.
fn take<T>(from: &mut Option<mpsc::Receiver<T>>, broken: impl FnOnce() -> T) -> Option<T> {
    let answer = match from.as_ref()?.try_recv() {
        Ok(answer) => answer,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => broken(),
    };
    *from = None;
    Some(answer)
}

fn compare(repo: &Repo, path: &Path) -> Compared {
    let not_text = || tr("Not a text file, or too big to compare").to_owned();
    let now = if repo.changes.get(path) == Some(&Change::Deleted) {
        Vec::new()
    } else {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if size.len() > BIGGEST || !size.is_file() {
            return Err(not_text());
        }
        std::fs::read(path).map_err(|e| e.to_string())?
    };
    let text = |bytes: Vec<u8>| {
        let fits = bytes.len() as u64 <= BIGGEST && !bytes.contains(&0);
        let text = fits.then(|| String::from_utf8(bytes).ok()).flatten();
        text.ok_or_else(not_text)
    };
    Ok(Diff::new(&text(repo.committed(path)?)?, &text(now)?))
}

impl Window {
    fn select(&mut self, ctx: &egui::Context, path: PathBuf) {
        let repo = self.repo.clone();
        self.selected = Some(path.clone());
        self.compared = None;
        self.comparing = Some(in_background(ctx, move || compare(&repo, &path)));
    }

    /// Takes what the background gave.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(repo) = take(&mut self.listing, || None) {
            match repo {
                Some(repo) => self.repo = repo,
                None => self.error = Some(tr("Git was not found").into()),
            }
            // As in JetBrains' IDEs, what is not in Git is added only when asked.
            let ready = self.repo.changes.iter();
            let ready = ready.filter(|(_, c)| !matches!(c, Change::Untracked | Change::Conflict));
            self.checked = ready.map(|(path, _)| path.clone()).collect();
            // It may have been asked for a folder.
            let asked = self.selected.take();
            let mut files = self.repo.changes.keys();
            let first = files.clone().next().cloned();
            let found = asked.and_then(|a| files.find(|f| f.starts_with(&a)).cloned());
            if let Some(path) = &found {
                let conflict = self.repo.changes[path] == Change::Conflict;
                if !conflict {
                    self.checked.insert(path.clone());
                }
            }
            if let Some(path) = found.or(first) {
                self.select(ctx, path);
            }
        }
        let broken = || Err(tr("Not a text file, or too big to compare").into());
        if let Some(compared) = take(&mut self.comparing, broken) {
            self.compared = Some(compared);
        }
    }

    fn files(&mut self, ui: &mut Ui, height: f32) {
        let p = theme::pal(ui);
        let ready = |c: &Change| *c != Change::Conflict;
        let all = self.repo.changes.values().filter(|c| ready(c)).count();
        let mut every = all > 0 && self.checked.len() == all;
        let title = format!("{} ({}/{all})", tr("Changed files"), self.checked.len());
        ui.add_enabled_ui(all > 0, |ui| {
            if theme::checkbox(ui, &mut every, title).changed() {
                let files = self.repo.changes.iter().filter(|(_, c)| every && ready(c));
                self.checked = files.map(|(path, _)| path.clone()).collect();
            }
        });
        ui.add_space(2.0);
        let mut select = None;
        let row = 24.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("commit_files")
            .auto_shrink([false, false])
            .max_height(height)
            .show_rows(ui, row, self.repo.changes.len(), |ui, range| {
                let files = self.repo.changes.iter().skip(range.start);
                for (path, change) in files.take(range.len()) {
                    let size = vec2(ui.available_width(), row);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let shown = path.strip_prefix(&self.repo.root).unwrap_or(path);
                    let name = shown.file_name().unwrap_or_default().to_string_lossy();
                    let folder = shown.parent().unwrap_or(Path::new("")).to_string_lossy();
                    let resp = ui.interact(rect, ui.id().with(path), Sense::click());
                    let selected = self.selected.as_ref() == Some(path);
                    resp.widget_info(|| {
                        let kind = egui::WidgetType::SelectableLabel;
                        egui::WidgetInfo::selected(kind, true, selected, &*name)
                    });
                    if selected {
                        ui.painter().rect_filled(rect, 5.0, p.selection_inactive);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 5.0, p.row_hover);
                    }
                    let mut checked = self.checked.contains(path);
                    let mark = egui::UiBuilder::new()
                        .max_rect(rect.with_min_x(rect.left() + 4.0))
                        .layout(egui::Layout::left_to_right(egui::Align::Center));
                    ui.scope_builder(mark, |ui| {
                        ui.set_max_width(20.0);
                        ui.add_enabled_ui(ready(change), |ui| {
                            if theme::checkbox(ui, &mut checked, "").changed() {
                                if checked {
                                    self.checked.insert(path.clone());
                                } else {
                                    self.checked.remove(path);
                                }
                            }
                        });
                    });
                    let painter = ui.painter_at(rect);
                    let name = painter.text(
                        pos2(rect.left() + 28.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(theme::ui_px(13.0)),
                        p.change(*change),
                    );
                    painter.text(
                        pos2(name.right() + 8.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        folder,
                        FontId::proportional(theme::ui_px(12.0)),
                        p.muted,
                    );
                    if resp.clicked() {
                        select = Some(path.clone());
                    }
                    let about = format!("{}\n{}", shown.display(), about(*change));
                    resp.on_hover_text(about);
                }
            });
        if let Some(path) = select {
            self.select(ui.ctx(), path);
        }
    }

    fn diff(&mut self, ui: &mut Ui) {
        let p = theme::pal(ui);
        let Some(path) = &self.selected else {
            return;
        };
        let shown = path.strip_prefix(&self.repo.root).unwrap_or(path);
        ui.horizontal(|ui| {
            ui.label(RichText::new(shown.display().to_string()).color(p.text));
            if let Some(Ok(diff)) = &self.compared {
                ui.label(RichText::new(format!("+{}", diff.added)).color(p.ok));
                ui.label(RichText::new(format!("−{}", diff.removed)).color(p.error));
            }
        });
        ui.add_space(4.0);
        let sql = crate::ui::files::is_sql(path);
        let say = |ui: &mut Ui, text: &str| {
            ui.centered_and_justified(|ui| ui.label(RichText::new(text).color(p.muted)));
        };
        match &mut self.compared {
            None => {
                ui.centered_and_justified(|ui| ui.spinner());
            }
            Some(Err(e)) => say(ui, e),
            Some(Ok(diff)) if diff.is_empty() => say(ui, tr("The text is the same")),
            Some(Ok(diff)) => diff.show(ui, sql),
        }
    }
}

/// What a file's color means.
pub(super) fn about(change: Change) -> &'static str {
    match change {
        Change::Modified => tr("Modified"),
        Change::Added => tr("Added"),
        Change::Deleted => tr("Deleted"),
        Change::Conflict => tr("Merge conflict"),
        Change::Untracked => tr("Not in Git"),
    }
}

impl DataCraftApp {
    /// Opens the window for a repository, at one of its files.
    pub(super) fn open_commit(&mut self, ctx: &egui::Context, repo: Repo, at: Option<PathBuf>) {
        // What is on the disk is committed: what is in the tabs has to be there.
        self.autosave_consoles(None, true);
        let asked = repo.clone();
        let message = self.commit.messages.get(&repo.root).cloned();
        self.commit.window = Some(Window {
            listing: Some(in_background(ctx, move || asked.every_file())),
            checked: BTreeSet::new(),
            selected: at,
            comparing: None,
            compared: None,
            message: message.unwrap_or_default(),
            error: None,
            repo,
        });
    }

    /// The end of a commit, with the window open or not.
    pub(super) fn poll_commit(&mut self) {
        let broken = || Err(tr("Git was not found").into());
        match take(&mut self.commit.committing, broken) {
            None => return,
            Some(Ok(id)) => {
                if let Some(window) = self.commit.window.take() {
                    self.commit.messages.remove(&window.repo.root);
                }
                self.info(trf("Committed: {commit}", &[("commit", &id)]));
            }
            Some(Err(e)) => match &mut self.commit.window {
                Some(window) => window.error = Some(e),
                None => self.error(trf("Could not commit: {error}", &[("error", &e)])),
            },
        }
        self.git.ask_again();
    }

    pub(super) fn commit_window(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        let Some(window) = &mut self.commit.window else {
            return;
        };
        window.poll(ctx);
        let committing = self.commit.committing.is_some();
        let screen = ctx.content_rect();
        let size = vec2(
            1160.0_f32.min(screen.width() - 80.0),
            720.0_f32.min(screen.height() - 90.0),
        );
        let resp = egui::Modal::new(egui::Id::new("commit"))
            .frame(frame)
            .show(ctx, |ui| {
                let p = theme::pal(ui);
                ui.set_width(size.x);
                ui.horizontal(|ui| {
                    let title = trf("Commit to {branch}", &[("branch", &window.repo.head)]);
                    ui.label(RichText::new(title).font(theme::title(15.0)));
                    if window.listing.is_some() {
                        ui.spinner();
                    }
                });
                ui.add_space(8.0);
                let body = vec2(size.x, size.y - 84.0);
                let columns = egui::Layout::left_to_right(egui::Align::Min);
                ui.allocate_ui_with_layout(body, columns, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let down = egui::Layout::top_down(egui::Align::Min);
                    let side = 300.0_f32.min(size.x * 0.35);
                    ui.allocate_ui_with_layout(vec2(side, body.y), down, |ui| {
                        ui.set_width(side);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.scope(|ui| window.files(ui, body.y - 160.0));
                        ui.add_space(10.0);
                        let hint = RichText::new(tr("Commit message")).color(p.muted);
                        egui::ScrollArea::vertical()
                            .id_salt("commit_message")
                            .max_height(110.0)
                            .show(ui, |ui| {
                                let field = egui::TextEdit::multiline(&mut window.message)
                                    .id_salt("commit_message_text")
                                    .hint_text(hint)
                                    .desired_rows(5)
                                    .desired_width(f32::INFINITY)
                                    .margin(vec2(8.0, 6.0));
                                ui.add(field);
                            });
                    });
                    ui.add_space(16.0);
                    let space = vec2(ui.available_width(), body.y);
                    ui.allocate_ui_with_layout(space, down, |ui| {
                        ui.set_min_size(space);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        window.diff(ui);
                    });
                });
                ui.add_space(12.0);
                let ready = !window.checked.is_empty() && !window.message.trim().is_empty();
                let ready = ready && !committing && window.listing.is_none();
                let mut close = false;
                let mut commit =
                    ready && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
                let buttons = egui::Layout::right_to_left(egui::Align::Center);
                ui.allocate_ui_with_layout(vec2(size.x, 28.0), buttons, |ui| {
                    ui.add_enabled_ui(ready, |ui| {
                        let label = tr("Commit");
                        let resp = theme::primary_button(ui, label);
                        let keys = crate::shortcuts::format("⌘↩");
                        commit |= resp.on_hover_text(keys).clicked();
                    });
                    close = theme::secondary_button(ui, tr("Close")).clicked();
                    if committing {
                        ui.spinner();
                    }
                    let error = window.error.as_ref().or(window.repo.error.as_ref());
                    if let Some(error) = error {
                        let text = RichText::new(error.replace('\n', "  ")).color(p.error);
                        let line = egui::Layout::left_to_right(egui::Align::Center);
                        ui.with_layout(line, |ui| {
                            ui.add(egui::Label::new(text).truncate())
                                .on_hover_text(error);
                        });
                    }
                });
                (commit, close)
            });
        let (commit, close) = resp.inner;
        if commit {
            window.error = None;
            let repo = window.repo.clone();
            let files: Vec<PathBuf> = window.checked.iter().cloned().collect();
            let message = window.message.trim().to_owned();
            self.commit.committing =
                Some(in_background(ctx, move || repo.commit(&files, &message)));
        }
        if close || resp.should_close() {
            let window = self.commit.window.take();
            if let Some(w) = window {
                self.commit.messages.insert(w.repo.root, w.message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use crate::git::tests::run;
    use egui_kittest::kittest::Queryable as _;

    /// Runs frames until the background is done.
    fn settle(h: &mut egui_kittest::Harness<'_, DataCraftApp>) {
        for _ in 0..500 {
            h.run_steps(1);
            h.state_mut().poll_commit();
            let state = &h.state().commit;
            let window = state.window.as_ref();
            let busy = window.is_some_and(|w| w.listing.is_some() || w.comparing.is_some());
            if !busy && state.committing.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(2);
    }

    #[test]
    fn the_checked_files_are_committed() {
        let folder = Folder::new();
        let (mut app, _, _) = app(&folder);
        let project = folder.0.join("shop");
        std::fs::create_dir_all(project.join("drafts")).unwrap();
        run(&project, &["init", "-q", "-b", "main"]);
        run(&project, &["config", "user.name", "Test"]);
        run(&project, &["config", "user.email", "test@example.com"]);
        run(&project, &["config", "commit.gpgsign", "false"]);
        std::fs::write(project.join("prices.sql"), "SELECT 1").unwrap();
        run(&project, &["add", "."]);
        run(&project, &["commit", "-q", "-m", "first"]);
        std::fs::write(project.join("prices.sql"), "SELECT 2").unwrap();
        std::fs::write(project.join("drafts/idea.sql"), "SELECT 3").unwrap();
        app.add_folder(project.clone());
        // What is typed and not on the disk yet is committed too.
        app.open_file(&project.join("prices.sql"));
        app.consoles[0].text = "SELECT 22".into();
        let read = || crate::git::read(std::slice::from_ref(&project)).unwrap();
        let mut h = navigation::tests::harness(app);
        h.run_steps(2);
        let ctx = h.ctx.clone();
        h.state_mut().open_commit(&ctx, read().remove(0), None);
        settle(&mut h);
        let window = h.state().commit.window.as_ref().unwrap();
        assert_eq!(window.repo.changes.len(), 2);
        let checked: Vec<_> = window.checked.iter().collect();
        assert_eq!(checked, [&project.join("prices.sql")], "not the new one");
        assert!(h.query_by_label("Commit to main").is_some());

        h.get_by_label("idea.sql").click();
        settle(&mut h);
        let window = h.state_mut().commit.window.as_mut().unwrap();
        assert_eq!(window.selected, Some(project.join("drafts/idea.sql")));
        assert_eq!(window.checked.len(), 1);
        let diff = window.compared.as_ref().unwrap().as_ref().unwrap();
        assert_eq!((diff.added, diff.removed), (1, 0));

        // Without a message it is not possible; closed, the message stays.
        h.get_by_label("Commit").click();
        h.run_steps(2);
        assert!(h.state().commit.committing.is_none());
        let window = h.state_mut().commit.window.as_mut().unwrap();
        window.message = "Prices".into();
        h.run_steps(2);
        h.get_by_label("Close").click();
        h.run_steps(2);
        assert!(!h.state().commit.is_open());
        h.state_mut().open_commit(&ctx, read().remove(0), None);
        settle(&mut h);
        h.get_by_label("Commit").click();
        settle(&mut h);
        assert!(!h.state().commit.is_open());
        let changes = read().remove(0).changes;
        let left: Vec<_> = changes.into_iter().collect();
        assert_eq!(left, [(project.join("drafts"), Change::Untracked)]);
        let on_disk = std::fs::read_to_string(project.join("prices.sql")).unwrap();
        assert_eq!(on_disk, "SELECT 22");
        assert!(h.state().commit.messages.is_empty());
    }
}
