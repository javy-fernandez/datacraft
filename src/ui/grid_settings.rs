//! How data grids look: Settings → Data grid. Kept in the egui context, like the style, since
//! every grid of the window shares it.

use egui::{Context, FontId, Id};
use serde::{Deserialize, Serialize};

pub const FONT_MIN: f32 = 9.0;
pub const FONT_MAX: f32 = 20.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowHeight {
    Compact,
    #[default]
    Normal,
    Comfortable,
}

impl RowHeight {
    /// In points; more when text of size `font` needs it.
    pub fn points(self, font: f32) -> f32 {
        let picked: f32 = match self {
            Self::Compact => 22.0,
            Self::Normal => 24.0,
            Self::Comfortable => 27.0,
        };
        picked.max((font * 1.32 + 4.0).ceil())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridSettings {
    pub font_size: f32,
    pub row_height: RowHeight,
    /// Every other row on a slightly different background.
    pub striped: bool,
    /// What a cell without a value shows.
    pub null_text: String,
    /// Tables open with their Information panel.
    pub information: bool,
}

impl Default for GridSettings {
    fn default() -> Self {
        Self {
            font_size: 12.5,
            row_height: RowHeight::Normal,
            striped: false,
            null_text: "<null>".into(),
            information: true,
        }
    }
}

impl GridSettings {
    /// The settings with a font size in range, in steps of half a point.
    pub fn valid(mut self) -> Self {
        if !self.font_size.is_finite() {
            self.font_size = Self::default().font_size;
        }
        self.font_size = ((self.font_size * 2.0).round() / 2.0).clamp(FONT_MIN, FONT_MAX);
        self
    }

    pub fn load(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp(Id::NULL)).unwrap_or_default()
    }

    pub fn store(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(Id::NULL, self));
    }

    pub fn font(&self) -> FontId {
        FontId::monospace(self.font_size)
    }

    /// Height of a row: the one picked, or more when the text needs it.
    pub fn row_height(&self) -> f32 {
        self.row_height.points(self.font_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_grow_with_large_text_and_sizes_stay_in_range() {
        let grid = |font_size, row_height| GridSettings {
            font_size,
            row_height,
            ..Default::default()
        };
        assert_eq!(grid(12.5, RowHeight::Compact).row_height(), 22.0);
        assert_eq!(grid(12.5, RowHeight::Comfortable).row_height(), 27.0);
        assert_eq!(grid(20.0, RowHeight::Compact).row_height(), 31.0);
        assert_eq!(grid(f32::NAN, RowHeight::Normal).valid().font_size, 12.5);
        assert_eq!(grid(100.0, RowHeight::Normal).valid().font_size, FONT_MAX);
        assert_eq!(grid(11.7, RowHeight::Normal).valid().font_size, 11.5);
        // Settings saved by other versions.
        let old: GridSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(old, GridSettings::default());
    }
}
