# IAccessible2 and the injection helper

IAccessible2's reads beyond [the skeleton](../roadmap.md#skeleton)'s basic ones, and its ids, then the injection helper, out of process first and then in process, for Firefox and Chromium. The helper's design is written when this piece starts.

Rules: NVDA's behaviour in [IAccessible2](../nvda/ia2.md) and [process injection](../nvda/process-injection.md); [the security model](../design/security-model.md), X8.

Designs:

- IAccessible2 reads: interface acquisition from an event's `IAccessible`, proxy and stub marshalling from Rust, IAccessible2 roles and states preferred over MSAA's, and unique ids as identities.
- The injection helper: IAccessible2 call batching and document acceleration, its architecture matrix for x64, ARM64 and x86 applications, antivirus and signing. It is scheduled, not gated on a measurement. What it does for web pages is [ADR 0012](../../books/dev/src/reference/adr/0012-reading-web-pages.md)'s; where it goes, how it loads and its trust are [ADR 0013](../../books/dev/src/reference/adr/0013-the-helper-in-applications.md)'s.

- What the helper's design must settle before it is built, each as a row of the tables `REVIEW.md` asks for:
  - Its lifetime. Windows frees a hook's file when the process that set the hook ends, so a helper with a live timer or event hook would crash the browser when an outpost dies; NVDA pins its file and leaves by itself (`nvda/nvdaHelper/remote/injection.cpp:150`). How a restarted Verbatim reaches a browser that still holds one.
  - Cancelling. Commands sent while the browser's thread is stopped still run when it returns, and move the user's place unheard, unless the helper drops the cancelled ones first.
  - The order of a focus event, which comes through the listener, and the helper's answers, which come through the outpost.
  - What a reader may keep: [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md) says nothing between requests, and the place on a page is held in the helper. Where the place remembered for a page's address lives, once the page has gone.
  - Which window, process and outpost serve WebView2 and Electron, whose page can belong to another process than the window in front.
  - A command to the helper: a waiting request of Core's, a new kind, so that a stopped browser holds no thread of the outpost.
  - Recording and replaying what is read inside the browser.
  - How the helper checks that Chromium recognised it, and what happens when it did not, or when the helper leaves and loads again ([ADR 0013](../../books/dev/src/reference/adr/0013-the-helper-in-applications.md)).
  - The version check of X8, which cannot use the file's own version while the file has NVDA's name, and an update while a browser holds the file.
  - Where IAccessible2 is not registered. In a process that Windows can suspend, such as Search and other Store applications, registering it deadlocks; in an app container it damages memory and can crash the program, Adobe Reader among them (`nvda/nvdaHelper/remote/IA2Support.cpp:158` and 164).
  - Faults of the browsers. Without these a page is not read, loses a part, or takes the browser down:
    - Work is posted to the window's thread and never run by `SendMessage`. From there Firefox cannot call its other processes, and its pages are not read (`nvda/nvdaHelper/remote/inProcess.cpp:172`).
    - A Chromium object is released on the thread that got it, as the page closes; otherwise the browser crashes (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:1500`).
    - A relation's name is passed as a `BSTR`; otherwise 32-bit Firefox crashes (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:73`).
    - A node that was moved in the page is read afresh and never reused; otherwise a whole column can be missing until the page is refreshed (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:1474`).
    - What is held of a dead page is dropped before its ids are used again. A closed tab's ids can belong to another page, which is then read broken (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:1389` and 1464).

Waiting for Dickson:

- Whether the helper's code runs in Verbatim's own process, for composed text in its dialogs.
- Asking the browser makers to recognise Verbatim.
- Each new batch step for IAccessible2.

## The work

### Browse mode's own work

