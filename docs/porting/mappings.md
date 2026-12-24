# Mappings

Part of [the porting guide](readme.md). The mechanical mappings from NVDA's names to Verbatim's, as tables, so a porter looks a name up rather than working it out (Claude, 2026-12-03). A name with no row has no Verbatim counterpart yet: a new role, state or event kind is a change to the model crate's table, a shared declaration, and a missing step is Dickson's ([Asking the readers](readers.md)); write `TODO(port)` and port the rest. These tables are the porter's; the code uses Verbatim's names.

## Roles

NVDA's `controlTypes.Role` against `Role` in `crates/verbatim-model/src/tree.rs`.

| NVDA | Verbatim |
|---|---|
| `WINDOW` | `Window` |
| `DIALOG` | `Dialog` |
| `PANE` | `Pane` |
| `PROPERTYPAGE` | `PropertyPage` |
| `GROUPING` | `Group` |
| `MENUBAR` | `MenuBar` |
| `POPUPMENU` | `Menu` |
| `MENUITEM` | `MenuItem` |
| `BUTTON` | `Button` |
| `TOGGLEBUTTON` | `ToggleButton` |
| `CHECKBOX` | `CheckBox` |
| `RADIOBUTTON` | `RadioButton` |
| `COMBOBOX` | `ComboBox` |
| `LIST` | `List` |
| `LISTITEM` | `ListItem` |
| `SLIDER` | `Slider` |
| `SPINBUTTON` | `SpinButton` |
| `TABCONTROL` | `TabControl` |
| `TAB` | `Tab` |
| `STATICTEXT` | `StaticText` |
| `EDITABLETEXT` | `EditableText` |
| `LINK` | `Link` |
| `TOOLBAR` | `ToolBar` |
| `STATUSBAR` | `StatusBar` |
| `TREEVIEW` | `Tree` |
| `TREEVIEWITEM` | `TreeItem` |
| `TREEVIEWBUTTON` | `TreeViewButton` |
| `SPLITBUTTON` | `SplitButton` |
| `DROPDOWNBUTTON` | `DropDownButton` |
| `DROPDOWNBUTTONGRID` | `DropDownButtonGrid` |
| `MENUBUTTON` | `MenuButton` |
| `GRAPHIC` | `Graphic` |
| `PROGRESSBAR` | `ProgressBar` |
| `SCROLLBAR` | `ScrollBar` |
| `TABLE` | `Table` |
| `TABLEROW` | `Row` |
| `TABLECOLUMN` | `Column` |
| `TABLECELL` | `Cell` |
| `TABLECOLUMNHEADER` | `ColumnHeader` |
| `TABLEROWHEADER` | `RowHeader` |
| `HEADER` | `Header` |
| `HEADERITEM` | `HeaderItem` |
| `DATAGRID` | `DataGrid` |
| `DATAITEM` | `DataItem` |
| `CALENDAR` | `Calendar` |
| `TOOLTIP` | `ToolTip` |
| `HELPBALLOON` | `HelpBalloon` |
| `TITLEBAR` | `TitleBar` |
| `SEPARATOR` | `Separator` |
| `DOCUMENT` | `Document` |
| `APPLICATION` | `Application` |
| `ALERT` | `Alert` |
| `HOTKEYFIELD` | `HotkeyField` |
| `THUMB` | `Thumb` |
| `TERMINAL` | `Terminal` |
| `IPADDRESS` | `IpAddress` |
| `ANIMATION` | `Animation` |
| `CLOCK` | `Clock` |
| `DROPLIST` | `DropList` |
| `DIAL` | `Dial` |
| `GRIP` | `Grip` |
| `INDICATOR` | `Indicator` |
| `BORDER` | `Border` |
| `WHITESPACE` | `Whitespace` |
| `MATH` | `Math` |
| `CHART` | `Chart` |
| `DIAGRAM` | `Diagram` |
| `CHARACTER` | `Character` |
| `SOUND` | `Sound` |
| `CARET` | `Caret` |
| `CURSOR` | `Cursor` |
| `BUSY_INDICATOR` | `BusyIndicator` |
| `HEADING` | `Heading` |
| `PARAGRAPH` | `Paragraph` |
| `BLOCKQUOTE` | `BlockQuote` |
| `SECTION` | `Section` |
| `ARTICLE` | `Article` |
| `REGION` | `Region` |
| `LANDMARK` | `Landmark` |
| `FIGURE` | `Figure` |
| `CAPTION` | `Caption` |
| `FOOTNOTE` | `Footnote` |
| `ENDNOTE` | `Endnote` |
| `NOTE` | `Note` |
| `COMMENT` | `Comment` |
| `SUGGESTION` | `Suggestion` |
| `DEFINITION` | `Definition` |
| `MARKED_CONTENT` | `MarkedContent` |
| `INSERTED_CONTENT` | `InsertedContent` |
| `DELETED_CONTENT` | `DeletedContent` |
| `PAGE` | `Page` |
| `FOOTER` | `Footer` |
| `FORM` | `Form` |
| `FRAME` | `Frame` |
| `INTERNALFRAME` | `InternalFrame` |
| `TEXTFRAME` | `TextFrame` |
| `EMBEDDEDOBJECT` | `EmbeddedObject` |
| `ICON` | `Icon` |
| `DESKTOPICON` | `DesktopIcon` |
| `IMAGEMAP` | `ImageMap` |
| `CANVAS` | `Canvas` |
| `SHAPE` | `Shape` |
| `CHARTELEMENT` | `ChartElement` |
| `VIDEO` | `Video` |
| `AUDIO` | `Audio` |
| `SWITCH` | `Switch` |
| `LABEL` | `Label` |
| `BOX` | `Box` |
| `PANEL` | `Panel` |
| `FILLER` | `Filler` |
| `LINE` | `Line` |
| `RULER` | `Ruler` |
| `VIEWPORT` | `Viewport` |
| `LAYEREDPANE` | `LayeredPane` |
| `ROOTPANE` | `RootPane` |
| `SCROLLPANE` | `ScrollPane` |
| `SPLITPANE` | `SplitPane` |
| `GLASSPANE` | `GlassPane` |
| `OPTIONPANE` | `OptionPane` |
| `DESKTOPPANE` | `DesktopPane` |
| `DIRECTORYPANE` | `DirectoryPane` |
| `INPUTWINDOW` | `InputWindow` |
| `EDITBAR` | `EditBar` |
| `RICHEDIT` | `RichEdit` |
| `PASSWORDEDIT` | `PasswordEdit` |
| `DATEEDITOR` | `DateEditor` |
| `CHECKMENUITEM` | `CheckMenuItem` |
| `RADIOMENUITEM` | `RadioMenuItem` |
| `TEAROFFMENU` | `TearOffMenu` |
| `COLORCHOOSER` | `ColorChooser` |
| `FILECHOOSER` | `FileChooser` |
| `FONTCHOOSER` | `FontChooser` |
| `TABLEBODY` | `TableBody` |
| `TABLEFOOTER` | `TableFooter` |
| `REDUNDANTOBJECT` | `RedundantObject` |
| `UNKNOWN` | `Unknown` |

