# Browse mode

The browse document: quick navigation, the elements list, find, the cursor and selection, table navigation, browse settings, browse mode over UI Automation, and live regions, MSAA's included.

Rules: NVDA's behaviour in [browse mode](../nvda/browse-mode.md), [virtual buffers](../nvda/virtual-buffers.md) and [ARIA and annotations](../nvda/aria-and-annotations.md). For now, a page that opens in Chrome or Edge, which Verbatim reads through UI Automation, is not said until the focus first moves in it, as in NVDA with its UI Automation setting for Chromium at "yes" and at its default (Dickson, 2026-12-25).

Designs:

- The browse document. Web pages are read as [ADR 0012](../../books/dev/src/reference/adr/0012-reading-web-pages.md) decides. Browse mode over UI Automation keeps as little cached state as it can, its commands querying the document live as NVDA's does (`nvda/source/UIAHandler/browseMode.py`). A built-in rule that decides which text a page has, or what a quick navigation key finds, must reach the helper, which lays out the text and searches it inside the browser before Core sees either (NVDA hands its searches over at `nvda/source/virtualBuffers/gecko_ia2.py:493`).
- The text interface over documents and their fields, after [the text interface](../design/rewrite/text-interface.md).
- Live regions: `EVENT_OBJECT_LIVEREGIONCHANGED` through the listener and Core with NVDA's repeat suppression, and IAccessible2 live regions through the helper.
  - A live region in a tab that is not in front is not spoken. Firefox gives all its tabs one window, so the region's page is compared with the page in front; without this, background tabs speak over the one being read (`nvda/nvdaHelper/remote/ia2LiveRegions.cpp:152`).
  - A text that can be edited is never a live region, whatever its author wrote; without this, typing in it is echoed with echo off (`nvda/nvdaHelper/remote/ia2LiveRegions.cpp:163`).
  - A rule refuses a live region by the controls around it, as one can already by what the event carries: `live-text-repeats-the-selection` and `clipboard-live-region` in [the rules to port](../porting/rules/readme.md), without which Visual Studio says each completion twice and an entry is said as the clipboard history closes. Until then a file with such a rule is refused as it loads (Dickson, 2026-12-30).

Waiting for Dickson: each new batch step for live regions and document reads.

## The work

### Browse mode's own work

