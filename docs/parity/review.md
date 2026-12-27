# Object navigation and review

Deliberate differences in object navigation, the navigator and review cursor, and the commands that report and review objects.

### Navigation tree shape

NVDA's default is simple review on, a filtered tree ([Focus and the navigator](../nvda/focus-and-navigator.md)).

Verbatim: simple review is off by default, where NVDA's is on; both the full tree and simple review are ported, chosen by `simpleReviewMode` with NVDA's name, and next and previous in flow use the simple tree in either setting, as NVDA's do. Core classifies each object, with no new batch step, and `followFocus` comes with NVDA's name and default when the review row builds them.

### Review after a silent re-take

NVDA has no re-take: its navigator stays the same focus object, and its review position stays where it was.

Verbatim: a silent re-take in a live outpost that reads the same focus under a new node keeps the navigator on the focus, but a review position in the old node's text starts again at the caret; flat review and review at the caret keep their place. After the focused program's outpost ends, the review position is lost too, and review starts from the caret once the focus is attached again.

For the silent re-take in a live outpost: **Pending** (Claude, 2026-11-27). After the focused program's outpost ends: ruled to match NVDA when review is built, keeping the review position (2026-12-19; [Review](../roadmap/review.md), "Verbatim's work").

### Capitals when spelling

NVDA marks a capital with three settings for each synthesizer: a pitch change, 30 by default, a beep (2,000 Hz for 50 ms), off by default, and "cap" before the letter, off by default (`_getSpellingCharAddCapNotification`, `speech/speech.py` 389 to 434; `config/configSpec.py` 56 to 58).

Verbatim has the pitch change and "cap" as settings for each synthesizer, with NVDA's defaults and range, and with no theme chosen "B" and "cap B" are heard as in NVDA. The theme's `capital` indication decides the rest, for every synthesizer:

- The beep is the theme's sound for a capital (1,760 Hz for 40 ms unless the theme names another), not a setting: NVDA's beep with its pitch change is a theme that reports capitals by both sound and speech.
- A theme that reports capitals by sound alone, or not at all, has neither the pitch change nor "cap", whatever the settings say.
- A theme's own words for a capital are said in place of "cap", at the changed pitch, whether or not "cap" is turned on.

**Approved** (Dickson, 2026-12-27).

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

**Approved**.

### Review cursor columns

NVDA moves the review cursor to the start of the next or previous line.

Verbatim: moving to another line, page, or by line from a word keeps the column, so columns of a text table or the map of a text-based game read line by line. In a terminal the column is a cell column: wide characters (Chinese, Japanese, Korean) take two cells by Unicode's East Asian Width, and a position past the end of a row's text is a blank cell, read "blank", so moving down from column 10 always lands on column 10. Elsewhere the column is counted in characters (grapheme clusters): a shorter line puts the cursor on its last character, and the column is remembered, so the next longer line returns to it, as editors do with their caret.

What users hear: from the second column of a table in Notepad, NVDA's next line and current character say each row's first letter ("A", "F", "B"), where Verbatim says the column's ("3", "g", "1"), and a later move by character from the kept column, such as previous character, reads a different character from NVDA's.

**Approved**.

### Select then copy from the review cursor

NVDA, for Verbatim+F9 and Verbatim+F10's equivalents, says nothing and keeps the start marker when the copy's read fails, the failure escaping its script; and says "No text to copy" and clears the marker for a first press whose range holds nothing.

Verbatim:

- With the navigator in another object than the marker, Verbatim+F10 says "No start marker set" and keeps the marker, so back in the marker's object it selects from it; NVDA has no message of its own for that case. **Approved**.
- A copy the text cannot answer says "Not supported in this document" and clears the marker. **Pending**: built with no recorded decision.
- A range holding nothing, where the marker and the review cursor are at the same place with no character there, such as the end of the text, cannot be told apart, since Core cannot tell that two positions from different reads are the same place; the first press asks the control to select nothing, and the second copies nothing, where NVDA says "No text to copy". **Pending**: built with no recorded decision.

### Say-all from the caret where there is no text

NVDA's say-all from the caret says nothing when it cannot make a caret position in the focus object (`speech/sayAll.py` 419 to 423, 137 to 139).

Verbatim decides "no text" by role (editable text, a document or a terminal) or a caret Core holds, so where NVDA has a caret on an object the role rule leaves out, NVDA reads and Verbatim says nothing: a window with a blinking system caret, which NVDA reads through `UnidentifiedEdit` or as display-model text (`NVDAObjects/window/__init__.py` 145 to 157), and a UI Automation element with a text pattern whose role is none of those.

**Pending**: built with no recorded decision.

### Object activation

NVDA's `getActionName` fetches a UI Automation element's Invoke pattern inside a bare `except` (`globalCommands.py` 1889 to 1892, `NVDAObjects/UIA/__init__.py` 2381 to 2386), and a failed fetch is not cached (1653 to 1663), so `doAction` fetches it again (2389 to 2392). An Invoke fetch that times out once and then answers is said "invoke" and invoked.

Verbatim makes the one fetch, since NVDA's second fetch is incidental, two reads of an uncached pattern, and repeating a failed call would be a retry hiding the failure: it says nothing and invokes nothing.

**Approved**.

### Report current object pressed again

NVDA, on the second and third press, spells and then copies the object's name followed by its selection, or by its caret's line where nothing is selected, for any object with a text interface, and the name and value only for one without (`globalCommands.py` 1530 to 1557). An object has a text interface by its backend, not its role: a UI Automation element with the Text pattern of any role (`NVDAObjects/UIA/__init__.py` 1802 to 1814), such as a text element that supports it.

Verbatim: chooses by role, so only an edit field, a document or a terminal is read for its selection or line; every other object spells and copies its name and value. On an element of another role with the Text pattern, NVDA spells its name and the line it holds, where Verbatim spells its name and its value.

**Pending**: built with no recorded decision.

### Parts of a row in Task Manager under the mouse

NVDA climbs from a part of a layout row and stops at a content container inside the row, so a layout part in that container is left out (`appModules/taskmgr.py` 13 to 36).

Verbatim: not built. The rule `row-contents-are-content` will make every such part content.

What users hear: NVDA says the container; Verbatim also says the part inside it.

**Pending** (Claude, 2026-12-24).
