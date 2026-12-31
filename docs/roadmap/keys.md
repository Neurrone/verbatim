# Keys and commands

Every caret and editing key on the prototype's form, where Core's process sends every key: the hook holds a caret key, Core reads the caret, Core sends the key from its unsent keys and waits for its effect, one request to the outpost a pass, and the hook's 150 ms release covers every case. With them, typed echo.

Rules: [holding caret keys](../../books/dev/src/explanation/design/key-holding.md); NVDA's behaviour in [input](../nvda/input.md).

Decided: the integrity guard on held keys stays for standard users, since a standard user's UIAccess program runs at medium integrity and cannot reach elevated windows. `[reader] caret_move_timeout_ms` is approved.

## The work

- [x] Dickson has ruled on the differences from NVDA that were pending in [input](../parity/input.md).

### NVDA's keys and typing

- [ ] `toggleKeyboardLayout`: Toggles between desktop and laptop keyboard layout. `nvda/source/globalCommands.py:621`. Legacy: "Laptop layout" (the layout itself; no toggle command).
- [ ] `toggleSpeakTypedCharacters`: Cycles through options for when to speak typed characters, going round off, only in edit controls and always. `nvda/source/globalCommands.py:640`. Legacy: "Speak typed characters".
- [ ] `toggleSpeakTypedWords`: Cycles through options for when to speak typed words, in the same order. `nvda/source/globalCommands.py:656`. Legacy: "Speak typed words".
- [ ] `toggleSpeakCommandKeys`: Toggles on and off the speaking of command keys. `nvda/source/globalCommands.py:672`.
- [ ] `passNextKeyThrough`: The next key that is pressed will not be handled at all by NVDA, it will be passed directly through to Windows. `nvda/source/globalCommands.py:3439`.
- [x] Setting `keyboard.NVDAModifierKeys`, `integer(1, 7, default=6)`. `nvda/source/config/configSpec.py:200`. port: keyboard setting; its settings-file keys are `caps_lock`, `insert` and `numpad_insert`, of `[verbatim_keys]`. Legacy: "Verbatim key choices and share mode". Generated.
- [x] Setting `keyboard.keyboardLayout`, `string(default="desktop")`. `nvda/source/config/configSpec.py:201`. port: keyboard setting. Legacy: "Laptop layout". Generated.
- [ ] Setting `keyboard.speakTypedCharacters`, `integer(default=1,min=0,max=2)`. `nvda/source/config/configSpec.py:203`. port: keyboard setting. Legacy: "Speak typed characters". Generated.
- [ ] Setting `keyboard.speakTypedWords`, `integer(default=0,min=0,max=2)`. `nvda/source/config/configSpec.py:205`. port: keyboard setting. Legacy: "Speak typed words". Generated.
- [ ] Setting `keyboard.beepForLowercaseWithCapslock`, `boolean(default=true)`. `nvda/source/config/configSpec.py:206`. port: NVDA's Caps Lock lowercase beep. Generated.
- [ ] Setting `keyboard.speakCommandKeys`, `boolean(default=false)`. `nvda/source/config/configSpec.py:207`. port: keyboard setting. Generated.
- [x] Setting `keyboard.speechInterruptForCharacters`, `boolean(default=true)`. `nvda/source/config/configSpec.py:208`. port: keyboard setting. Legacy: "Speech interrupt settings". Generated.
- [x] Setting `keyboard.speechInterruptForEnter`, `boolean(default=true)`. `nvda/source/config/configSpec.py:209`. port: keyboard setting. Legacy: "Speech interrupt settings". Generated.
- [ ] Setting `keyboard.alertForSpellingErrors`, `boolean(default=True)`. `nvda/source/config/configSpec.py:211`. port: keyboard setting. Generated.
- [ ] Setting `keyboard.handleInjectedKeys`, `boolean(default=true)`. `nvda/source/config/configSpec.py:212`. port: keyboard setting. Generated. With it on, a key that Verbatim sends itself is waited for until it comes back, within a limit; without this, Backspace is silent with the Kannada input program Nudi, or Nudi warns of too many keys (`nvda/source/keyboardHandler.py:383` and 812).
- [x] Setting `keyboard.multiPressTimeout`, `integer(default=500, min=100, max=20000)`. `nvda/source/config/configSpec.py:213`. port: keyboard setting. Generated.
- [ ] Setting `editableText.caretMoveTimeoutMs`, `integer(min=0, max=2000, default=100)`. `nvda/source/config/configSpec.py:363`. port: caret wait timing. Generated.
- [ ] A change of keyboard layout or input language spoken, the language named only when it changed ("French - French"), and never during say-all (`nvdaControllerInternal_inputLangChangeNotify`, `nvda/source/NVDAHelper/__init__.py:601`; `nvda/nvdaHelper/remote/inputLangChange.cpp:26`). NVDA hears it from inside the application; whether Verbatim can be told of it from outside needs a short test first. Only text services of the keyboard kind count, not speech or handwriting; without this, "Speech Recognition" is said as a new keyboard layout when dictation starts (`nvda/nvdaHelper/remote/tsf.cpp:543`). A change in a thread other than the focus's is dropped, except where the focus is an old console window (`ConsoleWindowClass`), whose thread is told wrongly; without this exception, a change in a console says nothing (`nvda/source/NVDAHelper/__init__.py:614`).
- [ ] The key layouts of NVDA's languages, one `gestures.ini` a language under `nvda/source/locale/`, taken for the interface language, or else for the language without its region, as NVDA's `loadLocaleGestureMap` does. The mechanism is built here; each binding lands with its command.
- [ ] `NVDAObject.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/__init__.py:1256`. Legacy: "Typed character echo". A control once protected stays so for its lifetime, since a password field loses the state as it closes and the end of a PIN would be echoed (`nvda/source/NVDAObjects/__init__.py:1130`).
- [ ] `EditableTextBase.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/behaviors.py:303`. Legacy: "Typed character echo".
- [ ] The spelling check after a word ends, NVDA's 50 ms (`nvda/source/NVDAObjects/behaviors.py:260`), a request a record owns, reading later than NVDA's.

