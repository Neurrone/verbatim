# verbatim-e2e

The end-to-end suite, a scenario registry: it drives a real, running
Verbatim (and target applications such as Notepad) through
`verbatim-agent` and, tunneled through it, Verbatim's own control plane.
Dev-only; a library rather than only a test binary because xtask's
commands that plan and record scenarios read its registry and artifact
paths beside `crates/verbatim-e2e/tests/e2e.rs`. Every
scenario meets `books/dev/src/reference/testing.md`. [The end-to-end tooling
guide](../../how-to/e2e.md) says how to run it, lists the environment
variables, and says what a run leaves behind and how to read a failure;
this guide describes the code.

## Running, skipping, and failing

- The suite is one test binary, `crates/verbatim-e2e/tests/e2e.rs`, which
  builds a test from each entry of `registry::SCENARIOS`, named after it,
  so the registry is the one list of the scenarios, each calling
  `registry::run_named` with that name. The binary has its own `main`
  (`harness = false`), with `libtest-mimic` taking libtest's command line,
  so that after every test it prints the end-of-run summary
  (`run_summary::RunSummary`), one line per scenario that ran with its
  result and seconds, for which libtest's own harness has no place. It
  keeps libtest's behaviour where `libtest-mimic` differs: it takes any
  number of filters (`command_line::split_filters` and `selected`, since
  `libtest-mimic` takes one), runs the tests in the order of their names,
  so the session check comes first, runs each on a thread of its own
  named after it, with a spawned thread's default 2 MiB stack, and ends
  each failure with its panic's message, a scenario's whole report. One binary rather than one per
  scenario keeps the build small, since each test binary links the whole
  harness.
- Every live test is ignored, so a
  workspace test run (and `cargo xtask ci`) lists them as ignored rather
  than reporting them as passed.
- `endpoint()` reads `ENDPOINT_ENV` (`VERBATIM_E2E_ENDPOINT`). A live test
  run without it fails: a scenario that cannot reach an agent has not
  passed. `session_info`'s `agent_reports_an_interactive_window_station`,
  the precondition check that the agent runs in an interactive session on
  the `Default` input desktop, is a plain ignored test outside the
  registry and fails the same way.
- A local-only scenario is marked by its entry's `.local_only("reason")`
  alone, which cannot be written without the reason; the field,
  `ScenarioDef::local_only`, holds it. It is the one record of a scenario
  taken off GitHub's runs. CI's `e2e` job leaves them out of its groups
  (`cargo xtask e2e-plan` reads the method). A run with `SKIP_LOCAL_ONLY_ENV` (`VERBATIM_E2E_SKIP_LOCAL_ONLY`) set to `1`
  that runs one anyway fails. `skips` validates the variable: unset,
  empty, `0`, or `1`, anything else an error. Nothing detects the machine.
- Demonstrations (the Demo group, `demo_` names) run only through
  `cargo xtask demo`. The measure set (the Measure group, `measure_`
  names) is measurement, not tests: run only by name or with
  `cargo xtask measure`, and deselected from every suite run with
  `--skip measure_`.
- The workspace's run lock, `target/e2e-run.lock`, taken for each run,
  allows one live run at a time, in one test process or across several.
- `registry::run` runs a scenario in either mode, against Verbatim or, in
  compare mode, NVDA. `Scenario` holds what it runs against as one value,
  the Verbatim it launched or NVDA, and the Verbatim's life as one state:
  connected, a second start not yet connected, asked to quit, or exited by
  itself at a step's keys.


## The starting state

`Scenario::launch_with` brings the desktop to the same state for every
scenario, recorded or not, and recording changes nothing else:

1. In a local run, builds `verbatim-app`, `verbatim-outpost`, `verbatim-listener`,
   `verbatim-synth-host`, and `mockapp` (unless `VERBATIM_E2E_VERBATIM_EXE`
   names a build to stage), copies them, eSpeak NG's data, and the default
   theme's sounds into `target/e2e-stage`, and writes
   `Settings::for_e2e`'s fixed settings, with the scenario's own change
   applied. In a remote run (`REMOTE_ENV`), nothing is staged: the
   developer copied the stage to the agent's machine (architecture
   section 14), and the settings are written through the agent beside the
   `verbatim.exe` that `VERBATIM_EXE_ENV` names there.
2. Sweeps what an earlier run left: Windows 11 Notepad's harness tabs are
   closed as tabs first (a Notepad ended by its handle keeps its tabs for
   its next session, without their documents), then every process the
   agent launched that still runs is ended by its own handle and waited
   for until every process of its job has exited, so the stage's files
   are free to copy over (`EndLaunched`), the windows an abandoned scenario left are reported
   and closed by handle (`CloseAbandonedWindows`, under "Cleanup"), other
   windows titled with `DOCUMENT_MARKER` are closed, and harness files and
   folders in the run directory are deleted. Anything that will not go
   fails the launch. The agent then records every top-level window as the
   scenario's starting windows (`RecordWindows`), before the scenario
   opens anything.
3. Opens the scenario's Windows 11 Notepad document, when its definition
   names one (`ScenarioDef::document`, a `Document`), and waits on window
   events until it is in the foreground titled with the document; it
   fails if a Notepad window is already open, so the window and the
   process are the scenario's own. Opened before Verbatim starts, the
   window's first-showing rename from "Notepad" to the document cannot
   race Verbatim's announcement of it.
4. Minimizes every window, as the taskbar's Show Desktop does, and then
   directly each window still restored after it; waits until every window
   that can be minimized is (cloaked windows aside), and brings the
   desktop, Program Manager, to the foreground, all through the agent and
   with no input injected. It then fails, naming the window, if any shown
   window other than the desktop, owned windows such as a message box
   included, is not minimized, since such a window would take the
   foreground whenever the window in front closed (`minimize_failure`). A
   window with `WS_EX_NOACTIVATE`, such as the Widgets board's, never takes
   the foreground, so it passes. A failure names the step the agent
   reported (`MinimizeOutcome`), with what became of the taskbar's command
   when the windows were not all minimized, and the window that kept the
   foreground when the desktop did not take it.
5. Starts the recording, when recording, and waits for ffmpeg to capture
   its first frame; then creates a named event through the agent,
   launches Verbatim with its name in `VERBATIM_READY_EVENT`, and waits for
   Verbatim to set it once it is ready for input; then opens the command
   and speech connections and checks the status reports it ready. When
   Verbatim exits first, or is still running when the wait ends, the
   failure says which and names its stderr log; Verbatim is ended, and its
   stderr log, read then, travels with the error (`StartFailure`), so the
   runner writes it to the scenario's artifacts as `stderr.log` though no
   scenario was made.

A step that fails after the start has opened something still cleans up
what it opened (the recording, Verbatim, the Notepad document); a
cleanup step that fails too is appended to the original error
(`with_cleanup`), which keeps its cause and what it carries for the
artifacts.

Verbatim is launched with `RUST_LOG` set from `RUST_LOG_ENV`
(`VERBATIM_E2E_RUST_LOG`), or `DEFAULT_RUST_LOG` when it is unset; the
tooling guide lists the filter and what it logs.

Every scenario then starts by asserting the startup speech exactly
(`registry::startup_speech`): the start sound (Verbatim speaks no start
message, as NVDA speaks none), then the desktop's announcement, as
`Scenario::desktop_speech` gives it: "Desktop list" and the focused
desktop item, read independently by the agent through MSAA, its name,
"not selected" when it is not, and its position and the item count, from
the list view's own messages. When the agent cannot read the item's
position, `desktop_speech` returns an error naming why (`ListPosition`:
not a list view, no focused item, or no answer in time) rather than an
expectation without the item; a name or state the agent cannot read
fails the read itself rather than reading as empty.

