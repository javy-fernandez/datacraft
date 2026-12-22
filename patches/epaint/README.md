# epaint 0.36.2, patched

The published crate (MIT OR Apache-2.0, © Emil Ernerfeldt and the egui contributors) with one
change: glyphs can be rasterized with a coverage for each of red, green and blue (`src/text/font.rs`, `src/text/mod.rs`). Together, `patches/epaint` and `patches/egui-wgpu` give text like ClearType's, which
egui does not have. The changed places are marked `DataCraft:`.

When egui is updated, copy the new version here and apply those places again, or drop both
patches if egui gains the feature.
