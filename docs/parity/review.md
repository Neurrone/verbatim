# Object navigation and review

Deliberate differences in object navigation, the navigator and review cursor, and the commands that report and review objects.

### Navigation tree shape

NVDA's default is simple review on, a filtered tree ([Focus and the navigator](../nvda/focus-and-navigator.md)).

Verbatim: simple review is off by default, where NVDA's is on; both the full tree and simple review are ported, chosen by `simpleReviewMode` with NVDA's name, and next and previous in flow use the simple tree in either setting, as NVDA's do. Core classifies each object, with no new batch step, and `followFocus` comes with NVDA's name and default when the review row builds them (Dickson, 2026-12-09).

### Review after a silent re-take

NVDA has no re-take: its navigator stays the same focus object, and its review position stays where it was.

Verbatim: a silent re-take is a commit of the focus, so with `followFocus` on the navigator is the focus again with its review position unset, which the next review command starts at the caret; with `followFocus` off the navigator stays on the old node, as NVDA's stays on its object.

**Pending** (Claude, 2026-12-09).

### Capitals when spelling

NVDA by default raises the pitch of a capital letter only for a synthesizer that supports pitch commands, and gives any other no pitch change ([Speech](../nvda/speech.md), "Capitals when spelling"; `PitchCommand` in `speech/speech.py`).

Verbatim: spelling and reading a single character speak an uppercase letter with the pitch raised by 30 and then restored, for every synthesizer; a synthesizer that cannot change pitch within one synthesis is given the change as a pitch setting between separate synthesis calls, which can leave a short pause.

**Pending**: built with no recorded decision.

### Tree views with their own check boxes

NVDA gives a tree view with comctl32's own check boxes (`TVS_CHECKBOXES`), whose items MSAA reports as check boxes, no tree view handling, and reads them as plain check boxes with MSAA's flat navigation.

Verbatim: navigates and walks them through the control's messages, as any tree view, so object navigation moves through the tree's levels where NVDA's moves flat. Nothing spoken on focus changes.

**Pending**: built with no recorded decision.

### Review cursor answers NVDA gives otherwise

NVDA, in the review commands over text:

- a page move reads the whole page;
- where the text cannot move by page says "Movement by page not supported";
- the selection's start or end with no selection says "No selection" and leaves the review cursor;
- the review cursor's location, when the text gives no place for it, says the navigator object's location, and "No location information" only when that is missing too.

Verbatim:

- a page move reads the line it lands on;
- says "Not supported in this document";
- moves to the caret;
- in text not measured by offsets (UI Automation's and a rich edit's) says "Not supported in this document", and in offset-measured text its percentage alone.

**Pending**: waiting for a live capture and Dickson's decision.

### Review bottom on a final empty line

NVDA's last position in text measured by character offsets is the text's last character, so in a Windows Forms text box review bottom (Shift+Numpad 9) is the line before the empty line a final line break leaves. Captured (`target/e2e-evidence/m42-captures-2026-10-21/`): for "one" and "two" NVDA says "two" with no final line break (`2-review-bottom-no-final-line-break.txt`) and with one (`2-review-bottom-one-final-line-break.txt`), and "blank", the empty line between the two breaks, with two (`2-review-bottom-two-final-line-breaks.txt`). In UI Automation text, such as Notepad's, its last position is the end, and bottom reads the empty line after the final break.

Verbatim: in every control, the review cursor's bottom is the last line the caret can occupy, including the empty line after a final line break, which says "blank", because NVDA's handling of a final empty line is taken to be a defect.

**Approved** (Dickson, 2026-10-15 and 2026-11-03).

### Review cursor columns

NVDA moves the review cursor to the start of the next or previous line.

Verbatim: moving to another line, page, or by line from a word keeps the column, so columns of a text table or the map of a text-based game read line by line. In a terminal the column is a cell column: wide characters (Chinese, Japanese, Korean) take two cells by Unicode's East Asian Width, and a position past the end of a row's text is a blank cell, read "blank", so moving down from column 10 always lands on column 10. Elsewhere the column is counted in characters (grapheme clusters): a shorter line puts the cursor on its last character, and the column is remembered, so the next longer line returns to it, as editors do with their caret.

