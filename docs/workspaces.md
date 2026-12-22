# Workspaces

A workspace is a separate place for a project: it shows only the connections chosen for it, and
has its own tabs and dashboards. Everything there was before workspaces existed is in the first
one, **Default**, and with only that one DataCraft works as it did.

The current workspace is in the title bar, with its initials on a color of its own. Its menu
changes to another workspace, creates one (**New Workspace…**) and manages them (**Manage Workspaces…**).
Both commands are also in the search (Shift twice).

## What each one has

| In each workspace | Shared by all |
| --- | --- |
| Which connections it shows, and their groups in the Database Explorer | The connections themselves: address, password, options |
| Open tabs, and which one is shown | Saved consoles (`.sql` files), listed under their connection |
| Dashboards | Settings, theme and fonts |
| The filters used on each table, object groups, the lists of backups and restores | Scheduled tasks |

The query history shows the statements of the workspace's connections. A connection that is in
two workspaces has the same history in both.

## Connections

A connection can be in several workspaces. Changing it in one changes it in all.

- A new connection goes to the current workspace.
- **Manage Workspaces…** has every connection with a check box, including those that are in no
  workspace.
- **Remove from workspace**, in the connection's menu, closes its tabs here and leaves it in the
  others. Its consoles stay in their files.
- **Delete…** deletes it everywhere, and says from which other workspaces.

## Changing and deleting

Changing to another workspace saves the tabs of the current one and closes its connections. It
asks first about grid changes not sent to the server and about open transactions, and waits for
statements that are still running.

Deleting a workspace deletes its tabs and dashboards. Its connections, passwords and `.sql` files
are kept, and the text of a tab that was in no file is written to one first.

## Files

In DataCraft's data folder:

| File | Has |
| --- | --- |
| `workspaces.json` | The workspaces: name and connections of each |
| `workspaces/<id>/state.json` | Its tabs, connection groups and filters |
| `workspaces/<id>/dashboards.json` | Its dashboards |
| `settings.json` | The shared settings |
| `connections.json` | Every connection, without passwords (those are in the system's keychain) |

What earlier versions saved is copied, not moved, so an older DataCraft still opens with the tabs
and dashboards it had. One of these files that cannot be read is kept as `.json.bak`.
