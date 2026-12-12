# Magnifier

NVDA's magnifier, in scope: full-screen, docked, lens and fixed views, zoom, panning, colour filters, and tracking of the focus, the mouse, the review cursor and the navigator object. It runs on the overlay component the screen curtain piece builds, and depends on location reads for tracking.

NVDA's behaviour is in its source, `nvda/source/_magnifier/`; no description of it exists in `docs/nvda/` yet.

## Rules that apply

- [The state plan](../porting/state.md): the planned records this phase builds (the overlay's rectangles); a record the plan lacks is shaped there first.

## Designs needed before building

- The magnifier design. It must decide:
  - drawing: the Magnification API or the overlay component, and the API's behaviour on Windows 11 on ARM64 ([architecture](../../books/dev/src/explanation/architecture.md), risk R6);
  - tracking from rectangles that answers carry, as the highlight does, with no re-reads on a move;
  - how Windows Graphics Capture keeps OCR working while magnified.
- Decided:
  - which process renders the magnified view is decided when it is implemented.

## NVDA's items

Every row of the port list in this phase (51 rows), one item per behaviour, with key bindings grouped onto their command. Each item's placement, Core or a built-in extension, is in the port list's rulings.

### Views

- [ ] Event `gainFocus` handled by `FullScreenMagnifier` in `_magnifier`. `nvda/source/_magnifier/fullscreenMagnifier.py:63`.

### Commands

- [ ] Command `activateMagnifierSettingsDialog`: Shows NVDA's magnifier settings. `nvda/source/globalCommands.py:3701`.
- [ ] Command `toggleMagnifier`: Toggle the magnifier on and off. `nvda/source/globalCommands.py:5130`.
- [ ] Command `zoomIn`: Increase the magnification level; keyboard layout overrides: bs `kb:nvda+shift+plus`, ca `kb:NVDA+-`, da `kb:NVDA+shift+plus`, de `kb:nvda+shift+plus`, es `kb:NVDA+-`, fi `kb:NVDA+shift+plus`, gl `kb:NVDA+-`, hr `kb:nvda+shift+plus`, it `kb:nvda+shift+plus`, ja `kb:NVDA+shift+;`, sr `kb:nvda+shift+plus`, sv `kb:NVDA+shift+plus`, tr `kb:nvda+shift+*`. `nvda/source/globalCommands.py:5144`.
- [ ] Command `zoomOut`: Decrease the magnification level; keyboard layout overrides: bs `kb:nvda+shift+'`, fr `kb:nvda+shift+)`, hr `kb:nvda+shift+'`, sr `kb:nvda+shift+'`. `nvda/source/globalCommands.py:5158`.
- [ ] Command `cycleFilters`: Cycle through the color filters. `nvda/source/globalCommands.py:5297`.
- [ ] Command `showEntireScreenOverview`: Temporarily show an overview of the entire screen. `nvda/source/globalCommands.py:5389`.

### Panning

- [ ] Command `panLeft`: Pan the magnified view left. `nvda/source/globalCommands.py:5172`.
- [ ] Command `panRight`: Pan the magnified view right. `nvda/source/globalCommands.py:5186`.
- [ ] Command `panUp`: Pan the magnified view up. `nvda/source/globalCommands.py:5200`.
- [ ] Command `panDown`: Pan the magnified view down. `nvda/source/globalCommands.py:5214`.
- [ ] Command `panToLeftEdge`: Pan the magnified view to left edge. `nvda/source/globalCommands.py:5228`.
- [ ] Command `panToRightEdge`: Pan the magnified view to right edge. `nvda/source/globalCommands.py:5242`.
- [ ] Command `panToTopEdge`: Pan the magnified view to top edge. `nvda/source/globalCommands.py:5256`.
- [ ] Command `panToBottomEdge`: Pan the magnified view to bottom edge. `nvda/source/globalCommands.py:5270`.
- [ ] Command `moveMouseToView`: Moves the mouse cursor to the center of the magnified view. `nvda/source/globalCommands.py:5283`.

### Tracking

- [ ] Command `toggleFollowMouse`: Toggle magnifier mouse tracking. `nvda/source/globalCommands.py:5310`.
- [ ] Command `toggleFollowSystemFocus`: Toggle magnifier system focus tracking. `nvda/source/globalCommands.py:5323`.
- [ ] Command `toggleFollowReview`: Toggle magnifier review cursor tracking. `nvda/source/globalCommands.py:5336`.
- [ ] Command `toggleFollowNavigatorObject`: Toggle magnifier navigator object tracking. `nvda/source/globalCommands.py:5349`.
- [ ] Command `toggleAllFollow`: Toggle all magnifier tracking settings. `nvda/source/globalCommands.py:5362`.
- [ ] Command `cycleTrackingModes`: Cycle through tracking modes. `nvda/source/globalCommands.py:5375`.

### Settings

- [ ] Setting `magnifier.enabled`, `boolean(default=false)`. `nvda/source/config/configSpec.py:123`. Generated.
- [ ] Setting `magnifier.magnifiedView`, `string(default="fullscreen")`. `nvda/source/config/configSpec.py:124`. Generated.
- [ ] Setting `magnifier.zoom`, `integer(min=100, max=5000, default=200)`. `nvda/source/config/configSpec.py:125`. Generated.
- [ ] Setting `magnifier.filter`, `string(default="normal")`. `nvda/source/config/configSpec.py:126`. Generated.
- [ ] Setting `magnifier.followMouse`, `boolean(default=True)`. `nvda/source/config/configSpec.py:127`. Generated.
- [ ] Setting `magnifier.followSystemFocus`, `boolean(default=True)`. `nvda/source/config/configSpec.py:128`. Generated.
- [ ] Setting `magnifier.followReviewCursor`, `boolean(default=True)`. `nvda/source/config/configSpec.py:129`. Generated.
- [ ] Setting `magnifier.followNavigatorObject`, `boolean(default=True)`. `nvda/source/config/configSpec.py:130`. Generated.
- [ ] Setting `magnifier.panStep`, `integer(min=1, max=100, default=10)`. `nvda/source/config/configSpec.py:131`. Generated.
- [ ] Setting `magnifier.fullscreenMode`, `string(default="center")`. `nvda/source/config/configSpec.py:132`. Generated.
- [ ] Setting `debugLog.magnifier`, `boolean(default=False)`. `nvda/source/config/configSpec.py:354`. Generated.
- [ ] Settings panel `MagnifierPanel`, titled "Magnifier". `nvda/source/gui/settingsDialogs.py:6178`.

### NVDA mechanisms behind the items

- [ ] The magnifier's lifecycle: created for the configured view, started, stopped and its view changed. `nvda/source/_magnifier/__init__.py:25`, `nvda/source/_magnifier/__init__.py:104`, `nvda/source/_magnifier/__init__.py:145`.
- [ ] The full-screen view, centred, edge or relative to the tracked point. `nvda/source/_magnifier/fullscreenMagnifier.py:35`.
- [ ] The docked view. `nvda/source/_magnifier/dockedMagnifier.py:14`.
- [ ] The lens view. `nvda/source/_magnifier/lensMagnifier.py:14`.
- [ ] The fixed view. `nvda/source/_magnifier/fixedMagnifier.py:14`.
- [ ] Zoom, pan and filter state shared by every view. `nvda/source/_magnifier/magnifier.py:47`.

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

Out of scope: 0 rows.
