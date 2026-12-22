//! "Files" panel: the folders of the workspace, as a tree. They are read in the background, for
//! a slow disk or network not to stop the window.

use crate::git::Change;
use crate::i18n::tr;
use crate::ui::icons::{self, Ico};
use crate::ui::theme::{self, pal};
use egui::{FontId, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const INDENT: f32 = 16.0;
/// Files shown of one folder at most.
const LIMIT: usize = 5000;
/// Files found by the search at most, and how deep it looks.
const INDEXED: usize = 20_000;
const DEPTH: usize = 12;
/// How often what is shown is read again.
const EVERY: Duration = Duration::from_secs(2);

pub enum FilesAction {
    Hide,
    AddFolder,
    /// Take one of the workspace's folders out.
    RemoveFolder(PathBuf),
    /// Open a file in a tab.
    Open(PathBuf),
    /// Open with the program the system has for it.
    OpenOutside(PathBuf),
    /// Show in the system's file manager.
    Reveal(PathBuf),
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
    /// Show what changed since the last commit.
    Changes(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    path: PathBuf,
    name: String,
    folder: bool,
}

/// `None`: the folder is not there or cannot be read.
type Read = HashMap<PathBuf, Option<Vec<Entry>>>;

#[derive(Default)]
pub struct Files {
    /// Files that are not `.sql` are shown too.
    pub all: bool,
    /// What Git says of the folders, for the colors of the names.
    pub repos: Vec<crate::git::Repo>,
    read: Read,
    expanded: HashSet<PathBuf>,
    /// Folders of the workspace already seen: they start open.
    known: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    reading: Option<mpsc::Receiver<Read>>,
    /// When the folders were read last; `None` to read them now.
    read_at: Option<Instant>,
    /// Every `.sql` file, for the search.
    pub index: Vec<PathBuf>,
    indexing: Option<mpsc::Receiver<Vec<PathBuf>>>,
}

pub fn is_sql(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("sql"))
}

/// The icon of a file, by its type.
pub fn icon(path: &Path) -> Ico {
    let ending = path.extension().unwrap_or_default();
    match &*ending.to_string_lossy().to_lowercase() {
        "sql" => Ico::Console,
        "csv" | "tsv" | "xls" | "xlsx" | "ods" | "parquet" => Ico::TableFile,
        "md" | "txt" | "log" | "rst" | "adoc" | "pdf" | "doc" | "docx" | "odt" => Ico::TextFile,
        "json" | "jsonl" | "ndjson" | "geojson" | "xml" => Ico::DataFile,
        "yml" | "yaml" | "toml" | "ini" | "conf" | "cfg" | "env" | "properties" | "lock" => {
            Ico::SettingsFile
        }
        "php" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "vue" | "py" | "rb" | "rs" | "go"
        | "java" | "kt" | "cs" | "c" | "h" | "cpp" | "hpp" | "swift" | "sh" | "bash" | "ps1"
        | "bat" | "cmd" | "html" | "htm" | "css" | "scss" | "sass" | "less" | "twig" => {
            Ico::CodeFile
        }
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "bmp" => Ico::ImageFile,
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" | "bz2" | "xz" | "zst" => Ico::ArchiveFile,
        "db" | "sqlite" | "sqlite3" | "db3" | "duckdb" | "fdb" | "mdb" | "accdb" => Ico::Database,
        _ => Ico::Document,
    }
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn read_folder(folder: &Path) -> Option<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let path = e.path();
            // A link counts as what it points to.
            let folder = path.is_dir();
            (!hidden(&name)).then_some(Entry { path, name, folder })
        })
        .take(LIMIT)
        .collect();
    entries.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase()));
    Some(entries)
}

/// The `.sql` files under `folders`, without following links (they may go round).
fn find_sql(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut left: Vec<(PathBuf, usize)> = folders.into_iter().map(|f| (f, 0)).collect();
    while let Some((folder, depth)) = left.pop() {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name();
            let name = name.to_string_lossy();
            if hidden(&name) {
                continue;
            }
            if kind.is_dir() {
                let packages = ["node_modules", "vendor", "target"].contains(&&*name);
                if depth < DEPTH && !packages {
                    left.push((e.path(), depth + 1));
                }
            } else if is_sql(&e.path()) {
                found.push(e.path());
                if found.len() == INDEXED {
                    return found;
                }
            }
        }
    }
    found.sort();
    found.dedup();
    found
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

