# Other browse documents

Browse mode over MSHTML and HTML Help, the EdgeHTML check, wxWidgets web views, Adobe Acrobat, and the application modules over web documents.

Designs: MSHTML's placement, Core or a built-in extension where the interface lets one supply a document; what an application module over a web document needs from the extension interface (an overlay on the document, browse mode off by default, its own quick navigation).

Waiting for Dickson: additions to the extension interface for document overlays and browse-mode hooks.

## The work

### Browse mode's own work

- [ ] The EdgeHTML check: whether any Windows 11 screen still loads `edgehtml.dll`; the EdgeHTML items below are ported if one does and dropped, with the evidence, if none does. The check covers the windows of other programs too, since old UI frameworks are supported.
- [ ] Start menu search results, a Chromium (WebView2) document inside the search host that NVDA reads through IAccessible2 (`nvda/source/appModules/searchui.py`, `StartChromiumObj`): a scenario types a query and arrows through the results, as NVDA's capture of 2026-10-06 says them ("Notepad, App, Press right to view options 1 of 5" after the first letter, each result with its position as the arrows move).
- [ ] Applications that host web content (WebView2 hosts, Visual Studio Code, WhatsApp, Teams beyond its menus, Thunderbird and other readers), each tested against stock browse mode first, and only what is still needed ported.

### MSHTML, WebKit and web dialogs

- [ ] **`event_caret` on `MSHTML`**: the caret moved. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:471`.
- [ ] **`event_valueChange` on `V6ComboBox`**: its value changed. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1138`. See the list below.
- [ ] **`event_valueChange` on `EditableText`**: its value changed. `nvda/source/NVDAObjects/IAccessible/webKit.py:36`.
- [ ] **`ShellDocObjectView` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2912`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2344`. The rule `document-view-to-its-document`.
- [ ] **`super().treeInterceptorClass | virtualBuffers.MSHTML.MSHTML` in `MSHTML`** `nvda/source/NVDAObjects/IAccessible/MSHTML.py:571`, `nvda/source/NVDAObjects/IAccessible/MSHTML.py:434`.
- [ ] **`virtualBuffers.webKit.WebKit` in `webKit`** `nvda/source/NVDAObjects/IAccessible/webKit.py:29`, `nvda/source/NVDAObjects/IAccessible/webKit.py:28`.
- [ ] **`WebDialog` in `behaviors`**: a kind of NVDAObject. `nvda/source/NVDAObjects/behaviors.py:1020`.
- [ ] **`UIAMSHTMLTextInfo` in `MSHTML`**: a kind of UIATextInfo. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:35`.
- [ ] **`HTMLAttribCache` in `MSHTML`** `nvda/source/NVDAObjects/IAccessible/MSHTML.py:78`.
- [ ] **`MSHTMLTextInfo` in `MSHTML`**: a kind of textInfos.TextInfo. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:260`. If the old Internet Explorer engine gives a font family, it is reported; `Format` (`crates/deterministic/verbatim-model/src/format.rs`) has no field for it yet.
- [ ] **`V6ComboBox` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1135`.
- [ ] **`Fieldset` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1148`.
- [ ] **`Body` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1171`.
- [ ] **`Object` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1194`.
- [ ] **`PluginWindow` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1209`.
- [ ] **`PopupList` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1217`.
- [ ] **`RootClient` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1226`.
- [ ] **`MSAATextLeaf` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1235`.
- [ ] **`Math` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1239`.
- [ ] **`Node` in `webKit`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/webKit.py:16`. A parent is given its child's window, since Windows cannot name the window of some WebKit objects reached as a parent; without this, those parents in iTunes' pages have no window and are not read (`nvda/source/NVDAObjects/IAccessible/webKit.py:21`).
- [ ] **`EditableText` in `webKit`**: a kind of Node. `nvda/source/NVDAObjects/IAccessible/webKit.py:35`.
- [ ] **`MSHTMLTextInfo` in `MSHTML`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/MSHTML.py:29`.
- [ ] **`MSHTML` in `MSHTML`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/MSHTML.py:225`. A hosted Windows app in the background is suspended and must not be asked whether its page still lives, and a page that does not answer is taken as gone, not asked at every focus (`nvda/source/virtualBuffers/MSHTML.py:290`, 298). The faults of its engine are the list below.
- [ ] **`WebKit_TextInfo` in `webKit`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/webKit.py:18`.
- [ ] **`WebKit` in `webKit`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/webKit.py:43`. Old WebKit's faults are met here: a table cell is read once, though the engine gives rows and columns both; a field's empty children are left out, or its own text is lost; "Description: " is cut from a description; and an id is asked for with its sign turned round, or the object is not found (`nvda/nvdaHelper/vbufBackends/webKit/webKit.cpp:31`, 64, 117 and 158). The items of a combo box's list are not part of the page; without this, an arrow key in iTunes' combo boxes ends focus mode (`nvda/source/virtualBuffers/webKit.py:52`).

