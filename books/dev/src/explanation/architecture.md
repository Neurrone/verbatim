# Verbatim Architecture

Verbatim is a screen reader for Windows 11, version 24H2 or later (x64 and
ARM64, both first-class), with no fallbacks for older Windows, written in
Rust. It matches NVDA's speech so that NVDA's users feel at home, and is
informed by NVDA's source (vendored under `nvda/` for reference) but not
constrained by its architecture.

This page is the one to read first. It says which processes Verbatim runs
and what each owns, lists the decisions of record that stand, and points
to where each area's detail lives. [The glossary](../reference/glossary.md)
defines Verbatim's own terms.

## Where the code stands

Verbatim is being rewritten on main, keeping its readers in processes of
their own and porting each area against NVDA ([ADR 0007](../reference/adr/0007-the-rewrite.md);
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md)).
The work is in phases, the skeleton first and then the product, today's
Verbatim rebuilt on it ([the roadmap](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap.md)).

- **Built for the rewrite so far:** Core's queue and async reducer
  ([verbatim-core-rewrite](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-rewrite/src/lib.rs)),
  the readers' logic ([verbatim-listener-logic-rewrite](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-listener-logic-rewrite/src/lib.rs),
  [verbatim-outpost-logic-rewrite](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-outpost-logic-rewrite/src/lib.rs),
  [verbatim-reader-rules-rewrite](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-reader-rules-rewrite/src/lib.rs)),
  and the replay that tests them
  ([verbatim-scenario-replay](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/lib.rs)).
  Its processes run on the desktop: Core's shell
  ([verbatim-core-shell](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/lib.rs)), the
  readers' binaries ([verbatim-reader-windows](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-reader-windows/src/bin/outpost.rs))
  and the guardian ([verbatim-guardian](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-guardian/src/main.rs)).
- **The product before the rewrite** is on the `legacy` branch, tagged
  `pre-rewrite`. Its crates are deleted from main, and each of its features
  returns with its tests in the phase that owns its area.

## The founding rule