- [ ] Firefox and Chromium (Edge, Chrome) read through IAccessible2 as the primary source, with a UI Automation comparison where relevant.
- [ ] IAccessible2 unique ids as identities for objects named by events.
- [ ] One table in the API matrix for the mapping of ARIA and HTML to Core's roles, states and properties, in Chrome and in Firefox, its first rows built with [the skeleton](../roadmap.md#skeleton)'s common reads; each later role or attribute adds its row.
  - Each row holds its HTML and every fact expected, and the pages are generated from the rows. A failure prints the browser's raw role, states and attributes beside Verbatim's facts, which tells a browser's fault from Verbatim's.
  - The rows start from the web platform tests' `core-aam/aamtests` and `html-aam/aamtests`, copied with their BSD notice. Most of their IAccessible2 expectations are comments no test has run, so each is checked by hand.
  - What to cover comes from the ARIA specification's roles read beside NVDA's (`nvda/source/aria.py`, `nvda/source/IAccessibleHandler/__init__.py`, `nvda/source/virtualBuffers/gecko_ia2.py`, `nvda/source/NVDAObjects/IAccessible/ia2Web.py`). A row where NVDA maps something differently from ARIA cites NVDA's line.
- [ ] A `msedgewebview2` process named by the program that started it, as NVDA names it (`nvda/source/appModules/msedgewebview2.py:14`), so that the rules and settings of a program reach the web pages it shows (Dickson, 2026-12-30). It is one more case of `app_name` (`crates/deterministic/verbatim-reader-rules/src/answers/windows.rs`), and needs a Windows call for a process's parent.
- [ ] Start menu search results, a Chromium (WebView2) document inside the search host that NVDA reads through IAccessible2 (`nvda/source/appModules/searchui.py`, `StartChromiumObj`): a scenario types a query and arrows through the results, as NVDA's capture of 2026-10-06 says them ("Notepad, App, Press right to view options 1 of 5" after the first letter, each result with its position as the arrows move). Its three rules are written (`results-` in `docs/porting/rules/apps-m-to-z.rules.toml`) and ship with the name above; Core reaches the window of Start above the page already.
- [ ] Before the helper is built, a trial of loading it into everyday programs: Office, a WebView2 host, Electron programs with Visual Studio Code first among them (Dickson, 2026-12-25), Thunderbird, Store applications, 32-bit programs, a game that guards against foreign code, and a program beside NVDA. Whether each loads it, what loading costs, and whether the program still works and closes cleanly.
- [ ] The injection helper in its two stages, out-of-process then in-process, with its architecture matrix and signing.
- [ ] Events from a windowless embedded Chromium document accepted when the keyboard focus is on its Chrome embedding window, as NVDA's acceptance rule does (`nvda/source/eventHandler.py:567`).
- [ ] Chromium documents read through IAccessible2 rather than UI Automation when the injection helper can be loaded, as NVDA's window choice does (`nvda/source/UIAHandler/__init__.py:1321`). A Chromium that runs in another logon session, and HP Sure Click's `brchrome`, whose pages are in virtual machines, cannot be reached through IAccessible2 and are read through UI Automation, unless the user's setting forbids it; without this, their pages say nothing (`nvda/source/UIAHandler/__init__.py:1319` to 1339).
- [ ] The helper loaded into every application the user goes to, handed its channel, version-checked and treated as hostile ([ADR 0013](../../books/dev/src/reference/adr/0013-the-helper-in-applications.md); [security model](../design/security-model.md), X8), tested with a mismatched helper and malformed messages. The window already in front as Verbatim starts is entered too, with no event to tell of it. NVDA leaves this out, so a page already open has no browse mode until the user leaves it and comes back (`nvda/source/virtualBuffers/__init__.py:534`, issue 5758): do not copy.

### IAccessible2, Firefox and Chromium