What users hear: from the second column of a table in Notepad, NVDA's next line and current character say each row's first letter ("A", "F", "B"), where Verbatim says the column's ("3", "g", "1"), and a later move by character from the kept column, such as previous character, reads a different character from NVDA's.

**Approved** (Dickson, 2026-10-06).

### Select then copy from the review cursor

NVDA, for Verbatim+F9 and Verbatim+F10's equivalents, says nothing and keeps the start marker when the copy's read fails, the failure escaping its script; and says "No text to copy" and clears the marker for a first press whose range holds nothing.

Verbatim:

- With the navigator in another object than the marker, Verbatim+F10 says "No start marker set" and keeps the marker, so back in the marker's object it selects from it; NVDA has no message of its own for that case. **Approved** (Dickson, 2026-10-26).
- A copy the text cannot answer says "Not supported in this document" and clears the marker. **Pending**: built with no recorded decision.
- A range holding nothing, where the marker and the review cursor are at the same place with no character there, such as the end of the text, cannot be told apart, since Core cannot tell that two positions from different reads are the same place; the first press asks the control to select nothing, and the second copies nothing, where NVDA says "No text to copy". **Pending**: built with no recorded decision.

### Say-all from the caret where there is no text

NVDA's say-all from the caret says nothing when it cannot make a caret position in the focus object (`speech/sayAll.py` 419 to 423, 137 to 139).

Verbatim decides "no text" by role (editable text, a document or a terminal) or a caret Core holds, so where NVDA has a caret on an object the role rule leaves out, NVDA reads and Verbatim says nothing: a window with a blinking system caret, which NVDA reads through `UnidentifiedEdit` or as display-model text (`NVDAObjects/window/__init__.py` 145 to 157), and a UI Automation element with a text pattern whose role is none of those.

**Pending**: built with no recorded decision.

### Object activation

NVDA's `getActionName` fetches a UI Automation element's Invoke pattern inside a bare `except` (`globalCommands.py` 1889 to 1892, `NVDAObjects/UIA/__init__.py` 2381 to 2386), and a failed fetch is not cached (1653 to 1663), so `doAction` fetches it again (2389 to 2392). An Invoke fetch that times out once and then answers is said "invoke" and invoked.

Verbatim makes the one fetch, since NVDA's second fetch is incidental, two reads of an uncached pattern, and repeating a failed call would be a retry hiding the failure: it says nothing and invokes nothing.

**Approved** (Dickson, 2026-11-27).

### Report current object pressed again

NVDA, on the second and third press, spells and then copies the object's name followed by its selection, or by its caret's line where nothing is selected, for any object with a text interface, and the name and value only for one without (`globalCommands.py` 1530 to 1557). An object has a text interface by its backend, not its role: a UI Automation element with the Text pattern of any role (`NVDAObjects/UIA/__init__.py` 1802 to 1814), such as a text element that supports it.

Verbatim: an object has a text interface when it reports the Text pattern or has the edit field's behaviour, so an IAccessible2 object with `IAccessibleText` and neither, or a window NVDA reads through the display model, is spelled and copied by its name and value, where NVDA spells its name and the line it holds.

**Pending** (Claude, 2026-12-09).

### Simple review's presentation classes

NVDA classifies a window's root, the desktop, a generic client, a list view's pane and a title bar by their own `presentationType` before the base rules (`NVDAObjects/window/__init__.py`, `NVDAObjects/IAccessible/__init__.py`), and a landmark with `reportLandmarks` off as layout (`NVDAObjects/__init__.py` 915 to 919).

Verbatim classifies every object by the base rules, because an MSAA object reached by a walk carries no window and its client role reads as a pane, so none of the five can be told apart yet: a window root or a title bar can be entered where NVDA passes it, and a generic client is passed as a pane where NVDA's rule may keep it. Landmarks are not classified, since no role of the model is one.

**Pending** (Claude, 2026-12-09).

### To focus with no focus

NVDA always has a focus object, so `navigatorObject_toFocus` always says "Move to focus" and the focus (`globalCommands.py` 1669 to 1683).

Verbatim says "No focus" when no focus is committed, as at start-up before the first focus or after the focus's reader ended, and moves nothing.

**Pending** (Claude, 2026-12-09).
