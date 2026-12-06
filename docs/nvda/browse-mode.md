# Browse mode and tree interceptors

Browse mode is the user-facing document model: a document becomes a
navigable text surface with single-letter quick navigation, and keys
either operate on that surface ("browse mode") or pass to the
application ("focus mode" / pass-through). The machinery is the *tree
interceptor* (`source/treeInterceptorHandler.py`,
`source/browseMode.py`); virtual buffers ([Virtual buffers](virtual-buffers.md)) are one
implementation, UIA documents another.

## Tree interceptors

A `TreeInterceptor` claims an NVDAObject subtree: while alive, events
and scripts for any object within the root's subtree are offered to
the interceptor before the object ([Event handling](events.md), [Keyboard input](input.md)).
`treeInterceptorHandler.update(obj)` creates one when an object's
`treeInterceptorClass` wants it (documents advertise this; the class
factory is how Gecko documents get a `VirtualBuffer`, UIA documents a
UIA `BrowseModeDocumentTreeInterceptor`, Word documents theirs), keeps
a runningTable, and kills interceptors whose roots die
(`_get_isAlive`, `killTreeInterceptor`).

`BrowseModeTreeInterceptor` (`browseMode.py`) adds the mode logic;
`BrowseModeDocumentTreeInterceptor` adds a caret over a document
(`CursorManager` mixed over the interceptor's TextInfo;
[Review modes](review-modes.md) and [TextInfo](text-infos.md)), selection, and say-all
integration. `VirtualBuffer` and the UIA browse mode
(`source/UIAHandler/browseMode.py`) both derive from it.

## Pass-through: the two-mode dance

`passThrough` is the boolean; the rules around it are the feature:

- Gestures: NVDA+space toggles pass-through
  (`globalCommands.script_toggleVirtualBufferPassThrough`,
  globalCommands.py 2575); Escape returns to browse mode
  (`script_disablePassThrough`). In `BrowseModeTreeInterceptor`'s
  `__gestures` (browseMode.py 894 to 911), Enter, numpad Enter and
  Space activate the browse position (`script_activatePosition`),
  while modified Enter (Control, Shift, Alt and their combinations),
  Applications, Shift+Applications and Shift+F10 pass through
  (`script_passThrough`, line 766: it first focuses the last
  focusable object under the browse caret, then sends the key on). In
  browse mode, plain character keys are *trapped*
  (`script_trapNonCommandGesture`) so typing does not leak into the
  app.
- Automatic switching: on focus changes and caret moves,
  `shouldPassThrough(obj, reason)` (line 366) decides per object:
  editable fields, combo boxes, applications-role subtrees and the
  like flip to focus mode; most read-only controls do not flip
  (read-only edits, combo boxes and table cells still do); quick
  navigation always turns focus mode off. Two settings gate the
  automation
  (config/configSpec.py 220 to 221):
  `virtualBuffers.autoPassThroughOnFocusChange` (default on) and
  `virtualBuffers.autoPassThroughOnCaretMove` (default off).
  `disableAutoPassThrough` (set by explicit user toggling) suppresses
  the automation until the user re-enables it.
- Every flip is announced by sound (browseMode.wav / focusMode.wav)
  or speech (`reportPassThrough`).

The subtle contract Verbatim should note: in browse mode the
*application still has real focus somewhere*; NVDA maintains a
separation between the browse caret and the system focus/caret,
syncing them in both directions — most browse-mode bugs in any
screen reader are failures of this bidirectional sync. The browse
position follows real focus events. The system focus follows the
browse caret only when a caret move flips to focus mode on a
focusable object (`_set_selection`, browseMode.py 1940 to 1987), and
when an activation or pass-through key first focuses the last
focusable object under the caret (`_focusLastFocusableObject`, line
744).

## Quick navigation

Single letters (h heading, k link, b button, f form field, t table, …
shifted for backward) are scripts on the interceptor mapping to
`_iterNodesByType(itemType, direction, position)` — implemented by
each document type: attribute searches in the vbuf storage
([Virtual buffers](virtual-buffers.md)), UIA property/custom searches for UIA
documents. Results are `QuickNavItem`s (`browseMode.py`) that report
themselves and move the caret. The elements list (NVDA+F7,
`script_elementsList`) is the dialog over the same iteration. Table
navigation (Ctrl+Alt+arrows) similarly delegates to per-document cell
resolution.

## Documents without buffers

The UIA browse-mode implementation
(`source/UIAHandler/browseMode.py`) reuses all of the above with
TextInfo primitives on live UIA text ranges instead of a cached
buffer: no injection, no staleness, but every movement is a live
cross-process call (mitigated by remote ops for bulk reads;
[UIA remote operations](uia-remote-ops.md)). Word's classic browse mode similarly rides the
object model. The mode logic, quick nav vocabulary, and pass-through
behavior are identical across implementations — the differences are
purely in the TextInfo/node-iteration substrate.
