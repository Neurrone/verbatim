# The testing standard

Every test in Verbatim meets this standard: unit tests, the real-API matrix, and the end-to-end scenarios. A test that cannot meet it is redesigned, not weakened. Code review checks every test change against it.

Which test a fault gets is said under "Each kind of fault has one home", below.

The standard was set on 2026-10-07, after an audit found tests that passed without testing what they claimed: speech checks that skipped unexpected utterances, scenarios that accepted whichever of two applications a machine had, and tolerances that let real regressions through.

Two cost benchmarks are measurement, not tests, and are outside this standard's assertion rules: `crates/deterministic/verbatim-text/tests/terminal_cost.rs` (the terminal memory and reading rules) and legacy:old/verbatim-core/tests/terminal_cost.rs (the reducer's cost of a terminal's reads). Each is ignored, so no test run includes it, is run in a release build with `--ignored --nocapture`, and asserts nothing about the times. `measure_a_followed_events_local_calls` (`crates/verbatim-reader-live/src/platform/tests.rs`) is measurement under the same terms, ignored because it needs the desktop with another process's window in front.


## Three kinds of test

 The replay uses no real API, so real API behaviour is tested by a kind of test of its own.

- Replay tests: Verbatim's logic, with no desktop, over Verbatim's own recordings of its live runs in real programs, against its snapshot and live NVDA's reference speech ([how to run one](https://github.com/Neurrone/verbatim/blob/main/docs/porting/verification.md#replaying-a-recording); [ADR 0008](adr/0008-verification-without-recordings-of-nvda.md)). They catch logic defects and departures from NVDA's speech. They cannot catch a recording's wrong assumption about a real API.
- The real-API matrix: every batch step, read, event and action by UI Automation plain and remote, MSAA, window messages, IAccessible2, the Java bridge and Office's object models, each cell supported, planned or not applicable, with a build check. Its tests exercise Verbatim's `Platform` implementations against real applications and mockapp on a desktop, one targeted call or behaviour per test, with no Verbatim running: returned values, failures, timeouts, defaults, event timing and order, hangs, COM releases, remote programs on the real core against real providers (the contract suite), and application quirks. A difference from what recordings assume becomes a recorder fix or an entry in `books/dev/src/reference/uia-bugs.md`. GitHub runs them on every push, on its x64 and ARM64 Windows runners (the `api-matrix` job), all but the one test `.config/nextest.toml` leaves out with its reason; locally they run under the desktop rules. It also lists what Verbatim relies on of Windows beside the accessibility APIs, such as the keyboard hook and sound, each with the test that calls the real Windows. One that needs what GitHub lacks, such as a sound device, is run by hand and says so. A change that relies on a new behaviour of Windows that a user would notice adds its row.
- End-to-end scenarios: the whole of Verbatim on a real desktop with real applications, a full layer. They catch what only a live run shows, such as the title bar served by the MSAA proxy hiding a remote-program import failure (7f7bebb6), UI Automation events arriving before their subscriptions (4008991b), and Windows Terminal's second identity (1db3e261).

The three are tied together:

- Every live run captures its world and is replayed: live Verbatim's speech must equal the replayed Verbatim's speech ("Scenarios and recordings").
- A change that uses a new event or action of Windows adds its test to the real-API matrix at the same time.
- A real-API matrix test that finds an application behaving as no recording assumed adds that behaviour to the recorder.

### Each kind of fault has one home

A fault is tested in one layer, the cheapest that runs the real code in the real order, because each further test of it is one more to change with the code. A test in a second layer names a fault that the first cannot catch. The test named with a kind is one to follow.

- **Logic with cases that can be wrong:** a unit test of those cases, in the crate that owns the logic. `a_cut_is_at_the_best_end_within_the_limit` (`crates/deterministic/verbatim-text/src/pieces.rs`) has a line for each case, and no setup.
- **A declaration,** such as a table's row, a default, a phrase or an extension's rule: no test repeats it, because one that does fails only when somebody means to change it. What reads the declarations is tested once, and two that must agree are compared: `each_setting_is_on_one_page_or_has_a_reason_for_none` (`crates/deterministic/verbatim-settings/src/pages/tests.rs`) names no setting, so a new one edits no test.
- **A misuse that a type prevents:** no test, and so no `compile_fail` example: the type already prevents it, and each example costs build time.
- **A wrong decision, or order of events, in Core:** a scripted test of Core. `a_focus_during_the_wait_is_seen_at_the_next_pass_and_the_line_said` (`crates/deterministic/verbatim-core/src/tests/caret.rs`) tells Core of a focus at one moment of a caret key's wait, and asserts everything Core then does, in order.
- **A wrong assumption about Windows or an application:** the real-API matrix. `delivered` (`crates/verbatim-api-matrix/src/uia/event_uia_focus.rs`) moves the focus in mockapp, and asserts what the product's own registration hears.
- **Threads, pipes, crashes and restarts:** a test with whole processes. `a_core_that_ends_before_its_quit_is_heard_does_not_come_back` (`crates/verbatim-guardian/tests/guardian/judged.rs`) forces a rare order by holding one thread, with no sleep.
- **Wrong speech in a real program:** an end-to-end scenario. `text_box_keys` (`crates/deterministic/verbatim-core/src/features/editable_text/scenarios/`) is one straight sequence of keys, each step ended by where the caret is.
- **A recording that does not reproduce its run:** the replay of that run, which needs no test written: `cargo xtask ci` replays each recording kept beside its scenario.

