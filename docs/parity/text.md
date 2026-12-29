# Text and documents

Deliberate differences in the text layer: caret and selection reporting, segmentation and documents.

### TextInfo-equivalent layer

NVDA reads a rich edit control through its object model whenever it can get that model (`ITextDocumentTextInfo` for any `editAPIVersion` other than 0, `NVDAObjects/window/edit.py` 1041 to 1045), whose paragraph is the text between line breaks.

Verbatim does not read a rich edit control's text yet. What users hear: on focus, its name, role and states with neither its text nor its value, and nothing for a caret key, where NVDA speaks the text. The [text phase](../roadmap/text.md#nvdas-text-and-editing) first reads it through window messages, whose paragraph is the line as shown, as in a plain edit control: after Control+Up or Control+Down Arrow Verbatim will then speak the wrapped line where NVDA speaks the paragraph, and its sentences will stop at a wrapped line's end.

**Pending**: until the text phase reads rich edit controls through their object model.

The end-to-end steps that declare a difference against this entry show the differences recorded in the entries below.

### A caret key that moves nothing

NVDA's caret script waits for the caret to move up to its timeout and speaks the unit when it moves, whenever that is within the wait, and at once on the caret event a control raises for a key that moved nothing ([Editable text and terminals](../nvda/editable-text-and-terminals.md)).

Verbatim:

- a move later than the caret wait's bound is not spoken for the key.

**Pending**: built with no recorded decision.

### What counts as a caret key's evidence

NVDA takes the caret event a control raises within its wait as evidence wherever `caretMovementDetectionUsesEvents` holds, which is every editable text but its `Terminal` behaviour (`editableText.py` 57, 104 to 120 and 194 to 206; `NVDAObjects/behaviors.py` 527 to 530), and elsewhere checks the caret's position.

Verbatim:

- Core's caret wait takes NVDA's event rule in every text field: a caret or text-change event of any object waiting in Core's queue within 60 ms of the key is its effect, the system caret's events of a classic edit control or MSAA text, which the focus listener hears, included. Otherwise each pass, one request to the outpost, checks the caret: the position, the characters either side of the caret, or the selection must change, and after Delete or Control+Delete the word at the caret, compared once 30 ms have passed since the pass, as NVDA compares it for its delete script. The selection and the characters either side of the caret count as evidence in UI Automation fields, classic edit controls and MSAA text alike, read in each pass's request, where NVDA, comparing only the caret's bookmark, says a key that changes only them at its bound (`editableText.py` 134, 151 to 163 and 192). **Approved** (Dickson, 2026-12-09). For Backspace and Delete, alone or with Control, the caret's line differing from the line at the key's starting read is an effect too, since deleting one of a run of the same character, such as a password field's mask, need not change the caret's neighbours. **Approved**.

### A classic edit control's failed reads

NVDA reads a version 0 edit control (`EditTextInfo`, `NVDAObjects/window/edit.py`) by window messages and takes what each answers as a number.

