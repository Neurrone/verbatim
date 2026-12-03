# Input

The Verbatim modifier, repeated presses, gestures, typed-character echo, IME, and the mouse.

### NVDA-modifier semantics

swallow, double-tap passthrough,
trapped-key release swallowing, unbound-chord fallthrough.
NVDA: `keyboardHandler` ([Keyboard input](../nvda/input.md)). Verbatim:
**partial**. The semantics are matched, verified by unit tests and
transcribed ([verbatim-input](../../books/dev/src/reference/crates/verbatim-input.md)); no live
side-by-side session with NVDA has been made. Sticky and
locked modifier states are not yet built. Different, by decision
(Dickson, 2026-10-03): Caps Lock is a Verbatim key by default (see
"Spoken vocabulary and key layouts" in [the readme](readme.md)). NVDA
treats Num Lock as a modifier of the numpad operator keys, so a binding
of plain numpad plus (say all from the review cursor) does not take the
plus sign from a user with Num Lock on: the hook reads Num Lock with
each key and gives it to the decision machine (`KeyInput::num_lock`),
which implements this.

### Script repeat counting

NVDA: `scriptHandler` counts each run of the
same script within the multi-press timeout, an auto-repeat of a held
key among them, and forgets the last script when an unbound gesture
comes between. Verbatim: **matched (unverified)**, including the reset
on an unbound key and auto-repeats counted as presses, each measured
from the one before, for every command (Dickson, 2026-11-21).
### A command pressed while a caret key is held

