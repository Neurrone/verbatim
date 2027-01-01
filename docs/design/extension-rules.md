# The rules of extensions

Part of [the extension system](extensions.md), which defines its terms. A rule corrects what one program or UI framework reports wrongly. It is text in a module's `module.toml`, applied by Core and the readers with no extension code. The format is a public contract (Dickson, 2026-12-24); [the Extensions guide](../../books/extensions/src/reference/rules.md) explains it to authors, and this page has its full lists, its order of judging and its reasons. File names ending in `.py` are NVDA's, under `nvda/source/`.

One mistake refuses the whole file, by name, and an earlier version keeps running (Dickson, 2026-12-24).

The file is read as TOML 1.1 (Dickson, 2026-12-25). So an author may spread an inline table, `{ ... }`, over several lines, with comments in it and a comma after its last entry. An editor or tool that knows only TOML 1.0 reports such a file as an error, though Verbatim loads it.

## Three corrections

A button has no name. The two facts say which button, and that it has none; the action gives it one:

```toml
[[control-rules]]
id = "save-button-has-a-name"
backend = "uia"
[control-rules.match]
automation-id = "btnSave"
name.blank = true
[control-rules.action]
set.name = { message = "save" }
```

A field's label is the text before it. A path of words with dots names another control, and `from` copies its text:

```toml
[[control-rules]]
id = "field-takes-its-label"
backend = "msaa"
[control-rules.match]
window-class = "Edit"
role = "editable-text"
name.blank = true
previous.role = "static-text"
[control-rules.action]
set.name = { from = "previous.name" }
```

Office reports the focus on an empty item when nothing in a menu is selected. The match finds the menu, and the action moves the focus to the one it found:

```toml
[[event-rules]]
id = "empty-menu-item-is-its-menu"
backend = "uia"
[event-rules.match]
kind = "focus"
uia-class-name = "NetUITWMenuItem"
control-type = "MenuItem"
name.blank = true
ancestor.role = "menu"
[event-rules.action]
redirect-focus = "ancestor"
```

Each line of a match says one thing, all of them must be true, and their order means nothing.

## A rule's parts

- *The heading:* `[[window-rules]]`, `[[event-rules]]` or `[[control-rules]]`. It says what the rule is about, and so which facts and actions it may use: `kind` stands only in an event rule, and a window rule has only facts of its window. Matches of all three are written alike, so without it a reader would learn what a match is about only from the action after it (Dickson, 2026-12-28).
- `id`: its name, any text that is not empty, once in its file, whatever the kinds of the rules (Dickson, 2026-12-28).
- `match`: the facts that must be true. An empty one is refused, since it would match everything.
- `action`: what Verbatim does, always a table below the match, so that there is one form to learn and no line of it can fall into the match by its place (Dickson, 2026-12-28). A `match` naming a fact its action cannot use is refused, naming both.
- `backend`, optional: `uia` or `msaa`. Left out, the rule covers both, and may name only what both have (the shared facts and kinds below). A window rule never has a `backend`.

Leaving it out always means these two, whatever Verbatim adds later. A third interface, such as Java's, gets a name of its own, and only a rule that writes that name applies to it. So an existing file neither stops loading nor reaches controls its author never saw.

**A mistake of the headings** is refused with what to write: `[control-rules]` in single brackets, and a section with no heading above it, which TOML both accepts, with `[[control-rules]]`; a section of another kind than the rule it stands below, with the rule's own; a section written twice with its rule's name; a fact written twice with `any-of` and `all-of`. A line of the action that stands in the match is refused with the heading it belongs below.

A module says where its rules apply with `applications = ["notepad"]`, or `applications = "any"`.

- A program name is the executable's, without its last ending, in any case of letters, as NVDA names one (`nvda/source/appModuleHandler.py`, `getAppNameFromProcessID`). LibreOffice, which runs as `soffice.bin`, is `soffice`. Verbatim itself is `verbatim`. A program whose name cannot be read, or that has none a rule could name, has only the rules for every program. For a program that only hosts others, it is the name of the program it hosts (`wwahost`) or the one it works for (WebView2, a console window).
- In an any-application module every rule must directly name what makes it quick to find: its window's class (`window-class`, `raw-window-class` or `unwrapped-window-class`), its parent or top-level window's class, `uia-class-name`, `framework`, `automation-id` or `activity`. Any one is enough, by a whole name, `prefix` or `contains`. "Directly" means outside `not`, `missing` and any relative; inside an `any-of`, every entry must name one. Whole names are looked up in a table; the few rules with only a part of a name are tested one by one.

A file has no key for its kind. Whether global modules need one, or `applications = "any"` with commands says it, is judged with the first of them.

## Matchers

- A text or number must be equal. Letters' case counts.
- A plain list means any of these. It is refused for `states` and `supports`, which can hold several at once: there an author writes `states.any-of = [...]` or `states.all-of = [...]`, or a single name. An empty list is refused.
- For a text: `prefix`, `contains` and `has-word`, as in `name.prefix = "Save"`. Nothing else in a text has a meaning: `name = "Save*"` asks for a star. `has-word = "dialog"` is for a text that is a list of words with single spaces between them, and matches one whole word. Each takes a list as above. For a number or version: `at-least` and `below`, each with one value, since of a list only the lowest or the highest would count (Dickson, 2026-12-28). TOML has no comparison, and an operator inside a text, as in `">=16"`, would be a second small language. Two of them on one fact must both hold. There are no regular expressions.
- `missing` and `blank`, each `true` or `false`, stand after what they test: `next.missing = true`, `name.blank = true`. "Missing, empty and unreadable", below, has both.
- `any-of`, `all-of`, `not`, each holding matchers. `not` denies one fact: `not.role = "list"`. Over several it is refused, since most readers would take it for "none of these" and it would mean "not all of these"; `not.any-of` says the first and `not.all-of` the second. The same holds at the end of a path, where two lines hide it: `not.parent.role` with `not.parent.name` is refused, and `not.parent.any-of` or `not.parent.all-of` says which is meant. So is a `not` over two tests of one text. At most three of `not` and `any-of` may stand inside each other; `all-of` is not counted. A fourth is refused.
- **Another control is named by a path:** `parent.role = "list"`, `next.first-child.name = "a"`, at most three steps (Dickson, 2026-12-25). `parent`, `previous`, `next`, `first-child` and `last-child` each name one control by its place, and `active-child` the child that is focused or selected ("Actions"). `ancestor` and `child` match if any one of them does, the nearest ancestor, or the first child, of which every condition holds that stands in one table or `all-of` with it.
  - *One child:* `child.role = "list-item"` and `child.states = "focused"`, on two lines, are said of one child, and so is `child.all-of = [{ role = "list-item" }, { states = "focused" }]`. TOML makes one table of the two lines.
  - *Perhaps two children:* where they stand in different tables, each finds its own. `child.role = "list-item"` beside `any-of = [{ child.states = "focused" }, { child.states = "selected" }]` is true of a list whose focused child is a button. For one child, write `child.role = "list-item"` and `child.states.any-of = ["focused", "selected"]`, or a `child.any-of`.
- *`child.not`* is refused, with the advice to write `not.child`. It would say that some child is not so, where nearly every author means that no child is (Dickson, 2026-12-28). Beside other facts of that child it can only mean a child that has those and is not so, and the advice is the same child in a list: `child.all-of = [{ role = "list-item" }, { not.states = "selected" }]` (Claude, 2026-12-29). For the same reason a `child` is refused if it can be found by a `not` alone, as in a `child.all-of` whose every entry is only a `not`, or a `child.any-of` with one such entry and no fact of that child beside the list (Dickson, 2026-12-29). `is-window-content = false` counts as a `not` there, since it is one (Claude, 2026-12-29). `ancestor.not` stays, since two of NVDA's corrections need it. A condition on another control needs that control: `parent.is-window-content = false` does not match without a parent.
- *How a match is written:* below `[control-rules.match]`, one line for each fact, with dots for a path. Each alternative of an `any-of` is an entry in braces, on its own line. A section inside a match, such as `[control-rules.match.parent]` or `[[control-rules.match.any-of]]`, is refused: TOML gives it every line after it, so a line meant for the rule would silently belong to one alternative. A text test is written with dots too: `name.prefix = "Save"`. Braces after a relative, a fact or `not`, such as `parent = { role = "list" }`, say the same as dots and load, since TOML reads the two alike; a test refuses them in Verbatim's own rules, so that a brace in a match only ever opens an entry of a list (Dickson, 2026-12-25). A refusal names the place with dots.
- `current-focus`, holding a matcher on the control that has the focus now. It is not a step, and it holds no relative: a rule with one is refused.

**Also refused:** an empty text in `prefix`, `contains` or `has-word`; a space in `has-word`; `all-of` on a fact with one value; a name written twice in an action's list; setting a text to `""`, for which there is `clear`; a copy of a property to itself; and a text that is a path to one, as in `set.name = "previous.name"`, which would be spoken as written. An `all-of` counts as naming what its entries name.

**Relatives are what Verbatim's reader gives,** ported from NVDA's `parent`, `next`, `previous`, `firstChild`, `lastChild` and `children` (`relations.rs`):

