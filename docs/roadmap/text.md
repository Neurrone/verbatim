# Text, editing and native lists

The text interface's product half: classic edit, rich edit and UI Automation text, caret and selection speech, and native lists, trees and tables.

Rules: [the text interface](../design/rewrite/text-interface.md) and [classic edit](../../books/dev/src/explanation/design/classic-edit.md); NVDA's behaviour in [text infos](../nvda/text-infos.md) and [editable text and terminals](../nvda/editable-text-and-terminals.md).

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [text](../parity/text.md), shown to him with what each reader says (Dickson, 2026-12-27).

### Native lists, trees and tables

- [ ] Class `ListViewWindowStyle`: the list view's window style flags. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:71`.
- [ ] Class `List`: a native list view (SysListView32), read through its window messages and their structures `LVITEM`, `LVITEM64`, `LVCOLUMN`, `LVCOLUMN64` and `AutoFreeBSTR` (`nvda/source/NVDAObjects/IAccessible/sysListView32.py:132` to 210). `nvda/source/NVDAObjects/IAccessible/sysListView32.py:228`. Legacy: "Native controls". Texts are read with room for 512 characters, since Windows' own limit of 260 cuts longer ones (`nvda/nvdaHelper/remote/sysListView32.cpp:22`). Common controls before version 6 do not answer `LVM_GETVIEW`, so an answer of 0 is settled by the window's style; without this, an old program's list with columns is read without them (`nvda/source/NVDAObjects/IAccessible/sysListView32.py:278`, issue 2673).
- [ ] Class `GroupingItem`: a list view group header. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:396`. Legacy: "Native controls".
- [ ] Class `ListItemWithoutColumnSupport`: a list view item read without columns. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:443`. Legacy: "Native controls".
- [ ] Class `ListItem`: a list view item read by column. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:473`. Chosen by 4 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2862 to 2886). Legacy: "Selection and controlled lists". A column's rectangle whose left is past its right, as in Becky! Internet Mail and for columns of no width, has its left moved to its right and so has no width; without this, the read fails or a hidden column is read out (`nvda/source/NVDAObjects/IAccessible/sysListView32.py:557`, issue 8268). A list that its program draws, whose item has no MSAA description, has no text in its columns and is read by the item's MSAA name; without this, its items are empty (`nvda/source/NVDAObjects/IAccessible/sysListView32.py:829`).
- [ ] Class `TreeView`: a native tree view (SysTreeView32). `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:37`. Legacy: "Tree view navigation".
- [ ] Class `TreeViewItem`: a native tree view item, level and position read by messages. `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:46`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2867 to 2868). Legacy: "Tree view navigation". Its parent is asked of the control by `TVM_GETNEXTITEM` with `TVGN_PARENT`, as its first child and its siblings are, and is the tree view for an item with none (`_get_parent`); no reader makes this read.
- [ ] Class `BrokenCommctrl5Item`: a tree item from the broken common controls 5. `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:229`. Legacy: "Tree view navigation". MSAA gives nothing for these items in 64-bit programs, and their UI Automation events are broken too: when the tree has the focus, the item is read as UI Automation's focused element, while the tree stays with MSAA; without this, each item is "unknown". No rule can say it, since `read-with` is about a whole window, so it is Core's (Claude, 2026-12-25).
- [ ] Class `SysListViewList`: a native list view through UI Automation. `nvda/source/NVDAObjects/UIA/sysListView32.py:32`. Legacy: "Native controls".
- [ ] Class `SysListViewItem`: a native list view item through UI Automation. `nvda/source/NVDAObjects/UIA/sysListView32.py:35`. Legacy: "Native controls". In a Windows Forms list with columns, the name is every column's text joined with "; ", each after the first behind its header when column headers are reported; without this, only the first column is heard (`nvda/source/NVDAObjects/UIA/sysListView32.py:36`). Its place is the row of its first cell, and the count is the list's rows, since the provider gives neither; without this, "2 of 5" is not said (`nvda/source/NVDAObjects/UIA/sysListView32.py:85` and 103).
- [ ] `RowWithFakeNavigation.moveToNextColumn`: Moves the navigator object to the next column. `nvda/source/NVDAObjects/behaviors.py:743`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToPreviousColumn`: Moves the navigator object to the previous column. `nvda/source/NVDAObjects/behaviors.py:762`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToNextRow`: Moves the navigator object and focus to the next row. `nvda/source/NVDAObjects/behaviors.py:795`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToPreviousRow`: Moves the navigator object and focus to the previous row. `nvda/source/NVDAObjects/behaviors.py:804`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToFirstColumn`: Moves the navigator object to the first column. `nvda/source/NVDAObjects/behaviors.py:815`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToLastColumn`: Moves the navigator object to the last column. `nvda/source/NVDAObjects/behaviors.py:829`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToFirstRow`: Moves the navigator object and focus to the first row. `nvda/source/NVDAObjects/behaviors.py:846`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `RowWithFakeNavigation.moveToLastRow`: Moves the navigator object and focus to the last row. `nvda/source/NVDAObjects/behaviors.py:857`. Legacy: "Table cells" (announcement only; no column commands).
- [ ] `List.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:254`. Legacy: "Focus announcement".
- [ ] `GroupingItem.collapseOrExpand`: Left and Right on a list view group: collapses or expands it and speaks the state. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:434`, `nvda/source/NVDAObjects/IAccessible/sysListView32.py:409`. Legacy: "Native controls".
- [ ] `ListItemWithoutColumnSupport.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:468`. Legacy: "State changes".
- [ ] `TreeViewItem.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:216`. Legacy: "State changes".

