# Focus announcement

Deliberate differences in what a focus announcement contains and in what order.

### Focus announcement content and property order

NVDA's `speakObject` speaks an empty field's placeholder ([Speech](../nvda/speech.md)).

Verbatim: an empty field has no placeholder to speak.

**Pending**: built with no recorded decision.

### Text on focus

NVDA reads an edit field's selection or the line at the caret in place of its value, and when its read of the selection fails reads the line at the text's first position (`speech/speech.py` 905 to 923).

Verbatim:

- An edit field, document or terminal with no text interface speaks its value after the rest of the announcement, where NVDA speaks it between the role and the states.
- When the outpost cannot read the caret, Verbatim speaks neither the line nor the value, where NVDA speaks the first line. Windows Terminal's second focus identity, whose text NVDA cannot read either, says "terminal" alone in both.

**Pending**: built with no recorded decision.

### Table cell coordinates

NVDA reads the table of every cell, a selected one included, and leaves out a row or column the same as the last it spoke in that table; with the cell coordinates option off it still reads the row for its headers ([Speech](../nvda/speech.md), "Table cell coordinates").

Verbatim:

- A selection the desktop-wide listener hears carries no table, so a selected cell says both its row and its column every time.
- A container the focus enters speaks no coordinates, since ancestors are read among many.
- With the cell coordinates indication off, a nameless cell speaks its role, where NVDA does not.

**Pending**: built with no recorded decision.

### Dialog text, which NVDA reads on entering a dialog

NVDA reads a dialog's text from each child window's client area through whichever API it uses for that window ("A dialog's own text" in [Object model](../nvda/object-model.md)).

Verbatim: reads a dialog's children in the dialog's own API, so a child window NVDA reads through the other API can give other text.

**Pending**: built with no recorded decision.

### Entered containers

NVDA speaks a dialog or group box entered on the way to the focus with its name, its role and, as its description, the dialog's text or the group's label text (`NVDAObjects/behaviors.py`, `Dialog`); it says nothing of an MSAA pane at a window's client place, a layout role; and it speaks a static text entered as an ancestor whose name is blank by its text.

Verbatim, in the rewrite's Core:

- An entered dialog or group box says its name, its role and its own description; the dialog's text waits for the product phase's `Dialog` item, which takes the old Core's dialog text as its cases.
- An MSAA object of the pane role at a window's client place, in a window with a system menu, says its name, taken for the top-level client, as the role map merges client and pane.
- A static text entered as an ancestor whose name is blank says nothing; no capture shows a static text holding the focus.

**Pending** (Claude, 2026-12-10).
