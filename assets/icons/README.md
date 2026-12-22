# Icons

One set for the whole app: a 16x16 grid, one-pixel outlines, a single color given by the theme.

- `*_16_regular.svg`, `*_16_filled.svg` and `*_12_regular.svg` are unmodified files of
  [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons) 1.1.348,
  © Microsoft Corporation, under the MIT license in [LICENSE](LICENSE).
- The others were drawn for DataCraft on the same rules, where the set had no icon with the right
  meaning or its lines fell between two pixels. `plus.svg` and `minus.svg` are Fluent
  drawings moved half a pixel.

`src/ui/icons.rs` maps each action and object to its file. Rules for a new icon:

- Lines are 1 px wide and centered on half pixels (`2.5`, not `2` or `3`), so they are sharp at 100 %.
- Outline only. Solid shapes are for running and stopping, and for the part of an object that
  the icon is about.
- An icon has a single meaning, and it holds no text.
