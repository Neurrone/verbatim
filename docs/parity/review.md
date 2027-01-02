# Object navigation and review

Deliberate differences in object navigation, the navigator and review cursor, and the commands that report and review objects.

### Navigation tree shape

NVDA's default is simple review on, a filtered tree ([Focus and the navigator](../nvda/focus-and-navigator.md)).

Verbatim: simple review is off by default, where NVDA's is on. The setting `simple_review_mode`, and a command that NVDA gives no key either, choose between the two trees. Next and previous in flow are to use the simple tree in either setting, as NVDA's do, when the review row builds them.

**Approved**.

### A simple review move over very many objects

With simple review on, NVDA passes over every object that is there for layout until it finds one to say, however many there are. Only about a thousand in one run, each beside or inside the last, end the move with an error, and NVDA says nothing (`_findSimpleNext`, `NVDAObjects/__init__.py` 988 to 1018, which calls itself for each). By source: not heard yet.

Verbatim ends the move after passing over 1,000 objects, in one run or in many, says nothing and stays.

**Approved**: as built, since a program that answers with a loop of objects would otherwise hold the reader for good.

### Text that only a text pattern has

With simple review on, NVDA passes over a static text that is blank. It judges one with UI Automation's text pattern by the whole text of that pattern (`NVDAObjects/UIA/__init__.py` 1802 to 1814). By source: not heard yet.

Verbatim judges every static text by its name, value and description, so one that has text in its pattern alone is passed over.

**Approved** until [the review phase](../roadmap/review.md) reads it. Whether a text has the pattern comes with the first read, so only a blank one that has it needs a request more.

### Navigator object that can no longer be asked

With no navigator object each navigator command says "No navigator object" in both readers. NVDA has none only when it was set to none, so it nearly never says it (`globalCommands.py` 1516 to 1522): it keeps the object of a program that has closed. Its current object then says "button invisible" of an MSAA button and nothing of a UI Automation element, next "No next", previous "No previous", first child "No objects inside" and parent "No containing object" (captured 2027-01-02, NVDA alpha-58022).

Verbatim says "No navigator object" for every command where the program's reader ended, where the focus's element could not be found ([backends](backends.md), "Focus elements an outpost cannot find"), and before the navigator object first goes to a focus, where NVDA has the desktop: before the first focus, or while `follow_focus` has been off from the start and no command has moved there. Until the reader of a closed program has ended, a move says its edge, as NVDA's.

**Approved**: Verbatim keeps its message, since it says what is the matter, where NVDA says a dead control's role or nothing.

### Report of a control that is gone while its program runs

With "Follow system focus" off, the navigator object can stay on a control of a dialog that has closed. NVDA's report of the current object then says the role of an MSAA control and "invisible", such as "button invisible", and nothing of a UI Automation element (captured for a program that has closed, in "Navigator object that can no longer be asked"; by source the same here).

Verbatim says nothing of a UI Automation element, as NVDA, and "Unknown" of an MSAA control, whose role can no longer be read. By source: not heard yet.

**Approved** until [the review phase](../roadmap/review.md) matches NVDA.

### Caret moves in a focus that the navigator object did not follow

NVDA's review cursor follows the caret wherever the navigator object equals the focus (`handleCaretMove`, `review.py` 159 to 176). So it also does after the focus has left that object and come back to it with "Follow system focus" off, and, with it on or off, after the navigator object has left the focus and a move has brought it back. By source: not heard yet.

Verbatim's follows only while the navigator object is the one read as the focus came to it, since a place in the text belongs to that reading of the control. So in both cases the review cursor stays where it was until the navigator object goes to the focus again, by the command that takes it there or by following.

**Approved** until [the review phase](../roadmap/review.md) matches NVDA.

### Report of the current object, pressed again

NVDA spells the object on the second press and copies its text on the third (`globalCommands.py` 1534 to 1565). Neither press was captured; the first says "Reset Folders button focused Alt+ r" in both readers.

Verbatim reports it again on each press.

