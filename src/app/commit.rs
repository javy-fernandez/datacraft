//! The "Commit" panel: the changed files of a repository and the message, on the left; what changed
//! in one of them is shown in a tab of the central area.

use super::*;
use crate::git::{Change, Repo};
use crate::ui::diff::Diff;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;

/// Bigger files are not compared.
const BIGGEST: u64 = 8 * 1024 * 1024;
const MESSAGE: f32 = 120.0;

type Compared = Result<Diff, String>;
/// What a comparison was made of: the commit, and the file as it was then.
type Stamp = (String, Option<(Option<SystemTime>, u64)>, Option<Change>);

#[derive(Default)]
pub(super) struct State {
    /// The panel is shown, in the place of the explorer.
    pub shown: bool,
    /// The repository in it, with every changed file.
    repo: Option<Repo>,
    listing: Option<mpsc::Receiver<Option<Repo>>>,
    /// The answer of Git that `listing` came after.
    listed: u64,
    checked: BTreeSet<PathBuf>,
    /// The groups that are closed: changes and files not in Git.
    closed: [bool; 2],
    /// To show once the files are known; it may be a folder.
    asked: Option<PathBuf>,
    /// What was written for a commit not made yet, of each repository.
    messages: HashMap<PathBuf, String>,
    amend: bool,
    /// The last commit's message, to change it.
    reading: Option<mpsc::Receiver<Result<String, String>>>,
    /// The one that was put in the field.
    amended: Option<String>,
    working: Option<mpsc::Receiver<Done>>,
    error: Option<String>,
    /// The height of what is under the files, as it was last drawn.
    under: f32,
    diff: Option<DiffTab>,
    /// Files to bring back to the last commit, once it is confirmed.
    rollback: Option<(Repo, Vec<PathBuf>)>,
}

/// How a commit ended, and the push after it if there was one.
struct Done {
    root: PathBuf,
    commit: Option<Result<String, String>>,
    push: Option<Result<(), String>>,
    /// Another thing that was asked, and what to say of it.
    other: Option<Result<String, String>>,
}

struct DiffTab {
    repo: Repo,
    path: PathBuf,
    comparing: Option<mpsc::Receiver<Compared>>,
    compared: Option<Compared>,
    stamp: Stamp,
    active: bool,
    /// What it was opened over: as with the dashboards, another tab brought forward hides it.
    over: Option<(usize, usize)>,
    over_objects: bool,
}

impl State {
    /// Asking whether to lose the changes of some files.
    pub fn asking(&self) -> bool {
        self.rollback.is_some()
    }

    /// The files the button of the panel would bring back: those checked, or else the one whose
    /// changes are in sight.
    fn to_roll_back(&self) -> Vec<PathBuf> {
        let Some(repo) = &self.repo else {
            return Vec::new();
        };
        let mut files: Vec<_> = self.checked.iter().cloned().collect();
        if files.is_empty() {
            let shown = self.diff.iter().filter(|d| d.active);
            files.extend(shown.map(|d| d.path.clone()));
        }
        files.retain(|path| repo.can_roll_back(path));
        files
    }

    /// The tab with the changes is the one in sight.
    pub fn diff_shown(&self) -> bool {
        self.diff.as_ref().is_some_and(|d| d.active)
    }

    /// Another tab is brought forward.
    pub fn hide_diff(&mut self) {
        if let Some(diff) = &mut self.diff {
            diff.active = false;
        }
    }

    /// The name of its tab.
    pub fn diff_title(&self) -> Option<String> {
        let name = self.diff.as_ref()?.path.file_name()?;
        Some(name.to_string_lossy().into_owned())
    }
}

