# Asking the readers

Part of [the porting guide](readme.md). How a ported behaviour asks the listener, an outpost or a host for anything, and how the answer comes back. The decisions and their reasons are [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md)'s "How Core asks the readers".

## One way to ask

- Every question goes through the generic batch of steps, `Op` in `crates/deterministic/verbatim-protocol/src/peer/batch.rs`, with a typed answer per step.
- Use a step that exists. A new step, or a new field on one, is Dickson's: write `TODO(port): needs a step that <does what>`, port the rest, and report it. Never add a message for one feature's question.
- A named request is the exception, only for what cannot be a step, and each is available to extensions too; it is Dickson's as a step is.
- `cx.ask` asks the program's reader about a node, an event or a window. `cx.read_event` reads an event's element, the one call that takes it. The focus is asked about through the `FocusNode` the committed focus lends: `cx.one` with one step and `cx.one_text` with one unit of its text to speak, or `cx.ask_node` with a plan of several steps (`FocusNode::plan`), and `cx.call_focus` for a late result.
- What `cx.ask(thing, batch).await` asks is a `Plan` of `step::<Name>` values, each added with `plan.add(step)` for a typed handle, or one lone step; the job gets the answers, or an `Unanswered` for the whole request, and `got.get(handle)` gives each step's own answer, `Result<_, StepFailed>`; a lone step answers `Result<_, NotRead>` ([`plan.rs`](../../crates/deterministic/verbatim-protocol/src/peer/questions/plan.rs)). A command that joins while a caret key's pass is out withdraws that pass, and ends no other wait; the caret wait checks for a waiting command or focus before each pass, as NVDA's loop does ([the flow idioms](idioms-flow.md#send-a-key-then-poll-until-the-value-changes)).
- One request per decision point. Gather every read the decision needs into one batch, a relative's property included, because each request is two crossings (the walk pattern in [the state idioms](idioms-state.md#walk-whose-next-call-depends-on-the-last-answer) says when a loop of asks is allowed).
- An act step (`Activate`, `Select`) is not run by the outpost, nor any later step, when Core's `Cancel` reached it first. One past its due time fails, with every later step.
- The settings a read needs travel in its request; a reader never asks Core for anything.

## Reading properties

