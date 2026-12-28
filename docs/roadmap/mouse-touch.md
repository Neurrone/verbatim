# Mouse and touch

Mouse tracking and clicks, and touch interaction.

Rules: NVDA's behaviour in [mouse and touch](../nvda/mouse-and-touch.md).

Designs: point-to-node and point-to-text as batch steps, where mouse moves are taken in, and NVDA's text-unit speech under the pointer.

Waiting for Dickson: where mouse input is taken in.

## The work

### Mouse

- [ ] **`leftMouseClick`**: Clicks the left mouse button once at the current mouse position. `nvda/source/globalCommands.py:333`. Local layouts generated.
- [ ] **`rightMouseClick`**: Clicks the right mouse button once at the current mouse position. `nvda/source/globalCommands.py:345`. Local layouts generated.
- [ ] **`toggleLeftMouseButton`**: Locks or unlocks the left mouse button. `nvda/source/globalCommands.py:357`. Local layouts generated.
- [ ] **`toggleRightMouseButton`**: Locks or unlocks the right mouse button. `nvda/source/globalCommands.py:369`. Local layouts generated.
- [ ] **`mouseScrollUp`**: Scroll up at the mouse position. `nvda/source/globalCommands.py:382`.
- [ ] **`mouseScrollDown`**: Scroll down at the mouse position. `nvda/source/globalCommands.py:392`.
- [ ] **`mouseScrollLeft`**: Scroll left at the mouse position. `nvda/source/globalCommands.py:402`.
- [ ] **`mouseScrollRight`**: Scroll right at the mouse position. `nvda/source/globalCommands.py:412`.
- [ ] **`moveMouseToNavigatorObject`**: Moves the mouse pointer to the current navigator object. `nvda/source/globalCommands.py:1385`.
- [ ] **`moveNavigatorObjectToMouse`**: Sets the navigator object to the current object under the mouse pointer and speaks it. `nvda/source/globalCommands.py:1432`. The object under the mouse or a finger is taken from UI Automation only where its window is one that is read so, and otherwise from MSAA; without this, a control can be named by the poorer interface (`nvda/source/NVDAObjects/UIA/__init__.py:1522`).
- [ ] **`toggleMouseTracking`**: Toggles the reporting of information as the mouse moves. `nvda/source/globalCommands.py:3150`.
- [ ] **`toggleMouseTextResolution`**: Toggles how much text will be spoken when the mouse moves. `nvda/source/globalCommands.py:3183`.
- [ ] **`activateMouseSettingsDialog`**: Shows NVDA's mouse settings. `nvda/source/globalCommands.py:3562`.
- [ ] **`event_mouseMove` on `NVDAObject`**: the mouse moved over it. `nvda/source/NVDAObjects/__init__.py:1269`. Traversal: typed-protocol site 8. In every page, the mouse over a piece of text, or over a piece of an editor, counts as over its parent; without this, only the piece is said (`nvda/source/NVDAObjects/IAccessible/mozilla.py:238`, `nvda/source/NVDAObjects/IAccessible/ia2Web.py:333`). A plain edit control tells the character at a point in 16 bits, so in a text of more than 65,535 characters it is worked out from the start of its line; without this, the mouse reads another part of the text (`nvda/source/NVDAObjects/window/edit.py:217` to 270).
- [ ] **Setting `mouse.enableMouseTracking`**: default boolean(default=True) #must be true for any of the other settings to work. `nvda/source/config/configSpec.py:154`. Generated.
- [ ] **Setting `mouse.mouseTextUnit`**: default string(default="paragraph"). `nvda/source/config/configSpec.py:155`. Generated.
- [ ] **Setting `mouse.reportObjectRoleOnMouseEnter`**: default boolean(default=False). `nvda/source/config/configSpec.py:156`. Generated.
- [ ] **Setting `mouse.reportMouseShapeChanges`**: default boolean(default=false). `nvda/source/config/configSpec.py:164`. Generated.
- [ ] **Setting `mouse.ignoreInjectedMouseInput`**: default boolean(default=false). `nvda/source/config/configSpec.py:165`. Generated.
- [ ] **Setting `reviewCursor.followMouse`**: default boolean(default=False). `nvda/source/config/configSpec.py:298`. Generated.
- [ ] **Settings panel `MouseSettingsPanel`**: the "Mouse" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:2216`.
- [ ] The end-to-end agent moves and clicks the mouse.

### Touch

- [ ] **`toggleTouchSupport`**: Toggles the support of touch interaction. `nvda/source/globalCommands.py:4683`.
- [ ] **`touch_changeMode`**: Cycles between available touch modes. `nvda/source/globalCommands.py:4706`.
- [ ] **`touch_newExplore`**: Reports the object and content directly under your finger. `nvda/source/globalCommands.py:4721`. Traversal: typed-protocol site 8.
- [ ] **`touch_explore`**: Reports the new object or content under your finger if different to where your finger was last. `nvda/source/globalCommands.py:4732`.
- [ ] **`touch_hoverUp`** `nvda/source/globalCommands.py:4739`.
- [ ] **`touch_rightClick`**: Clicks the right mouse button at the current touch position. `nvda/source/globalCommands.py:4759`.
- [ ] **Setting `touch.enabled`**: default boolean(default=true). `nvda/source/config/configSpec.py:233`. Generated.
- [ ] **Setting `touch.touchTyping`**: default boolean(default=False). `nvda/source/config/configSpec.py:234`. Generated.
- [ ] **Setting `touch.edgeGestures`**: default boolean(default=False). `nvda/source/config/configSpec.py:235`. Generated.
- [ ] **Settings panel `TouchInteractionPanel`**: the "Touch Interaction" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:4236`.

## Verification

- Scenarios: mouse tracking over a list and text; Settings by touch where a touch screen or touch injection is on the runner.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