### Faults of the old Internet Explorer engine

The engine lives on in HTML Help and in programs that show pages in their windows, and old UI frameworks are supported whatever their age. NVDA meets each fault below in code of its own. No rule can, since a rule sees no HTML, so the design of the engine's reader, inside the program or outside it, answers each.

Frames and the focus:

- [ ] A frame inside a frame is entered to find the focus, since the engine names only the frame; without this, the focus is lost after typing in it (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:503`).
- [ ] The page's own body has a parent in the frame around it; without this, parts of the document cannot be reached (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:545`, `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1172`). Where the body does not say that it is focused, the client object passed over above it is asked, since that can be the one that says so; without this, a focus on the page itself is refused and nothing is said (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:1183`).
- [ ] A frame marked as presentation, which gives no object, is skipped; without this, the page stops being read there (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:251`).
- [ ] An element is found by its id even where the engine finds only names; without this, the control at a place is not found, or its description is missing (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:198`).
- [ ] The active descendant is asked for as the focus is read; without this, a suggestion in a list says nothing and focus mode ends (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:889`). Two events with the same ids are the same focus only if the elements' unique numbers agree, since the engine gives different elements the same ids; without this, a move to another link can be dropped as a repeat (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:669`). NVDA means to take the focus of an ARIA grid cell though its states do not say that it is focused, but it asks for an attribute `aria-role`, which pages do not have, in place of `role` (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:705`): do not copy that name, and try first whether moving through a grid is silent.
- [ ] The focused combo box is read when its value changes, since the event names another object. This is the reader's, since any program can embed the engine; without it, the change is silent (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:1143`).
- [ ] A table cell that only the engine calls focusable is not; without this, entering it turns focus mode on (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:1036`).
- [ ] An application, or a dialog with no page around it, starts in focus mode; without this, browse mode takes the keys that the page wants (`nvda/source/virtualBuffers/MSHTML.py:231`).

Names, roles and states:

- [ ] Tag names are compared without regard to case; without this, every role of an XHTML page is wrong (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:1160`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:815`).
- [ ] A name that the engine builds from all the text inside is not taken; without this, entering a section, a dialog, a list or a table reads everything in it (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:732`). An `object` or `embed` element answers with another element's MSAA object, so its name, role, value and states come from the element alone; without this, it is said with what belongs to something else (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:636`). Where the title is used in its place and comes back as an object, as a form with a field named "title" gives it, there is no name; without this, the name is garbage or its read fails (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:749`, issue 2121).
- [ ] A label comes before a tool tip; without this, a field is named by its tool tip (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:720`).
- [ ] `aria-label` names a control, since the engine does not use it (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1005`).
- [ ] The text of an ARIA dialog is not gathered; without this, it is read twice (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:565`).
- [ ] A group of controls is named by its legend; without this, the legend is not said (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:1148`).
- [ ] The client objects around a page are left out, or have no name or description; without this, the address and "MSAAHTML Registered Handler" are spoken (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:1173`, `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1229`). Nor has a pane a value, which is an address, nor an edit field or an editable combo box, whose value repeats its text; without this, the address, or the text a second time, is said (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:777`, issue 4976).
- [ ] ARIA states are read from the attributes; without this, "required", "invalid entry", "selected", "expanded" and sorting are not said (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:847`).
- [ ] A text whose role the engine does not know is no edit field, in browse mode and outside it, and nor is a search landmark (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:841`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:957`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:975`).
- [ ] A part that can be edited is not read-only (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:966`). A picture is never unavailable: the engine marks every one so when the showing of pictures is turned off (`nvda/source/virtualBuffers/MSHTML.py:200`).
- [ ] A link marked as a button is a button, and a named place without an address is no link (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:997`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1011`).
- [ ] Form fields get their labels in the text of the page; without this, a field reached by Tab or a letter has none (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1065`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1183`).
- [ ] A table used for layout, or marked as presentation, is not announced (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:686`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1303`).

The text of a page:

- [ ] Text hidden by style is left out, and visible text inside a hidden part is kept (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:376`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:805`).
- [ ] A line breaks only where the page breaks it; without this, one line is read as several (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:391`).
- [ ] The spaces around a link are kept; without this, words run together (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:316`).
- [ ] Bullets and numbers that the page does not show are not read (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:401`, `nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1096`).
- [ ] A link without text is read by its title or its address; without this, only "link" is said (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1268`, `nvda/nvdaHelper/vbufBase/utils.cpp:22`).
- [ ] A field that does not answer with its value, as protected ones can, gives it by its `value` attribute (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:1137`).
- [ ] Every text is passed to the engine as a `BSTR`; without this, Help files crash (`nvda/nvdaHelper/vbufBackends/mshtml/mshtml.cpp:410`).
- [ ] A malformed language mark is escaped; without this, the whole page is blank (`nvda/nvdaHelper/vbufBackends/mshtml/node.cpp:507`).

