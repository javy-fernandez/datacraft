//! JetBrains themes picked by the user: interface themes (`.theme.json`), editor color
//! schemes (`.icls`, or `.xml` inside a plugin) and the plugins that carry them (`.jar`,
//! `.zip`). Imported themes are kept in `themes/` in the data folder with only their colors,
//! by JetBrains key, so a later version can use more of them without importing again.

use crate::i18n::{tr, trf};
use crate::sql::Palette as Syntax;
use crate::ui::theme::{self, Palette, blend, contrast};
use anyhow::{Context as _, Result, bail};
use egui::Color32;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Largest file read, on disk or unpacked from a plugin.
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_THEME: u64 = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomTheme {
    pub name: String,
    pub dark: bool,
    /// Interface colors by key (`Tree.selectionBackground`), as `#RRGGBB` or `#RRGGBBAA`.
    /// Empty for an editor color scheme, which keeps the Islands interface.
    ui: BTreeMap<String, String>,
    scheme: Option<Scheme>,
}

/// An editor color scheme.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Scheme {
    name: String,
    dark: bool,
    colors: BTreeMap<String, String>,
    foreground: BTreeMap<String, String>,
    background: BTreeMap<String, String>,
}

// ------------------------------------------------------------------ reading

/// Reads the themes of a file the user picked.
pub fn import(path: &Path) -> Result<Vec<CustomTheme>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let lower = name.to_lowercase();
    if lower.ends_with(".jar") || lower.ends_with(".zip") {
        return from_archive(read_file(path, MAX_FILE)?);
    }
    let data = read_file(path, MAX_THEME)?;
    if lower.ends_with(".json") {
        // In a plugin's sources the scheme sits next to the theme, or under the same root.
        let sibling = |scheme: &str| {
            let relative = Path::new(scheme.trim_start_matches('/'));
            let plain = relative
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
            if !plain || !is_scheme_name(scheme) {
                return None;
            }
            let beside = path.parent()?.join(relative.file_name()?);
            path.ancestors()
                .skip(1)
                .take(4)
                .map(|dir| dir.join(relative))
                .chain([beside])
                .find_map(|p| read_file(&p, MAX_THEME).ok())
        };
        return Ok(vec![parse_theme(&data, sibling)?]);
    }
    Ok(vec![from_scheme(parse_scheme(&data)?)])
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    read_limited(std::fs::File::open(path)?, limit)
}

fn read_limited(from: impl std::io::Read, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    from.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        bail!(tr("The file is too large"));
    }
    Ok(data)
}

fn is_scheme_name(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".icls") || name.ends_with(".xml")
}

fn from_archive(data: Vec<u8>) -> Result<Vec<CustomTheme>> {
    let mut themes = Vec::new();
    let mut files = HashMap::new();
    let mut budget = MAX_FILE;
    for (name, data) in unpack(data, &mut budget)? {
        if name.to_lowercase().ends_with(".jar") {
            // A plugin downloaded from the marketplace: a zip with its jars in `lib/`.
            if let Ok(inner) = unpack(data, &mut budget) {
                files.extend(inner);
            }
        } else {
            files.insert(name, data);
        }
    }
    let mut names: Vec<&String> = files.keys().collect();
    names.sort();
    for name in &names {
        if !name.to_lowercase().ends_with(".theme.json") {
            continue;
        }
        let scheme = |path: &str| {
            let path = path.trim_start_matches('/');
            let beside = format!("{}/{path}", name.rsplit_once('/').map_or("", |(d, _)| d));
            files.get(path).or_else(|| files.get(&beside)).cloned()
        };
        // One broken theme must not hide the others of the plugin.
        if let Ok(theme) = parse_theme(&files[*name], scheme) {
            themes.push(theme);
        }
    }
    if themes.is_empty() {
        // A plugin with editor schemes only, or exported settings.
        themes = names
            .iter()
            .filter(|n| is_scheme_name(n))
            .filter_map(|n| parse_scheme(&files[*n]).ok())
            .map(from_scheme)
            .collect();
    }
    if themes.is_empty() {
        bail!(tr("There is no JetBrains theme in this file"));
    }
    Ok(themes)
}

