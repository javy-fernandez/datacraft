//! Fonts installed on the system, for the font pickers in Settings.
//!
//! The list is read once per run with `fontdb`, which only parses each file's tables (the
//! files are memory-mapped, not kept in RAM). Only the families the user picks are loaded.

use std::sync::{Arc, OnceLock};

use egui::FontData;

/// Families larger than this are left out: a font is held in memory while it's in use, and
/// some system fonts weigh hundreds of MB (Apple Color Emoji).
const MAX_FONT_BYTES: u64 = 40 * 1024 * 1024;

/// The installed font families, sorted by name ignoring case.
pub struct Families {
    /// Every family with a regular face.
    pub all: Vec<String>,
    /// The monospaced ones, for the editor.
    pub mono: Vec<String>,
}

fn database() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// The installed families, or `None` while they are still being read in the background
/// (the first call starts that and repaints `ctx` when done).
pub fn families(ctx: &egui::Context) -> Option<&'static Families> {
    static FAMILIES: OnceLock<Families> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    if let Some(families) = FAMILIES.get() {
        return Some(families);
    }
    STARTED.call_once(|| {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            FAMILIES.get_or_init(|| list(database()));
            ctx.request_repaint();
        });
    });
    None
}

fn list(db: &fontdb::Database) -> Families {
    let mut all = Vec::new();
    let mut mono = Vec::new();
    for face in db.faces() {
        let Some((name, _)) = face.families.first() else {
            continue;
        };
        // macOS keeps its system UI fonts hidden behind a leading dot.
        if name.starts_with('.') || face.style != fontdb::Style::Normal || too_big(&face.source) {
            continue;
        }
        all.push(name.clone());
        if face.monospaced {
            mono.push(name.clone());
        }
    }
    for names in [&mut all, &mut mono] {
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
    }
    Families { all, mono }
}

fn too_big(source: &fontdb::Source) -> bool {
    let path = match source {
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path,
        fontdb::Source::Binary(data) => {
            return data.as_ref().as_ref().len() as u64 > MAX_FONT_BYTES;
        }
    };
    std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_FONT_BYTES)
}

/// The faces of one family that DataCraft uses. Bold and italic fall back to the regular
/// face when the family has none.
pub struct Faces {
    pub regular: Arc<FontData>,
    pub bold: Arc<FontData>,
    pub italic: Arc<FontData>,
}

/// Reads the regular, bold and italic faces of an installed family. `None` if it isn't
/// installed (any more) or is too big. Blocks while the font list is read the first time.
pub fn load(family: &str, bold: fontdb::Weight) -> Option<Faces> {
    let db = database();
    let query = |weight, style| {
        let id = db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight,
            style,
            ..Default::default()
        })?;
        let face = db.face(id)?;
        // `query` falls back to the nearest family; only take this one.
        if !face
            .families
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case(family))
            || too_big(&face.source)
        {
            return None;
        }
        Some(id)
    };
    let regular_id = query(fontdb::Weight::NORMAL, fontdb::Style::Normal)?;
    let face = |id: fontdb::ID| -> Option<Arc<FontData>> {
        let (bytes, index) = face_bytes(db, id)?;
        let mut font = FontData::from_static(bytes);
        font.index = index;
        Some(Arc::new(font))
    };
    let regular = face(regular_id)?;
    let other = |id: Option<fontdb::ID>| id.and_then(face).unwrap_or_else(|| regular.clone());
    let bold = other(query(bold, fontdb::Style::Normal));
    let italic = other(
        query(fontdb::Weight::NORMAL, fontdb::Style::Italic)
            .or_else(|| query(fontdb::Weight::NORMAL, fontdb::Style::Oblique)),
    );
    Some(Faces {
        regular,
        bold,
        italic,
    })
}

/// A face's file, read once per run and kept for the rest of it: faces of the same file (a
/// collection, or a variable font's weights) share the bytes, and picking a font again
/// doesn't read it again.
fn face_bytes(db: &fontdb::Database, id: fontdb::ID) -> Option<(&'static [u8], u32)> {
    static FILES: OnceLock<
        std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, &'static [u8]>>,
    > = OnceLock::new();
    let (source, index) = db.face_source(id)?;
    let path = source_path(&source)?.to_path_buf();
    let mut files = FILES.get_or_init(Default::default).lock().ok()?;
    if let Some(bytes) = files.get(&path) {
        return Some((bytes, index));
    }
    let bytes: &'static [u8] = Box::leak(std::fs::read(&path).ok()?.into_boxed_slice());
    files.insert(path, bytes);
    Some((bytes, index))
}

fn source_path(source: &fontdb::Source) -> Option<&std::path::Path> {
    match source {
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => Some(path),
        fontdb::Source::Binary(_) => None,
    }
}
