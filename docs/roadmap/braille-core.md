# Braille: core, HID braille and BRLTTY

Braille output and input: liblouis translation, the braille viewer so tests need no hardware, routing keys, tethering, speech and braille in step through index marks, Remote's braille forwarding, and the HID braille standard and BRLTTY drivers.

Rules: NVDA's behaviour in [braille](../nvda/braille.md).

Designs: braille output as a Core effect, `Show(region)`, to the driver's host; the display's state as a Core record; display gestures as items of a standing request on the driver's host; the driver's channel as the extension API's contract; drivers in their own hosts with Core opening their devices; reads carrying braille's unit; what the display shows during a terminal flood; braille at a desktop switch; how a braille gesture is numbered against the keyboard's keys. Decided: liblouis is adopted. The design says what add-ons get of NVDA's extension points for braille (`nvda/source/braille/extensions.py`) and of the one for its viewer (`nvda/source/brailleViewer/__init__.py:62`).

Waiting for Dickson: the driver channel in the extension API; which process opens devices for the drivers.

## The work

### Commands

- [ ] Command `toggleReportSpellingErrorsInBraille`: Toggles reporting spelling or grammar errors in braille. `nvda/source/globalCommands.py:879`.
- [ ] Command `toggleBrailleAutoScroll`: Toggles braille automatic scroll. `nvda/source/globalCommands.py:897`.
- [ ] Command `increaseBrailleAutoScrollRate`: Increases the rate for braille automatic scroll. `nvda/source/globalCommands.py:926`.
- [ ] Command `decreaseBrailleAutoScrollRate`: Decreases the rate for braille automatic scroll. `nvda/source/globalCommands.py:939`.
- [ ] Command `activateBrailleDisplayDialog`: Shows the NVDA braille display selection dialog. `nvda/source/globalCommands.py:3505`.
- [ ] Command `activateBrailleSettingsDialog`: Shows NVDA's braille settings; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:3514`.
- [ ] Command `braille_toggleTether`: Toggle tethering of braille between the focus and the review position; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:3831`.
- [ ] Command `toggleBrailleMode`: Toggles braille mode. `nvda/source/globalCommands.py:3854`.
- [ ] Command `braille_cycleReviewRoutingMovesSystemCaret`: Cycle through the braille move system caret when routing review cursor states; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:3880`.
- [ ] Command `braille_toggleFocusContextPresentation`: Toggle the way context information is presented in braille; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:3922`.
- [ ] Command `braille_toggleShowCursor`: Toggle the braille cursor on and off; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:3944`.
- [ ] Command `braille_toggleSpeakOnRouting`: Toggles speaking the character under the cursor when routing cursor in text. `nvda/source/globalCommands.py:3963`.
- [ ] Command `toggleSpeakingOnNavigatingByUnit`: Toggles on and off speaking when navigating by lines or paragraph with braille. `nvda/source/globalCommands.py:3979`.
- [ ] Command `braille_cycleCursorShape`: Cycle through the braille cursor shapes; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:3995`.
- [ ] Command `braille_cycleShowMessages`: Cycle through the braille show messages modes; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4022`.
- [ ] Command `braille_cycleShowSelection`: Cycle through the braille show selection states; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4040`.
- [ ] Command `braille_cycleUnicodeNormalization`: Cycle through the braille Unicode normalization states. `nvda/source/globalCommands.py:4067`.
- [ ] Command `braille_scrollBack`: Scrolls the braille display back; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4262`.
- [ ] Command `braille_scrollForward`: Scrolls the braille display forward; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4271`.
- [ ] Command `braille_routeTo`: Routes the cursor to or activates the object under this braille cell; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4279`.
- [ ] Command `braille_reportFormatting`: Reports formatting info for the text under this braille cell; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4289`.
- [ ] Command `braille_selectRange`: Selects the text from the first up to the last braille cell; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4304`.
- [ ] Command `braille_previousLine`: Moves the braille display to the previous line; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4327`.
- [ ] Command `braille_nextLine`: Moves the braille display to the next line; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4336`.
- [ ] Command `braille_toFocus`: Moves the braille display to the current focus; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4354`.

### Braille viewer

- [ ] Command `toggleBrailleViewer`: Toggles the NVDA Braille viewer, a floating window that allows you to view braille output, and the text equivalent for each braille character. `nvda/source/globalCommands.py:3808`.
- [ ] Setting `brailleViewer.showBrailleViewerAtStartup`, `boolean(default=false)`. `nvda/source/config/configSpec.py:180`. Generated.
- [ ] Setting `brailleViewer.shouldHoverRouteToCell`, `boolean(default=false)`. `nvda/source/config/configSpec.py:181`. Generated.
- [ ] Setting `brailleViewer.secondsOfHoverToActivate`, `float(min=0.0, default=1.0)`. `nvda/source/config/configSpec.py:182`. Generated.
- [ ] Setting `brailleViewer.defaultCellCount`, `integer(min=20, max=160, default=40)`. `nvda/source/config/configSpec.py:184`. Generated.
- [ ] Setting `brailleViewer.autoPositionWindow`, `boolean(default=True)`. `nvda/source/config/configSpec.py:185`. Generated.
- [ ] Setting `brailleViewer.x`, `integer()`. `nvda/source/config/configSpec.py:189`. Generated.
- [ ] Setting `brailleViewer.y`, `integer()`. `nvda/source/config/configSpec.py:190`. Generated.
- [ ] Setting `brailleViewer.displays`, `string_list()`. `nvda/source/config/configSpec.py:191`. Generated.
- [ ] Window `BrailleViewerFrame`. `nvda/source/brailleViewer/brailleViewerGui.py:246`.
- [ ] Menu item "Braille viewer". `nvda/source/gui/__init__.py:690`.

### Braille input

- [ ] Command `braille_dots`: Inputs braille dots via the braille keyboard (NVDA: `bk:dots`). `nvda/source/globalCommands.py:4346`.
- [ ] Command `braille_eraseLastCell`: Erases the last entered braille cell or character (NVDA: `bk:dot7`); its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4377`.
- [ ] Command `braille_enter`: Translates any braille input and presses the enter key (NVDA: `bk:dot8`); its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4386`.
- [ ] Command `braille_translate`: Translates any braille input (NVDA: `bk:dot7+dot8`). `nvda/source/globalCommands.py:4395`.

### Emulated system keys

- [ ] Command `braille_toggleShift`: Virtually toggles the shift key to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4404`.
- [ ] Command `braille_toggleControl`: Virtually toggles the control key to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4413`.
- [ ] Command `braille_toggleAlt`: Virtually toggles the alt key to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4422`.
- [ ] Command `braille_toggleWindows`: Virtually toggles the left windows key to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4433`.
- [ ] Command `braille_toggleNVDAKey`: Virtually toggles the NVDA key to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4442`.
- [ ] Command `braille_toggleControlShift`: Virtually toggles the control and shift keys to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4453`.
- [ ] Command `braille_toggleAltShift`: Virtually toggles the alt and shift keys to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4464`.
- [ ] Command `braille_toggleWindowsShift`: Virtually toggles the left windows and shift keys to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4476`.
- [ ] Command `braille_toggleNVDAKeyShift`: Virtually toggles the NVDA and shift keys to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4487`.
- [ ] Command `braille_toggleControlAlt`: Virtually toggles the control and alt keys to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4498`.
- [ ] Command `braille_toggleControlAltShift`: Virtually toggles the control, alt, and shift keys to emulate a keyboard shortcut with braille input; its display bindings are in the drivers' gesture maps. `nvda/source/globalCommands.py:4510`.

### Display drivers

- [ ] Driver `brltty`: brltty. `nvda/source/brailleDisplayDrivers/brltty.py:32`.
- [ ] Driver `hidBrailleStandard`: Standard HID Braille Display. `nvda/source/brailleDisplayDrivers/hidBrailleStandard.py:80`.
- [ ] Driver `noBraille`: No braille. `nvda/source/brailleDisplayDrivers/noBraille.py:11`.

### Settings

- [ ] Setting `braille.display`, `string(default=auto)`. `nvda/source/config/configSpec.py:74`. Generated.
- [ ] Setting `braille.mode`, `option("followCursors", "speechOutput", default="followCursors")`. `nvda/source/config/configSpec.py:75`. Generated.
- [ ] Setting `braille.translationTable`, `string(default=auto)`. `nvda/source/config/configSpec.py:76`. Generated.
- [ ] Setting `braille.inputTable`, `string(default=auto)`. `nvda/source/config/configSpec.py:77`. Generated.
- [ ] Setting `braille.expandAtCursor`, `boolean(default=true)`. `nvda/source/config/configSpec.py:78`. Generated.
- [ ] Setting `braille.showCursor`, `boolean(default=true)`. `nvda/source/config/configSpec.py:79`. Generated.
- [ ] Setting `braille.cursorBlink`, `boolean(default=true)`. `nvda/source/config/configSpec.py:80`. Generated.
- [ ] Setting `braille.cursorBlinkRate`, `integer(default=500,min=200,max=2000)`. `nvda/source/config/configSpec.py:81`. Generated.
- [ ] Setting `braille.cursorShapeFocus`, `integer(default=192,min=1,max=255)`. `nvda/source/config/configSpec.py:82`. Generated.
- [ ] Setting `braille.cursorShapeReview`, `integer(default=128,min=1,max=255)`. `nvda/source/config/configSpec.py:83`. Generated.
- [ ] Setting `braille.showMessages`, `integer(0, 2, default=1)`. `nvda/source/config/configSpec.py:86`. Generated.
- [ ] Setting `braille.messageTimeout`, `integer(default=4, min=1, max=20)`. `nvda/source/config/configSpec.py:88`. Generated.
- [ ] Setting `braille.autoScrollRate`, `float(default=10, min=1, max=20)`. `nvda/source/config/configSpec.py:90`. Generated.
- [ ] Setting `braille.tetherTo`, `option("auto", "focus", "review", default="auto")`. `nvda/source/config/configSpec.py:91`. Generated.
- [ ] Setting `braille.reviewRoutingMovesSystemCaret`, `featureFlag( optionsEnum="ReviewRoutingMovesSystemCaretFlag", behaviorOfDefault="NEVER")`. `nvda/source/config/configSpec.py:92`. Generated.
- [ ] Setting `braille.readByParagraph`, `boolean(default=false)`. `nvda/source/config/configSpec.py:93`. Generated.
- [ ] Setting `braille.paragraphStartMarker`, `option("", " ", "¶", default="")`. `nvda/source/config/configSpec.py:94`. Generated.
- [ ] Setting `braille.wordWrap`, `boolean(default=true)`. `nvda/source/config/configSpec.py:96`. Generated.
- [ ] Setting `braille.textWrap`, `featureFlag(optionsEnum="BrailleTextWrapFlag", behaviorOfDefault="AT_WORD_BOUNDARIES")`. `nvda/source/config/configSpec.py:97`. Generated.
- [ ] Setting `braille.unicodeNormalization`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="disabled")`. `nvda/source/config/configSpec.py:98`. Generated.
- [ ] Setting `braille.useChineseWordSegmentation`, `boolean(default=True)`. `nvda/source/config/configSpec.py:99`. Generated. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] Setting `braille.focusContextPresentation`, `option("changedContext", "fill", "scroll", default="changedContext")`. `nvda/source/config/configSpec.py:100`. Generated.
- [ ] Setting `braille.interruptSpeechWhileScrolling`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled")`. `nvda/source/config/configSpec.py:101`. Generated.
- [ ] Setting `braille.speakOnRouting`, `boolean(default=false)`. `nvda/source/config/configSpec.py:102`. Generated.
- [ ] Setting `braille.speakOnNavigatingByUnit`, `boolean(default=false)`. `nvda/source/config/configSpec.py:103`. Generated.
- [ ] Setting `braille.showSelection`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled")`. `nvda/source/config/configSpec.py:104`. Generated.
- [ ] Setting `braille.reportLiveRegions`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled")`. `nvda/source/config/configSpec.py:105`. Generated.
- [ ] Setting `braille.fontFormattingDisplay`, `featureFlag(optionsEnum="FontFormattingBrailleModeFlag", behaviorOfDefault="LIBLOUIS")`. `nvda/source/config/configSpec.py:106`. Generated.
- [ ] Setting `braille.auto.excludedDisplays`, `string_list(default=list("dotPad"))`. `nvda/source/config/configSpec.py:108`. Generated.
- [ ] Setting `braille.__many__.port`, `string(default="")`. `nvda/source/config/configSpec.py:112`. Generated.
- [ ] Setting `debugLog.louis`, `boolean(default=false)`. `nvda/source/config/configSpec.py:341`. Generated.