/// The files of a zip that may matter here; `budget` bounds what is unpacked in all.
fn unpack(data: Vec<u8>, budget: &mut u64) -> Result<Vec<(String, Vec<u8>)>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data))?;
    if zip.len() > MAX_ENTRIES {
        bail!(tr("The file is too large"));
    }
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.trim_start_matches('/').to_string();
        let lower = name.to_lowercase();
        let limit = if lower.ends_with(".jar") {
            *budget
        } else if lower.ends_with(".theme.json") || is_scheme_name(&lower) {
            MAX_THEME.min(*budget)
        } else {
            continue;
        };
        let data = read_limited(entry, limit)?;
        *budget -= data.len() as u64;
        files.push((name, data));
    }
    Ok(files)
}

fn parse_theme(data: &[u8], scheme: impl Fn(&str) -> Option<Vec<u8>>) -> Result<CustomTheme> {
    let not_theme = || tr("There is no JetBrains theme in this file");
    let text = String::from_utf8_lossy(data);
    let json: serde_json::Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).with_context(not_theme)?;
    let (Some(name), Some(ui)) = (json["name"].as_str(), json["ui"].as_object()) else {
        bail!(not_theme());
    };
    let dark = json["dark"].as_bool().unwrap_or(false);
    let mut theme = CustomTheme {
        name: name.trim().to_string(),
        dark,
        ..Default::default()
    };
    let color = |value: &str| {
        // A name of `colors` may point to another one.
        let mut value = value;
        for _ in 0..8 {
            match json["colors"][value].as_str() {
                Some(next) => value = next,
                None => break,
            }
        }
        parse_color(value).map(|_| value.to_string())
    };
    flatten("", ui, &mut |key, value| {
        if let Some(c) = color(value) {
            theme.ui.insert(key, c);
        }
    });
    for key in ["Actions.Grey", "Actions.Grey.Dark"] {
        let value = json["icons"]["ColorPalette"][key].as_str();
        if let Some(c) = value.and_then(color) {
            theme.ui.insert("icons.Actions.Grey".into(), c);
        }
    }
    theme.scheme = json["editorScheme"]
        .as_str()
        .and_then(scheme)
        .and_then(|data| parse_scheme(&data).ok());
    if theme.ui.is_empty() && theme.scheme.is_none() {
        bail!(not_theme());
    }
    Ok(theme)
}

fn flatten(
    prefix: &str,
    object: &serde_json::Map<String, serde_json::Value>,
    add: &mut impl FnMut(String, &str),
) {
    // A value per system: `{ "os.mac": …, "os.default": … }`.
    let os = match std::env::consts::OS {
        "macos" => "os.mac",
        "windows" => "os.windows",
        _ => "os.linux",
    };
    if let Some(value) = object.get(os).or_else(|| object.get("os.default")) {
        if let Some(value) = value.as_str() {
            add(prefix.to_string(), value);
        }
        return;
    }
    for (key, value) in object {
        let key = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            serde_json::Value::Object(inner) => flatten(&key, inner, add),
            serde_json::Value::String(value) => add(key, value),
            _ => {}
        }
    }
}

fn parse_scheme(data: &[u8]) -> Result<Scheme> {
    let not_theme = || tr("There is no JetBrains theme in this file");
    let text = String::from_utf8_lossy(data);
    let xml =
        roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).with_context(not_theme)?;
    let root = xml.root_element();
    let (true, Some(name)) = (root.has_tag_name("scheme"), root.attribute("name")) else {
        bail!(not_theme());
    };
    let mut scheme = Scheme {
        // A bundled scheme the user changed is saved as "_@user_Name".
        name: name.trim_start_matches("_@user_").trim().to_string(),
        ..Default::default()
    };
    let options = |parent: &'static str| {
        root.children()
            .filter(move |n| n.has_tag_name(parent))
            .flat_map(|n| n.children().filter(|o| o.has_tag_name("option")))
    };
    for option in options("colors") {
        let (Some(name), Some(value)) = (option.attribute("name"), option.attribute("value"))
        else {
            continue;
        };
        if let Some(c) = scheme_color(value) {
            scheme.colors.insert(name.into(), c);
        }
    }
    let mut inherited = Vec::new();
    for option in options("attributes") {
        let Some(name) = option.attribute("name") else {
            continue;
        };
        if let Some(base) = option.attribute("baseAttributes") {
            inherited.push((name, base));
            continue;
        }
        let values = option.children().find(|n| n.has_tag_name("value"));
        for part in values.into_iter().flat_map(|v| v.children()) {
            let color = part.attribute("value").and_then(scheme_color);
            let map = match part.attribute("name") {
                Some("FOREGROUND") => &mut scheme.foreground,
                Some("BACKGROUND") => &mut scheme.background,
                _ => continue,
            };
            if let Some(c) = color {
                map.insert(name.into(), c);
            }
        }
    }
    for (name, base) in inherited {
        if let Some(c) = scheme.foreground.get(base).cloned() {
            scheme.foreground.insert(name.into(), c);
        }
    }
    let parent = root.attribute("parent_scheme").unwrap_or_default();
    scheme.dark = match scheme.background.get("TEXT").and_then(|c| parse_color(c)) {
        Some(c) => contrast(c, Color32::WHITE) > contrast(c, Color32::BLACK),
        None => parent.contains("Dar"), // Darcula, Dark, Islands Dark
    };
    Ok(scheme)
}