**Approved**: until spelling and writing the clipboard are built, as the roadmap has it ([review](../roadmap/review.md)).

### Rows and columns of a list reported as the current object

NVDA says how many rows and columns a list or table has where the user asks what it is (`speech/speech.py` 991 to 993): "Items View list read only with 4 rows and 4 columns" of File Explorer's list.

Verbatim leaves the counts out: "Items View list read only".

**Approved**: with the cells' rows and columns ([focus announcement](focus-announcement.md), "Table cell coordinates"), which need the same table facts read.

### Navigator commands on the lock screen

NVDA runs the navigator commands on the lock screen and refuses only an object below it, with "Action unavailable while Windows is locked" (`gui/blockAction.py` 62 to 66, `utils/security.py` 71 to 124, `api.py` 317 to 331).

Verbatim's commands are written to be refused there, but Core is not yet told that Windows is locked, so they run, and no object is checked. NVDA checks none either without UIAccess, which Verbatim lacks.

**Approved**: until secure screens are built, which tell Core the lock state and bring NVDA's check of each object ([secure screens](../roadmap/secure-screens.md)).

### Navigator object that stays below the lock screen

With "Follow system focus" off, NVDA takes the navigator object to the lock screen as that comes to the front, "so others can't access its previous position", and puts the review position back as it leaves (`event_appModule_gainFocus` and `event_appModule_loseFocus`, `appModules/lockapp.py` 94 to 105). By source: not heard yet.

Verbatim leaves it where it was, so on the lock screen the navigator commands read the control that the user locked Windows on.

**Approved** until [secure screens](../roadmap/secure-screens.md), which list both of NVDA's events.

### First child of the desktop or of a window that is not responding

NVDA goes from either to the topmost window in it that is visible and responding (`_get_firstChild`, `NVDAObjects/window/__init__.py` 269 to 274). So a user who has gone up to "Desktop window" goes down from there into another program's window. By source: not heard yet.

Verbatim says "No objects inside" and stays.

**Approved** until navigation into another program's window hands over to that program's reader ([review](../roadmap/review.md)), so that a program that freezes cannot hold up the reader of the program in use.

### Navigator moves in an application that stops answering

What NVDA does where an application stops answering during a move depends on the move and the interface. By source: not heard yet.