- Each relative is read through whichever interface reads its own window, so a step can cross from one interface to the other.
- In UI Automation, single steps and `ancestor` use the raw view, and `child` the control view, as NVDA does. In MSAA a parent the application skips is put back, as NVDA does (`NVDAObjects/IAccessible/__init__.py` 1229 to 1261).
- The desktop is a control with no parent, so `parent.parent.missing = true` finds a control directly on it.
- Above the application's own process, a control is a window described by Windows without calling the other program: the role `window`, its window's facts, its title as its name, and `focused` if it has its thread's keyboard focus. An `ancestor` looks there only once none of the application's own controls above it matches. If one of those windows cannot be read, so that a match may be missed, the rule does nothing, whatever `not` is around it (Claude, 2026-12-30): a refusal by what is not there would be a guess. Where the application's own controls could not be read up to its edge, those windows are not looked at, and a `not` around the `ancestor` holds, as around anything in the application that cannot be read.
- A matcher on a relative may use the shared facts and those of the rule's own `backend`. A relative read through the other interface has none of the latter, so a test of one does not match, and a `not` around it does. So a rule that denies such a fact can start to apply when a program changes the interface of that window; deny a shared fact instead where one serves.
- `child-count = 0` means that there is none in the view `child` uses, so in UI Automation none in the control view. `first-child.missing = true` asks the raw view, and the two can differ. `child.missing`, `ancestor.missing` and `last-child.missing` are refused, since `child-count = 0`, `parent.missing` and `first-child.missing` say the same.
- **One limit, when a rule is judged:** it looks at up to 1,000 other controls (Dickson, 2026-12-25), those its paths, its counts and its action lead to, together. A rule that would need more does nothing, whatever `not` is around it. The log is to name the rule and the control, which it does not yet. Nothing is counted or refused at load: `child.child.role` is a valid rule. `child` ends at the first that matches. NVDA has no limit.
- A step that fails while the control itself answers finds no relative, as in NVDA. A single step or `active-child` whose question times out is unreadable instead, since its window answers no later call either; children whose reading times out are none.

**A matcher sees raw values,** as the application gave them, never what another rule made of them. So an author must not copy the role Verbatim speaks. The focus report shows both, each on its line: `role = "dialog"`, then `# role: editable-text, set by notepad/goto-line-is-edit`. The exceptions are `window-class`, `parent-window-class` and `top-level-window-class`, which are seen after `read-class-as` ("Wrapped class names").

## Missing, empty and unreadable

These are three things, and a fact is only ever one of them.

- **Missing:** the control has none. `name.missing = true` matches.
- **Empty:** it gives a text of no characters. `name = ""` matches, and `name.missing = true` does not.
- **Unreadable:** the control no longer answers at all. No test of it is true, `missing` and `blank` included, so a `not` around one is.

`name.blank = true` is what most authors want: missing, empty, or only spaces, in either backend. A space here is any Unicode white space, as in NVDA.

**When one call fails and the control otherwise answers,** no error code matters, a time-out included:

- *A text in MSAA* is missing, as are a null text and one of only spaces (`NVDAObjects/IAccessible/__init__.py` 973 to 984).
- *A text in UI Automation* is empty, as in NVDA (`UIA/__init__.py` 1883 to 1887).
- *The role* is `unknown`, and there are no states, patterns or attributes, as in NVDA.
- *A text that came with an event and could not be read* is unreadable while the event is judged as it arrives: no test of it refuses the event, but a `not` around one holds and can. At the event's turn in Core it is asked for again, and is empty if that fails too.
- *A yes-or-no question,* such as `focus-inside` or `name.blank`, counts as false. So `x = false` and `not.x = true` are one and the same.

**What is never missing:** in UI Automation, a name, description, automation id, class name, framework or provider description. A rule that could be judged there and writes `missing` for one is refused, with the advice to write `name.blank`, or `backend = "msaa"`. `value` can be missing in both: in UI Automation that is a control with neither a value nor a range value.

`missing` stands after a text of the control, an attribute, a path to another control, `current-focus`, `parent-window-class` or `application-version`; `blank` after a text of the control, an attribute or `activity`. Anywhere else it is refused.

An IAccessible2 attribute that is not there matches no test of its text. `attributes.formula.missing = false` asks whether it is there, whatever it holds, as LibreOffice's cells with a formula need (`soffice.py` 296).

## What can be matched

