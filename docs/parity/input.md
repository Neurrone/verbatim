# Input

Deliberate differences in the Verbatim modifier, gestures and typed-character echo.

### Spoken vocabulary and key layouts

NVDA's default modifiers are the two Insert keys, and its menu is on NVDA+N ([Keyboard input](../nvda/input.md)).

Verbatim speaks NVDA's English role and state names, messages and setting labels and binds NVDA's desktop and laptop layouts wherever it implements the same command, but Caps Lock is a Verbatim key by default, with the two Insert keys, and Verbatim's menu is on Verbatim+V.

**Approved** (Dickson, 2026-10-03).

### Typed-character echo

NVDA's `speakTypedCharacters` (`speech/speech.py` 1449 to 1472) takes each character as the application receives it, from inside the application, ends a typed word at any character that is not a letter, mark or number, and drops one UTF-16 unit for Backspace; it forgets the word when a terminal shows new lines of output (`NVDAObjects/behaviors.py` 568).

Verbatim's characters come from the keyboard hook's own translation of each key ([verbatim-input-windows](../../books/dev/src/reference/crates/verbatim-input-windows.md)). What users hear:

- A dead key composes correctly, but a letter typed before the application has handled the dead key is echoed as the hook translated it. **Approved** (Dickson, 2026-10-06).
- Escape never ends the word, so "hel", Escape, "lo" and a space says "hello" at the space. NVDA says "hello" too in a dialog, whose manager takes Escape first, but "hel" at Escape in Notepad, which receives it (captured 2026-11-19, five runs each). The hook cannot tell the two apart; matching NVDA needs the character as the application receives it, which the browse phase's injection helper brings. **Approved** (Dickson, 2026-11-19).
- Backspace drops one whole character where NVDA drops one UTF-16 unit; the two differ only for a character outside the Basic Multilingual Plane, such as most emoji, half of which NVDA keeps in the word. **Approved** (Dickson, 2026-11-19).
- The zero-width non-joiner and joiner continue a word, which NVDA's rule does not, since Persian and Indic words are typed with them. **Pending**: built with no recorded decision.
- Verbatim does not forget the typed word when a terminal shows new lines of output. **Pending**: built with no recorded decision.
- With an input method's layout active, or a keyboard text service outside Chinese, Japanese and Korean (Vietnamese Telex and VNI, the Indic Phonetic keyboards), text committed from a composition is not echoed, where NVDA echoes it from inside the application; Verbatim stays silent rather than echoing the raw keys. **Pending**: built with no recorded decision.
