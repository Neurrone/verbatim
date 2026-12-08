# verbatim-reader-rules-rewrite

What the rewrite's listener and outposts share, with no Windows call in it.
It is built beside [verbatim-reader-rules](verbatim-reader-rules.md), whose
name it takes when that one is deleted (Claude, 2026-12-04). The rules and
their reasons are in
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md),
"Reader reducers and workers", and the messages are ADR 0003's.

A reader is a pure reducer and workers, which make calls.
The reducer answers `step(input, now)` with effects, gives each worker one job
at a time, and is stepped with what the job gave.

## The parts of a reducer

`Reader` holds what both roots are made of, and `Reader::finish` ends each
step: it sends what there is room for, releases what is let go, and gives
each idle worker its next job.

- `Crew` is the workers, and the one owner of where a batch at a worker is:
  waiting, running, or withdrawn while it ran. A slot keeps its jobs in order
  when its worker is replaced, and a worker's id is never used twice (Claude,
  2026-12-04). A job for a slot that has ended gets a worker of its own, since
  an object is let go only on a worker. A foreground stop of a running batch
  abandons its worker (`Effect::Abandon`), which is given no job again: a
  job names its worker as a `Posted`, which only the crew makes, from a post
  an abandoned worker has left. Its shell refuses its further calls (`CallError::Refused`, which every step
  takes as a failure, never as a missing value). An abandoned worker's late
  answer is logged and the worker ended.
- `Ids` is the objects Core has references to. A worker keeps the objects its
  steps read, each by an id of its own; abandoning it loses them. An
  event's element is kept by the reducer and lent to whichever worker reads it,
  so no worker's end loses it (Claude, 2026-12-04). It is kept as a `Lent`,
  its element with one of two windows: a checked event's
  `CheckedElement::Placed`, with the window the check that found the
  element found it in, or `Lent::of_kept`, with the window of a `KeptNode`,
  the node whose follow heard the event as `Ids::kept_node` gives it. No
  other window can be given a `Lent`. Keeping it gives a
  `Kept<E>`, which holds the element and its minted id; only sending the
  message that tells it (`Reader::send_kept`) records it among the ids, so
  no element is kept for a message not sent. A `Kept` dropped untold
  drops its element in transit, which strays like any other: a defect its
  platform reports (the world counts it and fails the step), with the
  element released on the registration thread and its id never held. An object is released
  when a held view leaves it out and nothing waits to bring it.
- `outbox` sends messages in order, 64 at most beyond what Core has stepped.
  While messages wait, a newer event replaces an older one it merges with, by
  the model's table (`Tell::merge_key`), and goes to the back.

## Steps

`Run` is one batch on its way: the steps' outcomes so far, and the objects
kept for it. As it finishes, those its answer does not name are released. A worker's `Segment` runs the steps that read an application, and
hands the run back at the one step the reducer answers, `WaitForCaret`. It also
hands it back before a step that acts on the application, so that a `Cancel`
is seen before the act. A follow's `Open` job finds what it registers on
(`execute::open`). No worker registers: a reducer asks the process's registration
thread with an effect, its own kind's (`Effect::Own`): the listener's
desktop registration, once at its start, or an outpost's follow and its
elements (`registration::Following`) and, by a follow's number, its end.
`ReleaseOnRegistration`, shared by both, releases elements no worker keeps.
Each registration is answered once, with the reader's own kind of answer
(`Role::Answer`) (`docs/design/protocol.md`, change 10). The bench makes them
in order, on its own queue beside the jobs (`Bench::register`).

What only one reader does is typed by its role, the message type it writes
Core (`role::Role`, for `FromListener` and `FromOutpost`): a worker's job of
its own (`Job::Own`), its outcome (`Outcome::Own`) and what it asks the
process (`Effect::Own`). The listener's own job is an event's check; the
outpost's, a look for a caret key's effect and a follow's opening. So no
reducer is handed another reader's outcome or answer, and none has an arm for
one. An act past its
request's `deadline` fails with the steps after it. A step is `Skipped` only for its
condition, so one that names the answer of a step not run is "not there".
A step the reducer answers takes no condition but `WaitForCaret`'s, which tests
an earlier step alone (`Run::unless`). A kept id whose check finds its object
gone is "not there". `by_id` would fail the step on a check that failed or
was refused, as it learnt nothing, but no check can end that way yet: a
window's place is read only through calls that answer "not there"
(`Platform::window` and the ancestor reads give `Option`). This is the
protocol design's sequence 12, built ahead of a check that can refuse, and
so untested.

`Segment::look` is one look for a caret key's effect.

Each of the seven text steps (`Caret`, `ReadText`, `ReadRange`, `Select`,
`Visible`, `Move`, `ComparePoints`) reads what it needs into a `Raw`, the
platform's ranges and the values read of them, and one assembly makes its
answer from it, keeping its points in the arena. Calls fill the `Raw` on the
call path; a remote program fills the same `Raw` through the segment's seam:
`import` finds by calls a subject the program names from outside, and
`import_point` a point in its text; `run_calls` answers by calls the steps up
to and through a place, and `by_calls` all of them; `take_program_reads`
parses a program's `Raw`s once against the steps it ran (`ProgramReads`): they
must start at the segment's next step, be one for each step through the last
the program took, fewer only when it stopped early, and each of its step's
kind. Reads that do not parse answer no step (`Misread`); those that do are
answered by the same assembly. `take_program_reads` checks neither a step's condition nor
an act's due, as the call path does, so the program path checks both before it
runs a step: `batch` gives the segment's batch, whose steps from `place` on are
its own, and `may_act` whether an act's due has not passed. `read_by_calls`
reads the next step by calls and answers nothing, for the remote-program
contract suite to compare with a program's read. What a program reads is made
into a `Raw` by the text adapter's own rules, which `execute` exports:
`Unit::read` and `Unit::at_offset` for a unit, `range_text` for a range's
text, `char_count` for the characters before a point, `reads_ahead` for when
reading ahead stops, and `text_range_unit` for the units UI Automation has.

