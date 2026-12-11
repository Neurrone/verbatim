# Phase: office

This phase delivers the extension interface's second set and the applications that cannot easily be extensions under the first: Microsoft Word, Excel, PowerPoint and Outlook with their charts and Office's shared controls, LibreOffice, Visual Studio, Notepad++, Kindle and Adobe Digital Editions, and the smaller modules that need window messages, the mouse or a text provider of their own. Every item of the second set is used by at least one ported built-in or add-on.

It depends on the `extensions` phase (the host, the API and its first set) and on `browse` (browse mode, which Word, Excel, Outlook's mail viewer, PowerPoint's slide show and Kindle each extend, and the injection helper). Kindle's maths waits for `maths`; the parts read through the display model wait for `display-model`.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (`DocumentFacts` for classic Word, cell memory and Excel's formatting memory); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "What lives in Core and what in extensions", "What Core may ask", "Verification, end to end" and "The office phase: applications' object models".
- [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), sections "What lives in Core and what in extensions", "How Core asks the readers" and "Verification", whose real-API matrix includes Office's object models.
- The extension design: [extensions-design.md](../design/rewrite/extensions-design.md); the boundary rules of [security-model.md](../design/security-model.md).
- CLAUDE.md, "Who decides": every addition to the extension interface is Dickson's, and so is any new kind of request or batch step.

## Designs needed before building

