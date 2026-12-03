# Object navigation and review

Object navigation, the navigator and review cursor, and the commands that report and review objects.

### Navigation tree shape

NVDA default: simple review on (filtered
tree, [Focus and the navigator](../nvda/focus-and-navigator.md)). Verbatim: full tree,
matching NVDA with simple review off, the project's stated
baseline (maintainer decision). **matched
(verified)** against that baseline; simple-review-on filtering is not
planned (revisit only if the baseline changes).

### The API at a window boundary

NVDA: an object reached by navigation, or
as a focus ancestor, in a different window is read through that
window's API (`correctAPIForRelation`): an MSAA object in a UIA window
becomes the window's UIA element, and a UIA element that is another
window's root, in an MSAA window, becomes that window's MSAA object.
Verbatim: **matched (unverified)**, for object navigation and for
focus ancestry in both directions. Checked live in Notepad's Save As dialog:
the file name box's ancestry continues through the shell's UIA view,
and navigating to its parents switches to UIA there. Where a
focus's MSAA walk crosses into a UIA window, the window's element is
presented by NVDA's rule for a UIA object, as every UIA ancestor is:
only when it is presentable by role, name, and description and UI
Automation counts it both a control and content.

### Navigator follows focus; review follows navigator

NVDA coupling
rules ([Review modes](../nvda/review-modes.md)). Verbatim: **partial**.
The follow-focus default is matched, unverified. Following the caret
(on by default) is implemented in Core, and its toggle, Verbatim+6, says
NVDA's "caret moves review cursor off" and "caret moves review cursor
on", **matched (verified)** against an NVDA capture in the Windows Forms
text box (2026-11-03) and pinned by `text_box_review_cursor` and
`notepad_review_cursor`; `followMouse` is
not yet built (unscheduled). NVDA's "review cursor follows focus"
setting (on by default) has no counterpart yet: Verbatim always follows
the focus, and the setting is part of the product phase's settings.

### Report current object

