# Office: the second set and small applications

The extension interface's second set, each item used by at least one ported built-in or add-on, with the applications that need it: Visual Studio, Notepad++, Kindle, Adobe Digital Editions and the smaller modules that need window messages, the mouse or a text provider of their own.

Rules: [the extensions design](../design/extensions.md) and the boundary rules of [the security model](../design/security-model.md). Every addition to the extension interface is Dickson's, and so is any new kind of request or batch step. "Gap:" on an item names what it needs from the designs below.

Designs: the text provider hook, by which a module supplies a text range implementation that Core's caret, review and say-all use; browse documents supplied by a module; the second set's items, each with its consumers, as one list for Dickson.

Decided: Windows Mail, Lync with Skype for Business, and Lotus Notes are discontinued and out of scope; Winamp stays in scope.

## The work

### The extension interface's second set

- [ ] Acting in the module's own application, bounded by its application boundary and allowed only while the application holds attention: node actions (invoke, focus, select, expand or collapse, toggle, scroll, and named accessible actions); sending keys and inserting text, typed by Core so no extension holds an input-injection handle; prompts shown by Core; commands scoped to a node; silencing the focus moves a module's own command causes; synthetic nodes over the module's own window; the module's own top-level windows; toast notification actions performed by Core.
- [ ] Text and events: text ranges by unit with format fields, caret and selection; the text provider hook; caret-key declarations; typed-character events to `on-event`; a controller speech hook for the module's application; declared read-only window messages to the module's own application.
  - `on-text`, by which a module corrects a text after it is read: the small form of the text provider hook, which is then left for texts that no reader has. What it may do, and where never, is in [the extension system](../design/extensions.md), "What is built when". Its design is still to be approved by Dickson. First users: Visual Studio's line numbers, then Word's bullets and marks, LibreOffice's attributes and Kindle. Proposed (Claude, 2026-12-25), for that design to start from:
    - It is called once for each read that will be spoken or shown, after the rules and before any comparison with what was last spoken.
    - It is given the list to be spoken: stretches of the raw text, controls' starts and ends, and formatting. It may drop, replace, split or add a stretch, add or drop a control, and change a control's role, states and name.
    - Core checks the answer: stretches in order, inside the text, on character boundaries and not overlapping, and starts and ends balanced. One fault refuses the whole answer.
    - A failed or late answer leaves the list as it was, logged with the module's name, so the text is never held back.
    - Several modules run from the lowest layer up, each given the list as the one before left it.
    - Its own reads never run `on-text` again. The focus report marks what a module dropped or replaced, and a line can be read raw.
    - LibreOffice's needs the IAccessible2 reader to keep the attributes it does not understand, as names and values (`nvda/source/appModules/soffice.py:59` to 230).
  - The text provider hook also answers:
    - its place in words, for Report location; without this, the command says no place in Kindle, LibreOffice or PowerPoint's shapes (`nvda/source/appModules/kindle.py:269`, `nvda/source/appModules/soffice.py:435`, `nvda/source/appModules/powerpnt.py:849`);
    - its next or previous page, for say all and for the caret; without this, both stop at the end of a book's page (`nvda/source/appModules/kindle.py:49`, `nvda/source/appModules/digitaleditions.py:30`, `nvda/source/speech/sayAll.py:274`);
    - what the program gives for an empty range; without this, Visual Studio's line numbers are read as text (`nvda/source/appModules/devenv.py:98`).
- [ ] Output: packaged sounds, tone sequences with pan, a capped PCM lane, and saying all of a node's subtree.
  - A module can have a stretch of text announced as Verbatim would, and start say all from a place in a text; without this, page turns, slides, a message's text after Tab and Eclipse's documentation are not said (`nvda/source/appModules/kindle.py:56`, `nvda/source/appModules/outlook.py:699`, `nvda/source/appModules/powerpnt.py:1442`, `nvda/source/appModules/eclipse.py:63`).
  - A module's command can say that say all goes on after it; without this, say all ends at a page key (`nvda/source/appModules/kindle.py:117`).
- [ ] A timer with a minimum interval that fires only while the module's application holds attention.
- [ ] Clipboard reads beyond `clipboard-text`, and a clipboard-changed event from Windows' clipboard listener, never polled.
- [ ] The mouse beyond a click: its position and last move, and moving it.
- [ ] What NVDA's corrections need and no item above has: a module sends a key, then waits until a read differs, the time ends, a key is pressed or a focus arrives, and says which; and the control at a place on the screen, for Poedit's labels. The functions that wait for them are in `docs/porting/rules/hooks.tsv`.
- [ ] Global modules reading every application.
- [ ] Reading speech history, shown at install as receiving all the text Verbatim speaks.
- [ ] The commands Core keeps today that leave it once these items exist, as the `extensions` phase's audit decides.
- [ ] Licence activation for engines that need it, under the extension host's mechanisms.