### Verbatim's own features

- [x] Share mode for the Verbatim key and the menu guard that masks a gesture's modifiers.

### Verbatim's work

- [x] Every key has one sender, Core's process, as today: the hook holds a caret key, Core reads the caret, Core sends the key from its unsent keys, and Core waits for its effect, one request to the outpost a pass; the hook's 150 ms release, a due kept with the unsent key from the press, covers every case, a caret key still waiting in Core's queue included ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "How Core asks the readers"). Sending to higher-privilege windows relies on UIAccess.
- [x] A held key's evidence has one clock, and a read withdrawn after it started never becomes the next key's baseline.
- [x] The watchdog: the keyboard hook lets keys through while Core is stalled past one second, since the 150 ms release runs on Core's thread.
- [ ] A dead key typed behind a held key composes its character as it does with no screen reader running.
- [ ] Two matrix tests of the keyboard hook, whose lines in `crates/deterministic/verbatim-protocol/matrix.txt` are planned here: AltGr with the left Control Windows adds to it, first finding out whether a sent right Alt makes that Control, since otherwise it is a check by hand; and a Unicode key held back and sent again whole, a character of two units included.
- [x] Core's shell reads the foreground window's process integrity level, at its outpost's `Open`, which the guard on held keys judges.
- [ ] Caps Lock, Num Lock and Scroll Lock announced as on or off after the key, as NVDA's `_reportToggleKey` does (`nvda/source/keyboardHandler.py` 494 and 740 to 752).
- [ ] NVDA's Caps Lock lowercase beep (`keyboard.beepForLowercaseWithCapslock` above), not built today.
- [ ] Tab into a protected field followed at once by a character: NVDA captured first, then matched.
- [ ] Typed characters judged against the focus they were typed in (L9), tested by a password field that closes on its last character.
- [ ] The caret-move timeout setting as NVDA's: `[reader] caret_move_timeout_ms`, default 100, clamped to 0 to 2000 (`nvda/source/config/configSpec.py:364`), a spin control in the settings dialog's Advanced panel (`nvda/source/gui/settingsDialogs.py:4720`), three times the bound in Windows Terminal (`nvda/source/NVDAObjects/UIA/winConsoleUIA.py:486`); a file without the key loads with 100.
- [ ] Key holding's cases: a word read in a rich edit control; left and right Shift, Control and Alt kept apart; a key whose release is never seen leaves no key recorded as down, such as Insert let go while an elevated window is in front, where the hook is given no key (`crates/verbatim-api-matrix/src/system/keyboard_hook.rs`): back in another window, B alone is then taken as Verbatim+B.
- [ ] The hook's eight kinds of report that nothing reads go (`KeyReport`, `crates/verbatim-input-windows/src/lib.rs`), and whether a key is a modifier is decided in one place. The reports of typed text and of control characters stay, since the echo reads them.
- [ ] Every modifier, not only Alt, is compared with what Windows says is down.
- [ ] A real keyboard hook's records filling half their ring, tested.
- [ ] Typed echo is built once, from the keyboard hook, behind one input to Core, so that the application's own event replaces only who sends it once the helper exists. A word with a zero-width joiner or non-joiner is echoed whole, and composed input is not echoed until the helper gives the finished text.

