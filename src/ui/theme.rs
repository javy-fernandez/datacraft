//! "Islands" visual theme (Light / Dark) taken from the DataGrip 2026.2 themes
//! (`ManyIslandsLight.theme.json`, `ManyIslandsDark.theme.json` and the "Light" / "Dark"
//! editor schemes), Inter + JetBrains Mono fonts and common painting helpers.

use crate::db::{ConnectionConfig, Environment};
use crate::i18n::{tr, tr_ctx};
use crate::sql;
use crate::ui::custom_theme::CustomTheme;
use crate::ui::icons::{self, Ico};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect, Response,
    Sense, Shadow, Stroke, TextStyle, Ui, Vec2, vec2,
};
use std::cell::Cell;
use std::sync::Arc;

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// `#RRGGBBAA` as in IntelliJ themes (non-premultiplied alpha).
const fn hexa(rgba: u32) -> Color32 {
    let a = rgba & 0xFF;
    Color32::from_rgba_premultiplied(
        (((rgba >> 24) & 0xFF) * a / 255) as u8,
        (((rgba >> 16) & 0xFF) * a / 255) as u8,
        (((rgba >> 8) & 0xFF) * a / 255) as u8,
        a as u8,
    )
}

/// Palette used by the custom components. Each field names the source theme key.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// MainWindow.background / MainToolbar / StatusBar / ToolWindow.Stripe (main-window-bg).
    pub main_bg: Color32,
    /// Island.borderColor / ToolWindow.background / editor-bg.
    pub island_bg: Color32,
    /// editor-border (subtle island border and inner separators).
    pub island_border: Color32,
    /// text-default.
    pub text: Color32,
    /// text-muted (StatusBar.Widget.foreground, Breadcrumbs).
    pub text_muted: Color32,
    /// text-secondary (infoForeground: counters, column types).
    pub muted: Color32,
    /// text-disabled.
    pub disabled: Color32,
    /// Line icon color ("new UI" gray).
    pub icon: Color32,
    /// toolbar-bg-hovered.
    pub hover: Color32,
    /// toolbar-bg-pressed.
    pub pressed: Color32,
    /// Tree/Table.selectionBackground (selection-bg-active).
    pub selection: Color32,
    /// selectionInactiveBackground.
    pub selection_inactive: Color32,
    /// List/Tree.hoverBackground.
    pub row_hover: Color32,
    /// EditorTabs.underlinedTabBackground / underlinedBorderColor.
    pub tab_selected_bg: Color32,
    pub tab_selected_border: Color32,
    /// Component.borderColor (control-border).
    pub control_border: Color32,
    /// TextField.background (control-bg).
    pub control_bg: Color32,
    /// Button.default.startBackground (control-brand-bg).
    pub accent: Color32,
    /// Lines between toolbars and groups of controls (Separator.separatorColor).
    pub separator: Color32,
    /// Table.gridColor.
    pub grid: Color32,
    /// Table header background.
    pub header_bg: Color32,
    /// Behind the text a search found (SearchMatch.startBackground).
    pub search_match: Color32,
    /// Popup.background.
    pub popup_bg: Color32,
    /// Popup.borderColor.
    pub popup_border: Color32,
    /// Background of the active button in the tool window stripe.
    pub stripe_selected: Color32,
    /// List.Tag (tree badges).
    pub badge_bg: Color32,
    pub badge_fg: Color32,
    // --- editor scheme ---
    pub editor_bg: Color32,
    pub gutter_fg: Color32,
    pub gutter_fg_caret: Color32,
    pub caret_row: Color32,
    pub indent_guide: Color32,
    pub editor_selection: Color32,
    /// DataGrip Islands editor scheme's CONSOLE_RANGE_TO_EXECUTE: unfilled BOXED effect.
    pub execution_scope_border: Color32,
    // --- states ---
    pub error: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub run: Color32,
    pub stop: Color32,
    // --- object icons ---
    pub db_icon: Color32,
    pub table_icon: Color32,
    pub view_icon: Color32,
    pub folder_icon: Color32,
    pub schema_icon: Color32,
    pub column_icon: Color32,
    pub key_icon: Color32,
    pub routine_icon: Color32,
    // --- data editing (approximating the DataGrip grid) ---
    /// Modified cell pending save.
    pub cell_modified: Color32,
    /// New row pending insert.
    pub row_added: Color32,
    /// Row marked for deletion.
    pub row_deleted: Color32,
}