fn from_scheme(scheme: Scheme) -> CustomTheme {
    CustomTheme {
        name: scheme.name.clone(),
        dark: scheme.dark,
        ui: BTreeMap::new(),
        scheme: Some(scheme),
    }
}

/// Schemes drop leading zeros (`8000` is `#008000`) and leave a color out as an empty value.
fn scheme_color(value: &str) -> Option<String> {
    let value = value.trim().trim_start_matches('#');
    let color = match value.len() {
        0 => return None,
        7 | 8 => format!("#{value:0>8}"),
        _ => format!("#{value:0>6}"),
    };
    parse_color(&color).map(|_| color)
}

fn parse_color(value: &str) -> Option<Color32> {
    let hex = value.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let [r, g, b, a] = match hex.len() {
        6 => (n << 8 | 0xFF).to_be_bytes(),
        8 => n.to_be_bytes(),
        _ => return None,
    };
    Some(Color32::from_rgba_unmultiplied(r, g, b, a))
}

// ------------------------------------------------------------------ colors

/// `amount` of `top` over `base`.
fn mix(base: Color32, top: Color32, amount: f32) -> Color32 {
    blend(base, top.gamma_multiply(amount))
}

/// `color`, moved toward `target` until it has the contrast `min` with `against`.
fn readable(color: Color32, target: Color32, against: Color32, min: f32) -> Color32 {
    (0..=10)
        .map(|i| mix(color, target, i as f32 / 10.0))
        .find(|c| contrast(*c, against) >= min)
        .unwrap_or(target)
}

impl CustomTheme {
    /// The first of these interface keys the theme sets. `*.background` stands for every key
    /// ending like that, so it only counts when none is set by name.
    fn ui(&self, keys: &[&str]) -> Option<Color32> {
        let get = |key: &str| self.ui.get(key).and_then(|c| parse_color(c));
        keys.iter().find_map(|k| get(k)).or_else(|| {
            keys.iter()
                .find_map(|k| get(&format!("*.{}", k.rsplit('.').next()?)))
        })
    }

    pub fn palette(&self) -> Palette {
        let mut p = theme::islands(self.dark);
        if !self.ui.is_empty() {
            self.interface(&mut p);
        }
        if let Some(scheme) = &self.scheme {
            scheme.editor(&mut p);
        }
        p
    }

