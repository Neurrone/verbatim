# NVDA's corrections: the forty worked cases

By Claude, corrected 2026-12-24 after the sweep. An appendix to `extension-proposal.md`. The cases are two samples: the twelve of `extension-fable.md` and the twenty-eight of `extension-review.md`. NVDA's paths are under `nvda/source/`; nothing here was run.

The sweep then tried every correction in NVDA. **Its files hold the rules now,** under `sweep/`, so a case that is a rule is one line here: the rule's name and its file. The file's comments give NVDA's lines and any difference left. `sweep/decisions.md` has the reason for each form added, refused or left for later. This file keeps only what no rule file has: the cases that need code, and those that wait.

## In short

- **Rules alone:** WPF rows, Items View, Zoom, snap results, Audacity, TeamTalk's meter, Delphi, Media Player Classic, WPF's text view, 1Password, Windows Forms' boxes and class names, looping selectors, the choices of interface, Task Manager with one difference, Teams' menu start, and the refused focuses, Acrobat's and Office's dialogs among them.
- **Rules and code:** Qt, MMC, Outlook's grid, the volume meters, Eclipse, Visual Studio's completions and Explorer.
- **Code alone:** Total Commander, Poedit but for its fields' labels, VIP Mud, the status bars, Control Panel's links.
- **Waiting:** see the last section.
- **Not matched, by decision:** Instantbird's dead contacts, Kindle 1.19, and the name of Word's old spelling field.

## Rules

- **WPF list rows:** `wpf-rows-move-by-cell`, `uia.rules.toml`.
- **Items View's repeated value:** `items-view-value-uia`, `uia.rules.toml`; `directui-item-repeats-its-name`, `msaa.rules.toml`.
- **WPF's text view:** `wpf-text-view-floods`, `uia.rules.toml`.
- **Windows Forms' combo boxes:** `windows-forms-combo-box`, `uia.rules.toml`.
- **Looping selectors, a time picker's wheels:** `looping-selector-value`, `uia.rules.toml`. No recording holds one, so its test is live.
- **Windows Forms' and ATL's class names:** `windows-forms-class` and `atl-class`, `shared.rules.toml`. The proof is in the proposal, "Wrapped class names".
- **Delphi's controls:** the rules whose names begin with `delphi-`, `msaa.rules.toml`.
- **Zoom's chat alerts:** `chat-alerts-are-spoken`, `apps-m-to-z.rules.toml`.
- **TeamTalk's level meter:** `level-meter-is-silent`, `apps-m-to-z.rules.toml`.
- **Media Player Classic's status bar:** `status-line-is-a-status-bar`, `apps-m-to-z.rules.toml`.
- **Explorer's snap results:** `snap-results-are-spoken`, `apps-a-to-l.rules.toml`.
- **Audacity's ampersands:** `button-names-without-ampersands`, `apps-a-to-l.rules.toml`.
- **1Password's floods:** `property-floods`, `apps-a-to-l.rules.toml`.
- **File Explorer's repeated list focus:** no rule. Core's repeat test covers it (ADR 0004).
- **Task Manager:** `list-views-through-msaa` and `row-contents-are-content`, `apps-m-to-z.rules.toml`.
- **The choices of interface:** `windows-read-by-uia`, `windows-read-by-msaa` and `list-views-by-msaa`, `handlers.rules.toml`, and one rule in each application's file that needs one. A choice by a user's setting is Core's.

### Focuses refused, trusted or replaced

- **uTorrent and Miranda:** `list-focus-every-second`, in `apps-m-to-z.rules.toml` and, for Miranda, `not-shipped.rules.toml`.
- **Office's SDM dialogs:** `sdm-focus-elsewhere`, `msaa.rules.toml`, and `office-dialog-field`, `handlers.rules.toml`. The second puts the real field in the item's place, with the item's name; the first refuses what does not say "focused". A refusal alone, as this file once had it, loses the field's name.
- **Outlook's grid:** `supergrid-focus-needs-the-keyboard` and `supergrid-focus-is-never-a-repeat`, `apps-m-to-z.rules.toml`. The refusal leaves out trees and lists.
- **Adobe Acrobat:** `acrobat-document-is-trusted` and `acrobat-document-before-its-field`, `msaa.rules.toml`. The trust covers whatever fills the window, not only documents.
- **Qt:** `qt-container-focus`, `qt-container-is-trusted` and `qt-application-focus-proves-nothing`, `msaa.rules.toml`. Qt 5 has fewer kinds of container than older Qt.
- **Start search:** `results-not-really-focused` and `results-really-focused`, `apps-m-to-z.rules.toml`.
- **iTunes:** `list-items-must-be-focused`, `apps-a-to-l.rules.toml`.
- **Eclipse's trees:** `old-tree-item-focus`; **ESET:** `focus-is-trusted`, both in `apps-a-to-l.rules.toml`. **The old calculator:** `display-focus-is-trusted`, `not-shipped.rules.toml`.
- **Kindle's table of contents and classic Teams' menu start:** both match on `attributes`: `page-turn-focus-is-bogus`, `apps-a-to-l.rules.toml`, and `menus-that-only-appear`, `not-shipped.rules.toml`.
- **Spotify's dying objects:** no rule. Core refuses any focus whose role and states could not be read.

## Needs code

### Total Commander

`totalcmd.py`. An `on-event` hook for the focus. It reads ancestors up to the window of class `TTOTAL_CMD`, then the controls before it, whose number says left or right, and keeps the last panel's control id in the module's memory. It says "selected" and the last part of the name, and answers `handled`.