pub const LIGHT: Palette = Palette {
    dark: false,
    main_bg: hex(0xE9EAEE),
    island_bg: hex(0xFFFFFF),
    island_border: hex(0xE9EAEE),
    text: hex(0x000000),
    text_muted: hex(0x5F6269),
    muted: hex(0x666970),
    disabled: hex(0x9FA2A8),
    icon: hex(0x6C707E),
    hover: hexa(0x00000012),
    pressed: hexa(0x00000020),
    selection: hex(0xD0DFFE),
    selection_inactive: hex(0xE9EAEE),
    row_hover: hexa(0x00000008),
    tab_selected_bg: hex(0xE3EBFE),
    tab_selected_border: hex(0xA7C5FF),
    control_border: hex(0xD1D3D9),
    control_bg: hex(0xFFFFFF),
    accent: hex(0x3871E1),
    separator: hex(0xDDDFE4),
    grid: hex(0xE9EAEE),
    header_bg: hex(0xF7F8F9),
    search_match: hex(0xFFEB99),
    popup_bg: hex(0xFFFFFF),
    popup_border: hex(0xD1D3D9),
    stripe_selected: hex(0xDDDFE4),
    badge_bg: hex(0xEBECF0),
    badge_fg: hex(0x494B57),
    editor_bg: hex(0xFFFFFF),
    gutter_fg: hex(0x8A8F9C),
    gutter_fg_caret: hex(0x767A8A),
    caret_row: hex(0xF5F8FE),
    indent_guide: hex(0xEBECF0),
    editor_selection: hex(0xA6D2FF),
    execution_scope_border: hex(0xBAA8FF),
    error: hex(0xC54E58),
    ok: hex(0x338555),
    warn: hex(0xA56906),
    run: hex(0x369650),
    stop: hex(0xDB5C5C),
    db_icon: hex(0x3871E1),
    table_icon: hex(0x6B85AE),
    view_icon: hex(0x4E9D6C),
    folder_icon: hex(0x7A8CAD),
    schema_icon: hex(0x8060DB),
    column_icon: hex(0x7B8094),
    key_icon: hex(0xD9A343),
    routine_icon: hex(0xC2702E),
    cell_modified: hex(0xFFF0C2),
    row_added: hex(0xDDF1E1),
    row_deleted: hex(0xF3E1E2),
};

pub const DARK: Palette = Palette {
    dark: true,
    main_bg: hex(0x26282C),
    island_bg: hex(0x191A1C),
    island_border: hex(0x26282C),
    text: hex(0xD1D3D9),
    text_muted: hex(0x9FA2A8),
    muted: hex(0x93969D),
    disabled: hex(0x4C4F56),
    icon: hex(0xA4A7AE),
    hover: hexa(0xFFFFFF17),
    pressed: hexa(0xFFFFFF21),
    selection: hex(0x2A4371),
    selection_inactive: hex(0x33353B),
    row_hover: hexa(0xFFFFFF10),
    tab_selected_bg: hex(0x233558),
    tab_selected_border: hex(0x2E4D89),
    control_border: hex(0x40434A),
    control_bg: hex(0x191A1C),
    accent: hex(0x3871E1),
    separator: hex(0x393B40),
    grid: hex(0x2B2D31),
    header_bg: hex(0x212326),
    search_match: hex(0x6A5A2C),
    popup_bg: hex(0x26282C),
    popup_border: hex(0x33353B),
    stripe_selected: hex(0x40434A),
    badge_bg: hex(0x33353B),
    badge_fg: hex(0xB5B7BD),
    editor_bg: hex(0x191A1C),
    gutter_fg: hex(0x6B6F78),
    gutter_fg_caret: hex(0xA1A3AB),
    caret_row: hex(0x26282E),
    indent_guide: hex(0x313438),
    editor_selection: hex(0x214283),
    execution_scope_border: hex(0x3D7A49),
    error: hex(0xF57E84),
    ok: hex(0x6DB083),
    warn: hex(0xD59637),
    run: hex(0x5FB865),
    stop: hex(0xDB5C5C),
    db_icon: hex(0x71A1FE),
    table_icon: hex(0x8B9EC0),
    view_icon: hex(0x6DB083),
    folder_icon: hex(0x8E9BB4),
    schema_icon: hex(0xA894F6),
    column_icon: hex(0x9FA2A8),
    key_icon: hex(0xE4AD5F),
    routine_icon: hex(0xE39A5F),
    cell_modified: hex(0x514018),
    row_added: hex(0x233F2D),
    row_deleted: hex(0x45282B),
};

/// Height and corner radius of toolbar controls.
pub const CONTROL_H: f32 = 26.0;
pub const CONTROL_RADIUS: f32 = 6.0;

impl Palette {
    /// The color of a file's name for Git, as in JetBrains' IDEs.
    pub fn change(&self, change: crate::git::Change) -> Color32 {
        use crate::git::Change;
        match change {
            Change::Modified => self.db_icon,
            Change::Added => self.ok,
            Change::Untracked => self.routine_icon,
            Change::Deleted => self.muted,
            Change::Conflict => self.error,
        }
    }
}

/// The built-in Islands colors.
pub fn islands(dark: bool) -> Palette {
    if dark { DARK } else { LIGHT }
}