pub(super) fn in_background<T: Send + 'static>(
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
pub(super) fn take<T>(
    from: &mut Option<mpsc::Receiver<T>>,
    broken: impl FnOnce() -> T,
) -> Option<T> {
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

/// What tells that a file has to be compared again.
fn stamp(repo: &Repo, path: &Path) -> Stamp {
    let file = std::fs::metadata(path).ok();
    let file = file.map(|m| (m.modified().ok(), m.len()));
    (repo.commit.clone(), file, repo.changes.get(path).copied())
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

/// The files of a group: 0 for the changed ones, 1 for those not in Git.
fn group(repo: &Repo, which: usize) -> impl Iterator<Item = (&PathBuf, &Change)> {
    let files = repo.changes.iter();
    files.filter(move |(_, c)| (**c == Change::Untracked) == (which == 1))
}

/// A row of the list.
enum Row<'a> {
    Group(usize),
    File(&'a Path, Change),
}

impl State {
    fn show_diff(&mut self, ctx: &egui::Context, path: PathBuf) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let was = self.diff.take();
        let mut tab = DiffTab {
            stamp: stamp(&repo, &path),
            comparing: None,
            compared: None,
            active: true,
            over: None,
            over_objects: was.as_ref().is_some_and(|d| d.active && d.over_objects),
            repo,
            path,
        };
        if let Some(was) = was
            && was.active
        {
            tab.over = was.over;
        }
        tab.compare(ctx);
        self.diff = Some(tab);
    }

    /// Takes the list of files that came.
    fn list(&mut self, ctx: &egui::Context, repo: Option<Repo>) {
        let Some(repo) = repo else {
            self.error = Some(tr("Git was not found").into());
            return;
        };
        self.checked.retain(|path| {
            let change = repo.changes.get(path);
            change.is_some_and(|c| *c != Change::Conflict)
        });
        if let Some(diff) = &mut self.diff
            && diff.repo.root == repo.root
        {
            if repo.changes.contains_key(&diff.path) {
                diff.repo = repo.clone();
                let now = stamp(&repo, &diff.path);
                if diff.stamp != now {
                    diff.stamp = now;
                    diff.compare(ctx);
                }
            } else {
                diff.path = PathBuf::new(); // Closed by whoever has the tabs.
            }
        }
        self.repo = Some(repo);
        if let Some(asked) = self.asked.take() {
            let files = self.repo.iter().flat_map(|r| r.changes.keys());
            let found = files.into_iter().find(|f| f.starts_with(&asked)).cloned();
            if let Some(path) = found {
                self.show_diff(ctx, path);
            }
        }
    }

    /// The files, by group.
    fn files(&mut self, ui: &mut Ui, height: f32) {
        let p = theme::pal(ui);
        let Some(repo) = &self.repo else {
            return;
        };
        let mut rows = Vec::new();
        for which in [0, 1] {
            if group(repo, which).next().is_some() {
                rows.push(Row::Group(which));
                if !self.closed[which] {
                    let files = group(repo, which).map(|(path, c)| Row::File(path, *c));
                    rows.extend(files);
                }
            }
        }
        if rows.is_empty() {
            let text = if self.listing.is_some() {
                String::new()
            } else {
                tr("No changes").to_owned()
            };
            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                ui.centered_and_justified(|ui| ui.label(RichText::new(text).color(p.muted)));
            });
            return;
        }
        let in_diff = self.diff.as_ref().map(|d| d.path.clone());
        let mut select = None;
        let mut rollback = None;
        let row = 24.0;
        let checked = &mut self.checked;
        let closed = &mut self.closed;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("commit_files")
            .auto_shrink([false, false])
            .max_height(height)
            .show_rows(ui, row, rows.len(), |ui, range| {
                for r in &rows[range] {
                    let size = vec2(ui.available_width(), row);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let back = rect.shrink2(vec2(6.0, 1.0));
                    let id = match r {
                        Row::Group(which) => ui.id().with(which),
                        Row::File(path, _) => ui.id().with(path),
                    };
                    let resp = ui.interact(rect, id, Sense::click());
                    let selected =
                        matches!(r, Row::File(path, _) if in_diff.as_deref() == Some(path));
                    if selected {
                        ui.painter().rect_filled(back, 5.0, p.selection_inactive);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(back, 5.0, p.row_hover);
                    }
                    let indent = if matches!(r, Row::Group(_)) {
                        28.0
                    } else {
                        46.0
                    };
                    let mark = egui::UiBuilder::new()
                        .max_rect(rect.with_min_x(rect.left() + indent))
                        .layout(egui::Layout::left_to_right(egui::Align::Center));
                    let check = |ui: &mut Ui, value: &mut bool, some: bool, enabled: bool| {
                        ui.scope_builder(mark.clone(), |ui| {
                            ui.set_max_width(20.0);
                            ui.add_enabled_ui(enabled, |ui| {
                                theme::checkbox_of(ui, value, some, "").changed()
                            })
                            .inner
                        })
                        .inner
                    };
                    let (name, color, more) = match r {
                        Row::Group(which) => {
                            let files = || group(repo, *which);
                            let able = || files().filter(|(_, c)| **c != Change::Conflict);
                            let all = able().count();
                            let some = able().filter(|(f, _)| checked.contains(*f)).count();
                            let mut every = all > 0 && some == all;
                            if check(ui, &mut every, some > 0 && some < all, all > 0) {
                                // Of some, a click leaves all.
                                for (path, _) in able() {
                                    if some < all {
                                        checked.insert(path.clone());
                                    } else {
                                        checked.remove(path);
                                    }
                                }
                            }
                            let arrow = Rect::from_center_size(
                                pos2(rect.left() + 18.0, rect.center().y),
                                vec2(14.0, 14.0),
                            );
                            let icon = if closed[*which] {
                                Ico::ChevronRight
                            } else {
                                Ico::ChevronDown
                            };
                            icons::paint(ui.painter(), arrow, icon, p.muted, &p, true);
                            if resp.clicked() {
                                closed[*which] = !closed[*which];
                            }
                            let name = if *which == 0 {
                                tr("Changes")
                            } else {
                                tr("Not in Git")
                            };
                            (name.to_owned(), p.text, files().count().to_string())
                        }
                        Row::File(path, change) => {
                            let mut on = checked.contains(*path);
                            if check(ui, &mut on, false, *change != Change::Conflict) {
                                if on {
                                    checked.insert(path.to_path_buf());
                                } else {
                                    checked.remove(*path);
                                }
                            }
                            if resp.clicked() {
                                select = Some(path.to_path_buf());
                            }
                            let shown = path.strip_prefix(&repo.root).unwrap_or(path);
                            let name = shown.file_name().unwrap_or_default();
                            let folder = shown.parent().unwrap_or(Path::new(""));
                            let name = name.to_string_lossy().into_owned();
                            (name, p.change(*change), folder.display().to_string())
                        }
                    };
                    resp.widget_info(|| {
                        let kind = egui::WidgetType::SelectableLabel;
                        egui::WidgetInfo::selected(kind, true, selected, &name)
                    });
                    let painter = ui.painter_at(back);
                    let mut left = rect.left() + indent + 24.0;
                    if let Row::File(path, _) = r {
                        let at = Rect::from_center_size(
                            pos2(left + 7.0, rect.center().y),
                            vec2(16.0, 16.0),
                        );
                        let icon = crate::ui::files::icon(path);
                        icons::paint(&painter, at, icon, p.icon, &p, true);
                        left += 21.0;
                    }
                    let name = painter.text(
                        pos2(left, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(theme::ui_px(13.0)),
                        color,
                    );
                    painter.text(
                        pos2(name.right() + 8.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        more,
                        FontId::proportional(theme::ui_px(12.0)),
                        p.muted,
                    );
                    if let Row::File(path, change) = r {
                        let shown = path.strip_prefix(&repo.root).unwrap_or(path);
                        resp.context_menu(|ui| {
                            theme::menu(ui);
                            if ui.button(tr("Show changes…")).clicked() {
                                select = Some(path.to_path_buf());
                                ui.close();
                            }
                            let able = repo.can_roll_back(path);
                            let label = egui::Button::new(tr("Rollback…"));
                            if ui.add_enabled(able, label).clicked() {
                                rollback = Some((repo.clone(), vec![path.to_path_buf()]));
                                ui.close();
                            }
                        });
                        resp.on_hover_text(format!("{}\n{}", shown.display(), about(*change)));
                    }
                }
            });
        if rollback.is_some() {
            self.rollback = rollback;
        }
        if let Some(path) = select {
            self.show_diff(ui.ctx(), path);
        }
    }

    /// The message and the buttons. Gives whether to commit, and whether to push after it.
    fn under(&mut self, ui: &mut Ui) -> Option<bool> {
        let p = theme::pal(ui);
        let repo = self.repo.as_ref()?;
        let busy = self.working.is_some();
        let message = self.messages.entry(repo.root.clone()).or_default();
        let old = !repo.commit.is_empty();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(old && !busy, |ui| {
                let amend = theme::checkbox(ui, &mut self.amend, tr("Amend the last commit"));
                if amend.changed() {
                    if self.amend && message.trim().is_empty() {
                        let repo = repo.clone();
                        let read = move || repo.last_message();
                        self.reading = Some(in_background(ui.ctx(), read));
                    } else if !self.amend && self.amended.take().as_ref() == Some(&*message) {
                        message.clear();
                    }
                }
            });
        });
        if self.amend && repo.upstream && repo.ahead == 0 {
            let about =
                tr("The last commit is already pushed; changed, it cannot be pushed again.");
            ui.add(egui::Label::new(RichText::new(about).color(p.warn)).wrap());
        }
        ui.add_space(4.0);
        let hint = RichText::new(tr("Commit message")).color(p.muted);
        let field = egui::ScrollArea::vertical()
            .id_salt("commit_message")
            .max_height(MESSAGE)
            .show(ui, |ui| {
                let field = egui::TextEdit::multiline(message)
                    .id_salt("commit_message_text")
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .min_size(vec2(0.0, MESSAGE))
                    .margin(vec2(8.0, 6.0));
                ui.add(field).has_focus()
            });
        if let Some(error) = self.error.as_ref().or(repo.error.as_ref()) {
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("commit_error")
                .max_height(90.0)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(error).color(p.error)).wrap());
                });
        }
        ui.add_space(8.0);
        let ready = (self.amend || !self.checked.is_empty())
            && !message.trim().is_empty()
            && !busy
            && self.reading.is_none();
        let keys = |i: &mut egui::InputState| i.consume_key(egui::Modifiers::COMMAND, Key::Enter);
        let mut commit = (ready && field.inner && ui.input_mut(keys)).then_some(false);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.add_enabled_ui(ready, |ui| {
                let keys = crate::shortcuts::format("⌘↩");
                if (theme::primary_button(ui, tr("Commit")).on_hover_text(keys)).clicked() {
                    commit = Some(false);
                }
            });
            ui.add_enabled_ui(ready && repo.on_branch, |ui| {
                if theme::secondary_button(ui, tr("Commit and Push")).clicked() {
                    commit = Some(true);
                }
            });
            if busy {
                ui.spinner();
            }
        });
        commit
    }
}

