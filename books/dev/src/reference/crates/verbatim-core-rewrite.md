# verbatim-core-rewrite

The rewrite's Core, built beside verbatim-core, whose
name it takes when that one is deleted (Claude, 2026-12-04). It holds the
machinery every feature stands on, the committed focus included, and the
features built so far: the announcement, behaviours, the default event
handlers, edit fields and tree views. `features/probe.rs`, compiled only for the tests and the replay
(the `sim` feature), holds the job and the record that stand in for a
feature there.
`sim`, under the same feature, holds the Core rig's builders of the
readers' tells and answers, which Core's shell's tests also use to drive
the real reducer.
The rules and their reasons are in
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md),
"Core's state" and "Core's queue and its async rules"; this guide says where
each is kept.

## The folders

- `features/`: what users meet, a module per feature, with its scenarios.
- `machinery/`: the reducer, the queue and the records, and NVDA's API-free
  core: the focus, events, commands and keys.
- `objects/`: NVDA's `NVDAObjects/` ("Behaviours").
- `handlers/`: the parts of NVDA's API handlers that act on no record of the
  reducer's. `handlers/iaccessible_handler/` holds its limiter of the MSAA
  events and the deferral until a foreground's window is in front, which
  `machinery/queue.rs` keeps and `machinery/drain.rs` sorts by.

Which NVDA file goes where, and why some of a handler stays in the machinery, is
[the porting guide's map](https://github.com/Neurrone/verbatim/blob/main/docs/porting/map.md).

## One step

`Reducer::step` takes one `Input` and returns the `Effect`s for Core's shell,
in order. It does four things:

1. It takes the input, on the reducer's own records alone. A key, a tell or a
   probe becomes a queue entry; a late result becomes the job it was given; the front
   job's answer is handed to it.
2. It fires the timers that are due.
3. It runs jobs until the front one waits for something outside Core, or none
   is left.
4. It sends the listener its filters if they changed, each peer one `Cancel` for
   the requests Core stopped awaiting, and a `HeldView` where the peer's window is
   full. When Core must be woken next is its earliest timer, which the
   shell reads with `Reducer::next_due` after each step; no effect copies it.

A job is an async function that holds a `Cx`. Only `Cx::ask`, `Cx::ask_focus`,
`Cx::read_event`, `Cx::drain`, `Cx::sleep`, `Cx::blocking` and a caret
key's pass are awaited, and
anything may happen meanwhile. Every other call acts at once, in the order it is written.
`Cx::change` only changes records. Speaking, asking for a late result and queueing
are calls of their own.

The reducer's state is `Shared`, which the reducer and each job's `Cx` hold
together. They are on one thread and take turns, and `Cx::with`, through which
every call goes, borrows it for that call alone. No code that has a `Cx` runs
meanwhile: a closure given to `change` is `Send`, which a `Cx` is not, and a
function given to `read` captures nothing. A started entry is a `Front`: its
job's future, its `Task`, and its `Turn`, everything else of the entry (its
job's name, its `latest_key`, its held key, where it last waited and what it
waits for). The job's `Cx` and the entry share the turn, and so does a
request the job awaits (`Owner::Front`), so each of the job's calls, and an
answer, acts on the job's own turn, with no lookup of the front that could
miss. The reducer takes the front out of the queue to poll it, outside
`Shared`, so a job may use its `Cx` from its first line until it has let go
of all it holds, and an ended job is let go of before its turn. As the poll
ends, the reducer moves the entry by value: an ended one goes, a paused one
goes under the front (`Queue::hold`), and one that waits goes back to the
front. The started entries are dropped as the reducer goes, with `Shared`
free. What reaches Core from outside between polls (a work result, the
hung-window check's answer, an abort) reads the front in the queue, where no
job may be running.

A wait leaves the function pending and says in its turn what it waits for. A
job that is pending and waits for nothing there is ended as a defect,
`Defect::StrayWait`. The sealing check (`xtask/src/sealing.rs`) refuses
the ways Core's own code could make such a wait: a future made outside
`machinery/cx.rs`, by implementing `Future` or `IntoFuture` or through
`std::future` or `core::future`. Another crate's future stays possible,
which the log still catches.

Each call that can fail has its own failure type, holding only what that call
can produce (`machinery/failure.rs`): the model's `Unanswered` for a request
with no result, `StepFailed` for one step of a plan, and `NotRead` for a lone
step or an event's element, which can fail either way; Core's `NeverSent` for
`Cx::send_key`, `KeyEffect` for `Cx::send_caret_key` and a caret key's pass and `WorkFailed` for
`Cx::blocking`. Each converts into `GaveUp`, which only `From` builds and
every job returns. A job that gives up with `?` says nothing and its key
goes, as at any job's end. The reducer logs `Decision::GaveUp` with the job's
name, where it last waited and the reason, a failed step's kind included.

A property read that failed reaches Core as `Err(AppFailure)`, already
logged by the reader that took it. Core keeps the `Result` in what it holds
(`FocusRead`'s fields, a tell's cached values and changed value) and empties
a failure only through `OrEmpty::or_empty`, so that a failed read is spoken
as an empty one, as NVDA's getters empty a failed read.
A keyboard
focus check with no answer is not taken as no focus, and a provider read
whose probe failed is malformed, since a reader never sends one.

## The queue

`Queue` holds the waiting jobs, the front entry and the jobs paused under
it. An entry carries the number of the newest key when it arrived, its
`latest_key`, which every `Say` of its job carries: an utterance whose
`latest_key` is older than the newest key is dropped, and its press's key if the hook held it. A drain that runs the queue,
`Cx::drain(Drain::Flush(..))`, moves the front onto the paused jobs and begins a round, and resumes it once
none of the round waits. Each paused job keeps what it runs, a `Runs`:
`Round`, every entry of the round, or `Of`, the round's entries of one watch,
which only the focus job's watch pump uses (`Cx::run_watch_pending`, given
a `WatchPump` that only the focus module makes). The pump
widens the round to reach the watch's items and its resume sets it back, so an
outer flush waits for no more than it began with.
`Core::focus_waits` counts the focus job paused in its pump as a focus
waiting.

The reducer gives each job a `Kind` as it joins the queue, from how it
arrived. `machinery/kinds.rs` holds the kinds and what each does to the jobs
already there: which waiting jobs it replaces, none of them of the current
round, which is what was queued when the round began. A key or command that
joins while a caret key's pass is out (`Waits::CaretPass`) withdraws that
pass's request at once, and the key's wait ends silently
(`KeyEffect::Withdrawn`), as its next pass would end it; a focus ends the wait
at its next pass (`machinery/caret.rs`). The design's rule 7 gives the whole
table.

Logs and dumps say where a job waits by a `WaitPoint`: the job's name, and the
line of code that called `Cx::ask` or another wait.

## The event stream

As an entry's job starts, `begin_entry` (`machinery/reducer/runner.rs`), the one
place every entry starts, adds an `Effect::Started`, which the shell posts for
the control plane's event subscribers. It is ahead of every effect of the job's,
so a client sees it before the job's speech, and it is not repeated when the job
goes on after a wait or a pause. A `Started` is the entry's trace, the step's
time, the job's name, the kind of the event it came from and its `StartedPlace`.
Nothing in Core reads it.

`Entry::about` gives the last two, with no default, so a new job says what it is
about. It answers from what the job holds and asks nothing: an event's job and a
told focus give the event's kind and window; a focus the drain chose, the kind
it was chosen from and its node's window; a caret key, the focus's window; a
job about a program or its outpost, the program; and the others nothing, a
focus job that finds the focus at its turn among them. An event in no window
gives its program, apart from one whose window could not be read.

Entries of one step share its time. An entry replaced or dropped before its turn
has none, which the log tells, and neither has one of a step that panicked, since
a step's effects are applied once it returns.

## Traces and paths

Each input that queues work has a trace
([logging and latency](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0011-logging-and-latency.md),
sections 3.7 and 4): a tell brings its event's, which its reader began, and
a key's press that queues something, a mark reached, a due and a late result
each begin one of Core's (`Queue::begin_trace`), whose origin is the
generation `Reducer::new` is given.
The trace's `Cause` carries its id, how it began (`Began::Key`,
`Event` with the listener's check, `Mark` or `Core`) and the step that
took it. A job queued by a job keeps its trace (`Cx::queue`, `Cx::cause`).
A waiting entry carries its cause and when it joined; a running job's
`Turn` carries them, when it ran, and its `Asks`: each request it asked,
split by its answer's `Spent` into the time to the reader, the reads and
their calls, and the time back, or counted unanswered; the time spent
waiting for a reader to start; blocking work; and the time the job sat
paused while other jobs ran. Two stamps out of order spoil the figures
(`Backwards`), never the speech. Each `Say` carries its job's `Unsaid`,
which the shell completes with the time it applies it
(`Unsaid::said`), into the `Path` the latency ledger reads.

