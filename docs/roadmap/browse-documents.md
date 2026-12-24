# Other browse documents

Browse mode over MSHTML and HTML Help, the EdgeHTML check, wxWidgets web views, Adobe Acrobat, and the application modules over web documents.

Designs: MSHTML's placement, Core or a built-in extension where the interface lets one supply a document; what an application module over a web document needs from the extension interface (an overlay on the document, browse mode off by default, its own quick navigation).

Waiting for Dickson: additions to the extension interface for document overlays and browse-mode hooks.

## The work

### Browse mode's own work

- [ ] The EdgeHTML check: whether any Windows 11 screen still loads `edgehtml.dll`; the EdgeHTML items below are ported if one does and dropped, with the evidence, if none does.
- [ ] Start menu search results, a Chromium (WebView2) document inside the search host that NVDA reads through IAccessible2 (`nvda/source/appModules/searchui.py`, `StartChromiumObj`): a scenario types a query and arrows through the results, as NVDA's capture of 2026-10-06 says them ("Notepad, App, Press right to view options 1 of 5" after the first letter, each result with its position as the arrows move).
- [ ] Applications that host web content (WebView2 hosts, Visual Studio Code, WhatsApp, Teams beyond its menus, Thunderbird and other readers), each tested against stock browse mode first, and only what is still needed ported.
- [ ] Corrections of a page's text made in browse mode's own reading, as NVDA's buffer makes them (`_normalizeControlField`, `nvda/source/virtualBuffers/gecko_ia2.py` 101 to 211), since the built-in web rules serve only the focus and controls read one at a time. Whether an installed extension's rules also reach that text is decided here, before 1.0 ([the rules of extensions](../design/extension-rules.md), "Rules in documents").

### MSHTML, WebKit and web dialogs