## Speech assertions

`SpeechCollector` reads a dedicated speech connection. The first speech
subscriber receives the speech Verbatim queued before it subscribed, so
startup speech is asserted like any other. Once subscribed, the
connection is split (`verbatim_control::client::Client::split`): a thread
of the collector's own reads every frame as it arrives, records it on the
timeline then, so its time is true even while the scenario waits on the
agent, and passes it on to the assertions, while `AwaitIdle` is sent on
the writing half.

Every utterance arrives as up to three frames: a queue-time `Speech`
frame with its text, a `SpeechStarted` frame when its first frame plays,
and exactly one `SpeechEnded` frame. Assertions match queue-time frames
only, then wait for the matched utterance's ending. A pause or resume of
speech (Shift) comes as a `SpeechPaused` frame, asserted on its own,
apart from the utterances, by `expect_paused` and `expect_resumed`. Every
Shift pressed with another key, such as Shift+Tab, pauses speech and the
key after it resumes it, as in NVDA, so a pause no step asserted is left
behind at the next input.

There is one kind of assertion: the next utterances are exactly this
list, each with its exact text, in order, each ending as expected, and
nothing else in between. An empty utterance counts, and so does a sound
played at once for an event, which reads as `sound:` and its indication
(`sound: exit`); a sound inside an utterance is named in its text.

- `expect(texts)`: each heard in full, queued and ended within
  `STEP_TIMEOUT` (75 seconds, a bound on a hang that covers the worst
  step a slow application can make: four focus read deadlines and one
  program's, which a compile-time assertion states; `IDLE_TIMEOUT` is the
  same).
- `expect_sequence(expected)`: the same, with each ending given:
  `heard(text)` or `cut_off(text)`, for a step whose speech is
  interrupted. An item may instead be an optional utterance
  (`books/dev/src/reference/testing.md`, "Optional utterances"): `optional(text)` accepts, in
  its place, `text` heard in full, cut off, or not said at all, and
  `optional_up_to(text, times)` the same up to `times` times in a row.
  Nothing else is accepted in its place. An optional utterance must be
  followed in the same sequence by an utterance of other text said once,
  whose arrival shows that it was not said; otherwise the assertion fails
  as a harness error. The matcher weighs every reading of the sequence,
  each optional utterance said a given number of times, against the
  speech as it arrives, and takes the first whose texts and endings all
  match, the fewest utterances first and, among as many, the earlier
  optional utterances said more times; a reading still short of speech
  waits for the next utterance, within the step's timeout. So
  `optional(t), heard(t), heard(u)` accepts `t u` and `t t u`, the first
  `t` of two heard in full or cut off, and
  `optional(t), optional(u), heard(t), heard(u)` accepts `t u` with both
  optional utterances absent, and `t u t u` when the first `t u` is not
  heard in full. What became of each optional utterance, an
  `OptionalOutcome` (its text, the input its step answers, and each
  time's ending, none when absent), is noted on the timeline and kept in
  `optional_outcomes()`, which the registry reports.
- `expect_within(texts, timeout)`: `expect` with a longer bound, for a
  terminal flood.
- `expect_started(text)`: the next utterance is exactly `text` and its
  audio has started, for a step that then interrupts it;
  `expect_queued(texts)` matches utterances queued behind it without
  waiting for them; `expect_ended(heard, ending)` then asserts how each
  ended, `Ending::Completed` or `Ending::Cancelled`. Where the step's
  action takes time of its own, such as bringing a window forward,
  `require_not_completed(heard, when)` first requires, once the action
  has completed, that the utterance had not been heard in full: one that
  had was not cut off because the action came too late, a harness error
  naming `when`, not Verbatim's failure.
- `take_until(until, timeout)` and `ending_of` hand over utterances whose
  text cannot be known before the step, for the caller to assert on.
- `await_next_queued()` waits, within the step's timeout, until an
  utterance no assertion has matched is queued, without matching it: the
  evidence a scenario waits for before the agent reads state the
  scenario fixes that utterance's expectation from, as the Settings
  suggestions scenarios wait for the first suggestion before reading the
  list. In compare mode it returns at once, since the step before waited
  for NVDA to be quiet.
- `expect_nothing_more(after_input)`: ends every scenario. The collector
  sends `AwaitIdle` with the number of the last key the scenario
  injected; Verbatim answers once it has handled that input and is idle,
  so everything it queued before then arrives first, and none of it may
  be unmatched. That is evidence, never a stretch of silence.
- `require_all_asserted(when)`: called before every injected input. It
  reads the frames already on their way, without waiting, and fails, as a
  harness error, if any utterance is waiting that no assertion matched.
  `require_asserted_before(when, expected)` is the same check before the
  input of a step whose speech is `expected`: the waiting utterances may
  be exactly that step's leading optional utterances, in order and each up
  to its declared times, which are then left for the step's assertion.
  `Scenario::send_keys_expecting(keys, expected)` makes that check, sends
  the keys, and asserts `expected` with `expect_sequence`, for a step
  whose leading optional utterance may arrive before or after its keys.
- `collect_only()` and `take_all_queued(after_input)`, for the measure set
  only: the registry sets collect-only mode for a Measure scenario once
  the startup speech and the desktop's announcement are asserted. From
  then on every utterance is still read and kept on the timeline, but
  `require_all_asserted` and `expect_nothing_more` collect unmatched
  utterances instead of failing, and `expect_nothing_more` no longer
  waits for each utterance to end. `take_all_queued` returns everything
  collected or unmatched once Verbatim is idle after the given input,
  with every frame that has reached the harness since, each counted as
  matched without its content being asserted. The collector's mode is
  one value: asserting, collecting only, or comparing with NVDA.

A failed assertion unwinds with a `SpeechFailure`, without the panic
hook, carrying its message, its `FailurePoint` (the failing step's
trace, its entries on the timeline, and the instant it failed), and
`waited_out`, whether a wait for speech ran out rather than speech
differing; once the machine's load is read, the registry dumps
(`Scenario::record_dumps`) Verbatim for such a failure, and for any
failure after the application-not-responding sound when a window whose
wait chain is read is Verbatim's own
(`Scenario::record_not_responding_wait_chains` notes it), then every
other process owning a window reported as not responding
(`not_responding_processes`), as `not-responding-process-<pid>.txt` and
`.dmp`, all within one deadline of `PROCESS_DUMP_TIMEOUT`; a process
whose turn comes with less than `MIN_DUMP_TIME` left is skipped with a
line naming it (`dump_time_left`, `skipped_dump_line`). Any other
failure's point is the step under way when the body ended
(`FailurePoint::now`), or at the end of the run for a problem found after
the body. Once the logs are collected the run panics with the whole
report (`FailurePoint::report`): the message, the failing step's trace
with the flight recorder's inputs from 3 seconds before the step began to
the failure (`artifacts::failure_lines`, over `FailurePoint::window_us`),
and the timeline. The window is on Verbatim's clock: the timeline keeps
the newest speech frame's stamp with the instant it arrived
(`Timeline::on_verbatim_clock`), and a moment of the harness's is that
stamp moved by the time since, so the harness's own wall clock never
enters it. The failing
step's trace ID is the one the speech frame of the utterance the
assertion failed on carries; when it failed on none, an utterance never
queued, it is the newest heard in the step. `latency_rows` gives one row
per utterance with the time of the event behind it, which the run saves
as `latency.csv`; no latency budget is enforced (`books/dev/src/reference/testing.md`).

## Compare mode

Compare mode runs a scenario's own setup and body against NVDA instead of
Verbatim, asserts nothing, and writes a report setting what the scenario
expects Verbatim to say beside what NVDA said, step by step. It is a
tool for exploration only, never run in CI, its reports never committed
or checked;
[the NVDA guide](../../how-to/nvda.md), "Comparing a scenario", says how to
run it, how steps are formed, the report's contents and verdicts, and
which scenarios cannot be compared. `compare::ENV`
(`VERBATIM_E2E_COMPARE`), set to a scenario's name, selects it for that
scenario only: `registry::run_named` asks `compare::selects`, and a
scenario run while the variable names another fails at once as a harness
error naming both. `compare::QUIET_ENV` (`VERBATIM_E2E_QUIET_MS`) sets the
quiet period (`nvda::DEFAULT_QUIET`, one second, by default), raised to
`compare::QUIET_FLOOR`, 500 ms, NVDA's multi-press timeout, when it is
shorter (`compare::QuietPeriod`).

- The NVDA source and sink. `nvda::Transcript` is the add-on's client,
  shared with `cargo xtask nvda capture`: `session_port`, `connect` with
  its `Hello`, and `entries_after`, giving `TranscriptEntry`s.
  `nvda::speech_source` makes the frame source and request sink the
  collector reads a speech connection through, so the collector and the
  scenarios need nothing of NVDA's own. A reader thread polls the
  transcript every `POLL_INTERVAL` (50 ms). Each speech entry becomes
  `Frame::Speech` with an utterance id of its own, the flattened text, a
  trace ID minted for it, and its time on the harness's clock, followed
  at once by `Frame::SpeechEnded`, completed, since the add-on reports
  only what NVDA queued. A cancel, or any other event, goes on the
  timeline as `nvda cancel` and is no frame. The sink answers
  `SubscribeSpeech` at once and refuses every other request but
  `AwaitIdle`.
- The barrier. The sink answers `AwaitIdle` once NVDA has queued nothing
  for the quiet period since the request or its last entry, whichever is
  later (`nvda::QuietWait`), or at the request's timeout, with a note that
  NVDA's speech did not settle. A second `AwaitIdle` sent while one waits
  is an error.
- The collector (`SpeechCollector::compare_mode`). `expect`,
  `expect_sequence` and `expect_within` record their texts against the
  step under way, send `AwaitIdle` and read everything until its answer,
  so the scenario's next action does not run ahead of NVDA, and mark how
  many entries the timeline held then. `expect_started` and
  `expect_queued` record their texts and wait only until NVDA has queued
  speech in the step, since the next input interrupts it at once; the
  assertions on endings, pauses and resumes return at once, and
  `ending_of` answers `None`. `require_all_asserted` and
  `expect_nothing_more` close the step: they wait for `AwaitIdle` the same
  way unless the timeline holds no entry since that mark, and record a
  `compare::CompareStep` from the timeline's entries since the step before
  (`Timeline::step_since`) and the texts expected. A step that recorded
  speech the next input interrupts stays open, and is recorded with the
  next step's as one unit naming both inputs. `take_until`,
  `take_until_idle` and `take_all_queued` cannot keep their promises
  without Verbatim and fail as a harness error. An optional utterance is
  left out of the texts recorded. `take_steps` hands the steps to
  the registry.
- The scenario. `Scenario::compare_with` does what `Scenario::launch_with`
  does up to opening the document, building and staging included, then
  connects to the transcript in the agent's session, before minimizing,
  so NVDA's announcement of the desktop is heard; it launches no Verbatim,
  records no video, and refuses a remote run. `is_comparing` says which
  mode a run is in. Each action that changes what is in front
  (`launch`, `bring_window_forward`, `bring_document_forward`,
  `open_folder`, `open_settings_page`, `run_handing_off`,
  `close_launched`, `focus_by_automation_id`, and
  `terminal::expect_prompt_read`'s writing of the file that lets the shell
  show its first prompt) calls `Scenario::begin_action`, which in compare
  mode closes the step under way and starts one with the action as its
  input (`Timeline::push_action`), named by the action's kind with what
  it acted on as its detail; a normal run is unchanged by it.
  `send_gesture` presses a gesture's keys as in a normal run. What needs Verbatim itself (`status`,
  `subscribe_events`, `verbatim_children`, `end_verbatim_process`,
  `send_keys_from_verbatim`, and the checks after the body) is an error.
  A wait on one of Verbatim's events has no NVDA equivalent, so
  `terminal::expect_prompt_read`, `text_box::paste`
  and `terminal_flood::watch_for_prompt` skip theirs in compare mode,
  and the quiet period stands in.