Editable fields, the mouse and the caret:

- [ ] A field is read rightly with the caret at its end; without this, reading there gives nothing or the wrong letter (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:36`). At the start of a field the range is widened to a character before it is widened to a word; without this, the field's first word is not read (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:364`). It is widened to a character before it is moved back too; without this, Backspace at the end of a line says nothing (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:415`, issue 1605).
- [ ] The current line of a field with several lines is found by its place on the screen; without this, Up and Down say nothing, or the focus jumps between page and field without end (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:261`).
- [ ] A caret event without a move is dropped; without this, the reader lags or freezes with braille in an edit field (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:482`).
- [ ] Places are converted for the screen's scaling and the page's zoom; without this, the mouse and touch read the wrong control (`nvda/source/NVDAObjects/IAccessible/MSHTML.py:161`, `nvda/source/NVDAObjects/IAccessible/MSHTML.py:649`).

Changes, live regions and leaving:

- [ ] An element that changes and takes the focus at once is read after the change; without this, its old content is said (`nvda/nvdaHelper/vbufBackends/mshtml/node.cpp:139`).
- [ ] Live regions, which the engine does not report, are found in its changes, and only the part that changed is said (`nvda/nvdaHelper/vbufBackends/mshtml/node.cpp:126`, `nvda/nvdaHelper/vbufBackends/mshtml/node.cpp:442`).
- [ ] What listens to the page is taken off before the reader leaves; without this, the program crashes (`nvda/nvdaHelper/vbufBackends/mshtml/node.cpp:80`, `nvda/nvdaHelper/vbufBackends/mshtml/node.cpp:88`).

Quick navigation:

- [ ] Headings, buttons and pictures made by an ARIA role are found, and a list item that is no field is passed over (`nvda/source/virtualBuffers/MSHTML.py:340`, `nvda/source/virtualBuffers/MSHTML.py:366`, `nvda/source/virtualBuffers/MSHTML.py:411`).
- [ ] Enter on a link within the page moves the reading position to its target (`nvda/source/virtualBuffers/MSHTML.py:503`). Enter on a file field presses its Browse button and does not start focus mode; without this, Enter goes into a field that nobody can type in (`nvda/source/virtualBuffers/MSHTML.py:542`, issue 1720).

### EdgeHTML

- [ ] **`event_gainFocus` on `EdgeHTMLRootContainer`**: what is said and done when it gains the focus. `nvda/source/NVDAObjects/UIA/spartanEdge.py:375`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeTextInfo` in `spartanEdge`**: a kind of web.UIAWebTextInfo. `nvda/source/NVDAObjects/UIA/spartanEdge.py:24`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeTextInfo_preGapRemoval` in `spartanEdge`**: a kind of EdgeTextInfo. `nvda/source/NVDAObjects/UIA/spartanEdge.py:27`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeNode` in `spartanEdge`**: a kind of web.UIAWeb. `nvda/source/NVDAObjects/UIA/spartanEdge.py:319`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeList` in `spartanEdge`**: a kind of web.List. `nvda/source/NVDAObjects/UIA/spartanEdge.py:371`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeHTMLRootContainer` in `spartanEdge`**: a kind of EdgeNode. `nvda/source/NVDAObjects/UIA/spartanEdge.py:374`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeHTMLTreeInterceptor` in `spartanEdge`**: a kind of web.UIAWebTreeInterceptor. `nvda/source/NVDAObjects/UIA/spartanEdge.py:383`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.
- [ ] **`EdgeHTMLRoot` in `spartanEdge`**: a kind of EdgeNode. `nvda/source/NVDAObjects/UIA/spartanEdge.py:388`. Check first: EdgeHTML: ported if a Windows 11 screen still loads edgehtml.dll, dropped with the evidence if none does.

### wxWidgets web views

- [ ] **`event_gainFocus` on `WxWebView`**: what is said and done when it gains the focus. `nvda/source/NVDAObjects/IAccessible/wx.py:28`.
- [ ] **`WxWebView` in `wx`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/wx.py:23`. A Core behaviour named by a built-in rule: the container passes its focus to the page inside it, once the page's window exists ([the rules of extensions](../design/extension-rules.md), "Refusing a focus"). The wait is a new lifecycle, so it gets a short design.

### Adobe Acrobat

- [ ] **`event_valueChange` on `RootNode`**: its value changed. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:240`.
- [ ] **`event_valueChange` on `EditableTextNode`**: its value changed. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:298`.
- [ ] **`event_valueChange` on `AdobeAcrobat`**: its value changed. `nvda/source/virtualBuffers/adobeAcrobat.py:164`.
- [ ] **`adobeAcrobat.AcrobatSDIWindowClient` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2888`, `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:302`. The unnamed client of Acrobat's window is replaced by its named parent, since its own next and previous are broken; without this, object navigation stops or loops there (`nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:306`).
- [ ] **`virtualBuffers.adobeAcrobat.AdobeAcrobat` in `adobeAcrobat`** `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:254`, `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:253`.
- [ ] **`AcrobatNode` in `adobeAcrobat`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:60`. Two objects are the same if Acrobat's own id is, where the event's ids and the object's identity both fail; without this, the same place is said again as a new one (`nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:117`).
- [ ] **`RootNode` in `adobeAcrobat`**: a kind of AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:237`.
- [ ] **`RootTextNode` in `adobeAcrobat`**: a kind of RootNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:272`. A current Acrobat is tried once for the crash that NVDA works around here (`nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:275`).
- [ ] **`AcrobatTextInfo` in `adobeAcrobat`**: a kind of NVDAObjectTextInfo. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:281`.
- [ ] **`EditableTextNode` in `adobeAcrobat`**: a kind of EditableText, AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:295`.
- [ ] **`BadFocusStates` in `adobeAcrobat`**: a kind of AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:320`.
- [ ] **`AdobeAcrobat_TextInfo` in `adobeAcrobat`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/adobeAcrobat.py:18`. A page whose document has no number counts as number 0, as in Foxit's PDF editor of 2026; without this, the document scrolls and nothing is said (`nvda/source/virtualBuffers/__init__.py:38`). In the page's text, as on objects, a read-only edit field that is a link and can take the focus loses its focus states and so becomes plain text, since Acrobat marks the text under a link so; without this, link text is "edit read only" (`nvda/source/virtualBuffers/adobeAcrobat.py:55`).
- [ ] **`AdobeAcrobat` in `adobeAcrobat`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/adobeAcrobat.py:87`. Two faults bring Acrobat down, since the code that reads the page runs inside it: an empty replacement text, which is taken as none, and a row outside a table, which is left alone (`nvda/nvdaHelper/vbufBackends/adobeAcrobat/adobeAcrobat.cpp:103` and 529). Acrobat's other faults, met in the same reader: 64-bit ids; alternative text mixed with the text below it; doubled characters; a line in several fonts, whose fonts Acrobat does not tell; text that comes out empty; the name of a button or a link, for which it gives other text; children of lists that cannot be read; controls in XFA forms; and pictures called "mc-ref" (`nvda/nvdaHelper/vbufBackends/adobeAcrobat/adobeAcrobat.cpp:58`, 140, 154, 158, 162, 188, 491, 647 and 678).
- [ ] **`ElementsListDialog` in `adobeAcrobat`**: a kind of browseMode.ElementsListDialog. `nvda/source/virtualBuffers/adobeAcrobat.py:174`.
- [ ] **Dialog `ElementsListDialog`** `nvda/source/virtualBuffers/adobeAcrobat.py:174`.

### Application modules over web documents

- [ ] **`event_gainFocus` on `EnhancedPane`**: what is said and done when it gains the focus. `nvda/source/appModules/bookshelf.py:37`.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/itunes.py:24`.
- [ ] **`event_stateChange` on `WebKitDocument`**: a state changed. `nvda/source/appModules/itunes.py:99`. The change means that the page died and was replaced under the same ids: the old document is dropped and the new page is read as a new focus; without this, iTunes' new page is not read.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/thunderbird.py:29`.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/thunderbird.py:34`.
- [ ] **`event_nameChange` on `AppModule`**: its name changed. `nvda/source/appModules/thunderbird.py:53`.
- [ ] **`EnhancedPane` in `bookshelf`**: a kind of Window. `nvda/source/appModules/bookshelf.py:44`, `nvda/source/appModules/bookshelf.py:32`.
- [ ] **`ITunesItem` in `itunes`**: a kind of NVDAObjects.IAccessible.IAccessible. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:59`. For every program, where a simple MSAA child gives no next or previous, the child id beside it is tried; without this, object navigation stops at the first item of an iTunes list (`nvda/source/appModules/itunes.py:65` and 81).
- [ ] **`WebKitDocument` in `itunes`**: a kind of webKit.Document. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:98`.
- [ ] **`TopLevelClient` in `itunes`**: a kind of NVDAObjects.IAccessible.IAccessible. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:116`. Two objects with the same MSAA identity are one, though the window's place is told differently each way it is reached; without this, iTunes' window is said again (`nvda/source/appModules/itunes.py:117`).
- [ ] **Application module `bookshelf`**: for the executables bookshelf. `nvda/source/appModules/bookshelf.py:43`, `nvda/source/appModules/bookshelf.py:1`.
- [ ] Visual Studio Code's status bar found breadth-first by role or IAccessible2 id, and its text read (`nvda/source/appModules/code.py:37` to 101). By the `status-bar` hook, answering with the text.
- [ ] **Application module `itunes`**: for the executables itunes. `nvda/source/appModules/itunes.py:23`, `nvda/source/appModules/itunes.py:1`. The window object around a page of the store takes its parent from the object itself, not from the window; without this, the objects around a page go round for ever (`nvda/source/appModules/itunes.py:29`).
- [ ] **Application module `thunderbird`**: for the executables thunderbird. `nvda/source/appModules/thunderbird.py:18`, `nvda/source/appModules/thunderbird.py:1`.
- [ ] **Application module `whatsapp_root`**: for the executable WhatsApp.Root.exe, since NVDA writes the dots of a program's name as underscores (`nvda/source/appModuleHandler.py:112`). `nvda/source/appModules/whatsapp_root.py:12`, `nvda/source/appModules/whatsapp_root.py:1`.
- [ ] **Application module `msedgewebview2`**: for the executables msedgewebview2. `nvda/source/appModules/msedgewebview2.py:1`.

### Ruled not applicable

- **`event_show` on `IEFrameNotificationBar`**: it was shown. `nvda/source/NVDAObjects/IAccessible/__init__.py:2810`. Not applicable: Internet Explorer's frame is not on Windows 11.
- **`event_alert` on `IENotificationBar`**: it raised an alert. `nvda/source/NVDAObjects/IAccessible/__init__.py:2821`. Not applicable: Internet Explorer's frame is not on Windows 11.
- **`IEFrameNotificationBar` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2809`. Not applicable: Internet Explorer's frame is not on Windows 11.
- **`IENotificationBar` in `__init__`**: a kind of Dialog, IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2817`. Not applicable: Internet Explorer's frame is not on Windows 11.

## Verification

- Live scenarios: an HTML Help file, Adobe Acrobat Reader, Thunderbird and Visual Studio Code; a wxWidgets web view if one can be installed on the runner.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
