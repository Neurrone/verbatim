# Verbatim's extension system: one proposal

A proposal by Claude, 2026-12-24, on branch `docs/review-findings`, checked against the repository at eb5930d51 and section 4 again at b87c7ce81, and revised after two independent reviews (`extension-fable.md`, then `extension-review.md` and `extension-review-2.md`), Dickson's answers of the same day, which are marked as his, and the measurement of a call into a guest (`crossing.md`). It would replace the older extension documents once Dickson has ruled (`landing.md`). No extension code exists. Times and sizes are estimates unless marked measured.

## 1. The proposal in short

- **Most corrections are data.** A rule says "for a control like this, do that". Verbatim applies it itself and no extension code runs.
- **Code runs only where a rule cannot say it.** It is a sandboxed WebAssembly (Wasm) component in a separate process, and Core judges everything it asks for.
- **The API starts small and grows by adding functions,** never by changing a type an extension already uses.
- **Open decisions are in section 16.** The first are the changes to the approved rule file format (`rule-format.md` shows it by itself), five additions to what Core asks, one clause in ADR 0007, and whether rules reach the text of a document.

### Terms

- **Extension:** what a user installs, one `.vext` file. It holds one or more **modules**.
- **Built-in:** a module that ships with Verbatim.
- **Rule:** a matcher and an action, written in a module's `module.toml`.
- **Guest:** a module's compiled code. A **hook** is a function in it that Core calls.
- **Host:** the contained process that runs guests. An **instance** is one running copy of a module.
- **Reader:** the listener, which hears events, or an outpost, which reads one application.
- **Crossing:** a message to another process and its answer. Between Core and a host it takes about a tenth of a millisecond (measured, section 11).
- **Common reads:** what Core asks about every focus, ancestor and caret, whatever the application. Dickson approved the list on 2026-12-24 (`docs/roadmap/skeleton.md`).
- **Any-application module** (new term): one whose rules match a framework or control class in every program.
- **Refuse:** the event never happened. For a focus, it never becomes the focus.
- **Silent:** the focus moves, but Verbatim leaves out the control's own announcement, in speech and braille or in speech alone (section 4).
- **Backend:** one of Windows' two accessibility interfaces, `uia` (UI Automation) or `msaa`.

## 2. Goals, and where the line lies

The goals: an author can do what NVDA's application modules and most add-ons do, and cannot take speech down; a user can always get speech back, and is told which extension failed; an extension not installed costs nothing; built-ins use the interface third parties use, which proves it; and a module built today keeps working when Verbatim grows.

**Core's:** reading or presenting a kind of control or a Windows interface, whichever program hosts it; everything on the hot path (keys, caret, typed echo, taking in events, speaking them, the speech pipeline); and any state other features read.

**An extension's:** anything that exists because one application or UI framework reports something wrongly, wherever NVDA keeps it; a command an add-on could write; every synthesizer. The question to ask: if the application or framework were fixed, would this code go?

**On the border:**

- Where a correction needs a mechanism, Core has it under a neutral name and a rule names the controls. "A combo box whose value is its selected item" is Core's. "XAML's `LoopingSelector` is one" is a rule.
- NVDA's two patterns for wrapped class names, the 45 names in its class map that mean "this is really an Edit", and most entries in the lists that choose an API, are rules, since each names someone else's control. Standard Windows classes there stay Core's.

## 3. The parts, and who owns each fact

- **Core** owns the rules in force, which extensions are loaded, every instance's record, every handle given to a guest, the committed focus, the event queue, settings, and what is said. Only Core calls a hook.
- **The readers** hold a copy of the few rules they must apply before Core sees anything (section 4).
- **The host** owns a guest's memory. It decides nothing about speech.
- **One host per installed extension,** one for all built-ins, one for the developer folder.
- **A DLL** runs only inside its own extension's host. It is either a library a guest calls by passing bytes, or a whole synthesizer behind the C interface `verbatim_synth_v1`.

Core calls every hook and routes every read, because it alone knows the pending focus, keys and lock state, and which extension asked.

## 4. Rules

### A rule's parts

- `id`: its name, any text that is not empty, once in its file.
- `match`: the facts that must be true. An empty one is refused, since it would match everything.
- `action`: what Verbatim does. The action says what the rule is about: a window, an event or a control. A `match` naming a fact its action cannot use is refused, naming both.
- `backend`, optional: `uia` or `msaa`. Left out, the rule covers both, and may name only what both have (the shared facts and kinds below). A rule about a window never has a `backend`.

Leaving it out always means these two, whatever Verbatim adds later. A third interface, such as Java's, gets a name of its own, and only a rule that writes that name applies to it. So an existing file neither stops loading nor reaches controls its author never saw.

A module says where its rules apply with `applications = ["notepad"]`, or `applications = "any"`.

- A program name is the executable's, without its `.exe` or `.bin`, in any case of letters. LibreOffice, which runs as `soffice.bin`, is `soffice`. For a program that only hosts others, it is the name of the program it hosts (`wwahost`) or the one it works for (WebView2, a console window).
- In an any-application module every rule must directly name what makes it quick to find: its window's class (`window-class`, `raw-window-class` or `unwrapped-window-class`), its parent or top-level window's class, `uia-class-name`, `framework`, `automation-id` or `activity`. Any one is enough, by a whole name, `prefix` or `contains`. "Directly" means outside `not`, `missing` and any relative; inside an `any-of`, every entry must name one. Whole names are looked up in a table; the few rules with only a part of a name are tested one by one.

Until global modules arrive, a file has no key for its kind. Whether they need one, or `applications = "any"` with commands says it, is judged with the first of them.

### Matchers

- A text or number must be equal. Letters' case counts.
- A plain list means any of these. It is refused for `states`, `supports`, `missing` and `blank`, which can hold several at once: there an author writes `{ any-of = [...] }` or `{ all-of = [...] }`, or a single name. An empty list is refused.
- For a text: `prefix`, `contains` and `has-word`. `has-word = "dialog"` is for a text that is a list of words with single spaces between them, and matches one whole word. For a number or version: `at-least` and `below`. Each takes a list as above. Two of them in one table must both hold. There are no regular expressions.
- `missing`: a fact or relative that is not there. `blank`: a text with nothing to say. "Missing, empty and unreadable", below, has both.
- `any-of`, `all-of`, `not`, each holding matchers. `not` over several facts denies them together: it matches unless every one of them is true. To deny each, write `not = { any-of = [...] }`.
- A relative holding a matcher. `parent`, `previous`, `next`, `first-child` and `last-child` each name one control by its place. `ancestor` and `child` match if any one of them does. Relatives nest once, so at most two steps; `missing = "parent"` is a step.
- `current-focus`, holding a matcher on the control that has the focus now. It is not a step, and it holds no relative: a rule with one is refused.

**Relatives are what Verbatim's reader gives,** ported from NVDA's `parent`, `next`, `previous`, `firstChild`, `lastChild` and `children` (`relations.rs`):

- Each relative is read through whichever interface reads its own window, so a step can cross from one interface to the other.
- In UI Automation, single steps and `ancestor` use the raw view, and `child` the control view, as NVDA does. In MSAA a parent the application skips is put back, as NVDA does (`NVDAObjects/IAccessible/__init__.py` 1229 to 1261).
- The desktop is a control with no parent, so `parent = { missing = "parent" }` finds a control directly on it.
- Above the application's own process, a control is a window described by Windows without calling the other program: the role `pane`, its window's facts, its title as its name, and `focused` if it has its thread's keyboard focus. That is what Verbatim says of such windows today; `focused` is new.
- A matcher on a relative may use the shared facts and those of the rule's own `backend`. A relative read through the other interface has none of the latter, so a test of one does not match, and a `not` around it does. So a rule that denies such a fact can start to apply when a program changes the interface of that window; deny a shared fact instead where one serves.
- `missing = "child"` means that there is none in the view `child` uses, so in UI Automation none in the control view. `missing = "first-child"` asks the raw view, and the two can differ.
- `child` looks at the first 4,096 children, the most one request may walk, and ends at the first that matches. NVDA has no limit.
- A step that fails while the control itself answers finds no relative, as in NVDA.

**A matcher sees raw values,** as the application gave them, never what another rule made of them. So an author must not copy the role Verbatim speaks. The focus report shows both: "role: editable text, set by notepad/goto-line, raw: dialog". The exceptions are `window-class`, `parent-window-class` and `top-level-window-class`, which are seen after `read-class-as` ("Wrapped class names").

### Missing, empty and unreadable

These are three things, and a fact is only ever one of them.

- **Missing:** the control has none. `missing = "name"` matches.
- **Empty:** it gives a text of no characters. `name = ""` matches, and `missing` does not.
- **Unreadable:** the control no longer answers at all. Nothing matches, neither a value, `true`, `false`, `missing` nor `blank`. A `not` around such a test therefore matches.

`blank = "name"` is what most authors want: missing, empty, or only spaces, in either backend.

**When one call fails and the control otherwise answers,** no error code matters, a time-out included:

- *A text in MSAA* is missing, as are a null text and one of only spaces (`NVDAObjects/IAccessible/__init__.py` 973 to 984).
- *A text in UI Automation* is empty, as in NVDA (`UIA/__init__.py` 1883 to 1887).
- *The role* is `unknown`, and there are no states, patterns or attributes, as in NVDA.
- *A yes-or-no question,* such as `focus-inside`, matches neither `true` nor `false`. To make a failure count as "no", write `not = { focus-inside = true }`; to have it count as neither, `focus-inside = false`.

**What is never missing:** in UI Automation, a name, description, automation id, class name, framework or provider description. A rule that could be judged there and writes `missing` for one is refused, with the advice to write `blank`, or `backend = "msaa"`. `value` can be missing in both: in UI Automation that is a control with neither a value nor a range value.

An IAccessible2 attribute that is not there matches no test. There is no test for "there, whatever it holds": the one correction that needs it, LibreOffice's cells with a formula (`soffice.py` 296), is `on-node` code that reads the attribute. A test inside `attributes` can come later without breaking a file.

### What can be matched

"Free" means that Verbatim holds the fact by then whether or not a rule names it.

**A window, in any rule; Windows answers all of these without calling the application:**

- `window-class`, `parent-window-class`, `top-level-window-class`, all after `read-class-as`, and `raw-window-class`, always the real name;
- `control-id`, a number;
- `windows-version`: the build, a whole number, as in `{ at-least = 22000 }`;
- `application-version`: a text of numbers and dots, as in `{ at-least = "16.0.15000" }`, compared part by part as numbers, an absent part counting as 0. For a process with a package identity it is the package's version, for any other the `ProductVersion` text of its file. A program with neither has none, and matches no test. It is read once per process.

**A control, in both backends:**

- `role`, `states`, `name`, `value`, `description`: no further read for the focus and its ancestors when they are spoken, and for any control Core reads to speak it.
- `presentation`, `layout` or `content`: worked out from the raw facts.
- `is-window-content = true`: the control is what fills its window, not something inside. In MSAA it is the window's client object with child id 0; for an event, by the event's ids, and otherwise by the object's own identity, which is one more question, and matches neither `true` nor `false` if the object has none. In UI Automation it is an element with a window handle of its own, which is read with it.

