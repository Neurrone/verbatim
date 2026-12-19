# verbatim-reader-rules-rewrite

What the rewrite's listener and outposts share, with no Windows call in it.
It is built beside verbatim-reader-rules, whose
name it takes when that one is deleted (Claude, 2026-12-04). The rules and
their reasons are in
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md),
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
  an object is let go only on a worker; that slot, like one its reader
  closes, is closing: it ends once idle with no job waiting. Closing is how
  long a slot lasts and its stage what its worker does now, so every pair of
  the two is valid. A foreground stop of a running batch
  abandons its worker (`Effect::Abandon`), which is given no job again: a
  job names its worker as a `Posted`, which only the crew makes, from a post
  an abandoned worker has left. Its shell refuses its further calls
  (`CallError::Refused`), which stops the run where it is: no step answers
  the refusal, and the worker's outcome is `Outcome::Abandoned`. The crew
  drops an abandoned worker's, and takes a live worker's as a defect that
  fails the run's remaining steps, so the roles see only
  `worker::Completed`, which has no abandoned variant.
- `Ids` is the objects Core has references to. A worker keeps the objects its
  steps read, each by an id of its own; abandoning it loses them. An
  event's element is kept by the reducer and lent to whichever worker reads it,
  so no worker's end loses it (Claude, 2026-12-04). It is kept as a `Lent`,
  its element with one of two windows: a checked event's
  `CheckedElement::Placed`, with the window the check that found the
  element found it in, or `Lent::of_kept`, with the window of a `KeptNode`,
  the node whose follow heard the event as `Ids::kept_node` gives it. No
  other window can be given a `Lent`. `Ids::keep` takes the runtime id by
  which a later focus event's repeat test asks the element, or `None` for one
  that test never asks: an outpost's, and the listener's of another event
  than a focus, or whose own check answered that it has no keyboard focus. Keeping it gives a
  `Kept<E>`, which holds the element and its minted id; only sending the
  message that tells it (`Reader::send_kept`) records it among the ids, so
  no element is kept for a message not sent. A `Kept` dropped untold
  drops its element in transit, which strays like any other: a defect its
  platform reports (a test's counts it and fails the step), with the
  element released on the registration thread and its id never held. An object is released
  when a held view leaves it out and nothing waits to bring it.
- `outbox` sends messages in order, 64 at most beyond what Core has stepped.
  While messages wait, a newer event replaces an older one it merges with, by
  the kinds' table (`ReaderOutpostTell::merge_key`), and goes to the back.

## Steps

`Run` is one batch on its way: the steps' outcomes so far, and the objects
kept for it. As it finishes, those its answer does not name are released. A worker's `Segment` runs the steps that read an application, and
hands the run back before a step that acts on the application, so that a `Cancel`
is seen before the act. A follow's `Open` job finds what it registers on
(`execute::open`). No worker registers: a reducer asks the process's registration
thread with an effect, its own kind's (`Effect::Own`): the listener's
desktop registration, once at its start, or an outpost's follow and its
elements (`registration::Following`) and, by a follow's number, its end.
`ReleaseOnRegistration`, shared by both, releases elements no worker keeps.
Each registration is answered once, with the reader's own kind of answer
(`Role::Answer`) (`docs/design/protocol.md`, change 10). What a registration
calls, and where each handler's events go, are shared by the shell and the
replay (`registration`): `Registrar` makes the listener's desktop
registration (the focus handler on the root, then one group of the global
events over the desktop's subtree) and each followed element's group
(`follow_parts`, by `FollowGroup`), each handler with a cache request shared
by the parts asking the same ids, through `UiaEventApi`; a follow stops at
its first element that fails, keeping those before until its end, and a
failed desktop group removes its focus handler. Each handler carries its
`Route`, the desktop's or a follow's number and window, and
`registration::heard` routes each invocation to what the root takes
(`Heard`, or a follow's `FollowHeard`). Each event Windows delivers takes the
next id of the reader's `EventTraces`, first thing in its sink, which
`registration::heard` and `hooked_tell` are given. The bench makes them in order, one
per turn of the registration thread (`Bench::register`), and a reducer test
answers each from the rig's desk (`rig::Desk::asked`).

What only one reader does is typed by its role, the message type it writes
Core (`role::Role`, for `FromListener` and `FromOutpost`): a worker's job of
its own (`Job::Own`), its outcome (`Outcome::Own`) and what it asks the
process (`Effect::Own`). The listener's own job is an event's check; the
outpost's, a look for a caret key's effect and a follow's opening. So no
reducer is handed another reader's outcome or answer, and none has an arm for
one. An act past its
request's `deadline` fails with the steps after it. A step is `Skipped` only for its
condition, so one that names the answer of a step not run is "not there".
A kept id whose check finds its object
gone is "not there". `by_id` would fail the step on a check that failed or
was refused, as it learnt nothing, but no check can end that way yet: a
window's place is read only through calls that answer "not there"
(`Platform::window` and the ancestor reads give `Option`). This is the
protocol design's sequence 12, built ahead of a check that can refuse, and
so untested.

`Segment::look` is one look for a caret key's effect.

Each of the seven text steps (`Caret`, `ReadText`, `ReadRange`, `Select`,
`Visible`, `Move`, `ComparePoints`) reads what it needs into a `Raw`, the
source's points and selections and the values read of them, and one
assembly makes its answer from it, keeping its points in the arena; a
`Places` type says how a source's points are kept (`UiaPlaces`: ranges as
`Held::Point` and `Held::Selection`; `EditPlaces`: UTF-16 offsets as
`Held::EditPoint` and `EM_GETSEL`'s pair as `Held::EditSelection`). A text
step's subject is an element or, for the edit source below, a plain MSAA
object. The arena holds objects
(`HeldObject`) apart from text points and selections, and each of its reads
asks one kind: an id it holds as another kind is `NotHeld::WrongKind`, a
defect answered as one, apart from an id released. A node's reference is
sent under its object's API (`arena::reference`): an element a `Uia` node, an
MSAA object an `Msaa` node, `Ia2` when it answered `IAccessible2`, a window's
own object not yet fetched a plain `Msaa` one, and a plain window a `Window`
node; a node named by a reference of another API (`Arena::node`) is
`WrongKind`. Calls fill the `Raw` on the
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

A plain subject (`Subject::<CoreRef<PlainWindow>>::plain`) reads a window as NVDA's plain `Window`,
with calls to Windows that send it no message (`Platform::plain`,
`PlainRead`), kept as `Held::Plain`: its name is the window's text, its role
the window's, its states from its style, and its window's
`NodeWindow::process` is `ServedBy::Plain`; its walk goes up by
`GetAncestor(GA_PARENT)` alone; a step that needs an element is refused
`Unsupported`. The place of a window (`place`) marks the desktop window plain
whatever reads it, so a walk stops at it.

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
  released node is. A walk fetches the nodes it stops before once, before it
  starts.

An MSAA object (`platform::MsaaObject`) is plain, at a child id
(`ChildId`, `Own` or a non-zero `Child`), or IAccessible2, which is always
the object itself (`MsaaKind`). `Platform::msaa_object` is its one
constructor from a call's answer: it asks `ia2_of` only of an object at its
own child id, as NVDA's `normalizeIAccessible` does (#2558), and takes a
failed, refused or missed ask, or a null answer, as a plain object. NVDA
asks the same of every object it makes, so the reader's added call is one
per MSAA object made at its own child id.

`Finder::above` is every step up, NVDA's `parent` with
`correctAPIForRelation`, or, by `UpBy::Container`, its `container`: from an element, the API changes only where the
parent is its own window's root and that window is not the element's; from
an MSAA object, a simple child goes to its object at child 0 with no call,
a window's own object and one whose `accParent` gives none go up by window,
and any other by `accParent`, its API changed where its window differs. A
UI Automation child or sibling that is its own window's root changes API
as a parent does. By container, a window's own MSAA object first looks for the
group box it is in (`node/group_box.rs`, NVDA's `findGroupboxObject`): the
siblings before it are read by calls to Windows alone, and only a visible
button whose style may be a group box's costs calls into the application,
four each, with one for the window's own place. One that is hung is asked
nothing, and the search ends with none. A program's focus
(`Finder::focus`) is UI Automation's focused element, with no choice of
API: only a UI Automation focus job asks for it, once Core has judged the
focus's window by its own verdict. A focus event's redirect to a list's
focused child makes that child of the list's own object, with no call, as
NVDA does. A run that reads owners, the
listener's, stops at the first MSAA window with `ReaderCrossingWalkEnd::Msaa`, since the
program's outpost completes the walk.

Each of these choices is a pure function of its facts in `node.rs` and
`node/choice.rs`, which
the finder calls inline on the worker's thread with the facts it reads by
local calls, so the executor stays a loop of calls and decisions:

- `api_of` chooses a window's API in NVDA's order: a hung window is plain;
  then its class (`backend_by_class`); then a verdict the step carries; and
  with neither, a probe, which the finder makes and the walk returns in its
  `Ancestry` for Core to write; a probe refused or of a window gone fails
  the step. `probed` reads the probe's answer, and
  `provider_used` says which classes' providers NVDA uses. A console's
  provider is used only when its text area shows one visible range whose
  font name is a string, NVDA's formatted console (`console_formatted`);
  the listener, which makes no connection to an application, counts a
  console's provider unchecked.
- A text read is cut at its limit at the start of the grapheme cluster the
  limit falls in, so a cut never ends inside what a user hears as one
  character.
- `into_window` says what a step into a window reaches: the object it reached
  when that is in the window's API, else the window's own element or its
  client at `(window, OBJID_CLIENT, 0)`, a hung window read plain, and the
  listener's walk stopping at an MSAA window.
- `names_a_list` and `redirected` are the list redirect: whether a focus
  event may be about a list's focused child, its role read only at child 0,
  and which child its `accFocus` names.
- `walk_step` and `after_failed_parent` are a walk up's
  next step: take the node above, or end at the top, the desktop, its
  process's edge, a hung window or an MSAA window, or go on from
  the window above when a parent cannot be read.

Each is unit-tested in `node/decision_tests.rs` against NVDA's pinned
source.

The walk kinds (`execute/walks.rs`) run over the finder. Each node is
reached, then read into a `Record` (`execute/record.rs`), which holds each
property read of it once, then tested against the walk's matchers from that
record. A `PathFrom` reads only the node it ends at, and says which of its
relations gave none. An `Ancestors` ends before a node Core named, at one its
matcher holds of, after its most, or where the tree or the process does. A
`Subtree` keeps its own state, the open levels and the objects reached
(`SubtreeWalk`): it pauses between two relation steps, after a node its pause
holds of or at its budget, and is then kept in the arena (`Held::Walk`) under
the id it answers, which a `Resume` takes out, so a walk is resumed once. It
stops whole, what it read answered, at an object it has reached or past 100
levels (`docs/design/security-model.md`, U2). A relation that fails or whose
object is gone gives no node, as NVDA's getter gives none, and a child that
cannot be read is left out; a timed out call fails the step.

`EventCheck` is the calls NVDA's handler makes as an event is delivered, in
its order. `Crew::check` replaces a waiting check that the new event merges
with, so a flood costs no calls. The elements of earlier events it compares with
are looked up as a worker takes it (`Crew::dispatch`).

`Front` is what is in front as a callback reads it, each window `None` where
Windows names none. `Front::judge` says by it whether a window is in front or
under the window that is, with no call; no window stands to a missing one.

`Heard` is what a callback posts, built by one builder for the product's
callbacks and the replay alike, over `CallbackApis`, which has no call into an
application: `uia_heard` from a UI Automation event's sender,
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
the element, never the dropping thread; a test's platform counts it, and a
reducer's step and a test's workers and registration thread fail a test that
dropped one (`rig::unstrayed`). An element released while a reducer steps
(`rig::stepping`) fails it too.

`platform::CallbackApis` is the APIs a UI Automation handler's code takes:
`UiaCacheApi`, `WindowsApi`, `ProcessApi` and `ClockApi`, with what its sender's
`UnopenedElement` needs on its way (`stray`, `blocking`). `Apis`, what a
`Platform` is made over, is `CallbackApis` and the rest, with `MayBlock`, so a
rule written over the first runs on both.

The platform holds its APIs behind its gate (`verbatim_windows_calls::api::Gated`).
UI Automation's and MSAA's calls are the gate's own methods, so none is made
around it. Each call's declaration says what it counts as (a UI Automation
call, one that also connects to a window, an MSAA call or a window
message), or that it is made in this process and counts as nothing. Before
each counted call the gate asks the thread's charge (`LinkApi::abandoned`):
a worker's lease, which the root drops at its abandonment; nothing, for the
registration thread; or a refusal of every call, for the hook thread. A
refused call is not made, and the gate refuses every later one without
asking again. Recording writes a `refused` line only where the gate
refuses, and the replay's gate answers "abandoned" exactly where its turn
holds one before its next call. The gate counts each call it lets through,
and the worker takes the count around each job (`Platform::take_counts`),
so a replayed worker counts as the live one did.

A call answers `Call<T>`, whose error is
[verbatim-windows-calls](verbatim-windows-calls.md)' `CallError`, the same
one the wrapper crates answer, decoded once by the platform from the code
the API gave:
`Gone`, `Failed(AppFailure)`, `Refused` (its gate refused it), `Defect`,
or `Missed`, a replay's call the recording does not answer, which no live
call can give since only `Replayed` makes a `Missed`. A composed read with
no `CallError` returns `platform::Read<T>`, whose error is that `Missed`,
and the code taking it passes it on into its own miss variant
(`NotHeard::Missed`, `Unread::Missed`, `Stopped::Missed` and the like); where
a failure becomes a message it is sent as a defect, since a replay's judge
has already failed it. An `E_ABORT` a call answers is the application's own failure,
since the gate refuses before a call. No code here reads an `HRESULT`. The maker logs nothing but a
defect; the code that takes the failure logs it once: `CallError::log_taken`
where a step or a read takes it, and `CallError::into_message` where a
callback or an event's check sends it as a `NoAnswer`, which logs a refusal
there as a defect, since only a worker's gate refuses. A read's property
whose call failed is sent as `Err(kind)`; a gone object, a refusal or a
defect fails the whole read (`values::answers`).
A window message's failure is the window's end only when `IsWindow` then
says the window is gone, and the application's failure otherwise, for the
integer messages (`Platform::message`) and an edit control's sends with a
buffer alike. An edit control's answers are parsed once, where they are
read (`platform::composed::edit`), into types that name each miss, so none
reads as 0: the line holding an offset is a count, read from the
answer's low 32 bits as the other integer answers are, a negative one
`Unreadable`, a line's start a `LineStart` (`NoSuchLine` for -1, read
from the answer's low 32 bits, since Common Controls version 6's control
zero-extends it), a line count a `LineCount` (`NoLines` for 0 or less), a
length that does not fit a `u32` is `Unreadable`, and a window's text is
cut at its first NUL, as NVDA's buffer's `value` cuts it. Uniscribe's
failure is no span (`Platform::character_breaks`), which NVDA answers by its own
segmentation; a replay's miss of it fails the read.

The edit source (`edit`, with its steps in `execute::edit_text`) answers the
text of a plain MSAA object that is its `Edit` window's client object at
child 0, by the class the node was read with and no call, as NVDA's
`EditTextInfo` reads a version 0 control: the line by NVDA's line rule over
`EM_LINEFROMCHAR`, `EM_LINEINDEX` and `EM_LINELENGTH` (`_getLineOffsets`),
a paragraph as the line, a character by Uniscribe and a word by
`verbatim-text`'s segmentation over the line, with NVDA's span around its
word stops (`docs/parity/text.md`, "Words are segmented by Unicode's
rules"), with `OffsetsTextInfo`'s fallbacks (`edit::offsets`, its helpers over code
points), the caret as `EM_GETSEL`'s start, and the document as 0 to
`WM_GETTEXTLENGTH`. A line's text is read by itself, by `EM_GETLINE`, and a
slice inside it is taken from that read; any other slice is of the whole
text. A segment's steps, which end before any step that acts, read the
object's states and the whole text at most once (`EditRead`, held by the
`Segment`), a protected object's text being stars of its length with no
`WM_GETTEXT` or `EM_GETLINE`. Its points are UTF-16 offsets the reader holds,
so `ComparePoints`, a condition's comparison and a baseline's end send
nothing. It answers `Move`, `Select`, sentences and the product phase's
steps `Unsupported`, and never runs in a remote program.

How each API reads each
property of the model's table is `api_reads`: an exhaustive `const fn`
per API (`uia`, `msaa`, `ia2`) giving UI Automation's read (`UiaRead`: a
`CachedId`, a property its cache answers, whose ids and `UiaConversion`
`api_reads::cached` gives, or one of the four reads that can call into the
application), MSAA's call on the object or `WindowRead` of its
window, or none, with a check made as the crate compiles that each gives a
read exactly where the table's `apis` say that API reads the property, of
the property's kind; a read asked of an API with none is a logged defect,
since the protocol's typed sets name only properties their API reads.
`event_source::source` gives, by an exhaustive match, the interface event
each of the protocol's kinds comes from: a `WinEvent` constant, a UI
Automation event id, or a property's id for a property change, which
`registration` registers. The values carry NVDA's
class rules where they change what is read: an MSAA name or value of white
space alone is none; an edit inside a named combo box has no name; the
client object at child 0 of a standard edit window whose style word
(`WindowFacts::style`, a `Style`) has `ES_MULTILINE` is multi-line; a tree
view's item is a tree item with no value and an outline item's whole-number
value is dropped; a list view's item has its child id of the list's item
count as its place, and a tree view's item its `accValue` as its level and
its siblings counted by message as its place, read once per read of the
object; a UI Automation combo box or looping selector with no
`Value` pattern has its first selected element's name; a progress bar's
value is its range as a percentage, rounded half to even; and a toggle
button's indeterminate state is half pressed. A text step on an element
with no text pattern is refused `NoText`: the pattern reads give `Option`.
`platform::cached` answers only from the element's cache, which its request
filled, with no call into the application, so its failure, a property the
request did not hold, is a defect. A worker reads a runtime id by a call of
its own, `Platform::runtime_id`, whose failure or gone element is taken as
no identity; an event's handler reads its sender's from the cache
(`values::cached_runtime_id`), and a sender with none is not heard.
`values::uia_values` reads an element's values in two parts: `Cached`, over
`CallbackApis`, holds every conversion of cached values, and `Uia`, over
`Apis`, the reads that call, with the role rule that asks the element's
parent, whose role it hands `Cached`. Where a failure is taken as none, `platform::or_none`
logs it once. An event whose sender's cache cannot be read, its element gone
or the read a defect, is not heard (`event::NotHeard`), its payload's read
included; a checked event's parent read that fails is sent as no parent,
logged, since a checked event is always told.

