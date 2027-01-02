# Glossary

Verbatim's invented vocabulary, alphabetical. Each entry gives the
short meaning and links the document that defines it properly. Terms
NVDA also uses (navigator object, review cursor, browse mode) keep
their NVDA meanings and are documented in [docs/nvda](https://github.com/Neurrone/verbatim/blob/main/docs/nvda/readme.md).

- **Agent** — `verbatim-agent`, the end-to-end suite's test doorway: launches
  processes and tunnels the control plane over TCP for the E2E suite.
  [verbatim-agent](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-agent/src/lib.rs).
- **Abandoned scenario** — an E2E scenario whose agent connection ended
  before its cleanup proved it left no window open, because its test
  process was killed or the check failed; the next scenario's start
  closes, by handle, the windows that it opened and left.
  [verbatim-e2e](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-e2e/src/lib.rs).
- **Abandoned worker** — a reader's worker still inside a call when Core stops
  its request because the user has left the request's window. It is given no
  job again and a fresh worker takes the rest, since a thread stuck in a hung
  application's COM call cannot be safely killed. Core ends a reader with too
  many of them (`MOST_ABANDONED`).
  [verbatim-reader-process](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-reader-process/src/lib.rs).
- **Adapter** — the engine-specific DLL a native synthesizer extension
  ships, implementing Verbatim's C ABI (the `SynthDriver` trait as C
  exports) and loading the engine; the synthesizer host loads only it.
  [The extensions phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md).
