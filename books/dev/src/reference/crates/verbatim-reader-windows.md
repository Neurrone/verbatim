# verbatim-reader-windows

The rewrite's readers on Windows: the calls the listener and the outposts make,
as the Windows `Platform` of
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md), and the
threads that make them. It is in the Windows tier and in no role, so it may
reach both roles' logic crates while neither reaches it. Its code is safe:
every unsafe call is in the wrapper crates, [verbatim-uia](verbatim-uia.md),
[verbatim-ia2](verbatim-ia2.md) and [verbatim-win32](verbatim-win32.md).

## The Windows `Platform`

`WinPlatform<M: Programs>` makes each of the trait's calls as one call of UI
Automation, MSAA or Windows, on the thread that made it, which its `Mta`
proves is in the multithreaded apartment. A worker's has a UI Automation
client of its own (`WinPlatform::new`); a callback's and the root's share the
process's client (`WinPlatform::shared`, an `AddRef` of the client
`events::Hearing` holds). It keeps the cache requests it builds by the
property ids they ask, and the raw and control view walkers; it judges
nothing.

- An element is `Element`, an `InMta` of UI Automation's, so it crosses from
  the thread that heard it to the worker that reads it. A text range and an
  MSAA object never leave their worker.
- A failed call is parsed once: refused by the call gate is `Refused`, a gone
  element or disconnected object is `Gone`, and any other failure `Failed`. A
  `VARIANT` is parsed into the trait's `Value`; an object or another type is
  no value, and fails the read.
- Windows' 0 for no window and a process that has ended are the trait's
  `None`, read with `verbatim-win32`'s functions at this boundary.
- A text range is changed on a copy, since the trait's range is one that no
  call changes.
- `message` sends only an `IntegerMessage`, a message whose parameters are
  integers; another is a defect, and is not sent.
- `provider` is the raw probe, parsed by `RawProbe::answer`: a provider,
  none, a timeout or a failed message, each its own `ProviderAnswer`; a
  window gone fails the call, and a probe the gate refused is refused.
- `register` opens a registration of `verbatim-uia`'s keyed by the follow's
  request number, made on its registering thread, so no handle lives on a
  worker: the desktop's for the listener (the focus handler, then the global
  group's automation events, in NVDA's order), or an element's for an
  outpost (the followed properties' changes, the caret's, and the text's,
  which only the extended groups hold), its group by the follow's.
  `unregister` closes it by its number.

`Programs` is how a platform answers the steps a program may run as one.
`CallsOnly`, the listener's and every callback's and root's, runs each by
calls and holds no program cache, so the listener cannot build a program. It
logs a defect at each new connection (`window_element`), and still makes it,
since only an application's outpost connects to it anew.

## Callbacks and hooks

The `events` module holds what Windows' callbacks give a root, as
`Delivered`: an event of the desktop, an event of a followed element with
its nearest window's facts, or a window's destruction. Each UI Automation
handler builds what it heard with the shared builder
(`verbatim_reader_rules_rewrite::event`) on its callback thread, with a
platform made for the call from the shared client, and hands it to the root;
the registration's handler catches a panic and drops the event. `Hooks`
starts the hook thread, `verbatim-ia2`'s event thread at its high priority,
under the refusing gate (`Refusing`, a call gate whose charge is always
dead), with the listener's `WinEvent` kinds over the desktop or an outpost's
windows' destruction on its application.

The `waiter` module's `Waiters`, on the root thread, open each process the
root awaits and hand its handle to a waiter thread with room, which waits on
up to 63 and tells each exit; one that has exited already, or whose id names
a later process, is told at once.

## The shell and the executables

`shell::run` serves a `Root`, the executable's adapter of its role's
reducer, on the main thread at high priority under the refusing gate: it
waits on one completion port for Core's frames, its writes' completions,
the inbox's items (workers' outcomes, callbacks' events, exits) and the
root's due time; steps the root once per input in order; and makes its
effects in order. A job for a worker it has no channel for, or for an
abandoned one, is a defect that ends the process. At the end of Core's
pipe, an undecodable frame or a failed write it ends cleanly: every keyed
registration closed, the hooks removed, every worker sent its end and
joined, abandoned ones included, the waiters ended, and the process ended
without detach code. A panic on one of its own threads ends the process
through `install_panic_hook`, before any unwinding.

The crate's two executables, `verbatim-listener-rewrite` and
`verbatim-outpost-rewrite`, parse the launch arguments of
`verbatim_process::arguments`, take their inherited pipes and run the shell
with their role's root; the outposts' workers run every step by calls until
the programs are built.

## Workers

`worker::spawn` starts a worker's thread: it joins the apartment, makes its
platform, installs its call gate, and runs each `ToWorker::Job` it is sent,
giving the outcome to its caller with the thread's call count logged, until
`ToWorker::End`. It then lets go of its objects, removes its gate, releases
UI Automation's objects of the thread and leaves the apartment.

`Lease` is the root's hold on a worker; the worker's gate holds a `Leased`,
which says the worker is abandoned once the root drops its lease. From then
on, each call the worker would make into an application fails with
`Refused` and is not made, so an abandoned job makes no further call once its
stuck call returns.
