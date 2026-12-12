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

- [ ] Event `gainFocus` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:983`.
- [ ] Event `nameChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1034`.
- [ ] Event `descriptionChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1061`.
- [ ] Event `valueChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1088`.
- [ ] Event `stateChange` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1109`.
- [ ] Event `caret` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1147`.
- [ ] Event `enterJavaWindow` handled by `<module>` in `JABHandler`. `nvda/source/JABHandler.py:1162`.

### Java objects and the application module

- [ ] A Java object's editable state counted for typed-character echo "only in edit controls" (`nvda/source/NVDAObjects/JAB/__init__.py:100`, `nvda/source/speech/speech.py:1438`).
- [ ] Event `gainFocus` handled by `JAB` in `NVDAObjects`. `nvda/source/NVDAObjects/JAB/__init__.py:689`.
- [ ] Class `__init__.JavaVMRoot` (bases: IAccessible; selected by: (self.event_objectID == winUser.OBJID_CLIENT and JABHandler.isJavaWindow(self.windowHandle)) [NVDAObjects/I). `nvda/source/NVDAObjects/IAccessible/__init__.py:2354`.
- [ ] Class `__init__.JABTextInfo` (bases: textInfos.offsets.OffsetsTextInfo). `nvda/source/NVDAObjects/JAB/__init__.py:128`.
- [ ] Class `__init__.JAB` (bases: Window; selected by: always [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). `nvda/source/NVDAObjects/JAB/__init__.py:234`. Its relations and position (`docs/design/typed-protocol.md`, sections A5 and site 22; `nvda/source/NVDAObjects/JAB/__init__.py:466` to 497, 507 to 545): parent from the context, siblings by `indexInParent` against the parent's `childrenCount`, and a list, tree or tab item's position from the same index and count.
- [ ] Class `__init__.ComboBox` (bases: JAB; selected by: (role == 'combo box') [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). `nvda/source/NVDAObjects/JAB/__init__.py:700`.
- [ ] Class `__init__.Table` (bases: JAB; selected by: (role == 'table') [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). `nvda/source/NVDAObjects/JAB/__init__.py:729`.
- [ ] Class `__init__.TableCell` (bases: JAB; selected by: (self._hasTableParent()) [NVDAObjects/JAB/__init__.py:235 findOverlayClasses] ; _staticMap[('QWidget', oleacc.ROLE_). `nvda/source/NVDAObjects/JAB/__init__.py:748`.
- [ ] App module `javaw` (executables: javaw). `nvda/source/appModules/javaw.py:1`.

### NVDA mechanisms behind the items

- [ ] Bridge functions loaded and fixed up, with queued releases of bridge contexts. `nvda/source/JABHandler.py:337`, `nvda/source/JABHandler.py:551`.
- [ ] A bridge context's window handle found for arbitration with the other readers. `nvda/source/JABHandler.py:595`.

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

Parity: 0 of 18 NVDA items in scope done.

Verbatim's own: 0 of 1 done.

Out of scope: 0 rows.