The executor's calls are tested over `scripted::Scripted`, a platform whose
every call a test scripts in order with its answer: a call not scripted,
another than the one scripted next, or scripted and never made, fails the
test, and an element's cached values are answered from the test's table,
as a cache read is no call into the application, a value not in it failing
the test; `scripted.rs`'s own tests show each failure
(`execute/calls_tests.rs`). What the steps answer over it, the
focus and its ancestors, text and terminal reads, MSAA objects, acts past
their due, conditions, follows and references, is in
`execute/steps_tests.rs` and the files under `execute/steps_tests/`, one per walk kind among them; a step's condition (`run::lets_run`) and how a
look for a key's effect ends its wait (`execute/look.rs`, `looked`) are
pure decisions tested by their facts.

With the feature `rig`, `rig` is a test's side of a reader's root with no
world, for the outpost's and listener's reducer tests: `rig::Element`, a
named element whose every copy counts its release; `rig::unopened`, one on
its way to a root; and `rig::Desk`, which takes a root's effects as `Did`s
for the test to assert, holds each job and each ask of the process for the
test to answer with the message a worker or the registration thread would
send, and fails the test at its end on an effect never taken.
`Run::answer_kept` answers a run's next step as a worker would,
`Run::read_owner` notes an owner a worker read, refusing a run that reads
none, and
`Lent::placed` makes a check's placed element.