A job logs a decision with `Cx::log`, which names its trace, and
`Shared::log_of` takes the trace of any other work. A decision about a reader
itself, or a request whose record is gone, names none (`Shared::log_own`).
`Decision::Joined` names the other traces whose work a trace goes on with:
the events the pump takes, or the trace that asked for a timer, a mark or a
late answer. Each `Effect::Log` carries the trace, or none, and `Decision::severity` gives the `Severity` the
shell logs it at, written beside the `Decision` enum so that a new decision
is classed where it is declared. `Queue::replace` hands back the replaced entries'
traces, each logged as replaced on its own trace.

## Requests and late results

`Links` holds one link for each generation of a peer, with the requests out
to it. A request leaves that table once, by its answer, its time running out,
a command that withdraws a caret key's pass, a check, its owner dropping it or its peer
ending, and each of those hands its owner the one ending, the reducer
itself included for the requests it asks.

A late result is asked for with `Cx::call`, `Cx::queue_after` or
`Cx::say_marked`, each given the job it becomes. Each returns an `Unkept`, whose
`keep` puts the `Ticket` in a record, as the examples in the crate's own
documentation show. A late result about the focus is asked with
`Cx::call_focus`, or a timed job about it with `Cx::queue_after_focus`, as
the drain's fake focus is; their `UnkeptFocus` only `keep_for` keeps ("The
focus").
`Cx::watch` exists only for the crate's tests and the replay: the
machinery's focus job opens the one watch a feature has.

An `Unkept` borrows the job's `Cx` until it is dropped, so the job can't wait
before `keep`. Without `keep`, the result is cancelled.

A `Ticket` names what it stands for, an `Awaited`: a request, a timer or an
utterance. Its job waits in `links::Owner`, in `Timers` or in `Utterances` until
it is due, and then in the queue, where `Waiting::of` has the same `Awaited`.
Dropping the ticket sends it on a channel that the reducer reads before each job
starts. `Shared::unwanted` then cancels it, and `Queue::forget` removes its
waiting jobs.

A watch is a request with no due time, so no check judges it. Its ending is
logged as `Decision::WatchEnded`, and no job is told.

The reducer's own timers have a private ticket, `Due`.

The listener is always listening (`docs/design/protocol.md`, change 4): it
registers its hooks at its start and tells the fixed kinds Core's drain reads.
At each listener's first `Ping` answer Core asks it a `Barrier`, owned by
`Owner::Registration`, which it answers `Idle` once its desktop registration
is made; readiness counts that answer, and one not `Idle` or unanswered by its
deadline ends the listener (`Shared::registration_failed`), which is then run
again. Each child writes its own pair's messages (change 3), decoded by Core's
shell as they are read: the listener's `FromListener`, an answer, an event, a
`Process`, and an outpost's `FromOutpost`, an answer or an
event naming its follow. A follow is a standing ask, `OutpostAsk::Follow`,
whose one answer is its ending. A message of the other pair's, or an event
naming a request that is no follow, is logged as malformed and dropped. A
tell's payload is its kind's by construction: the listener's `ListenerTell`
and an outpost's `OutpostTell` each admit only their own kinds, and Core's
`Event` keeps what the tell said (`event::Said`). A `WinEvent` names no
window facts or program: the drain reads them, with the program's run, by
which it records the program as the listener's `Process` records it, and
NVDA's two reads of a hung window, whose event it refuses and reports once
a drain as a `HungWindow` event; a window of an ignored process, or one no
program can be named for, is refused (`Refusal::Ignored`,
`Refusal::Unserved`). A job's ask,
steps or a follow (`links::Asking`), is turned into its pair's message
(`links::Paired`) as its reader is found, by the pair the reader's address
names (`links::Pair::of`); one that pair does not take, as a follow of a node
the listener keeps, is answered `Refused` unsent and logged as
`Defect::Plan` (`PlanFault::Unsent`). Core's own asks, a `Ping` and the
listener's registration `Barrier`, are made as their pair's message from the start, so
none can name a pair that does not take it. A step cannot name another plan's
step, or one past the last place: `place`, `result` and `point` answer
`NoPlace`, which a job passes up with `?`, and Core logs the job's giving up
as `Defect::Plan` (`PlanFault::NoPlace`). Each event becomes an
`Event` as it is queued (`machinery/event.rs`): a UI Automation or MSAA focus
the focus job's, any other an event job's ("Handling an event"). A focus that
NVDA drops before its queue is queued as no focus, so it ends no caret key's wait
(`focus::dropped_on_arrival`): a UI Automation focus whose element has no
keyboard focus, whose reader keeps nothing for its element, or which is not
native (`isNativeUIAElement`, judged here from the tell alone: its window's
class, else the probe of that window the listener attached at receipt, so a
focus with no found window, or with an undecided class and no probe, is not),
and an MSAA focus whose window's class says UI Automation. A focus that
waits as one is parsed into the focus job's own object, an element or an
MSAA object of its own API (`focus::Job::parse`). A repeat
of the last focus accepted is queued as a focus and dropped at its turn:
NVDA judges a repeat at arrival against the last focus queued, a fact Core
does not hold, so a return to the last focus accepted while a newer focus
waits is read and said, and a waiting repeat ends a caret key's wait at its next pass. A feature
changes what is told by its own record alone, and may get an event that only
another wanted.
Every program is named by its key, `ProcessKey`: `Run(ProcessRun)`, its id
and creation time, or `Unopenable(Pid)` for one Windows lets no one open,
whose creation time is never guessed. The listener's `Process` and
the shell's `Input::ProgramExited` queue an in-turn `applications::Job`, which makes or
drops the program's record in `core.applications`
(`machinery/applications.rs`, `by_key`). A `Process` of an opened run ends a record of its id
as unopenable, whose exit is never told. The job that makes a run's record
has Core's shell watch it (`Effect::Watch`), which steps its exit as
`Input::ProgramExited`, whatever listener runs. Jobs judge the key their input carried, never a pid looked up
later: a request's reader is the event's program or the window's serving
process (`Reader::Program`), and one whose program is unopenable is
answered `NotThere` unsent.