What was asked for and refused, or waits, is in [What stops this becoming a programming language](#what-stops-this-becoming-a-programming-language) and [How the format grows](#how-the-format-grows).

"Free" means that Verbatim holds the fact by then whether or not a rule names it.

**What this page promises an author** is which facts a rule may name at each moment, what they mean, and which of them must stand beside another. It promises nothing on when a fact is asked, or in which request (Dickson, 2026-12-25). So a fact that is rarely used or slow can move to a later request with no change to the format. What Core reads of a control is declared in code, and no file may rely on it: of the focus, its ancestors and an event's control in `crates/deterministic/verbatim-core/src/features/reads.rs`, of a control inside a dialog in `features/announcement/dialog.rs` beside it, and what a UI Automation event brings in `crates/deterministic/verbatim-protocol/src/peer/tell/event_kinds.rs`.

**A window, in any rule; Windows answers all of these without calling the application:**

- `window-class`, `parent-window-class`, `top-level-window-class`, all after `read-class-as`, and `raw-window-class`, always the real name;
- `window-control-id`, a signed whole number as Windows gives it, 0 for a window without one, so never missing. It is the window's, so every control in that window has it;
- `windows-build`: a whole number, as in `windows-build.at-least = 22000`, read once as Core starts;
- `application-version`: a text of numbers and dots, only with `at-least` and `below`, as in `application-version.at-least = "16.0.15000"`, since `"16"` alone would match version 16.0 and no other (Dickson, 2026-12-28). It is compared part by part as numbers, an absent part counting as 0. A longer text counts by the numbers and dots it starts with; one that starts with none is no version. For a process with a package identity it is the package's version, for any other the `ProductVersion` text of its file. A program with neither has none, and matches no test. It is read once per process, on demand: only when the rest of a rule that names it matches. The process that reads from the program reads it, by opening the program's file: its outpost, or the listener's check thread for a focus not yet accepted. For a rule on a control Core asks the control's outpost, once in the program's life, and keeps the answer in its record of the program; of a program it has no record of, as one that only a relative's window belongs to can be, it asks for each control judged; the version is of the program that owns the control's window, and a relative's is of its own. The rule waits for it, so it is judged right on the first focus of a program too. A failed read is tried again the next time it is needed, and until one works no test of it holds, `missing` included. A rule on an event may name it where the event waits: before an MSAA focus, foreground or menu start is accepted, and at an event's turn. As an event arrives nothing waits, so `allow-any-source`, a `refuse` or `allow-repeat` of a UI Automation focus, and a `refuse` of an event that has no turn, such as a notification, are refused as they are loaded if they name it, and so far one with `read-class-as` is too.

**A control, in both backends:**

- `role`, `states`, `name`, `value`, `description`.
- `presentation`, `layout` or `content`: worked out from the raw facts.
- `is-window-content = true`: the control is what fills its window, not something inside. In MSAA it is the window's client object with child id 0; for an event, by the event's ids, and otherwise by the object's own identity, which is one more question, and false if the object has none. In UI Automation it is an element with a window handle of its own, which is read with it.

- `child-count`: exactly how many children there are, one whole number from 0 (Dickson, 2026-12-25). It is a fact of a relative too: `parent.child-count = 1`.
  - *What is counted:* the children that `child` looks at, so in UI Automation it is the control view, where `first-child` asks the raw one. NVDA instead takes the number an MSAA control gives of itself (`NVDAObjects/IAccessible/__init__.py` 1187 to 1193).
  - *The highest number* is 999: a control with 1,000 children may have more, so its count matches no number.
  - *If the children cannot be read,* no number matches, so a `not` around one does. NVDA counts none.
  - *When it is asked:* only when a rule needs it, and beside an identifying fact, as a relative. Counting can stop one past the number named.
  - *Its users:* Qt's client with one widget (`qt.py` 35 to 57), an Office tool bar around one control (`msOffice.py` 93 to 98) and Explorer's status bar (`explorer.py` 348 and 354).

**A control, with `backend = "uia"`:** `automation-id`, `uia-class-name`, `framework`, `provider-description`, `control-type`, and `supports` (the control patterns it offers) with `value`, `text`, `selection` or `table`. `provider-description` also names the process it was read from, so test a part of it, with `contains`.

**A control, with `backend = "msaa"`:** `attributes`, a table of IAccessible2's own attributes, never the page's HTML attributes, which a browser must not be asked for too early ([ADR 0013](../../books/dev/src/reference/adr/0013-the-helper-in-applications.md)). Each is tested as any text: `attributes.tag = "blockquote"`, `attributes.xml-roles.has-word = "treegrid"`. For a focus not yet accepted they are one call more, made only when a rule needs them. Their names are open, so a misspelt one cannot be refused; the focus report lists the ones a control has.

**An event:** `kind`, always written at the top of the match; `"any"` covers every kind of version 1.0 that the rule's backend sends, and with no `backend` those of each. It covers none added later, or an old file that refuses any event could silence the caret once caret events have a kind (Dickson, 2026-12-28). A fact must be known for every kind a rule covers. With `backend = "uia"` it leaves out `foreground`, which no event of UI Automation tells, so such a rule may name all that its every event carries (Dickson, 2026-12-30); with no `backend` it may name only what a `foreground` has. With `backend = "uia"`, also `property` for a change and `activity` for a notification. With `backend = "msaa"`, also `object-id` and `child-id`.

- Ids are signed whole numbers, as Windows defines them, so -4 is a window's client object. An event Windows sends for a window itself, object 0 and child 0, is seen as -4, as in NVDA; for `destroy` the number is the real one. Ids are for numbers a program chooses and for ranges: `object-id = -4` together with `child-id = 0` is refused, since `is-window-content = true` says it.

**A focus, before it is accepted, with `backend = "msaa"`:** the facts under "Refusing a focus".

**A rule never causes a read of an event's control.** It is judged after Core's own tests have decided to read that control, and what the rule needs is read only with it or after it. If Core would not read it, nothing would be spoken, so the rule has nothing to do. So a rule naming the `role` and `states` of every changed list item costs nothing when you press Select All in a long list.

**What needs an identifying fact beside it.** A rule that uses a relative, `child-count`, `focus-inside`, `supports` with `selection` or `table`, a text copied from a relative or `redirect-focus` (Dickson, 2026-12-29) must also directly say which controls it is about, by `role`, `states`, `name`, `value`, `presentation`, `control-type`, `automation-id`, `uia-class-name`, `is-window-content = true` or `attributes`. It is refused otherwise. A test of only `missing` or `blank` does not count: true, it holds for nearly every control, and the rule would read a relative of each one. An attribute's `missing = false` or `blank = false` does count, since few controls have a given attribute (Dickson, 2026-12-28; `blank = false`: Claude, 2026-12-29). A window's class or control id is not enough, since everything in the window shares it: a rule for Excel's sheet that named only a `child` would have read the children of every cell you arrow to.

- *Both lists belong to the format,* and not to what is read first. A fact that moves to a later request keeps its place in them, so no file that loads is refused for it.
- *The reason is the cost:* what needs an identifying fact is read on demand, asked for only once everything else in the rule matches.

- *Where it must stand:* in the same table as the read, or in one around it. An `any-of` standing there counts if every entry names one. What stands inside a `not` counts only for a read inside that same `not`.
- *One exception:* a rule on a focus, foreground or menu start may name `ancestor` without it, and `parent` too where its action allows one, which is after the focus is accepted (`silent`, `silent-in-speech`). A `redirect-focus` always needs one. There is one such control for each event, and its parents are few. Before the focus is accepted this is still a read; "Refusing a focus" gives its cost.

## Names

Roles and states have the names the theme files already use: Verbatim's own, in kebab case.

- *Roles:* NVDA's that a control can have: `window`, `dialog`, `pane`, `property-page`, `group`, `menu-bar`, `menu`, `menu-item`, `button`, `toggle-button`, `check-box`, `radio-button`, `combo-box`, `list`, `list-item`, `slider`, `spin-button`, `tab-control`, `tab`, `static-text`, `editable-text`, `link`, `tool-bar`, `status-bar`, `tree`, `tree-item`, `split-button`, `drop-down-button`, `menu-button`, `graphic`, `progress-bar`, `scroll-bar`, `table`, `row`, `cell`, `column-header`, `row-header`, `header`, `header-item`, `data-grid`, `data-item`, `calendar`, `tool-tip`, `title-bar`, `separator`, `document`, `application`, `alert`, `hotkey-field`, `thumb`, `terminal`, `ip-address`, `animation`, `clock`, `drop-list`, `dial`, `grip`, `indicator`, `border`, `whitespace`, `math`, `chart`, `diagram`, `column`, `character`, `sound`, `tree-view-button`, `drop-down-button-grid`, `help-balloon`, `caret`, `cursor`, `busy-indicator`, `heading`, `paragraph`, `block-quote`, `section`, `article`, `region`, `landmark`, `figure`, `caption`, `footnote`, `endnote`, `note`, `comment`, `suggestion`, `definition`, `marked-content`, `inserted-content`, `deleted-content`, `page`, `footer`, `form`, `frame`, `internal-frame`, `text-frame`, `embedded-object`, `icon`, `desktop-icon`, `image-map`, `canvas`, `shape`, `chart-element`, `video`, `audio`, `switch`, `label`, `box`, `panel`, `filler`, `line`, `ruler`, `viewport`, `layered-pane`, `root-pane`, `scroll-pane`, `split-pane`, `glass-pane`, `option-pane`, `desktop-pane`, `directory-pane`, `input-window`, `edit-bar`, `rich-edit`, `password-edit`, `date-editor`, `check-menu-item`, `radio-menu-item`, `tear-off-menu`, `color-chooser`, `file-chooser`, `font-chooser`, `table-body`, `table-footer`, `redundant-object`, `unknown`.
- *States:* `focused`, `focusable`, `selected`, `selectable`, `checked`, `mixed`, `disabled`, `read-only`, `expanded`, `collapsed`, `pressed`, `half-pressed`, `has-popup`, `offscreen`, `busy`, `protected`, `required`, `invalid-entry`, `checkable`, `multiline`, `visited`, `linked`, `invisible`, `editable`, `modal`, `autocomplete`, `on`, `multi-selectable`, `dragging`, `has-comment`, `pinned`, `iconified`, `defunct`.
- *Control types and frameworks:* UI Automation's own names, such as `"ComboBox"` and `"WinForm"`.

*Behaviours.* Each is a feature of Core with a neutral name, for either backend, and one Core does not have yet is refused by name.

- `editable-text`: caret keys, with a changed selection spoken from the field's own caret events, and the sounds for suggestions. `editable-text-without-selection-events`: the same for a field that sends none, so the selection is compared after each selection key (Visual Studio, PowerPoint). A control has at most one of the two; adding one replaces the other.
- `dialog`: its text is read when it is entered. `tree-view-item`: how many items it holds is said as it expands, but only in a window seen as a `SysTreeView32`, since the reader counts them by that control's own messages. `progress-bar`. `row-navigation`: moving by cell in a row.
- `value-from-selection`: the value is the selected item's name, spoken too when the selection changes. `value-after-list-selection`: the control keeps its own value, which is read again and spoken when an item of its drop-down list is selected, for a box that does not report the change. The list may be a window or a child of its own.
- `position-in-description`: a description such as "L2, 3 of 10" is taken as the level and position, and is not spoken as a description (Qt, iTunes).
- `spoken-when-shown`: announced when it appears, as a toast or a balloon tip is, if the user's setting for these is on. The same element appearing again within a second is not announced again, as NVDA does for toasts (`UIA/__init__.py` 2815 to 2834).
- `value-after-keys`: the value is spoken after a key that changed it, for a control that sends no event (Windows' calendar, Office's symbol table). The keys are the arrows, Home, End, Page Up, Page Down, Control+Home and Control+End: all of NVDA's for the calendar (`SysMonthCal32.py`). Its symbol table has only the arrows, Home and End, but a key that changes nothing says nothing.

## What each kind of event carries

These lists are closed, one per backend, and Core and the readers share them. For an author they say what a rule may name as the event arrives. Whether the event itself brings a fact or Core reads it is no part of the format. A rule naming a kind its backend never sends is refused; with no `backend`, both must send it. The exception is `foreground`, which Windows tells of a window by MSAA's event, whichever backend reads the window. A rule names it with `"msaa"`, or with no `backend` if it names only the window's facts and `is-window-content`; with `"uia"` it would never match, and is refused at load (Dickson, 2026-12-30). One a version does not hear yet is refused too.

**MSAA:** every event carries the window's facts but `application-version`, `object-id`, `child-id`, and so `is-window-content`. Its kinds: `focus`, `foreground`, `menu-start` and `menu-end` (a popup's included), `alert`, `name-change`, `value-change`, `state-change`, `description-change`, `selection`, `selection-add`, `selection-remove`, `selection-within`, `show`, `hide`, `destroy`, `live-region-change`.

**UI Automation:** every event carries the window's facts but `application-version`, `role`, `control-type`, `name`, `uia-class-name`, `automation-id`, `framework`, `provider-description`, `is-window-content` and `supports` with `text`. Its kinds:

- `focus`, `menu-start`, `alert`, `window-open`, `tool-tip-open`, `live-region-change`, `text-change`, `selection`, `selection-add`, `selection-remove`: nothing more. Whether the element of a `selection` is still selected is asked when the event is handled, as NVDA does (`explorer.py` 503; Dickson, 2026-12-25).
- `notification`: also `activity`.
- *The next five are heard only of the focus,* and `text-change` only where Core asks for it, as in Word's document: Core registers for changes of the control that has the focus alone (`follow`, `crates/deterministic/verbatim-protocol/src/peer/tell/event_source.rs`). NVDA does the same by default on Windows 11 (`UIAHandler/utils.py` 400 to 407), so a rule or hook that names a change of another control hears nothing there either. The value of a progress bar is the exception, heard of any program.
- `name-change`, with `property` `name`; `description-change`, `help-text`; `item-status-change`, `item-status`; `value-change`, `value`, for a text and a number in a range alike, since NVDA raises one event for both (`UIAHandler/__init__.py` 233 and 234; Dickson, 2026-12-29); `state-change`, `expand-state`, `toggle-state` or `is-enabled`. A `property` that none of the rule's kinds has, or a kind that has none of the rule's properties, is refused.

Caret, terminal and console events are Core's hot path, so no rule is judged for them. One exception is planned, with Word's module ("How the format grows"). A module's code can be told that the caret moved, once Verbatim has done its own work for it ([the extension system](extensions.md), "Hooks").

