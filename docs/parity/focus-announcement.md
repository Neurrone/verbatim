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
- The rewrite's Core speaks no text on focus until the text build ([the product phase](../roadmap/product.md), `UIATextInfo`): in Notepad's Open dialog it says "edit Alt+ n" where NVDA says "edit Alt+ n blank", and on Notepad's document "Text editor document" where NVDA adds the document's text.

**Pending**: built with no recorded decision.

### Table cell coordinates

NVDA reads the table of every cell, a selected one included, and leaves out a row or column the same as the last it spoke in that table; with the cell coordinates option off it still reads the row for its headers ([Speech](../nvda/speech.md), "Table cell coordinates").

Verbatim:

- A selection the desktop-wide listener hears carries no table, so a selected cell says both its row and its column every time.
- A container the focus enters speaks no coordinates, since ancestors are read among many.
- With the cell coordinates indication off, a nameless cell speaks its role, where NVDA does not.

**Pending**: built with no recorded decision.

### Dialog text, which NVDA reads on entering a dialog

NVDA's `Dialog` class, chosen for an MSAA dialog, alert or property page, an `MsiDialogCloseClass` client and a UI Automation dialog, gives a dialog with no description of its own its text as its description, read when its speech asks for it: `getDialogText` over its children, descending into containers, keeping static text, links and read-only single-line edits, and skipping hidden and unavailable children, a grouping's description and a label for the next control (`NVDAObjects/behaviors.py` 89 to 194).

Verbatim, in the rewrite's Core, does as NVDA, reading the text in the focus's job before its commit, for the focus and each entered dialog, by the same rules (`features/announcement/dialog.rs`). Two differences:

- The children are those of the dialog's own API, so a child window NVDA reads through the other API can give other text.
- The text of an edit field is its value, not its window's text through NVDA's text info, until the text build reads one there (a `TODO(port)`).
- The walk reads at most 4,096 nodes and stops at an element it has already visited, so a dialog larger than that gives the text read up to the cap, where NVDA reads every child however many (`NVDAObjects/behaviors.py` 100 to 104) and has no such stop. The walk kinds' build resumes a paused walk for the whole text (`docs/design/typed-protocol.md`, section 10); the stop at a repeated element is a guard against a provider whose tree loops (`docs/design/security-model.md`, U2), which NVDA would walk until its recursion fails.

**Pending** (Claude, 2026-12-11; the cap and the repeat stop, Claude, 2026-12-12).

### Entered containers

NVDA speaks a dialog or group box entered on the way to the focus with its name, its role and, as its description, the dialog's text or the group's label text (`NVDAObjects/behaviors.py`, `Dialog`); it says nothing of an MSAA pane at a window's client place, a layout role; and it speaks a static text entered as an ancestor whose name is blank by its text.

Verbatim, in the rewrite's Core:

- An entered dialog says its name, its role and its text, as NVDA ("Dialog text, which NVDA reads on entering a dialog" above); an entered group box says its name, its role and its own description.
- An MSAA object of the pane role at a window's client place, in a window with a system menu, says its name, taken for the top-level client, as the role map merges client and pane.
- A static text entered as an ancestor whose name is blank says nothing; no capture shows a static text holding the focus.

**Pending** (Claude, 2026-12-10).

### The place and level of an MSAA item

NVDA says an MSAA item's place in its set and its level by the class it gives the item (`NVDAObjects/IAccessible/__init__.py` 2862 to 2886): a Win32 list view's item by its child id and `LVM_GETITEMCOUNT` (`NVDAObjects/IAccessible/sysListView32.py` 463 to 466), and a Win32 tree view's item by its `accValue` as its level and its siblings counted by `TVM_GETNEXTITEM` (`NVDAObjects/IAccessible/sysTreeView32.py` 189 to 214). So a desktop icon is "Recycle Bin 1 of 5", and a Win32 tree view's item says "level 2" first when its level changed. Verbatim reads the same, by the same classes and messages (`books/dev/src/reference/crates/verbatim-reader-rules-rewrite.md`).

Not ported, each a `TODO(port)` in the reader: IAccessible2's group position, until an object is read through IAccessible2; the encoded descriptions of the Qt class and the app modules that set them; and the child id with its parent's child count, which NVDA uses only for classes that allow it and for `guessObjectPositionInformationWhenUnavailable`, off by default and not in Verbatim's settings file (`NVDAObjects/IAccessible/__init__.py` 1782 to 1816).

### Keyboard shortcuts

NVDA spells each key of a shortcut it says, a single character as a character and a longer key as text, joining the keys and the shortcuts as it found them (`speech/shortcutKeys.py` 25 to 151): "Alt+n" is "Alt+" then the character "n". Verbatim splits it the same way, each one-character key a character segment, which the speech process says by its name in the character table and as itself otherwise.

### A single selected item on a focus

NVDA leaves out "selected" from a focused object that is selectable, focusable and selected when its selection container holds only that one selected item (`speech/speech.py` 797 to 816).

Verbatim, in the rewrite's Core, leaves out "selected" only where the role's own rule does, as for a list item, so a selected, selectable cell or other item whose role has no such rule says "selected" on its focus.

**Pending** (Claude, 2026-12-10).