    /// What the theme leaves out comes from its own background and text, not from Islands,
    /// so it always fits.
    fn interface(&self, p: &mut Palette) {
        let bg = self
            .ui(&[
                "ToolWindow.background",
                "Tree.background",
                "Table.background",
                "List.background",
                "Panel.background",
            ])
            .map_or(p.island_bg, |c| blend(p.island_bg, c));
        let opaque = |keys: &[&str]| self.ui(keys).map(|c| blend(bg, c));
        let text =
            opaque(&["Label.foreground", "Tree.foreground", "Panel.foreground"]).unwrap_or(p.text);
        let text = readable(
            text,
            if self.dark {
                Color32::WHITE
            } else {
                Color32::BLACK
            },
            bg,
            4.5,
        );
        // Text keeps one color here, while a theme may change it on a selection.
        let behind = |c: Color32| readable(c, bg, text, 4.5);
        p.island_bg = bg;
        p.text = text;
        p.main_bg = opaque(&[
            "MainWindow.background",
            "MainToolbar.background",
            "ToolWindow.Stripe.background",
            "StatusBar.background",
            "Panel.background",
        ])
        .map_or(bg, behind);
        p.muted = opaque(&["Label.infoForeground", "Component.infoForeground"])
            .unwrap_or(mix(bg, text, 0.65));
        p.muted = readable(p.muted, text, bg, 3.5);
        p.text_muted = readable(p.muted, text, p.main_bg, 3.5);
        p.disabled = opaque(&["Label.disabledForeground", "Label.disabledText"])
            .unwrap_or(mix(bg, text, 0.4));
        p.icon = opaque(&["icons.Actions.Grey"])
            .map_or(mix(bg, text, 0.7), |c| readable(c, text, bg, 3.0));

        let overlay = |keys: &[&str], amount: f32| {
            self.ui(keys)
                .filter(|c| contrast(blend(bg, *c), text) >= 3.0)
                .unwrap_or(text.gamma_multiply(amount))
        };
        p.hover = overlay(&["ActionButton.hoverBackground"], 0.09);
        p.pressed = overlay(&["ActionButton.pressedBackground"], 0.13);
        p.row_hover = overlay(&["Tree.hoverBackground", "List.hoverBackground"], 0.05);
        p.accent = opaque(&["Button.default.startBackground", "Component.focusColor"])
            .filter(|c| contrast(*c, bg) >= 1.5)
            .unwrap_or(p.accent);
        p.selection = behind(
            opaque(&[
                "Tree.selectionBackground",
                "Table.selectionBackground",
                "List.selectionBackground",
            ])
            .unwrap_or(mix(bg, p.accent, 0.4)),
        );
        p.selection_inactive = opaque(&[
            "Tree.selectionInactiveBackground",
            "List.selectionInactiveBackground",
            "Table.selectionInactiveBackground",
        ])
        .map_or(mix(bg, text, 0.12), behind);
        p.tab_selected_bg = opaque(&[
            "EditorTabs.underlinedTabBackground",
            "EditorTabs.selectedBackground",
        ])
        .map_or(mix(bg, p.accent, 0.25), behind);
        p.tab_selected_border = opaque(&[
            "EditorTabs.underlinedBorderColor",
            "EditorTabs.underlineColor",
        ])
        .unwrap_or(mix(bg, p.accent, 0.5));
        p.separator =
            opaque(&["Separator.separatorColor", "Borders.color"]).unwrap_or(mix(bg, text, 0.14));
        p.island_border = p.separator;
        p.grid = opaque(&["Table.gridColor"]).unwrap_or(mix(bg, text, 0.09));
        p.header_bg = opaque(&["TableHeader.background"]).map_or(mix(bg, text, 0.04), behind);
        p.control_bg = opaque(&["TextField.background"]).map_or(bg, behind);
        p.control_border = opaque(&["Component.borderColor", "TextField.borderColor"])
            .filter(|c| contrast(*c, p.control_bg) >= 1.15)
            .unwrap_or(mix(bg, text, 0.22));
        p.popup_bg = opaque(&[
            "PopupMenu.background",
            "Popup.background",
            "Menu.background",
        ])
        .map_or(mix(bg, text, 0.04), behind);
        p.search_match = opaque(&["SearchMatch.startBackground", "SearchMatch.endBackground"])
            .map(behind)
            // It must stand out on a plain row and on the selected one.
            .filter(|c| contrast(*c, bg) >= 1.25 && contrast(*c, p.selection) >= 1.25)
            .unwrap_or_else(|| behind(mix(bg, p.warn, 0.6)));
        p.popup_border = opaque(&["Popup.borderColor"])
            .filter(|c| contrast(*c, p.popup_bg) >= 1.1)
            .unwrap_or(mix(bg, text, 0.18));
        p.stripe_selected =
            opaque(&["ToolWindow.Button.selectedBackground"]).map_or(mix(bg, text, 0.18), behind);
        p.badge_bg = mix(bg, text, 0.12);
        p.badge_fg = mix(bg, text, 0.85);

        p.editor_bg = bg;
        p.caret_row = mix(bg, text, 0.06);
        p.indent_guide = mix(bg, text, 0.13);
        p.gutter_fg = mix(bg, text, 0.45);
        p.gutter_fg_caret = mix(bg, text, 0.7);
        p.editor_selection = p.selection;
    }