**No thread that produces output (speech, braille, tones) or handles input
may ever make a blocking call into another application.** A cross-thread
`SendMessage` blocks until the receiving thread processes it, and a COM call
into a single-threaded apartment rides the same queue with no default
timeout, so a hung or busy application blocks any synchronous caller
indefinitely. NVDA's watchdog exists to detect its one working thread
stalling, and its issue record documents both failures: the foreground
application hanging the reader, and busy background applications lagging
it through event floods behind slow synchronous queries
([Main loop and watchdog](https://github.com/Neurrone/verbatim/blob/main/docs/nvda/main-loop-and-watchdog.md)).
This rule is why each application has its own outpost (D9) and why the
focus listener's callbacks make no cross-process call (D13).

## The processes and what each owns

Every fact has one owner, and others learn it from one-way reports or
views ([ADR 0006](../reference/adr/0006-one-owner-per-fact.md)).
Core owns every word, every rule and
every fact across applications; the readers tell Core of each event and
read only when Core asks ([ADR 0003](../reference/adr/0003-readers-tell-core-asks.md)).
The rewrite keeps the readers in processes of their own, launched and held
by Core with no supervisor process, and runs speech in Core's process
(ADR 0007, "The processes"). It gives each process
one reducer, whose calls are its effects
([the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md),
"Records, per process"):

1. **The guardian**, `verbatim-guardian.exe` until it takes the name
   `verbatim.exe`: it
   starts Core and starts it again after it dies, and owns the single
   instance, hang detection of Core and its dumps
   ([the guardian](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md)).
2. **Core**, which decides everything that is said. Its thread runs one
   queue of jobs, async functions run one at a time; only the running job
   writes Core's records, and events, keys and commands are judged in the
   order they arrived, as NVDA's one queue judges them (ADR 0007, "Values
   that go stale across a wait"). Core's process also holds the keyboard
   hook thread, the GUI thread (D4) and the control plane (D8). Its shell
   launches, holds and ends every child, keeps two unassigned outposts
   ready ([Focus in Core](design/focus-in-core.md), "Spare outposts"), and judges each child's liveness
   and its replacement
   ([`verbatim-core-shell`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/lib.rs)).
   The speech reducer runs on its own thread in Core's process, with no shared
   locks, and owns what is said and the running synthesizer, with its own audio thread for the mixer (D17); the speech settings are Core's ([Speech](design/speech.md)).
   Core's thread, the keyboard hook, the audio thread and the synthesizers'
   hosts all reach it by one port
   ([`reducing.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/speech/reducing.rs)).
3. **The focus listener**, one for the desktop (D13): it holds every
   desktop-wide registration and hook from its start, tells Core of each
   event, watches the exit of each program Core tells it to, and reads a
   UI Automation focus when Core asks.
4. **One outpost per application** (D9): it holds the objects behind the
   node ids Core holds and makes every call into its application, only on
   Core's request; its table of waiting requests, such as a caret key's
   watch, is all it keeps for Core between requests.
5. **Hosts** (D6, D18): one per extension in use, Verbatim's built-ins
   being one extension whose host always runs, and one per synthesizer,
   each launched by Core's shell. Today a synthesizer host,
   `verbatim-synth-host.exe`, runs each built-in engine, and no extension
   runs yet.

Each crate's root `//!` docs give the threads of its process.

### Containment and ending

Windows has no parent-child lifetime link of its own, so every spawned
process is created inside a job object with kill-on-job-close
(`PROC_THREAD_ATTRIBUTE_JOB_LIST`), contained from its first instruction
([verbatim-process](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-process/src/lib.rs)); if Core
exits for any reason, a crash included, the kernel closes the job handles
and kills every child. Control-plane clients such as `verbatim-inspect`
are not children and are in no job. Core and its children talk over
private pipes passed at spawn by handle inheritance, so no named endpoint
exists to discover or secure.

Outposts and the listener shut down cleanly whenever they end, and are
killed through their job past the shutdown limit
([containment](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md),
section 5). The limit is 1 second, decided by Dickson on
2026-11-06 and built in the product phase; 21 seconds until then
(`SHUTDOWN_LIMIT`). In the rewrite, when Core dies the guardian lets its
children shut down cleanly up to the same limit, then ends Core's whole
generation before it starts the next Core
([the guardian](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md)).
The clean attempt exists because killing a UIA client
in the middle of a call was the leading suspect in a crash of a Windows
Terminal it was reading, inside `UIAutomationCore.dll`, on 2026-10-08.

A child ends itself with `TerminateProcess` once its shutdown is done,
never by returning from `main`. Keep it that way unless the following is
solved: a process that has used UIA as a client sometimes hangs at full CPU
or crashes as it exits normally, inside `UIAutomationCore.dll`'s own
shutdown code, which walks a corrupt list in its telemetry of provider
connections, inferred to be a race on UIA's map of connections when three
or more client threads connect at once. A process that ends itself with
`TerminateProcess` never runs that code
([Faults in UI Automation](../reference/uia-bugs.md);
`uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/`).

### Recovery

Recovery is a ladder, cheapest rung first. Only Core stops waiting for a
request: when its window is found hung, at its due time, or when the
foreground leaves its window; the readers keep no deadline of their own
([ADR 0003](../reference/adr/0003-readers-tell-core-asks.md), "A frozen
window"). A thread blocked in a hung application's COM call cannot be
reclaimed (`ICancelMethodCalls` is unreliable and `TerminateThread`
corrupts the caller), so a worker still in the call when the foreground
leaves is abandoned and a fresh one takes the rest. Every outpost failure,
a crash, missed pings or too many abandoned workers, takes one path: Core
ends that generation and the application gets a spare or a new outpost,
with an exponential backoff between repeated failures and no giving up
while it runs ([ADR 0001](../reference/adr/0001-focus.md), "Spare
outposts"). Only process exit frees abandoned threads, so that is the one
rung that reclaims everything.

An outpost ends only when its application exits, when it fails or stops
answering, or when Verbatim exits, never for being idle; how outposts' memory is bounded is [the product phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/focus.md)'s.

## Decisions of record

Each decision keeps its number, since code and documents cite it. A
decision without a name beside its date is listed for Dickson to credit.

- **D1, dual accessibility backends.** UIA and MSAA/IA2 are both
  first-class client stacks behind the normalized model, with
  per-application arbitration picking the richest source; JAB joins last
  ([the Java Access Bridge phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/java.md)).
  Why: UIA alone serves WinUI, Terminal and modern Office, while browsers
  and much of Win32 are richest through MSAA/IA2. Decided 2026-07-13.
- **D2, the in-process helper.** An in-process helper, NVDA's nvdaHelper
  analog, ships with browse mode ([the browse phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/browse.md))
  and is required: it builds and repairs a web page's browse-mode buffer
  inside the browser, reads live region text at the event, as NVDA's does,
  and serves composed text in the application in front, only while a
  composing input method is active. It is part of its application's outpost
  and talks only to it, which treats what it sends as untrusted ([ADR 0003](../reference/adr/0003-readers-tell-core-asks.md),
  "Who holds what"). Until it ships, Verbatim injects nothing into another
  process. Why: NVDA shows in-process access is what makes large documents
  fast, and a page's text changes and live region text cannot be had from
  outside the application. A composition belongs to the application's own
  thread, but the keyboard hook knows from outside whether a composing input
  method is active, so a user who never uses one needs no helper for text
  fields. Decided 2026-11-13, composed text narrowed 2026-12-24 (Dickson).
- **D3, the end-to-end suite runs wherever an agent runs; CI is hosted
  runners only.** The suite talks to the agent at an address: loopback by
  default, on a hosted runner or a developer's machine, or the address of
  another machine or VM where the developer started an agent, on an
  isolated network ([the end-to-end guide](../how-to/e2e.md), "Running
  against another machine"). CI runs it silently on every change, recorded,
  with no self-hosted runners, no nested virtualization and never NVDA.
  The suite drives no hypervisor itself: Dickson ruled on 2026-11-20 that
  the Hyper-V harness go, since no one used it, and that driving a Verbatim
  on another machine stay. The agent has no authentication, so it is given
  an address other than loopback only on an isolated network, an accepted
  risk. Why: a suite needing no VM runs in CI and on
  the development VM alike. Decided 2026-10-01.
- **D4, the GUI is wxWidgets through a C++ layer.** The C++ layer,
  compiled by the GUI crate's build script through cxx, is widget glue
  only; Rust keeps `main` and all logic and resolves every string. The GUI
  stays in Core's process, and its interface to every other reducer is
  posted messages of plain serializable types, with no shared view of
  another reducer's state and no synchronous call into one; a dialog
  shows the values read as it opens. Why: wxWidgets
  accessibility is proven in NVDA's own GUI, C++ reaches all of it, and the
  build stays one cargo command. Decided 2026-10-06.
- **D5, the audio device seam.** The mixer (D17) writes to the
  `AudioDevice` trait, and WASAPI implements it. Why: backends can change
  without touching the speech pipeline. Decided 2026-10-04.
- **D6, extensions are Wasm components or contained native code.** Their
  WIT-defined API is deny-by-default, with capabilities derived from a
  component's imports, never declared; wasmtime is the runtime. Every
  extension, of every kind and native code included, runs in a contained
  host process of its own; Verbatim's built-ins are one such extension, in
  a host started with Verbatim and always running, so no Wasm runtime is in
  Core, the listener or an outpost
  ([the extensions design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/extensions-design.md)).
  What lives in Core and what in extensions is ADR 0007's, "What lives in
  Core and what in extensions". Why: unlike NVDA's Python add-ons, the
  surface is enumerable from the binary, an extension's crash, hang or
  escape from the runtime reaches only its own container, and one way of
  running modules serves built-ins and third parties alike. Decided
  2026-11-09 (Dickson).
- **D7, braille last.** Braille is the last phase but the magnifier, with
  its traits and pipeline seams present from the start. Why: no hardware is
  available for development. Decided 2026-07-13.
- **D8, one control plane.** Development tooling and the future Remote
  feature share one protocol, served on two endpoints: a narrow user
  endpoint, always on, and a developer endpoint only in developer mode.
  Why: Remote then rides on infrastructure the end-to-end tests exercise
  daily, and a user's machine exposes only what users' features need.
  Decided 2026-10-31 (Dickson).
- **D9, one outpost process per application.** Each application has its
  own outpost; a shared host stays a possible later optimization behind
  the same protocol. Why: a thread blocked in a cross-process COM call can
  only be abandoned, so process exit is the only full recovery, and
  per-application processes make it surgical. Weighed again against
  readers as threads in Core and against one process, and kept: all of a
  process's UIA events pass through one UIA worker thread, so a window
  named in a focus event that does not answer holds every application's
  ordinary events there for 2 to 4 seconds, an event flood of about 10,000
  a second stops that process's delivery for every application, and a
  crash inside UIA ends the whole process; the boundary costs about 2 MB
  and 3 wake-ups an event per application. Decided 2026-11-02 (Dickson).
- **D10, localization is Fluent.** Through `i18n-embed`, English is
  compiled in as the fallback, other locales load from a `locale` folder,
  and no user-visible string is hardcoded. Why: Fluent's grammar handling
  suits spoken messages, and translations ship apart from binaries.
  Decided 2026-07-13. The rewrite defines each phrase where it is spoken,
  with `msg!`, and generates the English file
  ([the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md),
  "Phrases").
- **D11, no display model until late.** Screen review projects the
  normalized tree spatially, with character extents where text interfaces
  give them, in the browse phase, and OCR in the OCR phase; a GDI display
  model comes in a late phase of its own, and only legacy GDI terminals
  wait for it. Why: it sees only GDI-drawn text, a shrinking share of the
  screen. Decided 2026-07-15.
- **D12, utterances stay structured.** Core emits semantic spans, and only
  the pipeline's last stage flattens them through a theme whose default
  speaks and sounds as NVDA does by default, plus Verbatim's own cues
  ([verbatim-config](../reference/settings-format.md), "Themes"). Why:
  earcons and voice styling become a theme swap. Decided 2026-10-07.
- **D13, the focus listener.** One permanent listener process holds every
  desktop-wide registration: the UIA focus handler and global event group,
  and every WinEvent hook but a console host's five events, which its
  outpost keeps; a transient hook of those five, held until a foreground
  event names the console host's thread, only names that thread for the
  keyboard hook and tells nothing. Its callbacks make no cross-process
  call; a check thread per application makes, as each UIA event is
  delivered and before its tell, the calls NVDA's handler for that event
  makes, and Core judges their results; it tells Core of each event, and
  reads a UIA focus only when Core asks, on a thread per application, with
  no remote operation or connection; with its answer Core asks the
  application's outpost to complete the read
  ([ADR 0003](../reference/adr/0003-readers-tell-core-asks.md), "Who holds
  what" and "A UI Automation focus read"). It reports every foreground
  change to Core, the only report of one, from which Core takes the
  keyboard hook's view, attention and its foreground record. Why: an
  outpost started after the event would miss the first focus, and a hung
  window holds every UIA event of the process with the focus registration;
  one desktop-wide hook keeps Windows' order of events across
  applications; one sender of the fact that a window came to the
  foreground needs no event from a held application; checks made inside
  the asked read would run behind the previous read and miss focuses in a
  burst, and a hung application stalls only its own check thread.
  Limitation, a known cost: while a window's thread in an application is
  busy, a new connection that the application's own outpost leaves pending
  there can hold the listener's reads into that application for up to one
  connection timeout
  (`uia-facts/a-pending-connection-holds-its-own-processs-other-calls/`).
  Which calls may reach another application is [ADR 0005](../reference/adr/0005-calls-that-reach-another-application.md)'s,
  explained in [the listener without connections](design/listener-without-connections.md).
  Decided 2026-11-13 (Dickson).
- **D14, attention follows focus.** Attention moves only on the focus
  listener's foreground change, never on a focus or an outpost's report,
  and the foreground is announced, never a gate. Each event rule is defined
  once and judged in Core, the acceptance test included; a reader judges
  nothing but NVDA's local drops, which cannot hang, and the listener's
  drops on an event's own cached class and automation id, which make no
  call, and, under a user setting Core sends it, the listener's skip of a
  value change's read whose window the acceptance test refuses; Core orders events, keys and commands by arrival in its one
  event queue; and facts Core carries in a request are used only inside
  that request's answer ([ADR 0003](../reference/adr/0003-readers-tell-core-asks.md)).
  Why: a foreground gate failed broker-hosted applications and background
  events users expect. Decided 2026-11-13 (Dickson).
- **D15, the latency budget is split in two and measured per stage.** The
  OS event to the utterance queued takes 10 ms or less on every backend,
  and queued to first audio 10 ms or less with eSpeak NG, OneCore exempt,
  since it synthesizes whole utterances before returning. Why: the process
  hops cost under a millisecond, so the time goes elsewhere and only a
  per-stage budget finds it. Decided 2026-10-05. The figures measured are
  in [performance](../reference/performance.md).
- **D16, recordings take their audio from Verbatim's own rendering.** A
  tee copies the mixer's output to a WAV muxed with the screen capture,
  and everything audible goes through the mixer
  ([the end-to-end suite](design/e2e.md)). Why: recordings then need no
  audio device and work while heard live. Decided 2026-10-04.
- **D17, every utterance has one truthful ending, measured at playback.**
  Each utterance's speech sequence is plain data with an id, ending once,
  as completed, cancelled or failed; synthesizers only produce PCM, and
  the mixer reports endings and marks when the device plays them
  ([verbatim-speech](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/lib.rs)). Why: say-all
  and cancellation need endings true for every synthesizer. Decided
  2026-10-04.
- **D18, native synthesizers run in a synthesizer host process.** Each
  built-in engine, OneCore and eSpeak NG, is a built-in extension holding
  one native synthesizer module, run in an extension host of its own as
  every extension is (D6, from the extensions phase), and an installed
  synthesizer runs in its extension's own host, which serves it over the
  same protocol: the `SynthDriver` trait over a pipe, with native engines
  loaded through C-ABI adapter DLLs in an AppContainer. The x86 host for
  32-bit engines carries no Wasm runtime, so an extension whose native code
  is built only for x86 holds nothing else. Verbatim is GPL version 3 or
  later, and eSpeak NG is linked into the host only. Why: an engine's crash
  or hang costs one restartable process, never Core, and never the other
  engine Verbatim falls back to. Decided 2026-11-09 (Dickson).
- **D19, the rewrite.** Verbatim is rewritten on main, keeping the readers
  in processes of their own, launched by Core, with speech in Core's
  process, and porting each area against NVDA: Core's features are async jobs
  run one at a time from its queue, state lives in each owner's record with
  invalid states unrepresentable, every question to a reader is the
  generic batch of steps, and Verbatim's speech is checked against its own
  snapshots with NVDA's speech beside them. Decided 2026-12-03 (Dickson);
  the decisions and their reasons are [ADR 0007](../reference/adr/0007-the-rewrite.md).

[The decision records](../reference/adr/readme.md) hold the rest, each
with its options and reasons.

### Standing rules without a number

- **Bulk reads carry only cheap properties**: a read
  of many elements never asks for an element's location or whether it is
  off screen, which can cost seconds under load
  ([UIA shapes](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/uia-shapes.md), decision 9); screen review may
  collect object positions in bulk.
- **Keep a remoted-UIA mode possible.** Windows can present a legitimate
  UIA tree whose process identity and embedded window handles are locally
  meaningless, as Application Guard did
  ([NVDA's UI Automation](https://github.com/Neurrone/verbatim/blob/main/docs/nvda/uia.md),
  "Remoted UIA trees: Application Guard"). Nothing is built for it, but the
  UIA client stack must stay able to work UIA-only over a subtree without
  dereferencing a native window handle found inside it, and code that
  dereferences handles stays in identifiable modules (arbitration,
  window-hierarchy navigation). A successor technology then needs an
  outpost mode, not an architecture change.
- **The hook thread holds no other subscription and sends nowhere else**: what it needs to know of the foreground is
  learned by the focus listener, decided in Core and read by the hook from
  Core's lock-free view, derived from Core's records after every step
  ([ADR 0003](../reference/adr/0003-readers-tell-core-asks.md);
  [verbatim-input-windows](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs)).
- **Typed text comes from the hook** (decided 2026-10-06): each key passed
  to the application is translated with `ToUnicodeEx` without changing the
  keyboard state, as [verbatim-input-windows](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs),
  "Typed text", describes. Caret keys are held by the hook and sent by
  Core, the one sender of every key ([holding caret keys](design/key-holding.md)).
- **Terminal output is spoken in order, and newer output never cancels
  older output still waiting** (decided 2026-10-06), since that rule is
  what broke NVDA's 2026.3 beta; the flood policy is
  [the terminal model](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/terminal-model.md)'s.
- **Only Core's thread speaks**: every
  utterance and earcon is an effect of Core's thread, and the shell's other
  threads turn what they learn into inputs, so all speech is ordered,
  cancellable and recorded in one place
  ([`verbatim-core-shell`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/lib.rs)).
- **The control plane's local transport is a named pipe**, because its
  clients attach to a running Verbatim and are not its children; it is
  restricted to the owning interactive user, rejects remote clients
  (`PIPE_REJECT_REMOTE_CLIENTS`), and is absent in a `--secure` instance.
  Remote access never reuses it; it is a separate, opt-in TLS transport
  with pairing.
- **The secure desktop** gets a minimal Verbatim instance, the same
  binary with `--secure`: only the extensions the user allowed for secure
  screens, no control plane, and an administrator-made read-only copy of
  the configuration
  ([the security model](https://github.com/Neurrone/verbatim/blob/main/docs/design/security-model.md)).

## Where each area's detail lives

- **The normalized model** (roles, states, node identity, events):
  [verbatim-model](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-model/src/lib.rs).
  It holds names and vocabulary only: NVDA's window
  class rules that Core and the readers share are
  [verbatim-window-classes](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-window-classes/src/lib.rs)'s,
  how each API reads a property and the event each kind comes from are
  the readers' ([verbatim-reader-rules-rewrite](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-reader-rules-rewrite/src/lib.rs)),
  and the event kinds the protocol's.
- **The rewrite's protocol, records and queue:** [the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md)
  and [verbatim-core-rewrite](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-rewrite/src/lib.rs);
  how each NVDA pattern is written over it: [the porting guide](https://github.com/Neurrone/verbatim/blob/main/docs/porting/readme.md).
- **Focus, acceptance and attention:** [Focus in Core](design/focus-in-core.md), [Core's pump, drain and waits](design/pump.md)
  and NVDA's rules in
  [the parity ledger](https://github.com/Neurrone/verbatim/blob/main/docs/parity/readme.md).
- **UI Automation:** [verbatim-uia](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-uia/src/lib.rs),
  remote operations in [verbatim-uia-rops](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-uia-rops/src/lib.rs),
  the readers' cached reads by property id, each request holding the ids its element is read by, in [`by_id.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-uia/src/shape/by_id.rs).
- **Which backend speaks for a window:** Core's per-window verdict, from
  NVDA's class lists or a probe ([the backends parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/backends.md)),
  which a user's configuration and an app module are to override per
  application.
- **MSAA and IAccessible2:** [verbatim-ia2](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-ia2/src/lib.rs);
  every property is a cross-process round trip, so reads fetch only what
  Core asks, and the in-process helper (D2) batches them from the browse
  phase.
- **Terminals:** [the terminal model](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/terminal-model.md).
- **Keyboard input:** [verbatim-input](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input/src/lib.rs),
  [verbatim-input-windows](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs)
  and [holding caret keys](design/key-holding.md).
- **Speech and audio:** [Speech](design/speech.md) and [the audio device](design/audio-device.md);
  [verbatim-speech](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/lib.rs),
  [verbatim-audio](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/lib.rs),
  [verbatim-audio-wasapi](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/src/lib.rs),
  and the synthesizer host in [verbatim-synth-host](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-synth-host/src/lib.rs).
- **Extensions:** [the extensions design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/extensions-design.md).
- **Browse mode, scan mode and screen review:** one document projection
  over the normalized tree, built incrementally around the caret, serves
  all three ([the browse phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/browse.md)).
- **Tracing and dumps:** the rewrite's trace ([the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md),
  "The trace"), and [Recording and replay](design/recording.md).
- **The control plane:** [verbatim-control](../reference/control-protocol.md)
  and [verbatim-inspect](../how-to/inspect.md).
- **The GUI:** [verbatim-gui](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-gui/src/lib.rs).
- **Security:** [the security model](https://github.com/Neurrone/verbatim/blob/main/docs/design/security-model.md),
  [the guardian](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md)
  and [containment](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md).
- **Wake-ups and performance:** [measuring](../how-to/measuring.md) and
  [performance](../reference/performance.md).
- **Testing:** [the testing standard](../reference/testing.md), and the
  three kinds of test in [the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md),
  "Three kinds of test", with ADR 0007, "Verification", and
  [ADR 0008](../reference/adr/0008-verification-without-recordings-of-nvda.md).
- **The end-to-end suite,** on this machine or another, and why it runs
  only in an interactive session: [the tooling guide](../how-to/readme.md)
  and [the end-to-end guide](../how-to/e2e.md).
- **Every crate:** its root `//!` docs, and `cargo xtask map`, which lists each module with its line count and its doc's first line.

## Top risks

- **R1, out-of-process IA2 chattiness** could make browse-mode builds of
  large documents slow: fetch discipline and incremental builds first,
  then the D2 helper, checked by the browse phase's report against NVDA.
- **R2, outpost overhead** in working set and spawn latency on low-end
  devices: spare outposts started ahead, one shared outpost binary, and
  shared hosts as the fallback (D9).
- **R3, remote operations on ARM64:** the `ci-arm64` job runs every
  mockapp test of remote operations, the instruction-limit tests included;
  real applications on ARM64 are unverified, and that is not scheduled.
- **R4, Eloquence's** architecture or licensing: it is an adapter of its
  own on the architecture-flexible synthesizer host, in the extensions
  phase.
- **R5, UIAccess signing:** reading elevated windows needs `uiAccess=true`
  and signed binaries in a trusted path
  ([the installation phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/installed-copy.md)).
- **R6, the screen curtain on ARM64:** the Magnification API is checked
  when the overlay is built.
