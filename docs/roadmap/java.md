# Java Access Bridge

The Java Access Bridge is a reader of its own: Verbatim reads Swing and other Java applications through the 64-bit bridge's C interface and its event callbacks, mapped into the same model as UI Automation and MSAA. It unblocks the javaw and Eclipse application modules in the extensions phase.

NVDA's behaviour is described in [Java Access Bridge](../nvda/java-access-bridge.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the Java reader's reducer, not yet shaped); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The Java reader design. It must decide:
  - the `verbatim-jab` client over `WindowsAccessBridge-64` and its event callbacks, running on outpost threads like the other readers, mapped into the normalized model behind the same arbitration;
  - how a Java window is recognised and entered (`nvda/source/JABHandler.py:1162`, the `JavaVMRoot` class) and how the listener and the outpost share that;
  - the bridge's text, table and relation reads as batch steps, and its key bindings read for shortcuts.
- Waiting for Dickson:
  - every new batch step the bridge needs;
  - which threads run the bridge's callbacks, if the design departs from the outposts' threads.

## NVDA's items

Every row of the port list in this phase (15 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Java Access Bridge events

- [ ] Event `gainFocus` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:983`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.
- [ ] Event `nameChange` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:1034`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.
- [ ] Event `descriptionChange` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:1061`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.
- [ ] Event `valueChange` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:1088`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.
- [ ] Event `stateChange` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:1109`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.
- [ ] Event `caret` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:1147`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.
- [ ] Event `enterJavaWindow` handled by `<module>` in `JABHandler`. NVDA: `nvda/source/JABHandler.py:1162`. Disposition: Core; Java Access Bridge events. Verbatim: not yet.

### Java objects and the application module

- [ ] A Java object's editable state counted for typed-character echo "only in edit controls" (`nvda/source/NVDAObjects/JAB/__init__.py:100`, `nvda/source/speech/speech.py:1438`).
- [ ] Event `gainFocus` handled by `JAB` in `NVDAObjects`. NVDA: `nvda/source/NVDAObjects/JAB/__init__.py:689`. Disposition: Core; Java Access Bridge backend. Verbatim: not yet.
- [ ] Class `__init__.JavaVMRoot` (bases: IAccessible; selected by: (self.event_objectID == winUser.OBJID_CLIENT and JABHandler.isJavaWindow(self.windowHandle)) [NVDAObjects/I). NVDA: `nvda/source/NVDAObjects/IAccessible/__init__.py:2354`. Disposition: Core; Java window root. Verbatim: not yet.
- [ ] Class `__init__.JABTextInfo` (bases: textInfos.offsets.OffsetsTextInfo). NVDA: `nvda/source/NVDAObjects/JAB/__init__.py:128`. Disposition: Core; Java Access Bridge backend. Verbatim: not yet.
- [ ] Class `__init__.JAB` (bases: Window; selected by: always [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). NVDA: `nvda/source/NVDAObjects/JAB/__init__.py:234`. Disposition: Core; Java Access Bridge backend. Verbatim: not yet. Its relations and position (`docs/design/traversal.md` (planned), sections A5 and site 22; `nvda/source/NVDAObjects/JAB/__init__.py:466` to 497, 507 to 545): parent from the context, siblings by `indexInParent` against the parent's `childrenCount`, and a list, tree or tab item's position from the same index and count.
- [ ] Class `__init__.ComboBox` (bases: JAB; selected by: (role == 'combo box') [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). NVDA: `nvda/source/NVDAObjects/JAB/__init__.py:700`. Disposition: Core; Java Access Bridge backend. Verbatim: not yet.
- [ ] Class `__init__.Table` (bases: JAB; selected by: (role == 'table') [NVDAObjects/JAB/__init__.py:235 findOverlayClasses]). NVDA: `nvda/source/NVDAObjects/JAB/__init__.py:729`. Disposition: Core; Java Access Bridge backend. Verbatim: not yet.
- [ ] Class `__init__.TableCell` (bases: JAB; selected by: (self._hasTableParent()) [NVDAObjects/JAB/__init__.py:235 findOverlayClasses] ; _staticMap[('QWidget', oleacc.ROLE_). NVDA: `nvda/source/NVDAObjects/JAB/__init__.py:748`. Disposition: Core; Java Access Bridge backend. Verbatim: not yet.
- [ ] App module `javaw` (executables: javaw). NVDA: `nvda/source/appModules/javaw.py:1`. Disposition: Core; names Java applications for the extension host, which extensions build on. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] Bridge functions loaded and fixed up, with queued releases of bridge contexts. NVDA: `nvda/source/JABHandler.py:337`, `nvda/source/JABHandler.py:551`. Disposition: port to the Java bridge reader. Verbatim: not yet.
- [ ] A bridge context's window handle found for arbitration with the other readers. NVDA: `nvda/source/JABHandler.py:595`. Disposition: port to the Java bridge reader. Verbatim: not yet.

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

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