    pub fn syntax(&self) -> Syntax {
        let mut s = Syntax::islands(self.dark);
        let Some(scheme) = &self.scheme else {
            return s;
        };
        // SQL's own colors first, then the ones every language shares.
        let pick = |into: &mut Color32, keys: &[&str]| {
            let color = keys.iter().find_map(|k| scheme.foreground.get(*k));
            if let Some(c) = color.and_then(|c| parse_color(c)) {
                *into = c;
            }
        };
        pick(&mut s.text, &["DEFAULT_IDENTIFIER", "TEXT"]);
        pick(&mut s.keyword, &["SQL_KEYWORD", "DEFAULT_KEYWORD"]);
        pick(&mut s.string, &["SQL_STRING", "DEFAULT_STRING"]);
        pick(&mut s.number, &["SQL_NUMBER", "DEFAULT_NUMBER"]);
        pick(&mut s.comment, &["SQL_COMMENT", "DEFAULT_LINE_COMMENT"]);
        pick(&mut s.ident, &["SQL_COLUMN", "DEFAULT_INSTANCE_FIELD"]);
        pick(
            &mut s.function,
            &[
                "SQL_PROCEDURE",
                "DEFAULT_FUNCTION_CALL",
                "DEFAULT_FUNCTION_DECLARATION",
            ],
        );
        s
    }
}

impl Scheme {
    fn editor(&self, p: &mut Palette) {
        let color = |key: &str| self.colors.get(key).and_then(|c| parse_color(c));
        let bg = self.background.get("TEXT").and_then(|c| parse_color(c));
        let text = self.foreground.get("TEXT").and_then(|c| parse_color(c));
        let text = text.unwrap_or(p.text);
        if let Some(bg) = bg {
            p.editor_bg = bg;
            p.caret_row = mix(bg, text, 0.06);
            p.indent_guide = mix(bg, text, 0.13);
            p.gutter_fg = mix(bg, text, 0.45);
            p.gutter_fg_caret = mix(bg, text, 0.7);
        }
        let set = |into: &mut Color32, keys: &[&str]| {
            if let Some(c) = keys.iter().find_map(|k| color(k)) {
                *into = blend(p.editor_bg, c);
            }
        };
        set(&mut p.caret_row, &["CARET_ROW_COLOR"]);
        set(&mut p.indent_guide, &["INDENT_GUIDE"]);
        set(&mut p.gutter_fg, &["LINE_NUMBERS_COLOR"]);
        set(
            &mut p.gutter_fg_caret,
            &["LINE_NUMBER_ON_CARET_ROW_COLOR", "LINE_NUMBERS_COLOR"],
        );
        set(&mut p.editor_selection, &["SELECTION_BACKGROUND"]);
        // Selected code keeps its colors, which the scheme may replace.
        p.editor_selection = readable(p.editor_selection, p.editor_bg, text, 3.0);
    }
}

// ------------------------------------------------------------------ storage

fn folder() -> PathBuf {
    crate::config::data_dir().join("themes")
}

fn file(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{}.json", crate::saved_consoles::file_stem(name)))
}

/// The imported themes, by name.
pub fn load() -> Vec<CustomTheme> {
    load_from(&folder())
}

fn load_from(dir: &Path) -> Vec<CustomTheme> {
    let mut themes: Vec<CustomTheme> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&read_file(&e.path(), MAX_THEME).ok()?).ok())
        .filter(|t: &CustomTheme| !t.name.is_empty())
        .collect();
    themes.sort_by_key(|t| t.name.to_lowercase());
    themes
}

/// Keeps the themes, replacing the ones already imported with the same name.
pub fn save(themes: &[CustomTheme]) -> Result<()> {
    save_to(&folder(), themes)
}

fn save_to(dir: &Path, themes: &[CustomTheme]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for theme in themes {
        std::fs::write(file(dir, &theme.name), serde_json::to_vec_pretty(theme)?)?;
    }
    Ok(())
}

pub fn remove(name: &str) -> Result<()> {
    Ok(std::fs::remove_file(file(&folder(), name))?)
}