**Three of these facts join the common reads for the rules** (Dickson, 2026-12-24): the UI Automation class name with a followed control's changes (WPF's and Visual Studio's text views); a window's control id (Media Player Classic, Outlook, Word's spelling field, Explorer, Poedit); and the class of a control's parent window (Explorer's address bar, Excel), which events already carry.

## Actions

**On a window, exactly one:**

- `read-with = "uia"` or `"msaa"`: which backend reads the window.
- `read-class-as`: the class every other rule and Core see in place of the real one. Its value is a fixed name, `"Edit"`, or a part of the real name, `{ after = ".", before = ".app." }`.

**On an event, exactly one:** `redirect-focus` with a path, or `event` with one of the other words, as in `event = "refuse"`.

- `refuse`: the event never happened. No later part of Verbatim sees it and no hook runs. That is a difference from NVDA for a control that ignores an event itself, as WPF's text view does: there the application module's handler has already run. So a built-in `refuse` hides those events from an installed module. A refused focus never becomes the focus.
- `silent`, only for `focus`, `foreground` and `menu-start`: the focus moves, and what is announced above it, the new window and the containers entered, is still announced. The control's own announcement is left out, in speech and braille. Hooks still run. The rule is judged on the control that the focus goes to, so `object-id` and `child-id` are that control's own, and not those of an event on the list around it. One on `menu-start` needs `backend = "msaa"`: Core makes no focus of UI Automation's menu start yet, so a file that names it, or leaves `backend` out, is refused at load, naming that event.
- `silent-in-speech`, for the same kinds: as `silent`, but braille still shows the control. NVDA has both: a control that does nothing on focus, such as the Alt+Tab list (`IAccessible/__init__.py` 2482), and one that only leaves out the speech, such as a link control whose link is about to get the focus (2458).
- `allow-any-source`: the event is taken although Verbatim leaves out others like it because of where they come from. Any kind may be let in, and a window's class is enough to say which events: a rule costs little, and a limit would stand in the way of one that is needed (Dickson, 2026-12-25). Its window is not in front, it has no window, the focus is in another program, or its kind is one Verbatim takes only from certain windows, as `show` is. It lifts all of these together, for any kind. For an MSAA event, a rule with it may name only what the event carries, since it is judged before any read. It does not lift what comes after: the focused-state test and the repeat test for a focus, and for `show` the test that it is about a window's content or an object the program numbers itself (`IAccessibleHandler/__init__.py` 898 to 908).
- `trust-focus`, only for the three kinds above: skip the check that the control or an ancestor has the focused state.
- `allow-repeat`, likewise: the same ids no longer make a focus on this control a repeat. NVDA needs this for Excel's cells, Word's spelling window and three Outlook controls, which report every move under the same ids. So such a focus is never a repeat, in either interface, as in NVDA (Dickson, 2026-12-28), nor is one that such a control hands on, or gets, by `redirect-focus` (Claude, 2026-12-30). The rule is asked of the new focus, where NVDA asks the last one ([the parity entry](../parity/focus-events.md), "A focus that a rule lets repeat").
- `use-inner-window`, only in built-in rules, for `focus` with `backend = "msaa"`: if the keyboard focus is in a window inside this control's, that window's content takes the control's place. See "A window inside a dialog". An installed file that uses it is refused: one toolkit needs it, and its meaning may still change.
- `redirect-focus`, for the same three kinds, since NVDA makes a `gainFocus` of a window that comes to the front and of a menu that opens too, and hands on every one (Dickson, 2026-12-30): the path of the control that gets the focus instead, as `"ancestor"`, `"next"`, `"first-child"` or `"active-child"`. Its conditions stand in the match ("Another control in an action", below). It is judged once the focus is accepted, with every fact of the control: a `refuse` is judged on the control that reported the focus, and `silent` and `silent-in-speech` on the one it goes to, which has the focus by the kind of event that its reporter had: a silence of what gets a window's focus names `foreground`. A `focus` is of the interface that the control it goes to is read through, whichever its reporter was, since NVDA's `gainFocus` names none (`eventHandler.py` 331 to 332): an element that an MSAA list gives its focus to is silenced with `backend = "uia"`. The other two are MSAA's for either (Claude, 2026-12-30). One on `menu-start` needs `backend = "msaa"`, as `silent` does. Of a window that comes to the front, the rest is as with any focus that enters it: the window in front is read apart, the speech is stopped, and what is entered above the control is said before it. If there is none, the focus stays. A focus is moved once: rules do not move it on from the control it went to, as NVDA does not for a focus that an event tells (`eventHandler.py` 330 to 331). One that NVDA reads itself it moves twice ([the parity entry](../parity/focus-events.md#a-focus-read-by-nvda-itself-that-gives-its-focus-away)). The active child is found in this order:
  1. the child the control names when asked which one has the focus (MSAA only);
  2. the first child it names when asked what is selected;
  3. the first of its children, in order, that is focused or selected, within the rule's 1,000 controls.

  A child named in the first two counts only if it is a child of the control and itself says that it is focused or selected. So HTML Help's index, whose first answer fails and whose second is right (`hh.py` 31 to 43), costs a few calls and not one for each keyword; and Qt, whose first answer is not to be trusted (`qt.py` 13 to 34), is found by the list where it names none that is right.

For any other event `silent` would do what `refuse` does, so only `refuse` and `allow-any-source` are allowed there.

**On a control, one or more in one rule:**

- `set.name`, `set.value`, `set.description`: to a text, to one of the module's own messages, or to a copy (below).
- `set.role`, `set.presentation`: to one of the names above.
- `set.level`: to a whole number from 1 to 4294967295, or a copy of `name` or `value`. A copied text that is not a whole number changes nothing. The level is not part of the `position` that `clear` empties, so a rule may set one and clear the other.
- `set.announced-as-container`: `false` leaves the control out of what is announced when the focus enters it from outside, and `true` puts it in, whatever its role or presentation. Nothing else changes: object navigation still finds it, and a focus on it is spoken. A menu is never announced this way.
- `clear`: `name`, `value`, `description` or `position` ("2 of 5"), one or a list of all to clear.
- `transform.name`, `transform.value`, `transform.description`: `strip-ampersand`, which removes every `&` as NVDA does (`audacity.py` 19). There is no word for direction marks, since Verbatim removes them from every name, value and description ([the parity entry](../parity/text.md)). It works on the raw text or, with `set` on the same property in the same rule, on what `set` gave. No other two changes to one property are allowed in a rule.
- `add-states`, `remove-states`, `add-behaviours`, `remove-behaviours`: one or a list of all.

**A text in the user's language** is `{ message = "taskbar" }`, a name in the module's own `locale/` folder. A rule cannot name one of Verbatim's messages, since each would become part of this contract. A plain text is spoken as written, whatever the language; a test refuses it in built-in modules.

**A copy** is `{ from = "automation-id" }`, another text of the same control: `name`, `value`, `description`, `automation-id`, `uia-class-name`, `framework` or `provider-description`. `{ from = "previous.name" }` takes it from the control at that path. The property becomes exactly what the source has: a text, an empty text, or missing. The source is raw, whatever other rules make of it. If it could not be read, or that relative is not there, the whole rule changes nothing.

```toml
[[control-rules]]
id = "drop-down-is-named-by-its-label"
backend = "uia"
[control-rules.match]
uia-class-name = "NetUIDropdownAnchor"
name.blank = true
previous.role = "static-text"
[control-rules.action]
set.name = { from = "previous.name" }
```

A rule with several changes makes them all or, if one is not valid, is refused. The focus report names the rule beside each property it changed.

**Declarations** are module-wide settings Core applies without a call: `sleep-mode` (refused with `applications = "any"`), `typing-echo = true` (Calculator speaks typed keys outside edit fields), and later `browse-mode = "off"`. Visual Studio Code also needs browse mode refused for one document only (`code.py` 98); that is a control action, and comes with browse mode.

### Another control in an action

`redirect-focus` and a copy name a control by the same path as a match, at most three steps. The control named is the one that the match found:

- `parent`, `previous`, `next`, `first-child`, `last-child` and `active-child` name one control by themselves. The match need not mention it.
- `ancestor` and `child` mean the nearest ancestor, or the first child, of which every condition of the match holds. So the match must name that path exactly once, outside `not` and `any-of`. Two alternatives that find different ones say nothing of which is meant, so it is refused, and two rules say it.
- `current-focus` belongs to the event and is refused.

A rule whose match finds no such control does nothing. Changes that must apply without it are written as another rule. The target must be in the same program. NVDA hands the focus on in this way for Office's empty menu items.

**When the focus goes to an ancestor:**

- *What you hear:* that ancestor, with its own corrections, as any focus, after the containers around it that the focus enters. Nothing is said of the control that reported the focus, or of those between the two, since NVDA changes the control before it works out the ancestors (`eventHandler.py` 331, 351 and 418). A UI Automation ancestor that already has the focus is said again: NVDA's test for a repeat compares the control that reported the focus (`UIAHandler/__init__.py` 902 to 910), not the one it goes to. An MSAA control that already has it is said once, whichever path led there ([the parity entry](../parity/focus-events.md), "Duplicate focus suppression").
- *How far it looks:* at every ancestor in the same program that Verbatim reads with the focus, at most 99 (`MOST_ANCESTORS`). A group box around an MSAA control's window is one of them. NVDA's one climb of this kind stops at the fourth parent (`NVDAObjects/UIA/__init__.py` 2910 to 2919), so a menu farther up takes the focus here and not in NVDA. A window of another program, the desktop included, never takes it.
- *What it costs:* nothing while the control's own facts rule each such rule out. Else one request for its ancestors, the last focus's among them, two if a rule asks more of one, and one more for the windows above the program where none of its own matches. The ancestor that matches is then read as a focus is, in one request.

**When the focus stays, whichever path:** nothing stands at it, or that could not be read; the control there does not answer, or is in another program or in one that cannot be told; or a UI Automation focus's own node was not found, since every path begins there. If the program stops answering and the user has left it, the job ends, as it does for any focus. Where several of these rules match, the last in the order of layers has its way (Claude, 2026-12-30).

**What is said twice** (Claude, 2026-12-30), each a limit:

- A control that a rule gave the focus to and that then tells of a focus of its own: the check for a control that has the focus already is made only of a focus that a rule hands on (`MayRepeat`).
- A window that comes to the front, or a menu that opens, that a rule hands on to the control that has the focus: the check is made of an MSAA focus alone (`Job::started`). Nor is it made where the control has the focus by a UI Automation event (`LastQueuedFocus::may_be_repeated_by`).
- An element that a rule redirected and that is told again after Core read it itself, or after its listener was replaced (`LastQueuedFocus::uia_repeat`): what was committed is the control it went to, and the commit does not keep who reported it.
- For the same reason, a control that a rule redirected and that is told again after its job gave up (`LastQueuedFocus::repeated_by`, and `uia_repeat` for an element).

## Raw or corrected

Each of Core's decisions reads one or the other, never both:

- **Raw:** whether a focus is accepted, whether it is a repeat, whether two controls are the same, whether an object is a window's outer frame or its content, so that a frame a rule calls a dialog is not announced as a container, which behaviours Core gives a control, and every matcher. So removing `focused` changes what is said and not which focuses pass; to stop a focus, write `refuse`.
- **Corrected:** everything said and shown, each control in a dialog's text included; which controls that text is taken from or gone into for; which containers are announced; object navigation; Report status bar's search for a status bar; and browse mode's decisions, such as whether a list turns it off.
- **A new role brings no behaviour,** and takes none away. NVDA too chooses a control's classes from what the application said, and a module changes the role afterwards. So a rule that calls a pane a dialog also adds `dialog`, if its text should be read, and Tween's page, a pane called `property-page` (`tween.py` 60 to 69), is not read as a dialog.
- **Presentation** is worked out from the corrected role, name and description, unless a rule sets it. So a pane that a rule calls an edit field is content, and simple object navigation stops at it.

## Wrapped class names

Windows Forms and ATL put a control's real class inside a longer name, and NVDA unwraps it with two patterns (`NVDAObjects/window/__init__.py` 25, 26, 338 to 356). As rules, in a built-in module for every application:

```toml
[[window-rules]]
id = "windows-forms-class"
[window-rules.match]
raw-window-class.prefix = "WindowsForms"
[window-rules.action]
read-class-as = { after = ".", before = ".app." }

[[window-rules]]
id = "atl-class"
[window-rules.match]
raw-window-class.prefix = "ATL:"
[window-rules.action]
read-class-as = { after = ":" }

[[window-rules]]
id = "delphi-edit-class"
[window-rules.match]
unwrapped-window-class = ["TEdit", "TMemo", "TMaskEdit"]
[window-rules.action]
read-class-as = "Edit"
```

**What a part of a name is.** `after` is the first place its text occurs. `before` is the last place its text occurs in what follows. If a named mark is absent, or nothing is left, the rule does nothing and the class stays as it is.

**In what order.** Three steps, and a name is never unwrapped twice or renamed twice:

1. Rules giving a fixed name to a `raw-window-class`. If one matches, that is the class.
2. Otherwise at most one rule taking a part. It names only `raw-window-class`.
3. Then rules giving a fixed name to an `unwrapped-window-class`: the result of step 2, or the real name if step 2 changed nothing. Only a rule that gives a fixed name may use this fact.

A rule giving a fixed name names exactly one of `raw-window-class` and `unwrapped-window-class`, which says its step. It may add `window-control-id`, `windows-build` and `application-version`, but no other class, since those are what these rules decide.

Where two rules match at one step, the usual layers decide. NVDA's class map is written for step 3, so one rule covers both `TEdit` and a wrapped `TEdit`.

**Is it the same as NVDA's?** `normalizeWindowClassName` looks in the map, then takes the first pattern that matches, then looks in the map again. Its first look finds only names that neither pattern matches, since no name in the map starts with `WindowsForms` or `ATL:`; step 3 finds those too, unchanged. Against `^WindowsForms[0-9]*\.(.*)\.app\..*$` and `^ATL:(.*)$`, they agree on repeated `.app.`, a mark sharing the first dot, an empty middle, a missing mark, nested names, a second colon and letters' case. The tests of `verbatim-rule-matcher` hold examples.

**Two differences remain.** NVDA allows only digits between `WindowsForms` and the first dot. The rule would also unwrap `WindowsFormsX.EDIT.app.0`. And a class name holding a line break, which NVDA's `.` does not match, may be unwrapped here. Comparing both methods over 600,000 made-up names found no other. No program with such names is known; the cost is, at worst, a control read as its inner class. Making it exact would need a form for "only digits", which has no second user.

**In a built-in rule** these three see only the corrected name: `RichEdit20A` is seen as `RichEdit20`, and naming the first writes a warning with the name to use. The warning, and the agent's test of an edit field, have no window to judge and know a corrected name by `every-program/module.toml` as it stood at the build, so a copy edited beside the program does not change them (Claude, 2026-12-29). **In an installed rule** they match the real name or the corrected one, as NVDA's own table looks up both (`NVDAObjects/IAccessible/__init__.py` 600 to 604). So a class that a later Verbatim renames breaks no installed file. `raw-window-class` always means the real name.

## When each rule is judged

The action, the backend and the facts named decide the moment; the author does not choose. Each moment has a fixed list of facts, and a rule naming a fact its moment lacks is refused at load, naming the fact and the action.

1. **In the listener, before it tells Core of the event,** and so without a call into the application, with one exception: a UI Automation element often has no window of its own, and its window's class is known only once the check has walked up to it. Only `refuse`, only from a built-in rule (Dickson, 2026-12-24), and only when it names nothing but the kind and window classes, with the ids and `is-window-content` in MSAA or `uia-class-name` and `automation-id` in UI Automation. ADR 0003 allows the latter for a terminal's notifications, which repeat all its output. A rule with no `backend` that names more than the kind and window classes waits for the join in both interfaces. The MSAA users are the rules of `extensions/builtin/every-program/module.toml` that NVDA's hook makes by a window's class. The thread of the listener's `WinEvent` hooks judges them, in the callback, by the real class and the ids alone, for every program. A built-in refusal that needs more is Core's, judged at the join as an installed one is: one of an MSAA event that names another class or some programs, or any that names another fact (Claude, 2026-12-30). So an author who wants a flood of events to cost Core nothing names only what stands above; as the files are read the log says who judges each rule, and the listener's and Core's name the rule at each event they refuse. The first is written at the level `debug`; the other two only with the routine detail of the category `events` switched on as well. The hook refuses, as NVDA's does, and not the root, so that a flood of refused events costs the root nothing, and a focus behind it waits only for the hook's thread to refuse them (Dickson, 2026-12-29). Its thread holds those refusals alone, which the root sends it, and it alone judges by them; a UI Automation event is judged by its check, on a worker, by the rules the root had as it took the event. An installed rule with the same facts is judged at the join, before Core asks anything of the application, with the same outcome for one more message to Core. So Core sees and can report every installed refusal. The one thing lost is that an installed rule cannot shield a window from the reads made before Core judges, and no window is known that needs it.
2. **Where the backend is chosen:** window facts only, for `read-class-as` and then `read-with`. Core and the readers both choose it. A rule that waits for `application-version` is judged by the reader alone, as it probes the window for a provider: once it has the version it judges every rule again, and if one decides, that is the probe's answer and the window is asked nothing. Core takes that answer as it does any probe's and is never told the version.
3. **At the join,** when Core decides whether the event enters its queue, in this order:
   1. `refuse` rules that name only what the event carries, and see the event's own window. No call is made for an event they refuse. A foreground is judged as MSAA's, since it is not known yet what reads its window.
   2. Core's own tests of where the event comes from, which `allow-any-source` lifts.
   3. For an MSAA focus, foreground or menu start, the one read of the object, then what the rules still possible need ("Refusing a focus").
   4. `use-inner-window`. Everything after it sees the control that took the place.
   5. Every other `refuse` of a focus, foreground or menu start, then the focused-state and repeat tests with `trust-focus` and `allow-repeat`. A focus found at its turn to repeat the last one, by what it reads as, is tested there with `allow-repeat` ([a list item focused twice](../../books/dev/src/explanation/design/focus-in-core.md)).

   What a rule may name there:
   - **A UI Automation event:** what the event carries, `name` included. A relative, `current-focus`, `states` and `supports` with anything but `text` are not possible for a focus, since Core makes no read there.
   - **An MSAA focus, foreground or menu start:** the object's `role`, `states`, `is-window-content` and `attributes`, `application-version`, with `ancestor`, `child`, `active-child` and `child-count`, and the facts below. The other relatives are refused, `parent` among them. Not `name`, `value`, `description` or `presentation`, of the object or of any other control: only NVDA's support for Kindle 1.19 and older needs one.
   - **Any other MSAA event:** what the event carries. So `allow-any-source` cannot ask an alert's role.
4. **At the event's turn, or when a control is read:** everything about the control and its relatives, and `current-focus`, but not in a control rule, where it is refused as the file loads (Dickson, 2026-12-30): the focus is still the one before as a control gets it, and the control itself by its first change, so that what the rule corrects would go back by itself. Here `silent`, `silent-in-speech`, `redirect-focus`, any other `refuse` and all control rules are judged, `redirect-focus` before the focus is committed, as NVDA does.

A `refuse` at the turn is judged for a change of name, value, states or description of the focus or one of its ancestors, the only controls whose change Core acts on (Claude, 2026-12-30). It is judged once Core has read the control, and before any hook. The value of an edit field, which Core does not read, is judged with no read before it, as Core takes its change as one of the text; one that still waits as the caret moves counts as a change of the text whether or not a rule would refuse it, as NVDA counts those that wait. An outpost tells such a change through UI Automation, and it passes no join, so the rules that name only what it carries are judged then too, a built-in one that the listener judges for other events among them. A rule that the event and that one read rule out asks nothing. Any other costs one request for the facts of the control that neither told, and one for each step away from it, and Core merges the changes of one property that wait together. A request with no answer refuses nothing. A change that Core makes itself is judged in the same way, by every rule on such a change, since no gate saw it: an event of a selection, which NVDA handles as a change of states, and those of a UI Automation focus whose control was found late. What an event would have carried comes from what Core holds of the control, but for the name, which is asked. Nothing told which property of UI Automation a change of its states is of, so no test of `property` passes there; a change of the name, the value or the description is of one property each. A progress bar's value outside the focus is not sounded yet, so such a rule asks nothing of one; the change that sounds it judges the rules first. A change of a live region cannot be refused by a relative yet, since Core does nothing with one, and a file that tries is refused at load, naming it.

So a refused focus never becomes the last queued focus, and a later repeat is not judged against it. With no `backend`, a rule may use only what the moment has in both.

**One UI Automation focus does need a relative,** and stays in the reader's code: that Office's empty menu item, whose rule `empty-menu-item-is-its-menu` says only where the focus goes, is trusted only if it has no name and nothing before it (`UIA/__init__.py` 1226 to 1233; `focus_reads` in `check.rs`). NVDA's other overrides of the UI Automation focus test need only what the event carries. Letting `trust-focus` name `previous` can be added later without breaking a file.

No module extends what an event carries, because the registration is a recorded call and a changed one would fail every recording.

## Refusing a focus

NVDA lets a module decide in code, before a focus is queued, whether to take it. Here a rule says it, and no hook does (Dickson, 2026-12-24). The reason is order and waiting, not the price of a call: code there would hold that focus, and the speech of the next key, for another process. Nearly every NVDA override that is code is for MSAA, where Core has already read the object. These facts cover them, but for two old programs' (Lotus Notes asks which window holds the caret, and Kindle 1.19 a name). Before a focus is accepted, all of them need `backend = "msaa"`:

- the object's own role, states, attributes and window;
- a matching `ancestor` or `child`, and the `active-child`;
- `current-focus`: a matcher on the committed focus, its states read now, and never its name, value or description. It matches only a focus in the event's own program, so that one request reaches both;
- `is-current-focus = true`: the object is the committed focus;
- `in-current-focus-window = true`: the committed focus is in the same window;
- `focus-inside = true`: the object says that something inside it has the focus (MSAA's `accFocus`);
- `window-focused = true`: the object's window has the keyboard focus of its own thread. Windows answers this without the application. While another program is in front no window of the thread has it, once the thread has handled losing its place. NVDA asks the same of Outlook's grids (`outlook.py` 293) and Firefox's embedded objects (`mozilla.py` 200). For Office's dialogs it asks the thread in front (`msOffice.py` 23); the speech is the same, since a focus not in front is refused anyway.

A focus whose role and states could both not be read is refused by Core for every program, so no rule is needed for dying objects (Spotify).

```toml
[[event-rules]]
id = "list-focus-every-second"
backend = "msaa"
[event-rules.match]
kind = "focus"
window-class = "SysListView32"
any-of = [
  { is-current-focus = true },
  { current-focus.role = "menu-item", current-focus.states = "focused" },
  { current-focus.role = "menu", current-focus.not.states = "invisible" },
]
[event-rules.action]
event = "refuse"
```

That is uTorrent's correction, without its exceptions for the list's own window and for the items of one list. The rest are in [the rules for NVDA's corrections](../porting/rules/readme.md). `current-focus` needs no other fact to say which controls the rule is about: it is one control, asked in the same requests as the object. As in NVDA, a rule covers a foreground change or a menu's start only when `kind` names it.

**What Core has then, and what a rule adds.** Before a focus is accepted, Core has what the event carried and one read of the object (`CandidateRead`, `crates/deterministic/verbatim-core/src/features/reads.rs`). Rules get the rest in requests of their own (`machinery/focus/rule_rounds.rs` beside it):

- Core first tests what the event itself carries, then the role and the states that its one read told. Rules these rule out ask for nothing, so with no rule still possible a focus has the calls it has with no rules at all.
- For the rest, Core asks in one request for all that the rules still possible name, of the object and of the committed focus. It asks again only if an answer leaves open a rule that names something dearer, such as `focus-inside` beside an attribute. Three answers are asked only when a rule needs them (Dickson, 2026-12-24): whether the focus is inside an object (`focus-inside`), whether its window has the keyboard (`window-focused`), and which child is selected (`active-child`). `trust-focus` is judged after `refuse` and the repeat, and only for an object that does not say it is focused; `allow-repeat` only for one that repeats the last by its ids, or may by what it reads as at its turn, which is not known yet.
- *Why a second request, and not more steps of the first:* the role and the states decide most rules, so after the first answer Core knows which questions are left. In one request each would stand behind a test of its own, which reads the role and states again, can test for equal values only, and counts against the 16 steps a request holds. The price is one more round trip, and only for a focus where a rule is still possible.
- If a request has no answer, the rules still open do nothing and nothing more is asked for them. Core's own tests go on, so a focus that is accepted today is not refused for a slow answer.
- Core looks for the focus itself at three moments. At its start no rule that refuses or lets in a focus is judged, as in NVDA. After a menu those that wait for the object are, for an MSAA one. After a new listener or a change of rules every `refuse` is, by either interface, or what was refused would be spoken; and before it `redirect-focus`, since the control that a rule gave the focus to stands for the one that reports it. Whatever Core then commits, at its start too, is judged by `redirect-focus` and `silent` as any focus.

What it costs, in calls to the application for those requests:

- **Qt:** nothing for a control that says it is focused, but for the application. Otherwise a walk up, whose answer Core's own focused-state test then uses; for a list, tree, menu bar or row, also the child it names as focused and the one it names as selected, and where neither is active, its children: all of them made objects, and their states read up to the first focused or selected one.
- **Acrobat:** one call for a document or page, if the focus is already in its window. A walk up only for link text.
- **Start's search:** a walk up inside the page's process and one from its top, for the results page only. The window looked for belongs to another program, so the second goes past the page's process (`UpBy::ParentPastEdge`): first to the window that UI Automation places the page's in, since to Windows the page's is a top-level window with no owner, then up by window, each as Windows describes it. The two rules, and the one that reads the page through MSAA, wait in `docs/porting/rules`: the page's windows are of `msedgewebview2`, and Verbatim does not yet name such a process by the program it works for, so a rule for `searchhost` is not judged on them.
- **Kindle:** the states of the current focus, only while that is the book's page.
- **A menu start matched by its attributes,** as classic Teams' was: one call for each menu start.

**Adobe Acrobat needs no more than this.** When you tab through a form, Acrobat sometimes reports a focus on the whole document before the field. NVDA refuses the document if the focus is already in that window and the document names something inside it (`adobeAcrobat.py` 259 to 270). Otherwise, or if the question fails, it takes the document without the focused-state test, since that is what the class above it says (line 238). The same trust covers any message Acrobat shows in place of a document, which fills the window (335 to 340). As rules:

```toml
[[event-rules]]
id = "document-is-trusted"
backend = "msaa"
[event-rules.match]
kind = "focus"
window-class = ["AVL_AVView", "FoxitDocWnd"]
any-of = [
  { role = "document" },
  { role = "page", states = "read-only" },
  { is-window-content = true },
]
[event-rules.action]
event = "trust-focus"

[[event-rules]]
id = "document-before-its-field"
backend = "msaa"
[event-rules.match]
kind = "focus"
window-class = ["AVL_AVView", "FoxitDocWnd"]
focus-inside = true
in-current-focus-window = true
any-of = [
  { role = "document" },
  { role = "page", states = "read-only" },
]
[event-rules.action]
event = "refuse"
```

Qt cannot share `focus-inside`. NVDA says that Qt "doesn't do accFocus properly" and looks through the children itself (`qt.py` 13), which is the `child` fact.

**A window inside a dialog.** Office's older dialogs, such as Word's Font, report a focus on an item of the dialog while the keyboard is in a real edit field in a window inside it. NVDA puts that field in the item's place before the repeat and focused-state tests (`IAccessibleHandler/__init__.py` 603 to 609, `msOffice.py` 65 to 84). It does so only for a window's content and for object 21, Office's clipboard (`IAccessible/__init__.py` 669 to 673), hence the `object-id`. A refusal would lose the item's name, and a redirect at the event's turn comes after the repeat test.

```toml
[[event-rules]]
id = "office-dialog-field"
backend = "msaa"
[event-rules.match]
kind = "focus"
window-class.prefix = "bosa_sdm"
object-id = [-4, 21]
states = "focused"
[event-rules.action]
event = "use-inner-window"
```

- The content of the window with the keyboard focus takes the control's place if that window lies inside this one and its own class does not match the rule. Otherwise the action does nothing.
- **The event is judged before the swap.** A `refuse` that names only what the event carries sees the event's own control, once, and is not judged again on the field. So `sdm-child-windows-are-not-focused`, which drops the focus the field's own window reports (`IAccessibleHandler/__init__.py` 707 to 720), cannot refuse the field that was swapped in.
- **The field is judged after it.** Its ids are its own window's, with object -4 and child 0. The repeat test and every other rule take them. It passes the focused-state test, because the item said that it is focused.
- **A list there, one of whose items has the focus, refuses the focus,** where the event is on child 0, or is on a window's content and the window inside is a list view, as in NVDA. It makes the item an object of the dialog's own window (`IAccessibleHandler/__init__.py` 747 to 758), and refuses a focus there while the keyboard is in another window (`msOffice.py` 21 to 26). The item is said from the list's own event. A list with no such item takes the place itself.
- **A window of another program** does not take the place, since the control's own reader would read it. NVDA does not test that.
- **Name and shortcut** are the replaced control's, as if the application had given them.
- **Containers** are the content of the window the item is in, which is the dialog, and then the dialog's own containers. The item's own parent is not asked, since MSAA's answer there is wrong (`msOffice.py` 38 to 48). The item is not announced as a container.
- Finding the window costs no call into the application; reading its content costs one read, only for these focuses.
- *Differences from NVDA.* It swaps for every event of the focused item, so a new name, value or state told of the item is spoken as the field's; here it is not spoken, and only what the field's window reports is. A field whose own window later reports a new name is said by that name here, and NVDA keeps the dialog's label ([the parity entry](../parity/focus-announcement.md), "The name of the field in an Office dialog"). From Word 2010 on the spelling field keeps its own name there (`winword.py` 525) and gets the dialog's label here. In object navigation the field is the item's child there, and here it is not.

**wxWidgets' web views need an action, not a refusal.** Such a control is a container around a web page, named "wxWebView". NVDA says nothing for the container. If it holds Edge's WebView2, NVDA waits until the page's own window exists, then sets the focus on the container again, so that it passes to the page and the page is read (`wx.py` 23 to 70).

- *Without it,* you would hear the container announced, and the focus can stay there with the page unread if the page's window was not ready.
- *With only a `silent` rule,* you would hear nothing at all in that case, which is worse.
- *With it,* you hear the page.

For an Internet Explorer view NVDA sets the focus to that view's window at once.

The simplest owner is Core: one behaviour, "a container that passes its focus to the web page inside it", for both kinds of view, named by a built-in rule. It waits for the page's window without polling and gives up at the next focus. A hook would need two abilities no module has, setting the focus and waiting for a window. It belongs to the browse documents phase. The wait is a new lifecycle, so it gets its short design there.

Kindle's own refusal matches on the `attributes` of the current focus, which Core holds.

## How rules combine

- **Different properties add up.** Two rules that match one control and change its role and its name both apply. So do two that name different states or different behaviours. Only the same property, the same state or the same behaviour is a conflict, and the order below decides it. A rule can so win one of its changes and lose another. The two `editable-text` behaviours count as one, so a rule that removes either leaves no editable text.
- **A behaviour that another needs stays,** though a rule removes it, as in NVDA a class that a module leaves out is still the base of another.
- **A control keeps its behaviours** from when Core reads it whole, as it becomes the focus or is entered, until the next such read. A changed name can make a rule's `set` apply or not, but not its `add-behaviours`: NVDA chooses a control's classes once, as it makes the object.
- **`set`, `clear` and `transform` of one text** work in the order of the rules, lowest layer first, each on what the one before it left (Dickson, 2026-12-28). So a later `transform` tidies the name an earlier rule gave, and an earlier one never alters what a later `set` gives: a built-in rule that removes every `&` leaves alone the name an installed extension gives. Matches and copies still see the raw text.
- Core chooses a control's behaviours from the raw facts, then applies the rules that add or remove behaviours, then its own overrides, then the other control actions. `behaviours.rs` has this order.
- Layers, lowest first: built-in any-application, built-in for the application, installed any-application, then the installed extension for the application or the developer folder. Whether installed extensions may write any-application rules is open ([the roadmap](../roadmap/extension-host.md)). A higher layer wins a property. Of two control rules in a module the later wins. This differs from NVDA, which gives global plugins the last word over application modules (`NVDAObjects/__init__.py`, the plugin loop after the application module): here the more specific module wins. So does the class that a window rule gives, of two rules at one step. Event rules and the choice of backend do not go by order, and only rules of one kind can conflict. Two modules of one layer go in order of the extension's id, then the module's folder name, and the later wins; the focus report names both. No test lists the pairs among the built-in rules: this order decides each, and such a list would grow with every rule (Claude, 2026-12-30).
- An installed rule never applies to Verbatim's own windows and menu ([the extension system](extensions.md), "An installed extension").
- `refuse` from any layer stands, and beats `allow-any-source`, `trust-focus` and `allow-repeat`. `silent` beats `silent-in-speech`.
- **The choice of backend ignores layers.** Any matching `read-with = "uia"` wins; otherwise any matching `"msaa"`; otherwise the window is asked. The result is the same as NVDA's (`UIAHandler/__init__.py` 1206 to 1241): an extension cannot force MSAA on a class listed as good.
- **The relatives of all controls in one read are asked for in one request.** So a list of forty rows costs one more request, not forty. Each request to an outpost costs 1 to 1.5 ms by an old figure.

## When the rules change while Verbatim runs

Rules are reloaded while Verbatim runs, and Core and the readers change over at different times. A focus judged by both sides under different rules could be refused by both and never spoken. So every change of the rules is a new **generation**, from the first build on (Dickson, 2026-12-28).

- Core alone reads the files, on a thread of its own at a reload since a disk may not answer, and owns every generation. A reload begins one only if the running rules differ, as one job of Core's queue, so no job sees its rules change under it. It sends the readers only what they must judge before Core sees anything. A reader holds a labelled copy, and "which generation I used" is the event's own fact, so no fact has two owners.
- An event names the generation its reader used, and Core judges that event's refusals by it.
- Core keeps an old generation until the listener says every check begun under it has ended and its hook thread has taken the new refusals. As a listener that replaces another is given its first rules, Core drops all but the newest. A hung application's check can hold one longer, which costs only memory.
- A control rule, a `redirect-focus`, a `silent` and a `silent-in-speech`, judged at an event's turn or when a control is read, use the generation in force then.
- Core judges the window of an event by the event's own generation, and a window no event brought, or a control as it is read, by the one in force (Claude, 2026-12-29).
- **Whose rules.** The listener, each outpost and Core judge a window by the rules for the program that owns it, whichever process serves or reads it: a console by its client's, not its console host's, and a child window of another program inside an application by that program's, as NVDA asks the module of the window's own process (`UIAHandler/__init__.py`, `_isUIAWindowHelper`) (Claude, 2026-12-29). So every reader is sent the same rules on windows, each with its programs, and is told of none that they are its own. An element told of with no owner named is judged by the rules for every program alone.
- **The owner's name** is read with the window, and Core takes it from what named the window, by which the reader judged it too; it keeps no record of names, since the two could differ (Claude, 2026-12-29). A reader reads each program once in an answer, and begins with what it knows: an outpost its own program, whose name it reads as it takes hold of it, and which has the rules for every program alone where its image cannot be read; an event's check the event's program; and a run on a kept element the program that the element's window is of. So the rules add a read only for a window of another program, which an answer that places the window reads anyway; an event that a refusal ends after the walk has read it for the rules alone.
- An outpost's read that is running as the rules change ends under the generation it began with (Dickson, 2026-12-28).

**What is sent** (Dickson, 2026-12-29), already parsed and checked, each rule with its module and id, for the log. The types are `crates/deterministic/verbatim-rule-types`'. A type with a checked constructor decodes through it; what no type says, such as that a rule's facts suit its backend, only the parser checks. An `EarlyRefusal` holds only facts the listener has:

```rust
struct WindowRules   { generation: RulesGeneration, rules: Vec<ForPrograms<WindowRule>> }
struct ListenerRules { windows: Arc<WindowRules>, refusals: Vec<ForPrograms<EarlyRefusal>> }
struct Named<R>       { module: ModuleName, id: RuleId, rule: R }
struct ForPrograms<R> { programs: Applications, rule: Named<R> }
```

- *Core to the listener:* `ListenerRules`, every window rule and the early refusals: the built-in `refuse` rules judged before Core is told of an event ("When each rule is judged"). A listener that has not started, a replaced one included, has a type of message of its own, `ToUnstartedListener`, with `Rules` and `Recording` alone, so that it cannot listen before it has rules. `ToListener::Rules` brings them at each reload.
- *Core to an outpost:* `WindowRules`, the same as the listener's. It goes in the `Assignment` that gives the outpost its program, and as `ToAssignedOutpost::Rules` at each reload. An outpost with no program holds no rules.
- *The listener to Core:* `Event { rules: RulesGeneration, tell }`, the generation each event was judged by; `RulesInUse { newest, oldest }`, the generation it now uses and the oldest that an unfinished check or its hook thread still uses, when either changes, but not for its first rules, which Core chose; and each window it names carries the program that owns it, with its name, by which Core judges it.
- *An outpost to Core:* nothing. A pipe keeps order, so whatever Core asks an outpost after its `Rules` is read under them.

Everything else stays in Core: names, roles, states, silence, and every other judgement of a focus.

**When a reload is over.** Once the new generation is in force in Core, every outpost that has a program was written it, and the listener says it uses it or has ended. Core waits for the listener alone, whose silence it bounds already by ending one that does not answer. It waits for no outpost, so a hung application delays no reload. Where the rules do not differ, or no listener runs, the reload is over at once. A second reload while one is under way is refused, and nothing is said of it.

**After a change** Core reads the focus again each time the listener says its use of generations changed, which covers a window that reports a focus by both APIs, one on each side of the change, and both refused. That is once as the listener takes the new rules, and once as the last user of older ones is done, its hook thread among them: an application that a check waited for may have been hung at the first read. The hook thread takes new refusals between two events, once those its queue holds are heard, so a flood that keeps the queue full delays those refusals alone: the reload and its words do not wait, and each event names the rules that judged it. It is the queued job that already runs after a listener is replaced (`retake`): it goes behind any focus already waiting, gives way to one told during its read, and is silent if the focus is the committed one. So a focus that moved meanwhile, and is committed before the read or told during it, is spoken once. It is made during Core's start too, whose own read is left out once a focus is committed.

**What the reload came to is said by that same job,** after the focus it finds. Queued apart, the message would run first, and the focus would cut it off.

**Limits.** Where a reload changes which API reads the window: a focus whose two events fall on each side of the change, in an application that hangs just then with no check of an older generation in it, is unspoken until the next focus; and a control accepted from both APIs, or in focus as its window's API changes, can be spoken twice. After any change of the rules, as after a listener is replaced: a control the read found is spoken again when its own event comes before it is committed ([parity](../parity/focus-events.md), "A focus told again on the object Core read itself"); and where the program reports another element as focused than the one committed, as the Start menu's search does, that element is spoken. An MSAA object that gives nothing to tell it by, reached as the focused child of another, cannot be known as the committed one, so each of the two reads speaks it, the second after what is said of the reload, which it can cut off.

**Why not change over only when neither side has an event in flight:** each application's events are checked on its own worker, so one hung application would delay the change without end, and stopping the listener to make a gap would lose events.

## What stops this becoming a programming language

- One matcher, and changes to one control only. No variables, arithmetic, counters, order of events, comparison of two facts, joining of two texts, or reference to another rule. A rule cannot ask for a Verbatim setting, the keys held down or a window's style bits.
- At most three steps to a relative (`ancestor` and `child` count as one each), in a match and in an action alike. Each step may cost a call into the program, made only where a rule needs it, and is one of the 16 steps a request holds; rules that go the same way share it. Three is what NVDA's corrections need, in `qt-client-with-one-widget` (Dickson, 2026-12-25).
- At most three of `not` and `any-of` inside each other (Dickson, 2026-12-25). That is the most that NVDA's corrections use, in `qt-application-focus-proves-nothing`; seven more use two. Without a limit a match could become any formula, and after 1.0 a limit could not be added. `all-of` is not counted, since it adds no alternative. It stays because it alone says that one text contains two words, or that two lists of `any-of` both hold.
- No action stops a fact from being read (Dickson, 2026-12-25). What NVDA avoids for a faulty program is a single call, left out by the code that makes it, with a test of the program's version. A fact left unread would look blank to another rule, and the facts sent with an event are asked for before the program is known.
- A new form or fact needs two unrelated users in living programs, or one where no hook can do it because it happens before the focus is accepted (moments 1 to 3 of "When each rule is judged"). Everything else is a hook, or Core's.
- Refused by that rule: UI Automation's item status as a text to test or copy (Quick Settings' buttons), and an action that cuts a text (Control Panel's links). Each has one user, whose hook is in [`hooks.tsv`](../porting/rules/hooks.tsv). What was refused of the extension system as a whole, `supports = "table"` in documents among it, is in [its own list](extensions.md#refused-for-good).
- Allowed, and built once a rule needs it: `application-version` in a rule with `read-class-as` ([the extension host](../roadmap/extension-host.md)), and the relatives at a place, such as `parent`, before a focus is accepted ([rules-only extensions](../roadmap/rules-only-extensions.md)).
- Choosing an interface by a user's setting is Core's: Word's documents, Excel's cells and Chromium's pages, where NVDA also weighs the version, the package, the user the program runs as, and whether its helper got in (`UIAHandler/__init__.py` 298 to 345, 1290 to 1345).

## Rules in documents

- **In documents read through UI Automation,** such as Word's, rules on a control's own facts apply to the text, never one that needs a relative, `focus-inside`, or `supports` with `selection` or `table` (Claude, 2026-12-24). NVDA corrects every container there as it corrects a control (`NVDAObjects/UIA/__init__.py` 836 to 849). Without it, Word's unknown parts would be spoken as "unknown", and the lists of Edge and Chrome read this way would not say "read only".
- **In web pages,** and wherever a program shows web content, the work is split (Dickson, 2026-12-25). NVDA has all of it in its buffer (`virtualBuffers/gecko_ia2.py`, `_normalizeControlField`, 101 to 211; `NVDAObjects/IAccessible/chromium.py` 61 to 76; the page reader, `nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp`), where neither the control's classes nor an application module reach.
  - *Core's:* what the page's markup means, for the page's text and for the focus alike, so that one place decides what a switch is. That is the roles switch, article, region, figure and landmark, and a tree grid as a table; sort order, dragging, the type of pop-up, the current item, the placeholder, the level, the author's own name for a control, and the roles of details; clickable, a long description, and a link within the page; the tables' numbers and headers, a header cell never being its own header, and the numbers that the page's author gives (`aria-rowindex` and the like) only spoken, while moves in a table use the browser's own, or table commands fail in Google Docs (`gecko_ia2.cpp`, 991 to 1010); which elements are in the document; where a description came from, which Firefox does not say, so that a description equal to the attribute `description` is the author's `aria-description`, and without this it is not read in a page's text, or every title is (`gecko_ia2.py`, 78 to 95); and how the browser is asked.
  - *Built-in rules:* what a browser reports wrongly. In both browsers, a text that only looks like an edit field, a link that cannot be activated, and a block quote known by its tag. In Chromium, a toggle button that is checkable, and the tag `figure` reported as a grouping. In Firefox, an ARIA grid that is editable.
  - The form by which a rule says that it applies to a page's text is an addition to the format, brought to Dickson with browse mode's design.
- **Whether an installed extension's rules also reach a web page's text** is decided with browse mode, before 1.0, since turning it on or off later would change what installed files say.

NVDA's classes, which serve the focus, and its buffer test some of these differently, and matching NVDA keeps both tests:

- *Region:* the buffer asks for the role landmark or section and no name; the class for a name and no role. So a region without a name is "region" as you read the page, and not when the focus enters it.
- *Figure:* the buffer asks for the role grouping and the page's role `figure`; the class for the page's role alone, and in Chromium also for a grouping with the tag `figure`.
- *Block quote:* the buffer asks for the tag alone; the class also for the role section.
- *A text that only looks like an edit field:* the buffer makes it plain text in both browsers; the class only in Firefox.
- *The same in both:* article, switch, and a tree grid as a table (`gecko_ia2.cpp`, 613 to 619).
- *Only in the classes:* a layout table, a grid cell that can take the focus, Google's editable mark, a page list as read-only, and no address for a document.

## How the format grows

The files that a new fact or action touches are in [What each kind of change touches](../porting/changes.md#a-fact-that-a-rule-can-name).

Until 1.0 a name may still change, and built-in files change with it (Dickson, 2026-12-24). After 1.0 a new fact, action, kind or name only adds. These, which NVDA's corrections need, can all be added later, since a file that used one today is refused:

- *`read-text-with`,* with the text phase, for built-in and installed rules alike, since how a control's text is read is what an extension most needs to correct (Dickson, 2026-12-30). An installed rule has every value, for the applications its extension names. A rule may be wrong about a control, so a reader checks what it gets back, a failure leaves the control's other properties, and the log names the rule. Its values name the readers Verbatim will have: `accessibility` (the interface's own text), `name-and-value` (the control's name and value as its text), and `screen` (text as drawn). Edit, rich edit and Scintilla controls are known by `window-class`, which `read-class-as` already corrects, so they need no value, but for one: Scintilla with positions past 2 GB, which a built-in module sets for Notepad++, since its class does not tell which messages it takes.
- *Sentence navigation* as one key with `yes` or `never`, with the caret keys of [Office's second set](../roadmap/office-second-set.md); the behaviours `terminal` and `live-text`, with their phases.
- *Facts:* a window's title, by what Windows keeps and never by asking the program; a list whose items hold no text.
- *Event kinds:* a document's page change, a changed layout, a changed "controller for", and drag and drop.
- *Two event kinds for `refuse` alone,* `caret-move` and `caret-show`, with [Word's module](../roadmap/office-word-outlook.md). Chinese input methods send Word a flood of old caret events, which would have the line read again and again. For these kinds `current-focus` means the focus that the caret event would go to, the last one queued, as in NVDA (`IAccessibleHandler/__init__.py` 635), and can name a control read through UI Automation. The cost is one lookup for each caret event; a wrong rule can silence the caret in its own program. Until then Core keeps the test itself.
- *`set.role-text`,* a role in words, in a rule and in `on-node`, with [PowerPoint's module](../roadmap/office-excel.md): "10-point star" where the role alone would say "shape" (`powerpnt.py` 969).
- *Words for `clear`:* the keyboard shortcut and the header texts of a row. *`set.level` from an attribute.*
- *Where a parent or children are read from,* `own-window` or `parent-window`.

**What freezes at 1.0,** because changing it would change what a loading file means:

- *How roles and states are read.* A matcher sees Verbatim's name for what the application said. The table from each interface's roles, states and control types to those names, and the repairs the readers make before a rule sees them, stay as they are. A new name is given only to what was `unknown`.
- *The order of rules:* layers, then the later rule; different properties adding up; `refuse` beating `allow-any-source`; and `uia` winning in any layer.
- *What each behaviour does,* such as the keys of `value-after-keys` and the one second of `spoken-when-shown`. A different one gets a new name.
- *What each action lifts or skips.* A new test in Core of where an event comes from is not lifted by the `allow-any-source` of an older file.
- *Which facts a rule may name* at each moment and for each event kind. They may grow and never shrink. When a fact is asked is not frozen.
- *The settled meanings of this page:* missing and failed facts, the numbering of ids, the tree relatives walk, parent classes, the one limit of 1,000 controls, which children `child-count` counts, which child is active, how far `redirect-focus` looks for an ancestor, and what a copy of a missing text does.

**A file that needs a newer Verbatim** says so by the `api` in its package's `manifest.toml`: there is one version for the calls and the rules, so adding a fact raises it. Verbatim reads that line first and refuses the package with "needs Verbatim's extension API 1.1 or later", before it looks at a rule. The keys `id`, `name`, `version` and `api` of the manifest therefore never change. A file in the developer folder has no manifest. There an unknown word is refused by name, and the message adds that a newer Verbatim may know it.

## Limits

- **A misspelt text loads without a word,** wherever only the program knows the right one: the program's own name, a window's class, an automation id, a UI Automation class name, a framework, an attribute, an activity, or any other text. None can be checked, since the program may not be installed. The focus report shows them as Verbatim sees them. The same for two children where one is meant ("Matchers").
- **A rule in [the rules for NVDA's corrections](../porting/rules/readme.md) has not met its application:** it was written from NVDA's source. Nor has one that ships with "Unverified" in its comment.
- **A version can be another program's.** It is asked by the window's handle, so if the window closes and its handle goes to another program before the read, that program's version is kept for the first until it exits; of the built-in rules only `object-tree-level` could meet it.
- **Some corrections fit awkwardly.** Refusing a focus takes five facts beyond the object's own, and Office's dialogs an action with one user.
- **A wrong built-in `refuse` cannot be undone by an extension.** It needs an update.
