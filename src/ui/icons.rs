//! The app's icons: the SVGs of `assets/icons`, all on the same 16x16 grid with one-pixel lines.
//! Each action or object has its own, so an icon never stands for two different things.

use crate::db::Driver;
use crate::ui::theme::Palette;
use egui::emath::GuiRounding as _;
use egui::{Color32, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ico {
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    /// First and last page.
    First,
    Last,
    Database,
    Driver(Driver),
    Schema,
    Folder,
    /// A file that is not SQL.
    Document,
    Table,
    View,
    Column,
    /// A row of a table.
    Record,
    Index,
    Key,
    ForeignKey,
    /// Arrow out of a foreign-key value (follow it to the referenced row).
    FollowKey,
    /// A stored procedure (Database Explorer).
    Procedure,
    /// A stored function.
    Function,
    /// A user or role (Database Explorer "Users" / "Roles").
    User,
    Dashboard,
    Backup,
    Play,
    PlayAll,
    /// Cancels what is running.
    Stop,
    Disconnect,
    /// A statement's explain plan.
    Plan,
    History,
    Console,
    NewConsole,
    JumpToConsole,
    Output,
    Snippets,
    Parameters,
    WordWrap,
    Search,
    Save,
    Plus,
    Minus,
    /// A group of conditions.
    Group,
    Edit,
    EditCell,
    EditData,
    Undo,
    /// Discards every change, or rolls back.
    Revert,
    /// Writes the pending changes to the database.
    Submit,
    /// Accepts: commits, or applies a filter.
    Apply,
    Filter,
    ClearFilter,
    /// Previews.
    Eye,
    Sort,
    SortAsc,
    SortDesc,
    MoveUp,
    MoveDown,
    /// An object's definition.
    Ddl,
    Export,
    Copy,
    Comment,
    Refresh,
    Gear,
    PageSize,
    /// Data source properties.
    Properties,
    Info,
    Problems,
    Bell,
    Lock,
    /// The results panel, at the bottom.
    Services,
    Structure,
    List,
    Grid,
    More,
    MoreVert,
    Pin,
    Close,
    /// Files on the disk, by what is in them.
    TableFile,
    TextFile,
    SettingsFile,
    DataFile,
    CodeFile,
    ImageFile,
    ArchiveFile,
    /// A Git branch.
    Branch,
    Commit,
    /// The main menu.
    Menu,
    /// To a window of its own.
    NewWindow,
}

macro_rules! svg {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../assets/icons/", $name, ".svg")).as_slice(),
        )
    };
}