- Each property is declared once in the property table, `properties!` in `crates/deterministic/verbatim-model/src/property/table.rs`, which makes its id, its entry and its type. A new property is a table line, how each API reads it, plainly or by a rule of its own ([where it goes](changes.md#a-property-of-a-control)), and its tests in the matrix. One that is said has its place in `parts!` in `crates/deterministic/verbatim-core/src/features/announcement/speech.rs`, and its rule there; one that needs none, a text or a count said as it is, has a line with its words in `said_plainly!`, below the table.
- Each state is a row of `states!` (`crates/deterministic/verbatim-model/src/tree.rs`): its number, and the texts that say it and its absence, or `unsaid`. Its place in NVDA's order is in `STATE_ORDER` and any rule for saying it beside that, in `crates/deterministic/verbatim-core/src/features/announcement/speech.rs`.
- A feature declares the properties a read asks for, and a generated type holds exactly those with `property_set!`, used as the type of `step::Read<S>` ([`set.rs`](../../crates/deterministic/verbatim-protocol/src/peer/questions/set.rs)). A property not asked for does not compile; tests build the type through its one generated constructor.
- Each field of a read type is given or absent; "not asked" has no value, and nothing defaults.

## Answers name their misses

- Everything a job waits for answers its result or its call's own failure type, which holds only what that call can produce; within a plan's result, each step has its own, so one step's failure loses no other step's answer. Each converts into `GaveUp`, so a job uses `?` where NVDA says nothing, and matches on the failure where NVDA speaks.
- A step with a condition (`plan.add_if`) answers an `Option`, where `None` means only that the condition was false. A step that names its answer gets the same condition.
- Inside a result, a value a backend cannot give is a named variant, never an empty list, a zero handle or an empty string. A path's is `PathAnswer { Node(..), Missed { at } }`. The planned shapes: `enum Chain { Walked(Vec<Node>), NoWindow, Failed(WalkError) }`, with `enum Hwnd { Window(WindowHandle), None }` parsed from a raw 0; `enum StrRead { Null, Text(Vec<u16>) }`.
- An answer is parsed once, at Core's intake, into the step's answer type; a message that does not parse is refused and logged, never defaulted.

## Ids in answers

- An answer gives a reference for each object it names, typed by what it names: a `NodeRef`, whose variant is the object's API, or a `CoreRef<Token>`, `CoreRef<Anchor>` or `CoreRef<Baseline>`. A job or a record keeps one like any other value and can copy it. The reader keeps the object while any copy lives.
- References cannot be compared, since each read of an object gives a new one. Compare objects by `Identity`, with `is`, or by NVDA's equality, with `step::IsOneOf`.
- A question about an object of an ended reader, the thing asked about, is answered "not there" by Core without sending. One that only mentions such an object is sent, and the object matches nothing.

## Who owns a request

- A request is owned by what asked it, for as long as it is pending: a job's by the running job, a record's by the variant of the record that awaits it. [The state plan](state.md) names the records that ask.
- Only the front job has a job's request out. A record's request is made with `cx.call(thing, batch, job)`, and its `Ticket` is in the variant that awaits it; its answer becomes the job, which acts in turn, so a record's answer reaches speech only through the queue. Leaving the variant drops the ticket, which cancels the request and removes its job ([the state plan](state.md)). The terminal's reading is the one record in the planned phases whose answers its own handler takes out of turn, as a monitor.
- A `Follow` of a node is owned by the record whose fact it keeps current. The one built is the committed focus's, which the machinery's focus job opens at the commit and keeps in the focus's record, and the next commit ends by dropping its ticket; a feature never opens one (`cx.watch` is only for tests and the replay). No feature sets what the listener tells: it tells a fixed list of the kinds Core's drain reads (`LISTENER_EVENTS`, `crates/deterministic/verbatim-reader-process/src/win_event.rs`).
- Never write a request's lifecycle yourself: the ask, the ticket and its endings are Core's one mechanism.

## The held caret key

- Core's process is the one sender of every key ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md#how-core-asks-the-readers); the mechanism is in [`machinery/commands_and_events/keys.rs`](../../crates/deterministic/verbatim-core/src/machinery/commands_and_events/keys.rs)): the hook holds a caret key, Core asks the outpost's starting read, Core sends the key from its unsent keys (`cx.send_caret_key`), and Core waits for its effect, each pass one request to the outpost comparing the caret with the starting point ([the flow idioms](idioms-flow.md#send-a-key-then-poll-until-the-value-changes)). The outpost sends no key.
- The held key's release is fired whatever the queue's front, so a slow read or a long queue never holds the key; a key so released says nothing.
- Sending into a higher-privilege window relies on UIAccess.

## Remote programs and plain calls

- A UI Automation remote program is an execution strategy for a run of batch steps, not a form a feature writes: the executor hands a run of fusable steps to the platform, which builds a program where it can. Each kind of program has a case in the contract suite.
- A program and the calls give the same answer for the same provider, and what a program cannot hold, the calls read. A new read of a provider has a cell that shows both with null, a wrong type and a failure (`crates/verbatim-api-matrix/src/contract/facts/faults.rs`).
- The listener walks a kept element's ancestors by plain calls, never by a remote program, because two processes running remote operations at once can hang UI Automation.

## What a reader may decide

A reader judges nothing but the filters Core sent and the facts its callbacks stamped: an event's hang state at arrival, its own coalescing under Core's keys, the pending-foreground hold. Anything that changes speech is judged in Core. A reader keeps no copy of a fact Core owns, and a memo it keeps to save calls is marked a guess and cannot change speech ([the state idioms](idioms-state.md#property-memoised-on-the-object)).