impl DiffTab {
    fn compare(&mut self, ctx: &egui::Context) {
        let (repo, path) = (self.repo.clone(), self.path.clone());
        self.comparing = Some(in_background(ctx, move || compare(&repo, &path)));
    }

    fn show(&mut self, ui: &mut Ui) {
        let p = theme::pal(ui);
        let shown = self.path.strip_prefix(&self.repo.root);
        let shown = shown.unwrap_or(&self.path);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new(shown.display().to_string()).color(p.text));
            if let Some(Ok(diff)) = &self.compared {
                ui.label(RichText::new(format!("+{}", diff.added)).color(p.ok));
                ui.label(RichText::new(format!("−{}", diff.removed)).color(p.error));
            }
        });
        ui.add_space(6.0);
        let sql = crate::ui::files::is_sql(&self.path);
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

impl DataCraftApp {
    /// The explorer is what the left side shows.
    pub(super) fn explorer_shown(&self) -> bool {
        self.show_explorer && !self.commit.shown
    }

    /// Shows or hides the explorer, over the "Commit" panel if it is there.
    pub(super) fn set_explorer(&mut self, shown: bool) {
        self.show_explorer = shown;
        self.commit.shown = false;
    }

    /// Opens the panel for a repository, with the changes of one of its files.
    pub(super) fn open_commit(&mut self, ctx: &egui::Context, repo: Repo, at: Option<PathBuf>) {
        // What is on the disk is compared and committed: what is in the tabs has to be there.
        self.autosave_consoles(None, true);
        self.commit.shown = true;
        self.commit.asked = at;
        self.take_repo(ctx, repo);
    }

