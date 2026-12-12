# verbatim-window-classes

NVDA's rules over window class names that both Core and the readers
apply, each written once so that the two cannot judge one window two ways.
A logic-tier crate of strings and pure functions over
[verbatim-model](verbatim-model.md)'s `Class`, with no Windows bindings, so
the replay runs it as it runs live. Its API is in its rustdoc (`cargo doc
-p verbatim-window-classes --no-deps --open`).

## What it holds

- `normalize(class)`: a class name as NVDA normalizes it
  (`NVDAObjects/window/__init__.py` 338 to 360). A name in the class map
  (`CLASS_MAP`, NVDA's `windowClassMap`, 444 to 490) becomes its target;
  otherwise a Windows Forms name (`WindowsForms`, any digits, a dot, the
  inner name up to the last `.app.`) or an `ATL:` name is reduced to its
  inner name and looked up in the map; otherwise it is kept. Core's
  overlay choice, the readers' value and role reads, and the old-path
  MSAA reads all compare normalized names.
- `is_tree_view(class)`: whether the normalized class is `SysTreeView32`,
  which Core's choice of an item's behaviours and the reader's reads of
  the item both judge by.
- `by_classes(class, root_class, lists)`: whether a window is read through
  UI Automation or MSAA before any probe, in NVDA's order
  (`UIAHandler/__init__.py` 1206 to 1241): a normalized class on the good
  list is UI Automation; then a window whose root's class is a shell root,
  other than the Start button, is UI Automation; then a normalized class
  on the bad list is MSAA; otherwise none, and the window is probed. An
  unnamed class is on no list. `by_class` takes the names as strings.
  Core's focus job judges a UI Automation focus's window by it, and the
  readers' node and event code judge the windows they read.
- `UiaLists`, the lists that verdict takes, and `UiaLists::DEFAULT`:
  NVDA's good and bad lists (`GOOD`, `BAD`, `UIAHandler/__init__.py` 96
  to 125) and the Windows 11 shell roots (`SHELL_ROOTS`). The shell roots
  are NVDA's File Explorer module's rule (`appModules/explorer.py` 453 to
  480), which belongs to the built-in Explorer extension; until it exists
  they are applied in every process.
- `SHOW_CLASSES`, with `TOOLTIP_CLASS` among them: the classes whose
  shows NVDA accepts (`eventHandler.py` 506 to 515). Core's acceptance
  judges a show by them, and the `WinEvent` filter of
  `verbatim-reader-rules-rewrite`'s `win_event` keeps the shows of these
  classes alone, the tooltip's as its own kind.

## Limits

An application module in NVDA can change the good and bad lists
(`isGoodUIAWindow`, `isBadUIAWindow`) and the events it accepts
(`requestEvents`). Here the lists are NVDA's defaults, passed as an
argument so that the verdict stays when Core owns the lists and sends them
to the readers, which is built once extensions are designed.