thread_local! {
    /// The imported theme in use, on the thread that paints.
    static CUSTOM: Cell<Option<(Palette, sql::Palette)>> = const { Cell::new(None) };
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

/// Uses an imported theme (`None` = Islands). Call [`apply`] afterwards.
pub fn set_custom(theme: Option<&CustomTheme>) {
    CUSTOM.set(theme.map(|t| (t.palette(), t.syntax())));
    REVISION.set(REVISION.get() + 1);
}

/// Changes with the imported theme, for what keeps colored text between frames.
pub fn revision() -> u64 {
    REVISION.get()
}

fn custom(dark: bool) -> Option<(Palette, sql::Palette)> {
    CUSTOM.get().filter(|(p, _)| p.dark == dark)
}

pub fn palette(dark: bool) -> Palette {
    custom(dark).map_or_else(|| islands(dark), |(p, _)| p)
}

/// The SQL editor's text colors.
pub fn syntax(dark: bool) -> sql::Palette {
    custom(dark).map_or_else(|| sql::Palette::islands(dark), |(_, s)| s)
}

/// Contrast ratio of two opaque colors, as WCAG defines it.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |c: Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Palette for the `Ui`'s mode.
pub fn pal(ui: &Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

// ------------------------------------------------------------------ fonts

pub const FONT_BOLD: &str = "bold";
pub const FONT_MONO_BOLD: &str = "mono-bold";
pub const FONT_MONO_ITALIC: &str = "mono-italic";

/// For the titles of dialogs. Panels, sections and lists use the regular weight (`title`).
pub fn bold(size: f32) -> FontId {
    FontId::new(ui_px(size), FontFamily::Name(FONT_BOLD.into()))
}

/// The title of a panel or section: regular weight, like in `JetBrains` IDEs.
pub fn title(size: f32) -> FontId {
    FontId::proportional(ui_px(size))
}

/// The editor font near `size`, for the SQL editor and the grid. At low scales the size is
/// adjusted so that each character takes a whole number of pixels: otherwise glyphs land between
/// pixels, and text looks uneven and heavy.
pub fn mono(ui: &Ui, size: f32) -> FontId {
    let font = FontId::monospace(size);
    let ppp = ui.pixels_per_point();
    if ppp >= 1.5 {
        return font;
    }
    let cell = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * ppp;
    if cell < 1.0 {
        return font;
    }
    FontId::monospace(size * cell.round() / cell)
}

/// Height of a line of SQL in the editor.
pub fn code_line_height(font: &FontId) -> f32 {
    (font.size * 1.65).round()
}

/// System fonts for the scripts Inter and JetBrains Mono lack (Chinese, Japanese, Korean,
/// Thai…), in order. Each group uses the first file that exists; they are read from disk, not
/// bundled (a CJK font weighs 20 MB). `%WINDIR%` is the Windows folder.
const SYSTEM_FONTS: &[&[&str]] = &[
    // CJK and Hangul; on macOS also Thai, Hebrew, Arabic, Devanagari…
    &[
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "%WINDIR%/Fonts/msyh.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
    ],
    // Korean (Microsoft YaHei has no Hangul).
    &["%WINDIR%/Fonts/malgun.ttf"],
    // Thai.
    &[
        "%WINDIR%/Fonts/LeelawUI.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
    ],
];

/// The system fallback fonts found, read once per run.
fn system_fonts() -> &'static [(String, Arc<FontData>)] {
    static FONTS: std::sync::OnceLock<Vec<(String, Arc<FontData>)>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let windir = std::env::var("WINDIR")
            .or_else(|_| std::env::var("SystemRoot"))
            .unwrap_or_else(|_| r"C:\Windows".into());
        SYSTEM_FONTS
            .iter()
            .filter_map(|group| {
                group.iter().find_map(|path| {
                    let path = path.replace("%WINDIR%", &windir);
                    let bytes = std::fs::read(&path).ok()?;
                    Some((
                        format!("system:{path}"),
                        Arc::new(FontData::from_owned(bytes)),
                    ))
                })
            })
            .collect()
    })
}

/// The bundled fonts, by the names Settings stores.
pub const INTER: &str = "Inter";
pub const JETBRAINS_MONO: &str = "JetBrains Mono";
/// Windows' own interface font. Not the default: without ClearType it looks worse than Inter (#83).
pub const SEGOE_UI: &str = "Segoe UI";

/// The interface's base text size, in points; [`ui_px`] scales the others with it.
pub const DEFAULT_UI_FONT_SIZE: f32 = 13.0;

/// Whether text uses the color stripes of the screen's pixels, as ClearType does.
pub use egui::epaint::text::subpixel_rendering;

/// Turns [`subpixel_rendering`] on or off; the fonts must be installed again and [`apply`] run.
/// Only for a device where `egui_wgpu::supports_subpixel_text` holds.
pub fn set_subpixel_rendering(on: bool) {
    egui::epaint::text::set_subpixel_rendering(on);
}

/// The interface text size when none is picked: 12 pt on Windows in grayscale, where text looks
/// crisper smaller, as in Windows' own apps (#83); 13 pt otherwise.
pub fn default_ui_font_size() -> f32 {
    if cfg!(windows) && !subpixel_rendering() {
        12.0
    } else {
        DEFAULT_UI_FONT_SIZE
    }
}

/// The interface and editor fonts picked in Settings (`None` = the default).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FontChoice {
    pub ui: Option<String>,
    pub editor: Option<String>,
}

/// The interface font when none is picked: Inter on every system.
pub fn default_ui_font() -> &'static str {
    INTER
}

/// Interface text scale, as f32 bits (1.0 = the 13 pt default).
static UI_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);

