# Phase: browse

Browse mode over web documents and every other document NVDA reads in browse mode: quick navigation, the elements list, find, table navigation, switching between browse and focus modes, and the browseable message. It brings IAccessible2 and the in-process injection helper for Firefox and Chromium, UI Automation support for browsers, MSAA live-region events, MSHTML in HTML Help and other hosts, the EdgeHTML check, wxWidgets web views, Adobe Acrobat, and the application modules that sit over web documents.

It depends on the skeleton and product phases (Core's queue, focus, the batch of steps, the speech pipeline), on the text interface's design (design.md, "Open"), and on the extensions phase for the built-in extensions it adds (Acrobat, wxWidgets web views, the application modules). Configurability's document formatting toggles read the formatting this phase reports.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the browse document in `Application`, table navigation's expectation and the injection helper's slot); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): ["Core's state"](../design/rewrite/design.md#cores-state) (a browse document is a record), ["What Core may ask"](../design/rewrite/design.md#what-core-may-ask), ["Verification, end to end"](../design/rewrite/design.md#verification-end-to-end), ["What lives in Core and what in extensions"](../design/rewrite/design.md#what-lives-in-core-and-what-in-extensions), ["Functionality in scope"](../design/rewrite/design.md#functionality-in-scope), ["How the port is run"](../design/rewrite/design.md#how-the-port-is-run) and ["The browse phase"](../design/rewrite/design.md#the-browse-phase-the-in-process-helper-and-browse-mode).
- [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md): ["How Core asks the readers"](../../books/dev/src/reference/adr/0007-the-rewrite.md#how-core-asks-the-readers), ["Where state lives"](../../books/dev/src/reference/adr/0007-the-rewrite.md#where-state-lives), ["What lives in Core and what in extensions"](../../books/dev/src/reference/adr/0007-the-rewrite.md#what-lives-in-core-and-what-in-extensions), ["How the source is organized"](../../books/dev/src/reference/adr/0007-the-rewrite.md#how-the-source-is-organized) and ["Verification"](../../books/dev/src/reference/adr/0007-the-rewrite.md#verification).
- NVDA's behaviour in prose: [browse mode](../nvda/browse-mode.md), [virtual buffers](../nvda/virtual-buffers.md), [IAccessible2](../nvda/ia2.md), [process injection](../nvda/process-injection.md), [ARIA and annotations](../nvda/aria-and-annotations.md).

## Designs needed before building

- **The browse document.** Decides where a document's content lives and how commands read it. Browse mode keeps as little cached state as it can, with no page buffer if recordings, captures and measurements allow, its commands querying the document live as NVDA's browse mode for UI Automation documents does (`nvda/source/UIAHandler/browseMode.py`), because a buffer read before its refresh speaks a changed page (Dickson, 2026-11-10). Where a buffer is needed it lives in Core, or in the outpost or the injection helper with Core asking it. A document held in Core keeps its text in a rope and its nodes in a persistent map, so a copy shares memory (agreed 2026-10-06); the starting points are `imbl` for the map, its MPL-2.0 licence checked against its tier first, and `ropey` or `crop` for the rope (Dickson, 2026-10-31). The design states the record a document is, its lifecycle states, and the speech of each sequence it changes (load, refresh, focus and browse mode switches, a page change under the cursor). Core is the one owner of the mode a key is in and of the position in the document, the reader running each search as one request with one answer. A buffer repaired from outside has no teller for a page's text changes (NVDA hears no text insertion from outside), and IAccessible2 live-region text is readable only inside the event (`nvda/nvdaHelper/remote/textFromIAccessible.h:23`), hence the helper. The design also decides: where the reading position lives (in Core by path, or in the helper's buffer as NVDA keeps it); whether a helper's buffer is read on a second lane beside the one worker, without which it is no better than NVDA on a hung page; what a key does when pressed during a slow focus inside a document (NVDA chooses the action at the press; a capture is needed); how a movement's answer and a focus judged meanwhile are ordered; backed-up movement keys (NVDA discards all but the last waiting caret or table move, `nvda/source/cursorManager.py:253`); a lost position; say-all's behaviour at "not responding". The view published to the hook carries the focused document's mode, single-letter navigation and trapping. The caret watch's bound is a parameter (Word's Tab waits up to a second). UI Automation documents (Word, Outlook's viewer) have no buffer NVDA can keep current, so held ranges serve as anchors. The generic mechanisms it needs: self-contained positions (node, ancestors, offset), long requests continued in pieces, a newest-wins request, and the IAccessible2 caret and attribute events.
- **The text interface over documents.** Browse mode's cursor, units, selection and formatting run over the text interface (design.md, "Open"); this phase's design extends it to documents and their fields, and does not start before it.
- **IAccessible2 reads.** Interface acquisition (`IServiceProvider::QueryService` from an event's `IAccessible` to `IAccessible2` and the text, hypertext and relation interfaces), proxy and stub marshalling from Rust, IAccessible2 roles and states preferred over MSAA's, and IAccessible2 unique ids as identities, so a state change on an IAccessible2 ancestor of the focus is spoken. Each new batch step is Dickson's.
- **The injection helper.** Out-of-process IAccessible2 first, proving correctness, then the in-process helper for speed: IAccessible2 call batching and document acceleration, the helper's architecture matrix for x64, ARM64 and x86 applications, and antivirus and signing. In-process access is what makes browsing fast enough, so it is scheduled work, not gated on a measurement. The helper is part of its outpost: it talks only to that outpost, which hands it its channel and treats what it sends as untrusted ([security model](../design/security-model.md), X8). Its presence is a fact of each application, ending with it: absent in a process of a bitness with no helper, a console application, a higher-integrity process, an AppContainer or suspendable process for IAccessible2, or where loading failed or its version was refused (`nvda/nvdaHelper/remote/injection.cpp:318`, `nvda/nvdaHelper/remote/IA2Support.cpp:147`); a request it would serve is answered another way or "unavailable", and nothing waits for a helper tell. Its held objects carry a generation of its own, ending when its channel closes or its process exits; its posted work cannot be withdrawn (`nvda/nvdaHelper/remote/inProcess.cpp:171`), so a stop drops only the answer and the request ends at Core's due time like any other. One teller per event kind: the outpost tells only the kinds assigned to its helper, though the helper's in-process hook observes every event of its process (`nvda/nvdaHelper/remote/injection.cpp:159`). The design also settles the IAccessible2 proxy registration in each UI thread (`nvda/nvdaHelper/remote/IA2Support.cpp:49`), the channel's transport and ending, a buffer surviving a channel's replacement, the helper's cost to every application judged against the event-path budget, and numbered one-way updates against the "changed, told once until asked" tell.
- **MSAA live-region events.** `EVENT_OBJECT_LIVEREGIONCHANGED` through the listener and Core, with NVDA's repeat suppression, and IAccessible2 live regions through the helper.
- **MSHTML's placement.** Core, or a built-in extension where the extension interface lets one supply a document (design.md, "Functionality in scope").
- **Extension interface for documents.** What an application module over a web document needs (an overlay on the document, browse mode off by default, a document's own quick navigation), audited against the built-ins below.

Decided: where the browse document and the injection helper's work run, what the helper may do inside other applications' processes, and each new batch step for IAccessible2 are decided when this phase starts (Dickson, 2026-12-03); the designs above propose them then.

Decisions waiting for Dickson:

- The injection helper as a trust boundary, beyond its powers decided at the phase's start: how it reaches every application without the global hook X8 forbids (NVDA loads it by one, `nvda/nvdaHelper/remote/injection.cpp:322`); and whether it runs in Verbatim's own process for composed text in its dialogs (`nvda/nvdaHelper/remote/IA2Support.cpp:148`).
- How long an application may wait on Verbatim when the helper loads or tells, a budget (NVDA's thread waits up to 10 seconds at its first focus, `nvda/nvdaHelper/remote/injection.cpp:274`, `nvda/nvdaHelper/remote/rpcSrv.cpp:80`).
- The preference for no page buffer (Dickson, 2026-11-10) against architecture decision D2 as amended, which places the helper in every application with a text field, building and repairing the browse buffer inside a browser: the two are reconciled before the design is built.
- Each new batch step for live regions and document reads.
- Additions to the extension interface for document overlays and browse-mode hooks.

## The work

### Absorbed from the roadmap

- [ ] Firefox and Chromium (Edge, Chrome) read through IAccessible2 as the primary source, with a UI Automation comparison where relevant.
- [ ] IAccessible2 unique ids as identities for objects named by events.
- [ ] The injection helper in its two stages, out-of-process then in-process, with its architecture matrix and signing.
- [ ] Focusing a `role=application` element announces the labels of the regions and groupings it enters, as NVDA does.
- [ ] Document attributes whose names are not valid XML are dropped.
- [ ] Interaction before a very large page has fully rendered: commands answer while it loads.
- [ ] Scan mode over an ordinary application: the same document projection over a window that is not a web document (Verbatim's own).
- [ ] A fixed corpus of pages measured against NVDA for speed and speech, at parity or consciously accepted near it.
- [ ] The EdgeHTML check: whether any Windows 11 screen still loads `edgehtml.dll`; the EdgeHTML items below are ported if one does and dropped, with the evidence, if none does (Dickson, 2026-12-03).
- [ ] Start menu search results, a Chromium (WebView2) document inside the search host that NVDA reads through IAccessible2 (`nvda/source/appModules/searchui.py`, `StartChromiumObj`): a scenario types a query and arrows through the results, as NVDA's capture of 2026-10-06 says them ("Notepad, App, Press right to view options 1 of 5" after the first letter, each result with its position as the arrows move).
- [ ] Events from a windowless embedded Chromium document accepted when the keyboard focus is on its Chrome embedding window, as NVDA's acceptance rule does (`nvda/source/eventHandler.py:567`).
- [ ] Chromium documents read through IAccessible2 rather than UI Automation when the injection helper can be loaded, as NVDA's window choice does (`nvda/source/UIAHandler/__init__.py:1321`).
- [ ] The editable state of IAccessible2 and MSHTML objects counted for typed-character echo "only in edit controls" (`nvda/source/speech/speech.py:1438`).
- [ ] Applications that host web content (WebView2 hosts, Visual Studio Code, WhatsApp, Teams beyond its menus, Thunderbird and other readers), each tested against stock browse mode first, and only what is still needed ported.
- [ ] The helper loaded narrowly, handed its channel, version-checked and treated as hostile ([security model](../design/security-model.md), X8), tested with a mismatched helper and malformed messages.
The roadmap's Alt+Up and Alt+Down by control, native selection mode, quick navigation to clickable elements and the Find dialog's history are the NVDA items `collapseOrExpandControl`, `toggleNativeAppSelectionMode`, `nextClickable` and `virtualBuffers.findHistory` below.

NVDA's behaviours follow, by area.

### Browse mode

- [ ] **`event_treeInterceptor_gainFocus` on `BrowseModeTreeInterceptor`**: the browse mode document gains the focus. `nvda/source/browseMode.py:319`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`trapNonCommandGesture` (`BrowseModeTreeInterceptor`)** `nvda/source/browseMode.py:441`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`toggleSingleLetterNav` (`BrowseModeTreeInterceptor`) (NVDA+shift+space)**: Toggles single letter navigation on and off. `nvda/source/browseMode.py:464`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`elementsList` (`BrowseModeTreeInterceptor`) (NVDA+f7)**: Lists various types of elements in this document. `nvda/source/browseMode.py:672`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`activatePosition` (`BrowseModeTreeInterceptor`) (enter, numpadEnter, space)**: Activates the current object in the document. `nvda/source/browseMode.py:738`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`passThrough` (`BrowseModeTreeInterceptor`) (control+enter, control+numpadEnter, shift+enter, shift+numpadEnter, control+shift+enter, control+shift+numpadEnter, alt+enter, alt+numpadEnter, applications, shift+applications, shift+f10)** `nvda/source/browseMode.py:766`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`disablePassThrough` (`BrowseModeTreeInterceptor`) (escape)** `nvda/source/browseMode.py:771`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextBrowseElement` and `prevBrowseElement` (`BrowseModeTreeInterceptor`) (ts(browse):flickDown; ts(browse):flickUp)**: Selects the next element type for browse mode touch navigation; Selects the previous element type for browse mode touch navigation. `nvda/source/browseMode.py:830`, `nvda/source/browseMode.py:849`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextSelectedElement` and `prevSelectedElement` (`BrowseModeTreeInterceptor`) (ts(browse):flickRight; ts(browse):flickLeft)**: Moves to the next element of the selected type in browse mode touch navigation; Moves to the previous element of the selected type in browse mode touch navigation. `nvda/source/browseMode.py:868`, `nvda/source/browseMode.py:885`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`event_treeInterceptor_gainFocus` on `BrowseModeDocumentTreeInterceptor`**: the browse mode document gains the focus. `nvda/source/browseMode.py:1859`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`event_caret` on `BrowseModeDocumentTreeInterceptor`**: the caret moved. `nvda/source/browseMode.py:1921`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`activateLongDesc` (`BrowseModeDocumentTreeInterceptor`)**: Shows the long description at this position if one is found. `nvda/source/browseMode.py:2001`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`event_caretMovementFailed` on `BrowseModeDocumentTreeInterceptor`**: a caret key moved nothing, at the document's edge. `nvda/source/browseMode.py:2017`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`collapseOrExpandControl` (`BrowseModeDocumentTreeInterceptor`)** `nvda/source/browseMode.py:2046`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`tab` (`BrowseModeDocumentTreeInterceptor`) (tab)** `nvda/source/browseMode.py:2172`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`shiftTab` (`BrowseModeDocumentTreeInterceptor`) (shift+tab)** `nvda/source/browseMode.py:2176`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`event_focusEntered` on `BrowseModeDocumentTreeInterceptor`**: the focus entered it. `nvda/source/browseMode.py:2180`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`event_gainFocus` on `BrowseModeDocumentTreeInterceptor`**: what is said and done when it gains the focus. `nvda/source/browseMode.py:2221`. Core: browse mode, what add-ons build on. Verbatim: not yet. Its pass-through tests walk up (`docs/design/traversal.md` (planned), site 31): `shouldPassThrough` by parent to the root, a toolbar ending it (`nvda/source/browseMode.py:366` to 436), and `_isNVDAObjectInApplication` by container to the root, an application role or a non-edit node in a combo box ending it (`nvda/source/browseMode.py:2433` to 2471).
- [ ] **`moveToStartOfContainer` (`BrowseModeDocumentTreeInterceptor`) (shift+,)**: Moves to the start of the container element, such as a list or table. `nvda/source/browseMode.py:2538`. Core: browse mode, what add-ons build on. Keyboard layouts that rebind it: `ar`, `fa`, `ru`, `uk` (`nvda/source/locale/ar/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`movePastEndOfContainer` (`BrowseModeDocumentTreeInterceptor`) (,)**: Moves past the end of the container element, such as a list or table. `nvda/source/browseMode.py:2559`. Core: browse mode, what add-ons build on. Keyboard layouts that rebind it: `ar`, `fa`, `ru`, `uk` (`nvda/source/locale/ar/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`toggleScreenLayout` (`BrowseModeDocumentTreeInterceptor`) (NVDA+v)**: Toggles on and off if the screen layout is preserved while rendering the document content. `nvda/source/browseMode.py:2923`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`toggleNativeAppSelectionMode` (`BrowseModeDocumentTreeInterceptor`) (NVDA+shift+f10)**: Toggles native selection mode on and off. `nvda/source/browseMode.py:2956`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`moveToParentTreeInterceptor` (NVDA+control+space)**: Moves the focus out of the current embedded object and into the document that contains it. `nvda/source/globalCommands.py:2547`. Core: browse mode. Verbatim: not yet. Its walk (`docs/design/traversal.md` (planned), site 11; `nvda/source/globalCommands.py:2547` to 2562): up by parent while the tree interceptor is the focus's, then while there is none.
- [ ] **`toggleVirtualBufferPassThrough` (NVDA+space)**: Toggles between browse mode and focus mode. `nvda/source/globalCommands.py:2575`. Core: browse mode. Verbatim: not yet.
- [ ] **`showFormattingAtReview`**: Presents, in browse mode, formatting info for the current review cursor position. `nvda/source/globalCommands.py:2781`. Core: shown in a browseable message or annotations; needs browse mode. Verbatim: not yet.
- [ ] **`showFormattingAtCaret`**: Presents, in browse mode, formatting info for the text under the caret. `nvda/source/globalCommands.py:2815`. Core: shown in a browseable message or annotations; needs browse mode. Verbatim: not yet.
- [ ] **`reportDetailsSummary` (NVDA+d)**: Report summary of any annotation details at the system caret. `nvda/source/globalCommands.py:2891`. Core: shown in a browseable message or annotations; needs browse mode. Verbatim: not yet.
- [ ] **`reportLinkDestination` (NVDA+k)**: Report the destination URL of the link at the position of caret or focus. `nvda/source/globalCommands.py:4540`. Built-in extension: command needing only reads of the link; it leaves the clipboard alone ([security model](../design/security-model.md), S3). Verbatim: not yet.
- [ ] **`reportLinkDestinationInWindow`**: Displays the destination URL of the link at the position of caret or focus in a window, instead of just speaking it. `nvda/source/globalCommands.py:4600`. Core: shown in a browseable message or annotations; needs browse mode. Verbatim: not yet.
- [ ] **`event_documentLoadComplete` on `VirtualBuffer`**: the document finished loading. `nvda/source/virtualBuffers/__init__.py:613`. Core: virtual buffers. Verbatim: not yet.
- [ ] **`refreshBuffer` (`VirtualBuffer`) (NVDA+f5)**: Refreshes the document content. `nvda/source/virtualBuffers/__init__.py:686`. Core: virtual buffers. Verbatim: not yet.
- [ ] **`nextHeading` and `previousHeading` (`BrowseModeTreeInterceptor`) (h; shift+h)**: moves to the next heading; moves to the previous heading. `nvda/source/browseMode.py:917`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading1` and `previousHeading1` (`BrowseModeTreeInterceptor`) (1; shift+1)**: Moves to the next heading at level 1; Moves to the previous heading at level 1. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading2` and `previousHeading2` (`BrowseModeTreeInterceptor`) (2; shift+2)**: Moves to the next heading at level 2; Moves to the previous heading at level 2. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading3` and `previousHeading3` (`BrowseModeTreeInterceptor`) (3; shift+3)**: Moves to the next heading at level 3; Moves to the previous heading at level 3. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading4` and `previousHeading4` (`BrowseModeTreeInterceptor`) (4; shift+4)**: Moves to the next heading at level 4; Moves to the previous heading at level 4. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading5` and `previousHeading5` (`BrowseModeTreeInterceptor`) (5; shift+5)**: Moves to the next heading at level 5; Moves to the previous heading at level 5. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading6` and `previousHeading6` (`BrowseModeTreeInterceptor`) (6; shift+6)**: Moves to the next heading at level 6; Moves to the previous heading at level 6. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading7` and `previousHeading7` (`BrowseModeTreeInterceptor`) (7; shift+7)**: Moves to the next heading at level 7; Moves to the previous heading at level 7. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading8` and `previousHeading8` (`BrowseModeTreeInterceptor`) (8; shift+8)**: Moves to the next heading at level 8; Moves to the previous heading at level 8. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextHeading9` and `previousHeading9` (`BrowseModeTreeInterceptor`) (9; shift+9)**: Moves to the next heading at level 9; Moves to the previous heading at level 9. `nvda/source/browseMode.py:931`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextTable` and `previousTable` (`BrowseModeTreeInterceptor`) (t; shift+t)**: moves to the next table; moves to the previous table. `nvda/source/browseMode.py:932`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextLink` and `previousLink` (`BrowseModeTreeInterceptor`) (k; shift+k)**: moves to the next link; moves to the previous link. `nvda/source/browseMode.py:947`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextVisitedLink` and `previousVisitedLink` (`BrowseModeTreeInterceptor`) (v; shift+v)**: moves to the next visited link; moves to the previous visited link. `nvda/source/browseMode.py:961`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextUnvisitedLink` and `previousUnvisitedLink` (`BrowseModeTreeInterceptor`) (u; shift+u)**: moves to the next unvisited link; moves to the previous unvisited link. `nvda/source/browseMode.py:975`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextFormField` and `previousFormField` (`BrowseModeTreeInterceptor`) (f; shift+f)**: moves to the next form field; moves to the previous form field. `nvda/source/browseMode.py:989`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextList` and `previousList` (`BrowseModeTreeInterceptor`) (l; shift+l)**: moves to the next list; moves to the previous list. `nvda/source/browseMode.py:1003`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextListItem` and `previousListItem` (`BrowseModeTreeInterceptor`) (i; shift+i)**: moves to the next list item; moves to the previous list item. `nvda/source/browseMode.py:1018`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextButton` and `previousButton` (`BrowseModeTreeInterceptor`) (b; shift+b)**: moves to the next button; moves to the previous button. `nvda/source/browseMode.py:1032`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextEdit` and `previousEdit` (`BrowseModeTreeInterceptor`) (e; shift+e)**: moves to the next edit field; moves to the previous edit field. `nvda/source/browseMode.py:1046`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextFrame` and `previousFrame` (`BrowseModeTreeInterceptor`) (m; shift+m)**: moves to the next frame; moves to the previous frame. `nvda/source/browseMode.py:1061`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextSeparator` and `previousSeparator` (`BrowseModeTreeInterceptor`) (s; shift+s)**: moves to the next separator; moves to the previous separator. `nvda/source/browseMode.py:1076`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextRadioButton` and `previousRadioButton` (`BrowseModeTreeInterceptor`) (r; shift+r)**: moves to the next radio button; moves to the previous radio button. `nvda/source/browseMode.py:1090`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextComboBox` and `previousComboBox` (`BrowseModeTreeInterceptor`) (c; shift+c)**: moves to the next combo box; moves to the previous combo box. `nvda/source/browseMode.py:1104`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextCheckBox` and `previousCheckBox` (`BrowseModeTreeInterceptor`) (x; shift+x)**: moves to the next check box; moves to the previous check box. `nvda/source/browseMode.py:1118`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextGraphic` and `previousGraphic` (`BrowseModeTreeInterceptor`) (g; shift+g)**: moves to the next graphic; moves to the previous graphic. `nvda/source/browseMode.py:1132`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextBlockQuote` and `previousBlockQuote` (`BrowseModeTreeInterceptor`) (q; shift+q)**: moves to the next block quote; moves to the previous block quote. `nvda/source/browseMode.py:1146`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextNotLinkBlock` and `previousNotLinkBlock` (`BrowseModeTreeInterceptor`) (n; shift+n)**: skips forward past a block of links; skips backward past a block of links. `nvda/source/browseMode.py:1160`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextLandmark` and `previousLandmark` (`BrowseModeTreeInterceptor`) (d; shift+d)**: moves to the next landmark; moves to the previous landmark. `nvda/source/browseMode.py:1175`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextEmbeddedObject` and `previousEmbeddedObject` (`BrowseModeTreeInterceptor`) (o; shift+o)**: moves to the next embedded object; moves to the previous embedded object. `nvda/source/browseMode.py:1190`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextAnnotation` and `previousAnnotation` (`BrowseModeTreeInterceptor`) (a; shift+a)**: moves to the next annotation; moves to the previous annotation. `nvda/source/browseMode.py:1204`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextError` and `previousError` (`BrowseModeTreeInterceptor`) (w; shift+w)**: moves to the next error; moves to the previous error. `nvda/source/browseMode.py:1218`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextSlider` and `previousSlider` (`BrowseModeTreeInterceptor`)**: moves to the next slider; moves to the previous slider. `nvda/source/browseMode.py:1232`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextClickable` and `previousClickable` (`BrowseModeTreeInterceptor`)**: moves to the next clickable element; moves to the previous clickable element. `nvda/source/browseMode.py:1246`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextArticle` and `previousArticle` (`BrowseModeTreeInterceptor`)**: moves to the next article; moves to the previous article. `nvda/source/browseMode.py:1261`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextGrouping` and `previousGrouping` (`BrowseModeTreeInterceptor`)**: moves to the next grouping; moves to the previous grouping. `nvda/source/browseMode.py:1275`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextTab` and `previousTab` (`BrowseModeTreeInterceptor`)**: moves to the next tab; moves to the previous tab. `nvda/source/browseMode.py:1289`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextFigure` and `previousFigure` (`BrowseModeTreeInterceptor`)**: moves to the next figure; moves to the previous figure. `nvda/source/browseMode.py:1303`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextMenuItem` and `previousMenuItem` (`BrowseModeTreeInterceptor`)**: moves to the next menu item; moves to the previous menu item. `nvda/source/browseMode.py:1317`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextToggleButton` and `previousToggleButton` (`BrowseModeTreeInterceptor`)**: moves to the next toggle button; moves to the previous toggle button. `nvda/source/browseMode.py:1331`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextProgressBar` and `previousProgressBar` (`BrowseModeTreeInterceptor`)**: moves to the next progress bar; moves to the previous progress bar. `nvda/source/browseMode.py:1345`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextMath` and `previousMath` (`BrowseModeTreeInterceptor`)**: moves to the next math formula; moves to the previous math formula. `nvda/source/browseMode.py:1359`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextTextParagraph` and `previousTextParagraph` (`BrowseModeTreeInterceptor`) (p; shift+p)**: moves to the next text paragraph; moves to the previous text paragraph. `nvda/source/browseMode.py:1373`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextVerticalParagraph` and `previousVerticalParagraph` (`BrowseModeTreeInterceptor`)**: moves to the next vertically aligned paragraph; moves to the previous vertically aligned paragraph. `nvda/source/browseMode.py:1388`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextSameStyle` and `previousSameStyle` (`BrowseModeTreeInterceptor`)**: moves to the next same style text; moves to the previous same style text. `nvda/source/browseMode.py:1403`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextDifferentStyle` and `previousDifferentStyle` (`BrowseModeTreeInterceptor`)**: moves to the next different style text; moves to the previous different style text. `nvda/source/browseMode.py:1417`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`nextReference` and `previousReference` (`BrowseModeTreeInterceptor`)**: moves to the next reference; moves to the previous reference. `nvda/source/browseMode.py:1431`. Core: browse mode, what add-ons build on. Verbatim: not yet.
- [ ] **`` in `__init__`** `nvda/source/NVDAObjects/__init__.py:421`. Core: browse mode choice. Verbatim: not yet.
- [ ] **`VBufStorage_findMatch_word` in `__init__`**: a kind of str. `nvda/source/virtualBuffers/__init__.py:42`. Core: virtual buffers. Verbatim: not yet.
- [ ] **`VirtualBufferQuickNavItem` in `__init__`**: a kind of browseMode.TextInfoQuickNavItem. `nvda/source/virtualBuffers/__init__.py:97`. Core: virtual buffers. Verbatim: not yet.
- [ ] **`VirtualBufferTextInfo` in `__init__`**: a kind of browseMode.BrowseModeDocumentTextInfo, textInfos.offsets.OffsetsTextInfo. `nvda/source/virtualBuffers/__init__.py:154`. Core: virtual buffers. Verbatim: not yet.
- [ ] **`VirtualBuffer` in `__init__`**: a kind of browseMode.BrowseModeDocumentTreeInterceptor. `nvda/source/virtualBuffers/__init__.py:512`. Core: virtual buffers. Verbatim: not yet.
- [ ] **Dialog `ElementsListDialog`** `nvda/source/browseMode.py:1454`. Core: elements list, browse mode. Verbatim: not yet.
- [ ] **Dialog `HtmlMessageDialog`** `nvda/source/gui/message.py:1203`. Port: browseable message, needs browse mode. Verbatim: not yet.

### The browse mode cursor, find and selection

- [ ] **`find` (`CursorManager`) (NVDA+Control+f)**: find a text string from the current cursor position. `nvda/source/cursorManager.py:324`. Core: browse mode's cursor. Keyboard layouts that rebind it: `tr` (`nvda/source/locale/tr/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`findNext` (`CursorManager`) (NVDA+f3)**: find the next occurrence of the previously entered text string from the current cursor's position. `nvda/source/cursorManager.py:360`. Core: browse mode's cursor. Keyboard layouts that rebind it: `tr` (`nvda/source/locale/tr/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`findPrevious` (`CursorManager`) (NVDA+shift+f3)**: find the previous occurrence of the previously entered text string from the current cursor's position. `nvda/source/cursorManager.py:378`. Core: browse mode's cursor. Keyboard layouts that rebind it: `tr` (`nvda/source/locale/tr/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`moveByPage_forward` and `moveByPage_back` (`CursorManager`) (pageUp; pageDown)** `nvda/source/cursorManager.py:389`, `nvda/source/cursorManager.py:399`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`moveByCharacter_forward` and `moveByCharacter_back` (`CursorManager`) (leftArrow; rightArrow)** `nvda/source/cursorManager.py:409`, `nvda/source/cursorManager.py:418`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`moveByWord_forward` and `moveByWord_back` (`CursorManager`) (control+leftArrow; control+rightArrow)** `nvda/source/cursorManager.py:427`, `nvda/source/cursorManager.py:436`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`moveByLine_forward` and `moveByLine_back` (`CursorManager`) (upArrow; downArrow)** `nvda/source/cursorManager.py:439`, `nvda/source/cursorManager.py:444`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`moveBySentence_forward` and `moveBySentence_back` (`CursorManager`) (alt+upArrow; alt+downArrow)** `nvda/source/cursorManager.py:461`, `nvda/source/cursorManager.py:466`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`moveByParagraph_forward` and `moveByParagraph_back` (`CursorManager`) (control+upArrow; control+downArrow)** `nvda/source/cursorManager.py:497`, `nvda/source/cursorManager.py:502`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`startOfLine` (`CursorManager`) (home)** `nvda/source/cursorManager.py:507`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`endOfLine` (`CursorManager`) (end)** `nvda/source/cursorManager.py:516`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`topOfDocument` (`CursorManager`) (control+home)** `nvda/source/cursorManager.py:526`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`bottomOfDocument` (`CursorManager`) (control+end)** `nvda/source/cursorManager.py:529`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectCharacter_forward` and `selectCharacter_back` (`CursorManager`) (shift+rightArrow; shift+leftArrow)** `nvda/source/cursorManager.py:595`, `nvda/source/cursorManager.py:598`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectWord_forward` and `selectWord_back` (`CursorManager`) (shift+control+rightArrow; shift+control+leftArrow)** `nvda/source/cursorManager.py:601`, `nvda/source/cursorManager.py:604`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectLine_forward` and `selectLine_back` (`CursorManager`) (shift+downArrow; shift+upArrow)** `nvda/source/cursorManager.py:607`, `nvda/source/cursorManager.py:610`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectPage_forward` and `selectPage_back` (`CursorManager`) (shift+pageDown; shift+pageUp)** `nvda/source/cursorManager.py:613`, `nvda/source/cursorManager.py:619`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectParagraph_forward` and `selectParagraph_back` (`CursorManager`) (shift+control+downArrow; shift+control+upArrow)** `nvda/source/cursorManager.py:625`, `nvda/source/cursorManager.py:628`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectToBeginningOfLine` (`CursorManager`) (shift+home)** `nvda/source/cursorManager.py:631`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectToEndOfLine` (`CursorManager`) (shift+end)** `nvda/source/cursorManager.py:641`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectToTopOfDocument` (`CursorManager`) (shift+control+home)** `nvda/source/cursorManager.py:647`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectToBottomOfDocument` (`CursorManager`) (shift+control+end)** `nvda/source/cursorManager.py:650`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`selectAll` (`CursorManager`) (control+a)** `nvda/source/cursorManager.py:657`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **`copyToClipboard` (`CursorManager`) (control+c)** `nvda/source/cursorManager.py:679`. Core: browse mode's cursor. Verbatim: not yet.
- [ ] **Dialog `FindDialog`** `nvda/source/cursorManager.py:43`. Core: find in browse mode. Verbatim: not yet.

### Table navigation in documents

- [ ] **`nextRow` (`DocumentWithTableNavigation`) (control+alt+downArrow)**: moves to the next table row. `nvda/source/documentBase.py:491`. Core: document table navigation. Verbatim: not yet.
- [ ] **`previousRow` (`DocumentWithTableNavigation`) (control+alt+upArrow)**: moves to the previous table row. `nvda/source/documentBase.py:497`. Core: document table navigation. Verbatim: not yet.
- [ ] **`nextColumn` (`DocumentWithTableNavigation`) (control+alt+rightArrow)**: moves to the next table column. `nvda/source/documentBase.py:503`. Core: document table navigation. Verbatim: not yet.
- [ ] **`previousColumn` (`DocumentWithTableNavigation`) (control+alt+leftArrow)**: moves to the previous table column. `nvda/source/documentBase.py:509`. Core: document table navigation. Verbatim: not yet.
- [ ] **`firstRow` (`DocumentWithTableNavigation`) (control+alt+pageUp)**: moves to the first table row. `nvda/source/documentBase.py:515`. Core: document table navigation. Verbatim: not yet.
- [ ] **`lastRow` (`DocumentWithTableNavigation`) (control+alt+pageDown)**: moves to the last table row. `nvda/source/documentBase.py:521`. Core: document table navigation. Verbatim: not yet.
- [ ] **`firstColumn` (`DocumentWithTableNavigation`) (control+alt+home)**: moves to the first table column. `nvda/source/documentBase.py:527`. Core: document table navigation. Verbatim: not yet.
- [ ] **`lastColumn` (`DocumentWithTableNavigation`) (control+alt+end)**: moves to the last table column. `nvda/source/documentBase.py:533`. Core: document table navigation. Verbatim: not yet.
- [ ] **`sayAllRow` (`DocumentWithTableNavigation`) (NVDA+control+alt+rightArrow)**: Reads the row horizontally from the current cell rightwards to the last cell in the row. `nvda/source/documentBase.py:539`. Core: document table navigation. Verbatim: not yet.
- [ ] **`sayAllColumn` (`DocumentWithTableNavigation`) (NVDA+control+alt+downArrow)**: Reads the column vertically from the current cell downwards to the last cell in the column. `nvda/source/documentBase.py:548`. Core: document table navigation. Verbatim: not yet.
- [ ] **`speakRow` (`DocumentWithTableNavigation`) (NVDA+control+alt+leftArrow)**: Reads the current row horizontally from left to right without moving the system caret. `nvda/source/documentBase.py:557`. Core: document table navigation. Verbatim: not yet.
- [ ] **`speakColumn` (`DocumentWithTableNavigation`) (NVDA+control+alt+upArrow)**: Reads the current column vertically from top to bottom without moving the system caret. `nvda/source/documentBase.py:566`. Core: document table navigation. Verbatim: not yet.
- [ ] **`toggleIncludeLayoutTables` (`DocumentWithTableNavigation`)**: Toggles on and off the inclusion of layout tables in browse mode. `nvda/source/documentBase.py:575`. Core: document table navigation. Verbatim: not yet.

### Browse mode settings

- [ ] **`activateBrowseModeDialog` (NVDA+control+b)**: Shows NVDA's browse mode settings. `nvda/source/globalCommands.py:3600`. Port: opens a settings panel. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.maxLineLength`**: default integer(default=100). `nvda/source/config/configSpec.py:216`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.linesPerPage`**: default integer(default=25). `nvda/source/config/configSpec.py:217`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.useScreenLayout`**: default boolean(default=True). `nvda/source/config/configSpec.py:218`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.autoPassThroughOnFocusChange`**: default boolean(default=true). `nvda/source/config/configSpec.py:219`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.autoPassThroughOnCaretMove`**: default boolean(default=false). `nvda/source/config/configSpec.py:220`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.passThroughAudioIndication`**: default boolean(default=true). `nvda/source/config/configSpec.py:221`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.autoSayAllOnPageLoad`**: default boolean(default=true). `nvda/source/config/configSpec.py:222`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.trapNonCommandGestures`**: default boolean(default=true). `nvda/source/config/configSpec.py:223`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.enableOnPageLoad`**: default boolean(default=true). `nvda/source/config/configSpec.py:224`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.loadChromiumVBufOnBusyState`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled"). `nvda/source/config/configSpec.py:225`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.textParagraphRegex`**: default string(default="{configDefaults.DEFAULT_TEXT_PARAGRAPH_REGEX}"). `nvda/source/config/configSpec.py:226`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.browseModeTouchNavigationElements`**: default string_list(default=list("heading", "link", "formField", "list", "table")). `nvda/source/config/configSpec.py:228`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.findHistory`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled"). `nvda/source/config/configSpec.py:229`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `virtualBuffers.nativeSelectionMode`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="disabled"). `nvda/source/config/configSpec.py:230`. Port: browse mode setting. Verbatim: not yet.
- [ ] **Setting `UIA.allowInChromium`**: default integer(0, 3, default=0). `nvda/source/config/configSpec.py:306`. Port: browser backend choice. Verbatim: not yet.
- [ ] **Setting `annotations.reportDetails`**: default boolean(default=true). `nvda/source/config/configSpec.py:312`. Port: annotations, browse mode. Verbatim: not yet.
- [ ] **Setting `annotations.reportAriaDescription`**: default boolean(default=true). `nvda/source/config/configSpec.py:313`. Port: annotations, browse mode. Verbatim: not yet.
- [ ] **Settings panel `BrowseModePanel`**: the "Browse Mode" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:2600`. Port: settings panel. Verbatim: not yet.

### IAccessible2, Firefox and Chromium

- [ ] **`event_treeInterceptor_gainFocus` on `CompoundDocument`**: the browse mode document gains the focus. `nvda/source/compoundDocuments.py:535`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_caret` on `CompoundDocument`**: the caret moved. `nvda/source/compoundDocuments.py:550`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_gainFocus` on `CompoundDocument`**: what is said and done when it gains the focus. `nvda/source/compoundDocuments.py:560`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_focusEntered` on `CompoundDocument`**: the focus entered it. `nvda/source/compoundDocuments.py:566`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_stateChange` on `CompoundDocument`**: a state changed. `nvda/source/compoundDocuments.py:569`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_selection` on `CompoundDocument`**: the selection changed. `nvda/source/compoundDocuments.py:572`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_selectionAdd` on `CompoundDocument`**: an item was added to the selection. `nvda/source/compoundDocuments.py:575`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_selectionRemove` on `CompoundDocument`**: an item was removed from the selection. `nvda/source/compoundDocuments.py:578`. Core: compound documents in browsers. Verbatim: not yet.
- [ ] **`event_IA2AttributeChange` on `IAccessible`**: an IAccessible2 object attribute changed. `nvda/source/NVDAObjects/IAccessible/__init__.py:1459`. Core: IAccessible2 attribute changes, used by web content. Verbatim: not yet.
- [ ] **`event_IA2AttributeChange` on `Ia2Web`**: an IAccessible2 object attribute changed. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:236`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`event_loseFocus` on `Editor`**: what is done when it loses the focus. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:324`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`event_stateChange` on `Gecko_ia2`**: a state changed. `nvda/source/virtualBuffers/gecko_ia2.py:577`. Core: IAccessible2 browsers. Verbatim: not yet.
- [ ] **`event_scrollingStart` on `Gecko_ia2`**: the page scrolled to a target, such as a same-page link. `nvda/source/virtualBuffers/gecko_ia2.py:582`. Core: IAccessible2 browsers. Verbatim: not yet.
- [ ] **Event source `documentLoadComplete`**: IA2.IA2_EVENT_DOCUMENT_LOAD_COMPLETE raises event_documentLoadComplete. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:60`. Core: IAccessible2 document event. Verbatim: not yet.
- [ ] **Event source `IA2AttributeChange`**: IA2.IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED raises event_IA2AttributeChange. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:61`. Core: IAccessible2 document event. Verbatim: not yet.
- [ ] **Event source `pageChange`**: IA2.IA2_EVENT_PAGE_CHANGED raises event_pageChange. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:62`. Core: IAccessible2 document event. Verbatim: not yet.
- [ ] **`ChromeVBuf | super().treeInterceptorClass` in `chromium`** `nvda/source/NVDAObjects/IAccessible/chromium.py:99`, `nvda/source/NVDAObjects/IAccessible/chromium.py:98`. Core: browser support. Verbatim: not yet.
- [ ] **`super().treeInterceptorClass | virtualBuffers.gecko_ia2.Gecko_ia2` in `mozilla`** `nvda/source/NVDAObjects/IAccessible/mozilla.py:190`, `nvda/source/NVDAObjects/IAccessible/mozilla.py:172`. Core: browser support. Verbatim: not yet.
- [ ] **`ChromeVBufTextInfo` in `chromium`**: a kind of GeckoVBufTextInfo. `nvda/source/NVDAObjects/IAccessible/chromium.py:43`. Core: browser support. Verbatim: not yet.
- [ ] **`ChromeVBuf` in `chromium`**: a kind of GeckoVBuf. `nvda/source/NVDAObjects/IAccessible/chromium.py:79`. Core: browser support. Verbatim: not yet.
- [ ] **`ComboboxListItem` in `chromium`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/chromium.py:122`. Core: browser support. Verbatim: not yet.
- [ ] **`ToggleButton` in `chromium`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/chromium.py:134`. Core: browser support. Verbatim: not yet.
- [ ] **`PresentationalList` in `chromium`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/chromium.py:142`. Core: browser support. Verbatim: not yet.
- [ ] **`Figure` in `chromium`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/chromium.py:158`. Core: browser support. Verbatim: not yet.
- [ ] **`EditorTextInfo` in `chromium`**: a kind of ia2Web.MozillaCompoundTextInfo. `nvda/source/NVDAObjects/IAccessible/chromium.py:163`. Core: browser support. Verbatim: not yet.
- [ ] **`Editor` in `chromium`**: a kind of ia2Web.Editor. `nvda/source/NVDAObjects/IAccessible/chromium.py:176`. Core: browser support. Verbatim: not yet.
- [ ] **`MozillaCompoundTextInfo` in `ia2TextMozilla`**: a kind of CompoundTextInfo. `nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:45`. Core: IAccessible2 compound text for browsers. Verbatim: not yet.
- [ ] **`IA2WebAnnotationTarget` in `ia2Web`**: a kind of AnnotationTarget. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:42`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`IA2WebAnnotation` in `ia2Web`**: a kind of AnnotationOrigin. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:59`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Ia2Web` in `ia2Web`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:108`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Document` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:257`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Application` in `ia2Web`**: a kind of Document. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:264`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`BlockQuote` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:268`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Treegrid` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:272`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Article` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:276`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Region` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:280`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Figure` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:284`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Editor` in `ia2Web`**: a kind of Ia2Web, DocumentWithTableNavigation. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:288`. Core: IAccessible2 web content. Verbatim: not yet. Its table cell at a position is found up from the position's object to the first with a table, stopping at the document root (`docs/design/traversal.md` (planned), site 21; `nvda/source/NVDAObjects/IAccessible/ia2Web.py:288` to 296).
- [ ] **`EditorChunk` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:332`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`Math` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:336`. Core: IAccessible2 web content. Verbatim: not yet. Its children are filtered by the IAccessible2 attribute `tag` (`docs/design/traversal.md` (planned), site 27; `nvda/source/NVDAObjects/IAccessible/ia2Web.py:337` to 342, 436 to 440).
- [ ] **`Switch` in `ia2Web`**: a kind of Ia2Web. `nvda/source/NVDAObjects/IAccessible/ia2Web.py:458`. Core: IAccessible2 web content. Verbatim: not yet.
- [ ] **`MozAnnotationTarget` in `mozilla`**: a kind of AnnotationTarget. `nvda/source/NVDAObjects/IAccessible/mozilla.py:26`. Core: browser support. Verbatim: not yet.
- [ ] **`MozAnnotation` in `mozilla`**: a kind of AnnotationOrigin. `nvda/source/NVDAObjects/IAccessible/mozilla.py:58`. Core: browser support. Verbatim: not yet.
- [ ] **`Mozilla` in `mozilla`**: a kind of ia2Web.Ia2Web. `nvda/source/NVDAObjects/IAccessible/mozilla.py:93`. Core: browser support. Verbatim: not yet. Its overlay choice (`docs/design/traversal.md` (planned), site 26; `nvda/source/NVDAObjects/IAccessible/mozilla.py:241` to 284) reads the parent's table interface for a row or list item, and for an outline item climbs while the parent is a Mozilla outline item, then reads the next ancestor's table interface.
- [ ] **`EmbeddedObject` in `mozilla`**: a kind of Mozilla. `nvda/source/NVDAObjects/IAccessible/mozilla.py:198`. Core: browser support. Verbatim: not yet.
- [ ] **`GeckoPluginWindowRoot` in `mozilla`**: a kind of WindowRoot. `nvda/source/NVDAObjects/IAccessible/mozilla.py:208`. Core: browser support. Verbatim: not yet.
- [ ] **`TextLeaf` in `mozilla`**: a kind of Mozilla. `nvda/source/NVDAObjects/IAccessible/mozilla.py:236`. Core: browser support. Verbatim: not yet.
- [ ] **`Gecko_ia2_TextInfo` in `gecko_ia2`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/gecko_ia2.py:47`. Core: IAccessible2 browsers. Verbatim: not yet.
- [ ] **`Gecko_ia2` in `gecko_ia2`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/gecko_ia2.py:281`. Core: IAccessible2 browsers. Verbatim: not yet.
- [ ] **`_Ia2Selection` in `gecko_ia2`** `nvda/source/virtualBuffers/gecko_ia2.py:801`. Core: IAccessible2 browsers. Verbatim: not yet.

### Browse mode over UI Automation

- [ ] **`event_UIA_activeTextPositionChanged` on `UIABrowseModeDocument`**: the active text position moved, such as to a same-page link's target. `nvda/source/UIAHandler/browseMode.py:509`. Core: browse mode over UI Automation. Verbatim: not yet.
- [ ] **`ChromiumUIATextInfo` in `chromium`**: a kind of web.UIAWebTextInfo. `nvda/source/NVDAObjects/UIA/chromium.py:18`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`ChromiumUIA` in `chromium`**: a kind of web.UIAWeb. `nvda/source/NVDAObjects/UIA/chromium.py:67`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`ChromiumUIATreeInterceptor` in `chromium`**: a kind of web.UIAWebTreeInterceptor. `nvda/source/NVDAObjects/UIA/chromium.py:77`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`ChromiumUIADocument` in `chromium`**: a kind of ChromiumUIA. `nvda/source/NVDAObjects/UIA/chromium.py:85`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`UIAWebTextInfo` in `web`**: a kind of UIATextInfo. `nvda/source/NVDAObjects/UIA/web.py:79`. Core: UI Automation support for browsers. Verbatim: not yet. Its replaced content (`docs/design/traversal.md` (planned), site 29; `nvda/source/NVDAObjects/UIA/web.py:80` to 134): from the range's element up in a conditional view to the first whose name is its content, or a focusable list, or the root, reading control type, focusable and name, aria properties only with a name, and the element's text only when those fail. A list's item count in its control field is the control view's first child's `SizeOfSet` (site 35; `nvda/source/NVDAObjects/UIA/web.py:254` to 259).
- [ ] **`UIAWeb` in `web`**: a kind of UIA. `nvda/source/NVDAObjects/UIA/web.py:345`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`List` in `web`**: a kind of UIAWeb. `nvda/source/NVDAObjects/UIA/web.py:436`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`HeadingControlQuickNavItem` in `web`**: a kind of UIATextRangeQuickNavItem. `nvda/source/NVDAObjects/UIA/web.py:445`. Core: UI Automation support for browsers. Verbatim: not yet.
- [ ] **`UIAWebTreeInterceptor` in `web`**: a kind of cursorManager.ReviewCursorManager, UIABrowseModeDocument. `nvda/source/NVDAObjects/UIA/web.py:501`. Core: UI Automation support for browsers. Verbatim: not yet. Its quick navigation by controls (`docs/design/traversal.md` (planned), site 34; `nvda/source/UIAHandler/browseMode.py:233` to 485, conditions 517 to 724) walks a view whose condition is the item's or the document root's runtime id: with no position, every match below the root in order; up, each conditional ancestor to the root; next, first child else next sibling else an ancestor's next sibling; previous, the previous sibling's deepest last child else the parent; consumed lazily until the caller accepts one, each item then read by `rangeFromChild`. NVDA's deepest-last-child helper descends one level only, its `return` sitting inside the loop (`nvda/source/UIAHandler/utils.py:81` to 95); the port matches it, a fix being a difference for Dickson.

### MSAA live-region events

- [ ] **`event_liveRegionChange` on `MSHTML`**: a live region's content changed. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1124`. Core: MSAA live-region events (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **Event source `liveRegionChange`**: winUser.EVENT_OBJECT_LIVEREGIONCHANGED raises event_liveRegionChange. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:58`. Core: MSAA live-region events (design.md, "Functionality in scope"). Verbatim: not yet.

### MSHTML, WebKit and web dialogs

- [ ] **`event_caret` on `MSHTML`**: the caret moved. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:471`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`event_valueChange` on `V6ComboBox`**: its value changed. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1138`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`event_valueChange` on `EditableText`**: its value changed. `nvda/source/NVDAObjects/IAccessible/webKit.py:36`. Core: WebKit documents. Verbatim: not yet.
- [ ] **`ShellDocObjectView` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2912`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2344`. Core: MSHTML host. Verbatim: not yet.
- [ ] **`super().treeInterceptorClass | virtualBuffers.MSHTML.MSHTML` in `MSHTML`** `nvda/source/NVDAObjects/IAccessible/MSHTML.py:571`, `nvda/source/NVDAObjects/IAccessible/MSHTML.py:434`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`virtualBuffers.webKit.WebKit` in `webKit`** `nvda/source/NVDAObjects/IAccessible/webKit.py:29`, `nvda/source/NVDAObjects/IAccessible/webKit.py:28`. Core: WebKit documents. Verbatim: not yet.
- [ ] **`WebDialog` in `behaviors`**: a kind of NVDAObject. `nvda/source/NVDAObjects/behaviors.py:1020`. Core: web dialogs. Verbatim: not yet.
- [ ] **`UIAMSHTMLTextInfo` in `MSHTML`**: a kind of UIATextInfo. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:35`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`HTMLAttribCache` in `MSHTML`** `nvda/source/NVDAObjects/IAccessible/MSHTML.py:78`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`MSHTMLTextInfo` in `MSHTML`**: a kind of textInfos.TextInfo. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:260`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`V6ComboBox` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1135`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`Fieldset` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1148`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`Body` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1171`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`Object` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1194`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`PluginWindow` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1209`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`PopupList` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1217`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`RootClient` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1226`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`MSAATextLeaf` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1235`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`Math` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1239`. Core: MSHTML engine, still in HTML Help and other hosts (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`Node` in `webKit`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/webKit.py:16`. Core: WebKit documents. Verbatim: not yet.
- [ ] **`EditableText` in `webKit`**: a kind of Node. `nvda/source/NVDAObjects/IAccessible/webKit.py:35`. Core: WebKit documents. Verbatim: not yet.
- [ ] **`MSHTMLTextInfo` in `MSHTML`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/MSHTML.py:29`. Core: MSHTML engine (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`MSHTML` in `MSHTML`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/MSHTML.py:225`. Core: MSHTML engine (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`WebKit_TextInfo` in `webKit`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/webKit.py:18`. Core: WebKit documents. Verbatim: not yet.
- [ ] **`WebKit` in `webKit`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/webKit.py:43`. Core: WebKit documents. Verbatim: not yet.

### EdgeHTML

- [ ] **`event_gainFocus` on `EdgeHTMLRootContainer`**: what is said and done when it gains the focus. `nvda/source/NVDAObjects/UIA/spartanEdge.py:375`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeTextInfo` in `spartanEdge`**: a kind of web.UIAWebTextInfo. `nvda/source/NVDAObjects/UIA/spartanEdge.py:24`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeTextInfo_preGapRemoval` in `spartanEdge`**: a kind of EdgeTextInfo. `nvda/source/NVDAObjects/UIA/spartanEdge.py:27`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeNode` in `spartanEdge`**: a kind of web.UIAWeb. `nvda/source/NVDAObjects/UIA/spartanEdge.py:319`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeList` in `spartanEdge`**: a kind of web.List. `nvda/source/NVDAObjects/UIA/spartanEdge.py:371`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeHTMLRootContainer` in `spartanEdge`**: a kind of EdgeNode. `nvda/source/NVDAObjects/UIA/spartanEdge.py:374`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeHTMLTreeInterceptor` in `spartanEdge`**: a kind of web.UIAWebTreeInterceptor. `nvda/source/NVDAObjects/UIA/spartanEdge.py:383`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **`EdgeHTMLRoot` in `spartanEdge`**: a kind of EdgeNode. `nvda/source/NVDAObjects/UIA/spartanEdge.py:388`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does (Dickson, 2026-12-03). Verbatim: not yet.

### wxWidgets web views

- [ ] **`event_gainFocus` on `WxWebView`**: what is said and done when it gains the focus. `nvda/source/NVDAObjects/IAccessible/wx.py:28`. Built-in extension: wxWidgets web views (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`WxWebView` in `wx`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/wx.py:23`. Built-in extension: wxWidgets web views (design.md, "Functionality in scope"). Verbatim: not yet.

### Adobe Acrobat

- [ ] **`event_valueChange` on `RootNode`**: its value changed. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:240`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`event_valueChange` on `EditableTextNode`**: its value changed. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:298`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`event_valueChange` on `AdobeAcrobat`**: its value changed. `nvda/source/virtualBuffers/adobeAcrobat.py:164`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`adobeAcrobat.AcrobatSDIWindowClient` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2888`, `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:302`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`virtualBuffers.adobeAcrobat.AdobeAcrobat` in `adobeAcrobat`** `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:254`, `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:253`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`AcrobatNode` in `adobeAcrobat`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:60`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`RootNode` in `adobeAcrobat`**: a kind of AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:237`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`RootTextNode` in `adobeAcrobat`**: a kind of RootNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:272`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`AcrobatTextInfo` in `adobeAcrobat`**: a kind of NVDAObjectTextInfo. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:281`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`EditableTextNode` in `adobeAcrobat`**: a kind of EditableText, AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:295`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`BadFocusStates` in `adobeAcrobat`**: a kind of AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:320`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"); needs browse mode. Verbatim: not yet.
- [ ] **`AdobeAcrobat_TextInfo` in `adobeAcrobat`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/adobeAcrobat.py:18`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`AdobeAcrobat` in `adobeAcrobat`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/adobeAcrobat.py:87`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **`ElementsListDialog` in `adobeAcrobat`**: a kind of browseMode.ElementsListDialog. `nvda/source/virtualBuffers/adobeAcrobat.py:174`. Built-in extension: Adobe Acrobat (design.md, "Functionality in scope"). Verbatim: not yet.
- [ ] **Dialog `ElementsListDialog`** `nvda/source/virtualBuffers/adobeAcrobat.py:174`. Built-in extension: Adobe Acrobat's elements list (design.md, "Functionality in scope"). Verbatim: not yet.

### Application modules over web documents

- [ ] **`event_gainFocus` on `EnhancedPane`**: what is said and done when it gains the focus. `nvda/source/appModules/bookshelf.py:37`. Built-in extension: app module over a web document; needs browse mode. Verbatim: not yet.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/code.py:118`. Built-in extension: app module over a Chromium document; needs browse mode. Verbatim: not yet.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/itunes.py:24`. Built-in extension: app module over a WebKit document; needs browse mode. Verbatim: not yet.
- [ ] **`event_stateChange` on `WebKitDocument`**: a state changed. `nvda/source/appModules/itunes.py:99`. Built-in extension: app module over a WebKit document; needs browse mode. Verbatim: not yet.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/thunderbird.py:29`. Built-in extension: app module over Gecko; needs browse mode. Verbatim: not yet.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/thunderbird.py:34`. Built-in extension: app module over Gecko; needs browse mode. Verbatim: not yet.
- [ ] **`event_nameChange` on `AppModule`**: its name changed. `nvda/source/appModules/thunderbird.py:53`. Built-in extension: app module over Gecko; needs browse mode. Verbatim: not yet.
- [ ] **`EnhancedPane` in `bookshelf`**: a kind of Window. `nvda/source/appModules/bookshelf.py:44`, `nvda/source/appModules/bookshelf.py:32`. Built-in extension: app module over a web document; needs browse mode. Verbatim: not yet.
- [ ] **`VSCodeDocument` in `code`**: a kind of Document. `nvda/source/appModules/code.py:97`, `nvda/source/appModules/code.py:19`. Built-in extension: app module over a Chromium document; needs browse mode. Verbatim: not yet.
- [ ] **`ITunesItem` in `itunes`**: a kind of NVDAObjects.IAccessible.IAccessible. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:59`. Built-in extension: app module over a WebKit document; needs browse mode. Verbatim: not yet.
- [ ] **`WebKitDocument` in `itunes`**: a kind of webKit.Document. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:98`. Built-in extension: app module over a WebKit document; needs browse mode. Verbatim: not yet.
- [ ] **`TopLevelClient` in `itunes`**: a kind of NVDAObjects.IAccessible.IAccessible. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:116`. Built-in extension: app module over a WebKit document; needs browse mode. Verbatim: not yet.
- [ ] **Application module `bookshelf`**: for the executables bookshelf. `nvda/source/appModules/bookshelf.py:43`, `nvda/source/appModules/bookshelf.py:1`. Built-in extension: app module over a web document; needs browse mode. Verbatim: not yet.
- [ ] **Application module `code`**: for the executables code, azuredatastudio, azuredatastudio-insiders, code - insiders. `nvda/source/appModules/code.py:31`, `nvda/source/appModules/code.py:1`. Built-in extension: app module over a Chromium document; needs browse mode. Verbatim: not yet. Its status bar search (`docs/design/traversal.md`, site 36; `nvda/source/appModules/code.py:37` to 58) is breadth-first from the root over `children`, skipping an object seen before, the answer the first whose role is status bar or whose IA2 `id` attribute holds "statusbar", ignoring case.
- [ ] **Application module `itunes`**: for the executables itunes. `nvda/source/appModules/itunes.py:23`, `nvda/source/appModules/itunes.py:1`. Built-in extension: app module over a WebKit document; needs browse mode. Verbatim: not yet.
- [ ] **Application module `thunderbird`**: for the executables thunderbird. `nvda/source/appModules/thunderbird.py:18`, `nvda/source/appModules/thunderbird.py:1`. Built-in extension: app module over Gecko; needs browse mode. Verbatim: not yet.
- [ ] **Application module `whatsapp_root`**: for the executables whatsapp_root. `nvda/source/appModules/whatsapp_root.py:12`, `nvda/source/appModules/whatsapp_root.py:1`. Built-in extension: browse mode off by default; a manifest declaration. Verbatim: not yet.
- [ ] **Application module `msedgewebview2`**: for the executables msedgewebview2. `nvda/source/appModules/msedgewebview2.py:1`. Core: names WebView2 hosts for the extension host, which extensions build on. Verbatim: not yet.

### Corrections to the NVDA documents

Statements in `docs/nvda/` that the pinned source contradicts, each corrected when this phase's design reads the document.

- [ ] [Process injection](../nvda/process-injection.md), lines 52 to 53: the helper registers one in-context hook for every event of the process (`nvda/nvdaHelper/remote/injection.cpp:159`), features registering callbacks in a table (`nvda/nvdaHelper/remote/inProcess.cpp:78`).
- [ ] Process injection, lines 54 to 56: the IAccessible2 proxies are registered unconditionally on each UI thread at its first focus or foreground event, except in suspendable and AppContainer processes (`nvda/nvdaHelper/remote/IA2Support.cpp:98`, `nvda/nvdaHelper/remote/IA2Support.cpp:147`).
- [ ] Process injection, lines 108 to 109: injection does cross into an AppContainer; the helper loads there and only then skips the IAccessible2 proxies (`nvda/nvdaHelper/remote/IA2Support.cpp:130`, `nvda/nvdaHelper/remote/IA2Support.cpp:164`).
- [ ] [Virtual buffers](../nvda/virtual-buffers.md): the change notice that "re-syncs open TextInfos", `_handleUpdate` that "re-anchors state", an RPC that can "activate a node", and a line read as "one cross-process call" are each wrong against the pin.
- [ ] [Browse mode](../nvda/browse-mode.md): NVDA+Space's script is misdescribed, and `autoFocusFocusableElements` does not exist at the pin.
- [ ] [IAccessible2](../nvda/ia2.md), lines 59 to 62: the in-process hook's events are misdescribed.

### Ruled not applicable

- **`event_show` on `IEFrameNotificationBar`**: it was shown. `nvda/source/NVDAObjects/IAccessible/__init__.py:2810`. Not applicable: Internet Explorer's frame is not on Windows 11. Verbatim: not yet.
- **`event_alert` on `IENotificationBar`**: it raised an alert. `nvda/source/NVDAObjects/IAccessible/__init__.py:2821`. Not applicable: Internet Explorer's frame is not on Windows 11. Verbatim: not yet.
- **`IEFrameNotificationBar` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2809`. Not applicable: Internet Explorer's frame is not on Windows 11. Verbatim: not yet.
- **`IENotificationBar` in `__init__`**: a kind of Dialog, IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2817`. Not applicable: Internet Explorer's frame is not on Windows 11. Verbatim: not yet.

## Verification

- Scenarios, each run live with NVDA for the reference speech and with Verbatim, which records its run: quick navigation by each element type, the elements list, find and find next, browse and focus mode switching (automatic on focus and caret, NVDA+Space, Escape), forms and pass-through keys, table navigation, say-all on page load, a live region announcing, a long description and annotation details, and a very large page answering before it has rendered.
- Live applications that need end-to-end scenarios before they count as supported: Firefox, Chrome, Edge, a WebView2 host, an HTML Help file (MSHTML), Adobe Acrobat Reader, Thunderbird and Visual Studio Code; a wxWidgets web view if an application using one can be installed on the runner.
- The real-API matrix cells this phase fills: the IAccessible2 column for every batch step, read, event and action browse mode uses (text, hypertext, relations, attributes, unique ids, document load and page events); the MSAA live-region event; UI Automation text ranges and the active text position for Chromium documents, plain and remote; MSHTML through MSAA.
- The page corpus measurement against NVDA, at the phase's end.

## Exit

Every item above checked or ruled; real browsing works day to day in Firefox, Chrome and Edge; the large-page scenario passes; the corpus report against NVDA is written. Each area's NVDA reference runs are retired once all NVDA functionality in it is implemented.

## Progress

Parity: 0 of 275 NVDA items in scope done, with 4 more ruled not applicable.

Absorbed roadmap items: 0 of 15. Document corrections: 0 of 6.

Out of scope: 9 rows (the application modules for Skype and for EdgeHTML Edge, discontinued applications).
