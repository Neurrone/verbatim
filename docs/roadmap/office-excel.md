# Office: Excel, PowerPoint and LibreOffice

Microsoft Excel with its charts, PowerPoint, and LibreOffice, over the object-model bridge built for Word.

## The work

### Microsoft Excel

The module `excel` (`nvda/source/appModules/excel.py:1`, `nvda/source/appModules/excel.py:103`, `nvda/source/appModules/excel.py:121`); built-in, by the object-model bridge design.

- [ ] The cell edit window: redirected to the UIA cell edit element when it is not readable, and its MSAA focus ignored when Excel is read through UI Automation (`nvda/source/appModules/excel.py:25`, `nvda/source/appModules/excel.py:51`). The UI Automation field, waited for up to half a second, is given the old window's parent; without this, starting to edit a cell says a run of containers around the field (`nvda/source/appModules/excel.py:32`). Its display-model reading waits for `display-model`.
- [ ] The broken data validation drop-down list read, its parent the desktop since its own parents loop, and focus put back on Enter, Space or Escape. Its two rules are written and wait for that parent (`data-validation-` in `docs/porting/rules/apps-a-to-l.rules.toml`) (`nvda/source/appModules/excel.py:61`, `nvda/source/appModules/excel.py:97`).
- [ ] Excel through UI Automation: its custom properties and annotation types registered, its objects, cells (duplicate focus from selecting dropped), worksheet (its grid element replaced on each scroll), tables (focus leaving a table spoken), and the old formula bar's focus suppressed (`nvda/source/NVDAObjects/UIA/excel.py:33`, 88, 103, 110, 547, 578, 590, 593). With it ship the rules `excel-cells` and `excel-sheet-is-not-selected`, the second once Office can be tried.
- [ ] The UIA cell edit control: braille follows the caret at each typed character, since the field raises no text change; the character itself is spoken by the ordinary code (`nvda/source/NVDAObjects/UIA/excel.py:568`, `nvda/source/NVDAObjects/UIA/excel.py:571`).
- [ ] Cell appearance (Verbatim+O) in a browseable message, and the cell's note or comment thread (Verbatim+Alt+C), through UI Automation (`nvda/source/NVDAObjects/UIA/excel.py:200`, `nvda/source/NVDAObjects/UIA/excel.py:509`).
- [ ] Excel's backend chosen by NVDA's setting "use UI Automation to access Microsoft Excel spreadsheet controls when available" (`nvda/source/config/configSpec.py:302`).
- [ ] Excel through the object model: the base of every Excel object, the window bouncing focus to the active cell and its caret, the worksheet (`nvda/source/NVDAObjects/window/excel.py:782`, 887, 901, 908).
- [ ] Cells through the object model: text with conditional formatting, its states, merged cells and alignment named (`nvda/source/NVDAObjects/window/excel.py:72`, 88, 1340, 1450, 1610, 2170). Formatting that differs from the last cell's is said before the cell, by the user's settings; without this, bold or colour is never heard while moving. The last formatting is kept with the sheet, the same one from cell to cell, or all of it is said again at every move (`nvda/source/NVDAObjects/window/excel.py:1974`, 1245). `Format` (`crates/deterministic/verbatim-model/src/format.rs`) gains fields for the vertical alignment, the borders, the second background colour and the pattern.
- [ ] Excel browse mode: the sheet as a browse document starting in focus mode, arrows and Control with the arrows moving by cell, row and column, and the elements list (`nvda/source/NVDAObjects/window/excel.py:579`, 657, 661, 665, 669, 673, 677, 681, 685, 745, 753). Escape never goes back to browse mode, since the sheet starts in focus mode; without this, it is taken from Excel, where it cancels an edit or a cut (`nvda/source/NVDAObjects/window/excel.py:581`).
- [ ] Quick navigation by charts, comments, formulas, sheets and form controls, through the object model and through cell info (`nvda/source/NVDAObjects/window/excel.py:331` to 559, 1478 to 1602, 2318, 2412). After a chart is activated, NVDA asks another object any one question, since until then the arrows move the chart itself about the sheet (`nvda/source/NVDAObjects/window/excel.py:367`). The address given to the helper has its commas replaced by the user's list separator, the one international setting read, which is never spoken; without this, comments and formulas are not listed where the separator is a semicolon, as in French (`nvda/source/NVDAObjects/window/excel.py:1526`, 169).
- [ ] Formatting toggles speaking the new state: bold, italic, underline, strikethrough (Control+B, I, U, 5 and Control+2 to 4), with the Catalan, Spanish, Finnish, French, Galician, Italian, European Portuguese and Turkish layouts' bindings and unbindings (`nvda/source/NVDAObjects/window/excel.py:1287`, 1301, 1315, 1329).
- [ ] Selection and active cell changes spoken: Tab and Enter, each also with Shift, for the active cell; for the selection, the arrows, Home and End, alone and with Shift, Control or both, Page Up and Page Down alone and with Shift, Alt, Control or Alt+Shift, Shift+Space, Control+Space, Control+A, Control+Shift+8, Control+V, Control+Y, Control+Z, Alt+Backspace and Shift+F11; and the French and Italian layouts' bindings (`nvda/source/NVDAObjects/window/excel.py:908`, 1140, 1199). The old selection can fail when it is compared after a cut and paste, and then counts as another; without this, the pasted selection may not be said (`nvda/source/NVDAObjects/window/excel.py:1786`).
- [ ] Open a cell's drop-down (Alt+Down), set column and row headers (Verbatim+Shift+C, R), report and edit a cell's note (Verbatim+Alt+C, Shift+F2) in an edit dialog (`nvda/source/NVDAObjects/window/excel.py:775`, 1645, 1677, 1708, 1930, 1953). Traversal: typed-protocol site 39.
- [ ] Typing in a locked cell of a protected sheet: any character from space on plays Windows' default sound and is not spoken. There is no message, and Excel still gets the key (`nvda/source/NVDAObjects/window/excel.py:1855`).
- [ ] The selection read as a range (`nvda/source/NVDAObjects/window/excel.py:2015`).
- [ ] Data validation drop-downs: items read, focus spoken, selection changed by the arrows, closed by Escape, Enter or Space (`nvda/source/NVDAObjects/window/excel.py:2068`, 2098, 2155, 2159).
- [ ] Form controls: their actions on Enter and Space, list boxes and drop-downs moved by the arrows, scroll bars by the arrows and Page keys (`nvda/source/NVDAObjects/window/excel.py:2181`, 2306, 2497, 2536, 2549, 2572, 2589, 2596, 2607, 2650, 2654, 2658, 2662).