    /// Puts a repository in the panel.
    fn take_repo(&mut self, ctx: &egui::Context, repo: Repo) {
        let state = &mut self.commit;
        if state.repo.as_ref().is_none_or(|r| r.root != repo.root) {
            state.checked.clear();
            (state.amend, state.amended, state.error) = (false, None, None);
            state.reading = None;
            state.repo = None;
        }
        state.listed = self.git.answers;
        state.listing = Some(in_background(ctx, move || repo.every_file()));
    }

    /// Shows or hides the panel.
    pub(super) fn toggle_commit(&mut self, ctx: &egui::Context) {
        if self.commit.shown {
            self.commit.shown = false;
        } else {
            self.commit_at(ctx, None);
        }
    }

    /// Takes what the background gave.
    pub(super) fn poll_commit(&mut self, ctx: &egui::Context) {
        if let Some(repo) = take(&mut self.commit.listing, || None) {
            self.commit.list(ctx, repo);
        }
        if let Some(read) = take(&mut self.commit.reading, || Ok(String::new())) {
            match read {
                Ok(text) => {
                    if let Some(repo) = &self.commit.repo {
                        let root = repo.root.clone();
                        self.commit.messages.insert(root, text.clone());
                    }
                    self.commit.amended = Some(text);
                }
                Err(e) => self.commit.error = Some(e),
            }
        }
        if let Some(diff) = &mut self.commit.diff {
            let broken = || Err(tr("Not a text file, or too big to compare").into());
            if let Some(compared) = take(&mut diff.comparing, broken) {
                diff.compared = Some(compared);
            }
            if diff.path.as_os_str().is_empty() {
                self.close_diff();
            }
        }
        let broken = || Done {
            root: PathBuf::new(),
            commit: Some(Err(tr("Git was not found").into())),
            push: None,
            other: None,
        };
        if let Some(done) = take(&mut self.commit.working, broken) {
            self.work_done(ctx, done);
        }
        // The list follows what Git says of the folders, while it is in sight.
        let old = self.commit.listed != self.git.answers;
        if self.commit.shown && old && self.commit.listing.is_none() {
            let root = self.commit.repo.as_ref().map(|r| &r.root);
            let repos = &self.files.panel.repos;
            let same = repos.iter().find(|r| Some(&r.root) == root);
            match same.or(repos.first()).cloned() {
                Some(repo) => self.take_repo(ctx, repo),
                None => {
                    self.commit.repo = None;
                    self.commit.listed = self.git.answers;
                }
            }
        }
    }

