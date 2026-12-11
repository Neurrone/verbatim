# verbatim-protocol

The messages between Verbatim's processes, split out of
[verbatim-model](verbatim-model.md) so that a message change does not rebuild
the crates that depend on the model alone (`docs/roadmap/skeleton.md`, the protocol split, approved by Dickson,
2026-12-10). It is platform-neutral and depends on the model, whose
vocabulary its messages carry, and on [verbatim-names-ids](verbatim-names-ids.md),
whose derive names this crate, and on [verbatim-recording](verbatim-recording.md),
whose format its typed lines are written in. `verbatim-i18n` and
`verbatim-audio` read files through its `FilesApi`, so they, and speech
above them, rebuild when the protocol changes.

- `api`: the API traits at Verbatim's boundary with Windows and
  applications, recorded and replayed by construction, with the loader's
  reading of their lines and the exit codes a recording holds.
- `disk`: the live `FilesApi`, over `std`.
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
  again. An `IdRef` is a reference to one. As it travels it is the id and the
  nearest window; `Answer::parse` makes it Core's own, whose copies share one
  record of the object. `Checked.kept` says which of the earlier elements has
  the focus, and is read only through `Kept::of`.
- A batch is written as a `Plan` of typed steps. Adding a step gives a
  `Handle`, which reads that step's answer, of that step's type, once, and by
  which a later step names it (`Plan::place`, `result` and `point`), or
  answers `NoPlace` for another plan's handle or one past the last place a
  step can have, so no step naming either is written. The
  list of steps in `batch.rs` generates the step, the kind and the answer
  together, so a step and its answer cannot disagree. It also gives each step
  the kind of condition it takes (`Conditioned::Condition`), so a batch step,
  `BatchStep<S>`, cannot hold one its step could not run: a step
  with no text tests an earlier step (`Condition`), and only a text step may
  also compare two points of its text (`TextCondition`). The `compile_fail`
  examples on `BatchStep`, `IsOneOf`'s `Candidates` (at least one node) and
  the peer's own `WindowOf` (no class path) pin these.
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
- A `Tell` is judged by its own `peer::window::TellWindow`,
  `Result<Option<Box<WindowFacts>>, NoAnswer>`: found, none, or why its walk
  had no answer. Its payload is `peer::Payload`, whose changed value is a
  `Reading`, the same `Result` a read holds. Each miss in the facts is a variant: no
  foreground window, root owner or active window is `None`, never Windows'
  null handle, and no parent is a `parent_class` of `None`, never an empty
  class. No window stands to a missing one, as none does to NVDA's 0 for it.
