# Display model

A GDI display model reads the text applications draw, for programs with no text API: PuTTY, SecureCRT, Tera Term and mIRC, and the window classes in Excel, Visual Studio and other applications that NVDA reads through it. It is delivered by the in-process helper that the browse phase builds, as the helper's second in-process client; its output is synthetic nodes, and live output goes through the terminal's announcement and flood rules. It gives screen review a third, pixel-faithful text source and text under the mouse in applications with no text API.

NVDA's behaviour is described in [The display model](../nvda/display-model.md); the parity entry is in [the parity ledger](../parity/readme.md), "Display model".

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the injection helper's reducer, not yet shaped); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The display model is built, tentatively, with no re-triage gate (Dickson, 2026-12-03).
- The display model design. It must decide:
  - the GDI text-output hooks (`ExtTextOutW` and family) in the helper, and a per-window text model of chunk rectangles, baseline ordering and invalidation on redraw;
  - a live-text diff over that model, feeding the terminal's announcements;
  - screen review's third source and text under the mouse.

## NVDA's items

Every row of the port list in this phase (27 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Applications read through the display model

- [ ] Event `gainFocus` handled by `Input` in `appModules`. NVDA: `nvda/source/appModules/mirc.py:16`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] Event `loseFocus` handled by `Input` in `appModules`. NVDA: `nvda/source/appModules/mirc.py:28`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] Event `nameChange` handled by `AppModule` in `appModules`. NVDA: `nvda/source/appModules/ttermpro.py:24`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] `mirc` chooses `StaticText` (selected when: (obj.windowClassName == 'Static' and obj.windowControlID == 32918)). NVDA: `nvda/source/appModules/mirc.py:34`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] `mirc` chooses `DisplayModelLiveText` (selected when: (obj.windowClassName == 'Static' and obj.windowControlID == 32918)). NVDA: `nvda/source/appModules/mirc.py:34`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] `mirc` chooses `Input` (selected when: (obj.windowClassName == 'RichEdit20W' and obj.windowControlID == 32921)). NVDA: `nvda/source/appModules/mirc.py:34`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] `putty` chooses `DisplayModelEditableText` (selected when: (obj.windowClassName == self.TERMINAL_WINDOW_CLASS and isinstance(obj, IAccessible) and (obj.IAccessibleRole == oleacc.ROLE_S). NVDA: `nvda/source/appModules/putty.py:21`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] `securecrt` chooses `DisplayModelEditableText` (selected when: (RE_TERMINAL_WINCLASS.match(obj.windowClassName) and obj.IAccessibleRole == oleacc.ROLE_SYSTEM_CLIENT)). NVDA: `nvda/source/appModules/securecrt.py:22`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] `ttermpro` chooses `DisplayModelEditableText` (selected when: (obj.windowClassName == 'VTWin32' and obj.IAccessibleRole == oleacc.ROLE_SYSTEM_CLIENT)). NVDA: `nvda/source/appModules/ttermpro.py:16`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] Class `mintty.AppModule` (bases: putty.AppModule). NVDA: `nvda/source/appModules/mintty.py:6`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] Class `mirc.Input` (bases: Window; selected by: (obj.windowClassName == 'RichEdit20W' and obj.windowControlID == 32921) [appModules/mirc.py:34 chooseNVDAObjectO). NVDA: `nvda/source/appModules/mirc.py:15`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] Class `mirc.AppModule` (bases: appModuleHandler.AppModule). NVDA: `nvda/source/appModules/mirc.py:33`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] Class `putty.AppModule` (bases: appModuleHandler.AppModule). NVDA: `nvda/source/appModules/putty.py:17`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] Class `securecrt.AppModule` (bases: appModuleHandler.AppModule). NVDA: `nvda/source/appModules/securecrt.py:21`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] Class `ttermpro.AppModule` (bases: appModuleHandler.AppModule). NVDA: `nvda/source/appModules/ttermpro.py:15`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] App module `mintty` (executables: mintty). NVDA: `nvda/source/appModules/mintty.py:1`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] App module `mirc` (executables: mirc). NVDA: `nvda/source/appModules/mirc.py:1`. Disposition: built-in extension; chat output read through the display model. Verbatim: not yet.
- [ ] App module `putty` (executables: putty). NVDA: `nvda/source/appModules/putty.py:1`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] App module `securecrt` (executables: securecrt). NVDA: `nvda/source/appModules/securecrt.py:1`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] App module `ttermpro` (executables: ttermpro). NVDA: `nvda/source/appModules/ttermpro.py:1`. Disposition: built-in extension; terminal read through the display model. Verbatim: not yet.
- [ ] Microsoft Management Console's unnamed tool tips (`toolTipWithEmptyName`, chosen for a `tooltips_class32` window with no name): named from their drawn text, and the same tool tip not repeated. NVDA: `nvda/source/appModules/mmc.py:42`, `nvda/source/appModules/mmc.py:45`, `nvda/source/appModules/mmc.py:50`, `nvda/source/appModules/mmc.py:68`. Disposition: built-in extension, in the `mmc` module of the extensions phase. Verbatim: not yet.
- [ ] uTorrent's Add Torrent dialog (`TorrentContentsListItem`): the file name column, which no API exposes, read from the drawn text in the column's rectangle. NVDA: `nvda/source/appModules/utorrent.py:38`, `nvda/source/appModules/utorrent.py:43`, `nvda/source/appModules/utorrent.py:72`. Disposition: built-in extension, in the `utorrent` module of the extensions phase. Verbatim: not yet.
- [ ] Fast Log Entry's edit fields (`TSynMemo`), read through the display model with no name, since their window text is garbage. NVDA: `nvda/source/appModules/fastlogentry.py:1`, `nvda/source/appModules/fastlogentry.py:11`, `nvda/source/appModules/fastlogentry.py:15`, `nvda/source/appModules/fastlogentry.py:18`. Disposition: built-in extension. Verbatim: not yet.