`shell` is a reader's shell's neutral half, which the live shell and the
replay both run: a `Root` (what a reader's root takes: Core's frames, by
`decode`, and `ShellInput`s), and the main thread's turn over a `Link`,
the shell's pipes, workers, own threads and clock, each method making one
thing and deciding nothing. `serve` makes the root's start effects, then
for each wait (`Waits::wait`) runs `woken`: a due, the items other threads
posted, each taken just before it is stepped (`Link::take`, live the
`take` line), or a pipe's completion. `step` and `message` step `Due`
first once the root's due has passed by the link's clock, and `make`
makes each effect in order through the link, an effect that ends the
reader keeping the rest unmade in `Left`. Each stops with a `Stopped`:
the reader's `Ending`, whose exit code `exit_code` gives, or
`Stopped::PipeClosed`, a write that failed because Core closed its pipe
(std's `BrokenPipe`, which Windows' "The pipe is being closed" and broken
pipe both are). That decides nothing: Core closes its pipe as it quits or
replaces the reader, so a write can meet the close before the read meets
the end. `serve` then steps nothing more, keeping posted items unstepped
and dropping Core's frames, and the read alone says how the pipe ended:
`PipeEnded` between frames, else `PipeFailed` or `Undecoded`. A write that
fails otherwise ends the reader at once, `WriteFailed`. `Hears` names what a reader's
callbacks hand its root. Its tests run the turn over a scripted link.

