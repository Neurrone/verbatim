# mockapp

The scripted provider of the real-API matrix ([verbatim-api-matrix](verbatim-api-matrix.md)) and of `verbatim-uia`'s failure-path tests: a real, separate-process Win32 application that answers `WM_GETOBJECT` as a genuine out-of-process UIA or MSAA provider over a JSON fixture tree, and on command holds a call, makes an element gone or leaves a property missing. Its binary depends on `verbatim-model` (`Role`, `State`, `StateSet`), and on `verbatim-uia` and `verbatim-faults` only through its `faults` feature; its tests also use `verbatim-process`. Running it by hand, and its stdin commands, are in [Running mockapp by hand](../../how-to/mockapp.md).

## The command line

`mockapp --fixture <path.json> --backend <uia|msaa> [--title <title>] [--show] [--count-registrations]` creates one top-level window titled `--title` (default `mockapp`), hidden unless `--show` is given, prints `ready` once the provider answers, and then applies stdin commands until `quit`, acknowledging each with `applied` or `rejected: <reason>` once it has taken effect. With `--count-registrations` the UIA root also implements `IRawElementProviderAdviseEvents`, so the tests can see a client's event registrations come and go; it is off otherwise, since the interface changes the calls UIA makes.

## The fixture

One JSON object per node, the root being the window itself (`fixture.rs` holds the parser and the role and state name tables). The matrix's fixtures use:

- `id`, `role` (a `Role` in snake case), `name`, `value`, `states` (`State`s in snake case), `description` and `children`.
- `text`: on UIA the node serves the text pattern over it (`uia::text`); on MSAA, which has no text interface, mockapp makes a real multi-line Win32 edit control holding the first such text (`edit`), the classic one, or Common Controls version 6's with `edit_version_6`. Each edit control is subclassed so that `hold` also holds the next message a client sends it from another thread (`InSendMessage`), inside its window procedure, as a hung application holds a reader's message.
- `controller_for`: the `id` of the node its `ControllerFor` property names (UIA).
- `control`: `false` leaves the node out of UIA's control view.
- `nested`: how many groups stand between the node and its parent, for a tree deeper than JSON nests.
- `client_role`: on MSAA the node answers its role as `ROLE_SYSTEM_CLIENT`.
- `location`: the node's left, top, width and height.
- `native`: `group_box`, a real group box and, for each of its children, a push button made after it in the same window, each at its `location` in the window's client area (`group_box`); or `tree_view` or `list_view`, a real comctl32 control in place of a scripted node, read through its own MSAA implementation and messages, made in a Common Controls version 6 activation context from the embedded `mockapp.exe.manifest` (`common_controls`); a list view takes `columns`, each a header and a width.

The parser accepts the provider's other fields, such as the detail properties, and the text pattern's formatting and failures; each is documented on `RawNode` in `fixture.rs`.

## Modules

- `window`: the host window on a single-threaded apartment, whose message loop must keep pumping, since every provider object is apartment-bound and cross-process calls are marshaled onto it. It dispatches `WM_GETOBJECT` to the backend and applies the commands the stdin thread posts, woken by a payload-free message.
- `stdin`: the command parser and the reading thread, which applies `release` and `await-advised` itself, since the window thread may be the one held.
- `tree`: the scripted tree, a flat arena shared behind a mutex by the providers and the commands; index 0 is the root.
- `uia` and `uia::text`: the UIA provider, a COM object per node, the root alone a fragment root, with small pattern objects (toggle, expand and collapse, value, selection, invoke and text), since UIA's cache requests ask for the pattern before trusting a cached value.
- `msaa`: the MSAA provider, every node a full `IAccessible` addressed by the client object (the root) or a positive object id (`index + 1`). It never answers UIA's root object id, so the window is read through MSAA.
- `hits`: where every provider call starts, so `slow` delays it and `hold` holds it, printing `held <method>`, or, through `edit`'s window procedure, the edit control's next message from a client, printing its name; and the registrations `--count-registrations` counts, read with `WM_APP + 4` (`wParam` the event id) and waited for with `await-advised`. The tests compile this file into their own module, so the message number cannot drift.

## The tests

`tests/time_limits.rs` and `tests/failure_paths.rs` test `verbatim-uia`'s subscription against mockapp: a held read or move returns at UIA's timeouts, a second registration waits behind the first's held move, and a handler whose removal failed is removed at the close or when the registering thread ends. They arm fault points, so they need the `faults` feature and only `cargo xtask faults` (part of `cargo xtask ci`) builds and runs them. Each runs through `tests/common/harness.rs` instead of libtest: each test in a process of its own on a desktop of its own, so no window reaches the interactive desktop, and the process ends with `TerminateProcess`, skipping UI Automation's detach code ([Faults in UI Automation](../uia-bugs.md), "A process that used UIA can hang or crash as it exits").