### Office charts

- [ ] Charts in Excel and PowerPoint: the chart object, its element list moved by the arrows, Enter or Space entering it, Escape leaving it (`nvda/source/NVDAObjects/window/_msOfficeChart.py:498`, 531, 536, 549, 642, 648). The chart's keys are commands on one control, in Office's second set. Report formatting, on the same key as one of them, does not conflict: the focused control's own commands come before the general ones.
- [ ] Chart elements read with their details: series, points, axes and their titles, trend lines, chart title, chart and plot areas, legend with entries and keys, data table (`nvda/source/NVDAObjects/window/_msOfficeChart.py:376`, 661, 734, 817, 942, 1009, 1033, 1095, 1117, 1147, 1180, 1198, 1234, 1256).
- [ ] Report the element with extra information (Verbatim+D), and a series' or a pie slice's colour (Verbatim+5) (`nvda/source/NVDAObjects/window/_msOfficeChart.py:429`, 788). Do not copy NVDA's Verbatim+F here: it speaks a colour only for a whole series, with -1 as its point, which nothing in NVDA makes, so it says nothing (`nvda/source/NVDAObjects/window/_msOfficeChart.py:432`).

### Microsoft PowerPoint

The module `powerpnt` (`nvda/source/appModules/powerpnt.py:1`, `nvda/source/appModules/powerpnt.py:1605`, `nvda/source/appModules/powerpnt.py:1720`); built-in, by the object-model bridge design.

- [ ] The object model fetched from the document window, and its application events received (`nvda/source/appModules/powerpnt.py:57`, 77, 283). Only a `paneClassDC` window is asked for it; for any other, the editing window from PowerPoint 2013 on included, it comes from the running application, which gives the window of the active slide show or else the presentation's first window. Asking today's editing window makes protected view unstable (`nvda/source/appModules/powerpnt.py:1656`, 1691). An event that arrives while a change of selection is being handled is ignored; without this, a slide or shape is said twice after an arrow key (`nvda/source/appModules/powerpnt.py:449`). With it ships the rule `slides-through-msaa`.
- [ ] The document window bouncing focus to the selected slide, shape or text frame, and doing so again after Tab, Shift+Tab, the arrows, Page Up, Page Down, Home and End, their Shift and Control forms, Delete and Backspace; without the later ones, Page Down to the next slide or deleting a shape says nothing (`nvda/source/appModules/powerpnt.py:306`, 468, 476).
  - Text in a table cell or in the notes does not name the text frame it is in. The cell is found by walking the table for the selected one, and the notes are the second shape of the slide's notes page; without this, typing in either is silent (`nvda/source/appModules/powerpnt.py:380`, 421).
