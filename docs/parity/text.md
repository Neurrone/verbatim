# Text and documents

Deliberate differences in the text layer: caret and selection reporting, segmentation and documents.

### TextInfo-equivalent layer

NVDA reads a rich edit control through its object model whenever it can get that model (`ITextDocumentTextInfo` for any `editAPIVersion` other than 0, `NVDAObjects/window/edit.py` 1041 to 1045), whose paragraph is the text between line breaks.

Verbatim reads it through window messages, and its paragraph unit is the line as shown, as in a plain edit control. What users hear: after Control+Up or Control+Down Arrow, which the application moves by its own paragraphs in both, Verbatim speaks the wrapped line where NVDA speaks the paragraph, and its sentences, for say-all and for moving by sentence, stop at a wrapped line's end.

**Pending**: until the product phase reads rich edit controls through their object model.

The end-to-end steps that declare a difference against this entry show the differences recorded in the entries below.

### A caret key that moves nothing

NVDA's caret script waits for the caret to move up to its timeout and speaks the unit when it moves, whenever that is within the wait, and at once on the caret event a control raises for a key that moved nothing ([Editable text and terminals](../nvda/editable-text-and-terminals.md)).

Verbatim:

- a move later than the caret wait's bound is not spoken for the key.

**Pending**: built with no recorded decision.

### What counts as a caret key's evidence

NVDA takes the caret event a control raises within its wait as evidence wherever `caretMovementDetectionUsesEvents` holds, which is every editable text but its `Terminal` behaviour (`editableText.py` 57, 104 to 120 and 194 to 206; `NVDAObjects/behaviors.py` 527 to 530), and elsewhere checks the caret's position.

Verbatim:

