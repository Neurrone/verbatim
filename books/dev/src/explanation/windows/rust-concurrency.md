# Rust concurrency as Verbatim uses it

The Windows IPC primitives have their own explainer ([IPC](ipc.md));
this file covers the *Rust-side* concurrency vocabulary Verbatim is
written in, and how the two layers meet. It is for a reader fluent in
systems programming who has not written concurrent Rust. Unlike its
siblings, this file is specific to Verbatim: each primitive is
introduced with where the codebase actually uses it.

## The overall shape: threads, channels and Core's own async reducer

Verbatim uses no async runtime (no tokio). Core's jobs are `async fn`s,
run one at a time by Core's own small reducer on Core's thread, with no
reactor and no thread pool: the compiler splits each job at its waits,
so a feature reads top to bottom like NVDA's script
([ADR 0007](../../reference/adr/0007-the-rewrite.md); its runner is
`crates/verbatim-core-rewrite/src/machinery/reducer/runner.rs`, and the
product's current Core has its own driver in
legacy:old/verbatim-core/src/event_queue/driver.rs). Everything else is a
dedicated OS thread (`std::thread::spawn`) owning blocking calls, and
threads talk through channels or completion ports. This is a
deliberate fit for the domain: the blocking calls are Windows calls (COM, pipe reads, `WaitForSingleObject`,
synth `speak`), which an async runtime cannot await anyway without
parking a thread per call — so the thread-per-role design pays the
same thread cost with far less machinery. Examples of the pattern:
the speech reducer's thread (`verbatim-core-shell`, `speech/reducing.rs`), the
input hook thread (`verbatim-input-windows`), the relay thread, which
serves every child's pipe to Core and every child's writes on one
completion port (`verbatim-supervisor`), the outpost's worker, and the
agent's two tunnel copy threads (`verbatim-agent`).

Rust's contribution is that this style is *safe*: the compiler's
`Send`/`Sync` rules make it a type error to share non-thread-safe
data across threads, so the review question "can these two threads
race on this?" is mostly answered by "it compiles."

## Channels

Two channel families appear:

- `std::sync::mpsc` — the standard library's multi-producer,
  single-consumer queue. Fine for simple pipelines; used where
  nothing fancier is needed.
- `crossbeam_channel` — the de-facto standard upgrade
  (multi-consumer, `select!` over several channels, better
  performance). The GUI
  (`crates/verbatim-gui/src/gui_core.rs`) uses it.

A third queue is not a channel: Core's thread, speech's, a reader's
main thread, the control plane's and the I/O thread's each take their
inputs from an I/O completion port
(`crates/verbatim-process/src/port_queue.rs`), so the items every
thread posts arrive in one order, and a post never waits.

Vocabulary that matters when reading call sites:

- `bounded(n)` vs `unbounded()`: bounded channels apply backpressure
  (a full channel blocks senders — or fails `try_send`); unbounded
  never block senders but can grow without limit.
- `send` blocks (bounded, full); `try_send` never blocks and returns
  an error when full or disconnected. The input hook must never block
  ([Windows and messages](windows-and-messages.md) explains the OS
  timeout) and must never lose a key, so it reports each key through
  callbacks that post to completion ports, whose post never waits and
  takes no lock, and touches no lock itself
  (`crates/verbatim-input-windows/src/lib.rs`, "The never-block
  constraint"). When you see `let _ = tx.try_send(...)`, the
  dropped-work case is a design decision worth interrogating.
- `recv_timeout(d)` is the blocking-with-deadline receive; a
  disconnected channel (all senders dropped) ends `recv` loops — the
  usual clean-shutdown signal, no explicit stop flag needed.

## Shared state

- `Arc<T>` — atomically reference-counted shared ownership; the
  standard way to hand one object to several threads. `Arc<Mutex<T>>`
  adds mutation with a lock. Verbatim keeps `Mutex` use rare and
  small (e.g. the agent's table of running jobs,
  `crates/verbatim-agent/src/jobs.rs`); most sharing is message
  passing instead.
- Atomics (`AtomicU64`, `AtomicBool` with `Ordering`) — lock-free
  counters and flags, e.g. the lowest part of speech that is still to be
  heard, which speech's thread raises and the audio thread reads, and
  the pause flag (`crates/verbatim-audio/src/mixer/part_lane.rs`,
  `PartControl`). For counters and flags, `Ordering::Relaxed` vs
  `SeqCst` subtleties rarely matter; treat any *pair* of atomics that
  must be observed consistently as a red flag in review.
- `OnceLock` — thread-safe lazy one-time initialization (a modern
  replacement for static init patterns).
- `arc_swap::ArcSwap` — the specialist: readers load an `Arc`
  snapshot with no lock at all, and a writer replaces the whole value
  in one atomic store. Verbatim uses it (as `ArcSwapOption`) for
  Core's view of the foreground window (`ForegroundView` in
  `verbatim-input-windows`): the hook thread reads it for a key it may
  hold without ever contending a lock, and Core replaces it in one
  store. The idiom to recognize: *snapshot semantics* — a reader
  keeps a consistent (possibly slightly stale) view for the duration
  of its use, and nobody blocks anybody.

