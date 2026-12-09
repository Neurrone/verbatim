# Magnifier

NVDA's magnifier, in scope (Dickson, 2026-12-03): full-screen, docked, lens and fixed views, zoom, panning, colour filters, and tracking of the focus, the mouse, the review cursor and the navigator object. It runs on the overlay component the curtain phase builds, and depends on location reads for tracking.

NVDA's behaviour is in its source, `nvda/source/_magnifier/`; no description of it exists in `docs/nvda/` yet.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the overlay's rectangles); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The magnifier design. It must decide:
  - drawing: the Magnification API or the overlay component, and the API's behaviour on Windows 11 on ARM64 ([architecture](../../books/dev/src/explanation/architecture.md), risk R6);
  - tracking from rectangles that answers carry, as the highlight does, with no re-reads on a move;
  - how Windows Graphics Capture keeps OCR working while magnified.
- Decided:
  - which process renders the magnified view is decided when it is implemented (Dickson, 2026-12-03).

## NVDA's items

Every row of the port list in this phase (51 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Views

- [ ] Event `gainFocus` handled by `FullScreenMagnifier` in `_magnifier`. NVDA: `nvda/source/_magnifier/fullscreenMagnifier.py:63`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.

### Commands

- [ ] Command `activateMagnifierSettingsDialog`: Shows NVDA's magnifier settings (NVDA: `kb:NVDA+control+w`). NVDA: `nvda/source/globalCommands.py:3701`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `toggleMagnifier`: Toggle the magnifier on and off (NVDA: `kb:NVDA+shift+w`). NVDA: `nvda/source/globalCommands.py:5130`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `zoomIn`: Increase the magnification level (NVDA: `kb:NVDA+shift+=`); keyboard layout overrides: bs `kb:nvda+shift+plus`, ca `kb:NVDA+-`, da `kb:NVDA+shift+plus`, de `kb:nvda+shift+plus`, es `kb:NVDA+-`, fi `kb:NVDA+shift+plus`, gl `kb:NVDA+-`, hr `kb:nvda+shift+plus`, it `kb:nvda+shift+plus`, ja `kb:NVDA+shift+;`, sr `kb:nvda+shift+plus`, sv `kb:NVDA+shift+plus`, tr `kb:nvda+shift+*`. NVDA: `nvda/source/globalCommands.py:5144`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `zoomOut`: Decrease the magnification level (NVDA: `kb:NVDA+shift+-`); keyboard layout overrides: bs `kb:nvda+shift+'`, fr `kb:nvda+shift+)`, hr `kb:nvda+shift+'`, sr `kb:nvda+shift+'`. NVDA: `nvda/source/globalCommands.py:5158`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `cycleFilters`: Cycle through the color filters (NVDA: `kb:NVDA+shift+i`). NVDA: `nvda/source/globalCommands.py:5297`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `showEntireScreenOverview`: Temporarily show an overview of the entire screen (NVDA: `kb:NVDA+shift+l`). NVDA: `nvda/source/globalCommands.py:5389`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.

### Panning

- [ ] Command `panLeft`: Pan the magnified view left (NVDA: `kb:nvda+alt+leftArrow`). NVDA: `nvda/source/globalCommands.py:5172`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panRight`: Pan the magnified view right (NVDA: `kb:nvda+alt+rightArrow`). NVDA: `nvda/source/globalCommands.py:5186`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panUp`: Pan the magnified view up (NVDA: `kb:nvda+alt+upArrow`). NVDA: `nvda/source/globalCommands.py:5200`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panDown`: Pan the magnified view down (NVDA: `kb:nvda+alt+downArrow`). NVDA: `nvda/source/globalCommands.py:5214`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panToLeftEdge`: Pan the magnified view to left edge (NVDA: `kb:nvda+shift+alt+leftArrow`). NVDA: `nvda/source/globalCommands.py:5228`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panToRightEdge`: Pan the magnified view to right edge (NVDA: `kb:nvda+shift+alt+rightArrow`). NVDA: `nvda/source/globalCommands.py:5242`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panToTopEdge`: Pan the magnified view to top edge (NVDA: `kb:nvda+shift+alt+upArrow`). NVDA: `nvda/source/globalCommands.py:5256`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `panToBottomEdge`: Pan the magnified view to bottom edge (NVDA: `kb:nvda+shift+alt+downArrow`). NVDA: `nvda/source/globalCommands.py:5270`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `moveMouseToView`: Moves the mouse cursor to the center of the magnified view. NVDA: `nvda/source/globalCommands.py:5283`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.

### Tracking

- [ ] Command `toggleFollowMouse`: Toggle magnifier mouse tracking. NVDA: `nvda/source/globalCommands.py:5310`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `toggleFollowSystemFocus`: Toggle magnifier system focus tracking. NVDA: `nvda/source/globalCommands.py:5323`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `toggleFollowReview`: Toggle magnifier review cursor tracking. NVDA: `nvda/source/globalCommands.py:5336`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `toggleFollowNavigatorObject`: Toggle magnifier navigator object tracking. NVDA: `nvda/source/globalCommands.py:5349`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `toggleAllFollow`: Toggle all magnifier tracking settings. NVDA: `nvda/source/globalCommands.py:5362`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Command `cycleTrackingModes`: Cycle through tracking modes. NVDA: `nvda/source/globalCommands.py:5375`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.

### Settings

- [ ] Setting `magnifier.enabled`, `boolean(default=false)`. NVDA: `nvda/source/config/configSpec.py:123`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.magnifiedView`, `string(default="fullscreen")`. NVDA: `nvda/source/config/configSpec.py:124`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.zoom`, `integer(min=100, max=5000, default=200)`. NVDA: `nvda/source/config/configSpec.py:125`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.filter`, `string(default="normal")`. NVDA: `nvda/source/config/configSpec.py:126`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.followMouse`, `boolean(default=True)`. NVDA: `nvda/source/config/configSpec.py:127`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.followSystemFocus`, `boolean(default=True)`. NVDA: `nvda/source/config/configSpec.py:128`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.followReviewCursor`, `boolean(default=True)`. NVDA: `nvda/source/config/configSpec.py:129`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.followNavigatorObject`, `boolean(default=True)`. NVDA: `nvda/source/config/configSpec.py:130`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.panStep`, `integer(min=1, max=100, default=10)`. NVDA: `nvda/source/config/configSpec.py:131`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `magnifier.fullscreenMode`, `string(default="center")`. NVDA: `nvda/source/config/configSpec.py:132`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.
- [ ] Setting `debugLog.magnifier`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:354`. Disposition: port; placement decided by the magnifier design; logging category. Verbatim: not yet.
- [ ] Settings panel `MagnifierPanel`, titled "Magnifier". NVDA: `nvda/source/gui/settingsDialogs.py:6178`. Disposition: port; placement decided by the magnifier design; NVDA's magnifier. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] The magnifier's lifecycle: created for the configured view, started, stopped and its view changed. NVDA: `nvda/source/_magnifier/__init__.py:25`, `nvda/source/_magnifier/__init__.py:104`, `nvda/source/_magnifier/__init__.py:145`. Disposition: port. Verbatim: not yet.
- [ ] The full-screen view, centred, edge or relative to the tracked point. NVDA: `nvda/source/_magnifier/fullscreenMagnifier.py:35`. Disposition: port. Verbatim: not yet.
- [ ] The docked view. NVDA: `nvda/source/_magnifier/dockedMagnifier.py:14`. Disposition: port. Verbatim: not yet.
- [ ] The lens view. NVDA: `nvda/source/_magnifier/lensMagnifier.py:14`. Disposition: port. Verbatim: not yet.
- [ ] The fixed view. NVDA: `nvda/source/_magnifier/fixedMagnifier.py:14`. Disposition: port. Verbatim: not yet.
- [ ] Zoom, pan and filter state shared by every view. NVDA: `nvda/source/_magnifier/magnifier.py:47`. Disposition: port. Verbatim: not yet.

## Verbatim's own work

None beyond NVDA's items.

## Verification

- Unit tests of the tracking and panning arithmetic.
- A live scenario turns the magnifier on, follows the focus through a dialog and checks the magnified region by screen capture.
- Matrix cells: bounding rectangle and caret rectangle reads by UI Automation (plain and remote), MSAA and IAccessible2.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.

## Progress

Parity: 0 of 40 NVDA items in scope done.

Verbatim's own: 0 of 0 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