## States

NVDA's `controlTypes.State` against `State` in `crates/verbatim-model/src/tree.rs`. The check and expansion states are kept as independent facts ([the state plan](state.md#shared-shapes)).

| NVDA | Verbatim |
|---|---|
| `FOCUSED` | `Focused` |
| `FOCUSABLE` | `Focusable` |
| `SELECTED` | `Selected` |
| `SELECTABLE` | `Selectable` |
| `CHECKED` | `Checked` |
| `HALFCHECKED` | `Mixed` |
| `CHECKABLE` | `Checkable` |
| `UNAVAILABLE` | `Disabled` |
| `READONLY` | `ReadOnly` |
| `EXPANDED` | `Expanded` |
| `COLLAPSED` | `Collapsed` |
| `PRESSED` | `Pressed` |
| `HASPOPUP` | `HasPopup` |
| `OFFSCREEN` | `Offscreen` |
| `INVISIBLE` | `Invisible` |
| `BUSY` | `Busy` |
| `PROTECTED` | `Protected` |
| `REQUIRED` | `Required` |
| `INVALID_ENTRY` | `InvalidEntry` |
| `MULTILINE` | `Multiline` |
| `VISITED` | `Visited` |
| `LINKED` | `Linked` |

## Events

NVDA's event names, from `IAccessibleHandler/internalWinEventHandler.py`'s `winEventIDsToNVDAEventNames` and `UIAHandler/__init__.py`'s two tables, against the kinds a tell carries, `EventKind` in `crates/verbatim-protocol/src/peer/tell.rs`. A kind is judged in Core by the job built from its tell.