## One target, one code path

A test runs against one fixed application and exercises one backend. Nothing about what it runs against, or what it expects, depends on the machine.

- Win32 and MSAA edit controls are tested in a Windows Forms text box the harness creates, which behaves the same everywhere. The rich text box of Windows Forms, beside it, stands for rich edit controls; the harness does not create it yet, and gains it as [the text phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/text.md) reads them.
- Changes on a focused classic control are tested in Windows' Folder Options, which is left with Escape so that no setting changes.
- UIA documents are tested in Windows 11 Notepad. Those scenarios are local-only (`VERBATIM_E2E_SKIP_LOCAL_ONLY`), since GitHub's Windows Server runner has classic Notepad instead.
- Editing behaviour is covered against both: each editing scenario exists once for the Windows Forms box and once for Windows 11 Notepad. Formatting, such as spelling errors, has tests of its own.
- Terminal behaviour is covered in both terminals: each terminal scenario exists once for Windows Terminal and once for the console host, and asserts the program that owns the window.
- Scripted providers are tested in `mockapp`.
- The mapping of ARIA and HTML to Core's roles, states and properties is tested in the API matrix, by one table whose rows hold the HTML and the exact facts expected, in Chrome and in Firefox. It asserts no speech.

A test never falls back to another target when its own is missing, and never chooses its expectation from what the application answered. When a target is missing, the test fails.

### One target, one scenario

Where a behaviour is tested in two targets, each target has its own scenario file, with one straight sequence of steps, and its own snapshot. Nothing chooses a step or an expectation by target, so reading one file and its snapshot tells exactly what it does and expects.

A behaviour joins the scenario that already covers its target, and gets a scenario of its own only where none fits, because each scenario takes desktop time at every run and has a recording to keep.

## Web pages

