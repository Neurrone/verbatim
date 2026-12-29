# Java Access Bridge

The Java Access Bridge is a reader of its own: Verbatim reads Swing and other Java applications through the 64-bit bridge's C interface and its event callbacks, mapped into the same model as UI Automation and MSAA. It unblocks the javaw and Eclipse application modules in the extension host.

NVDA's behaviour is described in [Java Access Bridge](../nvda/java-access-bridge.md).

## Rules that apply

- [The state plan](../porting/state.md): the planned records this phase builds (the Java reader's reducer, not yet shaped); a record the plan lacks is shaped there first.

## Designs needed before building

- The Java reader design. It must decide:
  - the `verbatim-jab` client over `WindowsAccessBridge-64` and its event callbacks, running on outpost threads like the other readers, mapped into the normalized model behind the same arbitration;
  - how a Java window is recognised and entered (`nvda/source/JABHandler.py:1162`, the `JavaVMRoot` class) and how the listener and the outpost share that;
  - the bridge's text, table and relation reads as batch steps, and its key bindings read for shortcuts.
- Waiting for Dickson:
  - every new batch step the bridge needs;
  - which threads run the bridge's callbacks, if the design departs from the outposts' threads.

## NVDA's items

Every row of the port list in this phase (15 rows), one item per behaviour, with key bindings grouped onto their command. Each item's placement, Core or a built-in extension, is in the port list's rulings.

### Java Access Bridge events

- [ ] Event `gainFocus` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:983`. A changed descendant is a focus only if the object that reports it has the focus; without this, a tree elsewhere in the window is announced while you type (`nvda/source/JABHandler.py:1006`).
- [ ] Event `nameChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1034`.
- [ ] Event `descriptionChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1061`.
- [ ] Event `valueChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1088`.
- [ ] Event `stateChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1109`. A tab, a menu or a menu item that becomes "selected" is a focus; without this, moving between them says nothing in programs that send no focus event (`nvda/source/JABHandler.py:1115`).
- [ ] Event `caret` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1147`.
- [ ] Event `enterJavaWindow` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1162`.

### Java objects and the application module

- [ ] A Java object's editable state counted for typed-character echo "only in edit controls" (`nvda/source/NVDAObjects/JAB/__init__.py:100`, `nvda/source/speech/speech.py:1438`).
- [ ] Event `gainFocus` handled by `JAB` in `NVDAObjects`. `nvda/source/NVDAObjects/JAB/__init__.py:689`.
- [ ] Class `__init__.JavaVMRoot` (bases: IAccessible; selected by: (self.event_objectID == winUser.OBJID_CLIENT and JABHandler.isJavaWindow(self.windowHandle)) [NVDAObjects/I). `nvda/source/NVDAObjects/IAccessible/__init__.py:2354`.
- [ ] Class `__init__.JABTextInfo` (bases: textInfos.offsets.OffsetsTextInfo). `nvda/source/NVDAObjects/JAB/__init__.py:128`. The bridge fills at most 10,239 characters, so a longer text is read in pieces; without this, the reader crashes when a large text is selected (`nvda/source/JABHandler.py:707`). A caret past the count of characters counts as none, since OpenOffice can give one; without this, its text is read at a place that is not there (`nvda/source/NVDAObjects/JAB/__init__.py:149`). At the place after the last character the bridge gives a line's end as -1, so the line of the character before is asked for; without this, the last line of a field is not read with the caret at its end (`nvda/source/NVDAObjects/JAB/__init__.py:186`, issue 1892). The font family is reported too, for which `Format` (`crates/deterministic/verbatim-model/src/format.rs`) has no field yet.
- [ ] Class `__init__.JAB` (bases: Window; selected by: always [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). `nvda/source/NVDAObjects/JAB/__init__.py:234`. Its relations and position (`docs/design/typed-protocol.md`, sections A5 and site 22; `nvda/source/NVDAObjects/JAB/__init__.py:466` to 497, 507 to 545): parent from the context, siblings by `indexInParent` against the parent's `childrenCount`, and a list, tree or tab item's position from the same index and count. A label, a panel or an object of no known role is named by its parent's: a list item, a tree item or a table cell; without this, the items of a list, tree or table are called labels or panels (`nvda/source/NVDAObjects/JAB/__init__.py:391`). An object that cannot be expanded is not "collapsed", as the bridge says of a tree item without children (`nvda/source/NVDAObjects/JAB/__init__.py:426`). A name or a description that begins with `<html>` loses its tags, with one space where two words would join; without this, a Swing button says "<html><b>Save</b>" (`nvda/source/NVDAObjects/JAB/__init__.py:108`, 123, 382 and 448). The text that the bridge gives for a button, a menu, a menu item or a list item is not used; without this, the object is read as a text beside its name (`nvda/source/NVDAObjects/JAB/__init__.py:339`). A checked toggle button is "pressed". Read-only, invisible, off the screen and unavailable are each told by a word that is absent ("editable", for an object with text, "visible", "showing", "enabled"); without this, a disabled button is said as one that works (`nvda/source/NVDAObjects/JAB/__init__.py:409` to 429). The value of a check box, a radio button, a toggle button, a button, a menu or a menu item is left out, and so is that of an object with text; without this, "1" or "0" follows "check box checked" (`nvda/source/NVDAObjects/JAB/__init__.py:432`). The `memberOf` relation gives the place before the parent's children do, and a tree item's level is its depth below the tree; without these, a radio button has no "1 of 3" and a tree item no level (`nvda/source/NVDAObjects/JAB/__init__.py:466` to 486).
- [ ] Class `__init__.ComboBox` (bases: JAB; selected by: (role == 'combo box') [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). `nvda/source/NVDAObjects/JAB/__init__.py:700`. Whether it is open is told by its popup menu, and its value by its active descendant; without this, neither is said (`nvda/source/NVDAObjects/JAB/__init__.py:703` and 720). The focus of a list inside a combo box is not said; without this, "list" comes between the combo box and its item (`nvda/source/NVDAObjects/JAB/__init__.py:629`).
- [ ] Class `__init__.Table` (bases: JAB; selected by: (role == 'table') [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). `nvda/source/NVDAObjects/JAB/__init__.py:729`.
- [ ] Class `__init__.TableCell` (bases: JAB; selected by: (self._hasTableParent()) [NVDAObjects/JAB/__init__.py:235 findOverlayClasses] ; _staticMap[('QWidget', oleacc.ROLE_). `nvda/source/NVDAObjects/JAB/__init__.py:748`.
- [ ] App module `javaw` (executables: javaw). `nvda/source/appModules/javaw.py:1`. A Java program is named by the launcher that started it, or else by its main class or jar file, in the one resolver that names a process; without this, every Java program is "javaw", and no profile, rule or extension can be for one of them (`nvda/source/appModules/javaw.py:35`).

### NVDA mechanisms behind the items

- [ ] Bridge functions loaded and fixed up, with queued releases of bridge contexts. `nvda/source/JABHandler.py:337`, `nvda/source/JABHandler.py:551`.
- [ ] A bridge context's window handle found for arbitration with the other readers. `nvda/source/JABHandler.py:595`. An event that carries no window is tied to the last window known for its Java machine, and dropped when there is none (`nvda/source/JABHandler.py:606`, `nvda/source/JABHandler.py:1111`).
- [ ] The bridge's key bindings. The marks for a function key and a control code are no modifiers: the key they stand for is named; without this, function keys are missing from a menu item's shortcut (`nvda/source/JABHandler.py:1283`). A key with no modifier is Alt with that key, except on a menu item, and a binding with Meta, AltGr or a mouse button is left out; without this, a button's shortcut is "s" in place of "Alt+s" (`nvda/source/NVDAObjects/JAB/__init__.py:355`).

## Verbatim's own work

- [ ] A small Java Swing fixture application, the matrix's Java bridge target and a recording source.

## Verification

- Recordings: the Swing fixture's focus, text editing, a table and a combo box; and a mainstream Java application.
- Matrix cells: the Java bridge column, every batch step, read, event and action supported, planned or not applicable.
- Live end-to-end: a current Java IDE or a LibreOffice-adjacent Java application.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA reference runs are retired.
- A mainstream Swing application is readable and navigable end to end.

## Progress

Verbatim's own: 0 of 1 done.

Out of scope: 0 rows.
