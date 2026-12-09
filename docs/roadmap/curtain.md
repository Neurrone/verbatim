# Screen curtain and focus highlight

The screen curtain blacks out the screen for privacy while Verbatim keeps working; the focus highlight draws rectangles around the focus, the navigator object and browse mode's caret for sighted helpers and low-vision users. Both sit on one overlay component that also hosts the magnifier. It depends on location reads in the readers and on browse mode for the browse caret's rectangle.

NVDA's behaviour is described in [The vision framework](../nvda/vision.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the screen curtain's record and the overlay's rectangles); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The overlay design. It must decide:
  - the overlay component (DirectComposition) and its window, built to host the magnifier;
  - the highlight draws only from rectangles that answers carry: the focus answer's for the focus node, navigation and node reads' for the node, none from ancestors and bulk reads; it follows nothing and re-reads nothing on a move or scroll, as NVDA registers four events (`nvda/source/visionEnhancementProviders/NVDAHighlighter.py:512`); a caret answer may carry a rectangle where review follows the caret (`nvda/source/api.py:284`);
  - the screen curtain's checks run on a shell thread;
  - DPI between the outpost's rectangles and the overlay, which is not verified;
  - the Magnification API's behaviour on Windows 11 on ARM64 ([architecture](../../books/dev/src/explanation/architecture.md), risk R6), verified when the overlay is built.
- Decided:
  - the focus highlight is a built-in extension, or Core if it cannot be one (Dickson, 2026-12-03);
  - which process draws the overlay is decided when it is implemented (Dickson, 2026-12-03).

## NVDA's items

Every row of the port list in this phase (17 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Screen curtain

- [ ] Command `activatePrivacyAndSecuritySettings`: Shows NVDA's privacy and security settings. NVDA: `nvda/source/globalCommands.py:3533`. Disposition: port to Core; screen curtain and vision. Verbatim: not yet.
- [ ] Command `toggleScreenCurtain`: Toggles the state of the screen curtain, enable to make the screen black or disable to show the contents of the screen. Pressed once, screen curtain is enabled until you restart NVDA. Pressed twice, screen curtain is enabled until you disable it (NVDA: `kb:NVDA+control+escape`). NVDA: `nvda/source/globalCommands.py:4973`. Disposition: port to Core; screen curtain and vision. Verbatim: not yet.
- [ ] Command `reportScreenCurtainState`: Reports the state of the screen curtain. NVDA: `nvda/source/globalCommands.py:5099`. Disposition: port to Core; screen curtain and vision. Verbatim: not yet.
- [ ] Setting `screenCurtain.enabled`, `boolean(default=false)`. NVDA: `nvda/source/config/configSpec.py:566`. Disposition: port to Core; screen curtain setting. Verbatim: not yet.
- [ ] Setting `screenCurtain.warnOnLoad`, `boolean(default=true)`. NVDA: `nvda/source/config/configSpec.py:567`. Disposition: port to Core; screen curtain setting. Verbatim: not yet.
- [ ] Setting `screenCurtain.playToggleSounds`, `boolean(default=true)`. NVDA: `nvda/source/config/configSpec.py:568`. Disposition: port to Core; screen curtain setting. Verbatim: not yet.
- [ ] Settings panel `PrivacyAndSecuritySettingsPanel`, titled "Privacy and Security". NVDA: `nvda/source/gui/settingsDialogs.py:6419`. Disposition: port to Core; settings panel. Verbatim: not yet.
- [ ] Window `WarnOnLoadDialog`. NVDA: `nvda/source/screenCurtain/_screenCurtain.py:59`. Disposition: port to Core; screen curtain. Verbatim: not yet.

### Vision framework and settings

- [ ] Command `activateVisionSettingsDialog`: Shows NVDA's vision settings. NVDA: `nvda/source/globalCommands.py:3542`. Disposition: port to Core; screen curtain and vision. Verbatim: not yet.
- [x] Vision provider `AutoGuiTestProvider`. NVDA: `nvda/source/visionEnhancementProviders/_exampleProvider_autoGui.py:128`. Not applicable: NVDA's example provider for its tests.
- [ ] Setting `vision.__many__.enabled`, `boolean(default=false)`. NVDA: `nvda/source/config/configSpec.py:119`. Disposition: port to Core; vision provider setting. Verbatim: not yet.
- [ ] Setting `debugLog.vision`, `boolean(default=false)`. NVDA: `nvda/source/config/configSpec.py:343`. Disposition: port to Core; logging category. Verbatim: not yet.
- [ ] Settings panel `VisionSettingsPanel`, titled "Vision". NVDA: `nvda/source/gui/settingsDialogs.py:5909`. Disposition: port to Core; settings panel. Verbatim: not yet.
- [ ] Settings panel `VisionProviderSubPanel_Settings`. NVDA: `nvda/source/gui/settingsDialogs.py:6041`. Disposition: port to Core; settings panel. Verbatim: not yet.
- [ ] Settings panel `VisionProviderSubPanel_Wrapper`. NVDA: `nvda/source/gui/settingsDialogs.py:6071`. Disposition: port to Core; settings panel. Verbatim: not yet.

### Focus highlight

- [ ] Vision provider `NVDAHighlighter`. NVDA: `nvda/source/visionEnhancementProviders/NVDAHighlighter.py:478`. Disposition: built-in extension, or Core if it cannot be one (Dickson, 2026-12-03); focus highlight. Verbatim: not yet.
- [ ] Settings panel `NVDAHighlighterGuiPanel`. NVDA: `nvda/source/visionEnhancementProviders/NVDAHighlighter.py:344`. Disposition: port to Core; settings panel. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] The curtain is a full-screen magnifier transform with black output, applied through the Magnification API and removed on exit and on failure. NVDA: `nvda/source/screenCurtain/_screenCurtain.py:151`. Disposition: port to Core. Verbatim: not yet.
- [ ] The highlight window: a transparent, click-through topmost window drawing a style per context (focus, navigator, browse caret), refreshed on a timer. NVDA: `nvda/source/visionEnhancementProviders/NVDAHighlighter.py:77`, `nvda/source/visionEnhancementProviders/NVDAHighlighter.py:46`. Disposition: built-in extension or Core, as Dickson rules. Verbatim: not yet.

## Verbatim's own work

- [ ] The screen curtain built for a user who cannot see it ([security model](../design/security-model.md), L8), tested across a display change, unlocking and a restart.
- [ ] Menu item locations in 32-bit applications converted from the 96-DPI space the OLEACC menu proxy reports when the client's bitness differs, used by the highlight and the mouse.

## Verification

- Recordings: the highlight's rectangles per step (focus, navigator, browse caret) are recorded as the overlay's output and compared with NVDA's, as speech is.
- The curtain: a live scenario turns it on, checks by screen capture that the screen is black, and turns it off; its sounds and speech are recorded.
- Live end-to-end: Notepad and the settings dialog with the highlight on.
- Matrix cells: bounding rectangle reads by UI Automation (plain and remote), MSAA and IAccessible2, including the menu proxy's 96-DPI case.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.

## Progress

Parity: 0 of 18 NVDA items in scope done, with 1 more ruled not applicable.

Verbatim's own: 0 of 2 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
