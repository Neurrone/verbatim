# Display model

A GDI display model reads the text applications draw, for programs with no text API: PuTTY, SecureCRT, Tera Term and mIRC, and the window classes in Excel, Visual Studio and other applications that NVDA reads through it. It is delivered by the in-process helper that browse mode builds, as the helper's second in-process client; its output is synthetic nodes, and live output goes through the terminal's announcement and flood rules. It gives screen review a third, pixel-faithful text source and text under the mouse in applications with no text API.

NVDA's behaviour is described in [The display model](../nvda/display-model.md).

## Rules that apply

- [The state plan](../porting/state.md): the planned records this phase builds (the injection helper's reducer, not yet shaped); a record the plan lacks is shaped there first.

## Designs needed before building

- The display model is built, tentatively, with no re-triage gate.
- The display model design. The helper is already in these applications; which of them have their drawing functions replaced is a decision Dickson takes on it ([ADR 0013](../../books/dev/src/reference/adr/0013-the-helper-in-applications.md)). It must decide:
  - the GDI text-output hooks (`ExtTextOutW` and family) in the helper, and a per-window text model of chunk rectangles, baseline ordering and invalidation on redraw;
  - a live-text diff over that model, feeding the terminal's announcements;
  - screen review's third source and text under the mouse.
  - a module's read of the text drawn in a control's rectangle, without which the console's tool tips, uTorrent's file column and Office's old dialogs cannot be corrected by their modules (`nvda/source/appModules/utorrent.py:43`).

## NVDA's items

Every row of the port list in this phase (27 rows), one item per behaviour, with key bindings grouped onto their command. Each item's placement, Core or a built-in extension, is in the port list's rulings.

### Applications read through the display model

- [ ] Event `gainFocus` handled by `Input` in `appModules`. `nvda/source/appModules/mirc.py:16`.
- [ ] Event `loseFocus` handled by `Input` in `appModules`. `nvda/source/appModules/mirc.py:28`.
- [ ] Event `nameChange` handled by `AppModule` in `appModules`. `nvda/source/appModules/ttermpro.py:24`.
- [ ] `mirc` takes `StaticText` off its message window (window class `Static`, control id 32918), and puts the live drawn text of the next item in its place; as static text, no message is spoken. `nvda/source/appModules/mirc.py:38`.
- [ ] `mirc` chooses `DisplayModelLiveText` (selected when: (obj.windowClassName == 'Static' and obj.windowControlID == 32918)). `nvda/source/appModules/mirc.py:34`.
- [ ] `mirc` chooses `Input` (selected when: (obj.windowClassName == 'RichEdit20W' and obj.windowControlID == 32921)). `nvda/source/appModules/mirc.py:34`.
- [ ] `putty` takes `DisplayModelEditableText` off its terminal (window class `PuTTY`, client role), and puts `DisplayModelLiveText` with typed characters from the keyboard (`KeyboardHandlerBasedTypedCharSupport`) in its place; as an editable text, new output is not spoken. `nvda/source/appModules/putty.py:28`, `nvda/source/appModules/putty.py:32`.
- [ ] `securecrt` takes `DisplayModelEditableText` off its terminal (a window class of `AfxFrameOrView`, two digits or more and `u`, client role), and puts `Terminal` with `DisplayModelLiveText` in its place; as an editable text, new output is not spoken. `nvda/source/appModules/securecrt.py:28`, `nvda/source/appModules/securecrt.py:31`.
- [ ] `ttermpro` takes `DisplayModelEditableText` off its terminal (window class `VTWin32`, client role), and puts `Terminal` with `DisplayModelLiveText` in its place; as an editable text, new output is not spoken. `nvda/source/appModules/ttermpro.py:19`, `nvda/source/appModules/ttermpro.py:22`.
- [ ] Class `mintty.AppModule` (bases: putty.AppModule). `nvda/source/appModules/mintty.py:6`.
- [ ] Class `mirc.Input` (bases: Window; selected by: (obj.windowClassName == 'RichEdit20W' and obj.windowControlID == 32921) [appModules/mirc.py:34 chooseNVDAObjectO). `nvda/source/appModules/mirc.py:15`. While the focus is in the input line, new text of the message window beside it is spoken: it is live text of a control that a rule names, and needs no hook for losing the focus.
- [ ] Class `mirc.AppModule` (bases: appModuleHandler.AppModule). `nvda/source/appModules/mirc.py:33`.
- [ ] Class `putty.AppModule` (bases: appModuleHandler.AppModule). `nvda/source/appModules/putty.py:17`.
- [ ] Class `securecrt.AppModule` (bases: appModuleHandler.AppModule). `nvda/source/appModules/securecrt.py:21`.
- [ ] Class `ttermpro.AppModule` (bases: appModuleHandler.AppModule). `nvda/source/appModules/ttermpro.py:15`.
- [ ] App module `mintty` (executables: mintty). `nvda/source/appModules/mintty.py:1`.
- [ ] App module `mirc` (executables: mirc). `nvda/source/appModules/mirc.py:1`.
- [ ] App module `putty` (executables: putty). `nvda/source/appModules/putty.py:1`.
- [ ] App module `securecrt` (executables: securecrt). `nvda/source/appModules/securecrt.py:1`.
- [ ] App module `ttermpro` (executables: ttermpro). `nvda/source/appModules/ttermpro.py:1`.
- [ ] Microsoft Management Console's unnamed tool tips (`toolTipWithEmptyName`, chosen for a `tooltips_class32` window with no name): named from their drawn text, and the same tool tip not repeated. `nvda/source/appModules/mmc.py:42`, `nvda/source/appModules/mmc.py:45`, `nvda/source/appModules/mmc.py:50`, `nvda/source/appModules/mmc.py:68`. Until then the tool tip is heard with no name.
- [ ] uTorrent's Add Torrent dialog (`TorrentContentsListItem`): the file name column, which no API exposes, read from the drawn text in the column's rectangle. `nvda/source/appModules/utorrent.py:38`, `nvda/source/appModules/utorrent.py:43`, `nvda/source/appModules/utorrent.py:72`.
- [ ] Fast Log Entry's edit fields (`TSynMemo`), read through the display model with no name, since their window text is garbage; the class that reads that text, `UnidentifiedEdit`, is taken off. `nvda/source/appModules/fastlogentry.py:1`, `nvda/source/appModules/fastlogentry.py:11`, `nvda/source/appModules/fastlogentry.py:15`, `nvda/source/appModules/fastlogentry.py:18`.
- [ ] Lists in Office's old dialogs (`bosa_sdm`): an unnamed item is named by its drawn text, tried first in a current Office; without this, it has no name (`nvda/source/NVDAObjects/IAccessible/msOffice.py:27`).

### The display model

- [x] Command `test_navigatorDisplayModelText`: the `test_navigatorDisplayModelText` command, which NVDA leaves undescribed:NVDA+control+f2`). `nvda/source/globalCommands.py:3247`. Not applicable: NVDA's unbound developer test command.
- [ ] Event `valueChange` handled by `DisplayModelEditableText` in `NVDAObjects`. `nvda/source/NVDAObjects/window/__init__.py:420`.
- [ ] Class `__init__.DisplayModelEditableText` (bases: EditableTextWithoutAutoSelectDetection, Window): a window that no class knows as an edit field, which holds a blinking caret and gives no text. `nvda/source/NVDAObjects/window/__init__.py:416`, `nvda/source/NVDAObjects/window/__init__.py:157`. Edit fields of class `EDTBX` in Excel's old dialogs are read this way too, their class `UnidentifiedEdit` taken off; without this, such a field has no text (`nvda/source/appModules/excel.py:127`). Visual Studio's old editor (`VsTextEditPane`) is not, once Visual Studio's object model answers: the class is taken off it (`nvda/source/appModules/devenv.py:66`).
- [ ] Class `__init__.DisplayModelLiveText` (bases: LiveText, Window; selected by: (obj.windowClassName == 'Static' and obj.windowControlID == 32918) [appModules/mirc.py:34 chooseNVDAOb). `nvda/source/NVDAObjects/window/__init__.py:425`.
- [ ] Screen review mode, which joins the review modes that [browse mode](browse.md)'s commands switch between.
- [ ] The text drawn on the screen as the name of a control that has none, and as the text of a list that its program paints: a static text around the focus (`nvda/source/NVDAObjects/IAccessible/__init__.py:2768` to 2776), a menu item with no name (2700), and one of the fallbacks for an embedded object's name (`nvda/source/NVDAObjects/window/edit.py:816`). A menu item's text is the one drawn at its place, so the place converted for a scaled screen ([the screen curtain and highlight](curtain.md)) serves the name too; without this, such items in 32-bit programs, such as Dev-C++ and Balabolka, get a wrong name or none (`nvda/source/NVDAObjects/IAccessible/__init__.py:2700` and 2720, issues 19225 and 20158).

### NVDA mechanisms behind the items

- [ ] Text in a rectangle read from the model, with right-to-left runs normalized and chunks ordered into lines. `nvda/source/displayModel.py:233`, `nvda/source/displayModel.py:46`, `nvda/source/displayModel.py:89`. Never asked of Start's search or of Windows' shell flyouts, whose suspended process would freeze the caller (`nvda/source/appModules/searchui.py:71`, `nvda/source/appModules/shellexperiencehost.py:61`). In a line from right to left, the direction of a run that holds numbers is decided here, since Windows tells it wrong; without this, numbers in Arabic or Hebrew lines are reversed (`nvda/nvdaHelper/remote/gdiHooks.cpp:458`). KMPlayer draws a picture over its menu items, which must not clear their text; without this, they have none (`nvda/nvdaHelper/remote/gdiHooks.cpp:960`). A copy to or from a rectangle without width or height is left out; without this, the program is brought down (`nvda/nvdaHelper/remote/displayModel.cpp:233`). The item's place in a menu is converted for the display's scaling before its drawn text is read; without this, nameless menu items of old 32-bit programs get a wrong label at more than 100% (`nvda/source/NVDAObjects/IAccessible/__init__.py:2616`).
- [ ] Caret and focus rectangles found from the drawn caret and highlight. `nvda/source/displayModel.py:209`, `nvda/source/displayModel.py:276`.
- [ ] Text change notifications requested per window and delivered on redraw. `nvda/source/displayModel.py:296`, `nvda/source/displayModel.py:319`.
- [ ] The display model's text range, editable form included, for review and the caret. `nvda/source/displayModel.py:327`, `nvda/source/displayModel.py:699`.

## Verbatim's own work

- [ ] A PuTTY session readable with live output announcement and the screen review commands, with no fidelity regression elsewhere.
- [ ] Screen review as a spatial projection of the tree (architecture decision D11): visible nodes ordered by bounding rectangle, grouped into visual lines, walked by the review cursor by line, word and character; extent-backed wherever a text interface exists (UI Automation text ranges' bounding rectangles and IAccessible2 character extents, batched through the helper), with rectangle interpolation as the fallback for elements with only a name and a rectangle. OCR is its second text source and the display model its third; the review commands and cursor stay the same, only the source improves underneath. Exit: screen review reads a modern application's screen correctly. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.

## Verification

- Recordings: a PuTTY session with live output, recorded with the helper's drawn text as the world.
- Matrix cells: the matrix has no display model column; the design decides whether the helper's GDI capture joins it.
- Live end-to-end: PuTTY, SecureCRT, Tera Term and mIRC.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.
- A PuTTY session is readable with live output announcement and the screen review commands.

## Progress

Verbatim's own: 0 of 2 done.

Out of scope: 0 rows.
