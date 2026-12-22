# Workspaces

A workspace is a separate place for a project: it shows only the connections chosen for it, and
has its own tabs and dashboards. Everything there was before workspaces existed is in the first
one, **Default**, and with only that one DataCraft works as it did.

The current workspace is in the title bar, with its initials on a color of its own. Its menu
changes to another workspace, creates one (**New Workspace…**) and manages them (**Manage Workspaces…**).
Both commands are also in the search (Shift twice).

A new workspace gets a folder with its name, for its files. It is made in `DataCraftProjects`, in
your home folder, or in the **Location** you choose, which is proposed again the next time. If the
folder is already there, it is used as it is. With the location empty, the workspace has no folder.
Deleting the workspace leaves the folder where it is.

## Files

The **Files** panel, on the right (the folder icon under the bell), shows folders of your disk
with their `.sql` files. **+** adds one to the workspace. Only its path is kept: the files stay
where they are, and the same folder can be in several workspaces.

- A double click opens a file in a tab, which saves straight to it. The first time it takes the
  connection of the tab in use; from then on it opens with the connection and database it had last.
- The menu of a file or folder creates, renames, copies the path, shows it in the system's file
  manager and deletes, to the system's trash.
- **⋮ → Show all files** also lists the others. A double click opens those with the program the
  system has for them. Hidden files are never listed.
- The search (Shift twice) finds the `.sql` files too, except those in `node_modules`, `vendor` and
  `target`.
- An open file that another program changes is loaded again. If it was changed in both places,
  DataCraft asks which one to keep and writes nothing until then.

### Git

When a folder of the workspace is in a Git repository, the title bar has its branch, with the
commits to push (↑) and to pull (↓), as of the last fetch. With several repositories, it is the one
of the file in the tab in use. Its menu has:

- the branches: the last ones used, those here and those of the servers, by folder. A click changes
  to one, and typing looks for it. The changes not committed come along; if Git cannot take them,
  it says so and the branch stays.
- **Update Project** brings what others pushed, if nothing was committed here meanwhile. When both
  sides have commits they have to be joined with another tool.
- **New Branch…** makes one from where you are and changes to it.
- the button next to the search only asks the servers for their branches (`git fetch`).

In **Files**, the names have the colors of JetBrains' IDEs: blue for modified, green for added,
orange for those not in Git, red for a merge conflict. A closed folder is blue if something in it
changed.

DataCraft asks the `git` installed on the computer, every few seconds while its window is in use.
Nothing is fetched unless you ask. Without `git`, none of this is shown.

### Commit

`Ctrl+K`, the button of the left bar, **Commit…** in the list of the branch or in the **File** menu
open the **Commit** panel, in the place of the explorer. It has the changed files and, apart, those
not in Git. A click on one shows its changes in a tab: what it was on the left and what it is now
on the right; the line ends are not compared. **Show changes…**, in the menu of a file in
**Files**, opens it at that file.

- Only the checked files are committed, whole and as they are on the disk, even if others are
  staged. None is checked at first.
- `Ctrl+Enter` in the message commits. The hooks, the signature and the name are those of your
  `git`, and if it refuses, its message is shown and nothing is committed.
- **Amend the last commit** puts the checked files in the last commit, in its place. With none
  checked it only changes the message.
- **Commit and Push** also sends the branch to its server, and links a new branch to one of the same
  name there. It never replaces what is on the server. **Push**, in the list of the branch, sends
  what is already committed.
- **Rollback…**, in the menu of a file or, for the checked ones, at the top of the panel, brings
  files back to the last commit. It asks first, because what changed in them is lost. Files that
  were only added stay on the disk, out of Git.
- Files with a merge conflict are left out; the conflict has to be solved elsewhere.

## Opening a folder

**Open Folder…**, in the workspace menu, or from the command line:

```
datacraft /projects/shop
```

This opens the workspace that has that folder or, the first time, makes one with its name. A
`.sql` file can be given instead: it opens in the workspace used last.

If DataCraft is already open, it comes to the front and opens what was asked there, after the
usual questions about unsaved changes. If the workspace is open in another window, that one comes.

### Launchers

`recent-projects.json`, in DataCraft's data folder, lists the workspaces that have a folder, the
last opened first. A workspace is known by its first folder; those without one are not listed.

```json
[{ "path": "/projects/shop", "openedAtMs": 1797944323917 }]
```

## What each one has

| In each workspace | Shared by all |
| --- | --- |
| Which connections it shows, and their groups in the Database Explorer | The connections themselves: address, password, options |
| Open tabs, and which one is shown | Saved consoles (`.sql` files), listed under their connection |
| Dashboards, and the folders of **Files** | Settings, theme and fonts |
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

## Several at a time

Opening another workspace asks where: in **This window**, instead of the current one, in a **New
tab** or in a **New window**. **Don't ask again** keeps the answer, which is also in **Settings →
General → Open a workspace in**. In the workspace menu, a middle click always opens a tab and
Shift+click a window.

### Tabs

With several open in a window, their tabs are under the title bar. The ones not shown go on: a long statement
finishes there, and its results wait. Their tab has a dot while something runs, orange for a
transaction still open.

Closing a tab, or quitting, goes first to the workspace that has something to ask about: grid
changes not sent, an open transaction or a statement still running. The tabs open again at the next
start, if **Reopen the last tabs at startup** is on.

The arrow on the right of a tab moves it to a new window. The workspace is closed and opened again
there, so the same questions come first, and its connections start anew.

### Windows

Each window is a separate process: one that stops answering leaves the others alone. A workspace
is open in one window only; opening it again shows that window. Settings, themes and connections
changed in one window reach the others in a second or two. Which panels are open is up to each
window. The next start opens what the window closed last had.

Quitting closes only that window. A workspace open in another window is deleted, or gets other
connections, only from there.

A connection in two open workspaces has a session on the server in each.

## Changing and deleting

Changing workspace in this window saves the tabs of the current one and closes its connections. It
asks first about grid changes not sent to the server and about open transactions, and waits for
statements that are still running.

A workspace is deleted once it is not open. Deleting it deletes its tabs and dashboards.
Its connections, passwords and `.sql` files are kept, and the text of a tab that was in no file is
written to one first.

## Where it is kept

In DataCraft's data folder:

| File | Has |
| --- | --- |
| `workspaces.json` | The workspaces: name, connections and folders of each |
| `recent-projects.json` | The folders that open a workspace, for launchers |
| `instance.lock`, `instance.json` | Which window answers when DataCraft is started again |
| `windows/<id>.lock`, `windows/<id>.json` | Which window has each workspace |
| Other `.lock` files | Keep two windows from writing the same file at once |
| `workspaces/<id>/state.json` | Its tabs, connection groups and filters |
| `workspaces/<id>/dashboards.json` | Its dashboards |
| `settings.json` | The shared settings |
| `connections.json` | Every connection, without passwords (those are in the system's keychain) |

What earlier versions saved is copied, not moved, so an older DataCraft still opens with the tabs
and dashboards it had. One of these files that cannot be read is kept as `.json.bak`.
