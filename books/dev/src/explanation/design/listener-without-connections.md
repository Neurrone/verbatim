# The focus listener without connections

Only an application's own outpost connects to it or sends it a remote operation; the focus listener reads only elements it holds. The rule is a reader platform's `Runs` (`crates/deterministic/verbatim-reader-rules/src/platform/composed.rs`): `Runs::Listener` runs every step by calls and makes no new connection, and `Runs::Outpost` connects to its own application. The UI Automation faults it works around are in [Faults in UI Automation](../../reference/uia-bugs.md).

Terms used here:

- A connection is a UI Automation call that reaches a window by its handle: `ElementFromHandle` and its cache-building form, `UiaHasServerSideProvider`, and `GetFocusedElement` and its cache-building form, which reach the focused window the same way.
- A held element is one the calling process already has: an event's sender, as UI Automation delivers it with its cache, or an element reached from one by a call on it.
- The raw probe is the arbitration probe as one window message, `WM_GETOBJECT` with `UiaRootObjectId` (`crates/verbatim-uia/src/probe.rs`), not a connection.

## Why

While a remote operation from one process waits in an application, a new connection from another process to any window of that application fails without an error: `UiaHasServerSideProvider` answers "no" after about 3 seconds, and the lookups return UI Automation's window proxy after the connection timeout ([Faults in UI Automation](../../reference/uia-bugs.md), "A new connection fails while another process's remote operation is queued"). Calls on held elements are only delayed, never answered by a proxy, and two remote operations from different processes do not collide. So when only an application's outpost connects to it and sends it remote operations, and the listener calls only held elements, none of Verbatim's own calls is a connection that waits behind another of its processes' remote operations, and no lock between the two processes is needed. The connections that UI Automation makes by itself inside Verbatim's processes are not covered (see Limits).

## The rule

- An outpost may send remote operations into its application, connect to its windows by handle, and walk up within it. It does not connect to, or send a remote operation into, a window whose provider process is another.
- The listener makes no remote operation and no connection. Its calls into applications are on held elements, and it probes a window only with the raw probe. Where a check needs a connection, as the check that a console reports its formatting does, the listener does without it (`crates/deterministic/verbatim-reader-rules/src/node.rs`). The lookups by handle and of the focus are `verbatim_reader_rules::platform::Connecting`'s, which only an outpost's platform gives, so a step both kinds of reader run says what it does without one.
- An element whose application gives it no parent, such as one that has just gone, has its parent found by window. Where that window is read through UI Automation, its element comes only by a connection, so the listener's walk up from a focus stops there. It stops too at a window read through MSAA, which it does not read. Its answer names the window and the API it is read through, and Core has the outpost of the focus's program go on from there, in the request that also finds the focus ([ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "A UI Automation focus read"). Only the answer to the read of a focus event can end so. A window of another program ends the walk at the program's edge instead, and where the outpost cannot go on, Core takes the ancestors found so far as the chain.
- Every probe is the raw probe, the outposts' as well as the listener's, because `UiaHasServerSideProvider` answers a false "no" after 3 seconds for a new console window while another process has an event handler.

UI Automation's connection timeout is its default of 2 seconds and the transaction timeout 10 seconds (`verbatim_uia::UIA_CONNECTION_TIMEOUT` and `UIA_TRANSACTION_TIMEOUT`).

## Limits

- UI Automation's own focus tracking in the listener's process sends each focus event's window the raw probe's message, and connects through its MSAA proxy to a window without a provider; these are not Verbatim's calls and stay.
- When an outpost removes its event handlers, UI Automation in the outpost connects to other applications by itself. Such a connection can meet one of another of Verbatim's processes in the same application, and then takes UI Automation's connection timeout: three removals took 2.1 to 2.2 seconds in the recorded runs of 2026-12-25. When removals run is not changed for it.
- When a call on a held element returns a child window's element, UI Automation's client side sends the parent window across the process boundary the message a connection begins with, and connects to it when it has a provider, so the read waits for the parent's thread. NVDA's client receives the same elements.
- A second form of the collision needs no remote operation: a new connection waiting in a busy application sometimes fails when another process's new connection waits there too and a third process has a call pending. UI Automation's own connections in Verbatim's processes, and other software, can still make it. The test agent, which is such software, follows the focus by one handler registered before Verbatim starts and looks nothing up while a scenario runs (`crates/verbatim-agent/src/evidence/follower.rs`).
- A lookup answered by UI Automation's window proxy in place of the application's own element, which one of these collisions can still cause, is taken as the window's own element, as NVDA takes it.