**A control, with `backend = "uia"`, all read with the control:** `automation-id`, `uia-class-name`, `framework`, `provider-description`, `control-type`, and `supports` (the control patterns it offers) with `value` or `text`. `supports` with `selection` or `table` is read on demand.

**A control, with `backend = "msaa"`:** `attributes`, a table of IAccessible2's own attributes, never the page's HTML attributes, which a browser must not be asked for too early (ADR 0013). Each is tested as any text: `attributes = { tag = "blockquote" }`, `attributes = { xml-roles = { has-word = "treegrid" } }`. They are read with the focus, its ancestors and the caret's containers. For a focus not yet accepted they are one call more, made only when a rule needs them. Their names are open, so a misspelt one cannot be refused; the focus report lists the ones a control has.

**An event:** `kind`, always written at the top of the match; `"any"` covers every kind. With `backend = "uia"`, also `property` for a change and `activity` for a notification. With `backend = "msaa"`, also `object-id` and `child-id`.

- Ids are signed whole numbers, as Windows defines them, so -4 is a window's client object. An event Windows sends for a window itself, object 0 and child 0, is seen as -4, as in NVDA; for `destroy` the number is the real one. Ids are for numbers a program chooses and for ranges: `object-id = -4` together with `child-id = 0` is refused, since `is-window-content = true` says it.

**A focus, before it is accepted, with `backend = "msaa"`:** the facts under "Refusing a focus".

**A rule never causes a read of an event's control.** It is judged after Core's own tests have decided to read that control, and what the rule needs joins that read. If Core would not read it, nothing would be spoken, so the rule has nothing to do. So a rule naming the `role` and `states` of every changed list item costs nothing when you press Select All in a long list.

**What a read on demand may cost.** Relatives, `focus-inside`, `supports` with `selection` or `table`, and a text copied from a relative are asked for only once everything else in the rule matches. A rule that uses one must also directly say which controls it is about, by `role`, `states`, `name`, `value`, `presentation`, `control-type`, `automation-id`, `uia-class-name`, `is-window-content = true` or `attributes`. It is refused otherwise. A window's class or control id is not enough, since everything in the window shares it: a rule for Excel's sheet that named only a `child` would have read the children of every cell you arrow to.

- *Where it must stand:* in the same table as the read, or in one around it. An `any-of` standing there counts if every entry names one. What stands inside a `not` counts only for a read inside that same `not`.
- *One exception:* a rule on a focus, foreground or menu start may name `parent` or `ancestor` without it. There is one such control for each event, and its parents are few. Before the focus is accepted this is still a read; "Refusing a focus" gives its cost.

### Names

Roles and states have the names the theme files already use: Verbatim's own, in kebab case.

- *Roles that exist:* `window`, `dialog`, `pane`, `property-page`, `group`, `menu-bar`, `menu`, `menu-item`, `button`, `toggle-button`, `check-box`, `radio-button`, `combo-box`, `list`, `list-item`, `slider`, `spin-button`, `tab-control`, `tab`, `static-text`, `editable-text`, `link`, `tool-bar`, `status-bar`, `tree`, `tree-item`, `split-button`, `drop-down-button`, `menu-button`, `graphic`, `progress-bar`, `scroll-bar`, `table`, `row`, `cell`, `column-header`, `row-header`, `header`, `header-item`, `data-grid`, `data-item`, `calendar`, `tool-tip`, `title-bar`, `separator`, `document`, `application`, `alert`, `hotkey-field`, `thumb`, `terminal`, `ip-address`, `animation`, `clock`, `drop-list`, `dial`, `grip`, `indicator`, `border`, `whitespace`, `math`, `chart`, `diagram`, `column`, `character`, `sound`, `tree-view-button`, `drop-down-button-grid`, `help-balloon`, `caret`, `cursor`, `busy-indicator`, `unknown`.
- *Roles the skeleton adds,* the rest of NVDA's that a control can have: `heading`, `paragraph`, `block-quote`, `section`, `article`, `region`, `landmark`, `figure`, `caption`, `footnote`, `endnote`, `note`, `comment`, `suggestion`, `definition`, `marked-content`, `inserted-content`, `deleted-content`, `page`, `footer`, `form`, `frame`, `internal-frame`, `text-frame`, `embedded-object`, `icon`, `desktop-icon`, `image-map`, `canvas`, `shape`, `chart-element`, `video`, `audio`, `switch`, `label`, `box`, `panel`, `filler`, `line`, `ruler`, `viewport`, `layered-pane`, `root-pane`, `scroll-pane`, `split-pane`, `glass-pane`, `option-pane`, `desktop-pane`, `directory-pane`, `input-window`, `edit-bar`, `rich-edit`, `password-edit`, `date-editor`, `check-menu-item`, `radio-menu-item`, `tear-off-menu`, `color-chooser`, `file-chooser`, `font-chooser`, `table-body`, `table-footer`, `redundant-object`.
- *States:* `focused`, `focusable`, `selected`, `selectable`, `checked`, `mixed`, `disabled`, `read-only`, `expanded`, `collapsed`, `pressed`, `half-pressed`, `has-popup`, `offscreen`, `busy`, `protected`, `required`, `invalid-entry`, `checkable`, `multiline`, `visited`, `linked`, `invisible`.
- *States the skeleton adds:* `editable`, `modal`, `autocomplete`, `clickable`, `on`, `multi-selectable`, `indeterminate`, `draggable`, `dragging`, `drop-target`, `sorted`, `sorted-ascending`, `sorted-descending`, `has-long-description`, `has-details`, `has-formula`, `has-comment`, `has-note`, `obscured`, `cropped`, `overflowing`, `unlocked`, `pinned`, `iconified`, `defunct`, `internal-link`, `has-popup-dialog`, `has-popup-grid`, `has-popup-list`, `has-popup-tree`.
- *Control types and frameworks:* UI Automation's own names, such as `"ComboBox"` and `"WinForm"`.

*Behaviours.* Each is a feature of Core with a neutral name, for either backend, and one Core does not have yet is refused by name.

- `editable-text`: caret keys, with a changed selection spoken from the field's own caret events, and the sounds for suggestions. `editable-text-without-selection-events`: the same for a field that sends none, so the selection is compared after each selection key (Visual Studio, PowerPoint). A control has at most one of the two; adding one replaces the other.
- `dialog`: its text is read when it is entered. `tree-view-item`. `progress-bar`. `row-navigation`: moving by cell in a row.
- `value-from-selection`: the value is the selected item's name, spoken too when the selection changes. `value-after-list-selection`: the control keeps its own value, which is read again and spoken when an item of its drop-down list is selected, for a box that does not report the change. The list may be a window or a child of its own.
- `position-in-description`: a description such as "L2, 3 of 10" is taken as the level and position, and is not spoken as a description (Qt, iTunes).
- `spoken-when-shown`: announced when it appears, as a toast or a balloon tip is, if the user's setting for these is on. The same element appearing again within a second is not announced again, as NVDA does for toasts (`UIA/__init__.py` 2815 to 2834).
- `value-after-keys`: the value is spoken after a key that changed it, for a control that sends no event (Windows' calendar, Office's symbol table). The keys are the arrows, Home, End, Page Up, Page Down, Control+Home and Control+End: all of NVDA's for the calendar (`SysMonthCal32.py`). Its symbol table has only the arrows, Home and End, but a key that changes nothing says nothing.

### What each kind of event carries

These lists are closed, one per backend, and Core and the readers share them. A rule naming a kind its backend never sends is refused; with no `backend`, both must send it. One a version does not hear yet is refused too.

**MSAA:** every event carries the window's facts, `object-id`, `child-id`, and so `is-window-content`. Its kinds: `focus`, `foreground`, `menu-start` and `menu-end` (a popup's included), `alert`, `name-change`, `value-change`, `state-change`, `description-change`, `selection`, `selection-add`, `selection-remove`, `selection-within`, `show`, `hide`, `destroy`, `live-region-change`.

**UI Automation:** every event but `foreground` carries the window's facts, `role`, `control-type`, `name`, `uia-class-name`, `automation-id`, `framework`, `provider-description`, `is-window-content` and `supports` with `text`. Its kinds:

- `foreground`, which Windows tells of a window, whichever backend reads it: only the window's facts and `is-window-content`.
- `focus`, `menu-start`, `alert`, `window-open`, `tool-tip-open`, `live-region-change`, `text-change`, `selection-add`, `selection-remove`: nothing more.
- `selection`: also `states`.
- `notification`: also `activity`.
- `name-change`, with `property` `name`; `description-change`, `help-text`; `item-status-change`, `item-status`; `value-change`, `value` or `range-value`; `state-change`, `expand-state`, `toggle-state` or `is-enabled`. A `property` that none of the rule's kinds has, or a kind that has none of the rule's properties, is refused.

Caret, terminal and console events are Core's hot path and are not offered.

