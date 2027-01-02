# Running mockapp by hand

How to run `mockapp` on its own against a fixture, and the stdin commands that drive it. Its design, command line and fixture format are in [mockapp's documentation](https://github.com/Neurrone/verbatim/blob/main/crates/mockapp/src/main.rs).

Build it and run it against one of the matrix's fixtures, with the window shown so an inspection tool can find it:

```
cargo build -p mockapp
target\debug\mockapp.exe --fixture crates\verbatim-api-matrix\fixtures\focus.json --backend uia --show
```

`--backend` is `uia` or `msaa`; `--title` names the window (default `mockapp`), so two can run side by side. The process prints `ready` once its provider answers, then reads one command per line from stdin, answering each with `applied` or `rejected: <reason>` once it has taken effect:

- `set-text <id> <JSON string>` replaces a node's text and raises nothing. A range a client holds past the text's new end is then at that end. UIA-only.
- `set-value <id> <text>` gives a node another value and raises nothing. UIA-only.
- `set-name <id> [<text>]` renames a node, or clears its name with no text, raising the backend's name change.
- `set-description <id> <text>` gives a node another description, raising `EVENT_OBJECT_DESCRIPTIONCHANGE` (MSAA only).
- `caret <id> <start> [<end> [end]]` selects a text node's text from `start` to `end`, UTF-16 offsets, raising no event, and is refused for a node without text, a start after the end or an end past the text's; with `end`, `TextPattern2`'s caret is the selection's end (UIA only). On MSAA the node must be the one the edit control holds, and the offsets are the control's own, each line break two.
- `select <id> <start> [<end> [end]]` does what `caret` does, then raises UI Automation's text selection change, on UIA only.
- `focus <id>` moves the focus to a node and raises the backend's focus change: UI Automation's, or `EVENT_OBJECT_FOCUS` naming the node.
- `raise <id> <event or property id>` has a node raise UI Automation's event of that number, or its event of a change of the property of that number, with nothing else changed. A JSON value after a property's number, a string, number, Boolean or an array of nodes' ids for elements, is the change's new value. A notification (20035) says `Raised`, and an active text position's change (20036) has no range. On MSAA the number is a `WinEvent`'s.
- `focus-edit` gives the edit control the keyboard focus, so that it has a caret, on MSAA only.
- `focus-control <hwnd>` gives one of the window's real controls, or the window itself, the keyboard focus.
- `focus-item <row>` moves the focus of the first list view to a row, from 0; `select-item <row|all> <on|off>` selects or clears one row or every row and leaves the others.
- `popup-menu <JSON array of strings>` opens a real popup menu of those items, which Escape or a click elsewhere closes. It takes keys posted to the window.
- `unlink <id>` takes a node from its parent, which no longer lists it, as a page that takes a link away and keeps its text; UIA only.
- `disconnect <id>` makes a node gone where it stands: its parent still lists it, but every call on it, and on an object that a client holds of it, such as a pattern or a range, fails, `UIA_E_ELEMENTNOTAVAILABLE` on UIA and `RPC_E_DISCONNECTED` on MSAA. `disconnect <id> <method>`, such as `disconnect news RangeGetText`, has it go in the next provider call to that method, before the call answers, and so in the middle of a remote program's run (UIA only).
- `loop <id> <to>` makes a node give another, or itself, as its last child too, so that the tree loops.
- `client-identity` makes the root answer as Windows' own client object does: `IAccIdentity` with the window's `OBJID_CLIENT` address, and the window object as its parent (MSAA only).
- `answer-property <property id> <fail|empty|usual>` makes every UIA `GetPropertyValue` for that property fail, answer empty, or answer as usual again, and is refused for a property that a control pattern gives, such as the toggle state, but not for whether the pattern is available; `answer-acc-role <fail|empty|usual>` does the same for MSAA's role.
- `answer-acc-navigate <fail|usual|child id>` makes every MSAA object's `accNavigate` fail, answer as usual again, or answer that number.
- `answer-acc-parent <hwnd>` makes the root's `accParent` answer that window's client object, as an application's does whose tree leaves out its window's own object (MSAA only).
- `host-caret <lines>` makes a caret that blinks in the host window, which then answers `EM_GETLINECOUNT` with that many lines, and `host-caret hidden` hides it.
- `slow <ms>` answers every provider call that much later from now on; `slow 0` answers at once again.
- `edit-text <JSON string>` replaces the MSAA edit control's text with the string exactly, by `WM_SETTEXT`, raising no event; a JSON string, so a line break is an escape and a bare line feed stays one.
- `hang` has the window's thread handle no message until `release`, as a hung application's does; started with `--no-ghosting`, mockapp has asked Windows to put no ghost window in its window's place meanwhile.
- `while-hung <command>` has the thread that `hang` holds apply a change to the tree, such as `focus <id>`, and go on handling no message.
- `hold` holds the next provider call, or the next message a client sends the edit control, whichever comes first: mockapp prints `held <method>`, or `held <message>` such as `held EM_GETSEL`, as it begins, and it waits until `release`, which the reading thread applies, since the window thread is the one held.
- `thread-window` makes a hidden top-level window on a UI thread of its own and answers `thread-window <hwnd>`; `close-thread-window <hwnd>` closes it.
- `quit` exits.

A blank line is ignored, and any other line, one that is not UTF-8 included, is rejected in its place. A failed read of stdin is reported on stderr, and no command is read after it.

The real-API matrix's tests, which start it, use the interactive desktop and run under the desktop rules ([verbatim-api-matrix](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-api-matrix/src/lib.rs)).
