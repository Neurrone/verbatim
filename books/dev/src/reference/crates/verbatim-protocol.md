# verbatim-protocol

The messages between Verbatim's processes, split out of
[verbatim-model](verbatim-model.md) so that a message change does not rebuild
the crates that depend on the model alone (`docs/roadmap/skeleton.md`, the protocol split, approved by Dickson,
2026-12-10). It is in the vocabulary tier and depends on the model, whose
vocabulary its messages carry, on [verbatim-names-ids](verbatim-names-ids.md),
whose derive names this crate, and on
[verbatim-windows-calls](verbatim-windows-calls.md), whose calls and values
its messages name. A recording's lines and ids are
[verbatim-recording-line](verbatim-recording-line.md)'s, beneath this crate,
so that a message change does not rebuild the recording and the window
wrappers above it.

- `peer`: the messages between the rewrite's Core and the readers it asks.
- `cause`: what caused a piece of Core's work, as its effects carry it.
- `matrix`: the real-API matrix's file and its check.
- The `fixtures` feature gives the messages' fixtures to the tests of the
  crates that read them.

## The rewrite's messages

The module `peer` holds the messages between the rewrite's Core and the
processes it asks, beside today's (Claude, 2026-12-04). Their rules are in
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md),
"The protocol". Three things are worth knowing to read the code:

- An object a reader keeps has an `Id` that the reader gives it and never uses
  again. A reference names one, and its type says what it names (`ids.rs`):
  a node is a `NodeRef`, whose variant is its object's API, `Uia(UiaNodeRef)`,
  `Msaa(MsaaNodeRef)`, which is `Plain(PlainMsaaNodeRef)` or
  `Ia2(Ia2NodeRef)`, or `Window(WindowNodeRef)` for a plain window; an
  event's element is a `TokenRef`, a place in a text an `AnchorRef`, a
  caret's selection a `BaselineRef`. `ActionNodeRef` is a node an action may
  name, and `TextNodeRef` an element whose text is read. Each leaf wraps one
  private reference, and only a reader makes one, through `Sent::sent`
  (Core's use is refused by `xtask/src/sealing.rs`); Core reads a node's API
  off its variant and never asks. As it travels it is the id and the
  nearest window under its API's tag; `Answer::parse` makes it Core's own,
  whose copies share one record of the object. A node read's identity is
  taken from its reference's API alone (`Identity::take`): an element's
  runtime id, an MSAA object's address. `Checked.kept` says which of the
  earlier elements has the focus, and is read only through `Kept::of`.
- A batch is written as a `Plan` of typed steps. Adding a step gives a
  `Handle`, which reads that step's answer, of that step's type, once, and by
  which a later step names it (`Plan::place`, `earlier`, `item` and
  `point`), or
  answers `NoPlace` for another plan's handle or one past the last place a
  step can have, so no step naming either is written. The
  list of steps in `batch.rs` generates the step, the kind and the answer
  together, so a step and its answer cannot disagree. It also gives each step
  the kind of condition it takes (`Conditioned::Condition`), so a batch step,
  `BatchStep<S>`, cannot hold one its step could not run: a step
  with no text tests an earlier step (`Condition`), and only a text step may
  also compare two points of its text (`TextCondition`). The `compile_fail`
  examples on `BatchStep` and `IsOneOf`'s `Candidates` (at least one node)
  pin these.
- A step's subject is a `Subject<R>` (`subject.rs`), typed by the reference
  type its slot takes: node steps take `Subject<NodeRef>`, `Activate` and
  `TakeFocus` `Subject<ActionNodeRef>`, and the text steps
  `Subject<TextNodeRef>`. Its form is private, so a subject is made only by
  a constructor of a type that has that form: a node (`From<&R>`), an
  earlier step's answer (`Subject::earlier`, from an `Earlier<R>` that
  `Plan::earlier` or `Plan::item` gives of a step answering nodes of `R`),
  and the sealed forms, an event's element, a UI Automation window and the
  program's focus on `Subject<UiaNodeRef>`, an MSAA event's object and an
  MSAA window on `Subject<MsaaNodeRef>`, and a plain window on
  `Subject<WindowNodeRef>`, each sealed by the `SubjectSeal` only the batch's
  constructors hold. A subject widens to a wider slot's (`From`), never the
  other way, and is read through `Subject::named`. Each type lists the
  sealed forms it takes (`Slot::FORMS`), so a subject in a form its slot
  does not take is refused as it is read (`Malformed::Subject`). The
  `compile_fail` examples on `Subject` pin the forms a type lacks.