/// The name and SVG of an icon. Arrows and the cross have their own drawing for small sizes.
fn source(ico: Ico, small: bool) -> (&'static str, &'static [u8]) {
    match ico {
        Ico::ChevronLeft if small => svg!("chevron_left_12_regular"),
        Ico::ChevronLeft => svg!("chevron_left_16_regular"),
        Ico::ChevronRight if small => svg!("chevron_right_12_regular"),
        Ico::ChevronRight => svg!("chevron_right_16_regular"),
        Ico::ChevronDown if small => svg!("chevron_down_12_regular"),
        Ico::ChevronDown => svg!("chevron_down_16_regular"),
        Ico::First => svg!("arrow_previous_16_regular"),
        Ico::Last => svg!("arrow_next_16_regular"),
        Ico::Database | Ico::Driver(_) => svg!("database_stack_16_regular"),
        Ico::Schema => svg!("schema"),
        Ico::Folder => svg!("folder_16_regular"),
        Ico::Document => svg!("document_16_regular"),
        Ico::Table => svg!("table_16_regular"),
        Ico::View => svg!("view"),
        Ico::Column => svg!("column"),
        Ico::Record => svg!("record"),
        Ico::Index => svg!("index"),
        Ico::Key => svg!("key_16_regular"),
        Ico::ForeignKey => svg!("link_16_regular"),
        Ico::FollowKey => svg!("arrow_up_right_16_regular"),
        Ico::Procedure => svg!("script_16_regular"),
        Ico::Function => svg!("math_formula_16_regular"),
        Ico::User => svg!("person_16_regular"),
        Ico::Dashboard => svg!("data_histogram_16_regular"),
        Ico::Backup => svg!("archive_16_regular"),
        Ico::Play => svg!("play_16_filled"),
        Ico::PlayAll => svg!("fast_forward_16_filled"),
        Ico::Stop => svg!("stop"),
        Ico::Disconnect => svg!("plug_disconnected_16_regular"),
        Ico::Plan => svg!("flowchart_16_regular"),
        Ico::History => svg!("history_16_regular"),
        Ico::Console => svg!("console"),
        Ico::NewConsole => svg!("new-console"),
        Ico::JumpToConsole => svg!("jump-to-console"),
        Ico::Output => svg!("text_description_16_regular"),
        Ico::Snippets => svg!("clipboard_code_16_regular"),
        Ico::Parameters => svg!("options_16_regular"),
        Ico::WordWrap => svg!("text_wrap_16_regular"),
        Ico::Search => svg!("search_16_regular"),
        Ico::Save => svg!("save_16_regular"),
        Ico::Plus => svg!("plus"),
        Ico::Minus => svg!("minus"),
        Ico::Group => svg!("braces_16_regular"),
        Ico::Edit => svg!("edit_16_regular"),
        Ico::EditCell => svg!("table_cell_edit_16_regular"),
        Ico::EditData => svg!("table_edit_16_regular"),
        Ico::Undo => svg!("arrow_undo_16_regular"),
        Ico::Revert => svg!("arrow_counterclockwise_16_regular"),
        Ico::Submit => svg!("database_arrow_up_16_regular"),
        Ico::Apply => svg!("checkmark_16_regular"),
        Ico::Filter => svg!("filter"),
        Ico::ClearFilter => svg!("clear-filter"),
        Ico::Eye => svg!("eye"),
        Ico::Sort => svg!("arrow_sort_16_regular"),
        Ico::SortAsc => svg!("arrow_sort_up_lines_16_regular"),
        Ico::SortDesc => svg!("arrow_sort_down_lines_16_regular"),
        Ico::MoveUp => svg!("move-up"),
        Ico::MoveDown => svg!("move-down"),
        Ico::Ddl => svg!("document_code_16_regular"),
        Ico::Export => svg!("document_arrow_down_16_regular"),
        Ico::Copy => svg!("copy_16_regular"),
        Ico::Comment => svg!("comment_16_regular"),
        Ico::Refresh => svg!("arrow_clockwise_16_regular"),
        Ico::Gear => svg!("settings_16_regular"),
        Ico::PageSize => svg!("page-size"),
        Ico::Properties => svg!("database_settings_16_regular"),
        Ico::Info => svg!("info"),
        Ico::Problems => svg!("warning"),
        Ico::Bell => svg!("alert_16_regular"),
        Ico::Lock => svg!("lock_closed_16_regular"),
        Ico::Services => svg!("table_bottom_row_16_regular"),
        Ico::Structure => svg!("list_bar_tree_16_regular"),
        Ico::List => svg!("list"),
        Ico::Grid => svg!("grid_16_regular"),
        Ico::More => svg!("more_horizontal_16_regular"),
        Ico::MoreVert => svg!("more_vertical_16_regular"),
        Ico::Pin => svg!("pin_16_regular"),
        Ico::Close if small => svg!("dismiss_12_regular"),
        Ico::Close => svg!("dismiss_16_regular"),
        Ico::TableFile => svg!("document_table_16_regular"),
        Ico::TextFile => svg!("document_text_16_regular"),
        Ico::SettingsFile => svg!("document_settings_16_regular"),
        Ico::DataFile => svg!("data-file"),
        Ico::CodeFile => svg!("code_16_regular"),
        Ico::ImageFile => svg!("image_16_regular"),
        Ico::ArchiveFile => svg!("folder_zip_16_regular"),
        Ico::Branch => svg!("branch_16_regular"),
        Ico::Commit => svg!("commit"),
        Ico::Menu => svg!("navigation_16_regular"),
        Ico::NewWindow => svg!("open_16_regular"),
    }
}

/// Objects have a color of their own; actions take the one of their button.
pub fn own_color(ico: Ico, p: &Palette) -> Option<Color32> {
    Some(match ico {
        Ico::Driver(driver) => driver_color(driver, p),
        Ico::Database => p.db_icon,
        Ico::Schema => p.schema_icon,
        Ico::Folder => p.folder_icon,
        Ico::Table => p.table_icon,
        Ico::View => p.view_icon,
        Ico::Column => p.column_icon,
        Ico::Key => p.key_icon,
        Ico::Procedure | Ico::Function => p.routine_icon,
        Ico::Play | Ico::PlayAll => p.run,
        Ico::Stop => p.stop,
        _ => return None,
    })
}