/// What to tell the user after an import.
pub fn imported_message(themes: &[CustomTheme]) -> String {
    let names: BTreeSet<&str> = themes.iter().map(|t| t.name.as_str()).collect();
    match names.len() {
        1 => trf("Theme “{name}” imported", &[("name", &themes[0].name)]),
        n => trf("{count} themes imported", &[("count", &n)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    const THEME: &str = r##"{
        "name": "Night", "dark": true, "editorScheme": "/schemes/night.xml",
        "colors": { "bg": "#101820", "back": "bg", "sel": "#FFF000" },
        "ui": {
            "*": { "background": "back", "foreground": "#E0E0E0", "infoForeground": "nope" },
            "Tree.selectionBackground": "sel",
            "Table": { "gridColor": { "os.default": "#203040" } },
            "Button": { "default": { "startBackground": "#40C0A0" } },
            "Tree.rowHeight": 20
        }
    }"##;
    const SCHEME: &str = r#"<?xml version="1.0"?>
        <scheme name="_@user_Night" version="142" parent_scheme="Darcula">
          <colors>
            <option name="CARET_ROW_COLOR" value="182028"/>
            <option name="INDENT_GUIDE" value=""/>
          </colors>
          <attributes>
            <option name="TEXT"><value>
              <option name="FOREGROUND" value="d0d0d0"/><option name="BACKGROUND" value="a1420"/>
            </value></option>
            <option name="DEFAULT_KEYWORD"><value>
              <option name="FOREGROUND" value="ff8000"/></value></option>
            <option name="DEFAULT_FUNCTION_CALL" baseAttributes="DEFAULT_FUNCTION_DECLARATION"/>
            <option name="DEFAULT_FUNCTION_DECLARATION"><value>
              <option name="FOREGROUND" value="8000"/></value></option>
            <option name="SQL_COLUMN"><value>
              <option name="FOREGROUND" value="c0ffee"/></value></option>
          </attributes>
        </scheme>"#;

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn hex(value: &str) -> Color32 {
        parse_color(value).unwrap()
    }

    #[test]
    fn plugin_brings_its_theme_and_editor_scheme() {
        let jar = zip(&[
            ("META-INF/plugin.xml", b"<idea-plugin/>"),
            ("themes/night.theme.json", THEME.as_bytes()),
            ("themes/broken.theme.json", b"{"),
            ("schemes/night.xml", SCHEME.as_bytes()),
        ]);
        let plugin = zip(&[("night/lib/night.jar", &jar)]);
        for data in [jar, plugin] {
            let themes = from_archive(data).unwrap();
            assert_eq!(themes.len(), 1);
            let (theme, p, s) = (&themes[0], themes[0].palette(), themes[0].syntax());
            assert_eq!((theme.name.as_str(), theme.dark), ("Night", true));
            assert_eq!(p.island_bg, hex("#101820"));
            assert_eq!(p.text, hex("#E0E0E0"));
            assert_eq!(p.grid, hex("#203040"));
            assert_eq!(p.accent, hex("#40C0A0"));
            assert_eq!(p.editor_bg, hex("#0A1420"));
            assert_eq!(p.caret_row, hex("#182028"));
            assert_eq!(s.keyword, hex("#FF8000"));
            assert_eq!(s.function, hex("#008000"));
            assert_eq!(s.ident, hex("#C0FFEE"));
            assert_eq!(s.string, Syntax::islands(true).string);
            // Light text over the theme's yellow selection would be lost.
            assert!(contrast(p.selection, p.text) >= 4.5);
        }
    }

    #[test]
    fn scheme_alone_only_changes_the_editor() {
        let theme = from_scheme(parse_scheme(SCHEME.as_bytes()).unwrap());
        let (p, islands) = (theme.palette(), theme::islands(true));
        assert_eq!(theme.name, "Night");
        assert_eq!(p.island_bg, islands.island_bg);
        assert_eq!(p.accent, islands.accent);
        assert_eq!(p.editor_bg, hex("#0A1420"));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(from_archive(zip(&[("a.txt", b"x"), ("b.xml", b"<a/>")])).is_err());
        assert!(from_archive(b"not a zip".to_vec()).is_err());
        assert!(parse_theme(br#"{"name": "x"}"#, |_| None).is_err());
        assert!(parse_theme(br#"{"name": "x", "ui": {}}"#, |_| None).is_err());
        assert!(parse_scheme(b"<project name='x'/>").is_err());
    }

    #[test]
    fn unpacked_size_is_limited() {
        let data = zip(&[
            ("a.theme.json", &[b' '; 4096]),
            ("b.theme.json", &[b' '; 4096]),
        ]);
        assert!(unpack(data.clone(), &mut 5000).is_err());
        assert!(unpack(data, &mut 9000).is_ok());
    }

    #[test]
    fn themes_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("datacraft-themes-{}", std::process::id()));
        let theme = parse_theme(THEME.as_bytes(), |_| Some(SCHEME.into())).unwrap();
        save_to(&dir, std::slice::from_ref(&theme)).unwrap();
        std::fs::write(dir.join("damaged.json"), "{").unwrap();
        let loaded = load_from(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, [theme]);
    }
}
