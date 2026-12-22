# Themes

DataCraft comes with **Islands Light** and **Islands Dark**, and can use themes made for
JetBrains IDEs. Open **Settings** (the gear) and choose
**Theme → Import JetBrains theme…**.

| File | What it changes |
|---|---|
| Theme plugin, `.jar` or `.zip` | The whole window. Every theme in the plugin is added to the list |
| `.theme.json` | The interface. The editor scheme it names is used too when it is found next to the theme |
| `.icls`, or a scheme's `.xml` | Only the SQL editor's colors; the interface stays Islands |

To bring over the editor colors of a JetBrains IDE, open **Settings → Editor → Color Scheme**
there, choose **Export** from the scheme's menu, and import the `.icls` file here.

Imported themes are listed in the same menu and are kept in the `themes` folder of DataCraft's
data folder. Importing a theme with the same name replaces it. **Remove** deletes the one in use.

## What is used

- Interface: backgrounds, text, selection, tabs, borders, tables, fields, popups and the
  main button.
- Editor: background, caret row, line numbers, indent guides, selection, and the colors of
  keywords, strings, numbers, comments, columns and functions. SQL's own colors win over the
  language defaults.

A color the theme does not set is derived from its background and text. Text that would be hard
to read, such as dark text on a strong selection, has its background softened. DataCraft keeps
its own icons, drawn in the color the theme gives to actions. Fonts, sizes, background images and
the colors of states (errors, new or deleted rows) are not taken from the theme. JetBrains Fleet
themes use another format and are not supported.