/// Sets the interface text size; [`apply`] must run again for the text styles to follow.
pub fn set_ui_font_size(size: f32) {
    let scale = size.clamp(8.0, 24.0) / DEFAULT_UI_FONT_SIZE;
    UI_SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// An interface text size designed for 13 pt, at the size picked in Settings.
pub fn ui_px(size: f32) -> f32 {
    size * f32::from_bits(UI_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// With subpixel rendering, letters keep their shape: only their height is fitted to the grid.
/// Otherwise, on Windows, grid-fit stems horizontally too (egui's default keeps them where the outline
/// puts them), so text stays crisp at 100 % scale (#83). macOS and Linux keep egui's
/// default rendering, which looks better there. The editor font has cells of whole pixels
/// (see [`mono`]), so its glyphs need no positions between pixels, which blur them.
fn tweaked(data: FontData, mono: bool) -> FontData {
    let subpixels = subpixel_rendering();
    if !cfg!(windows) && !subpixels {
        return data;
    }
    data.tweak(egui::epaint::text::FontTweak {
        hinting_target: egui::epaint::text::HintingTarget::Smooth(
            egui::epaint::text::SmoothHinting {
                light: subpixels,
                symmetric_rendering: false,
                preserve_linear_metrics: false,
            },
        ),
        subpixel_binning: mono.then_some(false),
        ..Default::default()
    })
}

/// Inter (hinted TrueType on Windows, where it's grid-fitted; the plain OpenType elsewhere).
fn inter() -> (&'static [u8], &'static [u8]) {
    #[cfg(windows)]
    return (
        include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
        include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    );
    #[cfg(not(windows))]
    return (
        include_bytes!("../../assets/fonts/Inter-Regular.otf"),
        include_bytes!("../../assets/fonts/Inter-SemiBold.otf"),
    );
}

/// Segoe UI and Segoe UI Semibold from the Windows fonts folder, read once.
fn segoe_ui() -> Option<(&'static [u8], &'static [u8])> {
    static FILES: std::sync::OnceLock<Option<(&'static [u8], &'static [u8])>> =
        std::sync::OnceLock::new();
    *FILES.get_or_init(|| {
        if !cfg!(windows) {
            return None;
        }
        let windir = std::env::var("WINDIR")
            .or_else(|_| std::env::var("SystemRoot"))
            .unwrap_or_else(|_| r"C:\Windows".into());
        let read = |file: &str| -> Option<&'static [u8]> {
            let bytes = std::fs::read(std::path::Path::new(&windir).join("Fonts").join(file));
            Some(Box::leak(bytes.ok()?.into_boxed_slice()))
        };
        Some((read("segoeui.ttf")?, read("seguisb.ttf")?))
    })
}

/// The bundled fonts with the default choice, for tests. See [`install_fonts_with`].
#[cfg(test)]
pub fn install_fonts(ctx: &egui::Context) {
    install_fonts_with(ctx, &FontChoice::default());
}

/// The interface font (proportional and bold) and the editor font (monospace, its bold and
/// italic), from `choice`. A picked font that isn't installed falls back to the default.
/// egui's default fonts remain as fallback for symbols and emoji, and system fonts for CJK,
/// Hangul, Thai…
pub fn install_fonts_with(ctx: &egui::Context, choice: &FontChoice) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, data: FontData| {
        fonts.font_data.insert(
            name.to_owned(),
            Arc::new(tweaked(data, name.starts_with("mono"))),
        );
    };

    let ui_name = choice.ui.as_deref().unwrap_or(default_ui_font());
    let ui = match ui_name {
        INTER => None,
        SEGOE_UI if segoe_ui().is_some() => {
            segoe_ui().map(|(r, b)| (FontData::from_static(r), FontData::from_static(b)))
        }
        name => crate::ui::fonts::load(name, fontdb::Weight::SEMIBOLD)
            .map(|f| ((*f.regular).clone(), (*f.bold).clone())),
    };
    let (regular, semibold) = ui.unwrap_or_else(|| {
        let (r, b) = inter();
        (FontData::from_static(r), FontData::from_static(b))
    });
    add("ui", regular);
    add("ui-bold", semibold);

    let editor = choice
        .editor
        .as_deref()
        .filter(|name| *name != JETBRAINS_MONO)
        .and_then(|name| crate::ui::fonts::load(name, fontdb::Weight::BOLD));
    match editor {
        Some(faces) => {
            add("mono", (*faces.regular).clone());
            add("mono-bold", (*faces.bold).clone());
            add("mono-italic", (*faces.italic).clone());
        }
        None => {
            add(
                "mono",
                FontData::from_static(include_bytes!(
                    "../../assets/fonts/JetBrainsMono-Regular.ttf"
                )),
            );
            add(
                "mono-bold",
                FontData::from_static(include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf")),
            );
            add(
                "mono-italic",
                FontData::from_static(include_bytes!(
                    "../../assets/fonts/JetBrainsMono-Italic.ttf"
                )),
            );
        }
    }

    let mut fallback_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut fallback_mono = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    for (name, data) in system_fonts() {
        fonts.font_data.insert(name.clone(), data.clone());
        fallback_prop.push(name.clone());
        fallback_mono.push(name.clone());
    }
    let with = |first: &str, rest: &[String]| -> Vec<String> {
        let mut v = vec![first.to_owned()];
        v.extend(rest.iter().cloned());
        v
    };
    fonts
        .families
        .insert(FontFamily::Proportional, with("ui", &fallback_prop));
    fonts
        .families
        .insert(FontFamily::Monospace, with("mono", &fallback_mono));
    fonts.families.insert(
        FontFamily::Name(FONT_BOLD.into()),
        with("ui-bold", &fallback_prop),
    );
    fonts.families.insert(
        FontFamily::Name(FONT_MONO_BOLD.into()),
        with("mono-bold", &fallback_mono),
    );
    fonts.families.insert(
        FontFamily::Name(FONT_MONO_ITALIC.into()),
        with("mono-italic", &fallback_mono),
    );
    ctx.set_fonts(fonts);
}

// ------------------------------------------------------------------ visuals

/// How heavy text looks: Settings → Appearance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TextWeight {
    Light,
    #[default]
    Normal,
    Strong,
}

static TEXT_WEIGHT: std::sync::Mutex<TextWeight> = std::sync::Mutex::new(TextWeight::Normal);

/// Takes effect with the next `apply`.
pub fn set_text_weight(weight: TextWeight) {
    *TEXT_WEIGHT.lock().unwrap() = weight;
}

/// `normal`, thinned or strengthened as picked in Settings.
fn weighted(
    normal: egui::epaint::FontColorTransferFunction,
    weight: TextWeight,
) -> egui::epaint::FontColorTransferFunction {
    let factor = match weight {
        TextWeight::Light => 1.25,
        TextWeight::Normal => return normal,
        TextWeight::Strong => 0.8,
    };
    egui::epaint::FontColorTransferFunction::Gamma(normal.to_gamma() * factor)
}

/// How glyph coverage turns into opacity. Subpixel text on a light background is thinned to the
/// weight of `JetBrains` IDEs on Windows, measured on the same digits. In grayscale, Windows text would be paler than theirs, so dark text on a
/// light background gets its edges strengthened, closer to native apps (#83). In dark mode
/// egui's default does that so much that text looks bold, so Windows uses a lighter curve.
fn text_contrast(
    dark: bool,
    windows: bool,
    subpixels: bool,
) -> egui::epaint::FontColorTransferFunction {
    use egui::epaint::FontColorTransferFunction as F;
    if subpixels {
        return F::Gamma(if dark { 0.9 } else { 1.2 });
    }
    match (dark, windows) {
        (true, true) => F::Gamma(0.8),
        (true, false) => F::DARK_MODE_DEFAULT,
        (false, true) => F::Gamma(0.7),
        (false, false) => F::LIGHT_MODE_DEFAULT,
    }
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    let p = palette(dark);
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.main_bg;
    v.window_fill = p.popup_bg;
    v.extreme_bg_color = p.control_bg;
    v.text_edit_bg_color = Some(p.control_bg);
    v.faint_bg_color = p.header_bg;
    v.code_bg_color = p.editor_bg;
    v.window_stroke = Stroke::new(1.0, p.popup_border);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 38 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 90 } else { 28 }),
    };
    v.override_text_color = None;
    v.hyperlink_color = p.accent;
    v.error_fg_color = p.error;
    v.warn_fg_color = p.warn;
    v.selection.bg_fill = p.editor_selection;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.striped = false;
    v.interact_cursor = None;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.text_options.color_transfer_function = weighted(
        text_contrast(dark, cfg!(windows), subpixel_rendering()),
        *TEXT_WEIGHT.lock().unwrap(),
    );

    let hovered_border = match custom(dark) {
        Some((p, _)) => blend(p.control_border, p.text.gamma_multiply(0.25)),
        None if dark => hex(0x5F6269),
        None => hex(0xB5B7BD),
    };
    let r = CornerRadius::same(6);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.island_bg;
    w.noninteractive.weak_bg_fill = p.island_bg;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.island_border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = p.control_bg;
    w.inactive.weak_bg_fill = p.control_bg;
    w.inactive.bg_stroke = Stroke::new(1.0, p.control_border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = p.control_bg;
    w.hovered.weak_bg_fill = blend(p.control_bg, p.hover);
    w.hovered.bg_stroke = Stroke::new(1.0, hovered_border);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = p.control_bg;
    w.active.weak_bg_fill = blend(p.control_bg, p.pressed);
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open.bg_fill = p.control_bg;
    w.open.weak_bg_fill = blend(p.control_bg, p.hover);
    w.open.bg_stroke = Stroke::new(1.0, p.accent);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = r;

    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, v);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(ui_px(11.0))),
            (TextStyle::Body, FontId::proportional(ui_px(13.0))),
            (TextStyle::Button, FontId::proportional(ui_px(13.0))),
            (TextStyle::Heading, bold(15.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.combo_height = 300.0;
        s.spacing.icon_width = 14.0;
        s.spacing.icon_width_inner = 8.0;
        s.spacing.scroll = scroll_style();
        s.interaction.selectable_labels = false;
    });
}

