# Changes and selection

What is spoken when something changes on or near the focus: names, menus, toggles and negated states, state changes, tree item counts, selection, controlled lists, suggestions, and values.

### Name change on the focus

NVDA: when the focused object's name
changes, the new name alone is spoken, queued behind current
speech; a name change on any other object, including an ancestor
of the focus, is silent ([Event handling](../nvda/events.md), "The focus
gate" and "Foreground windows"). Verbatim: the new name alone is
spoken at `Queued` priority, only for the focused node, when it differs
from the name last spoken of it, which a repeated report of the focus
does not move and a spoken report of the focus does, as NVDA remembers
every property it speaks of an object whatever the reason. A state change of an ancestor is compared with the states
last spoken of it, which an ancestor that was the previous focus keeps
from when it was spoken as the focus.
**matched (unverified)**.

### Entered menus

NVDA: when focus newly enters a menu bar, a popup
menu, or a menu item as an ancestor, speech is cancelled and the
ancestor is not announced; the focused item is announced as usual.
NVDA cancels as it reaches the menu among the entered ancestors,
outermost first, so a container entered outside the menu in the same
focus change is cut off too, as Windows 11 Notepad's "Popup window" is
on Alt+F ([Event handling](../nvda/events.md), "The focus gate").
Verbatim: entering one cuts speech (`Effect::StopSpeech`) at its place
among the entered containers, and it is not announced.
**matched (unverified)**.

### Menu popup announcements

NVDA: menu events with fake-focus
fallback ([MSAA and winevent handling](../nvda/msaa.md)). Verbatim:
NVDA's menu rules run in the outpost's worker. Within a batch, focus
events are handled first and the newest menu opening from each
backend last; a menu opening is ignored if a focus in the batch
already put focus on a menu or menu item, and otherwise becomes a
focus on the popup menu, so the reducer receives only focus events
for menus. A menu closing, menu mode ending, or the Alt+Tab
switcher closing anywhere on the desktop is forwarded by the focus
listener to Core 50 milliseconds later, with the time it closed; unless
a focus observed after the close has been applied by then, Core asks
the application in the foreground for its real focus, as NVDA's fake
focus reads the focus from the foreground window when no focus followed
the close. Focus usually returns to another application than the one
that owned the menu, which a check inside the menu's own outpost
could not see. A menu start's or popup start's object is its event's
own, with no redirect to the child its `accFocus` names, as NVDA builds
it from the event alone (`IAccessibleHandler/__init__.py` 942 to 973; its
redirect is only a focus event's, 741 to 757): a popup whose item
already has the focus is read as the popup, a menu popup, and spoken as
the menu, not refused as no menu popup (Dickson, 2026-11-18; mockapp's
`a_menu_start_on_a_popup_with_a_focused_item_reads_the_popup`).
**matched (unverified)**.

### Toggle button role and "pressed"/"not pressed" wording

Toggle button role and "pressed"/"not pressed" wording (UIA Toggle
pattern on a Button; no separate Switch role). NVDA: UIA
detection. Verbatim: **matched (verified)** (a cross-process test).

### Negated states

"not checked", "not pressed", and "not selected", by
the rules in "Which states are spoken, and in what order" in
[Speech](../nvda/speech.md). Verbatim: **matched (unverified)**, checked
against NVDA's source; it needs a live NVDA comparison across roles.

### State changes and the focus line

NVDA's `event_stateChange` speaks for its focus or any of its focus's
ancestors, judged by instance (`NVDAObjects/__init__.py` 1343 to 1352).
For UI Automation, the handler gives a change to the focus's own
instance when the event is delivered, before its queue runs
(`UIAHandler/__init__.py` 1007 to 1018, and 806 to 818 for automation
events such as an element selected); `setFocusObject` keeps that
instance as an ancestor of a new focus inside it (`api.py` 80 to 141).
So two versions of the focus decide a UI Automation state change: the
focus when it was delivered, and the focus line when it is handled. An
element selected inside an object the focus controls, and a list item's
value change on its combo box, are judged by the focus at handling alone
("Selection announcements", "A combo box's value from its selected
item").

Verbatim: **matched (unverified)**. Core names the two versions: the
line at arrival, when the tell joins its event queue, and the line at
its turn, the committed focus and its kept ancestors when the entry
runs. Each UI Automation change and selection records, as it joins,
whether its element was on the line then:

- an outpost's change: the committed focus, a kept ancestor, or the UI
  Automation focus whose completion is out (the focus in flight). The
  outpost tells only elements it follows, and registers a new focus as
  its completion reaches it, so a change on the focus in flight was
  raised after that, when NVDA too hears it, read into the focus or
  given to it;
- the listener's selection: the committed focus alone, as NVDA's
  handler gives the event to its focus; listener tells share one pipe
  with the focus tells, so their arrival order is the order they were
  delivered.

The state speech of a UI Automation property change or selection, and a
description change, is given only when both hold:

| At its turn | On the line at arrival | Not on the line at arrival |
| --- | --- | --- |
| The committed focus | spoken as the focus's change | silent |
| A kept ancestor | spoken as the ancestor's change | silent |
| Neither | silent | silent |

A merged property change takes the newest tell's fact. An ancestor's
change is compared with the states last spoken of it, which an ancestor
that was the previous focus keeps from when it was spoken as the focus.
Sequence: list item X is the focus; the application focuses button Y
inside X, then selects X. NVDA says Y, then "selected"; Verbatim says
the same, X being the committed focus when its selection arrived and
Y's ancestor at its turn. Every other outcome of a selection or change
keeps its own rule: an item the focus controls, the combo box value
paths and the suggestions sound. The narrow ordering rule still judges
the committed focus's waiting state changes before a focus inside it
("A combo box opened into its list").

### State changes after the focus has left

NVDA speaks a state change only on its focus line when it handles it,
and its focus changes when it handles the focus event, in the order the
events came ("The focus gate" in [Event handling](../nvda/events.md)).
An MSAA change and the focus reach Core on the listener's one pipe, in
the order they were raised, so Core judges them as NVDA does: captured
on File Explorer's Properties sheet (2026-11-19, five runs alike),
Space on Apply raises Apply's state change, disabled, a focus with no
window, and the focus on Read-only within a millisecond, and NVDA says
"unavailable", "General, property page" with the page's text, then
"Read-only, check box, not checked, Alt plus, r"; Verbatim says the
same, whatever Apply's own focused state.

A UI Automation change comes from the outpost following the element and
the focus from the listener, two processes with no order between them,
so the change can reach Core before a focus raised before it. Its states
come from the event's cache, taken as the application raised it: a
committed focus that reported itself focused, and whose change's states
lack the focused state, had lost the focus when the change was raised,
so the focus came first, and the change is not spoken (its states are
still kept). Captured on a WPF window (2026-11-19, five runs alike):
Apply's click disables it and focuses OK, and WPF raises OK's focus
first; NVDA says "OK, button" alone, and so does Verbatim, in either
order of arrival. A control that never reports the focused state is
unaffected. A focus that has expired is not spoken for either: the
focus listener drops a focus that lost the keyboard focus before it
was read, so it never becomes Core's focus, as the Control+Tab case in
[terminals](terminals.md) records. **matched (unverified)**.

Different, decided without Dickson under his rule to match NVDA unless
that is proven impossible (2026-11-19), since two orders across the two
pipes cannot be matched without NVDA's single queue:

- an application that drops a focused UI Automation button's keyboard
  focus before raising a change that comes first, where NVDA says
  "unavailable", "OK, button", and Verbatim "OK button";
- a change raised just after a new focus whose tell reaches Core before
  that focus is committed, spoken as the old focus's or an ancestor's,
  where NVDA, given it after its focus moved, is silent.

### A description change

NVDA drops a description equal to the name only when it speaks an
object for another reason than a change (`speech/speech.py` 752 to
757). Verbatim: a description change on the focus is spoken, the new
description alone, queued, when it differs from the one last spoken of
it and has text, even when it repeats the name; a focus announcement
still leaves out a description equal to the name. **matched
(unverified)**.

### The number of items an expanded tree view item holds

NVDA follows
"expanded" on a Win32 tree view item that has just become expanded
while it is the focus with the number of its children, "52 items"
("How many items an expanded tree view item holds" in
[Speech](../nvda/speech.md)). Verbatim: the outpost counts a
`SysTreeView32` item's children with a state change that leaves it
expanded, and Core speaks the count when the change makes the focus
expanded. **matched (verified)** (the `theme_panel` scenario).

### Selection announcements

Selection announcements (a focused list's selected item; changes
while focus stays on container; combo box exclusion). NVDA has no rule
that speaks a newly selected item while focus rests on a list or tab
control; its base `event_selection` speaks only a selection inside an
element the focus controls, and every other selection is a change of
state, spoken only for the focus or its ancestors. Selecting the focused
item itself is such a change of state, and Verbatim speaks it
("selected"), as NVDA does ([verbatim-core](../../books/dev/src/reference/crates/verbatim-core.md)).
Verbatim: selection events take NVDA's rule (Dickson, 2026-11-15),
judged in Core at the event's turn against the committed focus: a UI
Automation selection on the committed focus or a kept ancestor is its
change of state, judged on the states its event carries, by the arrival
rule of "State changes and the focus line"; any other, and every plain
MSAA selection, has Core ask for the item with the committed focus's
controller-for relation read live, and an item that is an object the
focus controls, or inside one, is spoken as a focus, while any other is
a change of state of the selected object, spoken only on the focus or an
ancestor (`books/dev/src/reference/crates/verbatim-core.md`, "Focus, events
and objects", its selections). Each selection is handled in turn: two selections of one
item the focus controls each speak it, the second cutting the first, as
NVDA cancels speech and reports the item for each (`NVDAObjects/__init__.py`
1314 to 1338). **matched (unverified)**. A focused list's selected item is
not said with the focus, as NVDA says "Fruits list" (Dickson,
2026-11-17), and neither reader reads it: only the selected item that is
a combo box's or a looping selector's value is read with its focus.

### A selection container's selected item through UIA

NVDA reads `SelectionPattern2` where the provider has it, and counts a
provider without it, or a failing selection container, as no selection
without cutting focus speech short ([The UIA client](../nvda/uia.md),
"Element wrapping"). Verbatim: **partial**. Matched for the selected
item that is a focus's value (below, "A combo box's value from its
selected item"): the first selected item from `SelectionPattern2`'s
`FirstSelectedItem`, classically and in the focus's remote program, and
the `Selection` pattern for a provider without `SelectionPattern2`; any
failure is no selected item and the focus is still reported. Verbatim reads the selection from the
container, so the item's own selection container is never read. Not
yet built: NVDA's use of `ItemCount` to leave "selected" unsaid on a
focused selectable item (a cell, a header) that is the only one
selected, which Verbatim's reducer does not apply; Verbatim leaves
"selected" unsaid only for list items, tree items, menu items, rows,
and check boxes, whatever the count.

### Selection in a list the focus controls

Selection in a list the focus controls (search suggestions and
results). NVDA: when an item is selected inside an element the focus
names in its UIA ControllerFor relation, NVDA reports that item as it
reports a focus, without moving focus; this is how it reads the Start
menu's search results and the Settings app's search suggestions as the
user types and arrows ("Selection in a list the focus controls" in
[Event handling](../nvda/events.md)). Its test walks up from the
event's element to an element the relation names (`isDescendantOf`,
`NVDAObjects/UIA/__init__.py` 2444 to 2463). Verbatim: **partial**.
UIA suggestions match, verified for the arrows and the first suggestion
by reducer tests and the `settings_search_suggestions_reentered` scenario: "sound"
typed in one injection gives each character's echo, "Suggestions
available" cut off by the first suggestion, and the suggestions as Down
Arrow twice and Up Arrow move through them, as NVDA says them in the
scenario's comparison (NVDA alpha-58022, the pin), apart from the
differences below. The scenario's expectations take the list's size and
its first three names from the agent, read through UI Automation once
the list is open, since Settings' search index differs between
editions. It is local-only, because Settings sometimes replaces the list
as it opens, after raising the first selection, so that nothing is said
of it, below, and on GitHub's runner "Suggestions available" played to
completion ([the end-to-end guide](../../books/dev/src/how-to/e2e.md),
the local-only scenarios). Start's results
that are in a Chromium document NVDA reads through IA2 are not yet
built; they belong to the phase that implements IA2 (the browse phase).

Verbatim reads the relation live for each selection event, as NVDA
reads it (Dickson, 2026-10-10): Core asks the focus listener to read the
selected item and its outpost to complete it, and the completion reads
the committed focus's controller-for relation and answers whether the
item is an element it names or inside one, from which Core judges. A
relation read that fails, as one timing out does, answers the whole read
not there and nothing is said for that selection, as NVDA's COM error
from `controllerFor` ends its whole `event_selection`, the state change
included (`NVDAObjects/__init__.py` 1314 to 1340; its UIA
`_get_controllerFor` catches only `KeyError`, `NVDAObjects/UIA/__init__.py`
2465 to 2482).
NVDA's results captured on mockapp's list fixtures (2026-11-09):
a selection of the controlled list itself says "Suggestions list selected",
as NVDA's `NormalizeElement` answers the element itself
(`NVDAObjects/UIA/__init__.py` 2444 to 2461); a selection in a second
controlled element says "Elsewhere", the event's element being reported,
and a selection in a list the focus no longer controls says nothing. A
selection left stale by a replacement of the list, the first or a second,
says nothing, since its element is in none of what the focus controls; a
selection of the replacement item is an ordinary one, "Sound settings  1
of 2". A mockapp test pins these through a real outpost
(`crates/mockapp/tests/controller_for.rs`, mockapp's `replace-items` and
`set-controller-for`). A
capture of 30 searches for "sound" (2026-11-03) also found, in 5 of
them, a moment of about 90 ms after the first selection when the list
had no children and its current selection had no name and no position,
before all 22 items appeared together with a `ChildrenBulkAdded`
structure change; read then, the item would be said as "list item".
No such reading was seen with Verbatim running: 20 runs of
the search scenario (`settings_search_suggestions`, since merged into
`settings_search_suggestions_reentered`) each said "Sound settings 1 of 22", so
nothing in Verbatim waits for the list to fill (Dickson, 2026-11-03).
For each arrow NVDA queues the search box's line ("A caret key that
moves nothing" in [text](text.md)) and cuts it off with the suggestion
as it reports it, about 100 ms after the key, once its script ends.
Verbatim does the same: the selection's event waits behind the key in
Core's event queue, so the key's line is said and then cut off by the
suggestion.

Different: the first suggestion, which Settings selects itself as its
list opens, is spoken by NVDA with the name its event's element carried,
which Settings has not set yet ("list item 1 of 22"), and by Verbatim
with the name read when the selection is handled ("Sound settings 1 of
22"), since NVDA's word tells the user nothing (Dickson, 2026-10-20).
Core takes, for a selection's item, the name the listener's read
reads afresh as it walks the item's ancestors, which the read's fresh
cache request already carries, so it costs no call; every other read
Core speaks keeps its event's cached name. mockapp's
`a_selection_whose_event_carried_no_name_is_said_with_the_name_read`
(`crates/mockapp/tests/controller_for.rs`) pins it in the recorded order:
the event's cache without a name, the listener's check, the name set,
then Core's read.

### Suggestions appearing and going away

NVDA: when the ControllerFor
relation of a focused editable field or search field changes, NVDA
plays its suggestions-opened sound if the field is the focus and now
names elements, and its suggestions-closed sound otherwise
([Event handling](../nvda/events.md), "Selection in a list the focus
controls"). NVDA plays either only from a suggestions field
(`InputFieldWithSuggestions`, `NVDAObjects/behaviors.py` 205, 231 to
236); any other object's change does nothing. Verbatim: the outpost
follows ControllerFor on the focus, reads it live for an element with a
text pattern or the automation id "SearchTextBox" or "TextBox", and
Core plays the suggestions-opened or suggestions-closed indication. A
change told of an element that is no longer the committed focus plays
the suggestions-closed indication with no read when its tell, from the
event's cache, says the element has a text pattern or one of those
automation ids, and nothing otherwise. NVDA's editable-text condition also asks
for navigable text or a text selection; Verbatim takes the text pattern
alone. Help text changes on the focus are followed too, and spoken as
NVDA speaks a description change. The item status is not followed:
NVDA's own handling of it is in app modules only.

As its suggestions open, Settings' search box raised its ControllerFor
change twice, 45 to 60 ms apart, in both runs of the two search
scenarios on 2026-11-19 (`settings_search_suggestions`, since merged into
`settings_search_suggestions_reentered`, and the latter) (their flight recorders: two Suggestions changes, each
read open), and Verbatim plays the suggestions-opened indication for
each, as NVDA does: `event_controllerForChange` plays it whenever the
field is the focus and `controllerFor` names elements
(`NVDAObjects/behaviors.py` 231 to 236), `controllerFor` is read live,
not from the base cache (`NVDAObjects/UIA/__init__.py` 2465 to 2467),
and `eventHandler.queueEvent` queues each change with no check for a
repeat (`eventHandler.py` 48 to 67). The scenarios expect
both sounds. **matched**.

A limit (Dickson, 2026-11-19): the first suggestions-opened sound comes
before Settings' "Suggestions available" notification, which NVDA's
capture says first. The notification reaches Core from the listener,
after its check walks to the window in Settings, about 70 ms after it
was raised; the ControllerFor change comes from the outpost at once,
and Core's live read of the relation answers open before the
notification arrives. Tells from two processes have no order between
them (ADR 0003's limit on the order between the listener's and an
outpost's events). The scenarios expect the sound, the notification cut
off by the first suggestion, the second sound, then the suggestion.

Settings' search box
sometimes raises its ControllerFor change twice, about 5 ms apart, as
its suggestions close, and both readers play the suggestions-closed
sound for each change they receive: NVDA plays it whenever the field is
not the focus or names no elements, and its UIA debug log received the
duplicate after one Escape of three
(`target/e2e-evidence/m42-desktop-2-2026-10-22/part3a-nvda-1.log` to
`-3.log`, read from the line each `.startline` file gives); both enable
UIA's event coalescing, so only how often Settings' duplicate arrives
differs. `settings_search_suggestions_reentered` accepts the second
sound as an optional utterance. **matched (unverified)**.

### Value change on focused node speaks bare value

Value change on focused node speaks bare value (slider drag), not
for an edit field or document, not when unchanged, and not for a role
that never speaks its value. Verbatim: **partial**. The bare value is
matched, checked against NVDA's source. A progress bar's value changes,
focused or not, by NVDA's progress bar behavior ("How a progress bar
reports its value" in [Object model](../nvda/object-model.md)), are
matched for MSAA (reducer tests and the `msaa_events` mockapp test).
Verbatim's progress indication, a tone by default (D12), is given once
the percentage moves by a percent from the last one indicated at that
place, and the value is not spoken; an off-screen or invisible progress
bar, or one whose value is no number, is an ordinary value change.
Different: a theme that reports the indication as speech speaks it at
the same one-percent interval, where NVDA's speech mode speaks every
ten percent.

Progress bars that are not the focus: NVDA follows every UIA range value
change desktop-wide and drops all but a progress bar's, makes an object
for every classic value change, and beeps for a bar in the foreground
(its window the foreground window or beneath it, asked of Windows as the
event is handled) or, with `reportBackgroundProgressBars` on, anywhere
(`NVDAObjects/behaviors.py` 41 to 86, `NVDAObjects/window/__init__.py`
295 to 297). Verbatim: the same, decided in Core at the change's turn in
the event queue (ADR 0003, "Progress bars"). The listener tells every
classic value change, and Core, for one read through MSAA, accepted and
in the foreground by its tell's own relation or with the setting on,
asks the listener to read the object's role, value, states and place,
outside the queue, under its ordinary due time; a UI Automation bar's
change, kept by its cached control type and provider and dropped off
screen in the listener's callback, is told with its percentage and place
from its event's cache and played at its turn when Core judges its
window native. Core keeps every change at one place to one percent.
`report_background_progress_bars` is false by default and has no place
in the dialog until the product phase's settings. A focused bar's ordinary value change is
silent when its value is a number and it is on screen, heard only as a
bar; off screen or with no number it is an ordinary value change.
Verbatim does not read a value change on the readers' last focus whose
role is known and is no progress bar, where NVDA makes the object and
then redirects the event to its focus object; the speech is the same.
A bar read of an application that hangs during the read holds that
application's reading thread, so its next focus can be announced up to
11 seconds late, where NVDA's one thread waits on every read; "not
responding" plays if it is the application in use (Dickson, 2026-11-21).
A UI Automation bar in a window of a class NVDA reads through MSAA is
heard once, from its classic value change, as NVDA's native-element test
drops its UI Automation event (source-derived, approved by Dickson on
2026-11-21).

### A combo box's value from its selected item

NVDA: a UIA combo box without the `Value` pattern, and a list whose
class name contains `LoopingSelector` (a time picker's), has as its value
the name of the first item its `Selection` pattern holds; when an item
that does not have the focus changes state, or is selected, while its
parent is such a focus, NVDA raises a value change on the focus, so the
new item is spoken as the focus's value. NVDA reads the combo box's
current selection when it handles the event
(`ComboBoxWithoutValuePattern._get_value`, `NVDAObjects/UIA/__init__.py`
2762 to 2767), and also takes the items' added-to and removed-from
selection events.

Verbatim: **matched (unverified)**: the expectation is from NVDA's
source (`NVDAObjects/UIA/__init__.py`, lines 1380 to 1392, 2746 to 2767
and 2786 to 2800), with no capture of a real such combo box or time
picker. The focus is read with its first selected item's name as its
value, and the listener's selection event for a child of such a focus is
reported as a value change of the focus, which the reducer speaks as it
speaks any value change on the focus, the bare value (mockapp's
`combo_box` tests). The one search that finds the item among the focus's
children reads with it its name and whether it has the keyboard focus,
both as they are then, as NVDA reads them live when it handles the
event: an item with the keyboard focus is no value change and is said by
its focus alone, and the value is the item's name as found, never the
event's cached name, which can be empty for an item an application names
late. The added-to and removed-from selection events are not subscribed
to (`docs/parity/backends.md`, "UIA event registration").

Different: the value is the event's item, so that each item the user
passed is said, as each arrow's answer. When two quick arrows on a
collapsed combo box select A and then B before A's event is handled,
NVDA says B for both events and Verbatim says A, then B.

The Settings app's combo boxes take this path: checked live on Windows
build 26200, every combo box on its Display, Mouse, Date and time,
Language and region, and Colors pages has no `Value` pattern, and
arrowing the collapsed "Show additional calendars in the taskbar" combo
box raises an element selected event on the new item, which Verbatim
speaks as the combo box's value, "Simplified Chinese (Lunar)", and back,
"Don't show additional calendars".

### A combo box with the `Value` pattern whose items give its value

NVDA: the value change above is a rule of `ListItem`, NVDA's class for a
UIA list item control type, and has two more cases.

- A list item without the focus whose parent is the focus, when the
  parent has the `Value` pattern (read from its cache) and its window's
  class begins with `Windows.UI.Core`, for a combo box that does not raise
  value changes of its own (`ListItem.event_stateChange`,
  `NVDAObjects/UIA/__init__.py` 2786 to 2800, NVDA issue 6337). The
  parent need not be a combo box. Like the first rule, it fires on the
  item's selection, which NVDA's `event_selection` ends with a state
  change (`NVDAObjects/__init__.py` 1339).
- A classic .NET Framework Windows Forms combo box
  (`_NetFrameworkWinFormsComboBox`, lines 1387 to 1399 and 2734 to 2744,
  NVDA issue 17454): a combo box from framework `WinForm`, whose window's
  class normalizes to `COMBOBOX`, whose provider description names
  `System.Windows.Forms, Version=4.0.0.0`, with the `Value` pattern and
  without the `Selection` pattern. Its drop-down list is a window of its
  own, class `ComboLBox`, whose items are not its children, and it raises
  no value change when its selection changes. The object asks for the
  element selected events of its process's `ComboLBox` windows whatever
  the foreground (`requestEvents`, the acceptance test's rule 2). When a
  list item is selected (`ListItem.event_UIA_elementSelected`, lines 2770
  to 2784), NVDA first handles the selection as any other, then, when the
  focus is such a combo box in the item's process, the item's window's
  class is `ComboLBox`, and `GetComboBoxInfo` on the focus's window names
  the item's window as its list, raises a value change on the focus.

Verbatim: **matched (unverified)**, from NVDA's source, with no capture
of such a combo box. The item's role must be a list item. For the
`Windows.UI.Core` case, Core asks the committed focus's outpost one read
of the focus's `HasValuePattern`, `WindowClass` (its own or nearest
window's class) and `Value` when such an item's parent is the focus and
its value is not its selection's, and speaks the value as a value change
when NVDA's condition holds; NVDA reads the first two from its cache with
no call. For the Windows Forms case, a selection from a `ComboLBox`
window of the committed focus's process while the focus is a combo box
makes Core ask the focus's `ComboBoxList`, which the outpost answers with
`GetComboBoxInfo`'s list only for such a combo box; with an answer, the
selection is taken whatever the acceptance test says, handled as any
other, and an item in that list gives the focus's value change, its value
read live. Different in form: NVDA takes these events from the time such
a combo box is first made, Verbatim only while the committed focus is a
combo box of their process; while another object is the focus, a
selection NVDA takes says nothing unless the focus controls the list,
which no application is known to do.

### A combo box opened into its list

NVDA, captured on 2026-10-21 (NVDA alpha-58022, the pin), arrowing the
Settings combo box "Show additional calendars in the taskbar" after
Alt+Down Arrow, says "expanded" at Alt+Down Arrow before the first item,
and each item by its focus, "not selected" included
(`target/e2e-evidence/fixes-round-eight-2026-10-21/nvda-expanded-combo-box-capture.txt`).
Verbatim: **matched (verified)**, from that capture (the
`settings_combo_box_expanded` scenario). Expanded, the items take the
keyboard focus as they are arrowed, and each is said once, by its focus
("Simplified Chinese (Lunar) not selected 2 of 3"), with no value change
(`target/e2e-evidence/fixes-round-six-2026-10-21/settings-combo-box-live-check.txt`).
Settings raises the combo box's expand state change before the item's
focus, from 0 to 2 ms before it. The change is told by the outpost
following the combo box and the focus by the focus listener, two
processes with no order between them, so when the item's focus read
completes with the committed combo box among its ancestors, the focus
job first runs every waiting item of the combo box's watch, the watch
pump, then takes the focus (`books/dev/src/reference/adr/0003-readers-tell-core-asks.md`,
"The narrow ordering rule"), and Verbatim says "expanded" there too. A change that reaches
Core only after the focus has been taken is said after the item, as an
ancestor's change.

### What an accepted MSAA change reads

NVDA: a name, description, value,
or state change on its focus or an ancestor reads only the property its
event names, of the object it already holds, whose class was chosen
when the object was made; a progress bar's value change reads its
states, value, and location. Verbatim: the same, once the object is
known by its identity to be the focus or an ancestor; the rules of a
full read that depend on the object's role (a list view item named by
its columns, an edit field in a labelled combo box nameless, a tree
view item's check state, a multi-line edit control) take the role the
outpost last read it with. A provider that changes two properties under
one event is heard as NVDA hears it, the second change only with its
own event. **matched (unverified)**.

### State-change diff announcements

State-change diff announcements (gained states; lost states spoken
by their absence, including half checked becoming "not checked"), by
"Which states are spoken, and in what order" in
[Speech](../nvda/speech.md). Verbatim: **matched (unverified)**,
checked against NVDA's source.