/// The side to draw an icon at: whole sizes the drawings are made for, whatever room is left
/// for it, so lines stay on the pixel grid at 100 % scale.
fn side(room: f32, ico: Ico) -> f32 {
    let small = matches!(
        ico,
        Ico::ChevronLeft | Ico::ChevronRight | Ico::ChevronDown | Ico::Close
    );
    match room {
        r if r < 12.5 => 12.0,
        r if r < 15.5 && small => 12.0,
        r if r < 20.0 => 16.0,
        r => r,
    }
}

/// Paints `ico` centered in `rect`. `color` is for actions, and for anything disabled.
pub fn paint(painter: &Painter, rect: Rect, ico: Ico, color: Color32, p: &Palette, enabled: bool) {
    let side = side(rect.width(), ico);
    let ppp = painter.pixels_per_point();
    let pixels = (side * ppp).round().max(1.0) as u32;
    let (name, svg) = source(ico, side <= 12.0);
    let Some(texture) = texture(painter.ctx(), name, svg, pixels) else {
        return;
    };
    let size = Vec2::splat(pixels as f32 / ppp);
    let min = (rect.center() - size / 2.0).round_to_pixels(ppp);
    let color = own_color(ico, p).filter(|_| enabled).unwrap_or(color);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(texture.id(), Rect::from_min_size(min, size), uv, color);
}

/// The icon in white at an exact size in pixels, kept for as long as the window lives.
fn texture(
    ctx: &egui::Context,
    name: &'static str,
    svg: &[u8],
    pixels: u32,
) -> Option<TextureHandle> {
    type Cache = HashMap<(&'static str, u32), TextureHandle>;
    let id = egui::Id::new("icon-textures");
    let key = (name, pixels);
    let cached = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).get(&key).cloned());
    if cached.is_some() {
        return cached;
    }
    let image = render(svg, pixels)?;
    let texture = ctx.load_texture(name, image, TextureOptions::LINEAR);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Cache>(id)
            .insert(key, texture.clone())
    });
    Some(texture)
}

/// Only the coverage is used: the color comes when it is painted.
fn render(svg: &[u8], pixels: u32) -> Option<egui::ColorImage> {
    let tree = resvg::usvg::Tree::from_data(svg, &Default::default(), &Default::default()).ok()?;
    let mut map = resvg::tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / tree.size().width();
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut map.as_mut());
    let white = map
        .pixels()
        .iter()
        .map(|c| Color32::from_white_alpha(c.alpha()))
        .collect();
    Some(egui::ColorImage::new([pixels as usize; 2], white))
}