- [ ] Focusing a `role=application` element announces the labels of the regions and groupings it enters, as NVDA does.
- [ ] The text of a web (ARIA) dialog, such as one named "Ask dialog", and of a web tab panel is not read out with its focus, where NVDA leaves it out (Dickson, 2026-12-25). NVDA's `Dialog` class makes `getDialogText` the description (`nvda/source/NVDAObjects/behaviors.py:93` and 189), and NVDA takes that class off an IAccessible2 dialog or property page whose `xml-roles` has `dialog` or `tabpanel` (`nvda/source/NVDAObjects/IAccessible/ia2Web.py:526`), and off an MSHTML dialog whose ARIA role is `dialog` (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:562`).
- [ ] Document attributes whose names are not valid XML are dropped.
- [ ] Interaction before a very large page has fully rendered: commands answer while it loads.
- [ ] Scan mode over an ordinary application: the same document projection over a window that is not a web document (Verbatim's own).
- [ ] The order of the web's reading: the live reader and the live search first, then the measurement below, then the cache.
- [ ] How often a key meets a stopped browser, measured early, as soon as a line can be read live: real key presses, from the key to the speech, on the four pages of the corpus while they load and while they change, in Firefox, Chrome and Edge. NVDA is timed beside it, its second key in a stop too, since its first speaks from its copy. If keys often wait over 100 ms, what to do goes to Dickson with the figures; the cache of [ADR 0012](../../books/dev/src/reference/adr/0012-reading-web-pages.md) holds no states or formatting, so a line cannot be read from it as it stands.
- [ ] A fixed corpus of pages measured against NVDA for speed and speech, at parity or consciously accepted near it. The one-page HTML standard (192,677 elements) is the main page, being the most punishing; Wikipedia's World War I article, the ARIA specification and German Wikipedia's list of Tatort episodes, with its table of 1,351 rows, are the smaller samples that show how the time grows with a page. All are saved copies served locally, with the credit and notice their licences ask for (Dickson, 2026-12-24). What is timed is what the user waits, from the key to the speech, the browser's own part included.
- [ ] The corrections NVDA makes to what a page's elements are said to be, split between Core and built-in rules as [the rules of extensions](../design/extension-rules.md), "Rules in documents", lists. The design draws the exact line, and brings to Dickson the form by which a rule applies to a page's text.
- [ ] The text of a page, as the helper lays it out:
  - A picture that its page marks as maths is read as a picture; without this, its alternative text is lost (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:621`).
  - A control marked as presentation is left out even if it can take the focus, since Firefox does not hide it itself; without this, a control is read that the author took away (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:709`).
  - An element inside a line, by its `display` attribute (`inline`, `inline-block` or `inline-flex`), starts no line of its own; without this, each mention of a person in a chat such as Matrix's stands on a line alone (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:695`).
  - A label counts as visible only if it has text that can be read; without this, a control whose label holds only hidden parts loses its name (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:290`).
  - Characters for private use, which icon fonts draw as pictures, are cut from both ends of a text, and those cut from the start are counted for the caret's position. Without this, a link that is one icon is read as an unknown character, and its title or address is never used (`nvda/nvdaHelper/vbufBase/storage.cpp:595`, `nvda/nvdaHelper/vbufBase/utils.cpp:157`).
  - A line is answered as [the one list of controls and runs](../../books/dev/src/explanation/design/text-with-formatting.md), in a message of the helper's own. The outpost checks every bound and offset in it before it makes a chunk, since the browser may be hostile (X8).
  - What counts as a page's text, such as a button's name shown as its text, is the helper's to decide, because line lengths and positions depend on it.
  - A control is named by its window and unique id, and the outpost fetches its object only when a later step uses it. Whether a large ancestor ends in the line would need its length, so its end is answered `Unread`.
  - What NVDA's buffer alone fills is answered here: `isHidden`, `labelledByContent`, `descriptionIsContent`, where a description came from, the error message and the long description.
- [ ] Visual Studio Code used beside Firefox and Chrome for every build of the web rules and of browse mode, since it shows Chromium's controls under a window of its own (Dickson, 2026-12-25). Its items are below; its status bar is in [other browse documents](browse-documents.md).
- [ ] The rules on Chromium's controls tried in their programs: `web-block-quote` and `aria-dialog-has-no-text` in Chrome, and `web-figure` and `chromium-toggle-button-not-checkable` in Chrome and Visual Studio Code. They ask for `backend = "msaa"`, and Verbatim reads Chrome's pages through UI Automation today, so until they are tried they ship with a comment that says `Unverified`.
- [ ] The editable state of IAccessible2 and MSHTML objects counted for typed-character echo "only in edit controls" (`nvda/source/speech/speech.py:1438`).
- [ ] Firefox frames: `accParent` gives nothing for the document of a frame in the same process, so the focus ancestry ends there and what surrounds the frame is not said as you enter it. NVDA then asks for the relation `NODE_CHILD_OF` (`nvda/source/NVDAObjects/IAccessible/mozilla.py:179`), which Verbatim does not have.

The roadmap's Alt+Up and Alt+Down by control, native selection mode, quick navigation to clickable elements and the Find dialog's history are the NVDA items `collapseOrExpandControl`, `toggleNativeAppSelectionMode`, `nextClickable` and `virtualBuffers.findHistory` below.

### Visual Studio Code

- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/code.py:118`. It gives a control that cannot be edited its name as its text (`nvda/source/appModules/code.py:125`), to get round a fault of Visual Studio Code's, once the text phase has settled how a rule chooses a control's reader; and it turns off sentence navigation in the editor.
- [ ] **`VSCodeDocument` in `code`**: a kind of Document. `nvda/source/appModules/code.py:97`, `nvda/source/appModules/code.py:19`. Its root document must not be browsed: a control action that refuses browse mode for one document, matched by `attributes`, comes with this phase, brought to Dickson with the design.
- [ ] **Application module `code`**: for the executables code, azuredatastudio, azuredatastudio-insiders, code - insiders. `nvda/source/appModules/code.py:31`, `nvda/source/appModules/code.py:1`.

### Browse mode

- [ ] **`event_treeInterceptor_gainFocus` on `BrowseModeTreeInterceptor`**: the browse mode document gains the focus. `nvda/source/browseMode.py:319`.
- [ ] **`trapNonCommandGesture`** `nvda/source/browseMode.py:441`.
- [ ] **`toggleSingleLetterNav` (`BrowseModeTreeInterceptor`)**: Toggles single letter navigation on and off. `nvda/source/browseMode.py:464`.
- [ ] **`elementsList` (`BrowseModeTreeInterceptor`)**: Lists various types of elements in this document. `nvda/source/browseMode.py:672`.
- [ ] **`activatePosition` (`BrowseModeTreeInterceptor`)**: Activates the current object in the document. `nvda/source/browseMode.py:738`.
- [ ] **`passThrough` (`BrowseModeTreeInterceptor`)** `nvda/source/browseMode.py:766`. The key is sent only after the element has the focus and the events waiting have been handled; without this, a context menu opened on a link in Edge loses its first item (`nvda/source/browseMode.py:766` to 769, issue 15309).
- [ ] **`disablePassThrough` (`BrowseModeTreeInterceptor`)** `nvda/source/browseMode.py:771`.
- [ ] **`nextBrowseElement` and `prevBrowseElement` (`BrowseModeTreeInterceptor`) (ts(browse):flickDown; ts(browse):flickUp)**: Selects the next element type for browse mode touch navigation; Selects the previous element type for browse mode touch navigation. `nvda/source/browseMode.py:830`, `nvda/source/browseMode.py:849`.
- [ ] **`nextSelectedElement` and `prevSelectedElement` (`BrowseModeTreeInterceptor`) (ts(browse):flickRight; ts(browse):flickLeft)**: Moves to the next element of the selected type in browse mode touch navigation; Moves to the previous element of the selected type in browse mode touch navigation. `nvda/source/browseMode.py:868`, `nvda/source/browseMode.py:885`.
- [ ] **`event_treeInterceptor_gainFocus` on `BrowseModeDocumentTreeInterceptor`**: the browse mode document gains the focus. `nvda/source/browseMode.py:1859`.
- [ ] **`event_caret` on `BrowseModeDocumentTreeInterceptor`**: the caret moved. `nvda/source/browseMode.py:1921`.
- [ ] **`activateLongDesc`**: Shows the long description at this position if one is found. `nvda/source/browseMode.py:2001`.
- [ ] **`event_caretMovementFailed` on `BrowseModeDocumentTreeInterceptor`**: a caret key moved nothing, at the document's edge. `nvda/source/browseMode.py:2017`.
- [ ] **`collapseOrExpandControl`** `nvda/source/browseMode.py:2046`. The key is sent 100 ms after the control is given the focus, and a control that was collapsed is remembered, so that the next focus on it ends focus mode; without this, focus mode stays on after a web combo box is closed (`nvda/source/browseMode.py:2048` to 2065 and 2234, issues 14611 and 15653).
- [ ] **`tab` (`BrowseModeDocumentTreeInterceptor`)** `nvda/source/browseMode.py:2172`.
- [ ] **`shiftTab` (`BrowseModeDocumentTreeInterceptor`)** `nvda/source/browseMode.py:2176`.
- [ ] **`event_focusEntered` on `BrowseModeDocumentTreeInterceptor`**: the focus entered it. `nvda/source/browseMode.py:2180`.
- [ ] **`event_gainFocus` on `BrowseModeDocumentTreeInterceptor`**: what is said and done when it gains the focus. `nvda/source/browseMode.py:2221`. Traversal: typed-protocol site 31. Where the control that had the focus is dead, the new focus is always spoken, even if it looks like the one that NVDA was about to focus itself; without this, a page that replaces the focused control says nothing (`nvda/source/browseMode.py:2263` to 2294, issues 12147 and 12528). The reading position follows the focus only where the reader keeps that position itself. Where the application moves its own caret, as Word and mail messages do, it is left alone; without this, Tab stays on one link in a message (`nvda/source/browseMode.py:2328`, `nvda/source/cursorManager.py:188`, issue 15234). A read-only control starts no focus mode, but a read-only list item that has the focus, in a list that can take it, does; without this, the arrow keys do not reach Slack's messages or Edge's downloads (`nvda/source/browseMode.py:401` to 411, issue 13221).
- [ ] **`moveToStartOfContainer` (`BrowseModeDocumentTreeInterceptor`)**: Moves to the start of the container element, such as a list or table. `nvda/source/browseMode.py:2538`. Local layouts generated.
- [ ] **`movePastEndOfContainer` (`BrowseModeDocumentTreeInterceptor`)**: Moves past the end of the container element, such as a list or table. `nvda/source/browseMode.py:2559`. Local layouts generated.
- [ ] **`toggleScreenLayout` (`BrowseModeDocumentTreeInterceptor`)**: Toggles on and off if the screen layout is preserved while rendering the document content. `nvda/source/browseMode.py:2923`.
- [ ] **`toggleNativeAppSelectionMode` (`BrowseModeDocumentTreeInterceptor`)**: Toggles native selection mode on and off. `nvda/source/browseMode.py:2956`.
- [ ] **`moveToParentTreeInterceptor`**: Moves the focus out of the current embedded object and into the document that contains it. `nvda/source/globalCommands.py:2547`. Traversal: typed-protocol site 11.
- [ ] **`toggleVirtualBufferPassThrough`**: Toggles between browse mode and focus mode. `nvda/source/globalCommands.py:2575`.
- [ ] **`showFormattingAtReview`**: Presents, in browse mode, formatting info for the current review cursor position. `nvda/source/globalCommands.py:2781`.
- [ ] **`showFormattingAtCaret`**: Presents, in browse mode, formatting info for the text under the caret. `nvda/source/globalCommands.py:2815`.
- [ ] **`reportDetailsSummary`**: Report summary of any annotation details at the system caret. `nvda/source/globalCommands.py:2891`.
- [ ] **`reportLinkDestination`**: Report the destination URL of the link at the position of caret or focus. `nvda/source/globalCommands.py:4540`. For a picture inside a link, the address is the picture's own value in Firefox and its parent link's in Chromium; without this, the command says that a picture is no link (`nvda/source/textInfos/__init__.py:754` to 769, issue 14779).
- [ ] **`reportLinkDestinationInWindow`**: Displays the destination URL of the link at the position of caret or focus in a window, instead of just speaking it. `nvda/source/globalCommands.py:4600`.
- [ ] **`event_documentLoadComplete` on `VirtualBuffer`**: the document finished loading. `nvda/source/virtualBuffers/__init__.py:613`. A Chromium document can be empty as its focus comes. NVDA then says nothing and does not count it as the page's first focus, and the title, the place and say-all come at this event; without this, only "document" is said and say-all does not start (`nvda/source/virtualBuffers/__init__.py:602` and 613, issue 13571).
- [ ] **`refreshBuffer` (`VirtualBuffer`)**: Refreshes the document content. `nvda/source/virtualBuffers/__init__.py:686`.
- [ ] **`nextHeading` and `previousHeading` (`BrowseModeTreeInterceptor`) (h; shift+h)**: moves to the next heading; moves to the previous heading. `nvda/source/browseMode.py:917`.
- [ ] **`nextHeading1` and `previousHeading1` (`BrowseModeTreeInterceptor`) (1; shift+1)**: Moves to the next heading at level 1; Moves to the previous heading at level 1. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading2` and `previousHeading2` (`BrowseModeTreeInterceptor`) (2; shift+2)**: Moves to the next heading at level 2; Moves to the previous heading at level 2. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading3` and `previousHeading3` (`BrowseModeTreeInterceptor`) (3; shift+3)**: Moves to the next heading at level 3; Moves to the previous heading at level 3. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading4` and `previousHeading4` (`BrowseModeTreeInterceptor`) (4; shift+4)**: Moves to the next heading at level 4; Moves to the previous heading at level 4. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading5` and `previousHeading5` (`BrowseModeTreeInterceptor`) (5; shift+5)**: Moves to the next heading at level 5; Moves to the previous heading at level 5. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading6` and `previousHeading6` (`BrowseModeTreeInterceptor`) (6; shift+6)**: Moves to the next heading at level 6; Moves to the previous heading at level 6. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading7` and `previousHeading7` (`BrowseModeTreeInterceptor`) (7; shift+7)**: Moves to the next heading at level 7; Moves to the previous heading at level 7. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading8` and `previousHeading8` (`BrowseModeTreeInterceptor`) (8; shift+8)**: Moves to the next heading at level 8; Moves to the previous heading at level 8. `nvda/source/browseMode.py:931`.
- [ ] **`nextHeading9` and `previousHeading9` (`BrowseModeTreeInterceptor`) (9; shift+9)**: Moves to the next heading at level 9; Moves to the previous heading at level 9. `nvda/source/browseMode.py:931`.
- [ ] **`nextTable` and `previousTable` (`BrowseModeTreeInterceptor`) (t; shift+t)**: moves to the next table; moves to the previous table. `nvda/source/browseMode.py:932`.
- [ ] **`nextLink` and `previousLink` (`BrowseModeTreeInterceptor`) (k; shift+k)**: moves to the next link; moves to the previous link. `nvda/source/browseMode.py:947`.
- [ ] **`nextVisitedLink` and `previousVisitedLink` (`BrowseModeTreeInterceptor`) (v; shift+v)**: moves to the next visited link; moves to the previous visited link. `nvda/source/browseMode.py:961`.
- [ ] **`nextUnvisitedLink` and `previousUnvisitedLink` (`BrowseModeTreeInterceptor`) (u; shift+u)**: moves to the next unvisited link; moves to the previous unvisited link. `nvda/source/browseMode.py:975`.
- [ ] **`nextFormField` and `previousFormField` (`BrowseModeTreeInterceptor`) (f; shift+f)**: moves to the next form field; moves to the previous form field. `nvda/source/browseMode.py:989`.
- [ ] **`nextList` and `previousList` (`BrowseModeTreeInterceptor`) (l; shift+l)**: moves to the next list; moves to the previous list. `nvda/source/browseMode.py:1003`.
- [ ] **`nextListItem` and `previousListItem` (`BrowseModeTreeInterceptor`) (i; shift+i)**: moves to the next list item; moves to the previous list item. `nvda/source/browseMode.py:1018`.
- [ ] **`nextButton` and `previousButton` (`BrowseModeTreeInterceptor`) (b; shift+b)**: moves to the next button; moves to the previous button. `nvda/source/browseMode.py:1032`.
- [ ] **`nextEdit` and `previousEdit` (`BrowseModeTreeInterceptor`) (e; shift+e)**: moves to the next edit field; moves to the previous edit field. `nvda/source/browseMode.py:1046`.
- [ ] **`nextFrame` and `previousFrame` (`BrowseModeTreeInterceptor`) (m; shift+m)**: moves to the next frame; moves to the previous frame. `nvda/source/browseMode.py:1061`.
- [ ] **`nextSeparator` and `previousSeparator` (`BrowseModeTreeInterceptor`) (s; shift+s)**: moves to the next separator; moves to the previous separator. `nvda/source/browseMode.py:1076`.
- [ ] **`nextRadioButton` and `previousRadioButton` (`BrowseModeTreeInterceptor`) (r; shift+r)**: moves to the next radio button; moves to the previous radio button. `nvda/source/browseMode.py:1090`.
- [ ] **`nextComboBox` and `previousComboBox` (`BrowseModeTreeInterceptor`) (c; shift+c)**: moves to the next combo box; moves to the previous combo box. `nvda/source/browseMode.py:1104`.
- [ ] **`nextCheckBox` and `previousCheckBox` (`BrowseModeTreeInterceptor`) (x; shift+x)**: moves to the next check box; moves to the previous check box. `nvda/source/browseMode.py:1118`.
- [ ] **`nextGraphic` and `previousGraphic` (`BrowseModeTreeInterceptor`) (g; shift+g)**: moves to the next graphic; moves to the previous graphic. `nvda/source/browseMode.py:1132`.
- [ ] **`nextBlockQuote` and `previousBlockQuote` (`BrowseModeTreeInterceptor`) (q; shift+q)**: moves to the next block quote; moves to the previous block quote. `nvda/source/browseMode.py:1146`.
- [ ] **`nextNotLinkBlock` and `previousNotLinkBlock` (`BrowseModeTreeInterceptor`) (n; shift+n)**: skips forward past a block of links; skips backward past a block of links. `nvda/source/browseMode.py:1160`.
- [ ] **`nextLandmark` and `previousLandmark` (`BrowseModeTreeInterceptor`) (d; shift+d)**: moves to the next landmark; moves to the previous landmark. `nvda/source/browseMode.py:1175`.
- [ ] **`nextEmbeddedObject` and `previousEmbeddedObject` (`BrowseModeTreeInterceptor`) (o; shift+o)**: moves to the next embedded object; moves to the previous embedded object. `nvda/source/browseMode.py:1190`.
- [ ] **`nextAnnotation` and `previousAnnotation` (`BrowseModeTreeInterceptor`) (a; shift+a)**: moves to the next annotation; moves to the previous annotation. `nvda/source/browseMode.py:1204`.
- [ ] **`nextError` and `previousError` (`BrowseModeTreeInterceptor`) (w; shift+w)**: moves to the next error; moves to the previous error. `nvda/source/browseMode.py:1218`.
- [ ] **`nextSlider` and `previousSlider` (`BrowseModeTreeInterceptor`)**: moves to the next slider; moves to the previous slider. `nvda/source/browseMode.py:1232`.
- [ ] **`nextClickable` and `previousClickable` (`BrowseModeTreeInterceptor`)**: moves to the next clickable element; moves to the previous clickable element. `nvda/source/browseMode.py:1246`.
- [ ] **`nextArticle` and `previousArticle` (`BrowseModeTreeInterceptor`)**: moves to the next article; moves to the previous article. `nvda/source/browseMode.py:1261`.
- [ ] **`nextGrouping` and `previousGrouping` (`BrowseModeTreeInterceptor`)**: moves to the next grouping; moves to the previous grouping. `nvda/source/browseMode.py:1275`.
- [ ] **`nextTab` and `previousTab` (`BrowseModeTreeInterceptor`)**: moves to the next tab; moves to the previous tab. `nvda/source/browseMode.py:1289`.
- [ ] **`nextFigure` and `previousFigure` (`BrowseModeTreeInterceptor`)**: moves to the next figure; moves to the previous figure. `nvda/source/browseMode.py:1303`.
- [ ] **`nextMenuItem` and `previousMenuItem` (`BrowseModeTreeInterceptor`)**: moves to the next menu item; moves to the previous menu item. `nvda/source/browseMode.py:1317`.
- [ ] **`nextToggleButton` and `previousToggleButton` (`BrowseModeTreeInterceptor`)**: moves to the next toggle button; moves to the previous toggle button. `nvda/source/browseMode.py:1331`.
- [ ] **`nextProgressBar` and `previousProgressBar` (`BrowseModeTreeInterceptor`)**: moves to the next progress bar; moves to the previous progress bar. `nvda/source/browseMode.py:1345`.
- [ ] **`nextMath` and `previousMath` (`BrowseModeTreeInterceptor`)**: moves to the next math formula; moves to the previous math formula. `nvda/source/browseMode.py:1359`.
- [ ] **`nextTextParagraph` and `previousTextParagraph` (`BrowseModeTreeInterceptor`) (p; shift+p)**: moves to the next text paragraph; moves to the previous text paragraph. `nvda/source/browseMode.py:1373`. For every program, a move that does not advance is no move; without this, the key stays on the last paragraph for ever (`nvda/source/browseMode.py:2795`). In a Kindle book, whose text cannot be moved by paragraph, the key says "Not supported in this document" (`nvda/source/browseMode.py:2774`, issue 16570). At Word's last character the range cannot be collapsed to its end, and that failure counts as no move; without this, the key gives an error at the end of a document in place of "no next text paragraph" (`nvda/source/browseMode.py:2783`).
- [ ] **`nextVerticalParagraph` and `previousVerticalParagraph` (`BrowseModeTreeInterceptor`)**: moves to the next vertically aligned paragraph; moves to the previous vertically aligned paragraph. `nvda/source/browseMode.py:1388`.
- [ ] **`nextSameStyle` and `previousSameStyle` (`BrowseModeTreeInterceptor`)**: moves to the next same style text; moves to the previous same style text. `nvda/source/browseMode.py:1403`. In Word and in Outlook's messages, through either interface, this key and the one for a different style only say "Not supported in this document", for faults and for speed (`nvda/source/NVDAObjects/window/winword.py:1640`, `nvda/source/NVDAObjects/UIA/wordDocument.py:1016`, `nvda/source/appModules/outlook.py:715`). NVDA's code that leaves a link's colour out of the comparison in Word is therefore never reached there (`nvda/source/browseMode.py:2668`).
- [ ] **`nextDifferentStyle` and `previousDifferentStyle` (`BrowseModeTreeInterceptor`)**: moves to the next different style text; moves to the previous different style text. `nvda/source/browseMode.py:1417`.
- [ ] **`nextReference` and `previousReference` (`BrowseModeTreeInterceptor`)**: moves to the next reference; moves to the previous reference. `nvda/source/browseMode.py:1431`.
- [ ] **`` in `__init__`** `nvda/source/NVDAObjects/__init__.py:421`.
- [ ] **`VBufStorage_findMatch_word` in `__init__`**: a kind of str. `nvda/source/virtualBuffers/__init__.py:42`.
- [ ] **`VirtualBufferQuickNavItem` in `__init__`**: a kind of browseMode.TextInfoQuickNavItem. `nvda/source/virtualBuffers/__init__.py:97`.
- [ ] **`VirtualBufferTextInfo` in `__init__`**: a kind of browseMode.BrowseModeDocumentTextInfo, textInfos.offsets.OffsetsTextInfo. `nvda/source/virtualBuffers/__init__.py:154`.
- [ ] **`VirtualBuffer` in `__init__`**: a kind of browseMode.BrowseModeDocumentTreeInterceptor. `nvda/source/virtualBuffers/__init__.py:512`.
- [ ] **Dialog `ElementsListDialog`** `nvda/source/browseMode.py:1454`.
- [ ] **Dialog `HtmlMessageDialog`** `nvda/source/gui/message.py:1203`.
- [ ] `reviewMode_next`: Switches to the next review mode (e.g. object, document or screen) and positions the review position at the point of the navigator object. `nvda/source/globalCommands.py:1455`. Traversal: typed-protocol site 12. Built here with document review, the first mode beside object review.
- [ ] `reviewMode_previous`: Switches to the previous review mode (e.g. object, document or screen) and positions the review position at the point of the navigator object. `nvda/source/globalCommands.py:1476`.

### The browse mode cursor, find and selection

- [ ] **`find` (`CursorManager`)**: find a text string from the current cursor position. `nvda/source/cursorManager.py:324`. Local layouts generated.
- [ ] **`findNext` (`CursorManager`)**: find the next occurrence of the previously entered text string from the current cursor's position. `nvda/source/cursorManager.py:360`. Local layouts generated.
- [ ] **`findPrevious` (`CursorManager`)**: find the previous occurrence of the previously entered text string from the current cursor's position. `nvda/source/cursorManager.py:378`. Local layouts generated.
- [ ] **`moveByPage_forward` and `moveByPage_back` (`CursorManager`) (pageUp; pageDown)** `nvda/source/cursorManager.py:389`, `nvda/source/cursorManager.py:399`.
- [ ] **`moveByCharacter_forward` and `moveByCharacter_back` (`CursorManager`) (leftArrow; rightArrow)** `nvda/source/cursorManager.py:409`, `nvda/source/cursorManager.py:418`.
- [ ] **`moveByWord_forward` and `moveByWord_back` (`CursorManager`) (control+leftArrow; control+rightArrow)** `nvda/source/cursorManager.py:427`, `nvda/source/cursorManager.py:436`. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] **`moveByLine_forward` and `moveByLine_back` (`CursorManager`) (upArrow; downArrow)** `nvda/source/cursorManager.py:439`, `nvda/source/cursorManager.py:444`.
- [ ] **`moveBySentence_forward` and `moveBySentence_back` (`CursorManager`) (alt+upArrow; alt+downArrow)** `nvda/source/cursorManager.py:461`, `nvda/source/cursorManager.py:466`.
- [ ] **`moveByParagraph_forward` and `moveByParagraph_back` (`CursorManager`) (control+upArrow; control+downArrow)** `nvda/source/cursorManager.py:497`, `nvda/source/cursorManager.py:502`.
- [ ] **`startOfLine` (`CursorManager`)** `nvda/source/cursorManager.py:507`.
- [ ] **`endOfLine` (`CursorManager`)** `nvda/source/cursorManager.py:516`.
- [ ] **`topOfDocument` (`CursorManager`)** `nvda/source/cursorManager.py:526`.
- [ ] **`bottomOfDocument` (`CursorManager`)** `nvda/source/cursorManager.py:529`.
- [ ] **`selectCharacter_forward` and `selectCharacter_back` (`CursorManager`) (shift+rightArrow; shift+leftArrow)** `nvda/source/cursorManager.py:595`, `nvda/source/cursorManager.py:598`.
- [ ] **`selectWord_forward` and `selectWord_back` (`CursorManager`) (shift+control+rightArrow; shift+control+leftArrow)** `nvda/source/cursorManager.py:601`, `nvda/source/cursorManager.py:604`. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.
- [ ] **`selectLine_forward` and `selectLine_back` (`CursorManager`) (shift+downArrow; shift+upArrow)** `nvda/source/cursorManager.py:607`, `nvda/source/cursorManager.py:610`.
- [ ] **`selectPage_forward` and `selectPage_back` (`CursorManager`) (shift+pageDown; shift+pageUp)** `nvda/source/cursorManager.py:613`, `nvda/source/cursorManager.py:619`.
- [ ] **`selectParagraph_forward` and `selectParagraph_back` (`CursorManager`) (shift+control+downArrow; shift+control+upArrow)** `nvda/source/cursorManager.py:625`, `nvda/source/cursorManager.py:628`.
- [ ] **`selectToBeginningOfLine` (`CursorManager`)** `nvda/source/cursorManager.py:631`.
- [ ] **`selectToEndOfLine` (`CursorManager`)** `nvda/source/cursorManager.py:641`.
- [ ] **`selectToTopOfDocument` (`CursorManager`)** `nvda/source/cursorManager.py:647`.
- [ ] **`selectToBottomOfDocument` (`CursorManager`)** `nvda/source/cursorManager.py:650`.
- [ ] **`selectAll` (`CursorManager`)** `nvda/source/cursorManager.py:657`.
- [ ] **`copyToClipboard` (`CursorManager`)** `nvda/source/cursorManager.py:679`.
- [ ] **Dialog `FindDialog`** `nvda/source/cursorManager.py:43`.

### Table navigation in documents

- [ ] **`nextRow` (`DocumentWithTableNavigation`)**: moves to the next table row. `nvda/source/documentBase.py:491`. A table keeps its id though it tells no rows and columns, but it is not taken as the table of what it holds; without this, a table inside it is ignored and the table commands do not work there (`nvda/nvdaHelper/vbufBackends/gecko_ia2/gecko_ia2.cpp:934` to 967, issue 12359).
- [ ] **`previousRow` (`DocumentWithTableNavigation`)**: moves to the previous table row. `nvda/source/documentBase.py:497`.
- [ ] **`nextColumn` (`DocumentWithTableNavigation`)**: moves to the next table column. `nvda/source/documentBase.py:503`.
- [ ] **`previousColumn` (`DocumentWithTableNavigation`)**: moves to the previous table column. `nvda/source/documentBase.py:509`.
- [ ] **`firstRow` (`DocumentWithTableNavigation`)**: moves to the first table row. `nvda/source/documentBase.py:515`.
- [ ] **`lastRow` (`DocumentWithTableNavigation`)**: moves to the last table row. `nvda/source/documentBase.py:521`.
- [ ] **`firstColumn` (`DocumentWithTableNavigation`)**: moves to the first table column. `nvda/source/documentBase.py:527`.
- [ ] **`lastColumn` (`DocumentWithTableNavigation`)**: moves to the last table column. `nvda/source/documentBase.py:533`.
- [ ] **`sayAllRow` (`DocumentWithTableNavigation`)**: Reads the row horizontally from the current cell rightwards to the last cell in the row. `nvda/source/documentBase.py:539`.
- [ ] **`sayAllColumn` (`DocumentWithTableNavigation`)**: Reads the column vertically from the current cell downwards to the last cell in the column. `nvda/source/documentBase.py:548`.
- [ ] **`speakRow` (`DocumentWithTableNavigation`)**: Reads the current row horizontally from left to right without moving the system caret. `nvda/source/documentBase.py:557`.
- [ ] **`speakColumn` (`DocumentWithTableNavigation`)**: Reads the current column vertically from top to bottom without moving the system caret. `nvda/source/documentBase.py:566`.
- [ ] **`toggleIncludeLayoutTables`**: Toggles on and off the inclusion of layout tables in browse mode. `nvda/source/documentBase.py:575`.

### Browse mode settings

- [ ] **`activateBrowseModeDialog`**: Shows NVDA's browse mode settings. `nvda/source/globalCommands.py:3600`.
- [ ] **Setting `virtualBuffers.maxLineLength`**: default integer(default=100). `nvda/source/config/configSpec.py:216`. Generated.
- [ ] **Setting `virtualBuffers.linesPerPage`**: default integer(default=25). `nvda/source/config/configSpec.py:217`. Generated.
- [ ] **Setting `virtualBuffers.useScreenLayout`**: default boolean(default=True). `nvda/source/config/configSpec.py:218`. Generated.
- [ ] **Setting `virtualBuffers.autoPassThroughOnFocusChange`**: default boolean(default=true). `nvda/source/config/configSpec.py:219`. Generated.
- [ ] **Setting `virtualBuffers.autoPassThroughOnCaretMove`**: default boolean(default=false). `nvda/source/config/configSpec.py:220`. Generated.
- [ ] **Setting `virtualBuffers.passThroughAudioIndication`**: default boolean(default=true). `nvda/source/config/configSpec.py:221`. Generated.
- [ ] **Setting `virtualBuffers.autoSayAllOnPageLoad`**: default boolean(default=true). `nvda/source/config/configSpec.py:222`. Generated.
- [ ] **Setting `virtualBuffers.trapNonCommandGestures`**: default boolean(default=true). `nvda/source/config/configSpec.py:223`. Generated.
- [ ] **Setting `virtualBuffers.enableOnPageLoad`**: default boolean(default=true). `nvda/source/config/configSpec.py:224`. Generated.
- [ ] **Setting `virtualBuffers.loadChromiumVBufOnBusyState`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled"). `nvda/source/config/configSpec.py:225`. Generated.
- [ ] **Setting `virtualBuffers.textParagraphRegex`**: default string(default="{configDefaults.DEFAULT_TEXT_PARAGRAPH_REGEX}"). `nvda/source/config/configSpec.py:226`. Generated.
- [ ] **Setting `virtualBuffers.browseModeTouchNavigationElements`**: default string_list(default=list("heading", "link", "formField", "list", "table")). `nvda/source/config/configSpec.py:228`. Generated.
- [ ] **Setting `virtualBuffers.findHistory`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled"). `nvda/source/config/configSpec.py:229`. Generated.
- [ ] **Setting `virtualBuffers.nativeSelectionMode`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="disabled"). `nvda/source/config/configSpec.py:230`. Generated.
- [ ] **Setting `UIA.allowInChromium`**: default integer(0, 3, default=0). `nvda/source/config/configSpec.py:306`. Generated.
- [ ] **Setting `annotations.reportDetails`**: default boolean(default=true). `nvda/source/config/configSpec.py:312`. Generated. Chrome ignores the limit on how many related objects are asked for, so Verbatim limits the answer itself (`nvda/source/NVDAObjects/IAccessible/__init__.py:1875`, 1944).
- [ ] **Setting `annotations.reportAriaDescription`**: default boolean(default=true). `nvda/source/config/configSpec.py:313`. Generated. In a page's text a description is said as an annotation only if `aria-description` gave it, and any other, such as a `title`, only on a focus or by quick navigation with the general setting for descriptions on; without this, titles are spoken all the time (`nvda/source/speech/speech.py:2325` to 2355). Firefox does not say where a description came from: [the rules of extensions](../design/extension-rules.md) say how it is told.
- [ ] **Settings panel `BrowseModePanel`**: the "Browse Mode" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:2600`.

### Browse mode over UI Automation

- [ ] **`event_UIA_activeTextPositionChanged` on `UIABrowseModeDocument`**: the active text position moved, such as to a same-page link's target. `nvda/source/UIAHandler/browseMode.py:509`. The listener tells Core of the event without its text range, which no other process can use; how the range crosses is designed here. Such a document has no remembered place to go back to, since a UI Automation range belongs to one loading of the page; without this exception, a dead range is used after Back (`nvda/source/UIAHandler/browseMode.py:504`).
- [ ] **`ChromiumUIATextInfo` in `chromium`**: a kind of web.UIAWebTextInfo. `nvda/source/NVDAObjects/UIA/chromium.py:18`. A combo box's value is its text, a table without the table pattern is layout, a heading is said once, and a control's name is always said (`nvda/source/NVDAObjects/UIA/chromium.py:34` to 63). An empty document has no line; without this, a line is said that is not there (`nvda/source/NVDAObjects/UIA/chromium.py:20`).
- [ ] **`ChromiumUIA` in `chromium`**: a kind of web.UIAWeb. `nvda/source/NVDAObjects/UIA/chromium.py:67`.
- [ ] **`ChromiumUIATreeInterceptor` in `chromium`**: a kind of web.UIAWebTreeInterceptor. `nvda/source/NVDAObjects/UIA/chromium.py:77`.
- [ ] **`ChromiumUIADocument` in `chromium`**: a kind of ChromiumUIA. `nvda/source/NVDAObjects/UIA/chromium.py:85`.
- [ ] **`UIAWebTextInfo` in `web`**: a kind of UIATextInfo. `nvda/source/NVDAObjects/UIA/web.py:79`. Traversal: typed-protocol site 29. A list's item count in its control field is the control view's first child's `SizeOfSet` (site 35; `nvda/source/NVDAObjects/UIA/web.py:254` to 259). An element whose name its author gave, as by `aria-label`, or whose text is blank, is one stop for a move by any unit in either direction: before each step the range goes to the element's last character, or to its start for a move back. Without this, Right Arrow stays on such a button once for each hidden character (`nvda/source/NVDAObjects/UIA/web.py:137`, 165 and 183). Of the read of its text ([text read with its controls and formatting](../../books/dev/src/explanation/design/text-with-formatting.md)):
  - `ReadRangeWithFormatting`, approved (Dickson, 2026-12-25), reads a whole link or table cell. It has the subject, the ends and `through` of a `ReadRange`, then the formatting and the control properties asked, and answers the text, whether it was cut, and the list. It is cut by a chunk's limits, not by the 1 MB of a plain range, and gives no count of characters.
  - In Edge, `GetChildren` of a range over several paragraphs does not return the links inside them, since the paragraphs are not in the control view. So that read goes paragraph by paragraph, or by another way that finds them.
  - Whether a control's whole text is blank decides if its label is spoken in its place (`nvda/source/NVDAObjects/UIA/web.py:236`). Core cannot see it when only a part is read, so the source answers it as a fact.
  - A list's item count and the roles of details are facts of other nodes, so each is added as a property of the control it is said of.
  - Braille shows no end for a control whose end was not read (`EndEdge::Unread`), as for one that goes on. Where NVDA would show one, that is a difference for the design (`nvda/source/braille/regions/textInfo.py:185`).
- [ ] **`UIAWeb` in `web`**: a kind of UIA. `nvda/source/NVDAObjects/UIA/web.py:345`. The controls of a browser's text are asked a set of properties of their own: those of `TextControl`, then whether the invoke pattern is available, from which NVDA makes static text, a grouping, a section or a graphic clickable (`nvda/source/NVDAObjects/UIA/web.py:380`). Core chooses the set by a behaviour, for a text whose window class is `Chrome_RenderWidgetHostHWND` or whose framework is `Chrome`, so Notepad's recorded request does not change.
- [ ] **`List` in `web`**: a kind of UIAWeb. `nvda/source/NVDAObjects/UIA/web.py:436`.
- [ ] **`HeadingControlQuickNavItem` in `web`**: a kind of UIATextRangeQuickNavItem. `nvda/source/NVDAObjects/UIA/web.py:445`. The `Level` property of an ARIA heading can be wrong, so NVDA finds headings of any level and tests each one's level by the style of its text; without this, the key 2 stops at the wrong headings or passes over the right ones (`nvda/source/NVDAObjects/UIA/web.py:470` and 495).
- [ ] **`UIAWebTreeInterceptor` in `web`**: a kind of cursorManager.ReviewCursorManager, UIABrowseModeDocument. `nvda/source/NVDAObjects/UIA/web.py:501`. Traversal: typed-protocol site 34. NVDA's deepest-last-child helper descends one level only, its `return` sitting inside the loop (`nvda/source/UIAHandler/utils.py:81` to 95); the port matches it, a fix being a difference for Dickson. The range kept for the caret can die as a page changes, and NVDA then goes to the start of the page and keeps that; without this, every browse command fails until the page is loaded again (`nvda/source/NVDAObjects/UIA/web.py:505`). A focus on a list item that can be selected turns focus mode on; without this, the arrow keys in a web list box read the page and choose nothing (`nvda/source/NVDAObjects/UIA/web.py:519`).

### MSAA live-region events

- [ ] **`event_liveRegionChange` on `MSHTML`**: a live region's content changed. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1124`.
- [ ] **Event source `liveRegionChange`**: winUser.EVENT_OBJECT_LIVEREGIONCHANGED raises event_liveRegionChange. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:58`.

### Corrections to the NVDA documents

Statements in `docs/nvda/` that the pinned source contradicts, each corrected when this phase's design reads the document.

- [ ] [Virtual buffers](../nvda/virtual-buffers.md): the change notice that "re-syncs open TextInfos", `_handleUpdate` that "re-anchors state", an RPC that can "activate a node", and a line read as "one cross-process call" are each wrong against the pin.
- [ ] [Browse mode](../nvda/browse-mode.md): NVDA+Space's script is misdescribed, and `autoFocusFocusableElements` does not exist at the pin.

### NVDA's tests worth porting

- [ ] The 37 tests of `nvda/tests/unit/test_cursorManager.py` (moves and selections) and the 10 of `nvda/tests/unit/test_paragraphHelper.py`, as behaviour tests of the browse cursor.
- [ ] NVDA's `chromeTests` system tests (55 cases) used as ideas for browse scenarios, never as expected speech.

## Verification

- Four scenarios, live with NVDA and recorded by Verbatim, on pages as [the testing standard](../../books/dev/src/reference/testing.md#web-pages) says:
  - An article, in Chrome: say-all on page load, reading, quick navigation once by each element type, the elements list, find, table navigation and a long description.
  - A form, in Chrome: every ordinary control, browse and focus mode switching, and a live region a button changes.
  - A page still loading, in Chrome, the large-page scenario of the exit below: commands answer while the server holds back the page's second half.
  - An article with a short form, in Firefox.
- Browse mode in Edge and a WebView2 host: matrix tests alone.
- The page corpus measured against NVDA.

## Exit

- The deadline's: real browsing works day to day in Firefox, Chrome and Edge, the large-page scenario passes, the corpus report is written, and every feature of the old product is restored.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