Every read gives a new id. `IsOneOf` and an ancestor walk's end compare objects by NVDA's equality
(`Finder::same`).

A window subject read through MSAA names the window's client object, which
is not fetched until a step needs it (`Reached::Window`, kept as
`Held::Window`).
- **`Read` and `Test`** read a set of the window's own facts with no MSAA
  object (`values::Source::Window`, a `values::WindowSet`), as NVDA's
  `isUIAWindow` probes the handle alone. Those facts are its window,
  process, class, visibility and provider probe; the probe still sends the
  window a message. The object's address, part of every node's identity, is
  the ids the window names it at, so it needs no object. An empty set needs
  none either.
- **Other steps** fetch the object through `Finder::client`, the one fetch,
  which first checks that the window is still the one named, as Windows
  gives a destroyed window's handle to a new one. A failed fetch is the
  call's own error, except where a kept window object is compared: in
  `IsOneOf` and at a walk's end a gone one is "not that one", as a
  released node is. A walk fetches its `until` once, before it starts.

`Finder::parent` is every parent step, NVDA's `parent` with
`correctAPIForRelation`: from an element, the API changes only where the
parent is its own window's root and that window is not the element's; from
an MSAA object, a window's own object goes up by window and any other by
`accParent`, its API changed where its window differs. A window's API is
chosen in NVDA's order (`Finder::api`): a hung window is plain; then its
class; then a verdict the step carries; then a probe, which the walk returns
in its `Ancestry` for Core to write. Through MSAA the window's object is its
client at `(window, OBJID_CLIENT, 0)`. The program's focus
(`Finder::focus`) is UI Automation's focused element, with no choice of
API: only a UI Automation focus job asks for it, once Core has judged the
focus's window by its own verdict. A focus event's redirect to a list's
focused child makes that child of the list's own object, with no call, as
NVDA does. A run that reads owners, the
listener's, stops at the first MSAA window with `WalkEnd::Msaa`, since the
program's outpost completes the walk.

`EventCheck` is the calls NVDA's handler makes as an event is delivered, in
its order. `Crew::check` replaces a waiting check that the new event merges
with, so a flood costs no calls. The elements of earlier events it compares with
are looked up as a worker takes it (`Crew::dispatch`).

`Front` is what is in front as a callback reads it, each window `None` where
Windows names none. `Front::judge` says by it whether a window is in front or
under the window that is, with no call; no window stands to a missing one.

`Heard` is what a callback posts, built by one builder for the product's
callbacks and the replay alike: `uia_heard` from a UI Automation event's sender,
cached as `uia_cache` asks, and its changed property; `win_heard` from a
`WinEvent`'s ids and thread; each stamps the event's process, what Windows says
of it, the time and a hung window's facts. An outpost's follow judges its
events by the followed element's nearest window, which the worker read as it
opened the follow (`run::FollowedElement`) and which reaches the registration
with the element: a follow hears only its element's own events, so its callback
makes no call into the application to find the window. Each side keeps only how
it finds the kind and the sender.

## The platform

`Platform` is the calls themselves, as UI Automation, MSAA and the window
functions make them. Workers hold elements; a reducer holds an `UnopenedElement`, which
only a worker can open, so a reducer can make no call. An `UnopenedElement` leaves only
by `open`, on the thread that makes its calls, a worker's or the
registration thread's, which takes the thread's proof that it may block,
the platform's `MayBlock` (an `Opens` of its elements): a `Worker` is made
with one, and the Windows platform's is `verbatim_win32::threads::MayBlock`,
which only such a thread has, so a reducer or a callback cannot open one. The
world's `WorldMayBlock` opens only the world's elements. One dropped on its way strays (`Platform::stray`):
the Windows platform logs a defect and has the registration thread release
the element, never the dropping thread; the world's counts it, and a reducer's
step and the bench's workers and registration thread fail a test that
dropped one (`world::unstrayed`).

With the feature `world`, `WorldPlatform` answers the same calls from
[verbatim-world](verbatim-world.md), and `Bench` runs a reducer's workers for a
test, lists every effect, and counts the new connections its platforms make
(`Bench::connections`, calls of `window_element`). Every way a test takes
effects must be used and drops none: `Bench::did` hands it all of them;
`Bench::sent` the messages, failing on any other effect; `Bench::result` a
batch's answer, failing on any other effect or a second answer; and
`Bench::sent_and` and `Bench::result_and` the same with every other effect
for the test to assert. `Bench::untaken` names the effects not yet taken,
which each rig's end checks is none. `tests/conformance.rs` holds `WorldPlatform` to a
recorded world. An element of the world released while its reducer steps
(`world::stepping`) panics, as does a recorded process neither refused nor
given its creation time (`world::program`), a broken record.

## Limits

- The steps outside the prototype's slice answer `Refused(Unsupported)`, and
  an MSAA object's text `NoText`. Each is marked `TODO(port)`.
- A character is the provider's own, not a grapheme cluster.
