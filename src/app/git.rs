//! Git in the window: the branch in the title bar and the colors of the changed files.

use super::*;
use crate::git::{self, Repo};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// How often Git is asked again, while the window is in use.
const EVERY: Duration = Duration::from_secs(3);
/// It may have been installed meanwhile.
const WITHOUT_GIT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct State {
    folders: Vec<PathBuf>,
    /// What Git said, and how long it took.
    reading: Option<mpsc::Receiver<(Option<Vec<Repo>>, Duration)>>,
    asked_at: Option<Instant>,
    /// How many times Git answered.
    pub answers: u64,
    /// How long to wait for the next time.
    wait: Duration,
}

impl State {
    /// Something was changed in Git: what is shown is old.
    pub fn ask_again(&mut self) {
        self.asked_at = None;
        // An answer on its way may be older than the change.
        self.reading = None;
    }
}

impl DataCraftApp {
    /// Opens the "Commit" window for a file, or for the repository of the tab shown.
    pub(super) fn commit_at(&mut self, ctx: &egui::Context, path: Option<PathBuf>) {
        let repos = &self.files.panel.repos;
        let repo = match &path {
            Some(path) => repos.iter().find(|r| path.starts_with(&r.root)),
            None => self.shown_repo(),
        };
        match repo.cloned() {
            Some(repo) => self.open_commit(ctx, repo, path),
            None => {
                // The panel says it.
                self.commit.shown = true;
                self.git.ask_again();
            }
        }
    }

    /// Asks Git about the workspace's folders, in the background.
    pub(super) fn poll_git(&mut self, ctx: &egui::Context) {
        if !self.workspaces.kept() {
            return;
        }
        let state = &mut self.git;
        if let Some(rx) = &state.reading {
            let (answer, took) = match rx.try_recv() {
                Ok(answer) => answer,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => (None, EVERY),
            };
            state.reading = None;
            // A repository so big that Git takes long is not asked all the time.
            state.wait = match answer {
                Some(_) => EVERY.max(took * 10),
                None => WITHOUT_GIT,
            };
            state.asked_at = Some(Instant::now());
            state.answers += 1;
            self.files.panel.repos = answer.unwrap_or_default();
        }
        let folders = self.workspaces.get(self.workspace).map(|w| &w.folders);
        let folders = folders.map_or(&[][..], |f| f);
        let state = &mut self.git;
        if state.folders != folders {
            state.folders = folders.to_vec();
            state.asked_at = None;
            self.files.panel.repos.clear();
        }
        // Nothing to show in a window that is not in use; it asks when it comes back.
        if state.folders.is_empty() || !ctx.input(|i| i.focused) {
            return;
        }
        let left = state
            .asked_at
            .map(|t| state.wait.saturating_sub(t.elapsed()));
        if let Some(left) = left.filter(|left| !left.is_zero()) {
            if !self.files.panel.repos.is_empty() {
                ctx.request_repaint_after(left);
            }
            return;
        }
        state.asked_at = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        state.reading = Some(rx);
        let (folders, ctx) = (state.folders.clone(), ctx.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            let repos = git::read(&folders);
            let _ = tx.send((repos, start.elapsed()));
            ctx.request_repaint();
        });
    }

    /// The repository of the file in the tab shown, or else the first one.
    fn shown_repo(&self) -> Option<&Repo> {
        let repos = &self.files.panel.repos;
        let file = self.consoles.get(self.active).and_then(|c| c.file.as_ref());
        file.and_then(|f| repos.iter().find(|r| f.path.starts_with(&r.root)))
            .or(repos.first())
    }

    /// The branch, in the title bar, with the list of changed files.
    pub(super) fn branch_button(&mut self, ui: &mut Ui) {
        let Some(repo) = self.shown_repo() else {
            return;
        };
        let p = theme::pal(ui);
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
        let mut open = None;
        let mut push = false;
        let busy = self.git_busy();
        egui::Popup::menu(&resp).show(|ui| {
            theme::menu(ui);
            ui.set_width(360.0);
            if let Some(error) = &repo.error {
                ui.label(RichText::new(error).color(p.error));
                return;
            }
            let changed = !repo.changes.is_empty();
            let label = egui::Button::new(tr("Commit…"));
            let label = label.shortcut_text(crate::shortcuts::format("⌘K"));
            if ui.add_enabled(changed, label).clicked() {
                open = Some(None);
                ui.close();
            }
            let pushes = repo.on_branch && (repo.ahead > 0 || !repo.upstream) && !busy;
            let pushes = pushes && !repo.commit.is_empty();
            if ui
                .add_enabled(pushes, egui::Button::new(tr("Push")))
                .clicked()
            {
                push = true;
                ui.close();
            }
            ui.separator();
            let title = if repo.changes.is_empty() {
                tr("No changes").to_owned()
            } else {
                format!("{} ({})", tr("Changed files"), repo.changes.len())
            };
            ui.label(RichText::new(title).color(p.muted));
            egui::ScrollArea::vertical()
                .max_height(400.0)
                .show(ui, |ui| {
                    for (path, change) in repo.changes.iter().take(500) {
                        let shown = path.strip_prefix(&repo.root).unwrap_or(path);
                        let text = RichText::new(shown.display().to_string());
                        let text = text.color(p.change(*change));
                        let button = egui::Button::new(text).truncate();
                        let resp = ui.add(button).on_hover_text(commit::about(*change));
                        if resp.clicked() {
                            open = Some(Some(path.clone()));
                            ui.close();
                        }
                    }
                });
        });
        if push {
            let repo = repo.clone();
            self.push(ui.ctx(), repo);
        } else if let Some(path) = open {
            let repo = repo.clone();
            self.open_commit(ui.ctx(), repo, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::workspaces::tests::{Folder, app};
    use super::*;
    use crate::git::tests::run;
    use egui_kittest::kittest::Queryable as _;

    #[test]
    fn the_branch_and_the_changed_files_are_shown() {
        let folder = Folder::new();
        let (mut app, _, _) = app(&folder);
        let project = folder.0.join("shop");
        std::fs::create_dir(&project).unwrap();
        run(&project, &["init", "-q", "-b", "feat/prices"]);
        std::fs::write(project.join("prices.sql"), "SELECT 1").unwrap();
        app.add_folder(project.clone());
        let ctx = egui::Context::default();
        // Until its first frame the window is not in use.
        let mut frame = ctx.run_ui(Default::default(), |_| {});
        frame.textures_delta.clear();
        for _ in 0..500 {
            app.poll_git(&ctx);
            if !app.files.panel.repos.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut h = navigation::tests::harness(app);
        h.run_steps(3);
        h.get_by_label("feat/prices").click();
        h.run_steps(3);
        // The first is in Files.
        h.get_all_by_label("prices.sql").last().unwrap().click();
        h.run_steps(3);
        assert!(h.state().commit.shown);
        h.state_mut().commit = Default::default();

        // Without folders there is nothing to say.
        let app = h.state_mut();
        let id = app.workspace;
        app.workspaces.get_mut(id).unwrap().folders.clear();
        app.poll_git(&ctx);
        assert!(app.files.panel.repos.is_empty());
        h.run_steps(3);
        assert!(h.query_by_label("feat/prices").is_none());
    }
}