### The display model

- [x] Command `test_navigatorDisplayModelText`: the `test_navigatorDisplayModelText` command, which NVDA leaves undescribed (NVDA: `kb(desktop):NVDA+control+f2`). NVDA: `nvda/source/globalCommands.py:3247`. Not applicable: NVDA's unbound developer test command.
- [ ] Event `valueChange` handled by `DisplayModelEditableText` in `NVDAObjects`. NVDA: `nvda/source/NVDAObjects/window/__init__.py:420`. Disposition: Core; display model. Verbatim: not yet.
- [ ] Class `__init__.DisplayModelEditableText` (bases: EditableTextWithoutAutoSelectDetection, Window; selected by: (obj.windowClassName == 'VsTextEditPane' and self.DTE) [appModules/deven). NVDA: `nvda/source/NVDAObjects/window/__init__.py:416`. Disposition: Core; display model. Verbatim: not yet.
- [ ] Class `__init__.DisplayModelLiveText` (bases: LiveText, Window; selected by: (obj.windowClassName == 'Static' and obj.windowControlID == 32918) [appModules/mirc.py:34 chooseNVDAOb). NVDA: `nvda/source/NVDAObjects/window/__init__.py:425`. Disposition: Core; display model. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] Text in a rectangle read from the model, with right-to-left runs normalized and chunks ordered into lines. NVDA: `nvda/source/displayModel.py:233`, `nvda/source/displayModel.py:46`, `nvda/source/displayModel.py:89`. Disposition: port. Verbatim: not yet.
- [ ] Caret and focus rectangles found from the drawn caret and highlight. NVDA: `nvda/source/displayModel.py:209`, `nvda/source/displayModel.py:276`. Disposition: port. Verbatim: not yet.
- [ ] Text change notifications requested per window and delivered on redraw. NVDA: `nvda/source/displayModel.py:296`, `nvda/source/displayModel.py:319`. Disposition: port. Verbatim: not yet.
- [ ] The display model's text range, editable form included, for review and the caret. NVDA: `nvda/source/displayModel.py:327`, `nvda/source/displayModel.py:699`. Disposition: port. Verbatim: not yet.

## Verbatim's own work

- [ ] A PuTTY session readable with live output announcement and the screen review commands, with no fidelity regression elsewhere.
- [ ] Screen review as a spatial projection of the tree (architecture decision D11): visible nodes ordered by bounding rectangle, grouped into visual lines, walked by the review cursor by line, word and character; extent-backed wherever a text interface exists (UI Automation text ranges' bounding rectangles and IAccessible2 character extents, batched through the helper), with rectangle interpolation as the fallback for elements with only a name and a rectangle. OCR is its second text source and the display model its third; the review commands and cursor stay the same, only the source improves underneath. Exit: screen review reads a modern application's screen correctly.

## Verification

- Recordings: a PuTTY session with live output, recorded with the helper's drawn text as the world.
- Matrix cells: the matrix has no display model column; the design decides whether the helper's GDI capture joins it.
- Live end-to-end: PuTTY, SecureCRT, Tera Term and mIRC.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA recordings are retired.
- A PuTTY session is readable with live output announcement and the screen review commands.

## Progress

Parity: 0 of 30 NVDA items in scope done, with 1 more ruled not applicable. Verbatim's own: 0 of 2 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
