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
proves is in the multithreaded apartment. It has a UI Automation client of its
own, and keeps the cache requests it builds by the property ids they ask, and
the raw and control view walkers; it judges nothing.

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
- `has_provider` is the raw probe, which answers no provider for a probe that
  timed out, was refused, or found no window.
- `register` and `unregister` are not built yet: each logs a defect.

`Programs` is how a platform answers the steps a program may run as one.
`CallsOnly`, the listener's and every callback's and root's, runs each by
calls and holds no program cache, so the listener cannot build a program. It
logs a defect at each new connection (`window_element`), and still makes it,
since only an application's outpost connects to it anew.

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
