# Input help, gestures and localization

Input help, the input gestures dialog and remapping, layered commands, Sticky Keys, missing key names, and Verbatim shipped in more than one language.

Rules: NVDA's behaviour in [input](../nvda/input.md); NVDA's key layouts are matched, its translations never imported.

Designs: a command layer in the input decision machine, named by input help and declared by extensions as data; remapping that keeps the binding a module declared.

Waiting for Dickson: extension interface additions for layers and gesture declarations.

## The work

### Own work

- [ ] Layered commands.
- [ ] Input help mode, and the gesture remapping GUI with the install dialog's rebinding of conflicting gestures.
- [ ] Sticky Keys.
- [ ] Key names Verbatim lacks: F13 to F24, media keys, numpad digits with Num Lock on, and punctuation other than period and plus. A key unknown to Windows (code 0xFF) is named "unknown_" and its scan code, since Windows gives such a key another's name (`nvda/source/keyboardHandler.py:578`, issue 3468).
- [ ] Localized UI shipped in at least two languages.

### Localization

- [ ] **Setting `general.language`**: default string(default="Windows"). `nvda/source/config/configSpec.py:24`. Legacy: a requested UI and speech language in `settings.toml` (`verbatim-config`). Generated.
- [ ] **Dialog `LanguageRestartDialog`** `nvda/source/gui/settingsDialogs.py:1140`.
- [ ] **Keyboard layout bindings of `fi` for keys NVDA leaves unbound**: kb(laptop):NVDA+[, kb(laptop):NVDA+], kb(laptop):NVDA+control+[, kb(laptop):NVDA+control+], kb(laptop):shift+NVDA+[, kb(laptop):shift+NVDA+], kb:NVDA+shift+=. `nvda/source/locale/fi/gestures.ini:4`. Generated.
- [ ] **Keyboard layout bindings of `fr` for keys NVDA leaves unbound**: kb(laptop):nvda+[, kb(laptop):nvda+control+[, kb(laptop):shift+NVDA+[, kb(laptop):nvda+], kb(laptop):nvda+control+], kb(laptop):shift+NVDA+], kb(laptop):nvda+shift+., kb(laptop):nvda+., kb(laptop):nvda+control+., kb(laptop):nvda+control+shift+. `nvda/source/locale/fr/gestures.ini:2`. Generated.
- [ ] **Keyboard layout bindings of `zh_CN` for keys NVDA leaves unbound**: '+nvda. `nvda/source/locale/zh_CN/gestures.ini:7`. Generated.

### Input help and gestures

- [ ] **`toggleInputHelp`**: Turns input help on or off. `nvda/source/globalCommands.py:266`.
- [ ] **`activateInputGesturesDialog`**: Shows the NVDA input gestures dialog. `nvda/source/globalCommands.py:3691`.
- [ ] **Dialog `InputGesturesDialog`** `nvda/source/gui/inputGestures.py:593`.
- [ ] **Menu item "Input gestures"** `nvda/source/gui/__init__.py:671`.
- [ ] **Menu item "Add"** `nvda/source/gui/inputGestures.py:684`.
- [ ] **Menu item "Change"** `nvda/source/gui/inputGestures.py:688`.
- [ ] **Menu item "Remove"** `nvda/source/gui/inputGestures.py:692`.

### Moved from the skeleton

- [ ] The guardian's message box in the interface language.

## Verification

- Scenarios: input help naming commands and a layer; a remapped gesture; the interface in a second language.

## Exit

- Verbatim ships in at least two languages.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