- A read's set is a `ReadSet<R>` (`properties.rs`): the properties every API
  reads (`CommonProperty`), and one list per API, `UiaProperty`,
  `MsaaProperty` and `Ia2Property`, each parsed once from the model's table,
  so that a property is asked only of a node of an API that reads it, and a
  list `R` cannot read cannot be written. A node read answers its set's
  properties of its own API, which `Found` parses, a property of another
  API being none to the set.
- A walk's `Matcher` (`matcher.rs`) is typed: `Is` and `IsAnyOf` hold a
  value of their property's kind, made by `Matcher::is` and
  `Matcher::is_any_of` from the model's typed properties, `All` and `Any` at
  least one matcher (`NonEmpty`), and the `Uia`, `Msaa` and `Ia2` branches a
  matcher of their API's properties alone, which holds of a node of that API
  only. The model's `Matcher` stays for today's crates.
- `Step` and `Asks` are sealed, so a feature asks only what `step.rs` declares.
- The facts about objects that both the rewrite and today's messages carry
  live in `verbatim-model`'s `objects` module: `MsaaIds`, `HeldIds`,
  `RuntimeId`, `Probe` and its `ProviderAnswer`, `FollowGroup`, `Relation`
  and `ElementKey`, an element's identity, a runtime id never empty, parsed
  where it is read and where a tell is read. Today's `request`, `property`
  and `tell` modules there name them, which is why they are the model's.
  A window's `Class` is the model's too (`class`), and a thread's
  `ThreadId`.
- A failed call into an application is decoded once, where the reader made
  it, into `AppFailure` (`failure.rs`):
  `TimedOut`, `Unreadable` (an answer of the wrong shape) or
  `Code(FailureCode)`, a nonzero `HRESULT` that names itself in `Debug`
  when it is one of `NAMED`. A message that could not be read says why as
  `NoAnswer`: `Gone`, `Failed(AppFailure)` or `Defect`, Verbatim's own
  bug. A reader's own refusal of a call never crosses the pipe. A step's
  failure is `Failure`: `Call(AppFailure)`, `PastDue`, `NoUnit` or
  `Defect`, carried by `StepOutcome::Failed` and `StepFailed::Failed`.
- A read's answer is `PropertyReads`, each `PropertyRead` holding
  `Result<Option<PropertyValue>, AppFailure>` (`read.rs`): no value and a
  failed read stay apart up to Core, which empties a failure only through
  its `or_empty`. A `PropertySet` parses `PropertyReads`, refusing
  (`SetMismatch`) a missing, repeated, unasked or mistyped property, and
  keeps each field's `Result`.