- A test page is local HTML, served by a local server the test starts, and loads nothing from the network, so what it says does not depend on a site or a connection.
- Browse mode has four end-to-end scenarios, three in Chrome and one in Firefox, listed in [its phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/browse.md#verification).
- Edge has scenarios for its address bar and for the caret in a page's text; browse mode in Edge and WebView2 hosts is covered by the API matrix alone, because they share Chrome's engine.
- Browser versions are not pinned, because users' browsers update themselves too.
- No other screen reader runs during a test, because one changes what the browsers answer ([ADR 0013](adr/0013-the-helper-in-applications.md) has what NVDA's file name alone changed). NVDA's reference run of a scenario is a run of its own.
- In Firefox a test waits for the page's text, not only for its children: the children can come first, with empty text, and a test that went on then read a page with no words.

## Exact assertions

- An end-to-end scenario's expected speech is its snapshot, `snapshot.txt` in the folder beside the scenario file. Each step's speech is held to it whole: every utterance in order, with its exact text and how it ended, and nothing else. There is no substring matching, no "any of these", no optional utterance and no skipping. An empty utterance and a sound played on its own count too.
- Where NVDA's two reference runs differ because the application varied, the snapshot may hold what Verbatim says for each. One of the two must then fit the whole run, not a different one at each step.
- `cargo xtask scenario accept <name>` writes the snapshot from what Verbatim said, beside what NVDA said. It is never accepted unread: each line comes from what NVDA was heard to say, from a cited line of NVDA's pinned source, or is Verbatim's own by a recorded ruling ([the orchestrate skill](https://github.com/Neurrone/verbatim/blob/main/.claude/skills/orchestrate/SKILL.md), "Design"). A changed snapshot is reviewed as a change of behaviour.
- Speech is never discarded unchecked. A step ends on the evidence its file names, once Verbatim says it has handled the input and is idle. What is said later counts in the next step, which it then fails, and after the last step it fails the scenario. Two spans are compared with no snapshot: what is said before the first step, as the reader starts and the fixtures open, of which the start sound and the recording's announcement are asserted and the window's title is waited for; and what is said as Verbatim quits, after the last check that nothing more was said. A `check dump` run is checked once more, after its dump.
- Startup speech is asserted by Core's startup unit tests. An end-to-end scenario asserts the focus at startup only where its fixture placed the focus before the reader starts, never on the desktop as the run found it, since what has the focus there depends on the machine's icons.
- Speech that varies from run to run because of an application's own timing is removed from the scenario, by waiting for evidence that the race is over or by leaving that span out. A scenario that can do neither goes to Dickson.
- A mismatch is reported with the expected and actual sequences, escaped, and the first difference.
- What a test's own input produces is asserted exactly: a count is a number, not a bound, and state is compared whole. Of what ordinary work changes, such as the shipped files, the ported rules, the staged programs or what Core supports yet, a test asserts the property each member has, never their number, their list or their greatest value, because whoever changes them edits the number and it finds nothing.
- A test's expectation is fixed before it runs. It never reads Verbatim's answer to decide what to expect next; when it needs the system's state, such as a lock key's, it reads that state independently first.
- Reducer tests assert every effect an input produces, not only the first.

## Waits are for evidence

- No fixed sleeps, polling loops, retries, or "wait until quiet" in place of evidence. Every wait names the event or reply it waits for. `cargo xtask ci` fails on a fixed sleep or a retry counter in test code.
- Evidence that Verbatim has handled an input comes from Verbatim: the harness numbers every key it injects, and Verbatim reports each number once everything the key caused is queued. Evidence about an application comes from the specific event Core receives, never from a period of silence.
- A race in what a test compares is removed by waiting for evidence that it is over, or by leaving that span out of what the test is about, never by listing the orders it can take or by running again to capture a rarer one, because a builder ran a scenario again to find an opening's rarer order that a GitHub run would meet first.
- The evidence a wait names implies the state the next step needs, and is the thing itself wherever Verbatim reports it: the prompt's text as Verbatim read it, not the caret on the prompt's row, which Windows Terminal reports before it writes the text. Reason: 28 test fixes in a month were waits on evidence that can be true before the state is.
- A wait also ends at once, as a named failure, on evidence that what it waits for cannot come: the focused element lacks the pattern the step needs once its focus is reported, the process or window it watches has ended, the reply it waits for was refused. A bound only catches a hang, and a run that reaches one is a defect to explain, because a measurement's every run waited out a 30-second bound on a text pattern the fixture no longer exposed (2026-12-19).
- Every wait in the agent or the control plane ends before the client's read timeout, so a failure is a named timeout on a live connection, not a broken one.
- A test does not time, or bound tightly, anything that goes through a read the Desktop Window Manager answers, such as a window's title-bar information, which the MSAA proxy reads: it can fall seconds behind whenever windows are made or destroyed anywhere in the session (`books/dev/src/how-to/troubleshooting.md`).
- Response times are asserted. Each step has a budget from event to queued speech and from event to audio, set from measurements; a long timeout only bounds a hang and never stands in for a budget. Budgets are enforced by default in local runs, and on GitHub's runners an explicit setting turns enforcement off, so the numbers there are recorded but not enforced. This is decided but not yet built: today the suite records the latency of each utterance and asserts none (`SpeechCollector::latency_rows`, `crates/verbatim-e2e/src/speech.rs`).
- No tolerances that let a regression pass. Where a measurement varies by machine, such as the terminal flood's slowdown, it is recorded for trends rather than asserted with a loose limit.

## Failures are never hidden

A test known to fail is listed with its cause and fix in [the known failures](https://github.com/Neurrone/verbatim/blob/main/docs/flaky-tests.md); it is not skipped or loosened to pass.

- A skipped test is reported as skipped, never as passed.
- Cleanup closes what the test opened, by process ID or by its window, and fails the test when it cannot. When the test started the program, the process that owned the window must exit. Nothing is killed by image name.
- Any of Verbatim's own processes that exits unexpectedly during a scenario fails it, and the crash dump, when crash dumps are configured, is kept with the scenario's artifacts.
- A line in any of Verbatim's logs that states a defect of Verbatim's own, a panic or a message such as an answer that did not decode as its request's reply, fails the scenario after its body, naming the line (logged by `defect!`, `crates/verbatim-e2e/src/artifacts.rs`); a warning about an application misbehaving does not. Reason: such defects passed unnoticed behind speech that came out right.
- Errors are never swallowed. Failure artifacts (timeline, logs, recording, dumps) are always kept, and losing one is itself a failure. A recording that cannot start or finish is a failure too.
- No test is `#[ignore]`d without a recorded decision, and an ignored test's behaviour is covered elsewhere.
- Everything a demonstration shows is covered by a test.

## Tests exercise the real code

- A test, and any process it starts to help it, uses the product's own function, options and check, never a copy of them or a stand-in for one of Verbatim's own components written for the test, because a copy goes on passing when the product changes. One exception is a test of a crate's own rules where that crate cannot depend on the real part; the stand-in's docs name that crate, and the real part has tests of its own. A stand-in for a device of Core's shell is allowed where the real one needs the desktop or another process; its docs name each test that needs it and why.
- A failure path is tested by making the real operation fail at a fault point placed just before it (`verbatim-faults`, [its root docs](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-faults/src/lib.rs)), so the code takes the path the real failure takes; the test selects the one call that fails, and the point must fire exactly as often as armed. Fault points are compiled only into the unit tests of the crate that places them.
- Each `None` or `Err` arm a change adds for a failure outside Verbatim's code is tested through a fault point, and each rule a change adds over a fact with another writer is tested with that writer's input, because the tests of the 2026-11-27 audit's origins pinned only the sequence each change was about.
- A test is removed only once the cheaper test that replaces it passes on the same behaviour.
- What a test's documentation says it checks is exactly what it asserts.
- A generated test drives the real shell or the real commit path, never a hand-written stand-in for it. Reason: a stand-in is a second description of the shell, and it was wrong twelve times, once hiding a product defect.
- Every test, gate and tool is seen failing once before it is trusted: the commit that adds it, or its report, shows the failure it catches. Reason: sixteen fixes in a month were tests that could not fail, among them an `xtask` whose every command exited 0.

## Generated tests

The design's state table is written before any generated test's model, and modelling starts once Dickson has answered the table's cells in his areas. The model compares the mechanism after every step with the reference model; the world generates what real applications send and uses none of the code's rules; the model has no exemptions or skipped comparisons; it runs against a prototype before the build is approved, and every seed must pass. A disagreement the builder believes is the model's fault stops the build for a decision, and a later change to the model is its own commit, reviewed on its own, or checked by the parent on its diff when it is a few lines. The model's author changes nothing beyond its brief; a rule it believes is needed stops the work for a decision, as a builder's does. A generated test covers interactions whose combinations matter; a single rule or fixed sequence gets a hand-written test, and the review weighs the model's size against the code it tests.

## The harness does not change what it measures

- The harness injects only the input the scenario is about. It never taps keys, or uses Alt+Tab, to bring a window forward; a window that refuses the foreground fails the test. Even where switching windows is what a scenario is about, as in the two-window scenarios, the harness brings the window it opened, found by its title marker, to the front, as clicking its taskbar button does and as NVDA's system tests do with `SetForegroundWindow` (`ScenarioRun::bring_window_forward`). Alt+Tab goes to the most recently used window, which the harness cannot predict, so it could reach a window the scenario did not open. One exception, the empty mouse event: when Windows refuses the agent the foreground, the agent sends one mouse event with no movement and no click, once, and asks again; the run fails when the window is still not in front after the second request. Only the program that sent the last input may set the foreground, and no reader hears that event.
- Every scenario starts from the same state: all windows minimized to the desktop, whether the run is recorded or not. Recording and other instrumentation change nothing else about the desktop or the load a run sees. The one exception is what the agent does to remove its own effect on the run: it follows the focus by one handler, registered as the scenario starts and before any screen reader does, and holds the scenario's windows' UI Automation elements from before Verbatim's launch, because a new connection of its own to an application waits 3 seconds behind Verbatim's queued remote operations ([A new connection fails while another process's remote operation is queued](uia-bugs.md#a-new-connection-fails-while-another-processs-remote-operation-is-queued)).

## The crates on a reducer's path

A replay or a generated case must depend only on its inputs, and every project that built a simulation reports leaks of exactly this kind. So the crates on a reducer's path allow no hash map or set, no clock, no randomness, no thread, no environment, file, process or network call, no minted trace id, no call during a transition and no floating-point function from the platform's library. The tier check (`xtask/src/tiers.rs`) derives the set from the dependency graph, with `verbatim-input` listed beside the reducers, and listed alone, without what they reach, `verbatim-core-shell-logic`, because `verbatim-speech`, which it reaches, stays outside, and `verbatim-recording-line`, the line format it names. `verbatim-speech` stays outside the rule: it runs after the reducer, and its maps are only looked up. One file of it is held to the rule: `thread.rs`, speech's turn, which the replay runs too (`HELD` in `xtask/src/ownership/determinism.rs`).

How the rule is enforced:

- The covered crates, and no other, are in `crates/deterministic/`, whose one `clippy.toml` disallows the types and methods.
- The ownership scan (`xtask/src/ownership.rs`) keeps the crates there, none with a `clippy.toml` of its own, forbids silencing the lints outside its listed exceptions, forbids the whole modules that Clippy names function by function, and forbids `tracing`'s `enabled!` family and `proptest`'s macro and default configuration.
- The tier check holds each covered crate's direct third-party dependencies to an allow-list.

What the rule means in code:

- `BTreeMap` and `BTreeSet` everywhere on the path, and a fixed-hasher map only where a measurement shows a cost that matters, named with its figure; none is taken. Reason: one kind of map leaves no key classification for review, so Clippy can enforce the rule whole. The terminal alignment's five lookups by row hash are ordered collections too, accepting 12 to 62% more time on those lookups' cases than fixed-hasher maps because the simpler code is preferred (`books/dev/src/reference/performance.md`).
- Times and trace ids are inputs: microseconds on the run's shared clock, never an `Instant`, and a trace id carried by the input that caused the work, `verbatim_protocol::peer::fixtures::TRACE` in tests that read none. Reason: an `Instant` cannot be recorded or generated.
- A reducer is pure with calls as its effects: a local read it needs is an ask, an effect answered by an input.
- Each generated case runs twice from a new owner and the two effect sequences are compared by their `Debug` text, which is ordered because every map on the path is ordered.

A third-party crate the covered crates call gets the same check when it is added to the allow-list and when a version change is reviewed: the functions called from the path, and the dependencies they reach, are read from source for a randomly seeded hash map whose order reaches a result, a clock, randomness, a thread, the environment or a file, and global mutable state that changes a result. Verdicts, at the versions in the lock file on 2026-11-01:

- `jieba-rs` 0.11.0: deterministic. Its dictionary is embedded, its maps are `rustc-hash`'s fixed-seed maps, its trie's hash is fixed, and its thread-local scratch buffers are cleared for each call.
- `icu_segmenter`, `icu_normalizer`, `icu_properties` and `icu_locale_core` 2.2.0: deterministic. Their data is compiled in, and the word segmenter's LSTM computes with `core_maths` over the pure Rust `libm`, so x64 and ARM64 agree.
- `unicode-width` 0.2.2: deterministic, static tables.
- `serde` 1.0.228: deterministic; its hash map impls are reached only by hash maps, which the covered crates have none of.
- `serde_json` 1.0.150: deterministic while its `preserve_order` feature is off, which nothing enables.
- `vte` 0.15.0: deterministic while its `ansi` feature, the one with a clock read, is off, which nothing enables.
- `toml` 1.1.2, with `toml_parser` 1.1.2, `toml_datetime` 1.1.1, `toml_writer` 1.1.3, `serde_spanned` 1.1.1 and `winnow` 1.0.4: deterministic. Its table is a `BTreeMap` (`toml`'s `src/map.rs`), and with the `preserve_order` feature, which nothing enables, would keep the order of the file. Their atomics (`src/de/parser/debug.rs`, `toml_parser`'s `src/debug.rs`) and `winnow`'s read of the environment (`src/combinator/debug/internals.rs` 295) belong to their `debug` features, which nothing enables.
- `tracing` 0.1.44: its dispatcher is global state that decides only whether an event is written, so the scan forbids asking it whether one is enabled.
- `proptest` 1.12.0: deterministic as called, from `random_config()`, which fixes the seed and turns off failure files; its default configuration reads the environment, so the scan forbids it.

Limits: the verdicts on `serde_json` and `vte` rest on features nothing enables, which `workspace-hack` could unify in, though neither would make a result depend on anything but its input; a `tracing` field with a side effect would make the logic depend on the subscriber, which is a review rule; and the idle barrier and the GUI's lifecycle stay outside the covered crates.

A failing generated test or enumeration prints its smallest failing case as a line ready to paste into its test's list of fixed cases (`fixed()` where the cases kept are failures, otherwise `found()`), in that test's own notation, with the command that runs that list and the command that runs the failing test again. A proptest case is the one its runner shrank to; an enumeration walks each depth in turn, or keeps every failure, so the case printed is one of the shortest. An enumeration that always tries every case keeps no such list, since each run tries the failed one again. Reason: a failure becomes a fixed case by pasting one line, with no hand translation from a `Debug` dump.