    fn work_done(&mut self, ctx: &egui::Context, done: Done) {
        let mut said = None;
        match done.commit {
            Some(Ok(id)) => {
                let state = &mut self.commit;
                state.messages.remove(&done.root);
                state.checked.clear();
                (state.amend, state.amended) = (false, None);
                said = Some(trf("Committed: {commit}", &[("commit", &id)]));
            }
            Some(Err(e)) => {
                if !self.commit.shown {
                    self.error(trf("Could not commit: {error}", &[("error", &e)]));
                }
                self.commit.error = Some(e);
            }
            None => {}
        }
        match done.push {
            Some(Ok(())) => {
                let pushed = tr("Pushed").to_owned();
                said = Some(said.map_or(pushed.clone(), |s| format!("{s} · {pushed}")));
            }
            Some(Err(e)) => {
                let e = trf("Could not push: {error}", &[("error", &e)]);
                let e = said.take().map_or(e.clone(), |s| format!("{s}\n{e}"));
                if self.commit.shown {
                    self.commit.error = Some(e.clone());
                } else {
                    self.git.problem = Some(e.clone());
                }
                self.error(e);
            }
            None => {}
        }
        match done.other {
            Some(Ok(text)) => said = Some(text),
            Some(Err(e)) => self.git.problem = Some(e),
            None => {}
        }
        self.files.panel.refresh();
        if let Some(said) = said {
            self.info(said);
        }
        self.git.ask_again();
        if let Some(repo) = self.commit.repo.clone() {
            self.take_repo(ctx, repo);
        }
    }

    /// Sends a branch to its server.
    pub(super) fn push(&mut self, ctx: &egui::Context, repo: Repo) {
        if self.commit.working.is_none() {
            self.commit.error = None;
            self.commit.working = Some(in_background(ctx, move || Done {
                push: Some(repo.push()),
                commit: None,
                other: None,
                root: repo.root,
            }));
        }
    }

    /// Does something else with a repository, in the background; it gives what to say.
    pub(super) fn git_work(
        &mut self,
        ctx: &egui::Context,
        repo: Repo,
        work: impl FnOnce(&Repo) -> Result<String, String> + Send + 'static,
    ) {
        if self.commit.working.is_none() {
            // The files may be replaced: what is in the tabs has to be on the disk.
            self.autosave_consoles(None, true);
            self.commit.working = Some(in_background(ctx, move || Done {
                other: Some(work(&repo)),
                commit: None,
                push: None,
                root: repo.root,
            }));
        }
    }

    /// Something is being done in Git.
    pub(super) fn git_busy(&self) -> bool {
        self.commit.working.is_some()
    }

