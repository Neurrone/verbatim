# Office: Word and Outlook

Microsoft Word and Outlook with Office's shared controls.

Rules: NVDA's behaviour in [Office's object models](../nvda/office-com.md).

Designs: the Office object-model bridge: how a module reaches Word's object model, bounded by the application boundary and gated by a capability, choosing per application between UI Automation, the object model called from a reader, and the injection helper, each one's cost measured on the event and speech path. Which process runs the calls is Dickson's. Office hands its object model to other programs only once it has lost the focus, so for Outlook and PowerPoint a window of Verbatim's own takes the front for a moment; without this, slides, calendar slots and sent messages are silent until you switch away and back (`nvda/source/appModules/outlook.py:133`, `nvda/source/appModules/powerpnt.py:1620`).

## The work

### Office's shared controls

- [ ] Office dialogs' SDM controls: focus refused when they are not focused (`nvda/source/NVDAObjects/IAccessible/msOffice.py:19`).
- [ ] Single controls wrapped in their own command bar toolbar read as the control alone (`nvda/source/NVDAObjects/IAccessible/msOffice.py:87`, `nvda/source/NVDAObjects/IAccessible/msOffice.py:92`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2895`). Traversal: typed-protocol site 2. The rule `command-bar-around-one-control` does this by `child-count`. Reading the children crashed the toolbars of Office XP to 2003 (`nvda/source/NVDAObjects/IAccessible/msOffice.py:110`), so it is tried in a current Office before it ships.
- [ ] Command bar list items in colour palettes named by their colour (`nvda/source/NVDAObjects/IAccessible/msOffice.py:144`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2916`).
- [ ] The Symbol dialog's grid: the selected symbol read from its static text, and the arrows, Home and End speak it (`nvda/source/NVDAObjects/IAccessible/msOffice.py:179`). Traversal: typed-protocol site 25.
- [ ] Office status bars read as status bars (`nvda/source/NVDAObjects/IAccessible/msOffice.py:204`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2896`).
- [ ] Ribbon sections read as groupings (`nvda/source/NVDAObjects/IAccessible/msOffice.py:227`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2897`).
- [ ] NetUI dialog clients read as dialogs (`nvda/source/NVDAObjects/IAccessible/__init__.py:2372`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2914`).
- [ ] Office's NetUI placeholder menu item, whose focus goes to its menu, as the rule `empty-menu-item-is-its-menu` says (NVDA looks at most 4 parents up), and its unnamed drop-down anchors, named from the control before them (`nvda/source/NVDAObjects/UIA/__init__.py:2895`, `nvda/source/NVDAObjects/UIA/__init__.py:2905`).
- [ ] Office hyperlink types named (`nvda/source/NVDAObjects/window/_msOffice.py:9`).

### Microsoft Word

The module `winword` (`nvda/source/appModules/winword.py:1`, `nvda/source/appModules/winword.py:57`, `nvda/source/appModules/winword.py:58`); built-in, by the object-model bridge design.

- [ ] Word's document through MSAA and the object model: the document object, its caret event, braille and review kept in step after edits (`nvda/source/NVDAObjects/IAccessible/winword.py:30`, `nvda/source/NVDAObjects/IAccessible/winword.py:53`, `nvda/source/NVDAObjects/IAccessible/winword.py:501`).
- [ ] Word's document text: characters, words, lines, paragraphs and format fields read from the object model, with its colour, underline, outline level and case values named (`nvda/source/NVDAObjects/window/winword.py:89`, `nvda/source/NVDAObjects/window/winword.py:157`, `nvda/source/NVDAObjects/window/winword.py:284`, `nvda/source/NVDAObjects/window/winword.py:358`, `nvda/source/NVDAObjects/window/winword.py:379`, `nvda/source/NVDAObjects/window/winword.py:827`, `nvda/source/NVDAObjects/window/winword.py:851`). Gap: the text provider hook. The read of a range's text waits for as long as Word is busy, so it must be possible to give it up (`nvda/source/NVDAObjects/window/winword.py:1074`).
- [ ] Word's document object for the window classes `_WwG` and `_WwN`, Tab not trapped in `_WwN` (`nvda/source/NVDAObjects/window/winword.py:1665`, `nvda/source/NVDAObjects/window/winword.py:2199`).
- [ ] Word documents read through UI Automation from Office 16.0.15000 on, and through the object model below that, by NVDA's default setting; without the injection helper, or when the user forces it, always through UI Automation (`shouldUseUIAInMSWord`, `nvda/source/UIAHandler/__init__.py:295` to 326 and 1290 to 1300). Excel spreadsheets (`EXCEL7`) read through their object model rather than UI Automation when the injection helper can be loaded, unless the user forces UI Automation (`nvda/source/UIAHandler/__init__.py:1309`).
- [ ] Word through UI Automation: its document, its text with custom attributes and expand states, its document node, and its title not repeated (`nvda/source/NVDAObjects/UIA/wordDocument.py:53`, `nvda/source/NVDAObjects/UIA/wordDocument.py:63`, `nvda/source/NVDAObjects/UIA/wordDocument.py:479`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1027`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1047`). The text column number is never asked, since Word 16.0.1493 and newer crash, and the expand state only from Word 16.0.18226, since older ones crash (`nvda/source/NVDAObjects/UIA/wordDocument.py:901` to 928). The read of its text with controls and formatting, which runs as a program as everywhere, is checked in a real Word first. Three corrections of that read come with Word's built-in extension: text split by format unit from the start (`nvda/source/NVDAObjects/UIA/wordDocument.py:526`), without which a comment or revision on part of a line can be said of all of it; a table cell's child that is really the page the cell is on, skipped (`nvda/source/NVDAObjects/UIA/__init__.py:892` to 898), without which the page is said as a control inside the cell; and an empty cell read from its collapsed start (`nvda/source/NVDAObjects/UIA/wordDocument.py:718` to 734), without which moving to an empty cell does not say its row and column.
  - After Enter in Word the whole new line is spoken, so its bullet or number is heard; elsewhere it is spoken from the caret on. It is a behaviour, `speaks-whole-new-line`, which a rule adds; without it, a new list item says nothing (`nvda/source/NVDAObjects/UIA/wordDocument.py:1050`, `nvda/source/editableText.py:225`).
  - Moving in a table: a move never stops on an end-of-row mark, in review and say all too (`nvda/source/NVDAObjects/UIA/wordDocument.py:671`), and an empty cell is read from an empty range at its start, or it seems to be no cell (`nvda/source/NVDAObjects/UIA/wordDocument.py:717`).
  - A selection or caret set outside the visible page is scrolled into view first; without this, it stays on the wrong page (`nvda/source/NVDAObjects/UIA/wordDocument.py:486`).
  - The comments pane is read through UI Automation whatever the document uses, known by its ancestor; without this, it is silent (`nvda/source/UIAHandler/__init__.py:1462`). Word sends no focus on return from the pane to the document, so Verbatim makes one (`nvda/source/UIAHandler/__init__.py:1491`).
- [ ] Word's UIA text changes keeping braille current, and its notifications of edit functions spoken (`nvda/source/NVDAObjects/UIA/wordDocument.py:1055`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1068`).
- [x] Word's UIA document takes the system caret's events as no caret event, which Chinese input methods flood (NVDA's rule in `IAccessibleHandler`). Built in Core (`CaretTarget`, `crates/verbatim-core-rewrite/src/machinery/queue/last_focus.rs`); it becomes a rule with Word's module, once a rule may refuse a caret event ([the rules of extensions](../design/extension-rules.md), "How the format grows").
- [ ] Word's backend chosen by NVDA's setting "use UI Automation to access Microsoft Word document controls" (`nvda/source/config/configSpec.py:308`).
- [ ] Only if Word before 16.0.15000 is supported, which is decided when Word's reader is designed: the faults of its object model. Spelling errors are not asked for in a protected document, or Word crashes; and the end of a cell's last line, the end of a wrapped line, a line while an input method composes, and revisions at a cell's mark are each read in a way of their own (`nvda/nvdaHelper/remote/winword.cpp:228`, 129, 141, 1243 and 1264).
- [ ] Word browse mode: the document as a browse document with the object model's text, Control+Alt and the arrows moving by table row and column, Tab trapped, and Page Up and Down left to Word (`nvda/source/NVDAObjects/window/winword.py:1476`, `nvda/source/NVDAObjects/window/winword.py:1489`, `nvda/source/NVDAObjects/window/winword.py:1624`, `nvda/source/NVDAObjects/window/winword.py:1628`, `nvda/source/NVDAObjects/window/winword.py:1632`, `nvda/source/NVDAObjects/window/winword.py:1636`). Gap: browse documents supplied by a module.
- [ ] Word UIA browse mode: odd editable fields around inner fields ignored, and Tab (`nvda/source/NVDAObjects/UIA/wordDocument.py:950`, `nvda/source/NVDAObjects/UIA/wordDocument.py:973`).
- [ ] Word's elements list and quick navigation by headings, links, comments, fields, revisions, charts, spelling errors, references, footnotes, endnotes, graphics and tables (`nvda/source/NVDAObjects/window/winword.py:530` to 817, `nvda/source/NVDAObjects/window/winword.py:2223`).
- [ ] Word UIA's elements list and quick navigation by annotations, revisions, references, comments and their replies (`nvda/source/NVDAObjects/UIA/wordDocument.py:72`, `nvda/source/NVDAObjects/UIA/wordDocument.py:88`, `nvda/source/NVDAObjects/UIA/wordDocument.py:97`, `nvda/source/NVDAObjects/UIA/wordDocument.py:141`, `nvda/source/NVDAObjects/UIA/wordDocument.py:188`, `nvda/source/NVDAObjects/UIA/wordDocument.py:408`, `nvda/source/NVDAObjects/UIA/wordDocument.py:432`).
- [ ] Set column header and set row header (Verbatim+Shift+C, Verbatim+Shift+R), twice forgetting it (`nvda/source/NVDAObjects/IAccessible/winword.py:248`, `nvda/source/NVDAObjects/IAccessible/winword.py:300`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1183`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1194`).
- [ ] Report the comment at the caret (Verbatim+Alt+C), twice in a browseable message (`nvda/source/NVDAObjects/IAccessible/winword.py:353`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1154`).
- [ ] Table navigation in the document (Control+Alt with the arrows) and moving by cell (Alt+Home, End, Page Up, Page Down) (`nvda/source/NVDAObjects/IAccessible/winword.py:449`, `nvda/source/NVDAObjects/IAccessible/winword.py:455`, `nvda/source/NVDAObjects/IAccessible/winword.py:461`, `nvda/source/NVDAObjects/IAccessible/winword.py:467`, `nvda/source/NVDAObjects/window/winword.py:1665`).
- [ ] Next and previous paragraph (Control+Down, Control+Up) without counting the document's characters; Control+Page Up and Down moving by line (`nvda/source/NVDAObjects/IAccessible/winword.py:474`, `nvda/source/NVDAObjects/IAccessible/winword.py:485`, `nvda/source/NVDAObjects/window/winword.py:1665`).
- [ ] Spelling check error fields read with the error and its suggestion (`nvda/source/NVDAObjects/IAccessible/winword.py:524`).
- [ ] The protected document pane bouncing focus to its document (`nvda/source/NVDAObjects/IAccessible/winword.py:567`, `nvda/source/NVDAObjects/IAccessible/winword.py:578`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2915`).
- [ ] Formatting commands that speak the new state: bold, italic, underline, caps, change case, alignment, left indent, superscript and subscript, outline level, font size, line spacing, paragraph spacing, nonprinting characters (`nvda/source/NVDAObjects/window/winword.py:1758`, 1776, 1794, 1823, 1846, 1874, 1899, 1915, 1981, 1998, 2012, 2110, 2131), with the bindings of the Aragonese, Arabic, Catalan, Danish, German, Spanish, Colombian Spanish, Finnish, French, Galician, Italian, Brazilian and European Portuguese, Russian, Turkish and Ukrainian layouts and their unbindings (`nvda/source/locale/<language>/gestures.ini`).
- [ ] Moving a paragraph up or down (Alt+Shift+Up, Down), with its new neighbours spoken (`nvda/source/NVDAObjects/window/winword.py:1939`, `nvda/source/NVDAObjects/window/winword.py:1955`).
- [ ] Tab in the document: in a table the new cell, otherwise the new indent (`nvda/source/NVDAObjects/window/winword.py:2031`).
- [ ] Selection with Alt+Shift+Home, End, Page Up, Page Down, F8 and Shift+F8 spoken (`nvda/source/NVDAObjects/window/winword.py:2186` to 2191).
- [ ] Word's own document class with Control+Shift+B, A and W bound to bold, caps and underline (`nvda/source/appModules/winword.py:74`).
- [ ] Track changes, view type, and collapsing or expanding a heading, each speaking the new state (Control+Shift+E, Control+Alt+O and P, Alt+Shift with minus, equals and the numpad keys), with the French, Italian, Brazilian and European Portuguese layouts' bindings (`nvda/source/appModules/winword.py:30`, `nvda/source/appModules/winword.py:86`, `nvda/source/appModules/winword.py:99`, `nvda/source/appModules/winword.py:126`).
- [ ] Word gaining and losing the foreground, for its view state (`nvda/source/appModules/winword.py:62`, `nvda/source/appModules/winword.py:66`).

### Microsoft Outlook

The module `outlook` (`nvda/source/appModules/outlook.py:1`, `nvda/source/appModules/outlook.py:113`, `nvda/source/appModules/outlook.py:216`); built-in.

- [ ] The plain text message control's parents cleaned up, and other initial fix-ups (`nvda/source/appModules/outlook.py:186`).
- [ ] Check boxes in rule lists toggled by Space with the new state spoken (`nvda/source/appModules/outlook.py:276`, 277).
- [ ] The message list on Outlook 2010: UI Automation's rows used when available (`nvda/source/appModules/outlook.py:286`, 297). A hook that hands the focus on, by asking Windows again which control has the focus; [the extension host](extension-host.md)'s phase builds that request.
- [ ] Address book entries moved by the arrows, Home and End (`nvda/source/appModules/outlook.py:314`, 315, 329).
- [ ] Contact fields: focus put back when the auto-complete list closes or an item is confirmed (`nvda/source/appModules/outlook.py:332`, 334, 341).
- [ ] Auto-complete items spoken when selected (`nvda/source/appModules/outlook.py:349`, 350).
- [ ] The calendar: time slots and appointments announced (`nvda/source/appModules/outlook.py:372`, 453, 456).
- [ ] UI Automation grid rows in the message list read in Outlook's column order (`nvda/source/appModules/outlook.py:524`).
- [ ] The mail viewer as a browse document for read-only messages, where Tab is safe (`nvda/source/appModules/outlook.py:685`, 690, 694, 699, 748). Gap: browse documents supplied by a module. Versions of `mapi32` name one function differently, so both names are tried; without this, Outlook's own properties are not found (`nvda/nvdaHelper/remote/outlook.cpp:63`).
- [ ] Message documents through MSAA and UI Automation, read-only once sent, Tab, Control+Shift+A for change case, with the Finnish, French, Italian and European Portuguese layouts' bindings (`nvda/source/appModules/outlook.py:729`, 731, 740, 769). A field whose text is a document of its own says its text when the focus reaches it; without this, the signature editor says nothing (`nvda/source/speech/speech.py:876`).
- [ ] Date picker buttons and cells without a value repeating the name (`nvda/source/appModules/outlook.py:779`, 784).

## Verification

- Live scenarios for Word (typing, caret keys, tables, formatting commands, browse mode, comments, the review cursor's page commands) and Outlook (the message list, reading, composing with auto-complete, the calendar); the bridge's calls measured for Word's caret keys.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