impl Files {
    /// Reads the folders again now: something was changed in them.
    pub fn refresh(&mut self) {
        self.read_at = None;
    }

    /// Opens the folders down to a file and selects it.
    pub fn reveal(&mut self, folders: &[PathBuf], path: &Path) {
        for folder in folders.iter().filter(|f| path.starts_with(f)) {
            let parents = path.ancestors().skip(1);
            let parents = parents.take_while(|p| p.starts_with(folder));
            self.expanded.extend(parents.map(Path::to_owned));
        }
        self.selected = Some(path.to_owned());
        self.refresh();
    }

    /// Looks for the files the search can find.
    pub fn look_for_files(&mut self, ctx: &egui::Context, folders: &[PathBuf]) {
        if self.indexing.is_none() {
            let folders = folders.to_vec();
            self.indexing = Some(in_background(ctx, || find_sql(folders)));
        }
    }

    pub fn poll_index(&mut self) {
        if let Some(rx) = &self.indexing {
            match rx.try_recv() {
                Ok(index) => (self.index, self.indexing) = (index, None),
                Err(mpsc::TryRecvError::Disconnected) => self.indexing = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context, folders: &[PathBuf]) {
        for folder in folders {
            if self.known.insert(folder.clone()) {
                self.expanded.insert(folder.clone());
                self.read_at = None;
            }
        }
        self.known.retain(|f| folders.contains(f));
        if let Some(rx) = &self.reading {
            match rx.try_recv() {
                Ok(read) => {
                    self.reading = None;
                    // What was opened meanwhile keeps what it shows until it is read.
                    self.read.retain(|f, _| self.expanded.contains(f));
                    self.read.extend(read);
                }
                Err(mpsc::TryRecvError::Disconnected) => self.reading = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.reading.is_none() && self.read_at.is_none_or(|t| t.elapsed() >= EVERY) {
            self.read_at = Some(Instant::now());
            let mut open = Vec::new();
            for folder in folders {
                self.open_folders(folder, &mut open);
            }
            self.reading = Some(in_background(ctx, move || {
                let read = open.into_iter().map(|f| {
                    let entries = read_folder(&f);
                    (f, entries)
                });
                read.collect()
            }));
        }
        ctx.request_repaint_after(EVERY);
    }

    /// The folder and the open ones in it.
    fn open_folders(&self, folder: &Path, open: &mut Vec<PathBuf>) {
        if !self.expanded.contains(folder) || open.len() > 1000 {
            return;
        }
        open.push(folder.to_owned());
        for e in self.read.get(folder).into_iter().flatten().flatten() {
            if e.folder {
                self.open_folders(&e.path, open);
            }
        }
    }

    /// The rows in sight: depth and entry.
    fn rows(&self, folder: &Path, depth: usize, rows: &mut Vec<(usize, Entry)>) {
        if !self.expanded.contains(folder) {
            return;
        }
        for e in self.read.get(folder).into_iter().flatten().flatten() {
            if e.folder || self.all || is_sql(&e.path) {
                rows.push((depth, e.clone()));
                if e.folder {
                    self.rows(&e.path, depth + 1, rows);
                }
            }
        }
    }

    /// Shows the panel. `single_click`: as the explorer, one click opens.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        folders: &[PathBuf],
        single_click: bool,
        row_height: f32,
    ) -> Vec<FilesAction> {
        self.poll(ui.ctx(), folders);
        let mut actions = Vec::new();
        self.header(ui, &mut actions);
        let p = pal(ui);
        if folders.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                let about = tr("The .sql files of a project's folder, next to its connections");
                ui.label(RichText::new(about).color(p.muted));
                ui.add_space(8.0);
                if theme::primary_button(ui, tr("Add folder…")).clicked() {
                    actions.push(FilesAction::AddFolder);
                }
            });
            return actions;
        }
        let mut rows = Vec::new();
        for folder in folders {
            let name = folder.file_name().unwrap_or(folder.as_os_str());
            let entry = Entry {
                path: folder.clone(),
                name: name.to_string_lossy().into_owned(),
                folder: true,
            };
            rows.push((0, entry));
            self.rows(folder, 1, &mut rows);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("files")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for (depth, entry) in &rows[range] {
                    let root = *depth == 0;
                    self.row(
                        ui,
                        *depth,
                        entry,
                        root,
                        single_click,
                        row_height,
                        &mut actions,
                    );
                }
            });
        actions
    }

    fn header(&mut self, ui: &mut Ui, actions: &mut Vec<FilesAction>) {
        let p = pal(ui);
        ui.add_space(4.0);
        theme::clipped_row(ui, 30.0, |ui| {
            ui.add_space(14.0);
            let title = RichText::new(tr("Files")).font(theme::title(13.0));
            ui.label(title.color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                if theme::icon_button(ui, Ico::Minus, true, tr("Hide")).clicked() {
                    actions.push(FilesAction::Hide);
                }
                let more = theme::icon_button(ui, Ico::MoreVert, true, tr("Options"));
                egui::Popup::menu(&more).show(|ui| {
                    theme::menu(ui);
                    if ui.checkbox(&mut self.all, tr("Show all files")).clicked() {
                        ui.close();
                    }
                    if ui.button(tr("Collapse All")).clicked() {
                        self.expanded.clear();
                        ui.close();
                    }
                });
                if theme::icon_button(ui, Ico::Refresh, true, tr("Refresh")).clicked() {
                    self.refresh();
                }
                if theme::icon_button(ui, Ico::Plus, true, tr("Add folder…")).clicked() {
                    actions.push(FilesAction::AddFolder);
                }
            });
        });
        ui.add_space(4.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui,
        depth: usize,
        entry: &Entry,
        root: bool,
        single_click: bool,
        height: f32,
        actions: &mut Vec<FilesAction>,
    ) {
        let p = pal(ui);
        let size = vec2(ui.available_width(), height);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        // The rows above may come and go between two clicks.
        let id = ui.id().with((depth, &entry.path));
        let resp = ui.interact(rect, id, Sense::click());
        let selected = self.selected.as_ref() == Some(&entry.path);
        resp.widget_info(|| {
            let kind = egui::WidgetType::SelectableLabel;
            egui::WidgetInfo::selected(kind, true, selected, &entry.name)
        });
        let back = rect.shrink2(vec2(6.0, 1.0));
        if selected {
            ui.painter().rect_filled(back, 5.0, p.selection_inactive);
        } else if resp.hovered() {
            ui.painter().rect_filled(back, 5.0, p.row_hover);
        }
        let open = self.expanded.contains(&entry.path);
        let y = rect.center().y;
        let x = rect.left() + 12.0 + depth as f32 * INDENT;
        let arrow = Rect::from_min_size(pos2(x, y - 8.0), Vec2::splat(16.0));
        let painter = ui.painter_at(back);
        if entry.folder {
            let icon = if open {
                Ico::ChevronDown
            } else {
                Ico::ChevronRight
            };
            icons::paint(&painter, arrow.shrink(1.0), icon, p.muted, &p, true);
        }
        let icon = if entry.folder {
            Ico::Folder
        } else {
            self::icon(&entry.path)
        };
        let mark = Rect::from_min_size(pos2(x + 20.0, y - 8.0), Vec2::splat(16.0));
        icons::paint(&painter, mark, icon, p.icon, &p, true);
        let font = FontId::proportional(theme::ui_px(13.0));
        let repo = (self.repos.iter()).find(|r| entry.path.starts_with(&r.root));
        let change = repo.and_then(|r| r.change(&entry.path));
        // An open folder shows which of its files changed.
        let color = change.filter(|c| !open || *c != Change::Modified);
        let name = painter.text(
            pos2(mark.right() + 6.0, y),
            egui::Align2::LEFT_CENTER,
            &entry.name,
            font,
            color.map_or(p.text, |c| p.change(c)),
        );
        let missing = matches!(self.read.get(&entry.path), Some(None));
        if root || missing {
            let place = entry.path.parent().map(|p| p.display().to_string());
            let (about, color) = if missing {
                (tr("not found").to_owned(), p.error)
            } else {
                (place.unwrap_or_default(), p.muted)
            };
            painter.text(
                pos2(name.right() + 8.0, y),
                egui::Align2::LEFT_CENTER,
                about,
                FontId::proportional(theme::ui_px(12.0)),
                color,
            );
        }
        if resp.clicked() || resp.secondary_clicked() {
            self.selected = Some(entry.path.clone());
        }
        let on_arrow = resp.clicked()
            && resp
                .interact_pointer_pos()
                .is_some_and(|at| at.x < arrow.right() + 2.0);
        if entry.folder {
            if on_arrow || resp.double_clicked() {
                if open {
                    self.expanded.remove(&entry.path);
                } else {
                    self.expanded.insert(entry.path.clone());
                    self.refresh();
                }
            }
        } else if is_sql(&entry.path) {
            if resp.double_clicked() || single_click && resp.clicked() {
                actions.push(FilesAction::Open(entry.path.clone()));
            }
        } else if resp.double_clicked() {
            // Never on one click: it may be a program.
            actions.push(FilesAction::OpenOutside(entry.path.clone()));
        }
        resp.context_menu(|ui| {
            theme::menu(ui);
            row_menu(ui, entry, root, change.is_some(), actions);
        });
        resp.on_hover_text(entry.path.display().to_string());
    }
}