NVDA runs scripts one at a time in the order queued
([Keyboard input](../nvda/input.md), "Scripts run one at a time"), and
its caret script says nothing once another script is queued. Verbatim:
a review command, or the time, menu or tray-list gesture, pressed while
a caret key is held for its caret read runs after that key has been
passed on and its watch answered, or 100 ms after the pass, whichever is
first; the caret key says nothing, and a reading command reads the line
the key moved to (`books/dev/src/explanation/design/ownership.md`; Core's `a_review_command_pressed_while_a_caret_key_is_held_runs_after_its_read_pass_and_watch`).
A command pressed while the watch of a caret key already passed on is
still open waits for it in the same way. Different, by decision
(Dickson, 2026-10-30): the wait for the watch is Verbatim's own, so the
command reads the moved line. NVDA, captured on 2026-10-30 (build
alpha-58022,732d1ce2, the pinned source's), in Windows 11 Notepad with
the lines "line one" and "line two" and the caret on line one, Down
Arrow then numpad 8 back to back: in each of 5 runs, speech is
cancelled and "line one" spoken 12 to 16 ms later; Down Arrow's own
caret speech is cancelled, and "line two" is never spoken. With 300 ms
between the two keys, in each of 2 runs, Down Arrow says "line two" and
numpad 8 says "line two". Verbatim says "line two" in both cases.

### A modifier released after a command

NVDA, when it runs a script for a gesture whose modifiers could act if
released alone (Alt opening the menu bar, a Windows key opening Start,
or Control and Shift together switching the keyboard layout), sends the
application virtual key 0xFF, a key Windows does not know, pressed and
released, so the application sees the modifier modify a key; input help
skips it (`canModifiersPerformAction` and
`KeyboardInputGesture.executeScript`, `nvda/source/keyboardHandler.py`;
NVDA issue 3472). Verbatim: **matched**, the same three cases, for each
bound gesture the user presses, auto-repeats included
(`verbatim-input`'s `Act::Gesture` mask). Different, with nothing heard of
it: Verbatim counts only modifiers whose press reached the application,
where NVDA counts any Alt or Windows key down, since a modifier whose
press Verbatim swallowed has its release swallowed too and cannot act in
the application. The mask goes
through the line of keys held back, so the modifier's release, which the
hook sees before the mask is sent, is deferred behind it and the order
the application receives is the modifier's press, the mask, then its
release. Checked live by the `kb:verbatim+alt+home` and
`kb:verbatim+alt+end` steps of `text_box_review_cursor` and
`notepad_review_cursor`; no binding uses a Windows key or Control and
Shift, so those are unit-tested only. Input help, not yet built (configurability phase),
must skip the guard as NVDA's does. Limitation: no mask is sent to an
elevated window, nor would one sent reach it, since Windows drops input
Verbatim sends to a window of higher integrity without uiAccess, so Alt
released after a Verbatim command there still opens the menu bar; the
fix is uiAccess (installation phase). A Verbatim gesture pressed with such a modifier
stuck down, as after the secure desktop, sends a harmless mask.

### Gesture map / rebindable input, input help mode

Verbatim: **partial**. The map exists; the user rebinding UI and input
help are not yet built (configurability phase).

### Typed-character echo

NVDA: in-process reports; UIA textEdit
events where applicable. Verbatim: **matched (unverified)**, implemented
in Core: "Speak typed characters" (only in edit controls, by default)
and "Speak typed words" (off), each off, only in edit controls, or
always, toggled by Verbatim+2 and Verbatim+3. "Only in edit controls"
means an edit field, document or terminal that is not read-only, as
NVDA's `isFocusEditable` excludes a read-only focus of every role
(`nvda/source/speech/speech.py` 1436 to 1446): NVDA echoes nothing of
"ab" typed into the read-only Location field of a file's Properties
(captured 2026-11-19), which `read_only_field_typing` types into its
stand-in. Limitation: NVDA also counts any object with the editable
state, which IAccessible2, MSHTML and Java Access Bridge objects carry;
Verbatim's model has no editable state until those backends arrive (the browse phase
and later). A word is spoken when a character that is not a letter,
mark, or number by its general category
ends it, before that character, so a virama or
a Thai tone mark continues the word, as in NVDA. The word typed so far
follows NVDA's typed-word rule (Dickson, 2026-11-19): it is forgotten
when a caret key's script speaks, Enter's excepted, and when the focus
moves; a caret key that says nothing (Backspace at its bound, a key
marked by a key behind it or released by its 150 ms timer), a selection
key and a key outside the caret table keep it. The characters keys type
change it as NVDA's `speakTypedCharacters` does
(`nvda/source/speech/speech.py` 1449 to 1472): Backspace's U+0008 drops
its last character, at the held Backspace's end; Control+Backspace's
U+007F is ignored; and any other control character the application
receives ends the word and speaks it, spelling nothing: Control+C's
U+0003, Control+Enter's line feed, and Enter's carriage return where
Enter's watch saw the caret move (`docs/parity/text.md`, "Enter in a
text field"). So "hel", Control+C, "lo" and a space says "hel" at
Control+C and "lo" at the space, and so does Control+Enter in place of
Control+C (NVDA's captures of 2026-11-19, five runs each: Control+C in
Notepad and the Windows Forms text box, Control+Enter in Notepad;
`notepad_typed_words`); so does Control+S taken by a Windows Forms menu
shortcut, which still reached NVDA as U+0013 (captured the same day).
Different (Dickson, 2026-11-19): Escape never ends the word, so "hel",
Escape, "lo" and a space says "hello" at the space. NVDA ends it only
when the application receives Escape's character: in a dialog, whose
manager takes Escape first, NVDA says "hello" too (captured the same
day, five runs), but in Notepad, which receives it, NVDA says "hel" at
Escape (five runs). The hook cannot tell the two apart; matching NVDA
exactly needs the character as the application receives it, which the browse phase's
injection helper brings. "cat", Backspace, "s", a space says "t" at
Backspace, which forgets the word, then "s"; "cat", Backspace, "r", a
space in one batch says "car", Backspace marked by the "r" saying
nothing and dropping the "t" (captured the same day); "hel",
Shift+Left Arrow, "lo" typed over the "l" selected, and a space says
"hello"; "hel", Left Arrow, Shift+Right Arrow, "lo" and a space says
"lo" (`notepad_typed_words`, from NVDA's captures `05b-*` and `05c-*` in
`target/e2e-evidence/m42-text-captures-2026-10-23/`). Different,
deliberately: the zero-width non-joiner and joiner also continue a word,
which NVDA's rule does not, since Persian and Indic words are typed with
them. Different, deliberately (Dickson, 2026-11-19): Backspace drops
one whole character where NVDA drops one UTF-16 unit; the two differ
only for a character outside the Basic Multilingual Plane, such as most
emoji, half of which NVDA keeps in the word. Different, and not yet decided: NVDA forgets the word when a terminal shows new
lines of output (`nvda/source/NVDAObjects/behaviors.py` 568), and
Verbatim does not. A protected field echoes only the protected character
("star") and no words; typing into a terminal waits until the
terminal's text changes unless "Speak passwords" is on, so a password
prompt speaks nothing, and Enter drops what was held. Different
(Dickson, 2026-10-06; `books/dev/src/reference/crates/verbatim-input-windows.md`): the
characters come from the keyboard hook's own translation of each key,
not from inside the application; dead keys compose correctly, a letter
typed before the application has handled the dead key aside, against
[Keyboard input](../nvda/input.md).

### IME/composition reporting

Verbatim: **not yet (unscheduled)**; it needs a decision, since NVDA's
implementation is injection-dependent. Different: with an input
method's layout active, text committed from a composition is not
echoed; NVDA echoes it from inside the application. The same holds for
a keyboard text service outside Chinese, Japanese, and Korean
(Vietnamese Telex and VNI, the Indic Phonetic keyboards), found by the
active keyboard profile: Verbatim stays silent rather than echoing the
raw keys, until composed echo arrives with the injection helper (browse phase).

### Mouse tracking and touch interaction

Mouse tracking (text-unit speech, audio coordinates, injection
filtering) and touch interaction. NVDA:
[Mouse and touch](../nvda/mouse-and-touch.md). Verbatim: **not yet
(unscheduled)**; mouse tracking becomes cheap once point-to-node and
point-to-text resolution exist.