With the feature `replay`, `Bench` runs a reader's workers over a
recording's answers for scenario replay (`Bench::over`, `Bench::run_on`),
lists every effect, and makes its registrations in order with the shell's
`Registrar` over the recording, whose handlers' sinks keep what they heard
for the root (`Bench::heard`). It is the replay's `Link`: what the shell's
neutral half makes through it, it writes down. Its write to Core fails
exactly where the recording holds the live write failing as it was made
(`Source::unwritten`), so the replayed reader stops there. Every way it
takes effects must be used and drops none: `Bench::did` hands all of them;
`Bench::sent` the messages, failing on any other effect; `Bench::result` a
batch's answer, failing on any other effect or a second answer; and
`Bench::sent_and` and `Bench::result_and` the same with every other effect.
`Bench::untaken` names the effects not yet taken. The bench does not fail on
a read the recording could not answer: scenario replay lists its misses
itself.

`Bench::result`'s check that a batch is answered once has no test.

## Remote programs

`Platform::run_segment` of an outpost's worker that reads by programs
(`Runs::Outpost(ReadsBy::Programs)`) runs `programs::run_segment`: it asks
`programs::next` what the segment does next, until it is answered: run the
next step by calls (`Next::Calls`), or take what a program read
(`Next::Program`, answered by `programs::answer`). Either gives
`Err(Abandoned)` when a call was refused, which stops the segment. The
choice is made here, over the API's answers, so the replay makes it as the
live run did.