### Settings windows

- [ ] Settings panel `BrailleSettingsPanel`, titled "Braille". `nvda/source/gui/settingsDialogs.py:5054`.
- [ ] Window `BrailleDisplaySelectionDialog` (Select Braille Display; bases: SettingsDialog). `nvda/source/gui/settingsDialogs.py:5129`.
- [ ] Settings panel `BrailleSettingsSubPanel`. `nvda/source/gui/settingsDialogs.py:5278`.

### The drivers' gesture maps

- [ ] The `brltty` driver's gesture map: 12 bindings. `nvda/source/brailleDisplayDrivers/brltty.py:127`. Generated.
- [ ] The `hidBrailleStandard` driver's gesture map: 19 bindings. `nvda/source/brailleDisplayDrivers/hidBrailleStandard.py:258`. Generated.

### NVDA mechanisms behind the items

- [ ] The braille handler: focus, caret, review and update handling that build regions and write the buffer. `nvda/source/braille/brailleHandler.py:101`, `nvda/source/braille/brailleHandler.py:781`, `nvda/source/braille/brailleHandler.py:832`, `nvda/source/braille/brailleHandler.py:922`, `nvda/source/braille/brailleHandler.py:951`.
- [ ] Messages shown for the timeout and dismissed by the next content write only if a key was pressed since. `nvda/source/braille/brailleHandler.py:691`.
- [ ] The buffer: regions laid out into windows, word wrap, scrolling and the window's row positions. `nvda/source/braille/buffers.py:50`.
- [ ] Regions for objects, text and the review cursor, with their raw-to-braille position maps for routing. `nvda/source/braille/regions/base.py:29`, `nvda/source/braille/regions/NVDAObject.py:43`, `nvda/source/braille/regions/textInfo.py:38`. The line is read from the caret's own range and the cursor from a copy, since a copy loses that the caret is at the end of a wrapped line; without this, the display shows the next line there (`nvda/source/braille/regions/textInfo.py:261`).
- [ ] Focus context regions (the ancestors shown with the focus) and their cache. `nvda/source/braille/regions/focus.py:47`, `nvda/source/braille/regions/focus.py:124`.
- [ ] Braille for properties, control fields and format fields (the abbreviated roles and states). `nvda/source/braille/regions/properties.py:62`, `nvda/source/braille/regions/properties.py:330`, `nvda/source/braille/regions/properties.py:442`.
- [ ] Speaking on routing and on navigating by unit. `nvda/source/braille/regions/textInfo.py:522`, `nvda/source/braille/regions/textInfo.py:536`.
- [ ] Translation and back-translation through liblouis, with the table lists and table resolution. `nvda/source/louisHelper.py:193`, `nvda/source/louisHelper.py:230`, `nvda/source/louisHelper.py:77`, `nvda/source/brailleTables/__init__.py`.
- [ ] Braille input: dots typed, translated in contracted or uncontracted tables, emulated modifier keys. `nvda/source/braille/input/inputHandler.py:34`.
- [ ] Display detection over USB and Bluetooth, with each driver's device matches and the standard HID braille match. `nvda/source/bdDetect.py:393`, `nvda/source/bdDetect.py:184`, `nvda/source/bdDetect.py:270`.
- [ ] A display that becomes unavailable is dropped and detection resumes. `nvda/source/braille/brailleHandler.py:1034`.
- [ ] The display driver base: cell count, gesture map, serial and HID I/O. `nvda/source/braille/display/driver.py:54`, `nvda/source/braille/display/gesture.py:22`, `nvda/source/hwIo/__init__.py`. Disposition: the driver interface in the extension API.
- [ ] The braille viewer window: cells and their text, hover routing, its own size. `nvda/source/brailleViewer/__init__.py:111`.

