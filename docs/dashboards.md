# Dashboards

A dashboard is a tab of widgets fed by queries: charts, key figures, tables and text notes,
laid out on a grid. Create one from the **File** menu (**New Dashboard…**), from the tab
bar's **⋮** menu, or by right-clicking **Dashboards** at the bottom of the Database Explorer.
Dashboards are listed there; double-click one to open it in its tab. Open dashboard tabs are
restored at the next launch.

Dashboards are saved in `dashboards.json`, next to `connections.json` in DataCraft's data
folder. They hold no passwords: each widget refers to a saved connection.

## Widgets

**Add Widget** opens the widget editor:

| Type | Shows |
| --- | --- |
| Chart | Bars, lines, area or pie, from the rows of the result |
| Key figure | One value from the first row, with optional text before and after it |
| Table | The result as a grid |
| Text | A note typed in the editor (no query) |

Each widget has its own connection and database, so one dashboard can mix data sources. The
query is typed in the editor or taken from a **saved console** of that connection; a saved
console is read again on every refresh, so editing the console updates the widget.

**Run Query** runs it in the editor and shows a preview. Charts then offer their columns:
**Labels** is the column of the categories (the first one when left on *Automatic*) and
**Values** are the columns drawn, one series each. With no value checked, every numeric
column is drawn. A chart draws up to eight series in fixed colors; a pie draws the first
value column, with its seven largest slices and the rest summed into *Other*.

Hover a chart to read its values. The widget's **⋮** menu has **Edit Widget…**,
**Refresh**, **Duplicate**, **Export CSV…**, **Export PNG…** and **Remove Widget…**.

## Read-only queries

Widgets run only statements that read data, checked the same way as on a read-only
connection: a query that writes (`INSERT`, `UPDATE`, `DELETE`, DDL, `CALL`…) is refused
and the widget shows why. The check reads the statement's first keywords, so it can't see
what a function called by a `SELECT` does: point dashboards at a user that may only read when
that matters. Rows are limited by the **max rows** setting of the status bar; a table says when its result was cut.

## Layout

Drag a widget by its title bar to move it, and by its bottom-right corner to resize it. The
grid has twelve columns; other widgets move out of the way and everything rises to fill the
gaps. While dragging, a highlighted outline shows where the widget will land.

## Variables

**Variable** adds a named value shown at the top of the dashboard. Write `{{name}}` in a
widget query to use it:

```sql
select status, count(*) as orders
from orders
where region = '{{region}}'
group by status
```

The value is inserted as typed, so quotes belong in the query. Changing a value refreshes the
widgets when you press Enter or leave the field. A name is letters, digits and `_`, and does
not start with a digit. Right-click a variable to remove it.

## Refresh

Widgets run when the dashboard opens. **Refresh** (the toolbar's circular arrow) runs them
all again, and each widget has its own. **Auto-refresh** repeats every 30 seconds to one hour.
A widget never runs twice at once. While DataCraft is in the background auto-refresh waits
at least a minute, and while the window is minimized or covered it pauses.

A widget whose connection is closed opens it first. Widget queries use the connection's
shared session, like consoles in Auto mode.

## Export and import

- **Export CSV…** saves the widget's last result.
- **Export PNG…** saves an image of the part of the widget shown on screen.
- The dashboard's **⋮** menu has **Export…** and **Import…**. The exported JSON file holds the
  layout, the queries (a saved console's text is copied in) and the names of the connections
  used. On import, each widget uses the local connection with the same name; widgets without
  a match ask for one when edited. An imported dashboard doesn't run anything until you check
  its queries and press **Run Queries**.