fn row_menu(ui: &mut Ui, entry: &Entry, root: bool, changed: bool, actions: &mut Vec<FilesAction>) {
    let path = &entry.path;
    let mut item = |ui: &mut Ui, label: &str, action: fn(PathBuf) -> FilesAction, at: &Path| {
        if ui.button(label).clicked() {
            actions.push(action(at.to_owned()));
            ui.close();
        }
    };
    if !entry.folder {
        if is_sql(path) {
            item(ui, tr("Open"), FilesAction::Open, path);
        }
        item(
            ui,
            tr("Open in its program"),
            FilesAction::OpenOutside,
            path,
        );
        ui.separator();
    }
    let folder = if entry.folder {
        path.as_path()
    } else {
        path.parent().unwrap_or(path)
    };
    item(ui, tr("New SQL file…"), FilesAction::NewFile, folder);
    item(ui, tr("New folder…"), FilesAction::NewFolder, folder);
    ui.separator();
    if changed {
        item(ui, tr("Show changes…"), FilesAction::Changes, path);
    }
    if ui.button(tr("Copy path")).clicked() {
        ui.ctx().copy_text(path.display().to_string());
        ui.close();
    }
    let reveal = if cfg!(windows) {
        tr("Show in Explorer")
    } else if cfg!(target_os = "macos") {
        tr("Show in Finder")
    } else {
        tr("Show in the file manager")
    };
    item(ui, reveal, FilesAction::Reveal, path);
    ui.separator();
    if root {
        let label = tr("Remove from workspace");
        item(ui, label, FilesAction::RemoveFolder, path);
    } else {
        item(ui, tr("Rename…"), FilesAction::Rename, path);
        item(ui, tr("Delete…"), FilesAction::Delete, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_first_and_only_sql_files_are_found() {
        let dir = std::env::temp_dir().join(format!("datacraft-files-{}", uuid::Uuid::new_v4()));
        for folder in ["b", "A/deep", ".git", "node_modules"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in [
            "z.sql",
            "Y.SQL",
            "notes.txt",
            ".hidden.sql",
            "A/deep/one.sql",
            ".git/x.sql",
            "node_modules/x.sql",
        ] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        let names: Vec<String> = (read_folder(&dir).unwrap().into_iter())
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            ["A", "b", "node_modules", "notes.txt", "Y.SQL", "z.sql"]
        );
        let found = find_sql(vec![dir.clone(), dir.join("A")]);
        assert_eq!(
            found,
            [
                dir.join("A/deep/one.sql"),
                dir.join("Y.SQL"),
                dir.join("z.sql")
            ]
        );
        assert_eq!(read_folder(&dir.join("gone")), None);
        for (name, expected) in [
            ("Y.SQL", Ico::Console),
            ("dump.sql.gz", Ico::ArchiveFile),
            ("a.JSON", Ico::DataFile),
            ("Makefile", Ico::Document),
        ] {
            assert!(icon(Path::new(name)) == expected, "{name}");
        }

        let mut files = Files::default();
        files.reveal(std::slice::from_ref(&dir), &dir.join("A/deep/one.sql"));
        let open = [dir.clone(), dir.join("A"), dir.join("A/deep")];
        assert_eq!(files.expanded, HashSet::from(open));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