- A tell is one of the listener's `ListenerTell` (a `WinEventTell`, a
  `UiaFocusTell`, another UI Automation event with its `Checked`, or a
  `HungTell`) or an outpost's `OutpostTell` (a `UiaTell`, a `TerminalTell`
  or a `HungTell`), so a reader writes only its own kinds (`tell.rs`). A
  `WinEventTell` is the hook's own arguments: its `WinEvent`, whose
  `DesktopSwitch` carries the input desktop's opening, its ids, its thread
  (`EventThread`, `NotReported` for Windows' 0) and time; it names no
  window facts or program. One macro, `event_kinds!`, writes `WinEvent`,
  `UiaEvent`, the fieldless `EventKind` and each kind's table row
  (`EventKind::entry`), and a tell's `MergeKey` comes from its kind and
  object. A UI Automation event is judged by its own
  `peer::window::TellWindow`, `Result<Option<Box<WindowFacts>>, NoAnswer>`:
  found, none, or why its walk had no answer; a focus is told only with its
  window found. A property change is a `PropertyChange`, whose value is a
  `Reading`, the same `Result` a read holds, of its property's kind, checked
  as it is made and as it is read off the pipe. Each miss in the facts is a variant: no
  foreground window, root owner or active window is `None`, never Windows'
  null handle, and no parent is a `parent_class` of `None`, never an empty
  class. No window stands to a missing one, as none does to NVDA's 0 for it.
- Each pair has its own messages, one set per state, so that a message its
  peer cannot take is not written (`message.rs`,
  [the protocol's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/protocol.md), change 3): the listener's
  `ToListener` (an `Ask` of `ListenerAsk`, `Cancel`, `HeldView`, `Exited`) and
  `FromListener` (an `Answer` of `ListenerResult`, an `Event`, a `Process`);
  an outpost's `ToUnassignedOutpost` (`Assign`, `Ping`,
  `Handled`) before its program and `ToAssignedOutpost` (an `Ask` of
  `OutpostAsk`, `Cancel`, `HeldView`) after it, and `FromOutpost` (an
  `Answer` of `OutpostResult`, a follow's `Event`) in both. A request has one
  `Answer`, whose `Outcome` is its result, `Refused`, `NotThere`,
  `NotResponding` or `Ended`. `Ping`, `Barrier` and an outpost's
  `Follow` are asks of their own, not steps: a follow is a standing ask, whose
  events name it and whose one answer is its ending. It names UI Automation
  elements alone (`UiaNodeRef`), since the listener hears MSAA objects'
  events. A `ListenerBatch` is a
  batch with no step only an outpost runs (`WaitForCaret`).
- Every program is named by its key, `ProcessKey`: `Run(ProcessRun)`, its id
  and creation time, or `Unopenable(Pid)` for one Windows lets no one open,
  whose creation time is never guessed. A window names the process that
  serves it as `ServedBy` and its program, key and name read together, as
  `ProgramOf::Owner(Program)` (`program.rs`). An empty name, and a `Watch` of
  no run, are refused as they are read.
- Why a reader ended is its exit code, never a message (`end.rs`): each
  deliberate end is a `ReaderEnd` with a fixed code, and `ChildEnd::parse`
  reads any exit code once as a `Deliberate` end, `EndedByCore` (the code
  Core's shell ends a child's job with, `ENDED_BY_CORE`), `Crashed` (an
  exception's `NTSTATUS`) or `Unknown`; `Unread` is the end of a child
  whose code Windows would not give.

## The real-API matrix

`matrix.txt`, beside this crate's sources, holds a row per batch step, read, event and act, each with a cell per interface ([the design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md#the-real-api-matrix)). Its rows mirror four lists: `peer::batch::OpKind::ALL`, which the steps' macro writes, so it holds every step; the model's property table, `PROPERTIES`; its event kinds, `EVENT_KINDS`; and its acts outside the batch, `act::Act::ALL`, which its macro writes. The acts are those the rewritten Core makes on Windows outside the batch: its `machinery/acts.rs` matches each `Effect` and `ShellWork` exhaustively to its act, or to none, and a unit test there holds every act to one an effect makes, so a new effect decides its row (Claude, 2026-12-07). A row is named by the variant's own name.

The module `matrix` reads the file: `parse` turns it into `Row`s, each with its `RowKind`, its seven cells, each a `Status`, in `COLUMNS`' order and its `live:` headings, and `check` gives one line per problem: a line that does not parse, a member with no row, a row that is no member or is there twice, rows out of the lists' order, and a planned phase that is not among the phases given. A unit test runs `check` on the file with the phases the roadmap's index links to, each a file in `docs/roadmap/`, since `cargo xtask docs` holds every link to resolve; `cargo xtask ci` reads the rows for the test modules of [verbatim-api-matrix](verbatim-api-matrix.md) and the `live:` headings.