- Declared differences. `Scenario::deviates_from_nvda(file, entry)`,
  called after a step's input, records that the step deliberately differs
  from NVDA, as the parity entry headed `entry` in `file` records, such as
  `"docs/parity/review.md"` and `"Review cursor columns"`. In a normal run
  it is a timeline note only. A unit test
  (`every_declared_deviation_names_an_entry_of_the_parity_ledger`) reads
  every call under `src/scenarios`, in the method and the function-call
  form, and checks the entry is a `###` heading of that file; it fails on
  a call whose file or entry is not a string literal, and does not see a
  call made through a wrapper.
- `ScenarioDef::compare`: compare mode runs a scenario whose entry says
  `Compare::Runs`, and refuses one marked `Compare::Refused`, giving its
  reason.
- The run (`registry::run`, in its compare mode). It hears the desktop as an ordinary
  step, runs setup, the body and the end of the speech, the teardown and
  the cleanup, writes the timeline, the report, the foreground record and
  the summary, and archives the run; none of the checks on Verbatim after
  the body runs. It passes unless the harness itself fails.
- The report (`compare::render_report`, `compare.txt` in the run's
  artifacts, also printed). The header's pin check is
  `compare::submodule_pin`, comparing with the commit an alpha's version
  ends with or a release's tag. A step's verdict is
  `CompareStep::verdict`, judged on `CompareStep::compared`;
  `CompareStep::new` gives `None` only for a step with no input and
  nothing in it, and `CompareStep::start` marks the run's start, which is
  not judged.

## Input

Every key and character the scenario injects goes through the agent
(`Scenario::send_keys`, `type_text`), which numbers it in `dwExtraInfo`
([verbatim-input](verbatim-input.md)); Verbatim's keyboard hook reads the
number and Core reports it handled (`Frame::InputHandled`) once every
effect the key caused is queued, the barrier `expect_nothing_more` waits
on. `hold_key` and `release_key` hold one key, such as Control, down
across the keys sent between them, through the agent's `PressKey` and
`ReleaseKey`; a key still held when the body ends is released then and
fails the run (`release_held_keys`, run again by the cleanup).
`send_gesture` presses a keyboard gesture's keys through the agent, as
`send_keys` does, the Verbatim modifier as Insert (`kb:verbatim+v` as
`insert+v`, `verbatim_control::send_keys::gesture_keys`), so the
keyboard hook decides and numbers them as a person's keys and the waits
after it are ordered by its number. Pressed again within the
multi-press timeout (500 ms) with no other key between, the same gesture
counts as a second press, as a person's does; a step meant as a first
press follows a different gesture or key, as `review_cursor` does before
Verbatim+F10. For the measure set, `send_keys_paced(keys, interval_ms)` and
`type_text_paced(text, interval_ms)` inject one stroke or character every
`interval_ms` through the agent, numbered like any other input, and
return the first and last numbers; `repeat_key(key, delay_ms,
interval_ms, repeats)` holds a key down with auto-repeat and returns the
press's and the release's numbers; `take_all_queued_within(bound)` is
`take_all_queued` with a longer bound on Verbatim becoming idle; and
`send_keys_from_verbatim` injects keys through Verbatim's own control
plane (`Request::SendKeys`), which carry no harness number.