- Core's caret wait takes NVDA's event rule in every text field: a caret or text-change event of any object waiting in Core's queue within 60 ms of the key is its effect, the system caret's events of a classic edit control or MSAA text, which the focus listener hears, included. Otherwise each pass, one request to the outpost, checks the caret: the position, the characters either side of the caret, or the selection must change, and after Delete or Control+Delete the word at the caret, compared once 30 ms have passed since the pass, as NVDA compares it for its delete script. The selection and the characters either side of the caret count as evidence in UI Automation fields, classic edit controls and MSAA text alike, read in each pass's request, where NVDA, comparing only the caret's bookmark, says a key that changes only them at its bound (`editableText.py` 134, 151 to 163 and 192). **Approved** ([the jobs and pump design's decisions](../design/jobs-and-pump.md#decisions), item 11, 2026-12-09). For Backspace and Delete, alone or with Control, the caret's line differing from the line at the key's starting read is an effect too, since deleting one of a run of the same character, such as a password field's mask, need not change the caret's neighbours. **Approved**.

### A classic edit control's failed reads

NVDA reads a version 0 edit control (`EditTextInfo`, `NVDAObjects/window/edit.py`) by window messages and takes what each answers as a number.

Verbatim reads each answer into a value that names its miss ([the reader's crate guide](../../books/dev/src/reference/crates/verbatim-reader-rules-rewrite.md)), and a read with a miss fails its step. What users hear, for a caret key in a classic edit control:

- `EM_LINEINDEX` answering -1 while the text changes under the read: NVDA reads it unsigned (`watchdog.py` 429 to 443), so the line starts past the text and its slice is empty (`textUtils/__init__.py` 204 to 205), and it says "blank"; Verbatim says nothing.
- `accState` failing on the edit control: NVDA reads states of 0 (`NVDAObjects/IAccessible/__init__.py` 1081 to 1086), so a protected field's text is read; Verbatim says nothing.
- A send that fails or times out: NVDA reads 0, line 0, a caret at 0 or an empty text, and says what that gives; Verbatim says nothing.

**Approved** (2026-12-18).

### Holding caret keys

NVDA's caret scripts read the caret before passing the key on; a caret script stops waiting and says nothing the moment another script is queued, and a typed character overtakes a held key (`_hasCaretMoved`'s short-circuits in [Editable text and terminals](../nvda/editable-text-and-terminals.md)).

Verbatim holds every caret key while the focus has text, as NVDA's caret scripts do ([holding caret keys](../../books/dev/src/explanation/design/key-holding.md)). The differences:

- Keys pressed while a held key waits, typed characters included, wait behind it and reach the application in the order pressed; the lock keys alone pass at once. **Approved**.
- A held key is sent on 150 ms after its press, whatever waits ahead of it in Core's event queue, and then says nothing, so a slow read never holds the user's typing ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "Keys and commands"). **Approved**.
- While a window of higher integrity than Verbatim's is in front, nothing is held. **Approved**.

### Keys outside the caret table

NVDA says nothing for a key outside its caret keys that types no text.

Verbatim, in a terminal, speaks such a key (bash's Control+A, Control+E, Alt+B, Alt+F, Control+W, Control+K, and the editing chords, Escape clearing a line among them) by its evidence: text it removed at the caret, the new line when the caret left its line, and otherwise where the caret landed (the character, the word, or the word then the character). What users hear:

- Escape after `echo hi` in a terminal is silent in NVDA and "echo hi" in Verbatim.
- Escape after inline prediction showed `git status` is silent in NVDA and "git", the text typed, in Verbatim.
- Escape on a typed line that had wrapped onto a second row says all it removed, though the caret went up a row; NVDA is silent.

**Approved**, for terminals only.

### Selecting with Shift

NVDA counts a selection's characters as code points.

Verbatim counts them as grapheme clusters, for the count and for naming a single character, so a carriage return and line feed are one character: Control+A over forty lines of "alpha beta gamma" says "680 characters selected" in the Windows Forms text box, where NVDA says 720 (`text_box_select_all_count`; Notepad, whose line break is one character, says 680 in both). A selected carriage return and line feed has no name of its own and is spoken as white space, which sounds as NVDA's "selected" with no text (`text_box_caret_keys`).

**Approved**.

### A selection no key made

NVDA's event limiter keeps one caret event per object (`IAccessibleHandler/orderedWinEventLimiter.py`), so it compares only the last selection with the one it last saw. In the Windows Forms text box, with Shift+Right and Right 30 ms apart, NVDA handled Shift+Right's caret event only after Right and said only "l".

Verbatim's caret event for Shift+Right reaches Core before Right, so it says "a selected", cut off, then "l" and "a unselected", as both say in Notepad at the same pace (`text_box_selection_keys`). Verbatim is not slowed to lose that race.

**Approved**.

### The system caret beside other caret events

NVDA reads Windows 11's console host as its UIA console, maps the system caret's location change onto that focus as its caret event (`IAccessibleHandler/__init__.py` 636 to 668), and also takes UIA's text selection changed on the text area as a caret event once it has registered there (`UIAHandler/__init__.py` 278 to 287 and 697 to 739); it checks only that a caret event's window exists, and makes the ghost window and hung application checks only for other events (`IAccessibleHandler/internalWinEventHandler.py` 113 to 133; `IAccessibleHandler/__init__.py` 549 to 576); and it skips the acceptance test for a caret show, asking only its focus's `shouldAcceptShowHideCaretEvent`.

Verbatim:

- In a focused console host terminal, the system caret's events are never used: the console's caret event (`EVENT_CONSOLE_CARET`) is its caret event, read once per move, because it also comes for a move of a selection's end and Verbatim's terminal reading is built on it (`conhost_editing`).
- A caret event's window must be a window, have no ghost window standing in for it, and belong to an application that is responding, so that a hung application's caret event never leads to a read that would wait on it.
- A caret show is tested for acceptance as a location change is; the two differ only for a show from a window unrelated to the foreground window.

**Pending**: built with no recorded decision.

### A text pattern missing at the focus

NVDA's read of a focus whose text has a pattern but cannot be read at all raises, and nothing more of the focus is spoken.

Verbatim speaks the rest of the focus, and nothing in place of its line until its caret is next reported.

**Pending**: built with no recorded decision.

### A selection of more than a frame at the focus

NVDA reads a focus's selected text whole (`speech/speech.py` 905 to 911) and, for 512 characters or more, says how many characters are selected (1328).

Verbatim's reader reads it whole too, unless its text as JSON could take more than half the 32 MiB one message between processes may take (`MAX_SUMMARY_JSON_BYTES` in `crates/verbatim-model/src/text.rs`): that selection's read fails, and the reader logs why, since the answer carrying it could not be written. A selection that large is very unlikely.

**Pending**: the failed read of a selection too large for one message (Claude, 2026-12-12).

### Direction marks in names and values

NVDA removes the left-to-right and right-to-left marks from list view items, File Explorer's values, and the clock ("Direction marks in names and values" in [Object model](../nvda/object-model.md)).

Verbatim's outposts remove them, and the embeddings, overrides and isolates with them, from every name, value and description they read, through UIA and MSAA alike, so a date reads the same in any application. In text read by character, each is named in the character table: NVDA's two names, and the Unicode names for the others.

**Approved**.