/// IntelliJ-style scroll bars: thin, gray and rounded over a transparent track. They float
/// over the content (no layout change) but are always visible when there is something to
/// scroll; they widen on hover.
pub fn scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        floating: true,
        bar_width: 9.0,
        floating_width: 6.0,
        floating_allocated_width: 0.0,
        bar_inner_margin: 2.0,
        bar_outer_margin: 2.0,
        handle_min_length: 24.0,
        // Text color (not `bg_fill`, which in Islands Light is white like the island).
        foreground_color: true,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        dormant_handle_opacity: 0.26,
        active_handle_opacity: 0.36,
        interact_handle_opacity: 0.5,
        ..egui::style::ScrollStyle::floating()
    }
}

/// Blends a translucent color over an opaque one.
pub fn blend(base: Color32, over: Color32) -> Color32 {
    let a = over.a() as f32 / 255.0;
    if a <= 0.0 {
        return base;
    }
    // `over` is premultiplied.
    let mix = |b: u8, o: u8| (b as f32 * (1.0 - a) + o as f32).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(
        mix(base.r(), over.r()),
        mix(base.g(), over.g()),
        mix(base.b(), over.b()),
    )
}

// ------------------------------------------------------------------ widget helpers

/// Toolbar icon button (ActionButton): 26x26, rounded hover.
pub fn icon_button(ui: &mut Ui, ico: Ico, enabled: bool, tooltip: &str) -> Response {
    icon_button_sized(ui, ico, enabled, tooltip, CONTROL_H)
}