report / spell / copy on 1st/2nd/3rd press.
NVDA: script repeat counting ([Keyboard input](../nvda/input.md)), reading
the object live. Verbatim: **matched (unverified)**. A navigator on the
focus is the committed focus itself, as NVDA's navigator is its focus
object (`api.py` 189 to 190), so the report reads the focus's node live
and what it says becomes what was last spoken of the focus, as NVDA's
query writes the object's property cache (`speech/speech.py` 770 to
773). A node navigation reaches is a separate object, even the focus's
own, as in NVDA. A UI Automation value change raised before such a live
read of the focus was sent says nothing, since the read already spoke a
newer value, where NVDA reads the value live at the change and finds it
spoken (`NVDAObjects/UIA/__init__.py` 1172 to 1184; Claude,
2026-11-27). The spelled
text and the copy wording are covered under the messages entries below.
An object with text (an edit field, a document, a terminal) spells and
copies its name followed by its selected text or the line at its caret,
as NVDA does ([Speech](../nvda/speech.md), "What an object with text
says"), checked against NVDA transcripts in Notepad.

### Review after a silent re-take

NVDA has no re-take: its navigator stays the same focus object, and its
review position stays where it was. Verbatim: **different**, pending
Dickson (Claude, 2026-11-27). A silent re-take in a live outpost that
reads the same focus under a new node keeps the navigator on the focus;
a review position in the old node's text, whose anchors name that node,
starts again at the caret, while flat review and review at the caret
keep their place.

### Report focus

Report focus (NVDA+Tab, every layout): the focus object reported as a
query on the first press, its text included as on focus; its name
spelled on the second press ("blank" with no name), and spelled with
character descriptions on the third and later; "No focus" with none
([Focus and the navigator](../nvda/focus-and-navigator.md), "Reporting the
focus"; `globalCommands.py`, `script_reportCurrentFocus`, which speaks
`getObjectSpeech` of `api.getFocusObject()` for the query on the first
press, `speakSpelling` of its name after, and "No focus" when the focus
object is not an NVDA object). Verbatim: **matched (verified)** on
Verbatim+Tab, checked live in Windows 11 Notepad against an NVDA
transcript: both say "Text editor document focused" and the line at the
caret, NVDA in one utterance and Verbatim in two, the line as its own,
as for any focus with text (pinned by `notepad_editing`).

Verbatim+Tab reads the committed focus's node live, as NVDA+Tab reads
its focus object (Dickson, 2026-11-15; [ADR 0003: Readers tell, Core
asks](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md),
"What Verbatim keeps beyond NVDA"): the press is an entry of Core's event
queue, and at its turn one request reads the node's properties, which are
spoken, the object then its line, and never taken as Core's focus. Each
press waits its turn, so a press made before a focus arrived reads the
old focus, as NVDA runs its script after the focus queued before it, and
two presses give two announcements. With no committed focus Verbatim
says "No focus" and asks nothing; any outcome but an answer says nothing,
and a window found hung plays the not-responding sound. Core's
`report_focus_tests.rs`: `it_reads_the_committed_node_live_and_speaks_it_with_its_line`,
`with_nothing_committed_it_says_no_focus_and_asks_nothing`,
`a_node_not_there_says_nothing`, `a_hung_window_plays_the_sound_and_says_nothing`
and `it_leaves_the_navigator_where_it_is`.

### Review and navigator messages and repeated presses

Review and navigator messages and repeated presses (the list in
[Review modes](../nvda/review-modes.md), "Reading commands built on
review"). Verbatim: **matched (unverified)**: the edge messages
("Top", "Bottom", "Left", "Right") with the unit read again, character
motions kept within the line, "blank", the current line or word spelled
on a second press, the current character's code on a third, "space" in
spelling, report current object spelling the name and value, "Move to
focus", "No navigator object", and activation saying "Activate" or "No
action" after walking up the parents. A copy says "Copied to clipboard:"
with the text (its length from 1024 characters on) after reading the
clipboard back, or "Unable to copy". The current character's description
on a second press and the current line or word spelled with
descriptions on a third come from the
English character table in `verbatim-i18n` (the phonetic alphabet, spelled as NVDA spells it, "Alfa" and "Xray"), and
a punctuation character spoken on its own or spelled is named from the
same table ("comma"). Raised pitch for
capitals (not checked by ear): spelling
and reading a single character speak an uppercase letter with the pitch
setting raised by 30 and then restored, for every synthesizer, where
NVDA by default raises it only for a synthesizer that supports pitch
commands and gives any other no pitch change ([Speech](../nvda/speech.md),
"Capitals when spelling"; `PitchCommand` in `speech/speech.py`);
the offset is not yet configurable, and saying "cap" or beeping for
capitals is not offered. eSpeak NG and OneCore speak the pitch change
within one synthesis, as SSML prosody written as NVDA's drivers write
it, so a capital brings no pause; a synthesizer that cannot is given
the change as a pitch setting between separate synthesis calls, which
can leave a short pause. A character is composed (NFC)
before its case is judged and before the table is looked up, so "E"
written with a combining acute accent is spelled as the capital "É",
and a capital is a character with some uppercase letter and no
lowercase one, so a capital with accents that have no precomposed form
is still raised. A capital's description is its small letter's by the
text's language, so Turkish İ is described as i, and the table names
the ideographic space (U+3000).

### Toggle key announcements

Toggle key announcements ("caps lock on", "num lock off", "scroll lock
on") when a lock key reaches the operating system, including Caps Lock
passed through by a double tap of the Verbatim key. NVDA:
`KeyboardInputGesture.reportExtra`. Verbatim: **matched (verified)**,
checked live with Num Lock, and pinned by the
`lock_key_announcements` scenario with Scroll Lock. The
Verbatim key passed in share mode is not announced: the screen reader
behind Verbatim decides whether it reaches the operating system and
announces its state itself.

### Parent/next/previous/first-child moves with edge reporting

Parent/next/previous/first-child moves with edge reporting ("no
parent" etc. spoken, not silence). An MSAA `accNavigate` result that is
the same COM object counts only when its child id moves the right way,
as NVDA's `_get_next`, `_get_previous`, and `_get_firstChild` check
(Verbatim compares canonical `IUnknown`s where NVDA compares interface
pointers). The settings dialog's rate slider answers next and previous
with itself; another object, such as a
windowless sibling in the same window, is a real neighbor, except that
a first child must be in the object's own window or one inside it, and
an object whose `accNavigate` finds no first child is asked for its
children (`AccessibleChildren`), both as NVDA does. Verbatim: **matched
(verified)**; no NVDA wording comparison has been made.

### Sibling navigation resolving back to self reported as edge

Sibling navigation resolving back to self reported as edge
(MSAA `accNavigate` quirk). NVDA: fallback heuristics
([MSAA and winevent handling](../nvda/msaa.md)). Verbatim: **matched (unverified)**.

### Windowed MSAA children navigated through the window hierarchy

NVDA: same strategy. Verbatim: **matched (verified)** (msinfo32
E2E).

### SysTreeView32 via TVM messages, Tree/TreeItem roles

NVDA:
control-specific overlay. Verbatim: **matched (verified)**
(`system_information_tree` E2E). A Windows
Forms tree view (`WindowsForms10.SysTreeView32.app.…`) gets the same
handling, since NVDA matches its class rules against the normalized
class name, and so does every class rule in `verbatim-ia2`
(`native_controls` mockapp test, a real comctl32 tree view under a
Windows Forms class name; no end-to-end scenario covers it). A tree view that draws its own check boxes
(msconfig's, say) says whether an item is checked only through the
item's state image, which NVDA reads with `TVM_GETITEMSTATE`: any state
image makes the item checkable, the second checked, and the third half
checked; Verbatim reads it the same way (`native_controls` mockapp test:
"checked", "not checked", and a half-checked parent; no end-to-end
scenario covers it). A tree item outside a `SysTreeView32`
is NVDA's generic outline item, which drops its value only when it is a
number and takes no level from it, as Verbatim does (`native_controls`
mockapp test, scripted tree items). Different: a tree view with
comctl32's own check boxes (`TVS_CHECKBOXES`) reports its items to MSAA
as check boxes, which NVDA gives no tree view handling at all, reading
them as plain check boxes with MSAA's flat navigation; Verbatim still
navigates and walks them through the control's messages, which reads
more usefully and changes nothing spoken on focus.

### Dead objects

An object whose element no longer exists. NVDA: only a focus moves its
navigator, and the navigator object it has stays when the object dies; a
command on it does what the object's dead calls do. Verbatim follows NVDA
throughout (Dickson, 2026-11-09), and the review cursor reads live: every
review command is a press of the key line, reading the application first
(a batch's `Read` of the object's properties, and a line read for a
text command that answers from its line), so a press costs one round
trip. Only a focus, the to-focus command and a successful object
navigation move the navigator. "No navigator object" is said only when
there is no navigator, its only source in NVDA (`globalCommands.py` 1517
to 1520). A navigation from a dead object says the direction's edge
message, "No next", "No previous", "No objects inside" or "No containing
object", as a tree edge does, the navigator staying; Parent from a dead
element answers the parent of its window, as NVDA's walker fails and it
falls to the window's parent (`NVDAObjects/UIA/__init__.py` 2136 to 2145,
`NVDAObjects/window/__init__.py` 287 to 293), the navigator moving there.
The window is the element's nearest window recorded when its object was
made (`NVDAObjects/UIA/__init__.py` 1604 to 1607), and its parent is read
as NVDA's `findBestAPIClass` chooses (`NVDAObjects/window/__init__.py` 84
to 98 and 291 to 293): the desktop and a hung window are plain windows,
any other its UIA element or MSAA client, said with its own role; the
outpost makes no connection to another process's window, which is a
stand-in from Windows' own state. A limit: the object-activation walk
goes up by the walker alone and stops at a dead element, where NVDA's
walk takes the object's parent, the same fall back to the window's
parent (`globalCommands.py` 1880 to 1901).
A dead object reviews as an object with empty text: Report Current Object
says nothing, and the review commands say "blank" or, moving past the
empty line, "Bottom" and "blank", as NVDA's name and value then read as
empty (`NVDAObjects/__init__.py` 1450 to 1463). Captured from NVDA on
mockapp's disconnected UIA nodes, 2026-11-09, on a dead button: Next
Object "No next", Previous Object "No previous", First Child "No objects
inside", Parent "Desktop window", Report Current Object nothing, review
line, word and character "blank", review next line "Bottom", "blank",
the to-focus command "Move to focus" and the focus. A destroyed window: the same
edges and "No containing object"; report nothing. The review cursor's
current line (flat review) leaves its position where it was
(`globalCommands.py` 1975 to 1990), so a column stays across a short line in every text.
A navigation the application did not answer is not `Gone`: the navigator
stays where it is and nothing is said, as NVDA's stays when a call to a
busy application is cancelled.

Review presses run in press order among keys, as NVDA's scripts are one
queue (`scriptHandler.py` 242 to 252), each an entry of Core's event
queue; a focus behind a press is executed after it. Core's
`every_direction_from_an_object_not_there_says_its_edge`,
`a_report_of_an_object_not_there_says_nothing`,
`a_focus_behind_a_navigation_and_a_report_is_executed_after_them`
and `flat_reviews_current_line_leaves_the_position_where_it_was`;
mockapp's `dead_objects` tests through a real outpost; the
`review_dead_object`, `windows_terminal_review_grid` and
`conhost_review_grid` scenarios.

### Review cursor line/word/character over object text

NVDA: object
review over TextInfo ([Review modes](../nvda/review-modes.md)). Verbatim:
**matched (unverified)**: an edit field, document, or terminal is
reviewed a line at a time through the text protocol, starting at the caret (or the
start, with no caret) as NVDA's object review does; characters are
grapheme clusters; words are the text's own (see "Review words by the
provider's word"); start and end of
line speak the character there; the page commands (Verbatim+Page Up and
Page Down), the selection's start and end (Verbatim+Alt+Home and End),
and the review cursor's and caret's locations are NVDA's commands too,
and at a page edge both say "Top" or "Bottom" and leave the review cursor
where it was. A location in text measured by character offsets (a plain
Win32 edit control, such as a Windows Forms text box, which NVDA reads
by offsets; NVDA reads a rich edit through its text object model) is
said as NVDA says it, the place's offset as a whole
percentage of the text's length (rounded half to even, an empty text
taken as one character long), then the place on the screen:
"93%, at 608, 516", or "93%" alone when the control gives no place;
other text (UI Automation's, and a rich edit's) says "Positioned at x, y". **Matched
(verified)** against an NVDA capture in the Windows Forms text box
(2026-11-03) and pinned by `text_box_review_cursor` and
`notepad_review_cursor`. Four of their answers are
different, pending a live capture and Dickson's decision: a page move
reads the line it lands on, where NVDA reads the whole page; where the
text cannot move by page Verbatim says "Not supported in this document",
where NVDA says "Movement by page not supported"; the selection's start
or end with no selection moves to the caret, where NVDA says "No
selection" and leaves the review cursor; and the review cursor's
location in text not measured by offsets (UI Automation's and a rich
edit's), when the text gives no place for it, says "Not supported in
this document" (offset-measured text says its percentage alone), where NVDA says the navigator object's location instead
and "No location information" only when that is missing too. An object
with no text interface is reviewed by NVDA's basic text, its name, value
and description joined (`NVDAObjects/__init__.py` 1450 to 1463), the
description read whatever the theme reports, through the same review
path as text, so its start and end of line speak the character there and
its current line leaves the review position where it was. **Matched**
against NVDA's capture on File Explorer's window
(`crates/verbatim-core/tests/fixtures/b9-flat-review.jsonl`: start of
line "v", end of line "r", current line the window's name), pinned by
`flat_review_says_the_character_at_the_lines_start_and_end_as_nvdas_capture`;
the description in the basic text is source-derived
(`flat_text_reads_the_description_with_descriptions_off`). Moving to
another line of flat text keeps the column, as in any text (Dickson,
2026-10-06, "Review cursor columns").

### Review bottom on a final empty line

NVDA's last position in text measured by character offsets is the
text's last character, so in a Windows Forms text box whose text ends in
a line break, review bottom reads the last line with text and the
previous line then reads the line above it; in UI Automation text, such
as Notepad's, its last position is the end, and bottom reads the empty
line after the final break. Verbatim: **different** (Dickson,
2026-11-03): bottom reads the text's last line in both, even when it is
empty ("blank"), because NVDA's handling of a final empty line is taken
to be a defect. Pinned by `text_box_review_words`.

### Review words by the provider's word

NVDA's review word commands move by the text's own word
(`nvda/source/globalCommands.py` 2137 to 2236): current word expands the
review position to its word; previous word expands to the word there,
moves one word back and speaks the word reached, or says "Top" and the
word there when it cannot move; next word moves one word on and speaks
the word reached, or says "Bottom" and that word when the move went no
word or the word reached does not start after the review position (a
provider that moves onto the text's end, NVDA's issue 12808). A word that
is a line break is said by its character's name: Notepad stops on the
carriage return each way, and a Windows Forms text box, measured by
offsets, stops on the line feed and then the carriage return going back,
and on neither going forward. Verbatim: **matched**: each press is one
batch that reads the word, the word moved to and the line it is on, the
review cursor landing at the word's start on that line (the request
list's design, section 6, "The word rows' speech"). Previous word stops
on a line break in UI Automation text too (Dickson, 2026-11-21). Matched
against NVDA's captures
`crates/verbatim-core/tests/fixtures/p1-word-break.jsonl` (Notepad),
`crates/verbatim-core/tests/fixtures/s10-review-words-notepad.jsonl` and
`crates/verbatim-core/tests/fixtures/s10-review-words-text-box.jsonl`,
pinned by `review_words_move_by_the_providers_word_as_nvdas_capture`,
`review_words_in_a_text_box_stop_on_each_line_break_character`,
`notepad_review_words` and `text_box_review_words`. Flat text and a
terminal Core reads have no provider's word: Core answers their word
reads by its own words, which follow the text's language, a line with
none being one stop (`terminal_review_words_are_cores_own_words_over_its_rows`,
`flat_review_previous_word_crosses_a_line_start_and_stops_at_the_top`).

### Review cursor columns

NVDA moves the review cursor to the start of the
next or previous line. Verbatim: **different** (Dickson, 2026-10-06): moving to another line,
page, or by line from a word keeps the column, so columns of a text table
or the map of a text-based game read line by line. In a terminal the
column is a cell column: wide characters (Chinese, Japanese, Korean) take
two cells by Unicode's East Asian Width, and a position past the end of a
row's text is a blank cell, read "blank", so moving down from column 10
always lands on column 10. Elsewhere the column is counted in characters
(grapheme clusters): a shorter line puts the cursor on its last
character, and the column is remembered, so the next longer line returns
to it, as editors do with their caret. From the second column of a
table in Notepad, NVDA's next line and current character say each row's
first letter ("A", "F", "B") where Verbatim says the column's ("3", "g",
"1"), and a later move by character from the kept column, such as
previous character, reads a different character from NVDA's. The rest
of the review commands (line, word, and character, spelling and
descriptions on repeated presses, top and bottom, and the edge messages) read the same in both, on both layouts.

### Select then copy from the review cursor

Select then copy from the review cursor (Verbatim+F9, Verbatim+Shift+F9,
Verbatim+F10 once to select and twice to copy). NVDA: the same keys and
messages ("Start marked", "No start marker set", "Can't select text,
press twice to copy", "Press twice to copy or reset the start marker").
The first press selects the range in the control, from the earlier of
the start marker and the review cursor through the character at the
later, whichever of the two that is, so the characters at both ends are
included whichever way the review cursor moved, and announces the
selection's change as a selecting key's is announced ("Name selected");
where the text cannot be selected it says "Can't select text, press
twice to copy". The first press keeps the range it built until it is
copied or the start marker is set again, so a further first press says
"Press twice to copy or reset the start marker" and selects nothing,
flat text included, where the first press only tried to select. The
second, within the multi-press timeout, copies that range ("Copied to
clipboard: Name") and clears the start marker whether or not anything
was copied, so a further press says "No start marker set"; a range with
no text copies nothing and says nothing. Verbatim clears only the marker
the copy was made for, so a marker set again while the copy's read is in
flight is kept. With the navigator in another
object than the marker, Verbatim+F10 says "No start marker set" and
keeps the marker, so back in the marker's object it selects from it.
NVDA has no message of its own for that case: the messages listed
above are all of NVDA's for these commands, with no "same object"
message. The captures
`target/e2e-evidence/m42-captures-2026-10-21/1a-review-copy-messages.txt`,
`1b-start-marker-other-object-parent.txt`, and
`1b-start-marker-other-object-and-back.txt` show both.
Verbatim: **matched (verified)** by `text_box_review_cursor` and
`notepad_review_cursor`, implemented in Core: the first press's
announcement comes from the same comparison of the selection before and
after, and the same wording, as a selecting key's, and the first press
says "Can't select text, press twice to copy" when the text cannot be
selected, flat text included. The marker in another object saying "No
start marker set" is Dickson's decision (Dickson, 2026-10-26). The range
with the review cursor moved back before the marker is covered by
`select_then_copy_back_from_the_marker_runs_from_the_cursor_through_the_marker`
(`crates/verbatim-core/tests/text.rs`), with flat text by
`flat_review_copies_back_from_the_marker_through_the_marker_s_character`
(`crates/verbatim-core/tests/reduce.rs`), and the outpost's range by
`a_range_through_its_ends_holds_both_ends_characters_whichever_comes_first`.
A copy the text cannot answer says "Not supported in this document" and
clears the marker too, a recorded difference: NVDA keeps the marker and
says nothing, since the read's failure escapes its script. NVDA's "No
text to copy", for a first press whose range holds nothing, which it
says and then clears the marker, is not built: the range holds nothing
only where the marker and the review cursor are at the same place with no character there, such as the end of
the text, and Core cannot tell that two positions from different reads
are the same place, so such a press asks the control to select nothing,
and its second press copies nothing.

### Say-all from the caret where there is no text

NVDA's say-all from the caret makes a caret position in the focus object
and says nothing when it cannot (`speech/sayAll.py` 419 to 423, 137 to
139): on a button, a list item and the like, whose `NVDAObjectTextInfo`
raises (`textInfos/offsets.py` 377 to 378), and on a plain window, such
as the ghost of a hung window. Verbatim: **matched** (Dickson,
2026-11-19): where it finds no text, by the focus's role (editable text,
a document or a terminal) or a caret Core holds, say-all says nothing
(Core's `say_all_from_the_caret_on_a_focus_without_text_says_nothing`
and `say_all_on_the_plain_window_says_nothing`; the scenario
`menu_end_over_a_hung_window`).

- Different: Verbatim decides "no text" by role, NVDA by whether a caret
  position can be made, so where NVDA has a caret on an object the role
  rule leaves out NVDA reads and Verbatim says nothing: a window with a
  blinking system caret, which NVDA reads as display-model text
  (`NVDAObjects/window/__init__.py` 128 to 137), and a UI Automation
  element with a text pattern whose role is none of those; browse mode
  will be another.

### Document review and screen review modes

Verbatim: **not yet
(display model phase)**; screen review will be a projection of the tree, different by
decision D11.

### Object activation

Object activation (do default action). NVDA: the review position's
or navigator's action, walking up the parents until one has an action,
then its name spoken, or "No action". Verbatim: **matched (unverified)**:
an MSAA object's default action is spoken by its own name
("Press"), a UIA element's Invoke as "invoke", and an action with no
name as "Activate"; a UIA element is activated by Invoke, then Toggle,
then selecting it, NVDA's order, going on to the next pattern, and then
to the parent, only when the element does not support one. A UIA
pattern fetch or call that fails every time it is made, a busy
provider's timeout among them, or that finds the element or a parent
gone, ends the activation with nothing performed and nothing said, as
NVDA's COM error from `GetCurrentPattern` or the pattern's method leaves
`doAction` and its review activate, which catches only
`NotImplementedError` (`NVDAObjects/UIA/__init__.py` 1653 to 1656 and
2389 to 2402, `globalCommands.py` 1887 to 1903); "No action" is said
only when every object tried was there and none had an action. An MSAA
object's failed call is no action, walked on from, as NVDA's
`IAccessible.doAction` turns its COM error into `NotImplementedError`
(`NVDAObjects/IAccessible/__init__.py` 1011 to 1027). NVDA walks the
parents with no cap; Verbatim's walk tries the object and up to 1,024
parents, a safety bound far above any real tree, and stops at an object
it has visited before, by runtime id for UI Automation and by window,
object id and child id for an MSAA object acquired at its address,
answering "No action" in either case (Dickson, 2026-11-21;
`docs/design/security-model.md`, U2).

Approved by Dickson (2026-11-27): an Invoke fetch that times out once and
then answers. NVDA says "invoke": `getActionName` fetches the pattern
inside a bare `except` (`globalCommands.py` 1889 to 1892,
`NVDAObjects/UIA/__init__.py` 2381 to 2386), a failed fetch is not
cached (1653 to 1663), so `doAction` fetches it again (2389 to 2392),
gets it and invokes. Verbatim says nothing and invokes nothing: it makes
the one fetch, since NVDA's second fetch is incidental, two reads of an
uncached pattern, and repeating a failed call would be a retry hiding
the failure.
NVDA first tries the review
position's own activation, which the product phase brings.

### Move focus to navigator / caret routing

Verbatim: **not yet
(product phase)**.
