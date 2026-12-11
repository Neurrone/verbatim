# verbatim-faults

Fault points: the hand-offs whose failure paths held defects, made to fail
on demand so a test runs the production failure path
("Failure paths", below). It is a
Windows-tier crate that depends only on `workspace-hack`, and only tests
build it: every point is compiled under `cfg(any(test, feature = "faults"))`
in the crate that places it, so a release build and the end-to-end build
carry none.

Public API:

- `Fault` — each point, and the subject it passes: `RelayWake` (the item
  the relay's mailbox sends), `KeyPostRefused` (the keyboard hook's post),
  `SpeechPostRefused` (the id of an utterance the app's speech inbox posts),
  `ThreadStart` (the outpost worker's `(name, generation)`),
  `RemoveGroup` (`(registration, runtime id)`), `AddFocusHandler` and
  `RemoveFocusHandler` (`(registration, handler index)`);
  `ProgramStepFails`, `ProgramStops`, `ProgramOverruns` and
  `ProgramAnswerLost` (a `u8`: the step's place in its batch, and for
  `ProgramAnswerLost` the place of the program's first step), where `verbatim-uia-rops`'s
  generated program fails a step inside its try block, stops before a
  step, loops past the instruction limit before a step, or loses its
  answer after it ran; `StepCallsFail` (a `u8`, the step's place), where
  `verbatim-uia-rops`'s ordinary-calls executor fails a step with `E_FAIL`
  before its calls; `ColourProgramFails` (a `usize`, the rows read before
  it), where a colour program going on from an earlier program's rows
  fails before it runs; `PatternFetchTimesOut` (an `i32`, the pattern's
  id), where `verbatim-uia`'s live pattern fetch ends at UI Automation's
  transaction timeout; `RawProbeTimesOut` (an `isize`, the window's
  handle), where `verbatim-uia`'s raw probe gets no answer in time; and
  three observation points: `ShutdownWaitsForCalls` (an outpost's target
  process id), where an outpost's shutdown begins to wait for the calls
  in progress; `RegistrationCallPassedTimeout` (the registration's id),
  each of `verbatim-uia`'s registration calls whose time passed UIA's
  connection timeout, since such a call reports success; and
  `WindowMessageSent` (`(window, message, timeout,
  buffer)`, an `(isize, u32, Option<u32>, Option<usize>)`), where
  `verbatim-ia2` is about to send a window message, with the time limit it
  is sent with, `None` for none, and the address of the buffer it carries
  in the target's memory.
- `arm(fault, selects, times)` — arms a point to fire `times` times, each
  at a call whose subject, of the type `selects` takes, `selects` picks,
  so a test names the one call that fails. Returns a `Guard`, whose drop
  disarms the point and asserts it fired exactly `times` times, since a
  fault that never fired proves nothing. `Guard::fired()` counts the
  firings so far, and `Guard::wait_fired(timeout)` waits for the last of
  them, the evidence that the failure has happened.
- `hit(fault, &subject)` — what a point calls immediately before the
  operation it stands for: true when an armed selector picks the subject
  and has firings left, and the caller then takes the path the real
  failure takes, with the error the real call returns.
- `reach(fault, &subject)` — what an observation point calls where
  nothing fails: it counts as a firing of every armed point whose
  selector picks the subject, even past the times armed, so a test waits
  for the evidence that the code got there with `Guard::wait_fired`, or
  counts how often it did, and the guard's drop fails a test whose code
  got there more often than armed; the code goes on either way.
- `hit_with(fault, subject)` — `hit` with the subject built by the
  closure `subject` only while `fault` is armed, for a subject whose
  making is itself a call, such as reading an element's runtime id, which
  the build without fault points does not make.

How it works: one process-wide table of armed points under one lock, and
a condition variable notified at each firing. A subject of another type
than the selector's never matches. Tests that arm points run one at a time
in their binary, or select subjects no other test of the binary makes.

Where the points are and who turns them on: the crates whose points
another crate's tests reach have a `faults` feature, `verbatim-supervisor`,
`verbatim-outpost`, `verbatim-uia`, `verbatim-uia-rops` and `verbatim-ia2`,
and mockapp's `faults` feature turns on optional normal dependencies on
the last four,
since a feature cannot name a dev-dependency. Nothing turns a `faults`
feature on but `cargo xtask faults`, which `cargo xtask ci` runs as its
fault step on Windows: clippy of each of those crates, `verbatim-audio`
and mockapp with the feature, one package at a time, then the fault test
targets (`verbatim-supervisor`'s `fault_paths` and mockapp's
`batch_faults`, `failure_paths`, `shutdown`, `time_limits` and `window_messages`), each declared with `required-features =
["faults"]` so the ordinary steps skip it, mockapp's `executors_agree`, which runs its faulted cases alone when built with the feature, and `verbatim-audio`'s `mixer`,
into `target/debug`. `verbatim-audio` is a vocabulary crate, so it cannot
depend on this crate: its `faults` feature has no dependency and compiles
its own observation point, a producer's wait for room
([verbatim-audio](verbatim-audio.md), `SourceControl`), and the three
`mixer` tests that wait on it are compiled only with the feature, the
others running in both steps. The points of `verbatim-app`'s hook and speech
posts are `cfg(test)` only, reached by its own unit tests.

Tests: unit tests check that a point fires only for the subject and type
selected and only as often as armed, that an observation point reached
counts as a firing, that one reached more often than armed fails its
test, and that a guard whose point never fired fails its test.

## Failure paths

The rule for where fault points stand is `books/dev/src/reference/testing.md`'s. A fault point stands for the operation's failure, not for the system's state behind it. The failure paths themselves are described with their crates: a refused post in [verbatim-app](verbatim-app.md), a worker that cannot start in [verbatim-outpost](verbatim-outpost.md), and the debug-build lock check, which fails a call into an application made while one of the outpost's locks is held, in [verbatim-win32](verbatim-win32.md), `held_locks`.