| NVDA event | Verbatim's kinds |
|---|---|
| `gainFocus` | `MsaaFocus`, `UiaFocus`, `Foreground` (the foreground's win event), `UiaMenuOpened` |
| `desktopSwitch` | `DesktopSwitch` |
| `alert` | `Alert` |
| `menuStart` | `MenuStart`, `PopupStart` |
| `menuEnd` | `MenuEnd`, `PopupEnd` |
| `switchEnd` | `SwitchEnd` |
| `nameChange` | `NameChange`; `UiaPropertyChanged` with the name property |
| `descriptionChange` | `DescriptionChange`; `UiaPropertyChanged` with the help text property |
| `stateChange` | `StateChange`; `UiaPropertyChanged` with the expand-collapse, toggle or enabled property |
| `valueChange` | `ValueChange`; `UiaPropertyChanged` with the value or range value property; `UiaProgress` for a progress bar's range value anywhere on the desktop |
| `selection` | `Selection` |
| `selectionAdd` | `SelectionAdd` |
| `selectionRemove` | `SelectionRemove` |
| `selectionWithIn` | `SelectionWithin` |
| `show` | `Show` |
| `hide` | `Hide` |
| `destroy` | `Destroy` |
| `caret` | `SystemCaret`, `Ia2CaretMoved`, `UiaTextSelectionChanged`, `ConsoleCaret` |
| `scrollingStart` | `ScrollingStart` |
| `liveRegionChange` | `LiveRegionChange` |
| `documentLoadComplete` | `Ia2DocumentLoadComplete` |
| `IA2AttributeChange` | `Ia2AttributeChanged` |
| `pageChange` | `Ia2PageChanged` |
| `textChange` | `UiaTextChanged`; the console's `ConsoleUpdateRegion`, `ConsoleUpdateSimple` and `ConsoleUpdateScroll`; `TerminalChanged` |
| `UIA_elementSelected` | `UiaElementSelected` |
| `UIA_window_windowOpen` | `UiaWindowOpened` |
| `UIA_notification` | `UiaNotification` |

Verbatim's own kinds with no NVDA event: `ConsoleLayout` and `HungWindow`. NVDA's events with no kind yet include `locationChange`, `UIA_toolTipOpened`, `UIA_systemAlert`, `UIA_layoutInvalidated`, `UIA_itemStatus`, `UIA_controllerFor`, `UIA_dragDropEffect` and `UIA_dropTargetEffect`; each joins the table when the phase that ports it adds its kind.

## API calls

NVDA's calls against the form Verbatim writes them in. Every form is a design name from [the guide's sketch conventions](readme.md#sketch-conventions); the idiom linked gives the trap.

| NVDA | Verbatim |
|---|---|
| `api.getFocusObject()` | the committed focus, `core.focus()`, read through `cx.read`; its node only as a `FocusNode` |
| `eventHandler.lastQueuedFocusObject` | the last queued focus or the last focus accepted, as the rule needs ([idioms](idioms-focus.md#last-queued-focus-against-the-focus-executed)) |
| `api.getForegroundObject()` | `Foreground`, read through `cx.read` |
| `winUser.getForegroundWindow()` | the event's `WindowFacts.foreground`, `None` for 0 ([idioms](idioms-focus.md#live-system-read-at-judgement-time)) |
| `api.getNavigatorObject()`, `api.setNavigatorObject()` | the navigator record, read through `cx.read`, changed through its transition in `cx.change` |
| `eventHandler.queueEvent(..)` | `cx.raise::<E>(on)`, or `cx.queue_focus` for a `gainFocus` ([idioms](idioms-focus.md#event-re-raised-or-promoted-to-another-event)) |
| `eventHandler.isPendingEvents(..)` | `cx.event_waits::<E>(on)`, or `Jobs::focus_waits` for a `gainFocus` ([idioms](idioms-flow.md#is-anything-of-this-kind-pending)) |
| `scriptHandler.isScriptWaiting()` | a predicate over `Jobs` read through `cx.queued` ([idioms](idioms-flow.md#is-anything-of-this-kind-pending)) |
| `api.processPendingEvents()` | `cx.drain(Drain::Flush(press.may_flush()))`; `processPendingEvents(False)` is `cx.drain(Drain::Only)` ([idioms](idioms-flow.md#nested-pump-inside-a-handler)) |
| `queueHandler.queueFunction(..)` | `cx.queue(job)`; a callback from a reader or the speech reducer is already a job in the queue |
| `core.callLater(..)`, `wx.CallLater(..)` | `cx.queue_after(delay, job)`, its ticket inside the variant that waits; `cx.run_ahead_after(delay, job)` for `wx.CallLater` ([idioms](idioms-flow.md#one-shot-delayed-call)) |
| `ui.message(..)`, `speech.speakMessage(..)` | `cx.say(msg!(..))`, with "blank" for text that may be blank, as NVDA says (`speech/speech.py` 243 to 256), since `cx.say` of empty text says nothing; and an object's own parts `cx.say([Span::label(name), Span::lacks(State::Selected), Span::position(1, Some(4))])` |
| `speech.cancelSpeech()` on a key | the key's speech cut, not built yet |
| `speech.speakObject(..)`, `speakObjectProperties(..)` | the announcement feature's functions, in `features/announcement/` |
| `obj.name`, `obj.role`, `obj.states`, `obj.value` and other property reads | a `Read` step for the properties of the feature's per-read type, every read a decision needs gathered into one batch |
| `obj.parent`, `obj.firstChild`, `obj.lastChild`, `obj.next`, `obj.previous` | a `PathFrom` step of one relation (a `StepMove`), or of several for a fixed chain, in the same batch |
| a walk up `obj.parent` to the root, `api.getFocusAncestors()` | an `Ancestors` step, or the committed focus's ancestry |
| `obj.doAction()` | an `Activate` step, skipped by the outpost if Core's `Cancel` reached it first |
| `obj.setFocus()` | a `TakeFocus` step |
| `obj.makeTextInfo(..)` and `TextInfo`'s operations | the text interface's `TextInfo` methods of the same names, over a `Plan` ([Text operations](#text-operations)) |
| a key passed with `gesture.send()`, then a poll for the caret | `cx.send_caret_key()`, then the caret wait's passes, `has_caret_moved` ([idioms](idioms-flow.md#send-a-key-then-poll-until-the-value-changes)) |
| `api.copyToClip(..)` | `cx.blocking(Clipboard::write(text))` ([idioms](idioms-flow.md#synchronous-action-then-speech-by-its-result)) |
| `config.conf[..]` | the `Settings` record read at the job's turn; the settings a read needs travel in its request |

## Text operations

NVDA's `TextInfo` operations, each with its method and the step it sends, are one table, the text interface's "The operations" ([the design](../design/rewrite/text-interface.md#the-operations)); [Text](text.md) says how a porter uses it.
