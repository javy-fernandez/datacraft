# egui-wgpu 0.36.2, patched

The published crate (MIT OR Apache-2.0, © Emil Ernerfeldt and the egui contributors) with one
change: the font atlas is blended per channel where the device supports dual-source blending (`src/renderer.rs`, `src/text.wgsl`, `src/setup.rs`). Together, `patches/epaint` and `patches/egui-wgpu` give text like ClearType's, which
egui does not have. The changed places are marked `DataCraft:`.

When egui is updated, copy the new version here and apply those places again, or drop both
patches if egui gains the feature.