pub fn icon_button_sized(
    ui: &mut Ui,
    ico: Ico,
    enabled: bool,
    tooltip: &str,
    size: f32,
) -> Response {
    let p = pal(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    if !tooltip.is_empty() {
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, false, tooltip)
        });
    }
    if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
        let fill = if resp.is_pointer_button_down_on() {
            p.pressed
        } else {
            p.hover
        };
        ui.painter().rect_filled(rect, 6.0, fill);
    }
    let color = if enabled { p.icon } else { p.disabled };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        ico,
        color,
        &p,
        enabled,
    );
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// The sign in front of a warning.
pub fn warning_icon(ui: &mut Ui) {
    let p = pal(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    icons::paint(ui.painter(), rect, Ico::Problems, p.warn, &p, true);
}

/// Flat text button (with optional chevron) in the MainToolbar.Dropdown style.
pub fn flat_button(
    ui: &mut Ui,
    leading: Option<Ico>,
    text: &str,
    font: FontId,
    chevron: bool,
    enabled: bool,
) -> Response {
    let p = pal(ui);
    let color = if enabled { p.text } else { p.disabled };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let lead_w = if leading.is_some() { 22.0 } else { 0.0 };
    let chev_w = if chevron { 16.0 } else { 0.0 };
    let w = 8.0 + lead_w + galley.size().x + chev_w + 8.0;
    let h = 26.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text));
    if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
        let fill = if resp.is_pointer_button_down_on() {
            p.pressed
        } else {
            p.hover
        };
        ui.painter().rect_filled(rect, 6.0, fill);
    }
    let mut x = rect.left() + 8.0;
    if let Some(ico) = leading {
        icons::paint(
            ui.painter(),
            Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)),
            ico,
            p.icon,
            &p,
            enabled,
        );
        x += lead_w;
    }
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley.clone(),
        color,
    );
    x += galley.size().x + 2.0;
    if chevron {
        icons::paint(
            ui.painter(),
            Rect::from_min_size(egui::pos2(x, rect.center().y - 7.0), Vec2::splat(14.0)),
            Ico::ChevronDown,
            p.muted,
            &p,
            enabled,
        );
    }
    resp
}

/// Compact icon-and-label action, with a subtle selected state.
pub fn tool_button(ui: &mut Ui, icon: Ico, text: &str, selected: bool) -> Response {
    text_tool_button(ui, icon, text, selected, false)
}

pub fn add_button(ui: &mut Ui, icon: Ico, text: &str) -> Response {
    text_tool_button(ui, icon, text, false, true)
}

fn text_tool_button(
    ui: &mut Ui,
    icon: Ico,
    text: &str,
    selected: bool,
    accented: bool,
) -> Response {
    let p = pal(ui);
    let text_color = if !ui.is_enabled() {
        p.disabled
    } else if accented {
        p.accent
    } else {
        p.text
    };
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(crate::ui::theme::ui_px(12.5)),
        text_color,
    );
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 36.0, CONTROL_H), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            text,
        )
    });
    if selected {
        ui.painter().rect(
            rect,
            CONTROL_RADIUS,
            p.tab_selected_bg,
            Stroke::new(1.0, p.tab_selected_border),
            egui::StrokeKind::Inside,
        );
    } else if accented {
        ui.painter().rect(
            rect,
            CONTROL_RADIUS,
            blend(
                p.island_bg,
                p.accent
                    .gamma_multiply(if response.hovered() { 0.22 } else { 0.12 }),
            ),
            Stroke::new(1.0, p.accent.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
    } else if response.hovered() {
        ui.painter().rect_filled(rect, CONTROL_RADIUS, p.hover);
    }
    let color = if !ui.is_enabled() {
        p.disabled
    } else if selected || accented {
        p.accent
    } else {
        p.icon
    };
    icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.left_center() + vec2(6.0, -8.0), Vec2::splat(16.0)),
        icon,
        color,
        &p,
        ui.is_enabled(),
    );
    ui.painter().galley(
        rect.left_center() + vec2(28.0, -galley.size().y / 2.0),
        galley,
        p.text,
    );
    response
}

pub fn icon_tab(ui: &mut Ui, icon: Ico, label: &str, selected: bool) -> Response {
    let p = pal(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CONTROL_H), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            CONTROL_RADIUS,
            if selected { p.tab_selected_bg } else { p.hover },
        );
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(15.0)),
        icon,
        if selected { p.accent } else { p.icon },
        &p,
        ui.is_enabled(),
    );
    response.on_hover_text(label)
}

