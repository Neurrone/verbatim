# Rules

A **correction** makes up for something an application reports wrongly. A **rule** is a correction written as text. Verbatim applies it itself, running none of the author's code.

## One correction

At the desktop, Windows can focus a nameless background window. Without a correction, you hear "pane"; NVDA says nothing. As a rule:

```toml
[[event-rules]]
id = "desktop-background-is-silent"
backend = "msaa"
[event-rules.match]
kind = ["focus", "foreground"]
window-class = "WorkerW"
role = "pane"
name.missing = true
[event-rules.action]
event = "silent"
```

Leave out the announcement of a nameless pane in a `WorkerW` window. A **window class** is a program's name for a type of window.

`backend` says which of Windows' two accessibility interfaces the rule is about. Only `msaa`, the older one, can say that a control has no name. The newer, `uia`, gives an empty name.

## The file

Rules live in [`module.toml`](manifests.md), in TOML. At the top:

- `applications`: a list of program names without their file's last ending, such as `.exe`, `.bin` or `.tmp`, or `"any"`. A name that still ends in `.exe` or `.bin` without its last ending, such as that of `setup.exe.tmp`, cannot be written.
- `sleep-mode`, optional: Verbatim stays silent in those programs.
- `typing-echo`, optional: typed keys are spoken outside edit fields too.

Each rule starts with a heading that says what it is about:

- `[[window-rules]]`: a window.
- `[[event-rules]]`: an event, such as a focus.
- `[[control-rules]]`: a control.

It has:

- `id`: its name, once in the file.
- `match`: the facts that must all be true.
- `action`: what to do.
- `backend`, optional: `uia` or `msaa`. Left out, the rule covers both, and uses only facts both have. A window rule never has it.

Write `id` and `backend` directly below the heading, then the match, then the action, as in `[control-rules.match]` and `[control-rules.action]`. TOML takes every line below one of these as part of it.

Verbatim reads TOML 1.1, so you may spread an inline table, `{ ... }`, over several lines, with a comma after its last entry. An editor or tool that knows only TOML 1.0 reports such a file as an error, though Verbatim loads it.

## Matching

[Matchers](matchers.md) lists every fact.

About a window: its class, its parent's and top-level window's classes, its control id (a number the program gives it), and versions of the program and Windows.