### NVDA's text and editing

- [ ] Class `Scintilla`: a Scintilla editor, read through its window messages. `nvda/source/NVDAObjects/IAccessible/scintilla.py:11`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2891 to 2892).
- [ ] Class `EditTextInfo`: Edit and RichEdit text read through window messages. `nvda/source/NVDAObjects/window/edit.py:166`. Built for Edit. A rich edit control, common in older mail, chat and settings programs, says neither its text nor its value on focus, and its caret keys say nothing: Core gives its classes the caret keys (`crates/verbatim-core-rewrite/src/objects/window.rs`), but the readers read text of class `Edit` alone (`is_edit`, `crates/verbatim-reader-rules-rewrite/src/edit.rs`). Built early in this phase, with the class lists of the next item. Its window-message structures: `PointLStruct`, `CharRangeStruct`, `TextRangeStruct`, `CharFormat2WStruct`, `CharFormat2AStruct`, `getTextExStruct`, `getTextLengthExStruct` (`nvda/source/NVDAObjects/window/edit.py:56`, `nvda/source/NVDAObjects/window/edit.py:63`, `nvda/source/NVDAObjects/window/edit.py:70`, `nvda/source/NVDAObjects/window/edit.py:91`, `nvda/source/NVDAObjects/window/edit.py:116`, `nvda/source/NVDAObjects/window/edit.py:121`, `nvda/source/NVDAObjects/window/edit.py:131`). Legacy: "Native controls' window messages". Some protected rich edit controls give their characters, so Verbatim masks the text of every protected one (`nvda/source/NVDAObjects/window/edit.py:578`).
- [ ] The window classes of edit fields said in one place, `verbatim-window-classes`, where five lists disagree:
  - `is_edit` (`crates/verbatim-reader-rules-rewrite/src/edit.rs`), whose text is read by window messages: `Edit` alone.
  - `multiline_edit` (`crates/verbatim-reader-rules-rewrite/src/values/msaa_values.rs`), which are multi line by their style: `Edit`, `RichEdit`, `RichEdit20`, `REComboBox20W` and `RICHEDIT50W`.
  - `choose_client` (`crates/verbatim-core-rewrite/src/objects/window.rs`), which have the caret keys: the same five.
  - `plain_field` (`crates/verbatim-reader-rules-rewrite/src/values.rs`), which are edit fields in a hung window: those five, `AkelEditW`, `AkelEditA`, `Scintilla` and `TScintilla`.
  - `is_generic_client` (`crates/verbatim-core-rewrite/src/objects/iaccessible.rs`), which are no generic clients: the last four alone.

  "multi line" is probably missing for a Scintilla editor read through MSAA, found by reading only: `multiline_edit` leaves it out, where NVDA gives every one the state (`nvda/source/NVDAObjects/window/scintilla.py:335`) and Verbatim does in a hung window.