/// Thin vertical toolbar separator.
/// A checkbox with square corners: with the ones of buttons it looks like a radio button.
pub fn checkbox(ui: &mut Ui, value: &mut bool, text: impl Into<egui::WidgetText>) -> Response {
    checkbox_of(ui, value, false, text)
}

/// `some`: of the things it stands for only some are checked.
pub fn checkbox_of(
    ui: &mut Ui,
    value: &mut bool,
    some: bool,
    text: impl Into<egui::WidgetText>,
) -> Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.corner_radius = CornerRadius::same(3);
        }
        ui.add(egui::Checkbox::new(value, text.into()).indeterminate(some))
    })
    .inner
}

pub fn toolbar_separator(ui: &mut Ui) {
    let p = pal(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, p.separator),
    );
}

/// Blue primary button (Button.default).
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    let color = if contrast(p.accent, Color32::WHITE) >= 2.5 {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(color))
            .fill(p.accent)
            .stroke(Stroke::new(1.0, p.accent))
            .corner_radius(6)
            .min_size(vec2(72.0, 28.0)),
    )
}

/// Secondary button (control-border outline).
pub fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(text)
            .corner_radius(6)
            .min_size(vec2(72.0, 28.0)),
    )
}

/// Rounded gray badge (List.Tag).
pub fn paint_badge(ui: &Ui, left_center: egui::Pos2, text: &str) -> Rect {
    let p = pal(ui);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(crate::ui::theme::ui_px(11.0)),
        p.badge_fg,
    );
    let rect = Rect::from_min_size(
        egui::pos2(left_center.x, left_center.y - 9.0),
        vec2(galley.size().x + 12.0, 18.0),
    );
    ui.painter().rect_filled(rect, 5.0, p.badge_bg);
    ui.painter().galley(
        egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.badge_fg,
    );
    rect
}

/// Name of a data source environment.
pub fn environment_name(env: Environment) -> &'static str {
    match env {
        Environment::None => tr_ctx("environment", "None"),
        Environment::Development => tr("Development"),
        Environment::Staging => tr("Staging"),
        Environment::Production => tr("Production"),
    }
}

/// Environment of a data source and its badge colour, if it has one.
pub fn environment(cfg: &ConnectionConfig) -> Option<(Environment, Color32)> {
    cfg.environment_badge()
        .map(|(env, [r, g, b])| (env, Color32::from_rgb(r, g, b)))
}

/// Pill with the environment's name in its colour.
pub fn environment_badge(ui: &mut Ui, env: Environment, color: Color32) -> Response {
    let name = environment_name(env);
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), title(11.0), color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 20.0), Sense::hover());
    // Painted text: spelled out for screen readers (and UI tests).
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, name));
    ui.painter().rect(
        rect,
        10.0,
        color.gamma_multiply(0.16),
        Stroke::new(1.0, color.gamma_multiply(0.7)),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    resp
}

/// "Island" frame: rounded card with the tool window background.
pub fn island_frame(p: &Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.island_bg)
        .corner_radius(CornerRadius::same(10))
}

/// Island that fills exactly all the available space of `ui` (e.g. a resizable panel):
/// the content is clipped inside and never grows the island or the panel, so the rounded
/// corners and the gap between islands are kept at any size.
pub fn fixed_island<R>(ui: &mut Ui, p: &Palette, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), p.island_bg);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let r = add_contents(&mut child);
    ui.advance_cursor_after_rect(rect);
    r
}

/// Fixed-height row that cannot widen its parent: whatever does not fit is clipped.
pub fn clipped_row<R>(ui: &mut Ui, height: f32, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width().max(0.0), height));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let r = add_contents(&mut child);
    ui.advance_cursor_after_rect(rect);
    r
}

/// Side of a row split with `split_row`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Row with a left group and a right-aligned group that never overlap: the right side is
/// drawn first (it has priority) and the left one takes what is left, clipped if it does
/// not fit. `add` is called twice, once per side.
pub fn split_row(ui: &mut Ui, mut add: impl FnMut(&mut Ui, Side)) {
    let rect = ui.available_rect_before_wrap();
    let clip = ui.clip_rect();
    let mut right = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    right.set_clip_rect(rect.intersect(clip));
    add(&mut right, Side::Right);
    let right_w = right.min_rect().width();
    let left_right = (rect.right() - right_w - 8.0).max(rect.left());
    let left_rect = Rect::from_min_max(rect.min, egui::pos2(left_right, rect.bottom()));
    let mut left = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    left.set_clip_rect(left_rect.intersect(clip));
    add(&mut left, Side::Left);
    ui.advance_cursor_after_rect(rect);
}

/// Half the gap between islands (Island.borderWidth = 6).
pub const ISLAND_GAP: i8 = 3;

/// Rounded tab (EditorTabs / tool window tabs). Returns the tab's response and whether its
/// "×" was clicked.
pub fn tab(
    ui: &mut Ui,
    selected: bool,
    ico: Option<Ico>,
    text: &str,
    closable: bool,
) -> (Response, bool) {
    let button = closable.then_some(TabButton::Close);
    tab_with(ui, selected, ico, text, button, Sense::click())
}

/// What the button at the end of a tab does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TabButton {
    Close,
    /// Shown all the time: it also tells that the tab is pinned.
    Unpin,
}