Verbatim reads each answer into a value that names its miss ([the readers' parse of every answer](../../crates/deterministic/verbatim-reader-rules/src/answers.rs)), and a read with a miss fails its step. What users hear, for a caret key in a classic edit control:

- `EM_LINEINDEX` answering -1 while the text changes under the read: NVDA reads it unsigned (`watchdog.py` 429 to 443), so the line starts past the text and its slice is empty (`textUtils/__init__.py` 204 to 205), and it says "blank"; Verbatim says nothing.
- `accState` failing on the edit control: NVDA reads states of 0 (`NVDAObjects/IAccessible/__init__.py` 1081 to 1086), so a protected field's text is read; Verbatim says nothing.
- A send that fails or times out: NVDA reads 0, line 0, a caret at 0 or an empty text, and says what that gives; Verbatim says nothing.

**Approved** (2026-12-18).

### Text is segmented by Unicode's rules

NVDA segments the words of text whose application gives no word unit by its `wordSegmentationStandard` setting (`textInfos/offsets.py` 250 to 271 and 502 to 532), and forces Uniscribe for a classic edit control whatever the setting (`NVDAObjects/window/edit.py` 170 to 172): Windows' `ScriptBreak` word stops over the line, with two letters put after it (`textUtils/_wordSeg/wordSegStrategy.py` 182 to 230), spanned by its helper's white space rules (`calculateWordOffsets`, `nvdaHelper/local/textUtils.cpp` 112 to 157).

Verbatim segments every word it computes itself as the old build did: Unicode's word rules through ICU4X, with ICU's dictionaries for scripts written without spaces and jieba for Chinese, chosen from the text and its language where known (`verbatim-text`'s `Segmenter::words_in`). What a word unit spans around those segments stays NVDA's: a word takes the white space after it, and white space belongs to the word before it. Text whose application supplies its own word unit, such as UI Automation's `TextUnit_Word` or a rich edit control's `EM_FINDWORDBREAK`, keeps the application's unit, as in NVDA. Today this covers a classic edit control's words. What users hear, in a classic edit control:

- "我们今天去北京", the review cursor at its start, the current word: NVDA says "我", since Uniscribe makes each Chinese character a word; Verbatim says "我们", and the next word "今天".
- "tset. has": NVDA's first word is "tset. ", Verbatim's "tset" and then ". ".
- A protected field's stars are a word each, where Uniscribe makes the run of stars one word.

NVDA also forces Uniscribe for a classic edit control's characters (`NVDAObjects/window/edit.py` 168): a character runs from one `ScriptBreak` character stop to the next (`calculateCharacterOffsets`, `nvdaHelper/local/textUtils.cpp` 81 to 111 and 165 to 167). Verbatim's character is the grapheme cluster holding the offset, by Unicode's rules through ICU4X (`verbatim-text`'s `graphemes`), over the same line; past the line's end it is the one code unit there, as NVDA's helper answers. A letter with its combining marks, a surrogate pair and a Devanagari conjunct are one character in both. The character at the review cursor or the caret differs where Uniscribe breaks inside a cluster:

- An emoji sequence is one character: a family joined by zero width joiners, an emoji with a skin tone, a flag. Uniscribe makes each emoji, each joiner, the skin tone and each of a flag's two regional indicator letters a character of its own.
- A Hangul syllable spelled in conjoining jamo is one character, where Uniscribe has one for each jamo.
- A carriage return and its line feed at a line's end are one character, where Uniscribe has two, so moving by character over a line end takes one step where NVDA takes two. Kept as one (2026-12-19).

**Approved** (2026-12-19).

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

Verbatim counts them as grapheme clusters, for the count, at a focus as at a change of the selection, and for naming a single character, so a carriage return and line feed are one character: Control+A over forty lines of "alpha beta gamma" says "680 characters selected" in the Windows Forms text box, where NVDA says 720 (`text_box_select_all_count`; Notepad, whose line break is one character, says 680 in both). A selected carriage return and line feed has no name of its own and is spoken as white space, which sounds as NVDA's "selected" with no text (`text_box_caret_keys`).

**Approved**.

### A selection no key made

NVDA's event limiter keeps one caret event per object (`IAccessibleHandler/orderedWinEventLimiter.py`), so it compares only the last selection with the one it last saw. In the Windows Forms text box, with Shift+Right and Right 30 ms apart, NVDA handled Shift+Right's caret event only after Right and said only "l".

Verbatim's caret event for Shift+Right reaches Core before Right, so it says "a selected", cut off, then "l" and "a unselected", as both say in Notepad at the same pace (`text_box_selection_keys`). Verbatim is not slowed to lose that race.

Fast selecting merges and cuts alike in both. In that text box, with "abcdefghij" and Shift+Right pressed five times, each press as soon as the words of the one before are said, both say "a selected" to "e selected", each cut by the next key (2 of 2 runs with NVDA, 6 of 6 with Verbatim, whose keys went 9 to 35 ms apart). With all five pressed at once, NVDA says "abcde selected" (2 of 2 runs), and so does Verbatim (3 of 4 runs), which said "abc selected" and then "de selected" in the other, neither cut.

**Approved**.

### Speech cut off by a modifier

NVDA cuts a key's speech on the queue its events run on (`inputCore.py` 584 to 604), so what a caret event says of a selection is lost to every key pressed after the event joined. With Control+X and then Shift+Control+Right during the read of Control+X's caret event, the read sees both changes, the words are cut, and the next event finds nothing new. A classic edit's caret event runs the waiting cuts first (`NVDAObjects/window/edit.py` 1075), so its words are heard.

Verbatim's words of a changed selection belong to the newest key, no modifier, that had gone to the application before the read's answer, in both kinds of text, so a change that only this read saw is heard. A modifier alone changes nothing and still cuts them, and so does a key the application has not had: a caret key still held, a key behind it, or a Verbatim command's. Limit: a key that had gone but whose effect the read did not see yet, such as the Tab of Alt+Tab, does not cut them either; only the window's own change does.

**Pending** (Claude, 2026-12-25).

### Which changes of a selection are told

NVDA compares a classic edit's offsets with those at the last caret event of any edit control (`NVDAObjects/window/edit.py` 1072), so the same offsets selected in a second field are silent. It reads the first selection just after it speaks the focus, and it takes a changed text in Word, consoles and terminals from their text events.

Verbatim compares within one focus, so it says the selection in the second field. It reads the first selection just before the focus is spoken, so a selection made between the two is spoken. A change of the text told after the caret read's answer comes too late for general words: the words name the parts, and the next change has the general ones. The selection last read is held by its program's reader, so when that is lost and another finds the focus again, the first change after it is silent and the ones after it are told, where NVDA, which has no such process, tells the first too. So is a focus found once its program answers. Both hold also when a rule had silenced the focus. In Word, consoles and terminals nothing is said until their phases.

**Pending** (Claude, 2026-12-25).

### A caret key pressed over a typed selection

In a classic edit control, with "x" typed over a selection and Right Arrow pressed before the caret event runs, NVDA's flush runs the arrow's script inside the caret event, so it says the character and then "selection removed" (`NVDAObjects/window/edit.py` 1075).

Verbatim says "selection removed" and then the character, since an event's job runs no other job.

**Pending** (Claude, 2026-12-25).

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

### A line whose controls cannot all be read

A spoken line of a UI Automation text is read together with its controls and formatting, as NVDA reads it (`nvda/source/NVDAObjects/UIA/__init__.py:726`). Three faults of a program's answer lose or repeat text in NVDA, and Verbatim says the line whole, once:

- **A control in the line has just gone,** while its parent still lists it, so the list of controls fails. NVDA's error rises out of the read (line 755) and it says nothing.
- **An empty control comes first or last** in a line. NVDA reads the text before it without moving on (line 984): "abc", an empty control, "def" is said as "abc", then "abcdef".
- **The program answers one stretch of text twice** as a line is split by its formatting. NVDA stops there and loses the rest (`nvda/source/UIAHandler/utils.py:147`).

**Pending** (Claude, 2026-12-25). Recommended: approve, since the text is on the screen.

### A line of a program that answers slowly

NVDA reads a line's controls and formatting for as long as the program takes. Verbatim stops reading them once half of the time that its request may take has gone, about 5.5 seconds, and says the line without the rest of them.

**Pending** (Claude, 2026-12-25). Recommended: approve, since the line is then heard and not lost.

### Direction marks in names and values

NVDA removes the left-to-right and right-to-left marks from list view items, File Explorer's values, and the clock ("Direction marks in names and values" in [Object model](../nvda/object-model.md)).

Verbatim's outposts remove them, and the embeddings, overrides and isolates with them, from every name, value and description they read, through UIA and MSAA alike, so a date reads the same in any application. In text read by character, each is named in the character table: NVDA's two names, and the Unicode names for the others.

**Approved**.

### A selection in Adobe Acrobat's form fields

NVDA reads the caret of such a field and no selection (`AcrobatTextInfo`, `NVDAObjects/IAccessible/adobeAcrobat.py` 278 to 293).

Verbatim: not built. The rule `acrobat-field-is-editable` will make these fields ordinary edit fields, whose selection is reported when the field reports its caret.

What users hear: selecting text with Shift and the arrows is silent in NVDA. Verbatim says the text and "selected".

**Pending** (Claude, 2026-12-24).

### A character that Unicode normalization changes

NVDA spells the character at the caret normalized to its compatibility form and says so, by default (`unicodeNormalization` and `reportNormalizedForCharacterNavigation`, `config/configSpec.py` 40 and 41; `_getSpellingSpeechWithoutCharMode`, `speech/speech.py` 487 to 549): "é" written as "e" and a combining accent is "é normalized", and "①" is "1 normalized".

Verbatim spells a character written as several code points as the one it normalizes to, raised when it is a capital, and says only "é". One written as a single code point is given to the synthesizer as it is, so "ª" is "superscript a" with eSpeak NG, and "①" is not heard, as the next entry says. Both NVDA settings are on the roadmap ([speech text processing](../roadmap/speech-text.md)).

**Approved** (Dickson, 2026-12-27), temporary: until those settings are built.

### A character that is neither a letter nor a digit, and has no name

NVDA has any single character that its symbol list does not name spelt by a synthesizer with a spelling mode, as eSpeak NG has (`_getSpellingSpeechAddCharMode`, `speech/speech.py` 367 to 386).

Verbatim has only a letter or a digit spelt, and gives any other character as text: eSpeak NG's spelling mode says only the first word of an emoji's name, "grinning" for "grinning face". NVDA is spared that by removing eSpeak NG's emoji names from its build and naming emoji itself.

What users hear with eSpeak NG at a character that neither reader names: an ideograph and a Hangul syllable are spelt in both. At "『", "symbol 3 0 0 E" in NVDA and nothing in Verbatim. The same goes for "①", which NVDA normalizes first, and for a zero-width joiner on its own. A combining accent on its own is named by eSpeak NG either way.

**Approved** (Dickson, 2026-12-27).

### A line break reached by a character key

NVDA names the character under the caret, and forces Uniscribe for a classic edit control, where a line's carriage return is a character of its own: End on a line of the Windows Forms text box that another follows says "carriage return" (`locale/en/symbols.dic` 40).

Verbatim takes the carriage return and its line feed as one character ("Text is segmented by Unicode's rules"), which has no name of its own, and says "blank" (`text_box_keys`). So a line with text sounds empty at its end. The roadmap has line breaks named again ([text and editing](../roadmap/text.md), "line breaks named").

**Approved** (Dickson, 2026-12-25), temporary: until line breaks are named again ([text and editing](../roadmap/text.md), "Re-add: Text and editing as the old product had them").

### Delete and typed characters over a selection

NVDA says the character now at the caret after Delete (`editableText.py` 329 to 345), and a character typed in an edit field (`NVDAObjects/__init__.py` 1256 and 1257), and then that the selection went: Delete over "abcde" of "abcdefghij" says "f", "selection removed", and "x" typed over a selection says "x", "selection removed".

Verbatim says "selection removed" alone for both (`selecting_text`), since neither the Delete key's speech nor the typed character's is built. Both are on the roadmap ([text](../roadmap/text.md), `EditableText.caret_deleteCharacter` and `EditableTextBase.event_typedCharacter`).

**Approved** (Dickson, 2026-12-25), temporary: until `EditableText.caret_deleteCharacter` and `EditableTextBase.event_typedCharacter` are built ([text and editing](../roadmap/text.md)).

### A line break inside a selection's text

NVDA's speech holds the carriage return and line feed of a selection over two lines, and it makes a space of each as it gives the text to the synthesizer (`RE_CONVERT_WHITESPACE`, `speech/speech.py` 189 and 209).

Verbatim makes the same two spaces before its speech is recorded, so Control+A over "x" and "second line" is written as "x  second line selected" where NVDA's is "x\r\nsecond line selected" (`selecting_text`). The two sound the same.

**Approved** (Dickson, 2026-12-25).

### Links in a line and at the caret

NVDA says that text is a link as the caret or a line enters it, that the link leads to the same page, and that the caret left it (`speech/speech.py` 2560 to 2583; `controlTypes/state.py` 212). In a web page's editable text in Edge, "the first link and more" with "first link" a link to the same page: the line is "the same page link first link and more", its word "first" is "same page link first", and "and" after the link is "out of link and".

Verbatim says the text alone: "the first link and more", "first" and "and" (`web_page_lines`). By Dickson's decision link words are not spoken until the text phase, which builds the speech of a text's controls ([text](../roadmap/text.md)).

**Approved** (Dickson, 2026-12-25), temporary: until controls are spoken as they are entered and left ([text and editing](../roadmap/text.md), "A control spoken as it is entered and left").