Nothing taps keys or uses Alt+Tab to move the foreground, not even in a
scenario about switching windows: the window is brought forward through
the agent, as its taskbar button does, and a window that does not take the
foreground fails the step. The agent can let a launched program take the
foreground only while it injected the last input, which it does as every
scenario runs (`books/dev/src/how-to/troubleshooting.md`).

## Scenario

`Scenario` owns one live run. Besides `speech()`, `status()`, and the
input methods above:

- `launch(command, args, Launch)` starts a program
  whose window carries the launch's `title`, its first window minimized and inactive,
  then restores that window and sets it as the foreground, as its taskbar
  button does, and waits for it to take the foreground, so the launch does
  not depend on the agent having injected the last input
  (`books/dev/src/how-to/troubleshooting.md`, "Windows' foreground lock keeps
  launched applications behind"); a window that ignores the minimized show
  state, as msinfo32's does, is minimized by the agent before it is
  restored. `Launch::titled(title)` gives the defaults, and a caller
  changes a field with struct update syntax: `owner_exits: false` closes
  the window by its handle rather than by its process; `ready` brings the
  window forward only once the agent sees that file, the program's
  evidence that it has written what it writes as it starts;
  `start: Start::Console` starts a console program with its console
  window titled from its first frame, without the agent's foreground
  right; `answers_uia` waits, after
  `ready`, for the window's thread to answer UI Automation's first
  question with a provider's answer (the agent's `WaitForUiaAnswer`),
  since a WPF window's thread can stay busy for seconds after it has
  rendered and a window that does not answer in time is read through
  MSAA; `owns_window` fails unless the launched process owns the window,
  for a program that could hand its command line to one already running;
  `settled` lets a shell that titles its tab finish; and
  `start: Start::WithStdin { output_to }` makes the program's standard
  input a pipe `write_stdin(pid, line)` writes to and captures its output
  into `output_to`, for a program driven by its standard input, such as
  `mockapp`, which the scenarios launch through `scenarios/mockapp.rs`.

  `require_absent(title)` fails when a window so titled is already open,
  for a program whose title is not the run's own, such as msinfo32;
  `launched_children` lists what the last launched program started.
- `bring_window_forward(marker)` brings a window the scenario opened,
  found by the marker in its title, to the foreground, as its taskbar
  button does and as NVDA's system tests do with `SetForegroundWindow`,
  and waits on window events until it is in front; the suite switches
  windows only this way. `bring_document_forward(name)` does the same for
  the Notepad document opened before launch; `save_document` and
  `expect_unsaved` wait on its title.
- `open_folder` opens a File Explorer window on a harness folder,
  launched without the agent's foreground right and brought forward like
  every other launch; `open_settings_page` opens a page of the Settings
  app.
- `subscribe_events` opens a connection subscribed to the normalized
  events Core receives, for evidence no speech shows: a caret report, a
  focus, the end of an outpost (`Frame::OutpostEnded`).
- `wait_for_agent_file` waits, on folder change notifications, for a file
  a script writes; `wait_for_window_in_front` waits on window events;
  `wait_for_event` waits for a launched process to set a named event
  `create_event` made, such as the events `mockapp` sets as it prints a
  line (`--line-events`).