- **Application identity** — the name by which a module claims a program:
  the executable name, replaced by the console client's for a console
  window, the hosted application's for WWAHost, the parent's for
  WebView2. [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Arbitration** — the per-window choice of backend (UIA or
  MSAA/IA2), decided by the rules on windows, NVDA's class lists among
  them, plus a live provider probe; the result is a **verdict**, kept by
  Core for half a second from the probe's start, and by a reader only within one
  request.
  [Core's verdicts](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/processes/verdicts.rs); NVDA's referee is in
  [The UIA client](https://github.com/Neurrone/verbatim/blob/main/docs/nvda/uia.md).
- **Ask** — a request from Core to a reader; every call into an application is made for one, and it gets exactly one answer.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Backend** — one client stack over an accessibility API: UIA
  (`verbatim-uia`), MSAA/IA2 (`verbatim-ia2`), later JAB.
  [Architecture](../explanation/architecture.md), decision D1.
- **Batch** — a request of a few steps (at most `MAX_STEPS`), each
  an operation on a subject with an optional condition, answered with
  one outcome per step. Core writes one as a `Plan`; one that breaks a rule
  is refused whole as a reader decodes it.
  [verbatim-protocol](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/lib.rs).
- **Built-in** — a module folder shipped with Verbatim under
  `extensions/builtin/`, with the same rules, hooks and API as an
  installed module, but always on: never listed, installed or disabled.
  [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Capability** — a group of host functions a module imports, derived
  from the component's imports and never declared; only the sentences
  naming something of the user's are shown at install.
  [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Attention** — which application is in front, moved only by the focus
  listener's report of a foreground change, never by a focus (D14 in
  [Architecture](../explanation/architecture.md)). Core has no record of this
  name: it judges each event against the foreground window read for it
  ([Focus in Core](../explanation/design/focus-in-core.md), "Acceptance").
  The rules that ask whether an application holds attention, such as the "not
  responding" sound's, are not built yet
  ([the resilience phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/resilience.md#the-old-products-features)).
- **Check thread** — the listener's thread, one per application whose UI Automation events it hears, that makes at each event's delivery, before its tell is sent, the calls NVDA's handler for that event makes, so that Core judges their results.
- **Committed focus** — the focus Core has executed, NVDA's focus object; commands, the narrow rule and typed echo judge it.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Condition** — a step's test of an earlier step's answer or, for a step
  over a text, of how two points of it lie. A step is skipped when its
  condition does not hold or tests a step that has no answer.
  [verbatim-protocol](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/condition.rs).
- **Control plane** — the one authenticated protocol (JSON over the
  control pipe) serving dev tooling now and remote support later
  (D8). [verbatim-control](control-protocol.md).
- **Core activity limit** — how long Core may take over one thing at most: 1 second for one turn of Core's thread, judged from the busy stamp by the guardian, which restarts a Core stuck past it, and by the keyboard hook, which passes keys around it; a legitimate turn over it is reported as a budget overrun.
  [ADR 0010](adr/0010-the-guardian.md).
- **Core's inbox** — the one place on Core's thread where everything arrives, in arrival order; nothing waits there.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Due time** — when Core stops waiting for a request's answer, counted from when Core decides to ask: `HANDLING_DEADLINE`, for one request or a job's whole chain of requests, a focus read's included ([verbatim-model](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/lib.rs)).
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Earcon** — an event Verbatim reports at once, outside the speech
  queue (start, a mode switch, an application not responding), named
  semantically; the active theme decides whether it plays a sound, is
  spoken, both, or neither. [verbatim-model](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/lib.rs).
- **Effect** — a reducer's output: an instruction its shell carries out,
  since the reducer itself does no I/O. Core's are `Effect` in
  [its reducer's inputs](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/reducer/inputs.rs).
- **Entered ancestors** — the ancestors a new focus answer carries below
  the lowest common ancestor, which Core speaks as entered. [Focus in Core](../explanation/design/focus-in-core.md).
- **Event queue** — Core's ordered queue of application events, keys, commands and entries Core makes itself; only its front entry may have a request out.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Extension** — the installable unit, a `.vext` zip holding an extension
  manifest, locale files and one or more module folders; NVDA's add-on.
  [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Fact** (focus fact) — one focus-relevant observation captured by
  the focus listener from an OS event's own payload and told to Core in
  a tell. [verbatim-uia](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-uia/src/focus.rs).
- **Flight recorder** — the old product's record of its reducer's last inputs,
  which a dump wrote out. Each reducer's ring of recent inputs replaces it,
  dumped on request or after a death
  ([the ring, checkpoints and dumps](../explanation/design/dumps.md)).
- **Focus ancestry** — Core's ordered list of the focus's ancestors and
  the focus, from the desktop down, that it speaks from and joins each
  new report against. [Focus in Core](../explanation/design/focus-in-core.md).
- **Focus listener** — the permanent process, `verbatim-listener.exe`,
  holding the desktop-global focus registrations, whose callbacks never make a
  cross-process call (D13). It tells Core of each event, and reads a UIA focus
  from the event's own element only when Core asks.
  [Architecture](../explanation/architecture.md), "The processes and what each owns".
- **Stop waiting** — Core no longer waits for a request's answer: it records in its own table that it no longer waits for the request and takes the next entry; whether the reader is told to cancel, and what a late answer does, depends on the reason.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Held object** — something a reader keeps behind an id Core names, such as a node or a position in a text, released when Core releases it. Not Core's `HeldControl`, by which a record of Core's keeps a tracked control.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Hook** — a function in a module's code that Core calls, through the
  extension's host, for the events, controls and keys the module registered.
  [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Indication** — one entry of the catalogue of everything Verbatim
  can report (a role, a state, a description, a spelling error, an
  event), with a stable id and a category; a theme says how each is
  reported. [verbatim-model](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/lib.rs).
- **Keep** and **Try** — what the settings dialog asks of Core: a Keep has
  changes kept and saved, a Try has a synthesizer's setting heard until it is
  kept or the dialog is cancelled
  ([The settings and their dialog](../explanation/design/settings.md)).
- **Lowest common ancestor** — the innermost ancestor a new focus
  answer shares with Core's focus ancestry, where Core joins the two.
  [Focus in Core](../explanation/design/focus-in-core.md).
- **Matcher** — a test on one node's properties (a value, absent, one of
  a list, a state, all, any, not), evaluated by a reader on the values it
  read. [verbatim-protocol](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/matcher.rs).
  An extension rule's matcher, which the extensions phase builds, tests
  windows and events too ([extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md)).
- **Menu slot** — the one waiting entry of Core's event queue for MSAA
  menu start, menu end, popup start and popup end, which keeps the newest
  of them, whichever application raised it ([the limiter](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/commands_and_events/msaa_events/ordered_win_event_limiter.rs)).
- **Message position** — a message's place in the count of those a reader has
  sent Core. Core's held view, which names the ids Core holds, says up to
  which position Core has handled them, so the reader releases only objects
  Core has seen and does not hold.
  [ADR 0006](adr/0006-one-owner-per-fact.md).
- **Outcome** — one of the ways an answer to a request ends: a result;
  refused, with a reason; not there; not responding; the reader ended or
  stopped; and, inside Core alone, no longer awaited. Core's rules branch
  on the outcome, not its diagnostic detail. A batch's result holds a
  step outcome for each step: done with its result, refused, not there,
  failed, or skipped.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Module** — one contribution inside an extension, such as an application
  module, a global module or a synthesizer; a folder with `module.toml` and,
  where rules are not enough, a component.
  [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Normalized model** — `verbatim-model`'s API-agnostic vocabulary
  of nodes, roles, states, and events that both backends map into.
  [verbatim-model](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/lib.rs).
- **Operation** — one kind of step of a batch, a variant of `Op`
  in `crates/deterministic/verbatim-protocol/src/peer/batch.rs`. A new behaviour writes a
  batch of them and adds no kind of request (ADR 0003).
  [verbatim-protocol](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/lib.rs).
- **Outpost** — the process per application that makes Core's calls into it and
  tells Core of changes to the objects Core follows (D9); its executable is
  `verbatim-outpost.exe`. Each process generation has an **outpost
  id**, which Core attaches to everything it sends.
  [verbatim-outpost-logic](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-outpost-logic/src/lib.rs).
- **Program builder** — `Builder`: writes a UI Automation remote program, whose
  registers are typed and whose jumps it computes. Which of a batch's steps
  run as one program is the reader's choice
  ([its programs](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-reading/src/programs/mod.rs)).
  [verbatim-uia-rops](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-uia-rops/src/lib.rs).
- **Reader** — a process that calls into applications for Core and hears their events: the focus listener, which holds every desktop-wide registration, and one outpost per application.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Readers' last focus** — the newest focus that joined Core's event queue, NVDA's last queued focus; empty at startup and after a read of the focus following the listener's replacement that finds none.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Recovery ladder** — the escalation for misbehaving outposts:
  rung 1, Core stops waiting for a request; rung 2, abandon the stuck worker and
  start a replacement; rung 3, end a failed outpost, crashed, stuck or
  piling up abandoned workers, and give its application the next one.
  [Architecture](../explanation/architecture.md), "The processes and what each owns".
- **Reference** — a step's naming of an earlier step of its batch by its
  place, as its subject (that step's node, or one item of its list) or as a
  text point. In Core it is a `Handle`, typed by its step and marked with its
  plan, so no step names another batch's.
  [verbatim-protocol](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/questions/plan.rs).
- **Request table** — Core's record of every request it makes of a
  reader, from its asking to its one ending.
  [Core's links](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/processes/links.rs).
- **Responder** — a value that answers an asker once; answering
  consumes it, and dropping it unanswered answers "gone". It lives in a
  thread's shell, never in a pure reducer's state.
  [ADR 0006](adr/0006-one-owner-per-fact.md).
- **Reducer** — a process's decisions as a pure function: it takes one input
  and answers with effects, with no I/O and no clock of its own. Core, each
  reader and speech have one.
  [Core's](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/reducer.rs).
- **Run** — MSAA focus and foreground events that Core's drain gathers and
  tries newest first until one is valid.
  [Core's pump, drain and waits](../explanation/design/pump.md).
- **Rule** — a matcher and an action with a required id, written in a
  module's `module.toml` and applied by Core and the readers as data,
  without calling the module.
  [extensions](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md).
- **Scan mode** — Verbatim's planned document-reading mode family
  (the browse-mode analog), landing with the browse phase.
  [Architecture](../explanation/architecture.md), "Where each area's detail lives".
- **Scenario** — one named, registered E2E test: setup, body,
  teardown, artifacts, and a `#[test]` wrapper sharing its name.
  [verbatim-e2e](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-e2e/src/lib.rs).
- **Span** — one typed piece of an utterance (label, role, value,
  state, text run) per D12; turned into words, a sound, both, or
  nothing by the active **theme** at the last pipeline stage.
  [verbatim-speech](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/lib.rs).
- **Speech reducer** — the reducer that owns everything said from
  Core's `Say` to the audio thread, and the running synthesizer, on its
  own thread in Core's process; the speech settings are Core's; each process of the rewrite has one reducer,
  and a reader's is its reader's reducer.
  [Speech](../explanation/design/speech.md).
- **Starting point** — the text anchor a caret key's starting batch
  mints, held by the outpost, with the key's unit, word, line and
  selection read beside it, which each pass of the key's caret wait
  compares the caret with.
  [Holding caret keys](../explanation/design/key-holding.md).
- **Ancestors Core already knows** — the committed focus's ancestors, sent with a focus request. The reader's walk reads up the ancestor chain until it reaches one of them.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Subject** — the object a step's operation acts on: a node a reader
  holds, an event's element the listener kept, an MSAA object at its event's
  ids, a window, the application's focus, or an earlier step's answer.
  [verbatim-protocol](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/subject.rs).
- **Tell** — a message a reader sends Core when an event arrives, carrying what came with the event and reads of Windows' own state that cannot hang; a UI Automation event's tell also carries the results of its check thread's calls, and no other tell makes a call into the application.
  [ADR 0003](adr/0003-readers-tell-core-asks.md).
- **Told, not yet read** — Core's fact, per terminal, that a change was
  told and no full read has begun since; the outpost keeps no such flag. Not
  built yet: [the terminal rebuild](https://github.com/Neurrone/verbatim/blob/main/docs/design/terminal-rebuild.md).
- **Theme** — a complete collection of indications and how each is
  reported (off, speech, sound, or speech and sound), with its sounds,
  replacement words, and voice styles; verbosity, speech, and sounds in
  one model. The built-in default theme is complete; every other theme
  holds only its differences.
  [verbatim-themes](settings-format.md).
- **Tracked control** — one control as Core keeps it, an entry of the one
  table that the focus's ancestry and the foreground object hold their
  controls in: what was read of it, what was last said of it and its node. It
  is kept while a record holds it by a `HeldControl`, and is named by its
  control number, which keeps nothing.
  [Focus in Core](../explanation/design/focus-in-core.md), "The table of controls".
- **Trace id** — the name of one event, key or input of Verbatim's own with
  everything it causes, in every process: who began it and its number there,
  `listener-1.2:481` (`verbatim_model::TraceId`). It only labels: no rule decides
  what is spoken by it.
- **Tunnel** — the agent's byte relay that turns its TCP connection
  into a raw connection to Verbatim's control-plane pipe.
  [verbatim-agent](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-agent/src/lib.rs).
- **Unsent keys** — the keys the hook held or deferred that have yet to
  be sent to the application, in the order pressed. Core keeps them and is
  the one that sends them; the hook keeps each one's place until it sees
  the key come back. [Key holding](../explanation/design/key-holding.md).
- **Window facts** — what Windows says, by local calls, of the window an event
  is about: its class and its parent's, its top-level window and root owner,
  whether it is topmost, and how it stands to the foreground window and the
  active window. Core judges the event's acceptance by them; the listener
  reads a UI Automation event's at delivery, and Core's shell an MSAA event's
  at the drain. [Focus in Core](../explanation/design/focus-in-core.md), "Acceptance".
- **Worker** — a reader's thread that makes calls into applications, one job
  at a time. An outpost has one; the listener has two for each application
  it hears through UI Automation, one for its events' calls and one for
  Core's reads, and one more for reads that call Windows alone. Core's stop
  of a request the user has left abandons and replaces it.
  [verbatim-reader-process](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-reader-process/src/lib.rs).
- **Utterance** — the structured unit of speech (a sequence of spans
  plus source metadata) emitted by the reducer (D12).
  [verbatim-speech](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/lib.rs).
- **Caret pass** — one request of a caret key's wait, which Core runs as
  NVDA's loop until the key's effect shows or its bound passes: the
  outpost reads the caret and compares it with the key's starting point,
  and answers once. Between passes Core drains its events and checks for
  a waiting command or focus; a command that joins while a pass is out
  withdraws it.
  [Holding caret keys](../explanation/design/key-holding.md).