Not built: a channel from components inside applications to extensions.

### Visual Studio

The module `devenv` (`nvda/source/appModules/devenv.py:1`, `nvda/source/appModules/devenv.py:43`, `nvda/source/appModules/devenv.py:58`); built-in, by the object-model bridge design.

- [ ] The module's version from Visual Studio itself, and its window types (`nvda/source/appModules/devenv.py:32`, 43).
- [ ] The WPF text view with line numbers taken out of its text (`nvda/source/appModules/devenv.py:97`, 134). Gap: the text provider hook.
- [ ] The text edit pane read through Visual Studio's object model, its value changes (`nvda/source/appModules/devenv.py:138`, 203, 229). With it ships the rule `old-editor-selection-keys`.
- [ ] The object browser's trees giving their focused item (`nvda/source/appModules/devenv.py:233`).
- [ ] Old editors (`VsTextEditPane`) when Visual Studio's object model does not answer: only then are they read through the display model, which waits for `display-model`. When it answers, NVDA takes `DisplayModelEditableText` off them and reads them as the text edit pane above (`nvda/source/appModules/devenv.py:58`, 66).

### Other applications with their own text

- [ ] Notepad++: its edit control, text through Scintilla's messages for 64-bit builds 8.3 and later with ranges past 2 GB (`nvda/source/appModules/notepadPlusPlus.py:1`, 22, 35, 52, 70, 71). Gap: the text provider hook and read-only window messages. Scintilla's rule that caret shows and hides are no caret event is ported with text.
- [ ] Kindle: a page view whose text is read with page positions, page turns and moves by page, the selection options (Control+C, Applications, Shift+F10), find refused with a message, focus on the table of contents during page turns ignored, its elements list, maths, and initial fix-ups (`nvda/source/appModules/kindle.py:1`, 34, 40, 56, 114, 119, 127, 255, 259, 263, 268, 393, 420, 431, 439, 440, 456). Gap: browse documents supplied by a module and the text provider hook; maths waits for `maths`. A table cell is found up from the position's object to the first with a table, stopping at the document root (`docs/design/typed-protocol.md`, sites 21 and 37; `nvda/source/appModules/kindle.py:77` to 80). Selecting goes by IAccessible2's own calls, and the options for a selection need the place on the screen of a position in the text (`nvda/source/appModules/kindle.py:355`, 127). Moving by paragraph is left out, since Kindle's text cannot make the move (`nvda/source/browseMode.py:2774`). Also in its text:
  - A formula's alternative text is left out when it has MathML, or it is read with the maths; and the page number is given as formatting, by the setting for pages (`nvda/source/appModules/kindle.py:285`).
  - Attributes of the text are spoken where they change: "highlight" and "no highlight", "12 highlighted" and "out of popular highlight" for what many readers marked, and a reader's own note as a comment; without this, a book's highlights and notes are never heard (`nvda/source/appModules/kindle.py:302`).
- [ ] Adobe Digital Editions: book content whose ranges expanded to a character are degenerate, read correctly (`nvda/source/appModules/digitaleditions.py:1`, 17, 23, 50, 51). Gap: the text provider hook.

### Modules needing the second set

- [ ] Winamp: its main window speaking shuffle and repeat (S, R) and never a change of track, whose name changes are dropped, as the rule `main-window-name-changes` says; the playlist editor speaking its items as they move, its file info, and initial fix-ups (`nvda/source/appModules/winamp.py:1`, 39, 60, 61, 65, 73, 74, 77, 89, 107, 136, 143, 155). Gap: read-only window messages to the application. Its keys need commands on one control. Whether the playlist speaks track names waits for Dickson ([the extension host](extension-host.md)).
- [ ] File Explorer's tool tips not spoken when their text equals the focused tray icon's name (`nvda/source/appModules/explorer.py:116`, `nvda/source/appModules/explorer.py:153`). Built-in in the File Explorer module. Gap: the mouse's position and last move.

## Verification

- The contract suite grows with every item of the second set: a test component per new import, its refusal outside the application boundary, its capability row.

## Exit

- Every item of the second set used by at least one ported built-in or add-on, each boundary rule with its test, and the call ledger showing no cost for a module that imports none of them.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