pub fn driver_color(driver: Driver, p: &Palette) -> Color32 {
    match driver {
        Driver::Postgres => p.db_icon,
        Driver::MsSql => Color32::from_rgb(0xC9, 0x46, 0x46),
        Driver::Sqlite => Color32::from_rgb(0x3F, 0x9B, 0xD8),
        Driver::MySql => Color32::from_rgb(0x00, 0x75, 0x8F),
        Driver::MariaDb => Color32::from_rgb(0xC0, 0x76, 0x5A),
        Driver::Oracle => Color32::from_rgb(0xC7, 0x46, 0x34),
        Driver::Snowflake => Color32::from_rgb(0x29, 0xB5, 0xE8),
        // ClickHouse yellow.
        Driver::ClickHouse => Color32::from_rgb(0xFC, 0xCC, 0x01),
        Driver::Redis => Color32::from_rgb(0xD8, 0x2C, 0x20),
        Driver::MongoDb => Color32::from_rgb(0x13, 0xAA, 0x52),
        Driver::InfluxDb => Color32::from_rgb(0x9B, 0x2A, 0xFF),
        Driver::Kusto => Color32::from_rgb(0x00, 0x78, 0xD4),
        // DuckDB yellow, a shade warmer than ClickHouse's.
        Driver::DuckDb => Color32::from_rgb(0xFF, 0xC1, 0x07),
        // Prometheus' orange.
        Driver::Prometheus => Color32::from_rgb(0xE6, 0x52, 0x2C),
        // Firebird's flame red.
        Driver::Firebird => Color32::from_rgb(0xE0, 0x3C, 0x1F),
        // SAP blue.
        Driver::Hana => Color32::from_rgb(0x00, 0x8F, 0xD3),
        Driver::Odbc => Color32::from_rgb(0x7A, 0x86, 0x99),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[Ico] = &[
        Ico::ChevronLeft,
        Ico::ChevronRight,
        Ico::ChevronDown,
        Ico::First,
        Ico::Last,
        Ico::Database,
        Ico::Schema,
        Ico::Folder,
        Ico::Document,
        Ico::Table,
        Ico::View,
        Ico::Column,
        Ico::Record,
        Ico::Index,
        Ico::Key,
        Ico::ForeignKey,
        Ico::FollowKey,
        Ico::Procedure,
        Ico::Function,
        Ico::User,
        Ico::Dashboard,
        Ico::Backup,
        Ico::Play,
        Ico::PlayAll,
        Ico::Stop,
        Ico::Disconnect,
        Ico::Plan,
        Ico::History,
        Ico::Console,
        Ico::NewConsole,
        Ico::JumpToConsole,
        Ico::Output,
        Ico::Snippets,
        Ico::Parameters,
        Ico::WordWrap,
        Ico::Search,
        Ico::Save,
        Ico::Plus,
        Ico::Minus,
        Ico::Group,
        Ico::Edit,
        Ico::EditCell,
        Ico::EditData,
        Ico::Undo,
        Ico::Revert,
        Ico::Submit,
        Ico::Apply,
        Ico::Filter,
        Ico::ClearFilter,
        Ico::Eye,
        Ico::Sort,
        Ico::SortAsc,
        Ico::SortDesc,
        Ico::MoveUp,
        Ico::MoveDown,
        Ico::Ddl,
        Ico::Export,
        Ico::Copy,
        Ico::Comment,
        Ico::Refresh,
        Ico::Gear,
        Ico::PageSize,
        Ico::Properties,
        Ico::Info,
        Ico::Problems,
        Ico::Bell,
        Ico::Lock,
        Ico::Services,
        Ico::Structure,
        Ico::List,
        Ico::Grid,
        Ico::More,
        Ico::MoreVert,
        Ico::Pin,
        Ico::Close,
        Ico::TableFile,
        Ico::TextFile,
        Ico::SettingsFile,
        Ico::DataFile,
        Ico::CodeFile,
        Ico::ImageFile,
        Ico::ArchiveFile,
        Ico::Branch,
        Ico::Commit,
        Ico::Menu,
        Ico::NewWindow,
    ];

    #[test]
    fn every_icon_draws_on_the_same_grid() {
        for &ico in ALL {
            for (small, grid) in [(false, 16), (true, 16), (true, 12)] {
                let (name, svg) = source(ico, small);
                if name.contains("_12_") != (grid == 12) {
                    continue;
                }
                let size =
                    resvg::usvg::Tree::from_data(svg, &Default::default(), &Default::default())
                        .unwrap()
                        .size();
                assert_eq!((size.width(), size.height()), (grid as f32, grid as f32));
                let image = render(svg, grid).unwrap();
                let inked = image.pixels.iter().filter(|c| c.a() > 100).count();
                assert!(inked >= 3, "{name} is empty");
                let solid = image.pixels.iter().all(|c| c.a() > 0);
                assert!(!solid, "{name} fills its square");
            }
        }
    }

    #[test]
    fn no_two_icons_look_the_same() {
        let mut seen: HashMap<Vec<u8>, Ico> = HashMap::new();
        for &ico in ALL {
            let image = render(source(ico, false).1, 16).unwrap();
            let shape = image.pixels.iter().map(|c| c.a()).collect();
            if let Some(other) = seen.insert(shape, ico) {
                panic!("{ico:?} and {other:?} share a drawing");
            }
        }
    }

    #[test]
    fn icons_keep_whole_sizes() {
        assert_eq!(side(10.0, Ico::Table), 12.0);
        assert_eq!(side(14.0, Ico::Table), 16.0);
        assert_eq!(side(14.0, Ico::ChevronDown), 12.0);
        assert_eq!(side(16.0, Ico::ChevronLeft), 16.0);
        assert_eq!(side(32.0, Ico::Table), 32.0);
    }
}