- Each pair has its own messages, one set per state, so that a message its
  peer cannot take is not written (`message.rs`,
  [the protocol's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/protocol.md), change 3): the listener's
  `ToListener` (an `Ask` of `ListenerAsk`, `Cancel`, `HeldView`, `Watch`) and
  `FromListener` (an `Answer` of `ListenerResult`, an `Event`, a `Process`, a
  `ProcessExited`); an outpost's `ToUnassignedOutpost` (`Assign`, `Ping`,
  `Handled`) before its program and `ToAssignedOutpost` (an `Ask` of
  `OutpostAsk`, `Cancel`, `HeldView`) after it, and `FromOutpost` (an
  `Answer` of `OutpostResult`, a follow's `Event`) in both. A request has one
  `Answer`, whose `Outcome` is its result, `Refused`, `NotThere`,
  `NotResponding` or `Ended`. `Ping`, `Barrier`, `SetFilters` and an outpost's
  `Follow` are asks of their own, not steps: a follow is a standing ask, whose
  events name it and whose one answer is its ending. A `ListenerBatch` is a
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

## The API traits

The `api` module holds the API traits at Verbatim's boundary with Windows and applications. The readers' deciding layer, on a reducer's path, names it, so it reaches no file, thread or clock; the recording's format it writes, its lines, ids and raw values, is [verbatim-recording](verbatim-recording.md)'s (`books/dev/src/reference/testing.md`, "The crates on a reducer's path"). Each API is declared once by the module's own `api!` macro from one list of its methods, each written as its call enum's variant and its signature in shapes. From that list the macro writes the trait, its call enum, with one variant per method carrying the method's arguments, and the implementations for `Recorded` and `Replayed`, so no method can exist unrecorded or unreplayed.

A method's arguments and answer are shapes (`Shape`): a plain value `P<T>`, an object (`El`, `Rn`, `Ob`, `Pr`), or an `Option`, `Vec`, `Result` or pair of shapes. A shape names one type for each set of `Objects`: the live API's own, `Recorded`'s, which wraps each object in a `Held` with its own recording id, and the recording's, `Ids`, each object its id. An argument is a plain value or one object, handed on to the live API as it is.

- `Recorded<A>` makes each call through `A` and has its writer, a `Writes`, write a `typed` line with the call before it and a `returned` line with the answer after it. Its live writer is `InputWriter`, which holds the recorder's input lines' capability (`verbatim_recording::recorder::InputLines`), made once by a process's start; `UNRECORDED` writes nothing. Each `Writes` method takes an `Only`, which only the `api` module makes, so no other code calls one. A `Held` object's clone takes a new id, written as a `copy` line naming the id it was cloned from, and each reference's drop writes its own `release`.
- `Replayed<S>` answers each call from its `Source`, the recording's lines of the turn being replayed, reading the answer as the method's answer type. A call the source does not answer, or answers with a value its type does not read, is `Missed`, which the source lists, and every method's `Miss` passes it to the caller; a live API's `Miss` is a type with no value.
- A registration, `WinEventApi::set_win_event_hook`, takes a sink for its callbacks rather than a shape, so it is written beside the macro (`api::callback`): its `typed` line holds a `Call::Registration`, and its `returned` line the hook's id, minted before the call, or none when Windows refused it. `Recorded<A>` wraps the sink, so each callback it receives writes a `delivered` line, naming the hook's id and holding the typed callback (`Callback::Msaa(MsaaCallback::WinEvent)`), before it is handed on; `Replayed` gives the sink to its `Source` under the hook's id, so the replay delivers each recorded callback into it. The UI Automation registrations are written the same way (`UiaEventApi`): a group, each handler added to it with what it handles, its cache request and its `Route` (the desktop, or a follow's number and window), the group added to or removed from an element, and the focus handler, each `returned` line holding the made object's id or the failure's `HRESULT`; each handler's invocation writes a `delivered` line with a `Callback::Uia` (focus, event, property with its raw value, structure change, or notification), its sender minted as an object. A handler's id is minted before its call, so Windows may invoke it before the call returns: the loader takes a `delivered` line written before its registration's answer, and refuses one naming an id no line in the log gave. A `delivered` line gives the objects its callback mints, such as a UI Automation sender.
- `Call::by_origin` names each object in a recorded call by the reference it was first received as, following the log's `copy` lines (`Copies`), so a call made on a clone matches the replay's call on the object it was cloned from.

The loader, through `Lines`, reads each `returned` line as its call's answer type, refusing one that does not read, and counts the objects it gives, so a later call or `copy` on an object no line gave is refused.

`WindowsApi` is the first API declared: Windows' reads of windows that send no application a message.

`MenuApi` is Core's posts to the GUI's thread, its menu popped, its end asked for, answered as an object of its own (`Objects::Ending`), and the wait, which takes that end, whose answers Core's shell acts on (`verbatim_core_shell::menu::Gui`); the GUI's drawing is not replayed. `ShellApi` is Core's shell's acts that no hand-off line holds: the harness's ready event set, and a test's fault, written before it is acted (`verbatim_live::core_shell::Shell`).

`FilesApi` reads a file whole and lists a folder, for the files a process reads while it runs: the locale folder and a theme's sound files, which feed replayed code. Its live implementation is `disk::Disk`, over `std`; Core's shell wraps it in `Recorded`, so each read is a typed line, and `verbatim-i18n` and `verbatim-audio` read through whichever `FilesApi` they are given. The GUI's own reads, its theme page's sound list and preview, go directly to the disk, since the GUI is not replayed. A path is its UTF-16 units (`Utf16::of_path`), so a path that is not valid text on Windows is read exactly.

`api::exits::exit_codes` finds the exit codes a folder's logs hold, by process id and creation time: the guardian's `exit` lines, and Core's reads of its readers' exits, each an `open` by the reader's id followed by the `created` and `exit_code` calls on the process it answered. A code or creation time whose read failed keys nothing, so that process's end stays unknown. Only the guardian's log may hold an `exit` line; the loader refuses one in any other.

## The real-API matrix

`matrix.txt`, beside this crate's sources, holds a row per batch step, read, event and act, each with a cell per interface ([the design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md#the-real-api-matrix)). Its rows mirror four lists: `peer::batch::OpKind::ALL`, which the steps' macro writes, so it holds every step; the model's property table, `PROPERTIES`; its event kinds, `EVENT_KINDS`; and its acts outside the batch, `act::Act::ALL`, which its macro writes. The acts are those the rewritten Core makes on Windows outside the batch: its `machinery/acts.rs` matches each `Effect` and `ShellWork` exhaustively to its act, or to none, and a unit test there holds every act to one an effect makes, so a new effect decides its row (Claude, 2026-12-07). A row is named by the variant's own name.

The module `matrix` reads the file: `parse` turns it into `Row`s, each with its `RowKind`, its seven cells, each a `Status`, in `COLUMNS`' order and its `live:` headings, and `check` gives one line per problem: a line that does not parse, a member with no row, a row that is no member or is there twice, rows out of the lists' order, and a planned phase that is not among the phases given. A unit test runs `check` on the file with the phases the roadmap's index links to, each a file in `docs/roadmap/`, since `cargo xtask docs` holds every link to resolve; `cargo xtask ci` reads the rows for the test modules of [verbatim-api-matrix](verbatim-api-matrix.md) and the `live:` headings.