### Verbatim's own work

- [ ] Braille viewer end-to-end scenarios, so tests need no hardware.
- [ ] At least one hardware display verified when hardware is available.
- [ ] Remote's braille forwarding, from the Remote piece.
- [ ] A theme without sounds, beside the default theme, for braille users who want no earcons (decided 2026-10-07).
- [ ] [NVDA's braille](../nvda/braille.md) corrected against the pinned source: each cell's text position comes from the region's raw-to-cell maps (`nvda/source/braille/regions/base.py:63`, `nvda/source/braille/regions/base.py:122`) resolved through `nvda/source/braille/regions/textInfo.py:358`, while `regions/_routing.py` holds only the caret-routing setting test (lines 25 to 27 of the document); a message is dismissed by the next content write only if a key was pressed since it was shown (`nvda/source/braille/brailleHandler.py:829`, `nvda/source/braille/brailleHandler.py:884`; lines 34 to 35); the handler subscribes to nothing, the object event handlers call it (`nvda/source/NVDAObjects/__init__.py:1355`; lines 45 to 46); `source/brailleInput.py` is a deprecation shim and the handler is `nvda/source/braille/input/inputHandler.py` (line 56).

## Verification

- Braille regions and the cursor per step, from Verbatim's own recordings through a display stand-in with a fixed cell count, with braille off in speech-only runs; NVDA is not captured ([ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)).
- Live end-to-end: the braille viewer in Notepad, a dialog and a browser document.

## Exit

- The braille viewer's scenarios pass; a HID display is verified when hardware is available.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