- The parent of a UI Automation element: the call fails at UI Automation's own time limit, since NVDA's watchdog cannot cancel it ([the watchdog](../nvda/main-loop-and-watchdog.md#the-watchdog-recovery-is-call-cancellation)), and NVDA goes to the parent of the element's window (`_get_parent`, `NVDAObjects/UIA/__init__.py` 2136 to 2145).
- The next, the previous or the first child of one: the same failure is taken for none (2156 to 2196), so NVDA says "No next", "No previous" or "No objects inside", and stays. With simple review on, next and previous then ask for the parent, which is the window's as above, and where that is there for layout go on to what is beside it (`_findSimpleNext`, `NVDAObjects/__init__.py` 1007 to 1018).
- The parent of an MSAA object: the watchdog cancels the call, and NVDA goes to the parent of the object's window (`accParent`, `IAccessibleHandler/__init__.py` 472 to 490; `_get_parent`, `NVDAObjects/IAccessible/__init__.py` 1229 to 1261).
- The next, the previous or the first child of one: the cancelled call raises an error that `accNavigate` does not catch (`IAccessibleHandler/__init__.py` 493 to 497; `monkeyPatches/comtypesMonkeyPatches.py` 31 to 42), so the command ends with a line in the log (`executeScript`, `scriptHandler.py` 293 to 295). NVDA says nothing, and stays.

Verbatim stays at each of the four moves, with simple review on or off, and reports that the application is not responding, as the theme has it: by default its low tone, and where the theme speaks it, "Application not responding". Where the program or its reader has ended instead, it says what it says where nothing is there, such as "No containing object". It says that too on a window that it read by Windows' calls alone, as it does one already hung, since it asks the program nothing from there. The exception is an edit field that the navigator has gone to, whose text the application then does not give: nothing is said of it, until [the text phase](../roadmap/text.md#nvdas-text-and-editing) says its name and then the indication.

**Approved**: the user keeps their place and can press again once the application answers.

### Capitals when spelling

NVDA marks a capital with three settings for each synthesizer: a pitch change, 30 by default, a beep (2,000 Hz for 50 ms), off by default, and "cap" before the letter, off by default (`_getSpellingCharAddCapNotification`, `speech/speech.py` 389 to 434; `config/configSpec.py` 56 to 58).

Verbatim has the pitch change and "cap" as settings for each synthesizer, with NVDA's defaults and range, and with no theme chosen "B" and "cap B" are heard as in NVDA. The theme's `capital` indication decides the rest, for every synthesizer:

- The beep is the theme's sound for a capital (1,760 Hz for 40 ms unless the theme names another), not a setting: NVDA's beep with its pitch change is a theme that reports capitals by both sound and speech.
- A theme that reports capitals by sound alone, or not at all, has neither the pitch change nor "cap", whatever the settings say.
- A theme's own words for a capital are said in place of "cap", at the changed pitch, whether or not "cap" is turned on.

**Approved**.

### Review bottom on a final empty line

NVDA's last position in text measured by character offsets is the text's last character, so in a Windows Forms text box review bottom (Shift+Numpad 9) is the line before the empty line a final line break leaves. Captured (`target/e2e-evidence/m42-captures-2026-10-21/`): for "one" and "two" NVDA says "two" with no final line break (`2-review-bottom-no-final-line-break.txt`) and with one (`2-review-bottom-one-final-line-break.txt`), and "blank", the empty line between the two breaks, with two (`2-review-bottom-two-final-line-breaks.txt`). In UI Automation text, such as Notepad's, its last position is the end, and bottom reads the empty line after the final break.

Verbatim: in every control, the review cursor's bottom is the last line the caret can occupy, including the empty line after a final line break, which says "blank", because NVDA's handling of a final empty line is taken to be a defect.

**Approved**.

### Review cursor columns

NVDA moves the review cursor to the start of the next or previous line.

Verbatim: moving to another line, page, or by line from a word keeps the column, so columns of a text table or the map of a text-based game read line by line. In a terminal the column is a cell column: wide characters (Chinese, Japanese, Korean) take two cells by Unicode's East Asian Width, and a position past the end of a row's text is a blank cell, read "blank", so moving down from column 10 always lands on column 10. Elsewhere the column is counted in characters (grapheme clusters): a shorter line puts the cursor on its last character, and the column is remembered, so the next longer line returns to it, as editors do with their caret.

What users hear: from the second column of a table in Notepad, NVDA's next line and current character say each row's first letter ("A", "F", "B"), where Verbatim says the column's ("3", "g", "1"), and a later move by character from the kept column, such as previous character, reads a different character from NVDA's.

**Approved**.

### Object activation

NVDA's `getActionName` fetches a UI Automation element's Invoke pattern inside a bare `except` (`globalCommands.py` 1889 to 1892, `NVDAObjects/UIA/__init__.py` 2381 to 2386), and a failed fetch is not cached (1653 to 1663), so `doAction` fetches it again (2389 to 2392). An Invoke fetch that times out once and then answers is said "invoke" and invoked.

Verbatim makes the one fetch, since NVDA's second fetch is incidental, two reads of an uncached pattern, and repeating a failed call would be a retry hiding the failure: it says nothing and invokes nothing.

**Approved**.

### Parts of a row in Task Manager under the mouse

NVDA climbs from a part of a layout row and stops at a content container inside the row, so a layout part in that container is left out (`appModules/taskmgr.py` 13 to 36).

Verbatim: not built. The rule `row-contents-are-content` will make every such part content.

What users hear: NVDA says the container; Verbatim also says the part inside it.

**Approved**. The rule ships with [the Windows built-ins](../roadmap/windows-builtins.md).