## Panics, threads, and cleanup

- A panic on a background thread kills only that thread; whoever
  joins it or holds its channel sees a disconnect. Guard threads
  whose death must be noticed. A child process's death is noticed the
  same way: the relay reports a child's end of stream to Core, whose
  generation record replaces it.
- `std::panic::catch_unwind` runs a closure and turns a panic into a
  `Result` — the E2E registry uses it so a panicking scenario body
  still runs teardown before the panic is re-raised.
- RAII guard structs (`Drop` impls) are the cleanup idiom
  everywhere: `ScenarioRun`'s Drop kills every launched process,
  `InputHook`'s Drop uninstalls the hook, handle wrappers close
  their `HANDLE`s. In Rust code review, "what happens on early
  return or panic?" is answered by asking "what does Drop do?" —
  there is no separate cleanup path to audit.

## Where Rust meets the Windows primitives

Verbatim calls Windows through the `windows`/`windows-core` crates —
generated bindings where each API is `unsafe` to call and returns
`Result`-wrapped `HRESULT`s. The patterns to know when reading those
modules:

- **Handle ownership**: raw `HANDLE`s are wrapped promptly in types
  whose Drop calls `CloseHandle`; a bare handle passed across
  functions is a review smell. Job objects
  (`CreateJobObjectW` + kill-on-close in the supervisor) are pure
  RAII: dropping the job handle is what kills the child tree.
- **OVERLAPPED I/O on every pipe**: a synchronous pipe handle
  serializes reads and writes at the driver level, so one thread
  reading would stall another writing the same pipe. Every pipe end
  is therefore opened with `FILE_FLAG_OVERLAPPED` — not for
  async-style scalability, but because full duplex requires it. A
  thread then reads an end in one of three ways: blocking on it
  alone, through a completion port shared with other ends (the
  relay), or by waiting on its event with others
  (`crates/verbatim-process/src/transport.rs`; the control
  plane's pipe and the agent tunnel each document the same reason,
  `crates/verbatim-control/src/plane/pipe.rs`,
  `crates/verbatim-agent/src/tunnel.rs`). A blocked read is ended by
  `CancelIoEx` from another thread (the agent tunnel), by closing the
  handle, or by the peer closing.
- **Waitable everything**: `WaitForSingleObject` on process handles
  (did the app die?), events, and mutexes
  (`single_instance` uses a named mutex plus an event to implement
  replace-the-running-instance). The composite idiom "wait on
  {work done, cancel}" appears wherever a blocking Windows call
  needs a deadline — the same shape NVDA's watchdog uses
  ([IPC](ipc.md) covers the objects themselves).
- **COM apartments are per-thread state** ([COM](com.md)):
  `CoInitializeEx` choices are made where threads are born — the UIA
  client threads and the outpost's worker each own their apartment
  and their own `Uia` client, which is why those objects are never
  sent across threads. The type system helps (COM wrappers are mostly
  `!Send`), but apartment discipline is one of the few concurrency
  properties Rust cannot fully check, so review it by hand.

## Reading order into the code

Good first files, in order of increasing intricacy:
`crates/verbatim-input-windows/src/lib.rs` (a thread, never-blocking
reports, arc-swap), `crates/verbatim-speech` (two named threads,
command channels, a cancel generation), legacy:old/verbatim-outpost/src/outpost/mod.rs
(one worker per application, abandoned and replaced when Core cancels
its request for the foreground),
`crates/verbatim-agent/src/tunnel.rs` (overlapped duplex relay).
