# Asking the readers

Part of [the porting guide](readme.md). How a ported behaviour asks the listener, an outpost or a host for anything, and how the answer comes back. The decisions are [the rewrite's design](../design/rewrite/design.md)'s "What Core may ask", and their reasons ADR 0007's "How Core asks the readers".

## One way to ask

- Every question goes through the generic batch of steps, `Op` in `crates/verbatim-model/src/batch.rs`, which the skeleton splits into the shared step list with a typed answer per step. Today's steps are `Read`, `Test`, `Related`, `Ancestors`, `Descendants`, `IsOneOf`, `Activate`, `Follow`, `FocusRead`, `Caret`, `ReadText`, `ReadRange`, `CompareSelection`, `Select`, `Locate`, `MoveBySentence`, `WaitForCaret`, `Visible`, `Move`, `FindText` and `ReadColours`.
- Use a step that exists. A new step, or a new field on one, is Dickson's: write `TODO(port): needs a step that <does what>`, port the rest, and report it. Never add a message for one feature's question.
- A named request is the exception, only for what cannot be a step, and each is available to extensions too; it is Dickson's as a step is.
- A job asks with `cx.ask(Stage::Name, peer, batch).await`, the batch a `Plan` of `step::<Name>` values, each added with `plan.add(step)` for a typed handle, or one lone step; it gets the answers, or `Unanswered` for the whole request, and `got.get(handle)` gives each step's own outcome, `Result<_, StepMiss>` ([the design](../design/rewrite/design.md#parsing-at-the-boundary)). Every wait names its stage, whose feature's `Stage` enum declares once the end causes that may withdraw it; a cause is a level over Core's records, judged when the stage begins and again after every step, so a cause that already holds ends the wait at once, as NVDA's first poll would. The job is not killed: it continues with the ended outcome and decides what to do, for example saying the unit it has.
- One request per decision point. Gather every read the decision needs into one batch, a relative's property included, because each request is two crossings (the walk pattern in [the state idioms](idioms-state.md#walk-whose-next-call-depends-on-the-last-answer) says when a loop of asks is allowed).
- An act step (`Activate`, `Select`) is skipped by the outpost, with every later step, when Core's `Cancel` reached it first. A held caret key's stroke is its own request and is never skipped (below).
- The settings a read needs travel in its request; a reader never asks Core for anything.

## Reading properties

- Each property is declared once in the property table, `PropertyId` in `crates/verbatim-model/src/property.rs`. A new property is a table line, its parse in each backend's one parse at the boundary, and its matrix cells.
- A feature declares the properties a read asks for, and a generated type holds exactly those with `property_set!`, used as the type of `step::Read<S>` ([the design](../design/rewrite/design.md#properties)). A property not asked for does not compile; tests build the type through its one generated constructor.
- Each field of a read type is given or absent; "not asked" has no value, and nothing defaults.

## Answers name their misses

- Every request ends in one of five outcomes: a result, refused, not there, not responding, or ended, the last four `Unanswered`'s variants; within a result, each step answers its own result or its `StepMiss` (refused, not there, failed or skipped), so one step's miss loses no other step's answer. A job matches both exhaustively.
- Inside a result, a value a backend cannot give is a named variant, never an empty list, a zero handle or an empty string. The planned shapes: `enum Related { Found(Vec<Node>), NoneThere, NotSupported(Backend) }`; `enum Chain { Walked(Vec<Node>), NoWindow, Failed(WalkError) }`, with `enum Hwnd { Window(WindowHandle), None }` parsed from a raw 0; `enum StrRead { Null, Text(Vec<u16>) }`.
- An answer is parsed once, at Core's intake, into the step's answer type; a message that does not parse is refused and logged, never defaulted.

## Ids in answers

- `cx.ask` puts every id an answer returns in the running job's ids record and hands the job only `IdRef`s. A job keeps ids only as `IdRef`s; a record keeps them as `Named<Id>`, and every record derives `NamesIds`.
- A job moves an id into a record through that record's transition inside `cx.apply`, in one step, so the id is never in neither; `cx.let_go` drops one the job no longer needs.
- An id is held at its reader until a held view leaves it out; an id of an ended peer generation is answered "not there" by Core without sending.

## Who owns a request

- The rule, and the records that ask today, are stated once, in [the design's "Who owns a request"](../design/rewrite/design.md#who-owns-a-request): a request is owned by what asked it, while it is pending.
- Only the front job has a job's request out. A record's request is a `Call` in the variant that awaits it, made with `core.call(peer, batch, key, ends)`; its answer queues the record's wake, whose job takes it from the variant that still holds the `Call` and acts in turn, so a record's answer reaches speech only through the queue. Leaving the variant drops the ticket, which cancels the request ([the state plan](state.md)). The terminal's reading is the one record in the planned phases whose answers its own handler takes out of turn, as a monitor.
- A standing request (`Follow`, the listener's desktop follow among them) is owned by the record whose fact it keeps current, usually the committed focus. The focus's follow is asked by the commit's transition and ended by the next commit dropping its `Call`; only the desktop follow is replaced by a new one that names it, when its filters change (the design's "What each ask means").
- Never write a request's lifecycle yourself: the ask, the ticket and its endings are Core's one mechanism.

## The held caret key

- Core decides each key's fate in order. When a caret key is to be watched, the outpost takes the held stroke and runs NVDA's whole sequence as one request: it reads before the key, sends the key into the application itself, polls, does the after-read Core asked for, and answers once ([the flow idioms](idioms-flow.md#send-a-key-then-poll-until-the-value-changes)). Once handed over, the stroke is the outpost's alone.
- The stroke travels as a request of its own, held by the driver's key line and sent just before the caret request, which names it; the outpost answers it `Sent` once the stroke is sent, whether the caret request reached its send, reached the 150 ms bound, or was cancelled first. A later key ends only the caret request, so the keys held behind the stroke always get its report, and the driver releases them in the step the report arrives, whatever job is running (the design's "What Core may ask").
- An outpost that ends after taking a stroke and before sending it loses that key; the case is rare, accepted and logged.
- Sending into a higher-privilege window relies on UIAccess.
- The step that carries the stroke, and how the driver's stop tells the outpost its reason, are undecided (index, "Undecided").

## Remote programs and plain calls

- A UI Automation remote program is an execution strategy for a run of batch steps, not a form a feature writes: the executor hands a run of fusable steps to the platform, which builds a program where it can. Each kind of program has a case in the contract suite.
- The listener walks a kept element's ancestors by plain calls, never by a remote program, because two processes running remote operations at once can hang UI Automation.

## What a reader may decide

A reader judges nothing but the filters Core sent and the facts its callbacks stamped: an event's hang state at arrival, its own coalescing under Core's keys, the pending-foreground hold. Anything that changes speech is judged in Core. A reader keeps no copy of a fact Core owns, and a memo it keeps to save calls is marked a guess and cannot change speech ([the state idioms](idioms-state.md#property-memoised-on-the-object)).