- [ ] **`event_caret` on `MSHTML`**: the caret moved. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:471`.
- [ ] **`event_valueChange` on `V6ComboBox`**: its value changed. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1138`.
- [ ] **`event_valueChange` on `EditableText`**: its value changed. `nvda/source/NVDAObjects/IAccessible/webKit.py:36`.
- [ ] **`ShellDocObjectView` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2912`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2344`.
- [ ] **`super().treeInterceptorClass | virtualBuffers.MSHTML.MSHTML` in `MSHTML`** `nvda/source/NVDAObjects/IAccessible/MSHTML.py:571`, `nvda/source/NVDAObjects/IAccessible/MSHTML.py:434`.
- [ ] **`virtualBuffers.webKit.WebKit` in `webKit`** `nvda/source/NVDAObjects/IAccessible/webKit.py:29`, `nvda/source/NVDAObjects/IAccessible/webKit.py:28`.
- [ ] **`WebDialog` in `behaviors`**: a kind of NVDAObject. `nvda/source/NVDAObjects/behaviors.py:1020`.
- [ ] **`UIAMSHTMLTextInfo` in `MSHTML`**: a kind of UIATextInfo. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:35`.
- [ ] **`HTMLAttribCache` in `MSHTML`** `nvda/source/NVDAObjects/IAccessible/MSHTML.py:78`.
- [ ] **`MSHTMLTextInfo` in `MSHTML`**: a kind of textInfos.TextInfo. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:260`.
- [ ] **`V6ComboBox` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1135`.
- [ ] **`Fieldset` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1148`.
- [ ] **`Body` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1171`.
- [ ] **`Object` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1194`.
- [ ] **`PluginWindow` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1209`.
- [ ] **`PopupList` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1217`.
- [ ] **`RootClient` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1226`.
- [ ] **`MSAATextLeaf` in `MSHTML`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1235`.
- [ ] **`Math` in `MSHTML`**: a kind of MSHTML. `nvda/source/NVDAObjects/IAccessible/MSHTML.py:1239`.
- [ ] **`Node` in `webKit`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/webKit.py:16`.
- [ ] **`EditableText` in `webKit`**: a kind of Node. `nvda/source/NVDAObjects/IAccessible/webKit.py:35`.
- [ ] **`MSHTMLTextInfo` in `MSHTML`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/MSHTML.py:29`.
- [ ] **`MSHTML` in `MSHTML`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/MSHTML.py:225`.
- [ ] **`WebKit_TextInfo` in `webKit`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/webKit.py:18`.
- [ ] **`WebKit` in `webKit`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/webKit.py:43`.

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
- [ ] **`adobeAcrobat.AcrobatSDIWindowClient` in `__init__`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/__init__.py:2888`, `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:302`.
- [ ] **`virtualBuffers.adobeAcrobat.AdobeAcrobat` in `adobeAcrobat`** `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:254`, `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:253`.
- [ ] **`AcrobatNode` in `adobeAcrobat`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:60`.
- [ ] **`RootNode` in `adobeAcrobat`**: a kind of AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:237`.
- [ ] **`RootTextNode` in `adobeAcrobat`**: a kind of RootNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:272`.
- [ ] **`AcrobatTextInfo` in `adobeAcrobat`**: a kind of NVDAObjectTextInfo. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:281`.
- [ ] **`EditableTextNode` in `adobeAcrobat`**: a kind of EditableText, AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:295`.
- [ ] **`BadFocusStates` in `adobeAcrobat`**: a kind of AcrobatNode. `nvda/source/NVDAObjects/IAccessible/adobeAcrobat.py:320`.
- [ ] **`AdobeAcrobat_TextInfo` in `adobeAcrobat`**: a kind of VirtualBufferTextInfo. `nvda/source/virtualBuffers/adobeAcrobat.py:18`.
- [ ] **`AdobeAcrobat` in `adobeAcrobat`**: a kind of VirtualBuffer. `nvda/source/virtualBuffers/adobeAcrobat.py:87`.
- [ ] **`ElementsListDialog` in `adobeAcrobat`**: a kind of browseMode.ElementsListDialog. `nvda/source/virtualBuffers/adobeAcrobat.py:174`.
- [ ] **Dialog `ElementsListDialog`** `nvda/source/virtualBuffers/adobeAcrobat.py:174`.

### Application modules over web documents

- [ ] **`event_gainFocus` on `EnhancedPane`**: what is said and done when it gains the focus. `nvda/source/appModules/bookshelf.py:37`.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/code.py:118`.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/itunes.py:24`.
- [ ] **`event_stateChange` on `WebKitDocument`**: a state changed. `nvda/source/appModules/itunes.py:99`.
- [ ] **`event_NVDAObject_init` on `AppModule`**: adjusts each object of the application as it is made. `nvda/source/appModules/thunderbird.py:29`.
- [ ] **`event_gainFocus` on `AppModule`**: what is said and done when it gains the focus. `nvda/source/appModules/thunderbird.py:34`.
- [ ] **`event_nameChange` on `AppModule`**: its name changed. `nvda/source/appModules/thunderbird.py:53`.
- [ ] **`EnhancedPane` in `bookshelf`**: a kind of Window. `nvda/source/appModules/bookshelf.py:44`, `nvda/source/appModules/bookshelf.py:32`.
- [ ] **`VSCodeDocument` in `code`**: a kind of Document. `nvda/source/appModules/code.py:97`, `nvda/source/appModules/code.py:19`. Its root document must not be browsed: a control action that refuses browse mode for one document, matched by `attributes`, comes with this phase.
- [ ] **`ITunesItem` in `itunes`**: a kind of NVDAObjects.IAccessible.IAccessible. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:59`.
- [ ] **`WebKitDocument` in `itunes`**: a kind of webKit.Document. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:98`.
- [ ] **`TopLevelClient` in `itunes`**: a kind of NVDAObjects.IAccessible.IAccessible. `nvda/source/appModules/itunes.py:41`, `nvda/source/appModules/itunes.py:116`.
- [ ] **Application module `bookshelf`**: for the executables bookshelf. `nvda/source/appModules/bookshelf.py:43`, `nvda/source/appModules/bookshelf.py:1`.
- [ ] **Application module `code`**: for the executables code, azuredatastudio, azuredatastudio-insiders, code - insiders. `nvda/source/appModules/code.py:31`, `nvda/source/appModules/code.py:1`.
- [ ] Visual Studio Code's status bar found breadth-first by role or IAccessible2 id, and its text read (`nvda/source/appModules/code.py:37` to 101). By the `status-bar` hook, answering with the text.
- [ ] **Application module `itunes`**: for the executables itunes. `nvda/source/appModules/itunes.py:23`, `nvda/source/appModules/itunes.py:1`.
- [ ] **Application module `thunderbird`**: for the executables thunderbird. `nvda/source/appModules/thunderbird.py:18`, `nvda/source/appModules/thunderbird.py:1`.
- [ ] **Application module `whatsapp_root`**: for the executables whatsapp_root. `nvda/source/appModules/whatsapp_root.py:12`, `nvda/source/appModules/whatsapp_root.py:1`.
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
