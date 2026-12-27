# Input

Deliberate differences in the Verbatim modifier, gestures and typed-character echo.

### Spoken vocabulary and key layouts

NVDA's default modifiers are the two Insert keys, and its menu is on NVDA+N ([Keyboard input](../nvda/input.md)).

Verbatim speaks NVDA's English role and state names, messages and setting labels and binds NVDA's desktop and laptop layouts wherever it implements the same command, but Caps Lock is a Verbatim key by default in the laptop layout, with the two Insert keys (Dickson, 2026-12-27), and Verbatim's menu is on Verbatim+V.

**Approved**.

### A Verbatim key held as the keyboard settings change

NVDA asks its settings whether a key is an NVDA key at every press and for every modifier held (`isNVDAModifierKey`, `keyboardHandler.py` 136 to 152, called at 551 and 588). So where Caps Lock is held as the NVDA key while the settings stop it being one, a repeat of it passes and toggles it, its release is swallowed (411 to 413), and a key pressed with it completes no NVDA gesture.

In Verbatim a key keeps the part it had as it went down until it comes up: Caps Lock held as the Verbatim key toggles nothing, and a key pressed with it is still a Verbatim gesture, by the new settings' commands. A Caps Lock held as an ordinary key as it becomes a Verbatim key stays ordinary likewise. No key is thus half one thing and half another. What users hear differs in two ways while the key is still held: a command pressed with it runs and speaks in Verbatim, where in NVDA the key goes to the application; and NVDA says Caps Lock's new state as the repeat toggles it, where Verbatim toggles nothing. A tap of a key that is then no Verbatim key hands nothing over, where NVDA still counts it as the first of a double tap. No page changes a keyboard setting while Verbatim runs yet ([the GUI phase](../roadmap/gui.md)).

**Pending** (Claude, 2026-12-28).

### Typed-character echo

NVDA's `speakTypedCharacters` (`speech/speech.py` 1449 to 1472) takes each character as the application receives it, from inside the application, ends a typed word at any character that is not a letter, mark or number, and drops one UTF-16 unit for Backspace; it forgets the word when a terminal shows new lines of output (`NVDAObjects/behaviors.py` 568).

In the keys phase Verbatim takes them from the application too, as NVDA does ([the phase](../roadmap/keys.md)), and the differences below that come from the hook end then. Until then Verbatim's characters come from the keyboard hook's own translation of each key ([verbatim-input-windows](../../crates/verbatim-input-windows/src/lib.rs)). What users hear:

- A dead key composes correctly, but a letter typed before the application has handled the dead key is echoed as the hook translated it. **Approved**.
- Escape never ends the word, so "hel", Escape, "lo" and a space says "hello" at the space. NVDA says "hello" too in a dialog, whose manager takes Escape first, but "hel" at Escape in Notepad, which receives it (captured 2026-11-19, five runs each). The hook cannot tell the two apart; matching NVDA needs the character as the application receives it, which the browse phase's injection helper brings. **Approved**.
- Backspace drops one whole character where NVDA drops one UTF-16 unit; the two differ only for a character outside the Basic Multilingual Plane, such as most emoji, half of which NVDA keeps in the word. **Approved**.
- The zero-width non-joiner and joiner continue a word, which NVDA's rule does not, since Persian and Indic words are typed with them. **Pending**: built with no recorded decision.
- Verbatim does not forget the typed word when a terminal shows new lines of output. **Pending**: built with no recorded decision.
- With an input method's layout active, or a keyboard text service outside Chinese, Japanese and Korean (Vietnamese Telex and VNI, the Indic Phonetic keyboards), text committed from a composition is not echoed, where NVDA echoes it from inside the application; Verbatim stays silent rather than echoing the raw keys. **Pending**: built with no recorded decision.