- [ ] The outline pane, slides, masters and their base object, Escape changing the selection (`nvda/source/appModules/powerpnt.py:505`, 510, 529, 537, 540, 559, 583). The outline pane's text is read only as drawn text, so its caret keys wait for the [display model](display-model.md); until then they are silent (`nvda/source/appModules/powerpnt.py:505`).
- [ ] Shapes read with their position and overlap, moved by the arrows with their new place spoken, Enter or F2 into their text (`nvda/source/appModules/powerpnt.py:588`). A shape's role is said in words of its own, "10-point star" for one; without this, it is only "shape" (`nvda/source/appModules/powerpnt.py:969`). The rule and the hook that say it come with this item ([the rules of extensions](../design/extension-rules.md), "How the format grows").
- [ ] Chart shapes: Enter or Space interacts with the chart (`nvda/source/appModules/powerpnt.py:1027`, 1053).
- [ ] Tables and their cells with row and column counts (`nvda/source/appModules/powerpnt.py:1259`, 1273). The shape inside a cell answers almost nothing, so the cell itself is the parent of its text; without this, entering a cell fails or says a shape with no name (`nvda/source/appModules/powerpnt.py:399`).
- [ ] Text frames, table cell text frames (Tab and arrows into the next cell) and notes, their text from the object model, and Backspace spoken (`nvda/source/appModules/powerpnt.py:1062`, 1304, 1333, 1340, 1352). Gap: the text provider hook.
  - The selected range cannot be moved or widened, so the text comes from the whole frame it is in; without this, the line and word keys read only the selection (`nvda/source/appModules/powerpnt.py:368`).
  - A line break inside a paragraph, which PowerPoint gives as a vertical tab, becomes a line feed; without this, it is an unknown character (`nvda/source/appModules/powerpnt.py:1112`).
  - After Backspace, the typed word is told of it, since PowerPoint sends no character for that key; without this, a word echoed from the program's own characters has the deleted letters too (`nvda/source/appModules/powerpnt.py:1333`).
- [ ] The slide show as a browse document, notes mode toggled (Control+Shift+S), slides changed by Space, Enter, Backspace and Page keys, focus on the show handled (`nvda/source/appModules/powerpnt.py:1357`, 1416, 1427, 1434, 1467, 1471, 1476, 1489). Gap: browse documents supplied by a module.

### LibreOffice

The module `soffice` (`nvda/source/appModules/soffice.py:1`, `nvda/source/appModules/soffice.py:586`, `nvda/source/appModules/soffice.py:587`); built-in.

- [ ] Text with formatting read from IAccessible2's attribute strings, and the helper methods (`nvda/source/appModules/soffice.py:33`, 54). Gap: the text provider hook. An empty paragraph counts as one character long, so that the bullet or number of an empty list item is heard; NVDA notes that LibreOffice may no longer need it, so try one first (`nvda/source/appModules/soffice.py:231`).
- [ ] Text fields: value changes spoken after a formatting command (`nvda/source/appModules/soffice.py:245`, 257). A heading's level is the attribute `heading-level` in Apache OpenOffice, where LibreOffice has `level`; without this, OpenOffice's headings have none (`nvda/source/appModules/soffice.py:248`).
- [ ] Table cells without redundant states and row and column numbers; IAccessible2 table cells speaking selection added and removed (`nvda/source/appModules/soffice.py:269`, 302, 305, 314).
- [ ] Tables speaking selection within them (`nvda/source/appModules/soffice.py:377`, 378). The cells that are selected are read from the table, so that "A1 5 through B3 7" and a merged cell's span are said; without this, Calc does not say which cells are selected (`nvda/source/appModules/soffice.py:328`).
- [ ] Toolbar toggle buttons' new state spoken after a formatting command (`nvda/source/appModules/soffice.py:384`, 385). Traversal: typed-protocol site 37.
- [ ] Paragraphs without redundant information (`nvda/source/appModules/soffice.py:405`).
- [ ] The document: its text with the page and position, and formatting commands (Control+0 to 5, Control+B, I, U and the rest) announcing what changed, with the Catalan, Spanish, French and Italian layouts' bindings (`nvda/source/appModules/soffice.py:434`, 451, 562). Traversal: typed-protocol site 32. Backspace and Control+Backspace: the paragraph's text and the caret are read before and after the key, and what is gone between them is spoken, since Control+Backspace takes the space after a word too. Reading the character or word before the key, as Core does, would say the wrong text for Control+Backspace (`nvda/source/appModules/soffice.py:493`). A table with no caret of its own is still announced; without this, tables in Writer are not read (`nvda/source/compoundDocuments.py:554`).
- [ ] Word processor documents recognised (`nvda/source/appModules/soffice.py:610`).
- [ ] LibreOffice's status bar found by a pre-order search below the foreground, depth 5, through dialogs, frames and panes only (`nvda/source/appModules/soffice.py:621` to 644).

## Verification

- Live scenarios for Excel (cells, selection, formatting, notes, charts, drop-downs), PowerPoint (slides, shapes, text frames, the slide show), and LibreOffice Writer and Calc; the bridge's calls measured for Excel's cell moves.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