- [ ] **`event_treeInterceptor_gainFocus` on `CompoundDocument`**: the browse mode document gains the focus. `nvda/source/compoundDocuments.py:535`.
- [ ] **`event_caret` on `CompoundDocument`**: the caret moved. `nvda/source/compoundDocuments.py:550`.
- [ ] **`event_gainFocus` on `CompoundDocument`**: what is said and done when it gains the focus. `nvda/source/compoundDocuments.py:560`.
- [ ] **`event_focusEntered` on `CompoundDocument`**: the focus entered it. `nvda/source/compoundDocuments.py:566`.
- [ ] **`event_stateChange` on `CompoundDocument`**: a state changed. `nvda/source/compoundDocuments.py:569`.
- [ ] **`event_selection` on `CompoundDocument`**: the selection changed. `nvda/source/compoundDocuments.py:572`.
- [ ] **`event_selectionAdd` on `CompoundDocument`**: an item was added to the selection. `nvda/source/compoundDocuments.py:575`.
- [ ] **`event_selectionRemove` on `CompoundDocument`**: an item was removed from the selection. `nvda/source/compoundDocuments.py:578`.
- [ ] **`event_IA2AttributeChange` on `IAccessible`**: an IAccessible2 object attribute changed. `nvda/source/NVDAObjects/IAccessible/__init__.py:1459`.
- [ ] **`event_IA2AttributeChange` on `Ia2Web`**: an IAccessible2 object attribute changed. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:236`.
- [ ] **`event_loseFocus` on `Editor`**: what is done when it loses the focus. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:324`.
- [ ] **`event_stateChange` on `Gecko_ia2`**: a state changed. `nvda/source/virtualBuffers/gecko_ia2.py:577`.
- [ ] **`event_scrollingStart` on `Gecko_ia2`**: the page scrolled to a target, such as a same-page link. `nvda/source/virtualBuffers/gecko_ia2.py:582`.
- [ ] **Event source `documentLoadComplete`**: IA2.IA2_EVENT_DOCUMENT_LOAD_COMPLETE raises event_documentLoadComplete. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:60`.
- [ ] **Event source `IA2AttributeChange`**: IA2.IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED raises event_IA2AttributeChange. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:61`.
- [ ] **Event source `pageChange`**: IA2.IA2_EVENT_PAGE_CHANGED raises event_pageChange. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:62`.
- [ ] **`ChromeVBuf | super().treeInterceptorClass` in `chromium`** `nvda/source/NVDAObjects/IAccessible/chromium.py:99`, `nvda/source/NVDAObjects/IAccessible/chromium.py:98`.
- [ ] **`super().treeInterceptorClass | virtualBuffers.gecko_ia2.Gecko_ia2` in `mozilla`** `nvda/source/NVDAObjects/IAccessible/mozilla.py:190`, `nvda/source/NVDAObjects/IAccessible/mozilla.py:172`.
- [ ] **`ChromeVBufTextInfo` in `chromium`**: a kind of GeckoVBufTextInfo. `nvda/source/NVDAObjects/IAccessible/chromium.py:43`.
- [ ] **`ChromeVBuf` in `chromium`**: a kind of GeckoVBuf. `nvda/source/NVDAObjects/IAccessible/chromium.py:79`.
- [ ] **`ComboboxListItem` in `chromium`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/chromium.py:122`.
- [ ] **`ToggleButton` in `chromium`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/chromium.py:134`.
- [ ] **`PresentationalList` in `chromium`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/chromium.py:142`.
- [ ] **`Figure` in `chromium`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/chromium.py:158`.
- [ ] **`EditorTextInfo` in `chromium`**: a kind of ia2Web.MozillaCompoundTextInfo. `nvda/source/NVDAObjects/IAccessible/chromium.py:163`. The text at the caret's own offset is never asked: in large files in Visual Studio Code it is very slow (`nvda/source/NVDAObjects/IAccessible/chromium.py:171`). Nor can Chromium tell the end of a wrapped line from the start of the next, so it is not asked, and at the end of a wrapped line the next line is read, as in NVDA (`nvda/source/NVDAObjects/IAccessible/chromium.py:166`).
- [ ] **`Editor` in `chromium`**: a kind of ia2Web.Editor. `nvda/source/NVDAObjects/IAccessible/chromium.py:176`.
- [ ] **`MozillaCompoundTextInfo` in `ia2TextMozilla`**: a kind of CompoundTextInfo. `nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:45`. For every program, a button that cannot be edited inside a text that can has its name as its text, since the caret cannot enter it. Without this, the addresses in the To field of Outlook on the web and of the new Outlook are only "button" (`nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:57`). At the end of a wrapped line the caret has the offset of the next line's start, and NVDA asks Firefox for the character at the caret itself to tell the two apart: an empty answer means the end of the line. The line, the word and the sentence are then those of the offset before, the character is none, and this place comes before the start of the next line in a comparison. Without this, End reads the next line and its first letter (`nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:70`, 101, 452, 593 and 782, issue 3156). A unit that Firefox answers with no length is taken as one offset; without this, reading or moving stands still there (`nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:482`).
- [ ] **`IA2WebAnnotationTarget` in `ia2Web`**: a kind of AnnotationTarget. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:42`.
- [ ] **`IA2WebAnnotation` in `ia2Web`**: a kind of AnnotationOrigin. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:59`.
- [ ] **`Ia2Web` in `ia2Web`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:108`.
- [ ] **`Document` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:257`.
- [ ] **`Application` in `ia2Web`**: a kind of Document. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:264`.
- [ ] **`BlockQuote` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:268`.
- [ ] **`Treegrid` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:272`.
- [ ] **`Article` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:276`.
- [ ] **`Region` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:280`.
- [ ] **`Figure` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:284`.
- [ ] **`Editor` in `ia2Web`**: a kind of Ia2Web, DocumentWithTableNavigation. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:288`. Traversal: typed-protocol site 21.
- [ ] **`EditorChunk` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:332`.
- [ ] **`Math` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:336`. Traversal: typed-protocol site 27. The formula comes from Chromium's `math` attribute without the HTML comments that Chromium leaves in it; failing that, from the page's `data-mathml` attribute or the element's own inner HTML; failing that, from the one `math` element that a `role="math"` element holds. Without these, some formulas are not read (`nvda/source/NVDAObjects/IAccessible/ia2Web.py:387`).
- [ ] **`Switch` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:458`.
- [ ] **`MozAnnotationTarget` in `mozilla`**: a kind of AnnotationTarget. `nvda/source/NVDAObjects/IAccessible/mozilla.py:26`.
- [ ] **`MozAnnotation` in `mozilla`**: a kind of AnnotationOrigin. `nvda/source/NVDAObjects/IAccessible/mozilla.py:58`. Firefox has no `details-roles` attribute, so NVDA asks each object for its details relations and takes the roles from their targets; without this, "has details", as for a comment, is never said in Firefox (`nvda/source/NVDAObjects/IAccessible/mozilla.py:65` and 82).
- [ ] **`Mozilla` in `mozilla`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/mozilla.py:93`. Traversal: typed-protocol site 26. MSAA's marqueed state is read as checkable, as Firefox uses it; without this, "not checked" can be missing on a list or tree item. Try it first, since IAccessible2 has a checkable state of its own, which NVDA reads too (`nvda/source/NVDAObjects/IAccessible/mozilla.py:96`, `nvda/source/IAccessibleHandler/__init__.py:248`).
- [ ] **`EmbeddedObject` in `mozilla`**: a kind of Mozilla. `nvda/source/NVDAObjects/IAccessible/mozilla.py:198`.
- [ ] **`GeckoPluginWindowRoot` in `mozilla`**: a kind of WindowRoot. `nvda/source/NVDAObjects/IAccessible/mozilla.py:208`.
- [ ] **`TextLeaf` in `mozilla`**: a kind of Mozilla. `nvda/source/NVDAObjects/IAccessible/mozilla.py:236`.
- [ ] **`Gecko_ia2_TextInfo` in `gecko_ia2`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/gecko_ia2.py:47`.
- [ ] **`Gecko_ia2` in `gecko_ia2`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/gecko_ia2.py:281`. A page in the background is never asked whether it still lives, since a browser that hangs would then freeze every focus change (`nvda/source/virtualBuffers/gecko_ia2.py:325`).
- [ ] **`_Ia2Selection` in `gecko_ia2`** `nvda/source/virtualBuffers/gecko_ia2.py:801`.
- [ ] Event `caret` from WinEvents: IA2_EVENT_TEXT_CARET_MOVED raises `event_caret`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:59`. Legacy: "Caret keys".
- [ ] Class `IA2TextTextInfo`: text read through IAccessible2's text interface. `nvda/source/NVDAObjects/IAccessible/__init__.py:233`. A character's rectangle with no width and no height, as Gecko and Chromium can answer, counts as no place; without this, the highlight and the mouse go to a corner of the screen or of the control (`nvda/source/NVDAObjects/IAccessible/__init__.py:256`). A selection of nothing is set by moving the caret, since Chrome otherwise selects a whole table cell (`nvda/source/NVDAObjects/IAccessible/__init__.py:347`). A character of two UTF-16 units is widened to both, since Gecko and Chromium answer one of them; without this, half an emoji is read (`nvda/source/NVDAObjects/IAccessible/__init__.py:396`, issue 8953). A word that does not hold the offset asked for is replaced by the one offset; without this, moving by word reads a wrong word or stands still (`nvda/source/NVDAObjects/IAccessible/__init__.py:412`). Its text with controls and formatting is answered as [the one list that UI Automation's is](../../books/dev/src/explanation/design/text-with-formatting.md): `FormattedTextNodeRef` gains the variant `Ia2`, and the step's lists of IAccessible2 and MSAA properties are filled for such a text alone, `attributes` among them, so no other text's request changes. A property of the set that an interface cannot read is not asked of it. It ports `_getText` and `_iterRecursiveText` (`nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:356` and 302), going into each embedded object character; a picture there is a `StandIn`. A run whose attributes cannot be read has that failure as its formatting. The source works out an offset in a chunk that joins several objects itself. An object with no unique id has no identity.
- [ ] Event acceptance's rule for Chromium's windowless pages (`shouldAcceptEvent`, `nvda/source/eventHandler.py` 481 to 599), which needs a design. The rest is built in `machinery/commands_and_events/acceptance.rs`.
- [ ] An empty web field's placeholder spoken before "blank" (`nvda/source/NVDAObjects/IAccessible/ia2Web.py:183`; [focus announcement](../parity/focus-announcement.md), "Focus announcement content and property order").
- [ ] An IAccessible2 cell's row, column, spans, headers and table: NVDA asks them of `IAccessibleTableCell`, or of the parent's `IAccessibleTable` where a cell has none (`nvda/source/NVDAObjects/IAccessible/__init__.py:1463` to 1656), and its table's unique id (1738); an MSAA cell has none. Such a table's count of selected cells leaves "selected" out of its only selected cell (1656, 1688). They are spoken by "Table cells" of [the focus phase](focus.md).
- [ ] Typed characters echoed from the application's typed-character event, as NVDA does, rather than from the hook, so a letter typed within about 40 ms of Tab is echoed. It replaces who sends the echo's one input to Core, which [the keys phase](keys.md) builds from the keyboard hook.

### Corrections to the NVDA documents

- [ ] [Process injection](../nvda/process-injection.md), lines 52 to 53: the helper registers one in-context hook for every event of the process (`nvda/nvdaHelper/remote/injection.cpp:159`), features registering callbacks in a table (`nvda/nvdaHelper/remote/inProcess.cpp:78`).
- [ ] Process injection, lines 54 to 56: the IAccessible2 proxies are registered unconditionally on each UI thread at its first focus or foreground event, except in suspendable and AppContainer processes (`nvda/nvdaHelper/remote/IA2Support.cpp:98`, `nvda/nvdaHelper/remote/IA2Support.cpp:147`).
- [ ] Process injection, lines 108 to 109: injection does cross into an AppContainer; the helper loads there and only then skips the IAccessible2 proxies (`nvda/nvdaHelper/remote/IA2Support.cpp:130`, `nvda/nvdaHelper/remote/IA2Support.cpp:164`).
- [ ] [IAccessible2](../nvda/ia2.md), lines 59 to 62: the in-process hook's events are misdescribed.

## Verification

- Matrix cells: the IAccessible2 column for every batch step, read, event and action (text, hypertext, relations, attributes, unique ids); Firefox and Chrome focus and caret scenarios. Edge and a WebView2 host have matrix cells alone ([the testing standard](../../books/dev/src/reference/testing.md#web-pages)).
- Firefox sends no event when a page's text arrives after its children, so what a test waits for is settled with these reads. In six plain runs, no text or name came after the last element had its `display` attribute.

## Exit

- Firefox's and Chrome's focus and caret are read through IAccessible2 with the helper loaded.

## Progress

Out of scope: 0 rows.