*Cost:* 4.4 to 6.4 ms by estimate on a change of panel, within the budget of 10 ms, nearly all of it reading Total Commander itself.

### Poedit

`poedit.py`. In part, not whole:

- **Its commands:** `window` with a control id, then `message` or `browseable-message`.
- **An asterisk before an item with a warning:** `on-node`. It needs the description, and the place and state of up to three windows.
- **A tone by state:** `on-event` for the focus.
- **The labels of its edit fields: later.** NVDA takes the name of whatever is 10 pixels in from the field's corner and 10 above it (lines 240 to 251). No read finds a control by its place on the screen. Until then you hear the field with no label.

### Qt, what the rules leave

`IAccessible/qt.py`.

- **The container around a widget:** `on-event` reads its first two children and hands the focus on. It needs any-application code.
- **A table cell's Tab and arrow keys:** commands on one control, which are later.

### Outlook's rows

`outlook.py` 297 to 314. Reading the row itself through UI Automation is a hook that hands the focus on. It waits for a function by which a module asks Windows again for the focus.

### Eclipse

- **Its completions:** `on-event` for a selection, with `path`, since the controls that tell a completion are three to five steps away.
- **Tab that sends Enter:** sending keys, in Office's second set. The roadmap puts Eclipse before that set, so either the command waits or sending keys moves forward.
- **Its caret handler:** no hook, by design.

### Visual Studio's IntelliSense

`UIA/VisualStudio.py`. The names and the doubled live text are rules, `completion-names` and `live-text-repeats-the-selection`, `uia.rules.toml`. Code does the rest:

- **The selection:** `on-event`, which stops speech, moves the navigator object and announces the item. Setting the navigator object is a function that arrives with it.
- **Repeated tool tips:** a hook, for the time between them.

### MMC's tables

The cells and the move to the active cell are rules, `graphical-cells-are-list-items` and `graphical-table-to-its-selected-cell`, `apps-m-to-z.rules.toml`. The selection event, which moves the focus to a cell, is a hook that hands the focus on.

### The volume meters in Settings

`systemsettings.py` 17 to 32. The output meter is a rule, `output-volume-meter`, `apps-m-to-z.rules.toml`. The input meter is known by the previous control that is not layout, which no rule can say, so it needs `on-node`. Without it you would hear the input meter as a progress bar.

### The rest

- **A global command that reads the focus:** a command, and `cx.focus()`.
- **VIP Mud** (`vipmud.py`): `on-event` for `value-change`, which remembers how much text it has spoken, and nine commands.
- **Explorer's menu bar as a menu closes** (`explorer.py` 428 to 441): `on-event` for the focus, answering `handled` when another focus is waiting.
- **The status bar's text in Explorer and Visual Studio Code** (`explorer.py`, `code.py` 101): the `status-bar` hook, answering with text.
- **Control Panel's links** (`UIA/__init__.py` 2722 to 2731): `on-node`, which keeps the help text after its first line. Explorer's module does it for Control Panel itself; any other program waits for any-application code. Without it you hear one more line of description.

## Office's chart keys

Settled by the order of commands. The chart's keys are at step 5, the focused control's own commands; Report formatting, on the same key in NVDA (`globalCommands.py` 2825, `_msOfficeChart.py` 494), is at step 7. The chart's commands themselves need commands on one control, in Office's second set.

## Waits for a later piece

- **Winamp: Office's second set, and decision 12.** Shuffle and repeat are answers to window messages. If decision 12 keeps the playlist, an `on-node` hook gets the track's name through Core's one operation, and its keys need commands on one control. If not, the playlist does not speak track names.
- **`dllhost`'s read-only dates: reading text.** NVDA strips the direction marks from the field's text. Verbatim removes them from names, values and descriptions, not from text. NVDA says that `dllhost` shows this window only on older Windows 10. The same correction in Explorer's property windows (`ReadOnlyEditBox`) does matter, and waits for the same piece. Until then, whether you hear the marks depends on the voice.
- **TeamTalk's chat text: reading text,** since its encoding is not what the window says.
- **DevExpress's rich edit: reading text.** The match can be written now (`automation-id = "RichEditControl"`, `provider-description = { contains = "DevExpress.XtraRichEdit" }`). The action, `read-text-with`, comes with text. Until then its text may not be read.
- **Visual Studio Code's root document: browse mode.** It needs a control action that refuses browse mode for one document. Matching it is possible now, with `attributes`.
- **wxWidgets' web views: browse mode.** A Core behaviour that a built-in rule names; see the proposal, "wxWidgets' web views need an action".
- **The descriptions of Windows Forms' menu items: any-application code,** able to read the older interface's description. Their ticks are Core's, for every menu item.
- **HTML Help's keyword list: browse documents.** The move to the selected keyword is a rule, `help-keyword-list-focus`, `msaa.rules.toml`. Asking this list for a neighbour moves the focus, so Core must never ask; no hook can help, since the harm is in the asking. Until then, object navigation from the list would move the selected keyword.
- **MMC's nameless tool tips: the display model.** Their text exists only as drawn. NVDA also drops one that repeats the last, which needs a hook. Until then you hear a tool tip with no name.

## Add-ons, by kind

Not checked against any add-on's source.

- **Covered:** synthesizers, application modules to the extent above, dictionaries and braille tables if decision 11 is taken.
- **Later:** speech history, typed characters, timers, reading every application, changing speech text, braille display drivers.
- **No place:** anything on a timer while its application is not in front, such as an hourly chime.

**Reading the clipboard** is left out of the first version and placed with Office's second set. A search for `getClipData` found no use in NVDA's application modules.