### Documents

- [ ] `books/dev/src/explanation/design/key-holding.md` rewritten over the unsent keys as the reducer's record and the caret key's two requests; its mechanism, one sender of every key with the 150 ms release, stays. Missing: two corrections, since it calls the guard for elevated windows temporary, where it stays for standard users, and says a lock key's new state is announced, which is not built.

### The old product's features

- [ ] Re-add: Keys as the old product had them: typed character and word echo with their toggles (Verbatim+2, Verbatim+3), a read-only field echoing nothing, lock keys' new state, caret keys held and confirmed, a stale focus behind a caret key, and the key workloads measured, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `stale_focus_behind_a_caret_key`, `read_only_field_typing`, `lock_key_announcements`, `notepad_typed_words`, `text_box_typed_words`, `measure_keys_text_box`, `measure_keys_notepad`, `measure_keys_conhost`, `measure_keys_windows_terminal`, `measure_stale_caret_text_box`, `measure_stale_caret_notepad`, `measure_stale_caret_conhost`, `measure_held_repeat_text_box`; tests `legacy:old/verbatim-outpost-logic/tests/caret_watch.rs`, `legacy:old/verbatim-outpost-logic/tests/caret_watch/model.rs`, `legacy:old/verbatim-outpost-logic/tests/caret_watch/seam.rs`, `legacy:old/verbatim-outpost-logic/tests/caret_watch/world.rs`, `legacy:old/verbatim-core/src/keys/caret_confirm_tests.rs`, `legacy:old/verbatim-core/src/keys/caret_key_tests.rs`, `legacy:old/verbatim-core/src/keys/entry.rs`, `legacy:old/verbatim-core/src/keys/strokes.rs`, `legacy:old/verbatim-outpost-logic/src/follow.rs`, `legacy:old/verbatim-outpost-logic/src/watch.rs`. Legacy rows: "Typed characters (read-only)", "Lock keys", "Typed word echo".

## Verification

- Scenarios: key holding with a busy Core, every caret key in Notepad and the text box, typed echo, and the key workloads measured.
- [x] One scenario in the laptop layout, since every other uses the desktop layout: `keyboard_settings`.

## Exit

- Every key has one sender, and the hook's table is built from Core's commands ([its phase](command-keys-settings.md)).
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