- [ ] Class `ITextDocumentTextInfo`: RichEdit text read through its own object model (`ITextDocument`). `nvda/source/NVDAObjects/window/edit.py:669`. A range whose start is set past the end of the document springs back, and the walk over the runs of formatting stops there; without this test, reading the last line never ends (`nvda/source/NVDAObjects/window/edit.py:931`).
- [ ] Class `EditBase`: the base of Edit controls. `nvda/source/NVDAObjects/window/edit.py:1021`. Legacy: "Native controls' window messages". An edit window that has a UI Automation text pattern loses every edit class read by window messages and gets this one in its place (`nvda/source/NVDAObjects/UIA/__init__.py:1495` to 1506).
- [ ] Class `Edit`: a classic Edit control. `nvda/source/NVDAObjects/window/edit.py:1037`. Chosen by 26 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 445 to 488). Legacy: "Native controls' window messages".
- [ ] Class `RichEdit`: a RichEdit 1 control. `nvda/source/NVDAObjects/window/edit.py:1087`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 458 to 471). Legacy: "Native controls' window messages".
- [ ] Class `RichEdit20`: a RichEdit 2 control. `nvda/source/NVDAObjects/window/edit.py:1103`. Chosen by 14 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 449 to 489). Legacy: "Native controls' window messages".
- [ ] Class `RichEdit30`: a RichEdit 3 control. `nvda/source/NVDAObjects/window/edit.py:1107`. Legacy: "Native controls' window messages". not applicable: NVDA defines the class and never chooses it.
- [ ] Class `RichEdit50`: a RichEdit 5 control. `nvda/source/NVDAObjects/window/edit.py:1111`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 479 to 487). Legacy: "Native controls' window messages".
- [ ] Class `UnidentifiedEdit`: an edit control of unknown kind. `nvda/source/NVDAObjects/window/edit.py:1115`.
- [ ] Class `ScintillaTextInfo`: Scintilla's text read through its window messages. `nvda/source/NVDAObjects/window/scintilla.py:69`. Its window-message structures: `CharacterRangeStruct` (`nvda/source/NVDAObjects/window/scintilla.py:62`). After the reader moves the caret by `SCI_GOTOPOS`, NVDA raises a caret event itself, since one does not always come; without this, braille stays where the caret was (`nvda/source/NVDAObjects/window/scintilla.py:172`, issue 5678). Scintilla counts a run of spaces as a word, so the word is asked for again where its edge is a space; without this, moving by word in Notepad++ stops on spaces and says them (`nvda/source/NVDAObjects/window/scintilla.py:260`, issue 8295). With word wrap on, Scintilla tells only whole lines of the document, so the line shown is found by the points at the control's left and right edges; without this, Up and Down in a wrapped paragraph read all of it (`nvda/source/NVDAObjects/window/scintilla.py:277`).
- [ ] Class `Scintilla`: a Scintilla editor, read through its window messages. `nvda/source/NVDAObjects/window/scintilla.py:324`.
- [ ] `EditableText.caret_newLine`: Enter in a text field: speaks the new line once the caret moves. `nvda/source/editableText.py:208`, `nvda/source/NVDAObjects/behaviors.py:252`, `nvda/source/NVDAObjects/behaviors.py:253`. Legacy: "Enter in a text field".
- [x] `EditableText.caret_moveByCharacter`: Left, Right, Home and End: moves the caret and speaks the character. `nvda/source/editableText.py:272`. Legacy: "Caret keys".
- [x] `EditableText.caret_moveByWord`: Control+Left and Control+Right: moves the caret and speaks the word. `nvda/source/editableText.py:275`. Legacy: "Caret keys". Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] `EditableText.caret_moveByParagraph`: moves the caret by paragraph and speaks it. `nvda/source/editableText.py:278`. Legacy: "Caret keys".
- [ ] `EditableText.caret_previousSentence`: Alt+Up: moves to the previous sentence and speaks it. `nvda/source/editableText.py:283`. Legacy: "Moving by sentence".
- [ ] `EditableText.caret_nextSentence`: Alt+Down: moves to the next sentence and speaks it. `nvda/source/editableText.py:288`. Legacy: "Moving by sentence".
- [ ] `EditableText.caret_backspaceCharacter`: Backspace: speaks the character erased. `nvda/source/editableText.py:323`. Legacy: "Backspace and Delete".
- [ ] `EditableText.caret_backspaceWord`: Control+Backspace: speaks the word erased. `nvda/source/editableText.py:326`. Legacy: "Backspace and Delete". Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] `EditableText.caret_deleteCharacter`: Delete: speaks the character now at the caret. `nvda/source/editableText.py:344`. Legacy: "Backspace and Delete".
- [ ] `EditableText.caret_deleteWord`: Control+Delete: speaks the word now at the caret. `nvda/source/editableText.py:347`. Legacy: "Backspace and Delete". Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] `EditableText.caret_previousParagraph`: Control+Up: moves to the previous paragraph and speaks it. `nvda/source/editableText.py:377`. Legacy: "Caret keys".
- [ ] `EditableText.caret_nextParagraph`: Control+Down: moves to the next paragraph and speaks it. `nvda/source/editableText.py:382`. Legacy: "Caret keys".
- [ ] `EditableTextWithoutAutoSelectDetection.caret_changeSelection`: Shift with a movement key: speaks what was selected and unselected. Local layouts generated. `nvda/source/editableText.py:480`, `nvda/source/editableText.py:514`. Legacy: "Selecting with Shift".
- [ ] `reportCurrentLine`: Reports the current line under the application cursor. Pressing this key twice will spell the current line. Pressing three times will spell the line using character descriptions. `nvda/source/globalCommands.py:308`.
- [ ] `reportCurrentSelection`: Announces the current selection in edit controls and documents. Pressing twice spells this information. Pressing three times spells it using character descriptions. Pressing four times shows it in a browsable message. `nvda/source/globalCommands.py:427`.
- [ ] `reportCaretLocation`: Reports information about the location of the text at the caret, or location of the currently focused object if there is no caret. `nvda/source/globalCommands.py:1608`. Legacy: "Caret location" (with ".Not supported" and "No caret" where NVDA falls back).
- [ ] `reportFocusObjectLocation`: Reports information about the location of the currently focused object. `nvda/source/globalCommands.py:1622`.
- [ ] `caretPos_currentDimensions`: Reports information about the location of the text or object at the position of system caret. Pressing twice may provide further detail. `nvda/source/globalCommands.py:1653`. Legacy: "Caret location".
- [ ] `EditableTextBase.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/behaviors.py:303`. Legacy: "Typed character echo".
- [ ] `EditableTextWithAutoSelectDetection.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/behaviors.py:338`. Legacy: "Focus announcement".
- [ ] `EditableTextWithAutoSelectDetection.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/behaviors.py:342`.
- [ ] `EditableTextWithAutoSelectDetection.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/behaviors.py:346`. Legacy: "Caret keys".
- [ ] `EditableTextWithAutoSelectDetection.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:351`. Legacy: "New output and floods".
- [ ] `EditableTextWithAutoSelectDetection.event_textInsert`: text inserted. `nvda/source/NVDAObjects/behaviors.py:354`.
- [ ] `EditableTextWithAutoSelectDetection.event_textRemove`: text removed. `nvda/source/NVDAObjects/behaviors.py:357`.
- [ ] `NVDAObject.event_caret`, with `Edit.event_caret`'s drop of an unchanged selection ([classic edit](../../books/dev/src/explanation/design/classic-edit.md), "Rules"). `nvda/source/NVDAObjects/__init__.py:1424`.
- [ ] `IAccessible.event_caret`. `nvda/source/NVDAObjects/IAccessible/__init__.py:2068`.
- [ ] `Edit.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/window/edit.py:1068`. Legacy: "Caret keys".
- [ ] `Edit.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/window/edit.py:1083`. Legacy: "Value changes and sliders".
- [ ] Setting `documentNavigation.wordSegmentationStandard`, `featureFlag(optionsEnum="WordNavigationUnitFlag", behaviorOfDefault="Auto")`. `nvda/source/config/configSpec.py:291`. port: the settings package (M4.3's): word segmentation standard. Generated. Under Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules") Verbatim's own words always follow `verbatim-text`'s ICU rules, jieba for Chinese, so the setting keeps Automatic, Chinese and Unicode, and NVDA's Uniscribe choice is dropped (2026-12-19).

### Verbatim's work

- [ ] The text interface built from its design, and every caret, selection, review and say-all read moved onto it.
- [ ] A rich edit control read through its own object model (`ITextDocument`) as NVDA reads it whenever it can get the model (`nvda/source/NVDAObjects/window/edit.py:1041`): its paragraphs for Control+Up and Control+Down, its sentences for Alt+Up, Alt+Down and say-all, its embedded objects named, its alignment and links ([text](../parity/text.md), "TextInfo-equivalent layer").
- [ ] Formatting in classic edit controls, plain and rich, as NVDA reads it.
- [ ] Formatting in review commands and say-all.
- [ ] Formatting raising caret events of its own, each told and read once.
- [ ] Where NVDA's say-all starts, settled from NVDA's speech log before any say-all expectation changes.
- [ ] Notepad's Find box (Control+F) matched to NVDA's capture: "Popup window", then "Find edit selected beta" as one utterance, then the notification; settled with a capture that does not depend on the text Notepad remembers.
- [x] A selection change spoken as NVDA orders it: every text selected, then every text unselected (`nvda/source/speech/speech.py:1367`).
- [x] A classic edit control's caret event whose selection offsets equal the last one's dropped, as NVDA's (`nvda/source/NVDAObjects/window/edit.py:1068`).
- [ ] Scintilla's rule that a caret being shown or hidden is not a caret event (`shouldAcceptShowHideCaretEvent`, `nvda/source/NVDAObjects/IAccessible/scintilla.py:15`).
- [ ] A UI Automation text field's selection change told again while the first waits keeps the first one's place in Core's queue, as a property change does (`Kind::stands`), so what is said keeps NVDA's order ([changes and selection](../parity/changes-and-selection.md), "A selection change told again after another change"). With a unit test.
- [ ] The remote caret program leaves out its two comparisons of the old and new selections' ends when the old selection is known at build time to hold nothing.
- [ ] Location commands fall back as NVDA's: report caret location gives the text's start with no caret, the focus object's location with no text location ("Object edges positioned 20.0 percent from left edge of screen, ...", `nvda/source/NVDAObjects/__init__.py:650`), and "No location information" with neither; report review cursor location falls back to the navigator object's location the same way; NVDA's navigator and focus object location commands come with it, with NVDA's gestures. The wording is taken from an NVDA capture on a button and on a field with no caret first.
- [ ] The spelling check after a word ends, NVDA's 50 ms (`nvda/source/NVDAObjects/behaviors.py:260`), a request a record owns, reading later than NVDA's.
- [ ] Alt+Up and Alt+Down speaking the line when the application moves the caret, settled by a capture.
- [ ] Control+Delete over a selection and Control+V in the Windows Forms text box, each a scenario step, as NVDA speaks them.
- [ ] A double-click inside a word says the word selected. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] The selection keys in a control with no automatic selection detection, speaking the selection as NVDA's script does (`EditableTextWithoutAutoSelectDetection`, `nvda/source/editableText.py:468`).
- [ ] [The text parity entries](../parity/text.md) brought in line as each feature lands.
- [ ] [NVDA's speech](../nvda/speech.md) corrected where it says say-all detects a changed document.

### Text with controls and formatting

Browse mode, Word and other documents need these. The read they speak from, its representation and the roles are in [the skeleton](skeleton.md#text-read-with-its-controls-and-formatting), and [its design](../design/rewrite/text-with-formatting.md) says how a line is compared with the last and what else is built here.

Core already asks for controls and formatting after a caret key and at the focus of an edit field (`NodePlan::spoken_text`, `crates/verbatim-core-rewrite/src/machinery/control.rs`), and only the text is spoken until this phase (Dickson, 2026-12-25). So on a web page read through UI Automation, until the items below are built, Edge's stray white space after a control stays in the line, and a picture says neither that it is one nor its name.

- [ ] The newest of the 136 roles (`Role`, `crates/verbatim-model/src/tree.rs`) answered by each reader but MSAA's, which has those that IAccessible2 has a role for: a reader's mapping from its own interface's roles, as NVDA's. It changes what users hear, so each mapping comes with the feature that needs it, this one first (approved by Dickson, 2026-12-26).
- [ ] A control spoken as it is entered and left (`getControlFieldSpeech`, `nvda/source/speech/speech.py:2288`), as part of reading text with fields (`getTextInfoSpeech`, `nvda/source/speech/speech.py:1570`). Which controls are said, and whether as a container or a single one, is `getPresentationCategory` (`nvda/source/textInfos/__init__.py:71`). Through UI Automation, a button, a link, an image, a menu item, a tab, a static text or a split button is given no name, because its name is its text; without this, a link in Word is said twice, "link Home Home" (`nvda/source/NVDAObjects/UIA/__init__.py:581` and 623).
  - What the application answered corrected once, before anything is compared or spoken, in the order of the design's "Rules, and raw or corrected": Core's own reading of each control and the rules, then NVDA's work on the whole list, for web pages in `nvda/source/NVDAObjects/UIA/web.py:193` to 340.
  - What was last spoken of a text, kept in the record of the object whose text it is (`SpeakTextInfoState`, `nvda/source/speech/speech.py:1494`; the design's "Comparing with what was last spoken").
- [ ] Formatting changes spoken (`getFormatFieldSpeech`, `nvda/source/speech/speech.py:2620`), with NVDA's negative for an attribute that disappears ("no bold", `nvda/source/speech/speech.py:2909`). First those that NVDA's default settings report and the read already asks for: links, headings, spelling and grammar errors, comments, bookmarks and revisions. With this item come the two parity entries that the design's "Differences from NVDA" names.
- [ ] Tables in text: rows, columns and headers (`getTableInfoSpeech`, `nvda/source/speech/speech.py:3132`, for the size, column and row; `getControlFieldSpeech`, `nvda/source/speech/speech.py:2504`, for a cell's headers).
- [ ] Indentation and spelling speech (`getIndentationSpeech`, `nvda/source/speech/speech.py:1064`; `getSpellingSpeech`, `nvda/source/speech/speech.py:597`).

### NVDA's tests worth porting

- [ ] The 27 spelling tests of `nvda/tests/unit/test_speech.py` (exact speech sequences with character mode, capital pitch, beeps, "cap", normalization, ligatures and decomposed characters), with capitals and spelling.
- [ ] The 16 sentence-end tests of `nvda/tests/unit/test_sentenceHelper.py`, Western and full-width, with sentence navigation and say-all by sentence; the offset tests of `nvda/tests/unit/test_textInfos.py` that apply, across surrogate pairs.

### The old product's features

- [ ] Re-add: Text and editing as the old product had them: paragraph and sentence moves, deleting keys speaking what they deleted, new lines, selection keys and their counts, editing chords, password fields, formatting and spelling errors at the caret, line breaks named (today, in a classic edit control, a character key that lands on a line's break says "blank" where NVDA says "carriage return", so a line with text sounds empty at its end; `spoken` in `crates/verbatim-core-rewrite/src/features/editable_text.rs` takes a carriage return and its line feed as a carriage return, and `text_box_keys` presses End on a line with text), a focused field's caret line, caret tells, and colour names, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `notepad_editing`, `text_box_editing`, `notepad_selection_keys`, `text_box_selection_keys`, `notepad_caret_keys`, `text_box_caret_keys`, `notepad_document_keys`, `text_box_document_keys`, `notepad_page_keys`, `text_box_page_keys`, `notepad_paragraph_keys`, `text_box_paragraph_keys`, `notepad_select_all_count`, `text_box_select_all_count`, `text_box_password`, `wpf_password`, `spelling_errors`, `notepad_spelling_errors`, `demo_notepad_editing`; tests `legacy:old/verbatim-core/tests/support/caret_batches.rs`, `legacy:old/verbatim-core/tests/support/text_batches.rs`, `legacy:old/verbatim-core/tests/text.rs`, `legacy:old/verbatim-core/src/caret_location_tests.rs`, `legacy:old/verbatim-core/src/caret_tell_tests.rs`, `legacy:old/verbatim-core/src/details.rs`, `legacy:old/verbatim-core/src/editing.rs`, `legacy:old/verbatim-core/src/text.rs`, `legacy:old/verbatim-core/src/text_facts_tests.rs`, `legacy:old/verbatim-outpost/src/outpost/text_reads.rs`, `legacy:old/verbatim-outpost/src/text/color.rs`, `legacy:old/verbatim-outpost/src/text/trim/tests.rs`, `legacy:old/verbatim-outpost/src/text/uia.rs`, `legacy:old/verbatim-outpost-logic/src/text.rs`, `legacy:old/verbatim-reader-rules/src/numbered.rs`, `legacy:old/verbatim-reader-rules/src/text/tests.rs`. Legacy rows: "A caret tell's element kept for Core's caret read", "Protected fields", "Spelling errors", "Document formatting", "Line breaks", "Editing chords".

## Verification

- Scenarios in Notepad, WordPad and the Windows Forms text box for every caret key, selection and line, and the native list, tree and table controls; matrix cells for Edit, RichEdit with `ITextDocument`, Scintilla, and the list view and tree view messages.

## Exit

- Caret, selection and line speech match NVDA in Notepad, WordPad and the Windows Forms text box.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