- A program is a run of fusable steps on one UI Automation text, the kinds
  of the emitter table, `programs/table.rs`: `Caret`, `ReadText`,
  `ReadRange`, `Select`, `Visible`, `Move` and `ComparePoints`, each row with
  its worst case in instructions executed. A step joins while its subject is
  surely the program's (the same node, token, earlier result or item), it
  has no condition, its points are found, and the steps' worst cases stay
  within `table::LIMIT`, 10,000; a program ends after `Select`. A unit or
  movement UI Automation has no unit for runs by calls. Every other step runs by calls, in order.
- Planning imports the subject once (`Segment::import`), and each point that
  is not the text's start or end or an earlier step's of the same program by
  calls (`Segment::import_point`). The steps are held as `Shapes`
  (`verbatim_recording::api::program`), whose one way in, `Shapes::push`,
  refuses a step taking a point of a step not before it, or one that step
  does not read.
- The program is one call, `UiaApi::run`, carrying the element, the imported
  ranges and the `Shapes`, never bytecode. `verbatim-live` builds the program
  from them with the emitters (`program/emit.rs`, each step's emitter the
  program's form of the text adapter's methods, call for call), keeps it by
  its `Shapes` for the worker's life so a run of the same shapes binds the
  built program to its own imports, runs it, and answers each register raw
  (`ProgramAnswer`), or the failure's kind with its code (`ProgramFailure`).
  The emitter's `at_spot` looks a point up in the steps it emitted and the
  ranges imported, built in the same order outside `Shapes`, so it keeps one
  `unreachable!` for a miss (Claude, 2026-12-08).