About a control: `role`, `states`, `name`, `value` and `description`, `is-window-content`, true for the control that fills its window, and `child-count`, exactly how many children it has. `uia` adds others, such as `automation-id` (the developer's name for it) and `framework` (the toolkit the program is built with). `msaa` adds `attributes`, from web browsers.

About an event: `kind`, such as `focus` or `name-change`. An event rule must write it; `"any"` means every kind in version 1.0 of the format, and then the rule may name only facts that every kind has.

A fact can be tested in these ways:

- Equal: `role = "pane"`.
- Any of several: `role = ["cell", "row-header"]`.
- Part of a text: `name.prefix = "Search"` for its start, `name.contains` for anywhere, `name.has-word` for a whole word. A `*` in a text is only a star.
- A number: `window-control-id.at-least = 10`, `window-control-id.below = 20`. Each takes one number.
- A program's version, a text, only with these two: `application-version.at-least = "16"`.
- `states` and `supports` can hold several at once, so a list must say which it means: `states.all-of = ["focused", "selected"]`, or `states.any-of`. One state alone is `states = "focused"`.
- Nothing to say: `name.blank = true`, for a name that is absent, empty or only spaces. `name.missing = true`, in MSAA, is for one absent, only spaces, or whose one reading failed; an empty name is not missing.
- `not` stands before one fact: `not.role = "list"`, `not.parent.name = "Tools"`. For several, `not.any-of = [{ ... }, { ... }]` says that none may be true, and `not.all-of` that they may not all be. The same after a path: `not.parent.any-of`.
- For "no child is a button", write `not.child.role = "button"`. `child.not` is refused, and so is a `child.all-of` or `child.any-of` that a `not` alone can satisfy. For a list item that is not selected, write `child.all-of = [{ role = "list-item" }, { not.states = "selected" }]`.
- `any-of` and `all-of` combine whole groups of facts. At most three of `not` and `any-of` may stand inside each other.
- `parent`, `previous`, `next`, `first-child`, `last-child`, `ancestor` and `child` describe a nearby control, as in `parent.role = "list"`. The rule must also say directly which controls it is about, as by `role`; a window's class is not enough. A rule on a focus may name `ancestor` without it, unless it is a `redirect-focus` ([nearby controls](matchers.md#nearby-controls)).
- Five facts, such as `is-current-focus`, describe an MSAA focus before it is accepted.

If a control no longer answers, no test of it matches, so a `not` does.

With `applications = "any"`, every rule must name a class, framework, automation id or notification's `activity`.

**Rules see what the application said, before any correction.** If Verbatim says "edit" because another rule changed it, matching `editable-text` fails. The focus report shows both. The one exception is window classes, which rules see after `read-class-as`.

## Actions

**On a window, one of:**

- `read-with`: which interface reads it.
- `read-class-as`: treat its class as another, `"Edit"`, or as part of its own name. Windows Forms calls an edit field `WindowsForms10.EDIT.app.0`; `{ after = ".", before = ".app." }` gives `EDIT`. If a mark is absent, nothing changes.

**On an event, one word,** as in `event = "refuse"`:

- `refuse`: it never happened.
- `silent`, only when the focus moves: it moves, and new containers are announced, but not the control itself. `silent-in-speech` still shows it in braille.
- `allow-any-source`: take it although Verbatim would leave it out for where it comes from, such as a program not in front.
- `trust-focus`: skip checking that the control says it is focused.
- `allow-repeat`: the same control reported again is never a repeat.

Or, in place of `event` and only when the focus moves, so with `kind` as `focus`, `foreground` (a window comes to the front) or `menu-start` (a menu opens, only with `backend = "msaa"`):

- `redirect-focus`: the focus goes to the control at a path, such as `"active-child"`, the child focused or selected, `"first-child"`, `"next"` or `"ancestor"`. An ancestor or child is the one your match found, so its conditions stand there: `ancestor.role = "menu"`. The rule must also say directly which controls it is about, as by `role`. UI Automation does not tell which child has the focus, so there `"active-child"` is the child it says is selected, or else the first of up to 1,000 children that is focused or selected. If there is no such control, the focus stays. A `silent` for the control it goes to names the same `kind`.

**On a control, one or more:**

- `set.name`, `set.value`, `set.description`: to a text; to `{ message = "taskbar" }`, a text you supply in each language; or to another fact, as in `{ from = "automation-id" }`. `{ from = "previous.name" }` takes it from a neighbour.
- `set.role`, `set.level`.
- `set.announced-as-container`: whether you hear it when the focus enters it.
- `set.presentation`: `"layout"`, which is skipped, or `"content"`.
- `clear`: empty its `name`, `value`, `description` or `position` ("2 of 5"), one or a list, and nothing else.
- `transform`: tidy a text. `transform.name = "strip-ampersand"` removes every ampersand.
- `add-states`, `remove-states`.
- `add-behaviours`, `remove-behaviours`: something Verbatim does for a type of control, such as `dialog`: reading its text as you enter. A new role brings none and takes none away. So if you change a role that one of Verbatim's own rules had changed too, also remove the behaviours that came with it.

Roles and states have the names theme files use. [The design of the rules](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md) has the lists of names and behaviours, and says exactly when each rule is judged.

## A worked file: File Explorer

```toml
applications = ["explorer"]

# Read these windows through UI Automation.
[[window-rules]]
id = "frame-window-uses-uia"
[window-rules.match]
window-class = "ApplicationFrameWindow"
[window-rules.action]
read-with = "uia"

# The pane around the search box also reports a focus.
[[event-rules]]
id = "search-pane-repeats-the-box"
backend = "msaa"
[event-rules.match]
kind = "focus"
window-class = ["Search Box", "UniversalSearchBand"]
role = "pane"
[event-rules.action]
event = "refuse"

# Context menus have untrustworthy names.
# Their parent, or their window's, is the desktop, which has none.
[[control-rules]]
id = "context-menu-has-no-name"
[control-rules.match]
window-class = "#32768"
role = ["menu", "window"]
parent.parent.missing = true
[control-rules.action]
clear = "name"

# The Start button says that it is a list, and selected.
[[control-rules]]
id = "start-is-a-button"
backend = "msaa"
[control-rules.match]
window-class = "Start"
role = ["list", "button"]
[control-rules.action]
set.role = "button"
remove-states = "selected"
```

## A correction for every program

This needs its own file. Whether installed extensions may have such rules is not decided yet; Verbatim's own modules do. A text view in WPF reports changes every second.

```toml
applications = "any"

[[event-rules]]
id = "wpf-text-view-floods"
backend = "uia"
[event-rules.match]
kind = ["name-change", "state-change"]
uia-class-name = "WpfTextView"
[event-rules.action]
event = "refuse"
```

## What to expect

- **One mistake refuses the whole file,** by name; an earlier version keeps running. A misspelt name that only the program knows cannot be caught: its own, a window's class, an automation id, a UI Automation class name, an attribute. The focus report shows the right ones.
- **One rule may make several changes to one control,** all or none. Changes by several rules add up; on the same property, installed beats built-in, an application's beats `"any"`, then the later wins. A `refuse` from anywhere stands.
- **`kind` is always written,** so forgetting it cannot silence everything.
- **Names may change until version 1.0,** and Verbatim's own files change with them. After it, working files keep working.
- **Installed rules never change Verbatim's own windows,** so none can silence the dialog where you turn an extension off.
- **The focus report shows where each property came from.** It gives what the application said, for example `role = "dialog"`, and on the line after what each rule made of it: `# role: editable-text, set by notepad/goto-line-is-edit`.