Each window's API verdict is the reducer's own record, `core.verdicts`
(`machinery/reducer/verdicts.rs`), keyed by window handle alone as NVDA's
`UIAWindowHandleCache` is, each standing half a second from its probe's
start. The reducer is its one writer, by the record's visibility: it writes
a tell's probe as the tell arrives, of any kind and whether its event is
dropped or not, and every probe an answer carries (`Results::probes`: a
walk's, and a read of `UiaProvider`) as the answer reaches its request,
before the request's job resumes and whether or not the job reads it; an
answer that comes late is dropped unwritten. A write keeps a verdict that
stands, as NVDA's cache keeps the first answer of its half second, and drops
every verdict no longer standing, so the record holds only the windows
probed in the last half second and has no owner to end it. Every walk is
sent every verdict standing as the request is sent (`Core::walk_verdicts`),
so that a reader probes only a window with none, and no job holds a verdict
across a wait; the one job read is the MSAA focus job's, through
`Core::verdict_on`, at its first turn. The listener keeps its own record of
the probes it made, which its checks reuse: the two are written from
different probes and can disagree inside a half second where one probe timed
out ([parity](https://github.com/Neurrone/verbatim/blob/main/docs/parity/backends.md#when-a-focuss-window-is-judged)).

## The focus

`core.focus` is the one record of the committed focus, in its record module
`machinery/focus/record.rs` with the files of `machinery/focus/record/`, which
holds no job; the focus job, the walk, the commit's other steps and the `Cx`
methods are `machinery/focus.rs`'s and its other modules'. Only the
machinery writes it. Its generation, `Generation<Focus>`, counts its writes:
the first is the record's start, and each commit and each reattach bumps it,
while a detach does not. Its lifecycle is one value: `Starting`, with
no focus yet; `Live`, with its ancestry (the focus and its ancestors,
nearest first, each with its identity, nearest window, its program's name,
`features::FocusRead` and `features::Placed`, what its place alone read, and
each ancestor with `Kept`: the outpost's node of it, or `Unkept` for one the
listener read), whether the program's node of it was found, with that node,
its watch and the review position in it, and the late results begun for it;
and `Detached` once a reader whose node the ancestry holds ended, keeping an
`Ancestry<()>`, which can hold no reference. Beside it is the last focus
accepted: the listener's token of a UI Automation focus, or the identity
read of an MSAA one. `core.focus()` reads it: `node()` and `window()`. A
walk is told where to stop by `held()`: each entry by its runtime id, else
by its node, which the outpost meets by NVDA's equality.

A UI Automation focus becomes the focus job, `focus::Job`, which runs NVDA's
order, its element judged native as it arrived: it
judges the event against the last focus accepted, writing nothing; reads the element and its ancestors with
`Cx::read_focus_event`, its walk
stopping at the ancestry held,
however that ancestry was committed, as NVDA compares with whatever ancestors it
holds, or at the first MSAA window, `CrossingWalkEnd::Msaa`, which the program's
outpost completes in one request with its focus (`plan::completion`), so
that the meeting point and the pump are judged on the whole ancestry;
asks the program for its focus when there was no completion, which is the node only when it is the element
read; commits, in one transition that replaces the old `Live` (dropping the old
watch and, for another object, the late results) and writes the last focus
accepted; cuts speech when the walk met nothing; then runs the `FocusEntered`
list for each ancestor entered, outermost first, and the `GainFocus` list
("Handling an event"). A failure before the commit ends the job unspoken.
When the walk meets the committed focus itself, the new focus being inside
it, the job first pumps the committed focus's watch's waiting items, once; if
a pumped item moved the focus, it starts again from the acceptance. Each item
of the committed focus's watch becomes an event about `On::Focus`, the
commit's `FocusHandle`. The `PeerEnded` entry detaches the focus when its
node's reader ends, and a focus whose program's focus was answered
`ReaderEnded` is committed detached, so that its program's next outpost
finds it. When an outpost comes up, the reducer queues the reattach
job, `focus::Job::reattach(run)`: if the focus is detached in a window `run`
serves, it asks the new outpost for its focus (`plan::focus_of`), and if the
focus is still detached under the same commit and the element read is the
detached focus, the focus becomes `Live` again under a new generation,
watched, its ancestors `Unkept`, its review position unset, with nothing
spoken. Each ancestry entry keeps `Reported`, what was last said of
the control (`features/announcement.rs`); only the announcement's `speak` and
`remember` write it. Each also keeps the control's behaviours ("Behaviours"),
chosen as the commit brings it into the ancestry.

An MSAA focus runs NVDA's order (`IAccessibleHandler/__init__.py` 692 to
787), judging its window once, at its first turn, as NVDA's pump does: its
window's class, else the verdict standing then, read with `Cx::decide`, which
holds every probe told before that turn; where neither decides, a lone
read of the window's `UiaProvider` answers a probe, which the reducer writes
as the answer arrives and which alone judges the job, and a UI Automation window ends the job; an
answer without the probe is malformed and ends the job; then the drain's
candidate read asks for the object alone, redirected to a list's focused
child (`plan::of_msaa_event`, read as `CandidateRead`: role, states,
classes and the text pattern, no walk); the repeat test judges the identity
read against an MSAA last focus accepted only; and the object, or when it is
not, an ancestor read live by a walk of states alone up to the top, must be
focused (`shouldAllowIAccessibleFocusEvent`). A valid candidate joins as the
last queued focus at that answer and queues `focus::Job::drawn(node)`, whose
`read_and_commit` reads the node and its ancestors up to the ancestry held
at the job's turn, so a focus queued while it waited is never judged against
an ancestry read before. The pump, the commit, the cut and the lists are the
UI Automation focus's; `NarrowRule::Kept` pumps the watch once per job, as
`gain_element` does.

A committed focus's text (`focus::FocusText`: the selection, else the
caret's line, else with no caret the first line) is read by the text steps
on its node, the one way text is read: the announcement's `speak_focus`,
when the focus's text is read in place of its value (`speech/speech.py`
905 to 923) and it has a node, asks `Cx::focus_text` before it says or
caches anything. That is one request of three unconditioned steps on the
held node (the caret, the selection's text and the caret's line), so that a
UI Automation text reads it in one remote program; the caret's answer
chooses which is said, and a text with no caret is asked its first line
after. The request waits in the focus job's handler, so a focus told
meanwhile is judged after it, and its commit stops or drops the old
speech. A selection is said by the range step's count of its code points,
complete when its text was cut. The focus's own read, the program's focus
read (`plan::focus_of` or `plan::completion`, of no property) and a fresh
read (`machinery/what/run.rs`) read no text.

Every focus joins through `Shared::join_focus`, the one way a focus becomes
the last queued focus. It takes a `Joining`, judges it on what Core holds
then, and writes the record and queues the focus's job, or does neither and
gives why. A UI Automation focus joins with its tell, whose whole judgement
the join makes; an object Core read joins by a `JoinRule`.

A foreground joins the same way, its object read with no tests, but only if
`LastQueuedFocus::drops_foreground` does not drop it as it joins
(`JoinRule::Foreground`): a UI Automation focus told inside the window
during that read has joined by then, and says the window's title itself when
it is read with its ancestors. If its element is gone at its turn, nothing says the window until
another focus arrives. The foreground's older events are tried after such a
refusal, so an older MSAA focus that still answers that it is focused is said
after the newer one, which it cuts
([the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/focus-events.md)).

`Cx::focus_now(node)` is the executed focus: it runs the same
`read_and_commit` with `NarrowRule::Skipped`, committing the node and running
its lists inside the calling job, with neither the acceptance nor the repeat
test nor the pump, and leaves the last focus accepted as it was. Once it has committed it returns `Ended::Refocused`, which
only it can make, so `?` ends every event that ran it and the replaced focus's
remaining lists; it logs `Decision::Refocused`.

A feature reaches the focus only through the `FocusNode` that `node()` and
a `FocusHandle` lend. Each, and an `AncestorNode`, is an `AsOf<Focus, T>`
(`machinery/as_of.rs`), a value of the focus's, stamped with the generation it
was handed out in, which only the record module can stamp, open or judge, since
each of those takes the focus's `Seal`, made only there. An `AsOf` has no
`PartialEq`, `Ord` or `Hash`, its `Clone` keeps the stamp, and its `Debug`
names only its owner and kind. A job judges a kept value only with `Cx::is`,
NVDA's `obj == api.getFocusObject()`, true while the value is of the commit
held or the committed focus's identity is its own, or `Cx::still`, true while
nothing was committed since; an `AncestorNode`, a place in one commit's ancestry,
has only `still`. Both pass a `Judging`, made only in `machinery/cx.rs`, and
both are recorded reads keyed by their call ("Values carried across a wait").
The record stamps seven kinds: `Handled` and `Located`, the focus's identity
and node; `Place`; `Held`, the stopping points of the ancestry a walk was given,
which `Focus::next` refuses once another commit was made, logging
`Decision::NotFocused(NotKept::Walk)`, so the job walks again; `WatchPump`, the walk's mark before the pump; `NodeWindow`, the
detached focus the reattach job asks about; and `Announced`, a focus
utterance's subject. `Focus::next` bumps the generation as it allows a
commit, and `Focus::next_reattach` as it allows a reattach, taking the
detached ancestry into its token; each token, `Next` or `Reattach`, is spent by
the write in the same step, which stamps the new focus's watch with it. The
control report numbers the commits from 1, the generation less the record's
start. `xtask`'s sealing check keeps the `Seal` in the record module and
`as_of.rs`, `SEAL` in the record module and out of its visible items,
`Judging` in `cx.rs`, the record and `as_of.rs`, and the control report's
read in `reducer/reports.rs`. Only the focus has a generation
so far; another owner adds its own record module, `FactOwner` impl, with its
`record` in Core, and `Generation` field, and its module to the sealing check's `RECORDS`.
`FocusNode::plan` makes a
`FocusPlan`, asked with `Cx::ask_focus` or `Cx::call_focus`;
A caret key's passes ask a `FocusPlan` too (`machinery/caret.rs`). Each step about the focus is added with `about`,
which gives the step a subject naming the node, a new one each time, since
`Subject` is not `Clone`; a text step is added with `about_text` and an act
with `about_action`, which give the subject of the type the step takes and
refuse, adding no step, a node whose text no reader reads (an
`IAccessible2` object or a plain window) or no action (a plain window) as a
reader refuses it (`text_subject`, `action_subject`); a plain MSAA object's
text is asked, which a reader answers for a classic edit control's client
object and refuses `NoText` for any other. A subject for the focus or an event's
element is sealed: only the machinery makes one, and `xtask`'s sealing check
refuses `SubjectSeal::fixture`, `.watch(` and `commit_focus_fixture` in features. The
model's `Prepared` keeps its steps private and gives them up only as a
`Batch`, which lends no subject, so the program's focus that `focus_of` asks
cannot be taken out of it and asked by hand. Moving
the subject `about` lends out of its function and into another question still
compiles; it is deliberate work against the API, and no review allows it.

`UnkeptFocus::keep_for(slot)` keeps a late result about the focus in its
`FocusSlot` of the committed focus, when the handle's commit is the one
committed; otherwise it drops it and logs `Decision::NotFocused(NotKept::Late)`. The commit
of the same object again keeps every slot, as the `fake_focus` ruling has it, widened to every slot (Claude, 2026-12-05), and the commit of another drops them.

The review position is a `Review` in the found node's `Reach::Watched`:
`Unset`, NVDA's review position of `None`, or `Text` with a `HeldRange`
(`machinery/text.rs`), two `TextPos`es each an anchor the reader keeps and
an offset into it. With no object navigation the navigator is the committed
focus, so no record holds it. Each commit, of the same object too, starts
the position `Unset`, as NVDA's `setNavigatorObject(obj, isFocus=True)`
drops it, and the reader's end drops it with the node. Only
`Cx::review_to(&FocusNode, Review)` writes it, while the node's commit is
the one held; otherwise a `Text` is dropped and logged as
`Decision::NotFocused(NotKept::Review)`, and an `Unset` dropped silently,
as NVDA's `handleCaretMove` returns. `Core::focus().review()` gives the
node and the position from one commit. A caret key's job writes `Unset`
once it has spoken, while the `FollowCaret` setting is on.

`FocusNode::keep` makes a `KeptNode`, the node without its commit's number,
which say-all holds as NVDA's reader object while the focus moves on; only
`keep` makes one (`xtask`'s sealing check). `KeptNode::plan` makes a
`KeptPlan`, whose `asked()` gives its subject and plan for `Cx::ask`. Once
its reader has ended, the ask is answered `NotThere` unsent.

Tests and the replay commit a focus with `Core::commit_focus_fixture`,
which runs the commit's own transition.

## Handling an event

Each tell a reader sends that is not a focus becomes an event job
(`machinery/events.rs`), about the control `On` names: the committed focus
(`On::Focus`, an item of its watch), an ancestor (`On::Ancestor`) or an element
of the desktop (`On::Element`). At its
turn the job makes the event's data, a `What`, from the tell and the
ancestry's read, with no read of its own, and runs its kind's list from the
top. A kind with no list, such as a focus or the machinery's own, runs
nothing.

The lists are constants in `features/events.rs`, one per kind of data, each a
slice of `Entry` run top to bottom: `Entry::RULES`, `Entry::HOOKS`, then
handlers placed with `entry!(f)` (the control's or the default's) or
`entry!(document: f)` (browse mode's). A handler is an async function
`fn(&mut Cx, &On, &E) -> Result<Verdict, Ended>`; `entry!` only boxes its
future. A behaviour's handler is placed with `entry!(TreeViewItem => f)` and runs only
for a control with that behaviour; the others skip it unlogged.
`Verdict::Pass` runs the next entry and `Verdict::Stop(Because)` ends
the event. `Ended::GaveUp` is a failure, logged by its entry, and
`Ended::Refocused` an executed focus. Each entry run is logged as
`Decision::Entry` with its outcome, and each nested event as
`Decision::Runs` (or `Decision::Unmade` when its data could not be made).

A handler runs another event as NVDA's handlers do:
`Cx::run_control_handlers::<E>(on)` for a direct call, which skips rules,
hooks and the document and passes a failure to its caller;
`Cx::run_event::<E>(on)` for `executeEvent`, which runs the whole list and
ends only itself on a failure; and `Cx::focus_now`. Events nest at most four
deep; a deeper call is refused, logged as `Defect::TooDeep`, and returns the
failure to its caller, so it ends what any failure ends. A hook's
answers map onto the same verdicts: `drop` stops with its words, a cancelled
hook answers its `on-cancel`, `rewrite` changes the event's `Presented` and
makes its diff again, and `hand-on` and `hand-on-focus` become the calls
above. The rules and hooks are stubs until modules and hosts are built.

An event's data carries a `Presented`, what the event presents the control
as, and for a change the diff against the control's `Reported`: a state
change's `gained` and `lost`, or whether a name, value or description was
already heard. A control never reported counts as changed. The diff is made
before the list runs and stays fixed while the default writes `Reported`.
A told change is made from the values its tell carries, with no read. A told
range value is the value only when no value is told with it and the tell
says the control has no Value pattern, rounded half to even as NVDA's UIA
`_get_value` writes it, and otherwise leaves what was known of the value. Every carried value is of its
property's type: a message holding one that is not does not decode, so the
whole of it is logged as `Decision::Malformed`, a defect, and dropped.
The default handlers (`features/announcement/default.rs`) are ordinary
entries that answer `Pass`.

## Behaviours

A control's behaviours are NVDA's overlay classes as data, arranged as NVDA
arranges its objects: the general ones and the choice's frame in
`objects/behaviours.rs`, as `NVDAObjects/behaviors.py`, and each API's
overlays, its part of the choice and its overrides in `objects/iaccessible.rs`
(with `iaccessible/sys_tree_view32.rs`, a Win32 tree view's item),
`objects/uia.rs` and `objects/window.rs`, as `NVDAObjects/IAccessible/`,
`UIA/` and `window/`. MSAA's and UI Automation's overrides of whether an
entered ancestor is presented are theirs too, called from
`features/announcement/presentation.rs`. `Is` names each, `Behaviours` is a set of them, and `Composed` is the
set with each behaviour's facts, one `Option` field per behaviour that keeps
any (`edit`, an edit field's `EditFacts`), so a behaviour with facts is present
exactly when its facts are. `behaviours::of(read, rules)` chooses them:
`choose` ports NVDA's predicates in NVDA's order over a `ClassRead`, the
control's role, nearest window's class, whether it has a text pattern and,
for an MSAA object, the ids its identity holds, made where they are chosen and
never kept. The ids decide whether the object is its window's client object,
the only object NVDA gives its window's classes, so that an `Edit` or rich
edit window's client object is an edit field and its scroll bars are not.
The focus's `ControlRead` also counts the children of a client object whose
MSAA role is client, `ClientChildCount`, which the reader reads of no other
object: with none, and no other behaviour chosen, the control is
`Is::GenericClient`, NVDA's `ContentGenericClient`, whose role is unknown, so
that Verbatim's hidden frame, invisible, is silenced by the own program's rule
as NVDA's is ([Focus in Core](../../explanation/design/focus-in-core.md), "Verbatim's own program").
`Rules::apply` then applies
each layer's `behaviours` rule, lowest first, removing then adding; and `needs`
brings back what each remaining behaviour needs. The commit reads the focus
as a `ControlRead` and each ancestor its walk reads as an `EnteredRead`, which
reads a list's shortcut alone of the shortcuts and no level, since an entered
ancestor's speech says no other ([Focus in Core](../../explanation/design/focus-in-core.md), "Focus speech").
It keeps the `FocusRead` part of either, with a `Placed` that holds the
focus's shortcut and level or the ancestor's list shortcut, and chooses the
entry's behaviours once from the rest, so they end when it leaves the
ancestry. Before it commits, the job reads the text of each dialog it brings
into the ancestry with no description of its own, the focus or an ancestor
with `Is::Dialog`, one after another, while it holds the ancestry's nodes
(`machinery/focus/dialogs.rs`, `read_dialogs`): a `Subtree` from the
dialog's node, or, for an element the listener read and keeps no node of,
from its window's element, which must be the dialog. The walk pauses at a
focus below the top level, which ends the text when the object it is in is
a dialog, and at its budget, and is resumed until it ends.
`features::announcement::dialog` holds NVDA's `getDialogText` over its
nodes; the names, the next siblings' names and the texts of what it keeps
are then read, and the text is the dialog's description. A tree that loops
or lies too deep ends the text with what was read, logged as
`Decision::DialogTextCut`; a text longer than a step answers is said as far
as it was read, logged as `Decision::DialogTextTooLong`. A walk
with no answer leaves the dialog without its text, logged as
`Decision::NoDialogText`. An event's behaviours are a value made as its data
is, `Judged`: an ancestry entry's kept ones; for another control, those
chosen from the role and text pattern its tell caches, which every UI
Automation kind outside the focus caches as NVDA's base cache request does,
and its tell's window class, or from the read that makes a nested event's
data; or `Unread` where a tell caches neither, as an MSAA event's, or names
no window, so that no behaviour's entry runs.

`Presented::of` applies, after the read, each behaviour's override in
`PRESENT`, top to bottom so a later entry wins (a tree view item's role and
value), and then the node rules, so a program's rule wins over a behaviour.
`features::focus_text` answers `Field` when the focus has `EditFacts` and a watched node, so a focus whose outpost ended holds no key until it is attached again.

## Speech

`Cx::say` takes a `Speech`, made from text or from `Span`s, and sends none that
has only empty text. `Effect::StopAllSpeech` stops all speech, as the focus
job's foreground steps do; every cut Core makes stops say-all in the same
transition.

The foreground steps (`machinery/focus/foreground.rs`, `foreground_steps`) are NVDA's
`doPreGainFocus` at a focus difference level of 1 or less: `Focus::commit`
judges the level (`Level::One` when the walk met nothing and NVDA's chain
would reach the desktop, as it does past the most ancestors a walk takes
(`record::MOST_ANCESTORS`, NVDA's limit, logged as
`Decision::NeverEndingAncestry`), or the top-level window changed), and the commit
then reads the window in front through `Shell::focus_window(StartWindow::Foreground)`,
reads its object through the window's API, or plain through the listener
for the desktop window, a ghost or a hung window, writes it to
`core.foreground` (`machinery/foreground.rs`), and stops all speech. A read
that fails logs `Decision::NoForeground` and leaves the ancestry's outermost
entry the foreground object, NVDA's fallback. `Foreground` hands out no
value: `Foreground::is` judges an identity against it, as
`Focus::expired` does to keep the foreground object's speech current.

Verbatim's own program's two rules (`features/own_program.rs`, NVDA's
`appModules/nvda.py`) are `entry!(program: ..)` entries, which a handed-on
event skips: an invisible control of unknown role in Core's own process
stops its focus and state change events, and `own_program::named` names a
popup menu of Core's own process "Verbatim" as each ancestry entry is made.
Core's own process run is `core.own`.

`Cx::say_about` says the committed focus's announcement, given its
`FocusHandle`. `Focus::mark` judges it at the `Say` as each commit judges a
subject: while it is current the utterance's record in `Utterances` keeps its
subject, an `AsOf<Focus, Announced>` of the focus's identity or
`Unidentified`, until its `Ended`; otherwise nothing is said, and Core logs
`Decision::NotFocused(NotKept::Speech)`. Each commit judges every subject against the ancestry it has just written, in
`Core::commit`: a subject is current while it is the focus or one of its
ancestors, or is an MSAA menu item, the focus just replaced, under the MSAA
popup menu now focused. The focus job sends `Effect::DropStaleSpeech` of the rest before
any list runs, and the speech reducer drops each it still holds and posts its
one `SpeechProgress::Ended`, an input of the reducer's, as it posts each mark
reached (`docs/design/protocol.md`, change 11), stamped with the time it
was reached, which begins the trace of what its job says. An utterance dropped as stale and judged again before its `Ended` is named
again. An utterance's record is either a plain one's marks or a focus
one's subject, never both; `Dump::subjects` counts the subjects, and a replay
stops if one is left once no speech is due at its end. A `Span` is one
part, such as a name, a state or a position, which the speech reducer puts into
words. A feature that needs another kind adds its constructor to
`machinery/speech.rs`. Only `Speech::at_mark` and `Marked::then_mark` make a
mark, each with its job.

## Say-all

`core.features.say_all` is say-all's record (`features/say_all.rs`), one
state value: `Idle`; `Running`, with its mode, the `KeptNode` it reads, its
reader position as a `HeldRange` and the tickets of its utterances not yet
spoken; and `Finishing`, which awaits its last utterances. `stop` leaves
either for `Idle`, dropping the node and every ticket, so no mark of a
stopped run is run; a key's cut job and `Shared::stop_all_speech` call it.
`say_all_reads` reads it, as the settings' hold, the say-all profile and a
press's stamp do. Its reading and speech are not built yet.

## Held views

Each message to a peer carries the ids of that peer's objects that Core has a
reference to. A run's `HeldObjects` keeps a weak pointer to the record of each
object its messages brought, and the list is made from those that live as the
message is sent. A job or a record keeps a reference (a `NodeRef`, or a
`CoreRef` to a token, an anchor or a baseline) like any other value. A watch sends a `Follow` only for a UI
Automation element; an MSAA object's or a plain window's watch is a ticket
alone.

A message's references are turned into Core's as Core's step takes it
(`IntoCore`), and a late message's never are. As a question is asked,
`Question::to` addresses it to the run asked: the records of that run's objects
move into the request's `Out`, which keeps them while it is out, and an object
of another run is sent as an id that names nothing. A reference that was
already an id is the defect `Defect::Unheld`, and a message from a run with no
link is dropped as `Defect::NoLink`. A question
about an object whose reader has ended is answered "not there", unsent.

Core logs `Decision::ManyHeld` once for a generation that has more than
`links::MOST_HELD` objects held, and `Dump::held` counts them.

## Peers

A peer silent for 3 seconds is sent a `Ping`, and one silent for 6 more,
or with too many abandoned workers is ended. `Peers`, which only jobs
change, says which peers Core wants: one that ends is run again at once after
its first failure, then after a wait that doubles from 1 second to 30.

A job asks about a `Thing` (`machinery/thing.rs`): a node, an event or a
window. `Shared::run_of` finds the reader's run, and starts a
program's reader that Core does not want yet. Only `Cx::read_event` asks the
listener, for an event's element, and its answer has no node. Asking about a
program whose reader is
already wanted neither starts a second process nor cuts the wait short. The
listener is run as Core starts.

Core's reducer starts and ends its children through its shell's effects
(`machinery/links.rs`, `docs/design/protocol.md` change 1). A child is held by
its address, the listener or a program's run, so an address has at most one
child, in one of three states. `Starting`: a program's outpost emits `Open` and
waits for `Opened`, which carries the program's integrity level, kept in
the program's record in `Peers`, which only a program's record has, until
the program is gone, or
`Unopened`, the `Gone` path; then `Launch`, and at `Launched` an outpost is
sent `Assign` and every child its first `Ping`, whose healthy answer brings it
`Up` and sends what waited. A child not up `HANDLING_DEADLINE` after it was
started is given up. `Up`: liveness as above. `Ending`: its pipe's end, or
Core's judgement, emits `ClosePipe`, answers its requests `ReaderEnded`,
detaches the focus and drops its frames unread; at `Exited` it is dropped and
its failure counted at the pipe's end's time, in a queued job, so its run
again finds the address empty. An outpost of the pool counts its failure at
its `Exited` in the step instead, since only the reducer's pool rule reads the
pool's `Serving`, and it would otherwise relaunch before the job ran (Claude,
2026-12-08). One that has not exited 21 seconds after its pipe closed is
ended (`EndChild`), and dropped 2 seconds later with a defect logged; its late
`Exited` changes nothing. An outpost that exits `ProgramGone`, or whose
program cannot be opened, is forgotten with no failure counted
(`peers::Became::Gone`); so is one whose program the listener tells has
exited, and its child, if not already ending, is closed with its requests
answered `NotThere`. A question naming an object of a closed generation is
answered `NotThere` whether or not its child has exited yet.

`Effect::Launch` carries a `LaunchTicket`, which only the reducer makes, for a
generation it has just minted; the shell hands it back once, in
`Input::LaunchFailed` or as the `Open` of `Input::Launched`. The child holds
its `Open` while it is launched or up, and `Effect::ClosePipe` takes it, so
no pipe is closed twice or before its child runs. An `Effect::Send` carries
a `Sending`, which only `Open::send` makes, pushing it in the same call, and
which cannot be copied, so no send is made for a child after its
`ClosePipe`; only moving one already made behind the close could put it
there, and Core only appends to its effects. The shell discharges it
with `Open::close` as it closes the pipe; one dropped anywhere else is a
defect, handed to the drop hook its maker gave `LaunchTicket::launched`:
Core's shell logs it and ends the child, and the test rig and the scenario
replay count it and fail the step that dropped it (a test's end, which
drops what Core holds, is not checked). `Shared::close` takes the
child out and matches its state once: an ending one is left as it is, one
with no process yet is dropped with both halves of its end, and one launched
or up is closed; a launch's failure and a start's deadline go through it too.
A `Launched` for a generation Core no longer holds pending is answered
`ClosePipe` and `EndChild`, so its process is ended, not left running.

`Reducer::new` takes Core's own process: it records it as a program, as the
listener's `Process` records any other, and opens its outpost beside the
listener (`docs/design/protocol.md`, change 2). The outposts with no program,
the pool, are children of their own map, by generation, whose facts are
`ChildFacts::Unassigned`. One rule, run at the end of every step
(`Shared::fill_pool`), launches one while the pool holds fewer than two,
`Starting`, `Up` or `Ending`, Core's own outpost is up and `Peers` waits out
no failure of the pool. A program opened (`Opened`) takes the oldest of the
pool that is up in one transition: it moves to the program's address, is
written `Assign` and then what waited for the program's opening child, which
is dropped unlaunched, and the rule replaces it in the same step; with none
up, the program's own outpost is launched. A pool outpost that ends counts a
failure at its exit, as above. Core
says `Effect::Ready` once (the effect and `Input::Hooked` are Claude's names
for the design's readiness and hook fact, 2026-12-08), checked at the end of every step, when its
keyboard hook is installed (`Input::Hooked`), a listener has set its first
filters, a focus has been committed, and its own outpost and two of the pool
are up. Its readiness is one value, `Readiness`: once every fact but the
committed focus holds, as the step that takes the last of them begins, it
becomes `Focusing` and queues the startup focus job, `focus::Job::initial`,
in that step, and `Focusing` becomes `Said` once a focus is committed.

The startup focus job (`machinery/focus/with_focus.rs`) is NVDA's
`_setInitialFocus`: it does nothing when a focus has been queued since the
start (`LastQueuedFocus`), and otherwise reads the focus as NVDA's
`objectWithFocus`. Core's shell reads the foreground's thread's focus window
(`Shell::focus_window`, answered `FocusWindowRead`); in a program's window
the window's API is chosen as for a focus event, and its outpost reads the
focused object as a candidate, through UI Automation's focused element
(`plan::focus_of`) or by following the client object's `accFocus` chain
(`Redirect::FocusChain`). The object joins as the last queued focus
(a `QueuedObject`, for either API) and runs as a drained focus, after any
focus told while it was read, as in NVDA. The
desktop window and a ghost are read plain by the focus listener's plain
slot (`Subject::<CoreRef<PlainWindow>>::plain`, a window whose `NodeWindow::process` is
`ServedBy::Plain`), and the desktop is named "Desktop" by the `Desktop`
behaviour; a hung window is not asked. A watch of a node the listener keeps
is sent nowhere, as a plain window tells no events, and its ticket ends with
its holder.

A desktop switch (`machinery/desktop.rs`) is drained before any read and
becomes its own job: away from the user's desktop it cuts speech and says
"Secure Desktop"; back on it, it queues the return 200 ms later, its ticket
held in `core.desktop` (`DesktopReturn`), so that a second return replaces
the first's due. The return reads the focus as the startup job does.

`Reducer::status` reads, between two steps, what the control plane's
`Status` reports (`machinery/status.rs`, `docs/design/protocol.md` change 9):
whether Core has said it is ready, and one `OutpostStatus` for each program
whose outpost `Peers` wants run or whose address holds a child, in the order
of their runs, with no copy kept. Each holds one private value of where it
stands, `OutpostState`, so its state and its child's process cannot
disagree: `Starting`, with the process once launched, `Ready` with it, and
`Restarting`, with none, while the child ends or while the address holds
none. The pool is
not listed. At a program's outpost's `Exited` the step gives
`Effect::OutpostEnded` with its run and its `ChildEnd`, for the control
plane's event subscribers; an ending child dropped at its second deadline
has no `Exited`, and gives none.

## The harness

`machinery/harness.rs` answers the control plane's `AwaitIdle` and `Quit`
from the reducer's records, and `machinery/dump.rs` its `DumpTree`. `Input::HarnessKey` sets the highest number
the keyboard hook read back from a key the harness injected
(`HarnessNumber`). `ControlInput::AwaitIdle` makes a waiter, keyed by a
request number it mints, with a `Timed::Idle` due at its deadline on
Core's clock, and a `Reply<Idleness>`: the one way to answer it, once,
whose drop answers `Answered::Abandoned`, so a reducer dropped with
waiters answers each.

At the end of every step with a waiter, the reducer checks its rules.
Core is quiet when its queue, paused jobs included, is empty, no request
of a job's or a feature's, or the listener's filters, is out (a watch and
a ping do not count, since they wait on the application or on a reader's
liveness, not on Core's work), no job or key timer is due, no child is
starting or ending, and every utterance Core awaits has ended. Once quiet with a waiter whose number has been handled, it
starts a round: a `Barrier` to the listener and to each outpost up with
a program (`Owner::Barrier`, with `HANDLING_DEADLINE`), noting the last
number Core minted; with none to ask it answers at once. When every
barrier is in, the round's waiters, those keyed before it, are idle if
Core is still quiet and has minted no number since, which shows no work
was sent while the readers answered; otherwise a later round asks
again. A reader's end answers its barrier. A barrier refused or given up
at its deadline answers the round's waiters `NotIdle`, naming that
reader's process; at a waiter's own due it is answered `NotIdle` with
what was outstanding (`Outstanding`). An idle waiter is answered by
`Effect::AnswerAfterSpeech`, which the shell gives once speech has taken
everything said before it; a not-idle one by `Effect::Answer`.

`Input::Quit(Leaving)` moves Core's lifetime to quitting, once, from any
of its four sources: the control plane's `Quit`, the menu's Exit and the
guardian's `stop_quit` give `Leaving::Quit`, and its `stop_replaced`, a
new launch's, `Leaving::Replaced`. Every child not launching is closed,
none is run again, and the same step ends with `Effect::ReleaseAtExit` of the
strokes the unsent keys give at exit (`UnsentKeys::exit`, each key whose last
unsent transition is a release, which the shell releases where Windows still
has it down) and then, for a quit, `Effect::StopAllSpeech` and
`Effect::Exit(Leaving::Quit, trace)`, NVDA's cut before its exit sound (`core.py`
1138 to 1145), or for a replacement `Effect::Exit(Leaving::Replaced, trace)`, since
the new launch plays its own start sound (`docs/parity/system.md`,
"Replacing a running instance"). The records of the quit (`Lifetime`,
`quit`, `exit_rule`) are in `machinery/reducer.rs`. A second quit does
nothing. The shell carries the exit out (verbatim-core-shell, "The
effects").

Verbatim+V (`kb:v+verbatim`, `features::gui::SHOW_GUI`, NVDA's
`script_showGui`) runs the `gui` feature's one global command, whose job
gives `Effect::ShowMenu` through `Cx::show_menu`; under input help it is
described, not run. The shell pops the menu at the desktop's centre.
Core does not wait
for its children's exits: a launching child's pipe closes with Core's
process, and the guardian waits out the generation
([the guardian's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md),
section 7).

`Reducer::focus_report` reads, between two steps, what the control
plane's `DumpFocus` reports: the committed focus with its ancestry
(`Focus::control_report`), the focus's value but no ancestor's, each entry
with the API it was read through (`NodeApi`, from the node Core holds).
`Reducer::queue_report` reads what `DumpQueue` reports: the queue's entries
front first with where each waits, the front's request as `AskedRequest`,
`Out` with the address of the child it is asked of, the listener or a
program's outpost, since no job asks an outpost of the pool, and its due
time (`Links::asked_of`) or
`NotFound`, and the ids Core holds of each reader (`Links::held`).

`ControlInput::DumpTree { locations, reply }` reads the committed focus's
window. With no focus it is answered `DumpFailed::NoFocus`, and with a
window whose program Core could not read, or a plain one, `DumpFailed::NoProgram`;
otherwise it asks that program's outpost, as a job's request is asked,
a `Read` of the top-level window's node and a `Subtree` from it, NVDA's
children with each window in the API Core reads it with, as navigation
walks. The top-level window is read through the API of the outermost
ancestry entry in it, else the focus's own (`Focus::top_level_api`), UI
Automation or MSAA. The walk goes 64 levels deep and `Budget::MAX` nodes at
most, reading `DumpRead` or, with `locations`, `DumpReadAt`, with
`HANDLING_DEADLINE`; `Dumped::end` says whether it reached the tree's end,
paused and was let go, or stopped (`DumpEnd`). Each `DumpedNode` is
`Uia`, `Msaa` or `Ia2` by the node it was read as, with only that API's
reads; a plain window in the walk is malformed. Its owner
is `Owner::Control`, which holds the answer to give, so it is no work for
idle, holds no queue entry and no key, and is processed on the outpost
in order behind its other requests. The answer's parse turns the walk
into `Dumped`, each node under its parent (`Prepared::parsed`); every
ending is answered by `Effect::Answer` in the step it arrives, a walk not
answered as `DumpFailed::NotRead` with its reason. The answer's ids are
dropped with it at the end of that step, so no later held view keeps
them.

## The half-second check

While a request with a window or blocking work is out, `reducer/check.rs` has
the shell say which of the requests' windows are hung, and which windows are in
use (`InUse`). One check is out at a time. By its answer alone Core gives up the
running job's wait (`Reducer::give_up`) and stops the requests in a newer one's
way (`Generation::free`); the rules are the design's "The front window". Both
tell the owner `Unanswered::Left`. The focus's window is the committed focus's
(`core.focus().window()`), and its node's reader is spared at a foreground
stop.

A withdrawn request may still be in a call, so its `Generation` keeps it in
`withdrawn` until the call is known to have returned (`Generation::returned`)
or its program exits. Which program a request is about is a `Program`, which
only an event or an outpost's role gives, so a window's process cannot stand in
for it.

## The unsent keys

`UnsentKeys` keeps the keys the hook held or deferred, in order. A held key is
kept in the queue with its press's job. The key goes when the job sends it
(`Cx::send_key`, `Cx::send_caret_key`) or ends, or 150 milliseconds after its press whatever job is
running, with the keys behind it up to the next held one. Its drop reaches the
reducer on the same channel as a dropped ticket's, which is read before each call
that acts and after each poll.

The places are one value, `Unsent::Whole(places) | Taken`, and every write
goes through one private change method that takes them out and puts them back,
so a panic inside a change leaves them `Taken`. At Core's end
`Reducer::into_unsent_keys(self)` gives every held stroke and deferred
transition in order when `Whole`, nothing when `Taken`, and the records as
`Spent`, held until the process ends (`books/dev/src/reference/adr/0010-the-guardian.md`, "Decisions").

Passing a key also passes those ahead of it, which are paused jobs'; a job's end
does not. A job learns what became of its key from the call that sends it.
`Cx::send_key` fails only for a key that will never be sent, dropped by a desktop
switch (`UnsentKeys::switched_away`, which also counts the switch for the
hook's view). `Cx::send_caret_key`, which
sends a caret key whose effect the job waits for, also fails for one already
sent (`KeyEffect::KeySent`).

Each `Press` carries what the hook did to speech, a `KeySpeech`
(`Cancels`, `TogglesPause` or `Untouched`), which the shell has already
done, and whether the key is a modifier, the hook's own role, the Verbatim
modifier included. Every press that does something to speech reaches Core,
a swallowed one with no gesture resolved as `Refused::Passes`. For
`Cancels` the reducer queues `commands::Job::Cut` ahead of the press's own
job, as NVDA queues `cancelSpeech`, which stops say-all in its turn and
sends no cut. At a modifier's arrival `UnsentKeys` keeps whether say-all read
then, its carry, unless one is kept already; a key that is no modifier
takes it, NVDA's `lastModifierWasInSayAll`, so Control's own cut does not
leave Control and Down stamped outside say-all.

The keyboard hook asks Core two things as a key is pressed.
`Reducer::hook_view`, derived after every step and published by the shell
before the step's effects, says what the hook may hold
(`docs/design/protocol.md` change 5; [ADR 0003](../adr/0003-readers-tell-core-asks.md)): the foreground object's top-level
window; whether keys are held there, when its program was last opened
at an integrity level no higher than Core's own, kept while its outpost
ends and runs again, Core's own read at its
start, passed to `Reducer::new` and kept in the reducer's `Shared`, not in
Core's records, since only the view reads it; the focus's text, by
`features::focus_text`; no keyboard thread yet; and the desktop switches
counted by `UnsentKeys`. `None` until the foreground steps first write the
foreground object. `commands::resolve` says what the press comes to, which
`Input::Pressed` carries (section "Commands").

`hooked(core, key, command)` is what a key the hook decided comes to in
Core's inputs, made on Core's thread as the key is taken, against the
records stepped so far: its `Input::Pressed` when it reaches Core, its
gesture resolved by `command` (`commands::resolve` in the shell) or, with
none named, as passing for the Verbatim modifier swallowed alone and
`commands::unmapped(vk)` otherwise; then its `Input::Deferred`
transition, or its mask's two, the unknown key pressed and released.
Core's shell and the scenario replay both call it, so the two judge a key
by one rule.

`Cx::press(chord)` has the program sent a chord, as NVDA's `gesture.send()` of a
gesture it made: the job's own key first, if the hook still holds it, then the
chord as `Effect::Press`, ahead of every key held behind it. It fails with
`NeverSent` only when the job's key was dropped, as `Cx::send_key` does.

## Commands

A feature lists its commands in a `const` table of `Command`s, and
`features::COMMANDS` lists the tables in the order their commands are found.
A `Command` has a `CommandName`, one variant per feature holding its own
script's name; a `Scope`, which says where it applies and holds the function
that makes its job there; its gestures, written normalized; and `Flags`, NVDA's
script attributes: `resumeSayAllMode`, `speakOnDemand`, `bypassInputHelp`,
`allowInSleepMode` and whether it is safe on the lock screen.

`commands::resolve` runs in Core's thread as the key arrives, against the focus
committed then, so a control's command is bound at the press to the control it
matched. It walks NVDA's layers in NVDA's order: the
focus, each ancestor nearest first, the profiles' activation, then the global
commands. The document and the modules' layers come with browse mode and the
extension host. A `Scope::Focus(is, ..)` command applies only at the focus with
the behaviour `is`; a `Scope::FocusOrAncestor(is, ..)` one also at an ancestor
with it, as NVDA's `canPropagate`. At each layer the user's map is read first,
its entries for that layer in order, then the layer's own commands in source
order. An entry may bind the gesture to a command, unbind
it there, so resolution goes on to the next layer, or emulate a chord, which an
ancestor does not, as NVDA's emulation does not propagate. The user's map is
empty until the settings file holds one. A scope's function takes the press
and answers `None` when its control does not serve it, such as an edit field
whose node was never found; resolution goes on with a press of its own for
each command it tries, since a press names its command.

The found command then meets `may_run`, in NVDA's order: the lock screen
refuses all but the safe commands, sleep mode passes the key, and input help
describes it; then a modifier key's own gesture runs nothing. The lock state,
sleep mode and input help are not built yet, so the gate is open. What a press
comes to is a `Resolved`: `Runs(job)`, queued as a command, which owns the key
if the hook held it; or `Refused`, whose `Unbound` queues the machinery's
`commands::Job::Forget`, which forgets the last command, as NVDA's
`clearLastScript`, while `Passes` and `Described` queue nothing.

`Pressed` is the press bound to its command, held by the command's job. Only
the machinery makes one, and only it gives the `MayFlush` that
`Drain::Flush` takes (`Pressed::may_flush`), so only a command's job runs
the queue. It carries say-all's state at the press, a stamp: the carry the
unsent keys hold, else whether say-all's record reads at the press. From it
`Pressed::will_say_all_resume` says whether say-all goes on after the
command, so the command leaves it to speak.

`core.presses` is the press count, written only by the machinery: as a
command's entry starts, the same command within the `MultiPressTimeout`
setting, read then, counts once more, another starts again at 0, and a job
that is no command's, such as an emulation, forgets it, as does `Forget`.
`Core::press_count` is NVDA's `getLastScriptRepeatCount`, reading the
setting as it is asked. `Pressed::will_say_all_resume` takes the
`AllowSkimReadingInSayAll` setting, which the caret commands read as they ask.

The edit field's caret commands, in `features/editable_text.rs`, move by line,
character and word. Each job reads the caret and its line, sends its key and
waits for the caret to move, then, unless a command waits or say-all will go
on, speaks the unit at the caret, as NVDA's `EditableText` scripts do.

A command has three requests of its own beside the key's. `TakeFocus` gives a control the keyboard focus, a step of a batch
answered `()` or the step's failure, which the reader runs as UI Automation's
`SetFocus` or MSAA's `accSelect`. `Cx::press` sends a chord through the unsent
keys. `ShellWork::MovePointer` moves the mouse pointer, through
`Cx::blocking(Shell::move_pointer(..))`, only if it is inside a rectangle when
one is given, which the shell judges as it reads the pointer; it answers
`PointerMoved::Moved` or `Outside`, or fails with `WorkFailed`. Their tests
against Windows are owed (test coverage, "Open gaps").

## Settings

`machinery/settings.rs` holds the settings (`core.settings`). Each key is a
type declared once by `settings!`, with its value and NVDA's default;
`Profile` holds one optional value per key. `Core::setting::<S>()` reads a
key through the profile stack, newest first: the profile the user chose,
say-all's trigger's while say-all reads, then each application profile, the
focus's program first, then each ancestor's, nearest first, each name once;
then the base, which is the settings file's `ReaderSettings` passed to
`Reducer::new`; then the key's default. The stack is derived at each read
from those inputs and is held by no record. The profiles are held in the
order they were added, none removed, and each trigger names one by a key,
its place: one key per program name, one for say-all and one for the
user's choice, so each trigger enters one profile at most by its type, and
the stack and a write to its top reach a profile by its key, never by a
name looked up again. A feature reads a setting where it uses it and never
keeps it.

A program's name is an `AppName`: `Read` with its executable's name
lower-cased, or `NotRead` for one Windows lets no one open, an empty name,
or a window Core made from a tell's facts, which enters no trigger. The
reader that names a window reads its program's key and name together, and
the focus commit copies each entry's name from its answer's window's
`program`, the process Windows names as the window's owner, which for a
console window is its client, such as `cmd`, as NVDA names it, and not the
console host that serves it; a reader and its requests go by the serving
process. A fixture commit names no program. So the committed ancestry names
the programs in force, and a profile stays in force after its process exits,
until the next commit. Two processes under one name share its profile; a
process id used again is named by the answer that read it.

While the committed focus is in Verbatim's own program (`verbatim`, the
executable `verbatim-app` builds), the hold keeps the application names, and
whether say-all read, of the last ancestry outside it; leaving returns the
stack to the ancestry. A first focus inside it, with none before outside,
holds nothing. Only the commit writes the hold.

`Cx::set_setting::<S>(value, &Pressed)` writes into the stack's newest
layer, or the base when none is in force, and writes nothing when the stack
already gives the value, so no profile takes a copy of a lower layer's.
`Shared::tell_stack` is the one path that tells the speech reducer the
stack: it derives the stack and, when it differs from the one last told
(the reducer's `told_stack`, Core's starting stack until it changes), emits
`Effect::Profiles`. It runs at the end of every acting
`Cx::with`, the door for every job's commit, cut, setting and say-all
change, and before each `Say`, so speech is always spoken under the stack
in force. No profile is loaded from
the settings file yet; tests add them with `Core::add_profile` and choose
one with `Core::choose_profile`.

## Tests

The rig, `src/tests/rig.rs`, stands in for the shell and for every peer, each test naming
every step. The probe's entry `probe::scripted`, last in each list under
`cfg(test)`, runs a test's script, so a test drives a list's handlers without
a list of its own. A built feature's job is driven whole, as `tests/caret.rs`
drives the caret job through each way it ends. The focus record is compared
whole: `Focus::ancestry_fields` gives every field of each ancestry entry,
and the tests compare those with the last focus accepted. The rig keeps each
peer's side of the protocol in `verbatim-model`'s `fixtures::Side`, so a
batch naming an id the peer has released fails whichever test sent it.

The rig fails a test at its end on anything it did not check: a decision
Core logged that the test never took with `Rig::decided`, an outpost's
ending never taken with `Rig::ended`, a defect the test expected that never
came, and a message the side refused, or let through, against whether the
test called `Rig::late`. A test starts from `Rig::with` or
`Rig::listening_with`, with the outposts it names up. Its inputs are built
once each beside the rig: a tell (`element`, `focus_tell`), a process run
(`run`), a control read in its property set (`control_of`, `has`, which fail
on a value the set does not read), a walk's answer (`walk`) and a batch's
step answers (`answered`). A test of a job that runs after a focus starts
from `Rig::focus_app`, a committed focus without the focus job's reads; a test
of the focus job itself starts from `first` or `gains`.

The rig addresses an application's outpost by `AppOutpost`, an outpost with
a program by its program's run, public under the `sim` feature so that a
doctest shows its misuse does not compile. What only such an outpost takes or
writes is addressed by it alone: bringing it up (`Rig::up`), a window of its
application to ask about (`at`), and an event of a follow
(`Rig::followed`, through `AppOutpost::follow_event`, which names the
generation serving it now). A test's follow sent by the listener or by an
outpost with no program therefore does not compile. What the listener takes
too, such as an answer, takes any `Peer`. A message from an ended generation
or of the wrong pair is stepped as a raw `Input` by the tests of Core's
refusal of it.

`tests/control.rs` holds the harness's rules: a round asks each reader up
and no outpost with no program, and answers once each has answered; a
waiter waits for its numbered key; a request sent, or an outpost brought
up, during a round makes a later round answer; a waiter arriving
mid-round is answered by a later round; a barrier given up answers
`NotIdle` naming its reader, with every field exact; a reader's end
mid-round answers its barrier; a child starting, an utterance not ended,
a feature's due, a job in the queue and a held key each keep idle back,
and a watch or a ping does not; a waiter's due answers with what was
outstanding; a dropped reducer answers every waiter abandoned; a quit
closes every child, closes one launching at its launch, releases the
keys held before it exits, and exits once after the last; the focus
report reads the committed focus; and the tree dump walks the focus's
top-level window through its program's outpost, gives each ending its
exact answer, and leaves its ids in no later held view.
`machinery/keys.rs`'s test holds the exit of the unsent keys.

The doctests in `lib.rs` keep their tickets in the probe's record, so the
crate is its own dev-dependency with the `sim` feature, and
`cargo test -p verbatim-core-rewrite --doc` builds the probe on its own.

## Values carried across a wait

Under the `sim` feature the reducer keeps each read a job makes
(`machinery/reads.rs`), with its place in the code. As the job goes on after a
wait, each read is made again against Core's records. One that now finds
something else, and that the job does not make again itself before it acts, is
the defect `Defect::Carried`. `Cx::read` and `Cx::read_for` take a function that
can run twice for this reason.

A read is made again by one with the same function and, for `Cx::read_for`, the
same argument. Each closure is a function of its own, so a job that reads a fact
in two places names the function in both, as in `cx.read(Core::now)`.

`Cx::is` and `Cx::still` are such reads, keyed by their call and the kept
value, so a job that acts on the answer after a wait without asking again is
logged. A read whose answer is an `AsOf` finds the same text before and after
a wait, since its `Debug` names no generation, so keeping one is never logged;
the ancestry entry's reads through an `AsOf<Focus, Place>` (`presented_at`,
`behaviours_at` and `reported_at`, `machinery/what/run.rs`) answer `None`
once another commit is made, so a job that acts on what they found before a
commit is logged.

`Cx::decide` reads as `Cx::read_for` does, for a decision a job makes at its
first turn, such as the MSAA focus job's judgement of its window's API, which
rule 4 of the design's "Core's queue and its async rules" governs.

`Reducer::disturbing` has each flush also run a job that
changes the records a paused job may have read
(`features::disturbances`), so a value carried across it is found in every
run. A feature whose record a job may read adds its own job there.