    /// The panel, on the left.
    pub(super) fn commit_panel(&mut self, ui: &mut Ui, bar: egui::Frame) {
        let p = palette(self.dark);
        let panel = egui::Panel::left("commit")
            .resizable(true)
            .default_size(320.0)
            .size_range(220.0..=700.0)
            .show_separator_line(false)
            .frame(bar.inner_margin(Margin {
                right: theme::ISLAND_GAP,
                ..Margin::ZERO
            }));
        let commit = panel.show(ui, |ui| {
            theme::fixed_island(ui, &p, |ui| {
                self.commit_header(ui);
                if self.commit.repo.is_none() && self.commit.listing.is_none() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() / 3.0);
                        let about = tr("The workspace has no folder in a Git repository");
                        ui.label(RichText::new(about).color(p.muted));
                    });
                    return None;
                }
                let height = ui.available_height() - self.commit.under - 6.0;
                ui.scope(|ui| self.commit.files(ui, height.max(60.0)));
                let top = ui.cursor().top();
                separator(ui, p.island_border);
                let under = egui::Frame::new().inner_margin(Margin::symmetric(10, 8));
                let commit = under.show(ui, |ui| self.commit.under(ui)).inner;
                let under = ui.min_rect().bottom() - top;
                if (under - self.commit.under).abs() > 0.5 {
                    self.commit.under = under;
                    ui.ctx().request_repaint();
                }
                commit
            })
        });
        if let Some(push) = commit.inner {
            self.make_commit(ui.ctx(), push);
        }
    }

    fn make_commit(&mut self, ctx: &egui::Context, push: bool) {
        self.autosave_consoles(None, true);
        let Some(repo) = self.commit.repo.clone() else {
            return;
        };
        self.commit.error = None;
        let files: Vec<PathBuf> = self.commit.checked.iter().cloned().collect();
        let message = self.commit.messages.get(&repo.root);
        let message = message.map_or("", |m| m.trim()).to_owned();
        let amend = self.commit.amend;
        self.commit.working = Some(in_background(ctx, move || {
            let commit = repo.commit(&files, &message, amend);
            Done {
                push: (push && commit.is_ok()).then(|| repo.push()),
                commit: Some(commit),
                other: None,
                root: repo.root,
            }
        }));
    }

    /// Asks before the changes of some files are lost.
    pub(super) fn rollback_dialog(&mut self, ctx: &egui::Context, frame: egui::Frame) {
        let Some((repo, files)) = &self.commit.rollback else {
            return;
        };
        let new = |f: &PathBuf| repo.changes.get(f) == Some(&Change::Added);
        let resp = egui::Modal::new(egui::Id::new("git_rollback"))
            .frame(frame)
            .show(ctx, |ui| {
                let p = theme::pal(ui);
                ui.set_width(460.0);
                ui.label(RichText::new(tr("Rollback")).font(theme::title(15.0)));
                ui.add_space(8.0);
                if !files.iter().all(new) {
                    let about =
                        tr("These files go back to the last commit. What changed in them is lost.");
                    ui.add(egui::Label::new(about).wrap());
                }
                if files.iter().any(new) {
                    let about = tr("The added files stay on the disk, out of Git.");
                    ui.add(egui::Label::new(about).wrap());
                }
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for file in files {
                            let shown = file.strip_prefix(&repo.root).unwrap_or(file);
                            let change = repo.changes.get(file).copied();
                            let color = change.map_or(p.text, |c| p.change(c));
                            let text = RichText::new(shown.display().to_string()).color(color);
                            ui.add(egui::Label::new(text).truncate());
                        }
                    });
                ui.add_space(16.0);
                let mut done = None;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if theme::primary_button(ui, tr("Rollback")).clicked() {
                        done = Some(true);
                    }
                    if theme::secondary_button(ui, tr("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
                done
            });
        let done = resp.inner.or(resp.should_close().then_some(false));
        if done.is_none() {
            return;
        }
        if let Some((repo, files)) = self.commit.rollback.take()
            && done == Some(true)
        {
            self.commit.checked.retain(|f| !files.contains(f));
            self.git_work(ctx, repo, move |repo| {
                repo.roll_back(&files)?;
                Ok(tr("The files are as in the last commit").to_owned())
            });
        }
    }

    fn commit_header(&mut self, ui: &mut Ui) {
        let p = theme::pal(ui);
        ui.add_space(4.0);
        theme::clipped_row(ui, 30.0, |ui| {
            ui.add_space(14.0);
            let title = RichText::new(tr("Commit")).font(theme::title(13.0));
            ui.label(title.color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                if theme::icon_button(ui, Ico::Minus, true, tr("Hide")).clicked() {
                    self.commit.shown = false;
                }
                if theme::icon_button(ui, Ico::Refresh, true, tr("Refresh")).clicked() {
                    self.git.ask_again();
                    if let Some(repo) = self.commit.repo.clone() {
                        self.autosave_consoles(None, true);
                        self.take_repo(ui.ctx(), repo);
                    }
                }
                let files = self.commit.to_roll_back();
                let able = !files.is_empty() && !self.git_busy();
                if theme::icon_button(ui, Ico::Revert, able, tr("Rollback…")).clicked() {
                    let repo = self.commit.repo.clone();
                    self.commit.rollback = repo.map(|r| (r, files));
                }
                let repos = &self.files.panel.repos;
                if repos.len() > 1
                    && let Some(repo) = &self.commit.repo
                {
                    let name = |r: &Repo| {
                        let name = r.root.file_name().unwrap_or(r.root.as_os_str());
                        name.to_string_lossy().into_owned()
                    };
                    let font = FontId::proportional(theme::ui_px(12.5));
                    let resp = theme::flat_button(ui, None, &name(repo), font, true, true);
                    let mut picked = None;
                    egui::Popup::menu(&resp).show(|ui| {
                        theme::menu(ui);
                        for r in repos {
                            let same = r.root == repo.root;
                            let label = ui.selectable_label(same, name(r));
                            if label.on_hover_text(r.root.display().to_string()).clicked() {
                                picked = Some(r.clone());
                                ui.close();
                            }
                        }
                    });
                    if let Some(repo) = picked {
                        self.take_repo(ui.ctx(), repo);
                    }
                }
            });
        });
        ui.add_space(4.0);
    }

    // ---------------------------------------------------------- the changes' tab

    /// Hides the tab when another one was brought forward.
    pub(super) fn sync_diff_focus(&mut self) {
        let now = (self.active, self.consoles.len());
        let others = self.object_browser.active || self.dashboards.active.is_some();
        let Some(diff) = self.commit.diff.as_mut().filter(|d| d.active) else {
            return;
        };
        match diff.over {
            None => {
                diff.over = Some(now);
                diff.over_objects = self.object_browser.active;
                self.object_browser.active = false;
                self.dashboards.active = None;
            }
            Some(was) if others || was != now => diff.active = false,
            Some(_) => {}
        }
    }

    /// Brings the tab forward.
    pub(super) fn activate_diff(&mut self) {
        if let Some(diff) = &mut self.commit.diff
            && !diff.active
        {
            (diff.active, diff.over) = (true, None);
        }
    }

    pub(super) fn close_diff(&mut self) {
        if let Some(diff) = self.commit.diff.take()
            && diff.active
            && diff.over_objects
        {
            self.object_browser.active = true;
        }
    }

    /// The central area while the tab is shown.
    pub(super) fn show_diff(&mut self, ui: &mut Ui) {
        let p = palette(self.dark);
        theme::island_frame(&p).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            self.editor_tabs(ui);
            separator(ui, p.island_border);
            if let Some(diff) = &mut self.commit.diff {
                diff.show(ui);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use crate::git::tests::run;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    /// Runs frames until the background is done.
    fn settle(h: &mut Harness<'_, DataCraftApp>) {
        for _ in 0..500 {
            h.run_steps(1);
            let ctx = h.ctx.clone();
            h.state_mut().poll_commit(&ctx);
            let state = &h.state().commit;
            let comparing = state.diff.as_ref().is_some_and(|d| d.comparing.is_some());
            let busy = state.listing.is_some() || state.reading.is_some() || comparing;
            if !busy && state.working.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.run_steps(2);
    }

    fn project(folder: &Folder) -> PathBuf {
        let project = folder.0.join("shop");
        std::fs::create_dir_all(project.join("drafts")).unwrap();
        run(&project, &["init", "-q", "-b", "main"]);
        run(&project, &["config", "user.name", "Test"]);
        run(&project, &["config", "user.email", "test@example.com"]);
        run(&project, &["config", "commit.gpgsign", "false"]);
        std::fs::write(project.join("prices.sql"), "SELECT 1").unwrap();
        run(&project, &["add", "."]);
        run(&project, &["commit", "-q", "-m", "first"]);
        project
    }

    /// The button; the first one with its name is the title.
    fn press_commit(h: &mut Harness<'_, DataCraftApp>) {
        h.get_all_by_label("Commit").last().unwrap().click();
        h.run_steps(1);
    }

    fn write(h: &mut Harness<'_, DataCraftApp>, project: &Path, text: &str) {
        let messages = &mut h.state_mut().commit.messages;
        messages.insert(project.to_owned(), text.into());
        h.run_steps(2);
    }

    #[test]
    fn the_checked_files_are_committed() {
        let folder = Folder::new();
        let (mut app, _, _) = app(&folder);
        let project = project(&folder);
        std::fs::write(project.join("prices.sql"), "SELECT 2").unwrap();
        std::fs::write(project.join("drafts/idea.sql"), "SELECT 3").unwrap();
        app.add_folder(project.clone());
        app.show_files = false;
        // What is typed and not on the disk yet is committed too.
        app.open_file(&project.join("prices.sql"));
        app.consoles[0].text = "SELECT 22".into();
        let read = || crate::git::read(std::slice::from_ref(&project)).unwrap();
        app.files.panel.repos = read();
        let mut h = navigation::tests::harness(app);
        h.run_steps(2);
        let ctx = h.ctx.clone();
        h.state_mut().toggle_commit(&ctx);
        settle(&mut h);
        assert!(!h.state().explorer_shown());
        let state = &h.state().commit;
        assert_eq!(state.repo.as_ref().unwrap().changes.len(), 2);
        assert!(state.checked.is_empty(), "nothing is chosen for the user");

        // A click shows what changed, in a tab over the console.
        h.get_by_label("idea.sql").click();
        settle(&mut h);
        assert!(h.state().commit.diff_shown() && !h.state().console_shown());
        let diff = h.state().commit.diff.as_ref().unwrap();
        let compared = diff.compared.as_ref().unwrap().as_ref().unwrap();
        assert_eq!((compared.added, compared.removed), (1, 0));
        h.state_mut().close_active_tab();
        h.run_steps(2);
        assert!(h.state().console_shown() && h.state().consoles.len() == 1);

        // The group's box checks what is in it.
        write(&mut h, &project, "Prices");
        press_commit(&mut h);
        h.run_steps(2);
        assert!(h.state().commit.working.is_none(), "no file is checked");
        let row = h.get_by_label("Changes").rect();
        let at = pos2(row.left() + 37.0, row.center().y);
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(2);
        let checked: Vec<_> = h.state().commit.checked.iter().collect();
        assert_eq!(checked, [&project.join("prices.sql")]);
        press_commit(&mut h);
        settle(&mut h);
        assert_eq!(h.state().commit.error, None);
        let changes = read().remove(0).changes;
        let left: Vec<_> = changes.into_iter().collect();
        assert_eq!(left, [(project.join("drafts"), Change::Untracked)]);
        let on_disk = std::fs::read_to_string(project.join("prices.sql")).unwrap();
        assert_eq!(on_disk, "SELECT 22");
        assert_eq!(h.state().consoles.len(), 1, "its tab stays");

        // Only the message of the last commit; without a server it is not pushed.
        h.get_by_label("Amend the last commit").click();
        h.run_steps(1);
        settle(&mut h);
        assert_eq!(h.state().commit.messages[&project], "Prices");
        write(&mut h, &project, "New prices");
        h.get_by_label("Commit and Push").click();
        h.run_steps(1);
        settle(&mut h);
        assert_eq!(read()[0].last_message(), Ok("New prices".into()));
        assert!(h.state().commit.error.is_some());
        assert!(!h.state().commit.amend);
        assert_eq!(h.state().commit.messages[&project], "");

        h.state_mut().set_explorer(true);
        h.run_steps(2);
        assert!(h.query_by_label("Commit and Push").is_none());
    }

    #[test]
    fn a_file_goes_back_only_once_confirmed() {
        let folder = Folder::new();
        let (mut app, _, _) = app(&folder);
        let project = project(&folder);
        let file = project.join("prices.sql");
        std::fs::write(&file, "SELECT 2").unwrap();
        app.add_folder(project.clone());
        app.show_files = false;
        app.files.panel.repos = crate::git::read(std::slice::from_ref(&project)).unwrap();
        let mut h = navigation::tests::harness(app);
        let ctx = h.ctx.clone();
        h.state_mut().commit_at(&ctx, None);
        settle(&mut h);
        assert!(h.state().commit.to_roll_back().is_empty());
        let text = || std::fs::read_to_string(&file).unwrap();
        for (button, left) in [("Cancel", "SELECT 2"), ("Rollback", "SELECT 1")] {
            h.get_by_label("prices.sql").click_secondary();
            h.run_steps(2);
            // After the button of the panel, the one of the menu.
            h.get_all_by_label("Rollback…").last().unwrap().click();
            h.run_steps(2);
            assert!(h.state().modal_open());
            assert_eq!(text(), "SELECT 2", "nothing before the answer");
            h.get_all_by_label(button).last().unwrap().click();
            h.run_steps(1);
            settle(&mut h);
            assert!(!h.state().modal_open());
            assert_eq!(text(), left);
        }
        assert!(h.state().commit.repo.as_ref().unwrap().changes.is_empty());
    }

    #[test]
    fn the_changes_give_way_to_another_tab() {
        let folder = Folder::new();
        let (mut app, _, _) = app(&folder);
        let project = project(&folder);
        std::fs::write(project.join("prices.sql"), "SELECT 2").unwrap();
        app.add_folder(project.clone());
        app.open_file(&project.join("prices.sql"));
        app.files.panel.repos = crate::git::read(std::slice::from_ref(&project)).unwrap();
        app.object_browser.active = true;
        let mut h = navigation::tests::harness(app);
        let ctx = h.ctx.clone();
        h.state_mut().commit_at(&ctx, Some(project.clone()));
        settle(&mut h);
        assert!(
            h.state().commit.diff_shown(),
            "the first file of the folder"
        );
        assert!(!h.state().object_browser.active);
        // The same tab that was under it.
        h.state_mut().open_file(&project.join("prices.sql"));
        h.run_steps(2);
        assert!(h.state().console_shown());
        h.state_mut().activate_diff();
        h.run_steps(2);
        assert!(h.state().commit.diff_shown());
        h.state_mut().object_browser.active = true;
        h.run_steps(2);
        assert!(!h.state().commit.diff_shown() && h.state().object_browser.active);

        // Once the change is undone there is nothing to show.
        std::fs::write(project.join("prices.sql"), "SELECT 1").unwrap();
        let repo = h.state().commit.repo.clone().unwrap();
        h.state_mut().take_repo(&ctx, repo);
        settle(&mut h);
        assert!(h.state().commit.diff.is_none());
    }
}