- `programs/read.rs` reads the registers into the same `Raw` the call
  gatherer fills, which one assembly answers (`Segment::take_program_reads`):
  a null string is empty, as a call's is, and a null range is no read. The
  program reads every unit a `ReadText` asks, and the reader cuts them where
  the calls' reading ahead stops.
- A step whose points depend on an earlier step that found none (a `Caret`
  with no selection) runs only when they were found; when one did not run,
  or the element has no text pattern, it and the rest run by calls, which
  answer as they answer for that, with nothing logged.
- A program's reads that do not parse against its steps (`Misread`) are a
  defect of its plan: no step is answered from them, the defect is logged, and every step the program took runs by calls.
- A program that fails, or whose registers are no read of a step, has its
  unanswered steps run by calls, each such rerun logged by
  `uia_classic_fallback!` so that a scenario meeting one
  fails, except a program the gate refused, which stops the run. An
  import refused, an instruction unsupported or remote operations missing
  marks the subject's window, by handle with its owning thread, to be read by
  calls until the worker ends (the platform's own record): a guess that costs
  calls only, since both paths read alike. A program that failed after its
  provider ran its `Select` has that selection made again by calls, accepted
  as rare. A replayed program the recording does not answer is a miss, and
  its steps run by calls.

`verbatim-live`'s `program/tests.rs` builds each kind's costliest shapes and
checks the table's worst cases against the programs' lengths, which bound
what a program with no loop executes. The contract suite in
[verbatim-api-matrix](verbatim-api-matrix.md) runs each kind against the real
UI Automation core, its segments driven through `Worker::steps_by`, and
compares the program's `Raw` with the calls'.

## Limits

- The steps outside the prototype's slice answer `Refused(Unsupported)`, and
  an MSAA object's text but a classic edit control's `NoText`. The edit
  source reads one unit from a point, never moved first. Each is marked
  `TODO(port)`.
- A character is the provider's own, not a grapheme cluster.
- A handler that takes every failure alike (`or_none`, `.ok()`) takes a
  replay's `CallError::Missed` as a failure too, so a replay runs on past it
  as past a failed call; its judge still lists the miss and fails it.