- The Office object-model bridge: how a module reaches Word's, Excel's and PowerPoint's object models and Visual Studio's, bounded by the application boundary and gated by a capability. It must decide, for each application, between UI Automation, the object model called from a reader, and the in-process helper the `browse` phase builds (NVDA reads Word's and Excel's text in process), with each one's cost on the event and speech path measured; which process runs the calls (Dickson's); and how the batch's steps grow to carry it (Dickson's). It sets the real-API matrix's Office column.
- What the bridge and the documents must not preclude: an object-model handle held behind an id with its generation; the text provider named per request (Scintilla's window messages, `nvda/source/NVDAObjects/window/scintilla.py:140`); a named program run whole in the outpost; reads that must run in process answered by the outpost through its helper, never the helper answering Core; Word's paste group reading the caret again (`nvda/source/NVDAObjects/IAccessible/winword.py:492`); a watch on any named value with a bound per module (Office's movement and format keys); an application's own event source held by its outpost and registered again when the worker is replaced (PowerPoint's sink); table navigation as one request run whole with Core's true row and column (`nvda/source/documentBase.py:347`); say-all by row or column; layout tables from an answer flag; indentation as Core's memory per object (`nvda/source/speech/speech.py:1882`). NVDA's swap of a chart axis argument (`nvda/source/NVDAObjects/window/_msOfficeChart.py:975`) is settled by a capture. The design also decides where a module's caret-key declaration with host text runs.
- The text provider hook: how a module supplies a text range implementation (Notepad++'s Scintilla messages, LibreOffice's attribute strings, PowerPoint's text frames, Kindle's pages, Digital Editions' ranges, Visual Studio's editor) that Core's caret, review and say all then use, over the batch's text steps and the text interface the skeleton designs.
- Browse documents supplied by a module: how Word, Excel, Outlook's mail viewer, PowerPoint's slide show and Kindle extend the `browse` phase's document, its quick navigation and its elements list.
- The second set of extension interface items below, each with its consumers, as one list for Dickson.

Decided: Windows Mail, Lync with Skype for Business, and Lotus Notes are discontinued and out of scope; Winamp stays in scope (Dickson, 2026-12-03).

Decisions waiting for Dickson:

- Each design above, and the interface additions it proposes.

## The work

Dispositions: "built-in" is a built-in extension; "Gap:" names what the item needs from the designs above.

### The extension interface's second set

- [ ] Acting in the module's own application, bounded by its application boundary and allowed only while the application holds attention: node actions (invoke, focus, select, expand or collapse, toggle, scroll, and named accessible actions); sending keys and inserting text, typed by Core so no extension holds an input-injection handle; prompts shown by Core; commands scoped to a node; silencing the focus moves a module's own command causes; synthetic nodes over the module's own window; the module's own top-level windows; toast notification actions performed by Core.
- [ ] Text and events: text ranges by unit with format fields, caret and selection; the text provider hook; caret-key declarations; typed-character and caret events to `on-event`; a controller speech hook for the module's application; declared read-only window messages to the module's own application.
- [ ] Output: packaged sounds, tone sequences with pan, a capped PCM lane, and saying all of a node's subtree.
- [ ] A timer with a minimum interval that fires only while the module's application holds attention.
- [ ] Clipboard reads beyond `clipboard-text`, and a clipboard-changed event from Windows' clipboard listener, never polled.
- [ ] The mouse beyond a click: its position and last move, and moving it.
- [ ] Global modules reading every application.
- [ ] Reading speech history, shown at install as receiving all the text Verbatim speaks.
- [ ] The commands Core keeps today that leave it once these items exist, as the `extensions` phase's audit decides.
- [ ] Licence activation for engines that need it, under the extension host's mechanisms.

Not built (Dickson, 2026-11-02): a channel from components inside applications to extensions.

### Office's shared controls

- [ ] Office dialogs' SDM controls: focus refused when they are not focused (`nvda/source/NVDAObjects/IAccessible/msOffice.py:19`). Built-in: a focus veto.
- [ ] Single controls wrapped in their own command bar toolbar read as the control alone (`nvda/source/NVDAObjects/IAccessible/msOffice.py:87`, `nvda/source/NVDAObjects/IAccessible/msOffice.py:92`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2895`). Built-in: node rules. The toolbar is not a presentable ancestor when its `childCount` is 1 (`docs/design/traversal.md` (planned), site 2; `nvda/source/NVDAObjects/IAccessible/msOffice.py:93` to 98).
- [ ] Office XP to 2003 toolbars with broken navigation walked by their children (`nvda/source/NVDAObjects/IAccessible/msOffice.py:110`). Built-in. Its first and last child come from child ids rather than `accNavigate` (`docs/design/traversal.md` (planned), section A2).
- [ ] Command bar list items in colour palettes named by their colour (`nvda/source/NVDAObjects/IAccessible/msOffice.py:144`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2916`). Built-in, `on-node`.
- [ ] The Symbol dialog's grid: the selected symbol read from its static text, and the arrows, Home and End speak it (`nvda/source/NVDAObjects/IAccessible/msOffice.py:179`). Built-in, pass-through commands. The value is the name of the first static text without a keyboard shortcut by `next` (`docs/design/traversal.md` (planned), site 25; `nvda/source/NVDAObjects/IAccessible/msOffice.py:180` to 189).
- [ ] Office status bars read as status bars (`nvda/source/NVDAObjects/IAccessible/msOffice.py:204`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2896`). Built-in: a node rule.
- [ ] Ribbon sections read as groupings (`nvda/source/NVDAObjects/IAccessible/msOffice.py:227`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2897`). Built-in: a node rule.
- [ ] NetUI dialog clients read as dialogs (`nvda/source/NVDAObjects/IAccessible/__init__.py:2372`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2914`). Built-in: a node rule.
- [ ] Office's NetUI placeholder menu item bouncing focus to its menu (up at most 4 parents), and NetUI drop-down anchors named from their previous sibling (`nvda/source/NVDAObjects/UIA/__init__.py:2893` to 2919) (Dickson, 2026-12-11).
- [ ] Office 2010's unnamed drop-down anchors named, and a dead placeholder menu item's focus bounced to its menu (`nvda/source/NVDAObjects/UIA/__init__.py:2895`, `nvda/source/NVDAObjects/UIA/__init__.py:2905`). Built-in: `on-node` and an `on-focus` redirect.
- [ ] Office hyperlink types named (`nvda/source/NVDAObjects/window/_msOffice.py:9`). Built-in, with the object-model bridge.

### Microsoft Word

The module `winword` (`nvda/source/appModules/winword.py:1`, `nvda/source/appModules/winword.py:57`, `nvda/source/appModules/winword.py:58`); built-in, by the object-model bridge design.

- [ ] Word's document through MSAA and the object model: the document object, its caret event, braille and review kept in step after edits (`nvda/source/NVDAObjects/IAccessible/winword.py:30`, `nvda/source/NVDAObjects/IAccessible/winword.py:53`, `nvda/source/NVDAObjects/IAccessible/winword.py:501`).
- [ ] Word's document text: characters, words, lines, paragraphs and format fields read from the object model, with its colour, underline, outline level and case values named (`nvda/source/NVDAObjects/window/winword.py:89`, `nvda/source/NVDAObjects/window/winword.py:157`, `nvda/source/NVDAObjects/window/winword.py:284`, `nvda/source/NVDAObjects/window/winword.py:358`, `nvda/source/NVDAObjects/window/winword.py:379`, `nvda/source/NVDAObjects/window/winword.py:827`, `nvda/source/NVDAObjects/window/winword.py:851`). Gap: the text provider hook.
- [ ] Word's document object for the window classes `_WwG` and `_WwN`, Tab not trapped in `_WwN` (`nvda/source/NVDAObjects/window/winword.py:1665`, `nvda/source/NVDAObjects/window/winword.py:2199`).
- [ ] Word documents and Excel spreadsheets (`EXCEL7`) read through their object models rather than UI Automation when the injection helper can be loaded, unless the user forces UI Automation, as NVDA's window choice does (`nvda/source/UIAHandler/__init__.py:1296`).
- [ ] Word through UI Automation: its document, its text with custom attributes and expand states, its document node, and its title not repeated (`nvda/source/NVDAObjects/UIA/wordDocument.py:53`, `nvda/source/NVDAObjects/UIA/wordDocument.py:63`, `nvda/source/NVDAObjects/UIA/wordDocument.py:479`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1027`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1047`).
- [ ] Word's UIA text changes keeping braille current, and its notifications of edit functions spoken (`nvda/source/NVDAObjects/UIA/wordDocument.py:1055`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1068`).
- [ ] Word's UIA document takes the system caret's events as no caret event, which Chinese input methods flood (NVDA's rule in `IAccessibleHandler`); until then Verbatim handles them as a caret event on every UIA focus.
- [ ] Word's backend chosen by NVDA's setting "use UI Automation to access Microsoft Word document controls" (`nvda/source/config/configSpec.py:308`). Port: a setting.
- [ ] Word browse mode: the document as a browse document with the object model's text, Control+Alt and the arrows moving by table row and column, Tab trapped, and Page Up and Down left to Word (`nvda/source/NVDAObjects/window/winword.py:1476`, `nvda/source/NVDAObjects/window/winword.py:1489`, `nvda/source/NVDAObjects/window/winword.py:1624`, `nvda/source/NVDAObjects/window/winword.py:1628`, `nvda/source/NVDAObjects/window/winword.py:1632`, `nvda/source/NVDAObjects/window/winword.py:1636`). Gap: browse documents supplied by a module.
- [ ] Word UIA browse mode: odd editable fields around inner fields ignored, and Tab (`nvda/source/NVDAObjects/UIA/wordDocument.py:950`, `nvda/source/NVDAObjects/UIA/wordDocument.py:973`).
- [ ] Word's elements list and quick navigation by headings, links, comments, fields, revisions, charts, spelling errors, references, footnotes, endnotes, graphics and tables (`nvda/source/NVDAObjects/window/winword.py:530` to 817, `nvda/source/NVDAObjects/window/winword.py:2223`).
- [ ] Word UIA's elements list and quick navigation by annotations, revisions, references, comments and their replies (`nvda/source/NVDAObjects/UIA/wordDocument.py:72`, `nvda/source/NVDAObjects/UIA/wordDocument.py:88`, `nvda/source/NVDAObjects/UIA/wordDocument.py:97`, `nvda/source/NVDAObjects/UIA/wordDocument.py:141`, `nvda/source/NVDAObjects/UIA/wordDocument.py:188`, `nvda/source/NVDAObjects/UIA/wordDocument.py:408`, `nvda/source/NVDAObjects/UIA/wordDocument.py:432`).
- [ ] Set column header and set row header (Verbatim+Shift+C, Verbatim+Shift+R), twice forgetting it (`nvda/source/NVDAObjects/IAccessible/winword.py:248`, `nvda/source/NVDAObjects/IAccessible/winword.py:300`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1183`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1194`).
- [ ] Report the comment at the caret (Verbatim+Alt+C), twice in a browseable message (`nvda/source/NVDAObjects/IAccessible/winword.py:353`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1154`).
- [ ] Table navigation in the document (Control+Alt with the arrows) and moving by cell (Alt+Home, End, Page Up, Page Down) (`nvda/source/NVDAObjects/IAccessible/winword.py:449`, `nvda/source/NVDAObjects/IAccessible/winword.py:455`, `nvda/source/NVDAObjects/IAccessible/winword.py:461`, `nvda/source/NVDAObjects/IAccessible/winword.py:467`, `nvda/source/NVDAObjects/window/winword.py:1665`).
- [ ] Next and previous paragraph (Control+Down, Control+Up) without counting the document's characters; Control+Page Up and Down moving by line (`nvda/source/NVDAObjects/IAccessible/winword.py:474`, `nvda/source/NVDAObjects/IAccessible/winword.py:485`, `nvda/source/NVDAObjects/window/winword.py:1665`).
- [ ] Spelling check error fields read with the error and its suggestion (`nvda/source/NVDAObjects/IAccessible/winword.py:524`).
- [ ] The protected document pane bouncing focus to its document (`nvda/source/NVDAObjects/IAccessible/winword.py:567`, `nvda/source/NVDAObjects/IAccessible/winword.py:578`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2915`). Built-in: an `on-focus` redirect.
- [ ] Formatting commands that speak the new state: bold, italic, underline, caps, change case, alignment, left indent, superscript and subscript, outline level, font size, line spacing, paragraph spacing, nonprinting characters (`nvda/source/NVDAObjects/window/winword.py:1758`, 1776, 1794, 1823, 1846, 1874, 1899, 1915, 1981, 1998, 2012, 2110, 2131), with the bindings of the Aragonese, Arabic, Catalan, Danish, German, Spanish, Colombian Spanish, Finnish, French, Galician, Italian, Brazilian and European Portuguese, Russian, Turkish and Ukrainian layouts and their unbindings (`nvda/source/locale/<language>/gestures.ini`).
- [ ] Moving a paragraph up or down (Alt+Shift+Up, Down), with its new neighbours spoken (`nvda/source/NVDAObjects/window/winword.py:1939`, `nvda/source/NVDAObjects/window/winword.py:1955`).
- [ ] Tab in the document: in a table the new cell, otherwise the new indent (`nvda/source/NVDAObjects/window/winword.py:2031`).
- [ ] Selection with Alt+Shift+Home, End, Page Up, Page Down, F8 and Shift+F8 spoken (`nvda/source/NVDAObjects/window/winword.py:2186` to 2191).
- [ ] Word's own document class with Control+Shift+B, A and W bound to bold, caps and underline (`nvda/source/appModules/winword.py:74`).
- [ ] Track changes, view type, and collapsing or expanding a heading, each speaking the new state (Control+Shift+E, Control+Alt+O and P, Alt+Shift with minus, equals and the numpad keys), with the French, Italian, Brazilian and European Portuguese layouts' bindings (`nvda/source/appModules/winword.py:30`, `nvda/source/appModules/winword.py:86`, `nvda/source/appModules/winword.py:99`, `nvda/source/appModules/winword.py:126`).
- [ ] Word gaining and losing the foreground, for its view state (`nvda/source/appModules/winword.py:62`, `nvda/source/appModules/winword.py:66`). Built-in: `application-gained` and `application-lost`.

### Microsoft Excel

The module `excel` (`nvda/source/appModules/excel.py:1`, `nvda/source/appModules/excel.py:103`, `nvda/source/appModules/excel.py:121`); built-in, by the object-model bridge design.

- [ ] The cell edit window: redirected to the UIA cell edit element when it is not readable, and its MSAA focus ignored when Excel is read through UI Automation (`nvda/source/appModules/excel.py:25`, `nvda/source/appModules/excel.py:51`). Its display-model reading waits for `display-model`.
- [ ] The broken data validation drop-down list read, and focus put back on Enter, Space or Escape (`nvda/source/appModules/excel.py:61`, `nvda/source/appModules/excel.py:97`).
- [ ] Excel through UI Automation: its custom properties and annotation types registered, its objects, cells (duplicate focus from selecting dropped), worksheet (its grid element replaced on each scroll), tables (focus leaving a table spoken), and the old formula bar's focus suppressed (`nvda/source/NVDAObjects/UIA/excel.py:33`, 88, 103, 110, 547, 578, 590, 593).
- [ ] The UIA cell edit control's typed characters spoken, since it raises no text change (`nvda/source/NVDAObjects/UIA/excel.py:568`, `nvda/source/NVDAObjects/UIA/excel.py:571`).
- [ ] Cell appearance (Verbatim+O) in a browseable message, and the cell's note or comment thread (Verbatim+Alt+C), through UI Automation (`nvda/source/NVDAObjects/UIA/excel.py:200`, `nvda/source/NVDAObjects/UIA/excel.py:509`).
- [ ] Excel's backend chosen by NVDA's setting "use UI Automation to access Microsoft Excel spreadsheet controls when available" (`nvda/source/config/configSpec.py:302`). Port: a setting.
- [ ] Excel through the object model: the base of every Excel object, the window bouncing focus to the active cell and its caret, the worksheet (`nvda/source/NVDAObjects/window/excel.py:782`, 887, 901, 908).
- [ ] Cells through the object model: text with conditional formatting, its states, merged cells, alignment and international settings named (`nvda/source/NVDAObjects/window/excel.py:72`, 88, 169, 1340, 1450, 1610, 2170).
- [ ] Excel browse mode: the sheet as a browse document starting in focus mode, arrows and Control with the arrows moving by cell, row and column, and the elements list (`nvda/source/NVDAObjects/window/excel.py:579`, 657, 661, 665, 669, 673, 677, 681, 685, 745, 753).
- [ ] Quick navigation by charts, comments, formulas, sheets and form controls, through the object model and through cell info (`nvda/source/NVDAObjects/window/excel.py:331` to 559, 1478 to 1602, 2318, 2412).
- [ ] Formatting toggles speaking the new state: bold, italic, underline, strikethrough (Control+B, I, U, 5 and Control+2 to 4), with the Catalan, Spanish, Finnish, French, Galician, Italian, European Portuguese and Turkish layouts' bindings and unbindings (`nvda/source/NVDAObjects/window/excel.py:1287`, 1301, 1315, 1329).
- [ ] Selection and active cell changes spoken: the arrows with Shift and Control, Tab, Enter, and the French and Italian layouts' bindings (`nvda/source/NVDAObjects/window/excel.py:908`).
- [ ] Open a cell's drop-down (Alt+Down), set column and row headers (Verbatim+Shift+C, R), report and edit a cell's note (Verbatim+Alt+C, Shift+F2) in an edit dialog (`nvda/source/NVDAObjects/window/excel.py:775`, 1645, 1677, 1708, 1930, 1953). The drop-down is found by window `previous` from the cell's root window, while no focus is pending, to class `EXCEL:` on the same thread (`docs/design/traversal.md` (planned), site 39; `nvda/source/NVDAObjects/window/excel.py:808` to 822).
- [ ] Typing in a protected cell refused with a message (`nvda/source/NVDAObjects/window/excel.py:1855`).
- [ ] The selection read as a range (`nvda/source/NVDAObjects/window/excel.py:2015`).
- [ ] Data validation drop-downs: items read, focus spoken, selection changed by the arrows, closed by Escape, Enter or Space (`nvda/source/NVDAObjects/window/excel.py:2068`, 2098, 2155, 2159).
- [ ] Form controls: their actions on Enter and Space, list boxes and drop-downs moved by the arrows, scroll bars by the arrows and Page keys (`nvda/source/NVDAObjects/window/excel.py:2181`, 2306, 2497, 2536, 2549, 2572, 2589, 2596, 2607, 2650, 2654, 2658, 2662).

### Office charts

- [ ] Charts in Excel and PowerPoint: the chart object, its element list moved by the arrows, Enter or Space entering it, Escape leaving it (`nvda/source/NVDAObjects/window/_msOfficeChart.py:498`, 531, 536, 549, 642, 648).
- [ ] Chart elements read with their details: series, points, axes and their titles, trend lines, chart title, chart and plot areas, legend with entries and keys, data table (`nvda/source/NVDAObjects/window/_msOfficeChart.py:376`, 661, 734, 817, 942, 1009, 1033, 1095, 1117, 1147, 1180, 1198, 1234, 1256).
- [ ] Report the element with extra information (Verbatim+D), its colour (Verbatim+F), and a series' colour (Verbatim+5) (`nvda/source/NVDAObjects/window/_msOfficeChart.py:429`, 432, 788).

### Microsoft PowerPoint

The module `powerpnt` (`nvda/source/appModules/powerpnt.py:1`, `nvda/source/appModules/powerpnt.py:1605`, `nvda/source/appModules/powerpnt.py:1720`); built-in, by the object-model bridge design.

- [ ] The object model fetched from the document window, and its application events received (`nvda/source/appModules/powerpnt.py:57`, 77, 283).
- [ ] The document window bouncing focus to the selected slide, shape or text frame; Tab, Shift+Tab and the arrows changing the selection (`nvda/source/appModules/powerpnt.py:306`).
- [ ] The outline pane, slides, masters and their base object, Escape changing the selection (`nvda/source/appModules/powerpnt.py:505`, 510, 529, 537, 540, 559, 583).
- [ ] Shapes read with their position and overlap, moved by the arrows with their new place spoken, Enter or F2 into their text (`nvda/source/appModules/powerpnt.py:588`).
- [ ] Chart shapes: Enter or Space interacts with the chart (`nvda/source/appModules/powerpnt.py:1027`, 1053).
- [ ] Tables and their cells with row and column counts (`nvda/source/appModules/powerpnt.py:1259`, 1273).
- [ ] Text frames, table cell text frames (Tab and arrows into the next cell) and notes, their text from the object model, and Backspace spoken (`nvda/source/appModules/powerpnt.py:1062`, 1304, 1333, 1340, 1352). Gap: the text provider hook.
- [ ] The slide show as a browse document, notes mode toggled (Control+Shift+S), slides changed by Space, Enter, Backspace and Page keys, focus on the show handled (`nvda/source/appModules/powerpnt.py:1357`, 1416, 1427, 1434, 1467, 1471, 1476, 1489). Gap: browse documents supplied by a module.

### Microsoft Outlook

The module `outlook` (`nvda/source/appModules/outlook.py:1`, `nvda/source/appModules/outlook.py:113`, `nvda/source/appModules/outlook.py:216`); built-in.

- [ ] The plain text message control's parents cleaned up, and other initial fix-ups (`nvda/source/appModules/outlook.py:186`). Built-in: node rules.
- [ ] Check boxes in rule lists toggled by Space with the new state spoken (`nvda/source/appModules/outlook.py:276`, 277).
- [ ] The message list on Outlook 2010: UI Automation's rows used when available (`nvda/source/appModules/outlook.py:286`, 297).
- [ ] Address book entries moved by the arrows, Home and End (`nvda/source/appModules/outlook.py:314`, 315, 329).
- [ ] Contact fields: focus put back when the auto-complete list closes or an item is confirmed (`nvda/source/appModules/outlook.py:332`, 334, 341).
- [ ] Auto-complete items spoken when selected (`nvda/source/appModules/outlook.py:349`, 350).
- [ ] The calendar: time slots and appointments announced (`nvda/source/appModules/outlook.py:372`, 453, 456).
- [ ] UI Automation grid rows in the message list read in Outlook's column order (`nvda/source/appModules/outlook.py:524`).
- [ ] The mail viewer as a browse document for read-only messages, where Tab is safe (`nvda/source/appModules/outlook.py:685`, 690, 694, 699, 748). Gap: browse documents supplied by a module.
- [ ] Message documents through MSAA and UI Automation, read-only once sent, Tab, Control+Shift+A for change case, with the Finnish, French, Italian and European Portuguese layouts' bindings (`nvda/source/appModules/outlook.py:729`, 731, 740, 769).
- [ ] Date picker buttons and cells without a value repeating the name (`nvda/source/appModules/outlook.py:779`, 784). Built-in: node rules.

### LibreOffice

The module `soffice` (`nvda/source/appModules/soffice.py:1`, `nvda/source/appModules/soffice.py:586`, `nvda/source/appModules/soffice.py:587`); built-in.

- [ ] Text with formatting read from IAccessible2's attribute strings, and the helper methods (`nvda/source/appModules/soffice.py:33`, 54). Gap: the text provider hook.
- [ ] Text fields: value changes spoken after a formatting command (`nvda/source/appModules/soffice.py:245`, 257).
- [ ] Table cells without redundant states and row and column numbers; IAccessible2 table cells speaking selection added and removed (`nvda/source/appModules/soffice.py:269`, 302, 305, 314).
- [ ] Tables speaking selection within them (`nvda/source/appModules/soffice.py:377`, 378).
- [ ] Toolbar toggle buttons' new state spoken after a formatting command (`nvda/source/appModules/soffice.py:384`, 385). A toolbar item is one with a toolbar ancestor, up by parent (`docs/design/traversal.md` (planned), site 37; `nvda/source/appModules/soffice.py:37` to 44).
- [ ] Paragraphs without redundant information (`nvda/source/appModules/soffice.py:405`).
- [ ] The document: its text with the page and position, and formatting commands (Control+0 to 5, Control+B, I, U and the rest) announcing what changed, with the Catalan, Spanish, French and Italian layouts' bindings (`nvda/source/appModules/soffice.py:434`, 451, 562). The document is NVDA's compound document over `flowsTo` chains (`docs/design/traversal.md` (planned), site 32; `nvda/source/compoundDocuments.py:289` to 382, 445 to 460, 522 to 529): text objects by `flowsTo` to the end object, a move one `flowsTo` or `flowsFrom` per unit, selection ends while selected, fields and positions up by parent to the root reading each control field and `indexInParent`, and membership up by parent, false on a window change.
- [ ] Word processor documents recognised (`nvda/source/appModules/soffice.py:610`).
- [ ] LibreOffice's status bar found by a pre-order search below the foreground, depth 5, through dialogs, frames and panes only (`nvda/source/appModules/soffice.py:621` to 644) (Dickson, 2026-12-11).

### Visual Studio

The module `devenv` (`nvda/source/appModules/devenv.py:1`, `nvda/source/appModules/devenv.py:43`, `nvda/source/appModules/devenv.py:58`); built-in, by the object-model bridge design.

- [ ] The module's version from Visual Studio itself, and its window types (`nvda/source/appModules/devenv.py:32`, 43).
- [ ] The WPF text view with line numbers taken out of its text (`nvda/source/appModules/devenv.py:97`, 134). Gap: the text provider hook.
- [ ] The text edit pane read through Visual Studio's object model, its value changes (`nvda/source/appModules/devenv.py:138`, 203, 229).
- [ ] The object browser's trees giving their focused item (`nvda/source/appModules/devenv.py:233`).
- [ ] Old editors read through the display model, waiting for `display-model` (`nvda/source/appModules/devenv.py:58`).

### Other applications with their own text

- [ ] Notepad++: its edit control, text through Scintilla's messages for 64-bit builds 8.3 and later with ranges past 2 GB (`nvda/source/appModules/notepadPlusPlus.py:1`, 22, 35, 52, 70, 71). Built-in. Gap: the text provider hook and read-only window messages. Takes with it Scintilla's rule that caret shows and hides are no caret event, which the `product` phase ports.
- [ ] Kindle: a page view whose text is read with page positions, page turns and moves by page, the selection options (Control+C, Applications, Shift+F10), find refused with a message, focus on the table of contents during page turns ignored, its elements list, maths, and initial fix-ups (`nvda/source/appModules/kindle.py:1`, 34, 40, 56, 114, 119, 127, 255, 259, 263, 268, 393, 420, 431, 439, 440, 456). Built-in. Gap: browse documents supplied by a module and the text provider hook; maths waits for `maths`. A table cell is found up from the position's object to the first with a table, stopping at the document root (`docs/design/traversal.md` (planned), sites 21 and 37; `nvda/source/appModules/kindle.py:77` to 80).
- [ ] Adobe Digital Editions: book content whose ranges expanded to a character are degenerate, read correctly (`nvda/source/appModules/digitaleditions.py:1`, 17, 23, 50, 51). Built-in. Gap: the text provider hook.

### Modules needing the second set

- [ ] Winamp: its main window speaking shuffle and repeat (S, R) and track changes, the playlist editor speaking its items as they move, its file info, and initial fix-ups (`nvda/source/appModules/winamp.py:1`, 39, 60, 61, 65, 73, 74, 77, 89, 107, 136, 143, 155). Built-in. Gap: read-only window messages to the application.
- [ ] File Explorer's tool tips not spoken when their text equals the focused tray icon's name (`nvda/source/appModules/explorer.py:116`, `nvda/source/appModules/explorer.py:153`). Built-in in the File Explorer module. Gap: the mouse's position and last move.

## Verification

- The contract suite grows with every item of the second set: a test component per new import, its refusal outside the application boundary, its capability row.
- The real-API matrix's Office object-model column, every cell supported, planned or not applicable; the window-message cells for Scintilla and Winamp; IAccessible2 text attributes for LibreOffice.
- Recordings with live NVDA and live scenarios for Word (typing, caret keys, tables, formatting commands, browse mode, comments), Excel (cells, selection, formatting, notes, charts, drop-downs), PowerPoint (slides, shapes, text frames, the slide show), Outlook (the message list, reading a message, composing with auto-complete, the calendar), LibreOffice Writer and Calc, Visual Studio's editor, Notepad++, Kindle and Digital Editions.
- Office, Visual Studio, Notepad++, LibreOffice, Kindle and Digital Editions need installing on the runner; an application counts as supported only once its live scenarios run there.
- Measurements of the bridge's calls on the event and speech path for Word's caret keys and Excel's cell moves against the budget.

## Exit

- Every item above checked or ruled, and every item of the second set used by at least one ported built-in or add-on, each boundary rule with its test, and the call ledger showing no cost for a module that imports none of them.
- Each application's NVDA reference runs come down once every NVDA item of its module is implemented.

## Progress

Parity: 0 of 93 NVDA items in scope done.

Out of scope: 21 rows (application modules for discontinued applications: Windows Mail, Lync and Lotus Notes with its document backend) (Dickson, 2026-12-03).