/// [`tab`] that can also be dragged or pinned. Returns whether its button was clicked.
pub fn tab_with(
    ui: &mut Ui,
    selected: bool,
    ico: Option<Ico>,
    text: &str,
    button: Option<TabButton>,
    sense: Sense,
) -> (Response, bool) {
    let p = pal(ui);
    let font = FontId::proportional(crate::ui::theme::ui_px(13.0));
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, p.text);
    let icon_w = if ico.is_some() { 22.0 } else { 0.0 };
    let close_w = if button.is_some() { 22.0 } else { 0.0 };
    let w = 10.0 + icon_w + galley.size().x + close_w + 10.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), sense);
    // The text is painted, so screen readers (and UI tests) need it spelled out.
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, text)
    });
    if selected {
        ui.painter().rect(
            rect,
            6.0,
            p.tab_selected_bg,
            Stroke::new(1.0, p.tab_selected_border),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    let mut x = rect.left() + 10.0;
    if let Some(ico) = ico {
        icons::paint(
            ui.painter(),
            Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)),
            ico,
            p.icon,
            &p,
            true,
        );
        x += icon_w;
    }
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley.clone(),
        p.text,
    );
    x += galley.size().x + 4.0;
    let mut close = false;
    if let Some(button) = button {
        let cr = Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0));
        let cresp = ui.interact(cr, resp.id.with("close"), Sense::click());
        if cresp.hovered() {
            ui.painter().rect_filled(cr.expand(1.0), 4.0, p.hover);
        }
        if button == TabButton::Unpin {
            icons::paint(ui.painter(), cr, Ico::Pin, p.muted, &p, true);
            cresp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Unpin tab"))
            });
        } else if selected || resp.hovered() || cresp.hovered() {
            icons::paint(ui.painter(), cr.shrink(2.0), Ico::Close, p.muted, &p, true);
        }
        close = cresp.clicked();
        if button == TabButton::Unpin {
            cresp.on_hover_text(tr("Unpin tab"));
        }
    }
    (resp, close)
}

/// Roomier menus than egui's `menu_style` (#84): items get side padding and a little more
/// height. egui applies its style to every menu and submenu it opens, so each one calls this
/// first.
pub fn menu(ui: &mut egui::Ui) {
    let spacing = ui.spacing_mut();
    spacing.button_padding = vec2(10.0, 4.0);
    spacing.interact_size.y = 26.0;
    spacing.item_spacing.y = 2.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_characters_take_whole_pixels() {
        for size in [11.0, 12.5, 13.0, 14.0, 17.0] {
            let mut h = egui_kittest::Harness::new_ui(move |ui| {
                let cell = |ui: &Ui, font: &FontId| ui.fonts_mut(|f| f.glyph_width(font, '0'));
                let width = cell(ui, &mono(ui, size));
                assert!((width - width.round()).abs() < 0.01, "{size}: {width}");
            });
            h.run_steps(2);
        }
    }

    #[test]
    fn secondary_text_is_readable_in_both_themes() {
        for p in [LIGHT, DARK] {
            for bg in [p.island_bg, p.main_bg, p.header_bg, p.popup_bg] {
                assert!(contrast(p.muted, bg) >= 4.5, "dark: {}", p.dark);
            }
            for bg in [p.island_bg, p.editor_bg] {
                assert!(contrast(p.gutter_fg, bg) >= 3.0, "dark: {}", p.dark);
            }
        }
    }

    /// A picked font that isn't installed falls back to the bundled ones; an installed one
    /// replaces them, bold and italic included.
    #[test]
    fn picked_fonts_load_or_fall_back() {
        let missing = FontChoice {
            ui: Some("No Such Font 123".into()),
            editor: Some("No Such Mono 123".into()),
        };
        let ctx = egui::Context::default();
        install_fonts_with(&ctx, &missing);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.label("Fallback");
        });
        out.textures_delta.clear();
        assert!(crate::ui::fonts::load("No Such Font 123", fontdb::Weight::BOLD).is_none());
        #[cfg(target_os = "macos")]
        {
            let menlo = crate::ui::fonts::load("Menlo", fontdb::Weight::BOLD).expect("Menlo");
            assert_ne!(
                menlo.regular.index, menlo.bold.index,
                "Menlo has a bold face"
            );
            install_fonts_with(
                &ctx,
                &FontChoice {
                    ui: Some("Helvetica".into()),
                    editor: Some("Menlo".into()),
                },
            );
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.label(egui::RichText::new("Menlo").monospace());
            });
            out.textures_delta.clear();
        }
    }

    /// Issue #4: CJK, Hangul and Thai in the grid and the UI used to show as boxes.
    #[test]
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn system_fonts_cover_cjk_hangul_and_thai() {
        assert!(!system_fonts().is_empty(), "no system fallback font found");
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        for family in [
            FontFamily::Proportional,
            FontFamily::Monospace,
            FontFamily::Name(FONT_BOLD.into()),
        ] {
            let font = FontId::new(13.0, family);
            for text in ["中文汉字", "日本語のテキスト", "한국어", "ภาษาไทย"]
            {
                assert!(
                    ctx.fonts_mut(|f| f.has_glyphs(&font, text)),
                    "{text} missing in {font:?}"
                );
            }
        }
    }
}
