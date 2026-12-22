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
    /// What Git could not do, to be read.
    pub problem: Option<String>,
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
    pub(super) fn shown_repo(&self) -> Option<&Repo> {
        let repos = &self.files.panel.repos;
        let file = self.consoles.get(self.active).and_then(|c| c.file.as_ref());
        file.and_then(|f| repos.iter().find(|r| f.path.starts_with(&r.root)))
            .or(repos.first())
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
        assert!(h.query_by_label("No matches").is_none());
        h.get_by_label_contains("Commit…").click();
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