- State read independently of Verbatim, before the scenario fixes what it
  expects: `desktop_speech`, `key_toggled` (a lock key, which
  `restore_key_toggled` turns back once Verbatim has quit),
  `screen_reader_flag` (Windows' screen reader flag), `local_clock` (the
  time without seconds and the long date in the user's locale formats,
  read once the minute has turned when it is about to),
  `edit_character_position` and `uia_character_position` (the screen
  place of a character by line and column, from a Win32 edit control's
  own messages or a UI Automation text's bounding rectangle),
  `switcher_items` (every item of the open Alt+Tab switcher's list, in
  its order: each one's name, row, column and position in the list,
  read once an item of the list has the focus, waited for up to the
  given timeout),
  `focus_by_automation_id` (focuses an element with UI Automation's
  `SetFocus` and returns how many children it has), `controlled_items`
  (of the first element the focused element controls, the set size its
  first child reports and the names of the first children),
  and `name_by_automation_id` (the name of the foreground window's element
  with that identifier, read without focusing it).
- `verbatim_children`, `end_verbatim_process(pid)` (ending one of
  Verbatim's own processes on purpose, which is then expected to exit),
  `wait_for_verbatim_process` (a process of an image, not one of those
  known, joining Verbatim's job: the evidence a process ended was
  replaced), and `unexpected_exits`.
- `replace_verbatim` starts a second Verbatim, as a user's second start
  does: once Verbatim is idle with everything said asserted, the first
  must exit with code 0, its outposts and listener shut down cleanly and
  its speech connection end with nothing more said, and the second must
  become ready; the scenario goes on with the second, whose startup speech
  it asserts next on the same timeline. The first's stderr log and outpost
  logs are collected into a `replaced-<pid>` folder of the artifacts.
  Until the second is connected to there is no control connection, so a
  failure on the way leaves `quit_verbatim` to end every Verbatim the
  scenario started by its process id, waiting for each job to empty, and
  report that as a failure.
- `send_keys_exiting(keys, last)` sends a step's keys that make Verbatim
  exit, such as its menu's Exit, waits on its process handle for it to
  exit with code 0, then takes its speech to the connection's end with
  the collector's `expect_last_at_the_end(last)`, which asserts that the
  last utterance is exactly `last` and takes those before it unasserted
  (`books/dev/src/reference/testing.md`, "Exact assertions"). From then on `exited()` is
  true: `expect_nothing_more` has nothing to ask, and the run does not
  quit Verbatim.
- `expect_exit_at_cleanup(title, pid)` adds a process, such as a
  terminal's shell, that must exit once the window closes.
- `close_launched` closes the application the scenario launched with a
  window of the title given, as cleanup closes it, failing unless it
  closed and exited.

### Cleanup

`clean_up` closes what the scenario opened, last first, and returns every
problem as a failure of the run. Each launch is closed by process, not by
title: when the scenario started the program, every window of each
process that owned one is closed by that process
(`CloseProcessWindows`), whatever their titles, and those processes must
exit. A window a shared process owns is closed by its handle, recorded as
it opened: a File Explorer window (`open_folder`), since File Explorer
retitles it as it navigates, closed and waited for until it has gone
before the harness folders are deleted, and a second window of the
harness's running Windows Terminal. Then the process the agent launched
must have exited too; one still running after the close timeout is ended,
with everything it started, through the agent's own handles for it
(`EndLaunch`), as at a run's start, and that fails the run; a launch the
agent no longer holds has exited, and its pid, which Windows may have
reused, is never opened. A launch that handed its window to
another process, as `explorer.exe` does, exited long before, so a clean
run waits for nothing more. Two kinds of window are still closed by title,
since nothing else identifies them: the Settings app's window
(`open_settings_page`), whose process, `ApplicationFrameHost.exe`, frames
every packaged app's windows and whose window may be the Settings app's
cloaked frame from before the scenario, which the agent never closes by
handle; and Windows 11 Notepad's harness tabs, closed as tabs, never its
window, since Notepad keeps the tabs of a closed window for its next
session. Notepad is never killed while it may hold a harness tab: its
remaining windows are closed by handle and it is killed only after
that, which fails the run. A program with no window of its own is ended
by its process id. Nothing is ever ended by its image name or its title.
`close_launched` closes one launch so before the scenario ends. The `Drop`
impl quits or ends Verbatim and runs the cleanup when a panic skipped it.

Closing the windows it found cannot prove that nothing was left, since a window can
lose the title it was found by, so the cleanup's last step asks the agent
to wait, on window events and up to the close timeout, for every shown
window that was not among the scenario's starting windows to be gone
(`WaitForNewWindowsGone`). Each window still open fails the run, named by
its title, class, process id, and program, and is left open. Windows are
identified by handle, owning process, and class, never by title; a window
counts as gone once it is closed, hidden, or cloaked, as the Settings app
keeps its closed window.

The agent keeps the starting windows with the connection that recorded
them. When that connection ends before the check has found nothing left,
because the test process was killed or the check failed, the scenario is
abandoned, and the agent notes the windows it had open then. The next
scenario's start prints each of them still open and closes it by handle,
failing only if one will not close. Only windows absent from the
abandoned scenario's starting windows and open when its connection ended
are closed, so the owner's own windows are safe. The title sweep at the
start (`DOCUMENT_MARKER`) still closes a harness window left by a run
whose starting windows the agent no longer holds, because the agent was
restarted.

### Crashes

Any of Verbatim's own processes (Verbatim, an outpost, the focus
listener, a synthesizer host) that exits during the scenario without the
scenario having ended it on purpose fails the run, read from the exits
the agent records for Verbatim's job (`JobExits`). Verbatim must quit with
exit code 0 and leave none of its processes behind: once it has exited,
the harness waits for its job to empty (`WaitForJobEmpty`), and every
outpost and the focus listener but one the scenario ended on purpose must
have exited with code 0 before Verbatim did; one the supervisor had to
kill exits with `verbatim_process::KILLED_EXIT_CODE` and fails the run;
and the synthesizer host, which ends with the job, must not have crashed
on the way, its exit neither abnormal nor an exception code
(`Scenario::outposts_shut_down_cleanly`; [verbatim-outpost](verbatim-outpost.md),
"Shutting down"). When crash dumps are configured
(`vm/scripts/Enable-VerbatimCrashDumps.ps1`), the dumps that appeared in
`CRASH_DUMP_FOLDER` during the run are copied into its artifacts, in
chunks, since an outpost's dump is a full-memory dump of a few hundred
megabytes.

Once the artifacts are collected, `Scenario::outpost_crashes` reads the
job's exits again and returns an `artifacts::OutpostCrash` for each
outpost or focus listener the scenario did not end on purpose whose exit
Windows called abnormal or whose exit code is an exception code (an
`NTSTATUS` of `0xC0000000` or above): its pid, its exit code, and the path
of its dump in the artifacts, when one was written. The run records them
in `ScenarioSummary::outpost_crashes` whether or not its steps passed.
After every scenario the run writes one line to the stderr handle itself,
which the test harness does not capture: that scenario's crashes, and the
running total of crashes and scenarios in this test process, so the last
scenario's line holds the suite's total. Optional utterances are reported
the same way, one line each, such as `scenario "explorer_folder_window":
optional utterance "Working on it..." after keys enter: cut off`, and
recorded in `ScenarioSummary::optional_utterances`.

### The user's Windows Terminal

Nothing a run does may reach the owner's own Windows Terminal; the
tooling guide's "Keeping your Windows Terminal safe" gives the rules and
why. In code: every console program the harness runs itself (cargo,
`curl.exe`, `tar.exe`) is started with `CREATE_NO_WINDOW`; the agent
watches for Windows Terminal windows from the start of each run
(`TakeForeignTerminalWindows`), and any window of a Windows Terminal
process the agent did not launch fails the run
(`Scenario::foreign_terminal_windows`); Verbatim is launched with
`AgentClient::launch_verbatim`, which has the agent name every such
Windows Terminal, and the console hosts it runs, for Verbatim to ignore
(`VERBATIM_IGNORE_PIDS`); and the run fails if Verbatim's log folder holds
an outpost log named for one of them (`Scenario::collect_run_artifacts`).

## The run

`registry::run_named` is what every scenario's test calls; its `run`
does, in order: launch; assert the startup speech and the desktop; run
setup and the body, which ends with `expect_nothing_more`; save Core's
focus (`collect_focus`, `focus.txt`, from the control plane's `DumpFocus`)
and the flight recorder (`collect_flight_recorder`) while Verbatim is up,
unless the body made it exit (`send_keys_exiting`), when neither is left
to dump;
check for unexpected exits; quit Verbatim and check that its outposts and
listener shut down cleanly; take the speech Verbatim sent: after a clean
quit, every frame until the speech connection ends (`take_until_the_end`,
bounded by the step timeout, its end not coming a problem of the run),
since the agent shuts the connection down when Verbatim's pipe closes;
after a failed quit, only what has arrived (`take_remaining`); run the
teardown; clean up; collect the artifacts (`collect_run_artifacts`),
failing the run on every line of Verbatim's logs, its own and each
child's, that states a defect of Verbatim's own, a panic or a line
logged to the `verbatim::defect` target (`artifacts::defect_lines`),
such as an answer no request can have, and on every line of an
outpost's log on the `verbatim::remote_fallback` target
(`artifacts::fallback_lines`, unless `ScenarioDef::expects_fallback`
gives a reason; `books/dev/src/how-to/e2e.md`, "Remote-operation fallbacks
fail a scenario"), while a warning about an application misbehaving fails
nothing;
finish the recording; check that no Windows Terminal window the run did
not open appeared; write `foreground.txt` and the summary, and archive
the run. The summary's latency lines (`ScenarioSummary::new`) are built
from the collector's `latency_rows`. Every step after the body runs
whatever happened before it, and every problem is a failure reported
together with the body's own panic.

## Artifacts

`artifacts` holds `artifacts_root`, `scenario_dir`
(`target/e2e-artifacts/<name>`, or under `VERBATIM_E2E_ARTIFACTS_DIR`),
`ScenarioSummary` (with its `OutpostCrash` list, and `read`),
`archive_run`, which copies each run into
`history/<scenario>/<UTC time>-<pass or fail>`, keeping the newest 100,
without the video, and `failure_lines`, every line carrying a trace ID in a
run's collected logs, with the flight recorder's inputs that carry it or
that Core received in a window, from the `RECORDER_WINDOW_US` (3
seconds) before the failing step began to the failure, replayed and
rendered with `verbatim-replay` (`failure_inputs`) as `cargo xtask
replay` prints them, those of the trace marked `(failing trace)`, all
in the order they arrived. xtask's
commands that run a scenario as a subprocess call the same functions to
find what it left. The files a run keeps are listed in
the tooling guide's "What a run leaves behind"; losing any of them fails
the run.

## Recording

`recording` records a video of each scenario with Verbatim's speech
(decision D16), unless `RECORD_ENV` (`VERBATIM_E2E_RECORD`) is `0` or
`false`; `FFMPEG_ENV` names ffmpeg and `QUALITY_ENV` selects the demo
quality. The tooling guide's "Hearing and recording a run" describes the
capture, its stop, the mux and the check. In code: `start` launches the
agent's desktop capture through the agent (the command
`verbatim_agent::protocol::AGENT_SELF` with `capture-desktop`,
[verbatim-agent](verbatim-agent.md)), which feeds ffmpeg with
`capture_args`, and returns once ffmpeg has created its output file,
within `FIRST_FRAME_TIMEOUT` (30 seconds). `stop` writes `q` to the
capture's standard input (`WriteStdin`) and waits for it to exit with
code 0 within `STOP_TIMEOUT` (15 seconds); the capture is killed only when
that bound passes, and that is a failure. A scenario that panicked is
stopped the same way, by `Scenario`'s `Drop`. `finish` takes the
wall-clock time the scenario's body ended, which `registry::run` records,
stops the capture, muxes it with the audio, copies the result back with
ffmpeg's logs, and checks it (`verify`). `audio_path` and `audio_env` name
the WAV file Verbatim records its audio into (`VERBATIM_RECORD_AUDIO`) on
every run, recording or not, so recording changes nothing about
Verbatim's run.

## Scenario files

`registry::every` gives the registered scenarios and then those of the scenario files ([verbatim-scenario](verbatim-scenario.md)), each a `ScenarioDef` whose `steps` is its file, so a file's live run is an ordinary run. Three modules run them:

- `scenario_file`: the fixtures, the steps and their evidence, the same for both readers, and the live run. `Windows::act` alone sends input, after checking that a window the fixtures opened, or a dialog of one, is in front. In a live run each step takes speech until some world's snapshot is met or none can be, then until Verbatim is idle. The worlds that a step does not meet are out for the steps after it. What Verbatim said is kept as `said.txt`, and a scenario with no snapshot fails at its end.
- `nvda_run`: one of NVDA's runs, two with the recorder and two without, chosen by `VERBATIM_E2E_NVDA_RUN`. A step has ended when its evidence holds, NVDA has been given its keys and its event, NVDA has done everything then queued and has no speech left, and it has said nothing for the step's settle time (`SETTLE`). Speech after that end fails the run. `Run` owns NVDA and the recorder, so dropping it, on any path, ends both within a bound.
- `nvda_capture`: `Nvda` is NVDA on a new configuration folder, with the plugin `nvda/verbatimCapture.py` in its scratchpad, which sends what NVDA does as JSON Lines. NVDA exits when the runner closes its half of the connection, and one that does not is told to quit, which ends it after 4 s.

`recorder` starts `verbatim-recorder.exe`, tells it the run's markers, keys and helpers, and ends it. Tests of `nvda_run` play the plugin over a socket and read what the recorder was told with the recorder's own parser (`verbatim_capture::markers`).

## The registry

`ScenarioDef` is one named, grouped scenario: `name` (its test, its name on `cargo xtask e2e`, artifacts directory, and video name),
`group`, `compare` (whether compare mode can run it), `settings` (a change to the fixed settings), `local_only` (the reason it runs only off GitHub's runner), `document`, and `steps`, its `setup`, `body` and `teardown`.
An entry is one line, a constructor with its defaults: `suite!(module,
compare)` for a scenario named after its module, whose `setup`, `body` and
`teardown` it runs, `suite!("name", module::{setup, body, teardown},
compare)` for one of several in a module, `demo!(module)` and
`measure!("name", module::{...})`, each followed by the methods for what
it changes, `.local_only("reason")`, `.settings(f)` and `.document(f)`.
A suite entry says whether compare mode can run it: `Runs`, or
`Refused("why")` for one that needs Verbatim itself, such as Verbatim's
own GUI and lifecycle, or whose NVDA speech the comparison cannot judge,
such as tones or a flood's middle. A demonstration and a measurement are
always refused.
`cargo xtask e2e-plan` reads the constructors from the source, since its
Linux job builds neither this crate nor the test binary.

`ScenarioState` is what setup hands the body and teardown: nothing, a
target's pid, a window title, names, or a `Window` (the launch's pid, the
window's title, how Verbatim announces the terminal's text area,
`text_area`, and the folder of its files). `SCENARIOS` lists them in
order; `find` looks one up. The group says which runs include a
scenario: the suite (`Suite`), the demonstrations (`Demo`) or the measure
set (`Measure`); the suite's scenarios are listed below by topic. Each
scenario module
under `src/scenarios/` documents exactly what it asserts.

- Speech: `menu_and_settings_dialog` (the walk through Verbatim's menu
  and Speech settings dialog, every item and control announcing its name,
  role, value, state and shortcut, eSpeak NG's voices and its Max
  variant), `rapid_tabbing_in_settings` (a burst of Tab and Shift+Tab
  presses must leave focus and the navigator on the control that has
  focus), `switch_to_onecore` (to Microsoft David on OneCore through the
  Select Synthesizer dialog, asserting the voice and the active
  synthesizer, and back), `verbatim_lifecycle` (Windows' screen reader
  flag set once Verbatim has started; a second Verbatim started, the
  first exiting with code 0, its processes shut down cleanly and nothing
  more said, and the second announcing as a start does; the second exited
  through its menu, the exit sound the last thing played and its exit
  code 0; the flag cleared once it has exited), `quit_inside_a_modal_dialog`
  (the Select Synthesizer dialog left open, and the run's quit ending
  Verbatim with code 0 inside its modal loop), `quit_inside_the_verbatim_menu`
  (the Verbatim menu left open, and the run's quit ending Verbatim with
  code 0 inside the menu's loop), `quit_inside_the_remove_theme_confirmation`
  (the Theme page walk up to the Remove Theme confirmation, left open, and
  the run's quit ending Verbatim with code 0 inside the task dialog's
  loop), `quit_inside_a_file_dialog` (the Theme page's Import file dialog
  left open, and the run's quit ending Verbatim with code 0 inside its
  loop), `speak_time_and_date` (Verbatim+F12 pressed
  twice in one burst, the time cut off by the date, the time and date read by the agent first, waiting
  for the minute to turn when it is within two seconds),
  `lock_key_announcements` (Scroll Lock, and Caps Lock by a double tap of
  the Verbatim key, each key's state read through the agent first, then
  announced on and off, and the teardown turning each back to the state
  the setup found), `settings_dialog_keys`, `theme_panel` (a role changed to a
  sound is then heard as that sound), and `terminal_settings_page` (its
  applied change found in Core with Verbatim+5).
- Shell: `second_application_and_verbatim_menu` (the Windows Forms text
  box as a second application, Verbatim's menu, and back, the text box's
  outpost the same process), `crash_recovery` (each ended by its process
  id: the synthesizer host, the next announcement heard in full from the
  host Verbatim starts in its place; an application's outpost, once Core
  reports its end and is idle, nothing more said, and the review cursor
  reading the text through a new outpost; and the focus listener, once its
  replacement has joined Verbatim's job and Verbatim is idle, nothing more
  said, and a second text box, an application with no outpost, which only
  the listener's facts reveal, announced), `alt_tab_switcher` (two
  Windows Forms text boxes opened in order, Alt held and Tab pressed, the
  switcher's item for the first window said alone, every item's name, row,
  column and position read by the agent from the switcher's list first;
  then, Alt still held, Tab pressed once for each item, each next item said
  alone, the last followed by the first, round to the first window's item
  again; and Alt released, the first window announced),
  `return_from_a_held_application` (the text box left for a
  mockapp UIA window, read once, entered again while mockapp holds the
  first call into it: its title said about a second later, and the return
  to the text box announced as without the stall, before mockapp's
  `release`), `menu_end_over_a_hung_window` (a mockapp MSAA window
  stalls under Verbatim's menu till Windows judges it hung, shown by
  mockapp's acknowledgement of a command it takes six seconds into the
  stall; Escape leaves no window in front and says "Desktop window", and
  the window answering again "<title> window"; the ghost case has no
  step, since no run made a ghost, and is covered by Core's tests),
  `owned_dialog_across_processes` (a mockapp UIA window and a
  UIA dialog a second mockapp process opens over it, owned by it: the
  dialog entered with no owner title, its two buttons by Tab and
  Shift+Tab, and Space closing it, the owner saying only its focus),
  `quick_link_menu` (the Windows+X menu opened from the desktop
  and closed with Escape), `explorer_folder_window` (a File Explorer
  window on a harness folder, with File Explorer's "Working on it..." an
  optional utterance on the window's opening and after Enter and
  Backspace), `settings_combo_box_expanded`
  (a Date and time combo box opened with Alt+Down Arrow, "expanded"
  before its first item, and closed with Escape), and
  `settings_search_suggestions_reentered` (the box entered again by
  Shift+Tab while it holds text, then the suggestions read as the
  selection moves through them while the focus stays in the search box,
  their number and names read by the agent first).
- Navigation: `menu_and_settings_dialog` (over MSAA, in Verbatim's
  own dialog), `object_navigation_over_uia` (over UIA, in `mockapp`'s
  provider), and `system_information_tree` (msinfo32's real Win32 tree
  view over MSAA, logical object navigation through it).
- Text: editing, selection keys, review cursor, review words, typed word
  echo and say-all, each in the Windows Forms text box
  (`text_box_`) and in Windows 11 Notepad (`notepad_`), each its own code;
  the protected fields `text_box_password` (a Windows Forms password text
  box) and `wpf_password` (a WPF `PasswordBox`, through UI Automation), in
  `scenarios/password.rs`; `spelling_errors` (`mockapp`'s scripted text)
  and `notepad_spelling_errors`; and the terminal scenarios, each in
  Windows Terminal (`windows_terminal_`) and in the console host
  (`conhost_`), each its own code (below). The Notepad scenarios are
  local-only.
- Demo: `demo_notepad_editing`, `demo_review_cursor`, `demo_say_all`,
  `demo_terminal_session`, `demo_settings_dialog_keys`. Everything a
  demonstration shows is covered by a test scenario.
- Measure: the measure set in `scenarios/measure.rs`, workloads for
  Verbatim's latency ledger that assert no speech after the desktop's and
  write each step's ground truth to `measure-truth.jsonl`; the tooling
  guide's "The measure set" describes each and how to run them.

### Shared setups

- `scenarios/text_box.rs`: the harness's Windows Forms text box, a window
  whose whole client area is one multi-line Win32 edit control, shown by
  `text_box_form.exe`, which mockapp's build script compiles
  ([mockapp](mockapp.md), "The Windows Forms and WPF programs"), as it
  does `forms_password.exe` and `wpf_password.exe` for
  `scenarios/password.rs`. It does not wrap,
  its caret starts at the start of the text, and it is announced by the
  window's title, the box's name with "edit multi line", and the caret's
  line.
- Notepad: each scenario's document is opened before Verbatim starts and
  brought forward by the scenario, which sets the caret with keys it
  asserts and saves what it edited. Typing is one character at a time,
  each echo heard in full before the next, since a character typed while
  an echo plays cuts it off. `notepad_spelling_errors` asserts nothing
  about the spell checker's marks themselves, since Notepad raises no
  event when it marks them, only the speech that follows each key.
- `scenarios/terminal.rs`: each terminal scenario opens its terminal,
  `open_windows_terminal` or `open_console_host`, and gets that one or
  fails, with no fallback. Windows Terminal is the harness's portable copy
  (`windows_terminal`, below), its settings folder deleted, its
  `WindowsTerminal.exe` started directly, never `wt.exe`, with
  `-w new --size 120,30 new-tab --title <title> --suppressApplicationTitle`,
  through `Scenario::launch` with `owns_window`, which fails unless the
  launched process owns the window. Each window is brought forward only
  once its shell has written its process id. Every shell, in both
  terminals, runs with `-NonInteractive`: with Verbatim running, Windows'
  screen reader flag is set, and Windows PowerShell's interactive host
  then prints a notice that it leaves `PSReadLine` out, which Windows
  Terminal can show after its window is announced. The password prompt the
  commands scenarios use is drawn by their script, since `Read-Host` fails
  in a shell that is not interactive. The scenario also fails if any other
  Windows Terminal process opened a window meanwhile
  (`Scenario::top_level_windows`, before and after), and the copy's
  process must exit once its window closes. The console host opens with
  `launch_console`; Windows reports a console window as its first
  client's, the shell, so the scenario asserts the window's class is
  `ConsoleWindowClass` and the shell is the launched console host's
  child. The shell writes its process id, which must exit at cleanup.
  Every body starts with `expect_prompt_read`, given the exact
  announcement: Windows Terminal names its text area with the tab's title
  ("\<title> terminal"), and the console host's has no name ("terminal").
  A Windows Terminal window's body uses
  `expect_windows_terminal_prompt_read(state, repeats)`, with
  "\<title> terminal" also an optional utterance up to `repeats` times
  before the one heard in full (`LAUNCH_REPEATS`, 1); a second window in
  the running Windows Terminal uses
  `expect_second_windows_terminal_prompt_read(state)`, which also accepts
  the repeats after it, each with or without its line, up to
  `SECOND_WINDOW_REPEATS`, 2. `type_hearing(text, echo)` types one
  character at a time: with `Echo::Shown`, the echo is what the terminal
  shows, and a space at the end of a line cannot be told from padding
  until something follows it, so a space is typed with the next character
  and both echoes heard together; with `Echo::Typed` ("speak passwords"
  on), each key is echoed as it is typed. Scripts wait for the scenario's
  files through `FILE_SIGNALS`, on change notifications.

### The terminal scenarios

Each exists in both terminals unless named for one.

- `_commands`: commands, typed echo, and a password prompt;
  `_editing`: a command corrected with Backspace, punctuation echoed by
  name, and the review cursor's current word down a column;
  `_review_grid`: the review cursor down a column of a text table, then
  following the caret after output written while it reviewed, then
  stopping at a short row's last character, padding never being
  reviewed; `_progress`: a line rewritten in place, spoken whole the first
  time and then by the word that changed.
- Typing (`scenarios/terminal_typing.rs`): a password typed into a script
  that never shows it and rewrites its prompt's line after each key,
  hearing only the count that changed; a character typed in the middle of
  a command, echoed; Escape on a typed command, hearing the text it
  removed.
- Screens (`scenarios/terminal_screens.rs`): a line of forty words heard
  whole; one line grown by ten words a key, hearing each key's words; and
  a full-screen program on the alternate screen, its rows heard, changes
  near the top and bottom, scrolling, and the screen closed.
- Lists and pagers (`scenarios/terminal_lists.rs`,
  `scenarios/terminal_pager.rs`): a selection list whose marker moves with
  the caret, or is redrawn whole on each move, each move said once; a
  pager on the alternate screen, moved down a line and back, each move
  saying only the line it brought on, and closed over a shell screen with
  history, that screen spoken again (`*_pager_history`).
- Keys during output (`scenarios/terminal_key_timing.rs`): Control cuts
  off everything still queued once the flood's last line is queued, and
  lines written after it are spoken; Shift twice then pauses and resumes
  a short output with nothing lost; and Verbatim+Alt+Up Arrow and
  Verbatim+Alt+Down Arrow move between the commands entered, those the
  flood carried above the rows Core keeps found by the outpost's search,
  then after `cls`, which erases them in both terminals
  (`*_control_flood`). Up Arrow then a character typed
  once its line is heard says the recalled line and echoes the character,
  and Up Arrow during a flood's speech cuts it and says the recalled line
  (`*_line_key_flood`).
- Floods: `_flood`, at the shipped limits, the suite's one check of
  them, 2,000 lines heard as lines 1 to 30, "skipped 1941 lines" after the
  skipped-lines sound, and lines 1,972 to 2,000 with the prompt, then a
  flood cut off by Verbatim+5 and one with output reporting off. Every
  other flood scenario lowers both limits through
  `ScenarioDef::settings`, since what is heard takes time set by the
  limits, not by the flood's size: to 10 (`terminal_flood::LOWERED`), or
  to 15 (`terminal_flood::HALF`) where a large write must land while a
  group plays or a 30-row screen must be heard whole; scripts that print
  a group's worth of lines are written with the group's size, and every
  count is computed from the same constants.
  The acceptance floods (`scenarios/terminal_overflow.rs`,
  `_scrollback_overflow_during_group`) print a group's worth of lines,
  wait for a file the scenario writes while Shift holds speech paused on
  the first, then write 12,000 lines, past the history; the scenario
  resumes speech once the terminal shows the prompt after them, so the
  write has landed before Core's ask at the group's last line, and they
  are heard as the rest of the group, "skipped more than N lines", and the last 15, N
  being the lines the terminal's buffer holds less the 15 last lines
  (9,016 in Windows Terminal, 8,986 in the console host): the read at the
  group's end reaches the document's start, so each terminal's provider
  reads its whole document in that one read. The flood policy's counts
  for the other kinds of flood are tested with the reading rules in
  `crates/verbatim-core/tests/terminal_floods.rs`. Outpost logs are collected in
  chunks, since a flood's debug log can be larger than one read of the
  agent's.
- Windows and tabs (`scenarios/terminal_windows.rs`):
  `windows_terminal_two_windows` renames its first window while the
  second is in front;
  `windows_terminal_tabs` opens a second tab from the command line
  (`-w 0 new-tab`), switches with Control+Shift+Tab and Control+Tab,
  types in each, and closes the second tab;
  `*_leave_flood` leaves for a second window during a flood whose first
  line is still playing when the switch lands (a slow switch fails as a
  harness error), types in the second window, and returns, the rest of
  the flood finished while away and not spoken. A second
  Windows Terminal window or tab is handed to the harness's running copy,
  which must own it; the tabs scenario turns `confirmCloseAllTabs` off.
- Footers (`scenarios/terminal_status_bar.rs`): three lines written
  above a footer, read with Verbatim+End before and after it changes. No
  scenario floods above a footer that a read must find while output
  arrives, because such a read can leave the footer out
  (`books/dev/src/explanation/design/terminal-model.md`, "Limits").

## Other modules

- `agent_client`: `AgentClient`, a typed client for
  `verbatim_agent::protocol` ([verbatim-agent](verbatim-agent.md)), past
  its `Hello` handshake (`connect`). Its methods map one to one onto the
  agent's requests:
  - Processes: `launch_process`, `launch_with_stdin`,
    `launch_minimized_with_stdin` and `write_stdin`,
    `launch_verbatim` (with the foreign terminals named for Verbatim to
    ignore), `launch_minimized`, `launch_without_foreground_right`,
    `launch_console`, each returning a `Launched` (the pid, and whether
    Windows let the agent allow it the foreground); `kill_process`,
    `end_launched`, `child_processes`, `job_exits`, `wait_for_exit`,
    `wait_for_job_empty`.
  - Windows: `set_foreground`, `wait_for_window`, `minimize_all`,
    `foreground_info`, `close_windows`, `close_window`,
    `close_process_windows`, `record_windows`,
    `wait_for_new_windows_gone`, `close_abandoned_windows`,
    `take_foreign_terminal_windows`, `wait_chains`,
    `process_diagnostics` and `runner_load` (the wait chains of windows'
    and processes' threads, a launched process's processor time, modules
    and minidump, read within 60 seconds, and the machine's load, which a
    launch whose window did not open in time sums up in its failure and
    writes to `wait-chains.txt`, `launched-process-<pid>.txt` and `.dmp`
    and `runner-load-launched-process-<pid>.txt`, the runner writing them
    for a launch that fails before the scenario exists; every failed body
    records the load too, as `runner-load.txt`,
    `Scenario::record_runner_load`).
  - Accessibility reads: `focused_element`, `focus_by_automation_id`,
    `name_by_automation_id`, `controlled_items`,
    `key_toggled`, `screen_reader_flag`, `local_clock`,
    `wait_for_job_process`, `edit_character_position`,
    `uia_character_position`, `switcher_items`, `caret_offset`,
    `focus_named`.
  - Input: `send_keys`, `press_key`, `release_key`, `type_text`,
    `send_keys_paced`, `repeat_key`, `type_text_paced`, each returning the
    harness number of its last input.
  - Files and events: `write_file`, `delete_file`, `read_file`,
    `copy_file` and `read_whole_file` (in chunks, to a file or into
    memory), `list_files`, `list_folders`, `delete_folder`,
    `wait_for_file`, `create_event`, `wait_for_event`.
  - `session_info`, and `open_control_tunnel`, which relays Verbatim's
    control-plane pipe over the connection and hands back a ready
    `verbatim_control::client::Client`.

  Every request that waits on the agent's side is read with a timeout
  ten seconds longer than its wait, set on the socket handle replies are
  read from, so a failure is a named timeout; for `minimize_all` the wait
  is the agent's longest answer, `minimize_all_limit`, the taskbar's limit
  and two waits of the timeout given. A request whose answer cannot be
  read, or that the agent closed the connection before answering, fails
  naming the request, its id and the read timeout, and an error the agent
  answers with reads as the agent's error, not as an unexpected reply. A tunnel reads with
  `CONTROL_REPLY_TIMEOUT` (30 seconds, the agent's own hang bound), so a
  slow reply to a request such as `DumpRecorder` is not a failure; a
  tunnel subscribed to events reads with `CONTROL_POLL_INTERVAL` (2
  seconds) once its subscribe is answered, so its reader can check its own
  deadline. The speech tunnel has no read timeout once subscribed: its
  reader thread's read ends when a frame arrives, or when dropping the
  collector shuts the connection down (`Sender::shutdown`), and the drop
  joins the thread.
- `timeline`: gestures and keys pressed, typed text, and speech (queued,
  audio started, ended), saved whole in time order, and printed on
  failure with each earlier step shortened to one line. It also holds the
  declared differences from NVDA (`push_deviation`) and, in compare mode,
  NVDA's other events, the harness's notes, and the steps.
- `nvda` and `compare`: compare mode, above.
- `windows_terminal`: the Windows Terminal the terminal scenarios drive,
  kept apart from the machine's own. `prepare(stage_dir)` makes sure the
  official portable release, pinned to `VERSION`, is unpacked in `FOLDER`
  under the stage with a `.portable` file next to `EXECUTABLE`,
  downloading it with Windows' `curl.exe` from GitHub for the host's
  architecture (x64 or ARM64), checking its pinned SHA-256, and unpacking
  it with Windows' `tar.exe` only when the folder's stamp does not name
  that hash. Portable mode keeps settings in `SETTINGS_FOLDER` inside it.
  Local staging (`scenario::stage_directory`) calls it, as does
  `cargo xtask windows-terminal`, which CI runs before the suite.