**Three of these facts are not in the common reads Dickson approved,** and go to him while the list is unbuilt: the UI Automation class name with a followed control's changes (WPF's and Visual Studio's text views); a window's control id (Media Player Classic, Outlook, Word's spelling field, Explorer, Poedit); and the class of a control's parent window (Explorer's address bar, Excel), which events already carry.

### Actions

**On a window, exactly one:**

- `read-with = "uia"` or `"msaa"`: which backend reads the window.
- `read-class-as`: the class every other rule and Core see in place of the real one. Its value is a fixed name, `"Edit"`, or a part of the real name, `{ after = ".", before = ".app." }`.

**On an event, exactly one:**

- `refuse`: the event never happened. No later part of Verbatim sees it and no hook runs. That is a difference from NVDA for a control that ignores an event itself, as WPF's text view does: there the application module's handler has already run. So a built-in `refuse` hides those events from an installed module. A refused focus never becomes the focus.
- `silent`, only for `focus`, `foreground` and `menu-start`: the focus moves, and what is announced above it, the new window and the containers entered, is still announced. The control's own announcement is left out, in speech and braille. Hooks still run.
- `silent-in-speech`, for the same kinds: as `silent`, but braille still shows the control. NVDA has both: a control that does nothing on focus, such as the Alt+Tab list (`IAccessible/__init__.py` 2482), and one that only leaves out the speech, such as a link control whose link is about to get the focus (2458).
- `accept`: the event is taken although Verbatim leaves out others like it because of where they come from. Its window is not in front, it has no window, the focus is in another program, or its kind is one Verbatim takes only from certain windows, as `show` is. It lifts all of these together, for any kind. For an MSAA event, a rule with it may name only what the event carries, since it is judged before any read. It does not lift what comes after: the focused-state test and the repeat test for a focus, and for `show` the test that it is about a window's content or an object the program numbers itself (`IAccessibleHandler/__init__.py` 898 to 908).
- `trust-focus`, only for the three kinds above: skip the check that the control or an ancestor has the focused state.
- `allow-repeat`, likewise: the same ids no longer make a focus on this control a repeat. NVDA needs this for Excel's cells, Word's spelling window and three Outlook controls, which report every move under the same ids. In MSAA the control is then judged as Core judges a list item by ADR 0004, once that check is built (the rewrite has only the test by ids today, and until then such a focus is never a repeat): the focus is a repeat only if no key came since and the control reads the same as what was spoken. So each move is heard, and a focus sent twice for one move is said once, where NVDA says it twice. In UI Automation it lifts the test by runtime id, and nothing takes its place.
- `use-inner-window`, only in built-in rules, for `focus` with `backend = "msaa"`: if the keyboard focus is in a window inside this control's, that window's content takes the control's place. See "A window inside a dialog". An installed file that uses it is refused: one toolkit needs it, and its meaning may still change.

For any other event `silent` would do what `refuse` does, so only `refuse` and `accept` are allowed there.

**On a control, one or more in one rule:**

- `set.name`, `set.value`, `set.description`: to a text, to one of the module's own messages, or to a copy (below).
- `set.role`, `set.presentation`: to one of the names above.
- `set.level`: to a whole number from 1, or a copy of `name` or `value`. A copied text that is not a whole number changes nothing.
- `set.announced-as-container`: `false` leaves the control out of what is announced when the focus enters it from outside, and `true` puts it in, whatever its role or presentation. Nothing else changes: object navigation still finds it, and a focus on it is spoken. A menu is never announced this way.
- `clear`: `name`, `value`, `description` or `position` ("2 of 5"), one or a list of all to clear.
- `transform.name`, `transform.value`, `transform.description`: `strip-ampersand` or `trim`. There is no word for direction marks, since Verbatim removes them from every name, value and description (`docs/parity/text.md`). It works on the raw text or, with `set` on the same property in the same rule, on what `set` gave. No other two changes to one property are allowed in a rule.
- `add-states`, `remove-states`, `add-behaviours`, `remove-behaviours`: one or a list of all.
- `redirect-focus`: `parent` or `active-child`. If there is none, the focus stays. The active child is found in this order:
  1. the child the control names when asked which one has the focus (MSAA only);
  2. the first child it names when asked what is selected;
  3. the first of its first 4,096 children, in order, that is focused or selected.

  A child named in the first two counts only if it is a child of the control and itself says that it is focused or selected. So HTML Help's index, whose first answer fails and whose second is right (`hh.py` 31 to 43), costs a few calls and not one for each keyword; and Qt, whose first answer is not to be trusted (`qt.py` 13 to 34), is found by the list.

**A text in the user's language** is `{ message = "taskbar" }`, a name in the module's own `locale/` folder. A rule cannot name one of Verbatim's messages, since each would become part of this contract. A plain text is spoken as written, whatever the language; a test refuses it in built-in modules.

**A copy** is `{ from = "automation-id" }`, another text of the same control: `name`, `value`, `description`, `automation-id`, `uia-class-name`, `framework` or `provider-description`. `{ from = "name", of = "previous" }` takes it from `parent`, `previous`, `next`, `first-child` or `last-child`, one step away. The property becomes exactly what the source has: a text, an empty text, or missing. The source is raw, whatever other rules make of it. If it could not be read, or that relative is not there, the whole rule changes nothing.

```toml
[[rules]]
id = "drop-down-is-named-by-its-label"
backend = "uia"
[rules.match]
uia-class-name = "NetUIDropdownAnchor"
blank = "name"
previous = { role = "static-text" }
[rules.action]
set.name = { from = "name", of = "previous" }
```

A rule with several changes makes them all or, if one is not valid, is refused. The focus report names the rule beside each property it changed.

**Declarations** are module-wide settings Core applies without a call: `sleep-mode` (refused with `applications = "any"`), `typing-echo = true` (Calculator speaks typed keys outside edit fields), and later `browse-mode = "off"`. Visual Studio Code also needs browse mode refused for one document only (`code.py` 98); that is a control action, and comes with browse mode.

### Raw or corrected

Each of Core's decisions reads one or the other, never both:

- **Raw:** whether a focus is accepted, whether it is a repeat, whether two controls are the same, whether an object is a window's outer frame, which behaviours Core gives a control, and every matcher. So removing `focused` changes what is said and not which focuses pass; to stop a focus, write `refuse`.
- **Corrected:** everything said and shown; which containers are announced; object navigation; Report status bar's search for a status bar; and browse mode's decisions, such as whether a list turns it off.
- **A new role brings no behaviour,** and takes none away. NVDA too chooses a control's classes from what the application said, and a module changes the role afterwards. So a rule that calls a pane a dialog also adds `dialog`, if its text should be read, and Tween's page, a pane called `property-page` (`tween.py` 60 to 69), is not read as a dialog.
- **Presentation** is worked out from the corrected role, name and description, unless a rule sets it. So a pane that a rule calls an edit field is content, and simple object navigation stops at it.

### Wrapped class names

Windows Forms and ATL put a control's real class inside a longer name, and NVDA unwraps it with two patterns (`NVDAObjects/window/__init__.py` 25, 26, 338 to 356). As rules, in a built-in module for every application:

```toml
[[rules]]
id = "windows-forms-class"
[rules.match]
raw-window-class = { prefix = "WindowsForms" }
[rules.action]
read-class-as = { after = ".", before = ".app." }

[[rules]]
id = "atl-class"
[rules.match]
raw-window-class = { prefix = "ATL:" }
[rules.action]
read-class-as = { after = ":" }

[[rules]]
id = "delphi-edit-class"
[rules.match]
unwrapped-window-class = ["TEdit", "TMemo", "TMaskEdit"]
[rules.action]
read-class-as = "Edit"
```

**What a part of a name is.** `after` is the first place its text occurs. `before` is the last place its text occurs in what follows. If a named mark is absent, or nothing is left, the rule does nothing and the class stays as it is.

**In what order.** Three steps, and a name is never unwrapped twice or renamed twice:

1. Rules giving a fixed name to a `raw-window-class`. If one matches, that is the class.
2. Otherwise at most one rule taking a part. It names only `raw-window-class`.
3. Then rules giving a fixed name to an `unwrapped-window-class`: the result of step 2, or the real name if step 2 changed nothing. Only a rule that gives a fixed name may use this fact.

A rule giving a fixed name names exactly one of `raw-window-class` and `unwrapped-window-class`, which says its step. It may add `control-id` and the versions, but no other class, since those are what these rules decide.

Where two rules match at one step, the usual layers decide. NVDA's class map is written for step 3, so one rule covers both `TEdit` and a wrapped `TEdit`.

**Is it the same as NVDA's?** `normalizeWindowClassName` looks in the map, then takes the first pattern that matches, then looks in the map again. Its first look finds only names that neither pattern matches, since no name in the map starts with `WindowsForms` or `ATL:`; step 3 finds those too, unchanged. The parts, against `^WindowsForms[0-9]*\.(.*)\.app\..*$` and `^ATL:(.*)$`:

- *Greedy middle:* `(.*)` runs to the last `.app.`, so `WindowsForms10.A.app.B.app.0` gives `A.app.B` in both.
- *Overlap:* in `WindowsForms10.app.0` the only `.app.` shares the first dot. The pattern needs two dots there; `before` looks only after the first mark. Neither matches, and the name stays.
- *Empty middle:* `WindowsForms10..app.0` and `ATL:` match the patterns with nothing captured, which NVDA treats as no new name. The name stays in both.
- *No `.app.`,* as in `WindowsForms10.EDIT` or `WindowsForms10.EDIT.app`: the name stays in both.
- *Nested:* `ATL:ATL:EDIT` gives `ATL:EDIT` in both, and `ATL:WindowsForms10.EDIT.app.0` gives the Windows Forms name, not `Edit`.
- *Second colon:* `ATL:01:Foo` gives `01:Foo` in both.
- *Case:* `windowsforms10...` matches neither.

**Two differences remain.** NVDA allows only digits between `WindowsForms` and the first dot. The rule would also unwrap `WindowsFormsX.EDIT.app.0`. And a class name holding a line break, which NVDA's `.` does not match, may be unwrapped here. A short Python comparison of both methods (not product code) over 600,000 made-up names without line breaks found no other difference. I know of no program with such names; accepting this costs, at worst, a control read as its inner class. Verbatim's own `inner_name` (`verbatim-window-classes`, 167 to 183) checks the digits, so moving to rules gives that up. Making it exact would need a form for "only digits", which has no second user.

**In a built-in rule** these three see only the corrected name: `RichEdit20A` is seen as `RichEdit20`, and naming the first writes a warning with the name to use. **In an installed rule** they match the real name or the corrected one, as NVDA's own table looks up both (`NVDAObjects/IAccessible/__init__.py` 600 to 604). So a class that a later Verbatim renames breaks no installed file. `raw-window-class` always means the real name.

### When each rule is judged

The action, the backend and the facts named decide the moment; the author does not choose. Each moment has a fixed list of facts, and a rule naming a fact its moment lacks is refused at load, naming the fact and the action.

1. **As the listener hears an event,** before any call into the application. Only `refuse`, only from a built-in rule, and only when it names nothing but the kind and window classes, with the ids and `is-window-content` in MSAA or `uia-class-name` and `automation-id` in UI Automation. ADR 0003 allows the latter for a terminal's notifications, which repeat all its output. The MSAA user is Excel's `EXCEL7` events, which freeze some builds of Excel 2016 (`win_event.rs` 582; NVDA drops them in the same place). An installed rule with the same facts is judged at the join, before Core asks anything of the application, with the same outcome for one more message to Core. So Core sees and can report every installed refusal. The one thing lost is a window that must never be asked anything; the only known one, Windows Live Messenger's, is gone.
2. **Where the backend is chosen:** window facts only, for `read-class-as` and then `read-with`. These replace the contents of today's shared table (`verbatim-window-classes`).
3. **At the join,** when Core decides whether the event enters its queue, in this order:
   1. `refuse` rules that name only what the event carries. No call is made for an event they refuse.
   2. Core's own tests of where the event comes from, which `accept` lifts.
   3. For an MSAA focus, foreground or menu start, the one read of the object, with what the rules need (next section).
   4. `use-inner-window`. Everything after it sees the control that took the place.
   5. Every other `refuse` of a focus, foreground or menu start, then the focused-state and repeat tests with `trust-focus` and `allow-repeat`.

   What a rule may name there:
   - **A UI Automation event:** what the event carries, `name` included. A relative, `current-focus`, `states` and the patterns read on demand are not possible for a focus, since Core makes no read there.
   - **An MSAA focus, foreground or menu start:** the object's `role`, `states`, `is-window-content` and `attributes`, with `ancestor` and `child`, and the facts below. Not `name`, `value`, `description` or `presentation`, of the object or of any other control: only NVDA's support for Kindle 1.19 and older needs one.
   - **Any other MSAA event:** what the event carries. So `accept` cannot ask an alert's role.
4. **At the event's turn, or when a control is read:** everything about the control and its relatives, and `current-focus`. Here `silent`, `silent-in-speech`, any other `refuse` and all control actions are judged, `redirect-focus` before the focus is committed, as NVDA does.

So a refused focus never becomes the last queued focus, and a later repeat is not judged against it. With no `backend`, a rule may use only what the moment has in both.

**One UI Automation focus does need a relative,** and stays in the reader's code: Office's empty menu item, trusted only if it has no name and nothing before it (`UIA/__init__.py` 1226 to 1233; `focus_reads` in `check.rs`). NVDA's other overrides of the UI Automation focus test need only what the event carries. Letting `trust-focus` name `previous` can be added later without breaking a file.

No module extends what an event carries, because the registration is a recorded call and a changed one would fail every recording.

### Refusing a focus

NVDA lets a module decide in code, before a focus is queued, whether to take it. Here a rule says it, and no hook does (Dickson, 2026-12-24; ADR 0007). The reason is order and waiting, not the price of a call: code there would hold that focus, and the speech of the next key, for another process. Nearly every NVDA override that is code is for MSAA, where Core has already read the object. These facts cover them, but for two old programs' (Lotus Notes asks which window holds the caret, and Kindle 1.19 a name). Before a focus is accepted, all of them need `backend = "msaa"`:

- the object's own role, states, attributes and window;
- a matching `ancestor` or `child`;
- `current-focus`: a matcher on the committed focus, its states read now, and never its name, value or description. It matches only a focus in the event's own program, so that one request reaches both;
- `is-current-focus = true`: the object is the committed focus;
- `in-current-focus-window = true`: the committed focus is in the same window;
- `focus-inside = true`: the object says that something inside it has the focus (MSAA's `accFocus`);
- `window-focused = true`: the object's window has the keyboard focus of its own thread, even if another program is in front. Windows answers this without the application. NVDA asks the thread in front for Office's dialogs (`msOffice.py` 23); the speech is the same, since a focus not in front is refused anyway.

A focus whose role and states could both not be read is refused by Core for every program, so no rule is needed for dying objects (Spotify).

```toml
[[rules]]
id = "list-focus-every-second"
backend = "msaa"
action = "refuse"
[rules.match]
kind = "focus"
window-class = "SysListView32"
[[rules.match.any-of]]
is-current-focus = true
[[rules.match.any-of]]
current-focus = { role = "menu-item", states = "focused" }
[[rules.match.any-of]]
current-focus = { role = "menu", not = { states = "invisible" } }
```

That is uTorrent's correction, and Miranda's. The rest are in `sweep/`, in the files ending in `.rules.toml`. `current-focus` needs no other fact to say which controls the rule is about: it is one control, asked at most once a focus. As in NVDA, a rule covers a foreground change or a menu's start only when `kind` names it.

**What Core has then, and what a rule adds.** Before a focus is accepted, Core has what the event carried and one read of the object: its role, states, window class, class name, automation id and whether it has text (`CandidateRead`, `features.rs`). It has no ancestor, child or attribute. Rules get theirs in that same read:

- Core first tests what the event itself carries: the program, the window and the ids. Rules these rule out ask for nothing.
- For the rest, Core adds to its request the `ancestor`, `child`, `focus-inside`, `attributes`, `window-focused` or `current-focus` states they name. A step of a request can already run only if an earlier step found an object with a given role and states (`Test` and `Condition`, `verbatim-protocol/src/peer/condition.rs` and `matcher.rs`; run by `runs` in the reader's `execute.rs`). So the outpost asks for each only if they leave its rule possible. Such a test reads the role and states again, two calls in MSAA, because no step reuses what another read; rules with the same test share it. It can test for equal values only, so a rule's `prefix`, `contains` and `has-word` are judged by Core on the answer. Rules share one walk up and one list of children, and a request holds 16 steps.
- So there is no second request, no new kind of request and no new waiting state. The steps and conditions exist. New are the answers of decision 2a (section 16).

What it costs, in calls to the application inside that request, beside the two of a test:

- **Qt:** nothing for a control that says it is focused. Otherwise a walk up, which Core's own focused-state test makes today in a second request; for a list, tree, menu bar or row, also its children up to the first focused or selected one.
- **Acrobat:** one call for a document or page, if the focus is already in its window. A walk up only for link text.
- **Start's search:** one walk up, for the results page only. The window looked for belongs to another program, so the walk must go on through the windows above the page's process, as Windows describes them. Today it ends at that edge (`walk_step`, `ProcessBoundary`), so the two rules would not match until it does.
- **Kindle:** the states of the current focus, only while that is the book's page.
- **A menu start matched by its attributes,** as classic Teams' was: one call for each menu start.

**Adobe Acrobat needs no more than this.** When you tab through a form, Acrobat sometimes reports a focus on the whole document before the field. NVDA refuses the document if the focus is already in that window and the document names something inside it (`adobeAcrobat.py` 259 to 270). Otherwise, or if the question fails, it takes the document without the focused-state test, since that is what the class above it says (line 238). The same trust covers any message Acrobat shows in place of a document, which fills the window (335 to 340). As rules:

```toml
[[rules]]
id = "document-is-trusted"
backend = "msaa"
action = "trust-focus"
[rules.match]
kind = "focus"
window-class = ["AVL_AVView", "FoxitDocWnd"]
[[rules.match.any-of]]
role = "document"
[[rules.match.any-of]]
role = "page"
states = "read-only"
[[rules.match.any-of]]
is-window-content = true

[[rules]]
id = "document-before-its-field"
backend = "msaa"
action = "refuse"
[rules.match]
kind = "focus"
window-class = ["AVL_AVView", "FoxitDocWnd"]
focus-inside = true
in-current-focus-window = true
[[rules.match.any-of]]
role = "document"
[[rules.match.any-of]]
role = "page"
states = "read-only"
```

Qt cannot share `focus-inside`. NVDA says that Qt "doesn't do accFocus properly" and looks through the children itself (`qt.py` 13), which is the `child` fact.

**A window inside a dialog.** Office's older dialogs, such as Word's Font, report a focus on an item of the dialog while the keyboard is in a real edit field in a window inside it. NVDA puts that field in the item's place before the repeat and focused-state tests (`IAccessibleHandler/__init__.py` 603 to 609, `msOffice.py` 65 to 84). It does so only for a window's content and for object 21, Office's clipboard (`IAccessible/__init__.py` 669 to 673), hence the `object-id`. A refusal would lose the item's name, and a redirect at the event's turn comes after the repeat test.

```toml
[[rules]]
id = "office-dialog-field"
backend = "msaa"
action = "use-inner-window"
[rules.match]
kind = "focus"
window-class = { prefix = "bosa_sdm" }
object-id = [-4, 21]
states = "focused"
```

- The content of the window with the keyboard focus takes the control's place if that window lies inside this one and its own class does not match the rule. Otherwise the action does nothing.
- **The event is judged before the swap.** A `refuse` that names only what the event carries sees the event's own control, once, and is not judged again on the field. So `sdm-child-windows-are-not-focused`, which drops the focus the field's own window reports (`IAccessibleHandler/__init__.py` 707 to 720), cannot refuse the field that was swapped in.
- **The field is judged after it.** Its ids are its own window's, with object -4 and child 0. The repeat test and every other rule take them. It passes the focused-state test, because the item said that it is focused.
- **Name and shortcut** are the replaced control's, as if the application had given them.
- **Containers** are the content of the window the item is in, which is the dialog, and then the dialog's own containers. The item's own parent is not asked, since MSAA's answer there is wrong (`msOffice.py` 38 to 48). The item is not announced as a container.
- Finding the window costs no call into the application; reading its content costs one read, only for these focuses.
- *Differences from NVDA.* It swaps for every event of the focused item, so a new name, value or state told of the item is spoken as the field's; here it is not spoken, and only what the field's window reports is. From Word 2010 on the spelling field keeps its own name there (`winword.py` 525) and gets the dialog's label here. In object navigation the field is the item's child there, and here it is not.

**wxWidgets' web views need an action, not a refusal.** Such a control is a container around a web page, named "wxWebView". NVDA says nothing for the container. If it holds Edge's WebView2, NVDA waits until the page's own window exists, then sets the focus on the container again, so that it passes to the page and the page is read (`wx.py` 23 to 70).

- *Without it,* you would hear the container announced, and the focus can stay there with the page unread if the page's window was not ready.
- *With only a `silent` rule,* you would hear nothing at all in that case, which is worse.
- *With it,* you hear the page.

For an Internet Explorer view NVDA sets the focus to that view's window at once.

The simplest owner is Core: one behaviour, "a container that passes its focus to the web page inside it", for both kinds of view, named by a built-in rule. It waits for the page's window without polling and gives up at the next focus. A hook would need two abilities no module has yet, setting the focus and waiting for a window. The roadmap already has this control in the browse documents phase, after the deadline. The wait is a new lifecycle, so it gets its short design there.

Kindle's own refusal matches on the `attributes` of the current focus, which Core holds.

### How rules combine

- **Different properties add up.** Two rules that match one control and change its role and its name both apply. So do two that name different states or different behaviours. Only the same property, the same state or the same behaviour is a conflict, and the order below decides it. A rule can so win one of its changes and lose another. The two `editable-text` behaviours count as one.
- Core chooses a control's behaviours from the raw facts, then applies the rules that add or remove behaviours, then its own overrides, then the other control actions. `behaviours.rs` has this order.
- Layers, lowest first: built-in any-application, built-in for the application, installed any-application, then the installed extension for the application or the developer folder. A higher layer wins a property. Within a module the later rule wins. This differs from NVDA, which gives global plugins the last word over application modules (`NVDAObjects/__init__.py`, the plugin loop after the application module): here the more specific module wins. Two installed any-application modules go in order of extension id; the focus report names both.
- `refuse` from any layer stands, and beats `accept`, `trust-focus` and `allow-repeat`. `silent` beats `silent-in-speech`.
- **The choice of backend ignores layers.** Any matching `read-with = "uia"` wins; otherwise any matching `"msaa"`; otherwise the window is asked. The result is the same as NVDA's (`UIAHandler/__init__.py` 1206 to 1241): an extension cannot force MSAA on a class listed as good.
- **The relatives of all controls in one read are asked for in one request.** So a list of forty rows costs one more request, not forty. Each request to an outpost still costs 1 to 1.5 ms by the old figure, so this stands.

### When the rules change while Verbatim runs

While rules are only built-in, readers and Core have the same files compiled in. Once an extension can be installed, reloaded or turned off, the two sides change at different times. A focus judged by both sides under different rules can then be refused by both and never spoken.

- Core numbers each set and sends it to every reader. An event names the set its reader used, and Core judges that event by that set.
- Core owns every set. A reader holds a labelled copy, and "which set I used" is the event's own fact, so no fact has two owners.
- Core keeps an old set until the listener says every check begun under it has ended. If the listener ends, Core drops them all. A hung application's check can hold a set longer, which costs only memory.
- A control action, judged at an event's turn or when a control is read, uses the set in force then.
- After a change, Core reads the focus once, which covers a window that reports a focus by both APIs, one on each side of the change. It waits until the listener and the front application's outpost have each said they use the new set; earlier, such a pair could still arrive. It is the queued job that already runs after a listener is replaced (`retake`): it goes behind any focus already waiting, gives way to one told during its read, and is silent if the focus is the committed one. So a focus that moved meanwhile is not spoken twice.

**The simpler-looking choice** is to change over only when neither side has an event in flight. It does not work: each application's events are checked on its own worker, so one hung application would delay the change without end, and stopping the listener to make a gap would lose events.

### What stops this becoming a programming language

- One matcher, and changes to one control only. No variables, arithmetic, counters, order of events, comparison of two facts, joining of two texts, or reference to another rule. A rule cannot ask for a Verbatim setting, the keys held down or a window's style bits.
- At most two steps to a relative (`ancestor` and `child` count as one), and one step to a copied text.
- A new form or fact needs two unrelated users in living programs, or one where no hook can do it because it happens before the focus is accepted (moments 1 to 3). Everything else is a hook, or Core's.
- Choosing an interface by a user's setting is Core's: Word's documents, Excel's cells and Chromium's pages, where NVDA also weighs the version, the package, the user the program runs as, and whether its helper got in (`UIAHandler/__init__.py` 298 to 345, 1290 to 1345).

## 5. The API

### Shape

- **Handles, not records.** The event, the focus and the foreground are handles with functions. The host already has their values.
- **Names, not fixed lists.** Properties, roles, states and event kinds are text. Names in `module.toml` are checked at load. Names in code are constants in the Rust SDK; from another language, an unknown name returns an error at the call.
- **One kind of node handle,** for both APIs. Asking an MSAA object for an automation id returns none.
- **A handle lasts for the call that got it,** unless the module calls `keep`; then until it is released or the instance ends. Core gives and counts handles, so nothing is reported back. At most 100 kept and 5,000 in one call (provisional); past that a read answers `limit`. Without this, one module could hold tens of thousands of an application's objects and slow it.
- **A hook answers only `pass` or `handled`.** `handled` means the module has dealt with the event, and Verbatim adds nothing of its own for it. For a focus, the new window and the containers entered are announced before the hook is called, as NVDA's are, so `handled` leaves out only the control, and what a hook says comes after them. Changing the control or handing on the focus is a function called before answering, so a new ability is a new function.
- **Changes apply only with the answer.** A guest that sets a role and then crashes changes nothing.

### Reads

Seven functions, each one request. Putting several in one request is not needed for cost (section 11):

- `read`: properties of a node;
- `path`: up to ten steps of parent, next, previous, first child or last child;
- `children`;
- `ancestors`: up to a matching one;
- `find`: the first descendants matching a matcher;
- `window`: a window by its class path or control id in an application the module may read;
- `status-bar`: the foreground's, as Report status bar finds it.

**What a read returns** (ruled): the control with Verbatim's corrections, or raw on request, and never another extension's corrections. Built-in rules are Verbatim's; decision 13 adds the module's own.

A global module reads only what `reads` names: applications, or the words `focus` and `foreground` for those two controls and their ancestors in any program.

**Errors are values:** `outside`, `gone`, `failed`, `cancelled`, `limit`, `bad-request` with the reason.

### Hooks

- `on-event`: for the kinds and matcher it registers. A focus is one of the kinds, after it is committed. A hook that must act before that cannot exist; a rule does it. The event waits for the answer.
- `on-node`: for matching controls Core reads for its own speech. It may read and change the control, but not speak.
- `on-command`: a gesture. Later keys and events do not wait.
- `status-bar`: gives Report status bar a control to read, or the text to say, as NVDA's two hooks do (`api.py` 463 to 473). File Explorer and Visual Studio Code use the second. It may read, but not speak.
- `on-list-dialog`: the user answered a list the module showed.

A module is called for nothing it did not register. `on-cancel` says what happens to the event if the hook is ended early:

```toml
[[hooks]]
hook = "on-event"
kinds = ["selection"]
backend = "uia"
match = { role = "tab", states = "selected" }
on-cancel = "pass"
```

That is Explorer's tab switch. Its code reads the parent's automation id, and calls `cx.announce` if it is `TabListView` and no other selection is waiting.

**A module never waits for itself.** One instance runs one call at a time, so:

- No read runs a hook. `cx.status_bar()` skips the module's own `status-bar` hook and finds the bar the ordinary way, which is what NVDA's modules do by raising `NotImplementedError`.
- `announce` is carried out when the call has answered, and whatever the call says after it waits behind it. The event keeps its place in the queue until the announcement and its `on-node` calls are done, so its default speech cannot come first. The module's own `on-node` then runs as for any control. NVDA does the same: a module's corrections apply when the module speaks an object, and Winamp's playlist depends on it, since `script_changeItem` speaks an item whose name the module itself supplies. Explorer's tab is the same either way, since that module corrects no tab.

Only application modules have `on-event` and `on-node` at first. NVDA's global plugins can handle every program's events; here that waits for any-application code.

Event kinds, and functions that hand an event on, arrive with their first users. The first kinds are focus, selection, name change and notification.

`event.pending("focus")` says whether another focus is waiting, and `event.pending_same()` whether another event of this kind is. After a read they are as fresh as that read.

### Effects

- `message(text)`: speech and braille (ruled), with `.speech_only()`, `.braille_only()`, or a separate braille text.
- `announce(node)`: as Verbatim announces a focus, in the user's theme.
- `spell`, `cancel-speech`, `tone`, `browseable-message`, `show-list`, `copy-text`, `log`.
- `click`: built-ins only at first. The tray lists are its one user, and a click from an event could reach a program running as administrator.

Core refuses any effect or read outside the extension's imports, which it lists at load. A hostile DLL shares its host's pipe, so the host's word is not enough. Speech is judged at its turn by Verbatim's own rules: a command's is dropped once another key is pressed, and speech for an application not in front waits and never interrupts. `copy-text`, `show-list` and `browseable-message` are taken only from a command, or while the module's application is in front.

### Commands

Declared in `module.toml` with gestures, a number of presses and a description. `pass-through = true` also sends the key to the application. An application module's commands work while the focus is in it. Two keys are not named yet, and adding them breaks no file: a command that also speaks in on-demand mode, and one that works from inside the control it belongs to (step 6 below).

**Order** (Dickson, 2026-12-24), following `_yieldObjectsForFindScript` in NVDA's `scriptHandler.py`:

1. installed global modules (NVDA's global plugins);
2. the application's module, installed before built-in;
3. the braille display driver's own commands, from the braille phase;
4. the browse document's commands, while browse mode is on;
5. the focused control's own commands: Core's, such as caret keys and table movement, and later a module's commands on one control;
6. the same for the focus's ancestors, only commands marked to work from there;
7. NVDA's general commands, whether Core or a built-in global module holds them, Report title included. No two may share a default gesture; a test checks it.

The user's own gesture changes are checked at the step of the command they name, as NVDA does. While Windows is locked, section 9 limits the result.

**Gestures** are written with their source, as NVDA's are: `verbatim+t`, later `touch:...` and `braille:...`. The two prefixes are reserved now and refused at load until their phases.

### Settings, text, tables, web documents, packages

- **Settings:** `[[settings]]` with an `id`, a `label` named in `locale/`, a `kind` (`toggle`, `choice`, `number`, `text`) and a `default`. Core shows the page and saves the value. `cx.setting("id")` reads it without a crossing. `reads-settings` names the Verbatim settings a module may see.
- **Text:** its own interface, after the skeleton settles the text answer. It reads by unit, with formatting, and can find and select. A position is a handle, never a number, because on web pages the browser helper will own the caret.
- **Tables:** a cell's place and the table's size are properties. Moving by cell is Core's.
- **Web documents:** a rule applies to the focus and to controls Core reads one at a time. Whether it also applies to the text of a document is Dickson's decision 2d (section 16). The browse phase adds `browse-mode = "off"` and a kind of item to search for, given as a matcher.
- **A package** is a zip made by hand: `manifest.toml` with `id`, `name`, `description`, `author`, `version`, `api` and `modules`; a `locale/` folder; and a folder for each module holding its `module.toml` and component. An unknown key is refused by name.
- **Packages of data:** an extension may have no modules, only folders of speech dictionaries, symbol dictionaries or braille tables. Each works from the phase that reads that kind of file.
- **Braille display drivers** and synthesizers are extensions of their own kinds, with the same package, host and consent but their own interfaces. A driver's comes with the braille phase and is not designed here.

## 6. Worked examples

Drafts, not compiled.

### A WPF correction, as a rule

NVDA ignores name and state changes from WPF's text view, which sends them every second (`NVDAObjects/UIA/__init__.py` 2841).

```toml
applications = "any"

[[rules]]
id = "wpf-text-view-floods"
backend = "uia"
action = "refuse"
[rules.match]
kind = ["name-change", "state-change"]
uia-class-name = "WpfTextView"
```

Property changes do not carry the class name today; it is one of the three additions of section 4.

### A correction that needs code

In "Open with", the applications in the list have no name of their own. NVDA takes it from the second child (`openwith.py` 16 to 22). A rule copies a text from one step away, and this is two.

```toml
applications = ["openwith"]
component = "openwith.wasm"

[[hooks]]
hook = "on-node"
backend = "uia"
match = { automation-id = "NonDefaultAppTile" }
```

```rust
fn on_node(&mut self, cx: &mut Cx, control: &mut Control) -> Result<(), Error> {
    if let Some(name) = cx.path::<Name>(control, &[FirstChild, Next])? {   // one read
        control.set_name(name);
    }
    Ok(())
}
```

If the read fails, the control keeps its name.

### An application module with a command

NVDA's foobar2000 module reports the elapsed time from the status bar.

```toml
applications = ["foobar2000"]
component = "foobar2000.wasm"

[[commands]]
id = "elapsed"
gestures = ["control+shift+e"]
description = "elapsed-description"
```

```rust
fn on_command(&mut self, cx: &mut Cx, _command: &str, _trigger: Trigger) -> Result<(), Error> {
    let text = match cx.status_bar()? {
        Some(bar) => cx.first_child::<Name>(&bar)?,
        None => None,
    };
    let elapsed = text.as_deref()
        .and_then(|t| t.split('|').nth(4))
        .and_then(|t| t.split('/').next())
        .map(str::trim);
    match elapsed {
        Some(time) => cx.message(msg!("elapsed", time = time)),
        None => cx.message(msg!("no-track")), // a string in locale/
    }
    Ok(())
}
```

### A global feature, like an add-on

Report title speaks the title once, spells it on the second press and copies it on the third. It is a global module with `reads = ["foreground"]` and three commands; the second binds `gestures = [{ keys = "verbatim+t", presses = 2 }]`. Its code calls `cx.foreground()`, reads the name, falls back to `cx.foreground_application()`, and calls `message`, `spell` or `copy_text`. Below the lock screen `cx.foreground()` answers `outside`, so the module cannot forget that check.

### Finding your way from NVDA

- `chooseNVDAObjectOverlayClasses`: a rule that changes the control or its behaviours, or `on-node`.
- `event_NVDAObject_init`: a rule on the control, or `on-node`.
- `event_x` with `nextHandler()`: `on-event`, answering `pass`; without it, `handled`. In a rule: `silent` for `event_gainFocus`, `silent-in-speech` for `reportFocus`, `refuse` for any other event.
- `shouldProcessUIAPropertyChangedEvent`: `refuse` with `property`. `shouldProcessUIANotificationEvent`: `accept`.
- `shouldAllow...FocusEvent`: `refuse` or `trust-focus`. `isDuplicateIAccessibleEvent`: `allow-repeat`.
- `isPresentableFocusAncestor`: `set.announced-as-container`. `presentationType`: `set.presentation`. `positionInfo`: `set.level`, `clear = "position"`.
- `obj.name is None`: `missing`, with `backend = "msaa"`. `not obj.name`: `blank`. `event_objectID` and `event_childID` compared with the client: `is-window-content`.
- `isGoodUIAWindow`, `isBadUIAWindow`: `read-with`. `windowClassMap`: `read-class-as`. `requestEvents`: `accept`.
- `script_x`: a command. `getLastScriptRepeatCount`: `presses`.
- `sleepMode`, `disableBrowseModeByDefault`: declarations. `productVersion`: `cx.application()`.
- `api.getStatusBar()`: `cx.status_bar()`. `_get_statusBar`: the `status-bar` hook.
- `ui.message`: `message`. `speech.speakObject(obj, FOCUS)`: `announce`. `config.conf`: `cx.setting`.
- `core.callLater`, `queueHandler`, `winUser.sendMessage`, `api.getClipData`, a script on one control, own windows: not in the first version (section 13).

**Testing.** An author unit-tests their own decisions with a small hand-made tree, then records Verbatim using the application and replays it with the changed module, which shows every changed word. A module that reads or asks for something new must be recorded again, and the replay says so.

## 7. How it grows without breaking built modules

**Checked:** the Bytecode Alliance's component validator (`wasmparser` 0.264, `component_types.rs` 4296 to 4346) accepts two record or variant types only when they have the same fields or cases in the same order. An instance may export more functions than a component needs. So adding a function is safe, and adding a field or a case is not.

- Growing lists are names or functions, as above. The variants that remain are closed on purpose: `pass` and `handled`, the errors, and the shapes a value can have.
- Each hook and each area (text, network, web, braille) is its own interface with its own version. The host asks a component which hooks it has.

**Versions (provisional):** 0.x, with no promise, until the Windows built-ins are ported and one real guest in Rust, and one in another language, have been measured. By the reviewer's reading of Wasmtime's `names.rs`, which I did not repeat, a component built for 0.2.0 still finds 0.2.1 but not 0.3.0. So an addition raises the last number and a break raises the middle one. Then 1.0 for commands, rules, events, reads, messages and settings. A breaking change is a second track beside the old; at most two are kept.

**The rule format has the same promise.** After 1.0 a new fact, action, kind or name only adds. What the sweep of NVDA found and left for later can all be added then, since a file that used it today is refused:

- *`redirect-focus` to an ancestor that matches,* `{ ancestor = { role = "menu" } }`. Office's empty menu item needs it: NVDA climbs up to four parents (`UIA/__init__.py` 2910), and `parent` goes one. Until then a hook of a module for the Office programs hands that focus on to the menu.
- *`read-text-with`,* with the text phase, for built-in rules only, since some readers write into the program's memory. Its values name the readers Verbatim will have: `accessibility` (the interface's own text), `name-and-value` (the control's name and value as its text), and `screen` (text as drawn). Edit, rich edit and Scintilla controls are known by `window-class`, which `read-class-as` already corrects, so they need no value.
- *Sentence navigation* as one key with `yes` or `never`, with the second set's caret keys; the behaviours `terminal` and `live-text`, with their phases.
- *Facts:* a window's title, by what Windows keeps and never by asking the program; a list whose items hold no text.
- *Event kinds:* a document's page change, a changed layout, a changed "controller for", and drag and drop.
- *Words for `clear`:* the keyboard shortcut and the header texts of a row. *`set.level` from an attribute.*
- *Where a parent or children are read from,* `own-window` or `parent-window`.

**What freezes at 1.0,** because changing it would change what a loading file means:

- *How roles and states are read.* A matcher sees Verbatim's name for what the application said. The table from each interface's roles, states and control types to those names, and the repairs the readers make before a rule sees them, stay as they are. A new name is given only to what was `unknown`.
- *The order of rules:* layers, then the later rule; different properties adding up; `refuse` beating `accept`; and `uia` winning in any layer.
- *What each behaviour does,* such as the keys of `value-after-keys` and the one second of `spoken-when-shown`. A different one gets a new name.
- *What each action lifts or skips.* A new test in Core of where an event comes from is not lifted by the `accept` of an older file.
- *What each moment and event kind has.* It may grow and never shrink.
- *The settled meanings of section 4:* missing and failed facts, the numbering of ids, the tree relatives walk, parent classes, the limit of `child`, which child is active, and what a copy of a missing text does.

**A file that needs a newer Verbatim** says so by the `api` in its package's `manifest.toml`: there is one version for the calls and the rules, so adding a fact raises it. Verbatim reads that line first and refuses the package with "needs Verbatim's extension API 1.1 or later", before it looks at a rule. The keys `id`, `name`, `version` and `api` of the manifest therefore never change. A file in the developer folder has no manifest. There an unknown word is refused by name, and the message adds that a newer Verbatim may know it.

## 8. Lifecycles

Each is one state value.

**An extension, owned by Core**

- **Loading** becomes Active when its rules are valid and its code, if any, is compiled; Failed when either is not. Nothing of it applies before Active. Code is compiled at install or update, by the extension's own host, and kept; a later start loads the compiled code, in about 0.5 ms (measured). It is compiled again only when Verbatim's own Wasm runtime has changed, or the kept copy is gone.
- **Active** becomes Disabled when the user or the breaker turns it off. Built-ins cannot be turned off as a whole (section 12). A valid reload replaces its version; a failed one keeps the running version.
- **Failed** or **Disabled** goes back to Loading by a reload or by the user.

So rules never take effect and are then withdrawn, and no event waits for a compiler. The cost is that an installed extension's rules arrive a compile later, once per install or update: about 40 ms for a 225 KB guest (measured). Built-in `module.toml` files are compiled into Verbatim and their rules apply at once. A built-in command pressed before its code is ready does nothing and is logged; its key is not passed on.

**An instance, owned by its record in Core.** An application module has one per process; a global module has one.

- **Closed** becomes Open when a call is due.
- **Open** becomes Closed at a crash, a limit, a reload, a disable, the host's end or the application's exit.

**A call**

- **Waiting** becomes Running at its turn, or Ended if cancelled.
- **Running** becomes Ended when the hook answers, or Finishing when cancelled.
- **Finishing** becomes Ended when the guest returns or its instance ends. Core has moved on and ignores everything the call does; only its lane is busy.

A hook that holds an event goes ahead of a waiting command of the same module, and cancels a running one (ruled). So where an application raises a hooked event every second, a slow command of that module may never finish. That is accepted and logged.

**A host process:** Not running, Starting, Running. It starts before any event needs it, since starting one takes about 11 ms (measured), which is over the budget by itself:

- the built-ins' host, and the host of an installed extension with a global module, when Verbatim starts;
- the host of an installed application module, when Verbatim first learns that one of its applications is running. An event that arrives while it is starting waits for it.

It stays until its extension is turned off or Verbatim ends. This replaces the security model's rule (X4), which ends it with the application.

**To look at again:** staying was chosen so that opening the application again does not start the host again. With an early start no event normally waits for that, so cost no longer decides it. What is left in its favour is the first focus of an application that has only just started; against it, about 2.3 MB for each host left running (measured, with one instance).

**A list dialog:** None, Held until the time for a further press passes, Open.

### What each disturbance does

- **Crash of a guest or host.** Every call out to it ends once. An event goes on as `on-cancel` says: `pass`, the default, or `handled`. A command says nothing. The module's memory is lost.
- **Timeout.** No clock limits how long a hook may wait (ruled). A read ends at Core's ordinary due time, at most 11 seconds. A limit on the guest's own processor time ends a guest that spins. A DLL cannot be interrupted: if it ignores a cancel for a second (provisional), its instance is given up.
- **What ends a hook that holds an event:** the user doing something. A key from the keyboard, Remote or a braille display, a touch gesture, or a left or right mouse button, at which NVDA cuts speech. Moving the mouse does not. The guest gets `cancelled` from its next import and keeps its memory. If the user does nothing, later events wait behind the hook. That is accepted, since NVDA waits the same way.
- **Focus moves during a call.** Nothing is cancelled. The new focus waits behind an event hook, which can see it with `pending`.
- **Reload.** The running call is cancelled and the next one runs the new version.

## 9. Trust, and what is refused

### An installed extension

- It runs in its own AppContainer with a memory cap and a processor cap (ruled 2026-11-06). It can write only its own data folder.
- What it can do comes from the functions its component imports, never from what it claims. The install dialog is built from that.
- **Its rules and hooks never apply to Verbatim's own windows and menu,** whatever they name (Dickson, 2026-12-24). So the Extensions dialog always speaks. Core checks this for every module that is not built in, as it judges a rule or offers a hook, by whether Verbatim itself made the window. A window or menu made for an extension, once extensions can make them, is not covered, so extensions can correct those; each such window therefore carries which extension it was made for.
- An application module reads its own applications. A global module reads what its manifest names. Core refuses the rest before anything is sent, and accepts only handles it gave that instance.
- The dialog warns: "Sees what you type" for a command on a plain character key; "Changes how Verbatim reads every application" for any-application rules, which are applied inside the listener and outposts, as data; and that a DLL runs outside the Wasm sandbox, though the container still holds it.
- **An update asks again** if it would add anything to what the install dialog showed: an import, an application, any-application rules, a DLL, or a command on a plain key. Until the user agrees, the old version stays.
- On secure screens only extensions an administrator allowed load.

### While Windows is locked

NVDA runs only a fixed list of its own commands there (`scriptHandler.py` 101 to 108, `utils/security.py` 71). The whole boundary for Verbatim:

- **Commands:** only those on NVDA's list run. Most are Core's: review, object navigation, the mouse, braille and touch. Four are built-in modules': Report title, Report focus, time and date, and battery status. No installed extension's command runs.
- **Extension code:** only those four commands' own `on-command` hooks. No other hook is called, built-in or installed. Any call running when Windows locks is cancelled, and nothing it does afterwards is taken: no speech, clipboard, dialog, click or change. NVDA does run add-ons' event code there; this is stricter, because a module can hold text from before the lock.
- **Core's own code** does what NVDA's lock-screen module does (`appModules/lockapp.py` 75 to 106): when the review position does not follow the focus, it moves to the lock screen, so that nobody can read its old place, and returns afterwards; and the mouse object moves too.
- **The sign-in screen counts as locked.** NVDA reads its message boxes again when their only button gets the focus (`logonui.py` 111 to 129). No hook may run there, so Core does it, as part of the same lock-screen code. Without it you would hear only "OK button" after a wrong password. Rules for that screen, such as the one that makes its window a dialog, do apply.
- Every read of anything below the lock screen, and every handle to it, answers `outside`.
- Rules go on applying, installed ones too. They are data and can hide something but not reveal anything.
- No list dialog's answer reaches a module, and no timer fires, until Windows is unlocked.
- If Verbatim does not know whether Windows is locked, it counts as locked (security model, B3).
- A synthesizer still gets the text, since it speaks. A speech-text stage from an installed extension does not.

Core has the command check today but not the lock state: `Gate::NOW` always says unlocked. Judging which windows are below the lock screen waits for UIAccess.

### Refused for good

Raw UI Automation or COM; code inside other processes; other processes' memory; the registry; starting programs; threads; another extension's functions; changing Verbatim's settings; and seeing every key before Verbatim, which would show an extension everything typed and make each key wait for another process. The added time, about 0.13 ms a key, is no longer a reason; the other two stand. Winamp's playlist needs the third, which is decision 12.

## 10. Recording and replay

Ruled: rules and guests run again in a replay, and DLL calls are recorded like calls to Windows.

- A replay takes only what came from outside: each import's answer, clock, random numbers, files, network, and each DLL call with its answer.
- **A recording that no built-in hook matches still replays** after the host is built. One holding a hook's trigger, such as a File Explorer tab switch, is recorded again when that built-in lands.
- **Moving corrections into rules** should leave every recording unchanged where the calls stay the same, which is the best test of the move. Three may change a call: the parent's automation id read for the task switcher's items, which nothing in Core uses today; the same read for search suggestions, made today whenever a control's role is judged; and `LoopingSelector`'s value, which the reader works out. They belong before the skeleton records its scenarios again. The roadmap instead puts all the moves in events and objects, after that recording, with "every recording replaying unchanged". For the first two, the approved common reads bring the parent's automation id with the ancestors, so both move in the skeleton, with those reads. By the review's search, no recording holds a `LoopingSelector`, so it can move at any time.
- **Recording again, for installed rules.** Numbering the rule sets (section 4) adds a number to every event told, so by ADR 0009 every scenario is recorded again when step 5 of section 13 is built: the ten the skeleton keeps, and any added by then. Each is one live run on your machine by one command, and any changed speech is looked at. Another change to what a recording holds should land with it, so that it is paid once. Putting the number in earlier would avoid it, at the price of a field nothing uses until then; I have not done that.

## 11. Cost

The budget is 10 ms from event to speech queued. Measured on 2026-12-24, optimised, with a contained host and an idle or busy computer (`crossing.md`):

- a hook with no read: about 0.13 ms at a key's pace, 0.18 at the 90th percentile;
- each read, between host and Core only: 0.06 to 0.09 ms more;
- a thousand rules, walked in full: 0.01 to 0.02 ms;
- a host's launch to its first answer: about 11 ms, 12 at worst.

**Not measured:** what a read costs in the program being read. Below it is 1 to 1.5 ms, an old figure from a debug build that also counted logging, so probably too high. It is now nearly all of every total. Totals are estimates.

- **A key, a caret move, a typed character:** nothing, unless a module binds the key.
- **An event reaching the listener, choosing an API, an event nobody registered for:** one table lookup each.
- **A rule:** a lookup. With a relative or a focus fact, one more read, 1 to 1.5 ms, only when the control's own facts match.
- **A hook:** 0.13 ms, plus the guest's own work. **Each read by a hook:** about 1.1 to 1.6 ms.
- **Explorer's tab switch:** a call, a read, and Core's read to announce the tab: 2.2 to 3.2 ms.
- **Three separate reads in one hook:** 3.3 to 4.8 ms, within budget. **Total Commander's left or right panel:** 4.4 to 6.4 ms on each panel change, within budget.
- **Mouse tracking and object navigation** read many controls, and each that matches an `on-node` registration costs a hook, 0.13 ms.
- **The first call to an installed extension:** nothing extra once its host is running. If the application's first event arrives sooner, it waits for what is left of the 11 ms.

**Choices that rested on cost, looked at again:**

- *A module refuses a focus by rules:* stands, on order and waiting.
- *Corrections are data first:* stands. A rule can act before a focus is accepted, cannot crash or wait, and still works on the lock screen.
- *Core routes every read:* stands, and now costs little. Nothing suggests letting a host read directly.
- *No request holding several reads:* stands, and more firmly. An outpost's own read is measured before anyone brings it back.
- *No extension sees every key:* stands on privacy and waiting (section 9).
- *A host stays until Verbatim ends:* no longer stands on cost (section 8).

**Limits of the measurement:** the guest was written by hand and not in Rust, on a virtual machine and x64 only, with 20 samples a case, so a rare delay would not show. Asynchronous imports and the memory and processor caps were not in it. Windows' own boost for a woken thread keeps a hook quick on a busy computer; without it a hook took 8 to 15 ms, so it is never turned off.

## 12. Extensions off, or failing repeatedly

**Built-ins are always on, rules and code** (Dickson, 2026-12-24), on secure screens too. This matches NVDA: `--disable-addons` skips installed add-ons and the developer's scratchpad folder (`addonHandler/packaging.py` 43), and every application module that ships with NVDA still loads. So "extensions off", which the user can ask for, means installed extensions and the developer folder only.

- **An installed extension fails three times in a minute:** it is turned off for the session, spoken with its name.
- **One built-in's code fails three times in a minute:** that module's code alone is turned off for the session, spoken once. Its rules and every other built-in stay on. A failure is a crash, a limit passed, a stuck DLL, or the host ending while its call was running. *Cost:* that application loses the corrections that need code until Verbatim restarts, and if the host ends with two built-ins' calls running, an innocent one may be counted. *The other choice* is never to turn one off, as NVDA does, which logs each error and goes on. In NVDA an error is instant; here a guest that spins would delay each of its events by the whole processor limit, for the rest of the session.
- **The built-ins' host ends with no call running:** it is started again when next needed. Nothing is turned off. The older rule that turned off all built-in code goes.
- **Verbatim itself crashes twice in two minutes:** the guardian's last restart leaves installed extensions off. Whether it may also leave built-in code out is decision 14.

A wrong built-in `refuse` cannot be undone by an extension. It needs an update.

## 13. What is built when

Sizes are estimated product lines, not recounted.

1. **Skeleton.** The fixed list of what each event carries, with class name, automation id and framework, on ancestors too; the focus facts of section 4 where a read must carry them. The readers tell a missing text, an empty one and a control that no longer answers apart (section 4). `variant_string` (`crates/verbatim-uia/src/com.rs` 120) today turns an empty text, a failure and "not supported" all into none, and `text_field` (`crates/verbatim-ia2/src/accessible.rs`) turns a null text into an empty one. What Core speaks must then skip an empty text itself. It changes what a recording holds, so it comes before the scenarios are recorded again. One way to read a control as presented. The timing experiment is done.
2. **Start of events and objects (new; Dickson, 2026-12-24: "built right from the start").** The rule types, the `module.toml` parser with its load checks, and the matcher: 900 to 1,300 lines, and about 200 in the readers. Existing corrections move into files under `extensions/builtin/`. The files are compiled into Verbatim as text and read by the same parser an installed module will use; a test loads every one, so a bad file fails the build's tests, not the user's start. Then that phase's 24 open corrections (the corrections study's count) are written as such files from the start. *Of `module.toml`:* `applications`, `[[rules]]` and `sleep-mode`. `{ message = ... }` is refused until the `locale/` folder exists, in the next step.

   To settle in this step's build:

   - *Rules that change a control never reach Core's focus test.* A test holds that. Qt's application, whose focused state NVDA removes so that false focuses fail the test (`qt.py` 127 to 135), is therefore a `refuse` that restates the test: `qt-application-focus-proves-nothing`, in `sweep/msaa.rules.toml`.
   - *The loader says what each rule costs.* For each rule it logs the moment it is judged and whether it adds a read; a read for controls the rule does not name is refused (section 4). One more fact can turn a `refuse` that costs nothing into a read for every event of a flood. Its message for an unknown fact named `id`, `backend` or `action` says that the line must stand above `[rules.match]`.
   - *`value-from-selection` takes a second request.* Core asks for the first selected item's name after a rule or Core's own choice has given the control the behaviour, together with any relatives. The reader does not do it: which controls have the behaviour is decided by rules, which Core holds, and the name is a call into the application, which should be made only for those controls. A reader that always asked would call it for every list. The price is 1 to 1.5 ms by the old figure, on these controls only. Today's `ValueFromSelection` flag, which the reader works out from the role and class, goes; the plain `HasValuePattern` stays.
   - *`value-after-list-selection` takes no request when the box is focused,* since its value is read as usual. When a list item's selection arrives from the box's process with window class `ComboLBox`, and the box is the focus, Core makes one request: which window is the box's own list, and the box's value now. It speaks the value only if that window is the event's. The reader keeps the mechanism (`GetComboBoxInfo`) and loses the test for Windows Forms, which becomes the rule. That conversion is not written yet (`uia_values.rs`, a `TODO`), so nothing is undone. The rule's own `supports = "selection"` is asked for only when its other facts match.
3. **Extension host, first proof.** Report title, then Explorer's tab switch, about 5,000 lines before the first word. *Of `module.toml`:* `component`, `reads`, `[[commands]]`, `[[hooks]]`, and the `locale/` folder. From here `refuse` can stop a hook that NVDA would still call (section 4): record it in the parity ledger with the first hook, and say it in the guide.
4. **Extension host, the rest for built-ins,** about 4,000: `on-node`, status bar, lists, reload. *Of `module.toml`:* `pass-through`, `[[settings]]`, `reads-settings`, `typing-echo`.
5. **Extension host, for authors,** about 3,500: loading installed files from disk, compiling at install, starting their hosts early, numbered rule sets, `manifest.toml` and packages, install and Extensions dialogs, settings pages, the published SDK and guide. No new part of `module.toml`. Nothing before it needs it, so it can follow browse mode without rework if you move it.

At every step the parser refuses a key it does not know, by name, so a file never seems to work when part of it is ignored.

6. **Synthesizers,** then the **Windows built-ins.** The month calendar and the toolkits need any-application code.
7. **Browse mode:** `browse-mode = "off"`.
8. **After the deadline:** third-party application modules; the speech-text stage, network and data folder; other programs asking Verbatim to speak (ruled); braille and its drivers; the console; and Office's second set, listed whole in `docs/roadmap/office-second-set.md`: acting on controls, setting the focus among it; sending keys; window messages; own windows and controls a module makes up; commands on one control; text supplied by a module, and caret keys; typed characters and caret events; the mouse; packaged sounds and say all; reading every application. The sweep adds to it: send a key, wait until a read differs, the time ends, a key is pressed or a focus arrives, then say which; the control at a place on the screen; and asking Windows again which control has the focus. And:
   - **Timers,** which fire only while the module's application is in front. An hourly chime therefore has no place.
   - **Reading the clipboard.** NVDA's application modules never do; only its own command does, which is Core's.

## 14. What I removed, and what is left out

Removed from the older designs, because I found nothing that fails without it: the `read` request of 18 operations and 16 steps, which returns as its own interface only if a measured hook needs it, and at today's figures none does; four kinds of node handle; hooks nothing waits for (`follow = true`); declaring what cancels a hook (`ends-on`), though `on-cancel` stays because Calculator needs `handled`; a separate `on-focus` hook; the states "draining", "pending" and "rules ready"; the host's report of its handles; the rule actions `veto-focus`, `check-state`, `expansion` and node drops, covered by `refuse`, `trust-focus` or `add-states`; and `clipboard-text`.

Left out, and an author will notice: speaking after the default announcement; Python; settings panels of one's own design; install and uninstall code.

## 15. Contradictions with today's documents

**Settled by a ruling; the document needs correcting**

- `docs/porting/extensions.md` and the extensions design, section 2: both now say that a framework's or application's correction is an extension, but still let NVDA's placement settle any other doubtful case. ADR 0007 has the question in section 2 above instead.
- `extension-host.md` and the extensions design, sections 8, 20 and 23: the listener judges a declared focus veto, and a hook may veto after Core's read. ADR 0007: a rule refuses a focus, Core judges it before the commit, and no code does.
- Extensions design, sections 6 and 8: the listener holds no rules; it already drops by class. There and in `extension-host.md`: a module adds to what events carry and to the registrations. The approved common reads fix both lists, "which no extension grows as it loads".
- `extension-host.md`: Core takes no input until the built-ins are loaded. Here their rules are compiled into Verbatim, and nothing waits for their code.
- ADR 0003: a hook holding the queue gets a short time limit. The later ruling is none.
- ADR 0007, "An extension refuses a focus by a rule that Core judges": needs the clause of decision 2b.
- Security model, A8 and A9, the extensions design and `extension-host.md`: every extension can be off, and repeated host failures turn off all built-in code. Built-ins are always on (ADR 0007).
- Security model, X4: the outpost enforces an extension's limits. Core does. Its list of decisions of 2026-11-06 still has built-ins in the process they serve, which its own X4 and later decisions replace: they run in a host.

**Settled by this proposal, if accepted**

- No matching on relatives (extensions design); `extension-host.md`'s command order; the security model's rule (X4) for when a host ends; and its deadline for each hook (A6, A9).
- The guide's rules only for named applications. The roadmap's "Rules for corrections" now allows every application too, for built-ins; for installed files that is decision 6.
- When the corrections move into rule files, against the recordings (section 10).
- The older documents' `subject`, `normalize-class`, `drop`, `veto-focus`, `notification-id` and `alt-held`: replaced or removed by section 4. NVDA's one user of the Alt key changes the containers announced in the task switcher (`explorer.py` 41 to 45), which is Core's.
- `BehaviourRule` in the code has no matcher and `Rewrite` cannot set a role. Both must change.

**The published Extensions guide is the oldest,** with deadlines and outposts calling hooks. Mark it as out of date now.

**Rulings that new facts challenge.** I have changed none of them: ADR 0003's one read outstanding per extension, and no reading across a built-in's application (decision 8); other extensions' corrections staying out of a read (decision 13); Winamp in scope against "no other process's memory" (decision 12).

## 16. Decisions

### Settled

**By Dickson:** the six rulings of 2026-12-24 (application and framework corrections, recording, corrected reads, braille with speech, the experiment, other programs speaking); and earlier, that Core calls every hook, a hook holding an event cancels that module's running command, waiting has no time limit, guests are Wasm on Wasmtime with built-ins in Rust, each installed extension has its own contained host, capabilities come from imports, and synthesizers are extensions.

**By Dickson, 2026-12-24, on this proposal:**

- Rules are built with their file format from the start: "I'd rather it be built right from the start".
- Built-ins are always on, as in NVDA.
- Command order is NVDA's, as listed in section 5. An application's module beats every general command, Report title included, and an installed global module beats both. The user can still remap.
- The timing experiment is made now. It is done (`crossing.md`).
- A module refuses a focus by rules, not code, judged by Core before the focus is committed (ADR 0007; formerly decision 1 here). A future odd case therefore waits for a Verbatim release. The facts are those of section 4, which the roadmap lists under "Rules for corrections". The web views in wxWidgets applications are not of this kind: they need the focus moved (section 4).
- The common reads' list, to be built when he says so (`docs/roadmap/skeleton.md`).

**By Claude, reversible:** the states in section 8; when one built-in's code is turned off; how long a host stays; numbered rule sets; the order of installed any-application modules; three failures in a minute (security model, A9); compiling at install; starting a host before an event needs it.

### For Dickson, in the order they block work

**Before events and objects**

**2. The rule file format.** *Approved by Dickson, 2026-12-24.* It is a public contract. `rule-format.md` explains it with worked files; section 4 has the full lists. It was then tried on every correction in NVDA, about 280 rules, and each gap found was decided once (`sweep/decisions.md`). *What is left for him* is what that changed in a file, listed in `sweep/for-dickson.md`. The points approved:

- one mistake refuses the whole file, by name;
- one rule may make several changes to one control; a rule on a window or an event does one thing;
- `backend` may be left out, meaning both;
- `kind` is always written in a rule on an event, `"any"` for all;
- the text tests are `prefix` and `contains`, with no regular expressions (`has-word` is new since);
- until 1.0 a name may still change, and built-in files change with it.

**2a. Five additions to what Core asks.** *Recommend yes to all,* now, while they are unbuilt.

*Three to the common reads you approved:* the class name with a followed control's changes, a window's control id, and the parent window's class (section 4). Without them the WPF text view, Media Player Classic and Explorer's address bar cannot be corrected by rules.

*Two answers asked only when a rule names them:*

- **Something inside the object has the focus** (`focus-inside`, MSAA's `accFocus`). One user today, `acrobat-document-before-its-field`; without it you hear Acrobat's document before the form field. One call, for a document or page reported while the focus is already in its window.
- **The child a control names as focused, and if none, as selected** (`active-child`; `accFocus`, then `accSelection` in MSAA, the selection pattern in UI Automation). Five users: HTML Help's index, Qt's lists, the tray's toolbar, MMC's disk view and the sign-in window. One or two calls, and two to check the child named, when such a control takes the focus. Without it the first child in order is still found by listing them, but HTML Help's index is then read keyword by keyword, thousands of calls on each focus.

*Already approved:* whether the object's window has its thread's keyboard focus (`window-focused`). The common reads say that an MSAA focus's read can answer it (`docs/roadmap/skeleton.md`). Three users: Office's dialogs, Outlook's grid and Firefox's embedded objects. It makes no call to the application. The roadmap also lists "whether something inside the object has the focus" among the facts by which a rule refuses a focus (`docs/roadmap/events-objects.md`), but the common reads do not bring it.

**2b. One clause in ADR 0007:** a built-in rule that names only an event's own ids, classes and automation id may be judged by the listener. *Recommend yes.* Core judges every other refusal, and every installed one. The listener already does this for Excel, as NVDA does, and ADR 0003 allows it, terminals' notifications by name.

**2d. Do rules apply to the text of a document?** *Recommended:* "Inside a document only rules whose match names the control's own facts apply, never one with a fact read on demand. In a web page's text only installed rules apply; browse mode's own reading does the built-in corrections there." A large page then costs no further read.

NVDA does two things. *In documents read by UI Automation,* such as Word's, every container met is corrected as a control is, by its classes and its application module (`NVDAObjects/UIA/__init__.py` 836 to 849). *In web pages* its buffer has its own corrections (`virtualBuffers/gecko_ia2.py`, `_normalizeControlField`, 101 to 211) for Firefox and Chromium alike, and neither the classes nor a module reach the text. The web rules in `msaa.rules.toml` are ported from the classes, and the two differ:

- *Region:* the buffer asks for the role landmark or section and no name; the class, and `web-region`, for a name and no role. So a region without a name is "region" as you read the page and not when the focus enters it.
- *Figure:* the buffer asks for the role grouping and the page's role `figure`; the class for the page's role alone, and in Chromium also for a grouping with the tag `figure`.
- *Block quote:* the buffer asks for the tag alone; the class also for the role section.
- *A text that only looks like an edit field:* the buffer makes it plain text in both browsers; the class only in Firefox.
- *The same in both:* article and switch.
- *Only in the classes:* tree grid as a table, a layout table, the toggle button, a grid cell that can take the focus, Google's editable mark, a page list as read-only, and no address for a document.

Browse mode's own reading, ported from the buffer, therefore gives NVDA's speech in the text of a page, the region without a name included. The built-in web rules stay for the focus and for controls read one at a time. Applying them to the text as well would change NVDA's speech.

- *With the recommendation,* what you hear is NVDA's, in pages and in Word. One difference: an extension you install that renames a web page's button renames it in the text too, where an NVDA module changes only the focus.
- *With no rules in any document,* Word's unknown parts would be spoken as "unknown", and Edge's and Chrome's lists read by UI Automation would not say "read only", where NVDA corrects both; and an installed extension's new name would be heard on the focus only.

It must be settled before 1.0: turning it on or off later would change what installed files say.

**Before rules load from installed files**

**2c. Installed rules and hooks never apply to Verbatim's own windows and menu.** *Decided by Dickson, 2026-12-24,* with windows made for extensions left open to them.

**Can wait for the extension host**

Decisions 1, 3 and 4 are settled, above.

**5. What an installed extension may do:** the first list in section 9, with updates that ask again when they add something. *Recommend yes.*

**6. Third parties may write rules for every application,** shown at install as "Changes how Verbatim reads every application". Their code for every application waits for Office's second set. *Recommend yes.* Someone can then fix a toolkit you use without waiting for Verbatim.

**7. While Windows is locked,** the second list in section 9. *Recommend yes.* The price: a module's corrections by code do not apply on the lock screen.

**8. Four changes to ADR 0003.** One read at a time per module instance, not per extension; an event's own job waits for its hook, as it waits for a read; no time limit on that wait, which you have ruled and the ADR still denies; and a global module may declare that it reads the focus or the foreground anywhere, shown at install. *Recommend yes.* A frozen program then does not delay another program's module, and Report title works everywhere.

**9. The API's shape:** handles with functions, names instead of fixed lists, seven plain reads. *Recommend yes.* An extension built for one version keeps loading in later ones. The price is that each read is a separate request; three take 3.3 to 4.8 ms by today's figures, within budget.

**10. Defaults for the first proof only,** back to you before 1.0: `on-cancel` is `pass`; cancelling is cooperative; a guest's processor time is limited; guests get Verbatim's clock, random numbers and log but no sockets; a module may change its own settings; and the 0.x rule. *Recommend yes.*

**11. Packages that hold only speech dictionaries, symbol dictionaries or braille tables.** New scope, each with the phase that reads the file. *Recommend yes.*

**12. Winamp's playlist.** It is in scope today. Reading a track's name means writing into Winamp's memory, sending it a message and reading the memory back (`winamp.py` 107 to 127). *Keep it:* Core gets one neutral operation, "read a structure by window message", for built-ins only, with the message and layout named in the built-in's data. NVDA reads native list views' columns in the same way when it is not inside the application, so the text phase may need the operation anyway. The roadmap plans a restricted token for outposts that stops them writing into other programs (`resilience.md`), so it would need an exception. *Cut it:* shuffle and repeat still work, and the playlist does not speak track names. *Recommend yes to keeping it,* built only once the text phase has settled how list views are read.

**13. A module's own rules count when it reads a control,** as built-in rules do. Another installed extension's never count, and no hook's changes do. *Recommend yes.* Otherwise an author gets back the very bug the module corrects.

**14. After Verbatim crashes twice in two minutes, built-in code stays on** in the last restart. *Cost:* if a built-in's code is what leads Core to crash, the third crash ends Verbatim. *Leaving it out* could keep speech then, but Report title, the clock and the tray lists would be missing, and Verbatim would have a second way of running to build and test. *Recommend yes, stay on:* built-in code runs in its own process, so it can crash Core only through a fault in Core, which is fixed there.

## 17. The weakest parts

- **What a read costs in the program being read is unmeasured,** and is now most of every hook's time. Nor has a real Rust guest been timed.
- **Some facts rules need have no read yet** (section 4), and nothing in this format has met a running application: every rule was written from NVDA's source.
- **Two mistakes load without a word:** a misspelt program name and a misspelt window class. Neither can be checked, since the program may not be installed. The focus report shows both names as Verbatim sees them.
- **A sound on every focus, speech history and anything timed** have no place yet.
- **Rules may still creep towards a language.** Refusing a focus alone took five facts beyond the object's own, and Office's dialogs an action with one user. The limit depends on review.
- **Some corrections fit awkwardly.** Office's placeholder menu item climbs up to four parents, while a redirect goes one step, so it takes a hook, and its trusted focus stays in the reader's code. Which interface reads Word, Excel's cells and Chromium depends on settings and stays Core's.
- **Calculator may need no name-change hook.** NVDA by default registers only selectively for such events on Windows 11 22H2 and later (`UIAHandler/utils.py` 407). Listen to NVDA first.
- **REVIEW.md's tables are still owed:** Decisions for the two reader moments before the rules are built; Order, Failures and Lifetimes before the host is.
