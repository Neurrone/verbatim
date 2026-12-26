# Input

Deliberate differences in the Verbatim modifier, gestures and typed-character echo.

### Spoken vocabulary and key layouts

NVDA's default modifiers are the two Insert keys, and its menu is on NVDA+N ([Keyboard input](../nvda/input.md)).

Verbatim speaks NVDA's English role and state names, messages and setting labels and binds NVDA's desktop and laptop layouts wherever it implements the same command, but Caps Lock is a Verbatim key by default, with the two Insert keys, and Verbatim's menu is on Verbatim+V.

**Approved**.

NVDA's settings dialog asks for at least one modifier key, and its file takes no value for none (`gui/settingsDialogs.py` 2183; `keyboard.NVDAModifierKeys`, 1 to 7, `config/configSpec.py` 201). Verbatim's file can turn all three keys off, and then no Verbatim key works. **Pending** (Claude, 2026-12-27).

### Typed-character echo

NVDA's `speakTypedCharacters` (`speech/speech.py` 1449 to 1472) takes each character as the application receives it, from inside the application, ends a typed word at any character that is not a letter, mark or number, and drops one UTF-16 unit for Backspace; it forgets the word when a terminal shows new lines of output (`NVDAObjects/behaviors.py` 568).

Verbatim's characters come from the keyboard hook's own translation of each key ([verbatim-input-windows](../../crates/verbatim-input-windows/src/lib.rs)). What users hear:

- A dead key composes correctly, but a letter typed before the application has handled the dead key is echoed as the hook translated it. **Approved**.
- Escape never ends the word, so "hel", Escape, "lo" and a space says "hello" at the space. NVDA says "hello" too in a dialog, whose manager takes Escape first, but "hel" at Escape in Notepad, which receives it (captured 2026-11-19, five runs each). The hook cannot tell the two apart; matching NVDA needs the character as the application receives it, which the browse phase's injection helper brings. **Approved**.
- Backspace drops one whole character where NVDA drops one UTF-16 unit; the two differ only for a character outside the Basic Multilingual Plane, such as most emoji, half of which NVDA keeps in the word. **Approved**.
- The zero-width non-joiner and joiner continue a word, which NVDA's rule does not, since Persian and Indic words are typed with them. **Pending**: built with no recorded decision.
- Verbatim does not forget the typed word when a terminal shows new lines of output. **Pending**: built with no recorded decision.
- With an input method's layout active, or a keyboard text service outside Chinese, Japanese and Korean (Vietnamese Telex and VNI, the Indic Phonetic keyboards), text committed from a composition is not echoed, where NVDA echoes it from inside the application; Verbatim stays silent rather than echoing the raw keys. **Pending**: built with no recorded decision.
