# CLAUDE.md

## How work is done

For every change:

1. **Find the rules.** List Dickson's rulings, ADRs and parity entries that apply. Plan in a few lines in the session's scratchpad: what changes and what it replaces.
   - Every claim about the code is checked with a grep or a test before it is written down.
2. **If it copies or records what NVDA does,** run `tools/nvda-headless/trace.py` over a recording of it made from the real application, and read the NVDA functions it names. Until there is one, read NVDA's source: a hand-written world only tests the replay tools, because its author's guesses would pass for NVDA's behaviour (Dickson, 2026-12-04).
   - A claim about NVDA cites its pinned source under `nvda/` or a capture already made, or is left out.
   - A straight port follows the porting guide, `docs/porting/readme.md`.
3. **If it changes who owns or writes a fact, or the states something can be in, or is complex work beyond NVDA,** write a design with the tables in `REVIEW.md` ("Reviewing a design"). A separate agent reviews it before any code is written. Otherwise, skip this step: a straight port that uses only the records in the state plan changes neither.
   - The design states the speech in each sequence it changes; a table of the states it adds and what each rule does in each; what the replaced code did and said, and what other code relied on it for, each mapped to new code, a test or a ruling; and its size against NVDA's lines for the behaviour, a figure to report, not a gate.
   - A claim that no fact is held twice, or that a process sees what it decides on, is made only from the tables, never from memory, because such a claim made without them let the caret key sent by an outpost through (Dickson, 2026-12-04).
   - It gets one review, which checks it against the code, NVDA's pinned source and the rulings and adds no requirements. Its findings are fixed once and the build starts, and a point the designer and reviewer cannot settle in one more exchange goes in the report.
4. **Choose the tests** from the rewrite's verification strategy (`docs/design/rewrite/design.md`, "Three kinds of test") before writing the code.
   - Verbatim's behaviour is tested by replaying recordings of real applications, real Windows behaviour by the API matrix, and the whole product by end-to-end scenarios. Unit tests are for logic that needs no recording. The simulator gains no new rules, scenarios or jobs and is only kept compiling and passing, because it missed the significant bug in the shared code's first step (Dickson, 2026-12-05). No recording or stand-in application is written by hand; a crash or a hang is a step in a scenario.
   - Speech a change alters is recorded from NVDA before its expectation is written, always twice, with only one screen reader running at a time; where the two runs differ, NVDA's source decides and the test says so. Only this machine runs NVDA, so a batch's NVDA runs come first, one after another, and headless work runs alongside.
   - `cargo xtask nvda compare` is an exploration tool for drafting expectations against NVDA; it is never run in CI and its output is never committed or checked (`books/dev/src/how-to/nvda.md`, "Comparing a scenario").
5. **Build it,** running its crate's tests and replaying the recordings it touches.
   - A builder writes from the design, never from an experiment's code. Before deleting code it lists what other code relied on it for, with a test for each that passes on the old code first, and every doubt it has becomes a test or goes in its report, because a deleted function's unique numbering was still relied on (Dickson, 2026-12-04).
   - Fix root causes: never hide a race or failure with a retry, a sleep or a mechanism added for that one failure; a workaround needs evidence that the proper fix is not enough and is documented as one. A workaround that needs a paragraph of justification is wrong code (Dickson, 2026-12-03).
   - Judge every change on wake-ups, calls into other processes, locks and processor time on the event and speech path as well as latency; an allocation, a copy or a local call is no cost to design around unless a measurement shows it matters.
   - Measurements are made where a change could pass a performance budget, and at a phase's end.
6. **Once per batch of related changes,** such as one extension's commands, run `cargo xtask ci`, have a separate agent review the batch as `REVIEW.md` says, fix the findings, and run `cargo xtask ci` again. An item's time is the batch's time over its items.
   - A change that needs step 3's design is left uncommitted and reviewed without its builder seeing the review. A significant bug is one a user could notice, or a fact that is out of date, held twice, or decided by a process that cannot see it. It stops the work: read the builder's transcript for what led to it, decide what would prevent that kind of bug (the code, its types, its tests or this process), make that change, revert the attempt, and let a fresh agent try again (Dickson, 2026-12-04).
7. **Finish the batch.** Run its one to three end-to-end scenarios three times each, push, and read GitHub's finished run, triaging each failure before the next push.
   - Local end-to-end runs are made only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions; other changes rely on replay and GitHub's run. Never run a family or the full suite locally, and at most 20 runs of one scenario when judging a fix, because GitHub runs the suite on every push.
   - A failure is matched to `docs/flaky-tests.md` and its artifacts read, naming the process or code responsible, before it is rerun or called environmental. A scenario failing for a known outside cause is fixed, deleted, or listed with the phase that removes the cause; local-only is the last resort, with its reason.

When to stop: a mechanism's fixes are counted across review rounds and builds, and at its second the question is whether it should exist, not how to patch it (Dickson, 2026-12-04). A build stops and reports when its mechanism needs a third fix to its design (a fix to tooling or tests does not count), when a review's must-fix contradicts a ruling of Dickson's, or when one of his decisions ("Who decides") comes up. It never stops for a budget, a missing capture or a count of review rounds.

Agents:

- A brief says how steps 1 to 4 apply to its task. It names the files and sections to read first rather than whole documents, names its output and limits, and asks for a short report; a builder of one part of a large design gets a file holding only that part, with its choices settled, because two builders filled their context reading whole documents (2026-12-05); a subagent whose brief cannot work stops and reports rather than improvising.
- An agent starts a command longer than two minutes in the background and ends its turn until it is woken (`books/dev/src/how-to/troubleshooting.md`), because polling for a finished check cost a builder ten minutes (2026-12-05).
- Reviewers always run on Opus; a porter may run on Sonnet only for a straight transcription of NVDA's source through the porting guide, and all other work, Verbatim's own code and the terminal included, runs on Opus. An item's third attempt starts a fresh agent with a note of the approaches that failed (Dickson, 2026-12-03).
- Each lane builds in its own copy of the project with incremental builds on and `CARGO_BUILD_JOBS=2`, at most two building lanes at once; a subagent inside a lane builds in its lane's tree, or in its own worktree with `CARGO_INCREMENTAL=0`, deleting that target directory when done. Keep the C: and F: drives above 15 GB free.
- No git command may let parallel agents destroy each other's work: no `reset --hard`, `checkout --`, `clean` or `stash` in a tree another agent uses (Dickson, 2026-12-03).
- Lanes are separate sessions Dickson starts, each in its own copy of the project, with no lead session; one session alone is always allowed. A lane starts by pulling `origin/main` and reading [`lanes.md`](lanes.md), claims the crates, folders and desktop time it needs by committing it, and releases a claim in the commit that lands the work; a rejected push means another lane claimed first. Every lane may write memory: one fact per file, and `MEMORY.md` re-read just before each edit, changing only the lane's own lines.

The desktop:

- The agent that writes a desktop script runs it; one agent at a time holds the desktop, claimed by its lane in `lanes.md` and named in its brief, until it reports and the claim is released.
- Never touch the terminal running the session: send input only to a window you have verified by its title, never press Alt+F4, and never stop a `WindowsTerminal.exe` process, which hosts every terminal window, so stopping it closed the session's own terminal (2026-11-21). Close a window you opened by its own handle with `WM_CLOSE`.
- Recurring traps of the desktop, PowerShell and the harness are written once in `books/dev/src/how-to/troubleshooting.md`, and briefs point there.
- Clean up: stop the processes you started, remove merged worktrees, and release held keys.

Studies, reviews, design drafts and run logs stay in the session's scratchpad; `experiments/` holds only evidence a standing decision cites. A new rule replaces or merges an old one and names its incident in one clause.

## What this repository is

Verbatim: a screen reader for Windows 11 (x64 and ARM64), written in Rust.

- `books/dev/src/explanation/architecture.md` — decisions of record, read this before proposing any design or implementation work.
- `docs/roadmap.md` — the rewrite's phases in order, each summarised with a link to its file in `docs/roadmap/`, which lists every NVDA item and piece of work in that phase as checklists.
- `docs/porting/readme.md` — the porting guide: how each NVDA pattern is written in the rewrite, the state plan, the don't-translate list and the port markers. Read it before porting any NVDA behaviour.
- `books/` — the documentation published to GitHub Pages, one mdBook per book, each arranged after Diataxis (tutorials, how-to guides, reference, explanation): `books/dev/` the Development guide, `books/extensions/` the Extensions guide, `books/user/` the User guide. A page joins its book's `SUMMARY.md`, and names anything outside its book, an agent-only document included, by its full GitHub address, because the site carries nothing else (`cargo xtask docs` checks both).
- `docs/` — the working documents only agents read, never published: the roadmap, the design records of work not yet built, the parity ledger, `docs/nvda/` and the flaky-test list. `docs/readme.md` is the index of both, with reading paths; `books/dev/src/reference/glossary.md` defines Verbatim's invented vocabulary.
- `books/dev/src/reference/crates/` — the reviewer's guide to the implemented crates, one file per crate (`books/dev/src/reference/crates/readme.md` is the index): what each does, its public API, and how the intricate parts work. Keep the file for a crate current when its public API changes.
- `books/dev/src/how-to/readme.md` — how to actually drive this project, with the interactive-session rule and an index of the guides beside it in `books/dev/src/how-to/`: setup, `verbatim-inspect` against a running instance, `mockapp`, measuring, the end-to-end suite, NVDA captures, and the traps that cost us time (`troubleshooting.md`).
- `books/dev/src/reference/testing.md` — the testing standard every test must meet: one fixed target and code path, exact assertions, waits only for evidence, and no hidden failures. Read it before writing or changing any test, and check every test change against it.
- `books/dev/src/reference/test-coverage.md` — every gesture and user-facing feature, with the tests that cover it at each level and the gaps still open. Update its row when adding or removing a gesture, a user-facing feature or a test.

`nvda/` is the NVDA screen reader vendored as a git submodule **for reference only** (IA2 IDL under `nvda/include/ia2`, app modules under `nvda/source/appModules`, design docs under `nvda/projectDocs`). Never modify anything under `nvda/`; Verbatim is informed by NVDA but not constrained by its architecture.

## Writing conventions

All documentation, comments, and commit messages in this repo must read well with a screen reader, in both rendered and source form:

- No ASCII-art diagrams, box drawings, or arrow chains.
- Documents describe the present. When a mechanism changes, replace its description rather than appending a dated note or keeping the old text beside the new; history lives in git and the commit messages. A decision of record states the decision as it stands, dated when it was made, with no amended-on line. A rule that exists because something went wrong keeps one sentence of why, not the narrative. A superseded design record is archived or deleted, never kept in place with a banner.
- Design documents state the current model, its rules each with a brief reason, its limitations, and the important performance figures such as latency and memory; evidence lives in `experiments/` and history in git, so that a document stays short enough to be read whole. Once its work is built, a design document becomes two: an explanation of how it works today in `books/dev/src/explanation/design/`, with no alternatives or history, and a numbered decision record in `books/dev/src/reference/adr/` with the problem, the options weighed and why each was taken or rejected, the decision with its date, and its limits; the mechanism's details stay in the crate guide (Dickson, 2026-11-07).
- Each rule, mechanism and figure is written in one place, and other documents point at it: a behaviour in its explanation page, NVDA's behaviour and the ruled differences in its parity entry, a decision and its limits in its ADR, a mechanism in its crate guide, and a figure a test pins in that test, which `books/dev/src/reference/performance.md` names rather than copies; a cost goes in that ledger only when it is on the event or speech path or was measured to be slow. Because the dialog wait's ending rule is written in nine places, one behaviour changed 11 to 16 documents, and four ledger figures drifted from the tests that pin them (Dickson, 2026-11-20).
- Reports define any invented term on first use or avoid it, lead with the required decisions

## Who decides

Claude decides everything except the items below. It records each decision where the decision lives, as "(Claude, <date>)", and lists it in the build's report so that Dickson can reverse it. Dickson decides these, and only work on that one item waits for him (Dickson, 2026-11-21):

1. Public contracts: the extension API, the settings file format, the control and Remote protocols.
2. Trust boundaries: what is sandboxed, what extensions may do, UIAccess and secure screens.
3. Which process or thread runs which work.
4. A new kind of request, reply, text operation, waiting request or queue hook in Core's protocol (ADR 0003, "A new command adds no kind of request").
5. Scope and order: what each phase includes, the phases' order, and any new scope added to the roadmap or a phase file.
6. Adopting or replacing a major dependency, and licensing.
7. This file, `REVIEW.md` and `books/dev/src/reference/testing.md`.

What users hear: matching NVDA needs no decision. A difference from NVDA, including one kept because matching would need new state, is built, listed in the report with NVDA's speech beside Verbatim's, and recorded in the parity ledger as pending until Dickson approves or reverses it. A budget overrun is reported the same way. A decision he took keeps "(Dickson, <date>)", and none is written as his before he gives it. When something waits for him, the session carries on with other work and never blocks on a question.

## Design principles

Every design brief and review checks these; the ownership refactor (`books/dev/src/explanation/design/ownership.md`) records the history behind them.

- A decision is made by a process that sees, in order, every fact it depends on. A design lists each decision made outside Core with those facts and who sees them. A reader deciding from its own last read, where the fact is Core's or another reader's, is guessing: a guess that can only cost calls is allowed and marked as one; a guess that can change what is spoken is not built, and Core never corrects a reader by asking it again, because the readers' ancestry cache needed Core's check, a live re-read and an ordered queue (Dickson, 2026-11-10).
- One owner and one representation per fact: logic is a pure reducer with calls as its effects, and no process or thread judges a copy of another's state; inside one reducer, a lifecycle is one explicit state value, a type whose variants carry the data valid in them, never a combination of flags, optional fields, stamps and lookups in other records. A design that adds a lock, a shared flag, a second writer or a copied fact says why the hand-off cannot be removed instead, because copied state judged in two places caused the focus pipeline rework's fix rounds. This holds inside one process as it does between processes: a second list, a copy in another record or a second module's flag for the same fact counts. A design's claim that no fact is held twice is checked with a grep, because build 3's design made that claim while Core's model and the text memory each held the owed history block.
- Make invalid states unrepresentable, and parse rather than validate: a state that must not occur has no way of being written, in a reducer's state as in a message between processes, and input is turned once, at the boundary, into a type that can hold only what is valid, so that no later code checks it again; a value that names something only within one message cannot be compared or used as a key outside it (Dickson, 2026-11-09 and 2026-12-04).
- Write no concurrency by hand: no raw pointers in posted messages, custom lock-free structures, or flags with fences; where a hand-off stays, use plain events, channels or locks, or a well-tested crate checked from its source, because each hand-written hand-off grew its own races, and the hook's went through four designs before it was deleted.
- Count the lifecycle states a design adds (re-dispatch, slots, holds, waiter tables, refused results) and have its review ask whether each can be removed, because the outpost reducer removed its races but its added bookkeeping produced all eight of its later defects. The design lists the waiting states, messages, timers and lifecycles held in two places that it adds and removes; choose the simpler design, and add a mechanism only to save calls, round trips, wake-ups or time after a measurement shows the simpler one misses a budget (Dickson, 2026-11-10 and 2026-12-04).
- A wake is decided by reading the state when the decision is made, never by assuming the other thread's state, because a push that skipped its wake when the lane looked busy lost wakes.
- A waiter on an event two conditions share checks its own condition again, and no test assumes only one setter, because the mixer's room test failed on GitHub's runner for that reason.
- A COM object is released only on a thread allowed to block, never on one that must stay responsive, because a release can call into a slow application.
- A loop never times a wake it will not act on, because the outpost's reducer spun at full processor time on a past wake.
- Every request and waiter has exactly one answer path, including after abandonment and re-dispatch, best a token whose drop answers it, because the settle waiters were lost twice that way.
- State about an owner (an outpost generation, an application's process, a terminal, a reading thread's application) lives in that owner's record, so its ending drops it; every stage of a lifecycle emits its ending, including stages before the peer exists; and a check against an ended owner's ids is tested.
- Where a fact can be both committed and in flight (applied and waiting, held, pending), the design names the two versions as separate facts, after NVDA's own split where it has one (its focus object and its last queued focus), and every rule says which version it judges.

### The principles in code

Each pair shows a wrong shape that has reached a build here, and the right one. The names are illustrative where the code has no such type.

A field repeats another field of the same record, because the focus record's first build held the focus's identity twice (2026-12-05):

```rust
struct Live { identity: Identity, line: Vec<LineEntry> }  // wrong: line[0] also holds the identity
struct Live { line: Line }                                // right: Line { focus: LineEntry, ancestors: Vec<LineEntry> }
```

A lifecycle written as flags and optional fields:

```rust
struct Watch { started: bool, ended: bool, ticket: Option<Ticket> }  // wrong: started and ended can both be true, or a ticket can stay after the end
enum Watch { Starting, Live { ticket: Ticket }, Ended }               // right: each state carries only what is valid in it
```

A copy of a fact that another process or record owns, judged later:

```rust
self.last_focus = core.focus().identity().clone();   // wrong: a feature's copy goes stale at the next commit
if focus.is(&event.identity) { .. }                  // right: judge the owner's value at the job's turn
```

A value that stands for a miss, because a theme index of 0 saved over the user's theme:

```rust
let pid = read.process_id().unwrap_or(0);            // wrong: 0 looks like a process
enum Pid { Known(NonZeroU32), NotReported }          // right: the miss is a variant
```

A request with two answer paths, or none once it is abandoned:

```rust
waiters.insert(id, tx); /* answered by the reply, and again by a timeout */   // wrong
let reply = Reply::new(tx);  // right: one token, whose drop answers "abandoned"
```

A late result kept by a record that does not own its subject:

```rust
cx.call(&event, plan).keep(|core, t| core.features.x.pending = Some(t));  // wrong: outlives the focus it was about
cx.call_focus(&focus, plan).keep_for(&focus, ..);                          // right: the focus's commit drops it
```

## NVDA provenance

The crates fall into three kinds, each listed in `xtask/src/tiers.rs`, where a new crate is classed. The platform-neutral crates, which are `verbatim-model`, `verbatim-speech`, `verbatim-config`, `verbatim-i18n`, `verbatim-input`, `verbatim-audio`, `verbatim-text`, and `verbatim-ext-api`, contain only original code, so that tier's licensing does not depend on NVDA's. Implement their behavior from the parity ledger under `docs/parity/` and the prose under `docs/nvda/`, never by translating NVDA source, and cite those docs in comments rather than NVDA file paths, function names, or line numbers. They never depend on a GPL-tier crate or on the Windows bindings; the hook thread and the WASAPI sink live in `verbatim-input-windows` and `verbatim-audio-wasapi` for that reason, and `cargo xtask ci` fails if the rule is broken. NVDA's spoken vocabulary, messages, and key layouts are deliberately matched for user familiarity and are fine to use; NVDA's non-English translations are never imported.

The logic crates, `verbatim-core`, `verbatim-reader-rules`, `verbatim-outpost-logic` and `verbatim-listener-logic`, are in the GPL tier and may hold ported behaviour, but depend on no Windows crate and not on the Windows bindings, so their logic builds and is tested on any host. Core is in this tier so that NVDA-core behaviour, such as browse mode, review modes or symbol processing, may be ported into it (Dickson, 2026-11-28). The Windows-specific crates are GPL like NVDA and may port NVDA code freely. A role's crates (`verbatim-outpost` with `verbatim-outpost-logic`, `verbatim-listener` with `verbatim-listener-logic`, and `verbatim-supervisor`) depend on no other role's. Ported code never moves from a GPL-tier crate into a platform-neutral one.

## Coding Standards

Arm64 is a first-class target. Builds and tests always use the host's own architecture (no command names a target), so ARM64 is built and tested on an ARM64 machine, which GitHub Actions provides (the `ci-arm64` job); this machine is x64. Two stated exceptions, since neither builds a binary or runs a test: a check-only `cargo check` or `cargo clippy` with `--target x86_64-unknown-linux-gnu` on this machine, to check a crate's Linux build, and the tier check's `cargo metadata` with no platform filter, which reads every target's graph so its answer does not depend on the host.

Code reaches no fallback that could only be a logic bug: a miss is removed by construction, or passed up as an error, never defaulted silently. A value from another process, the system, a file or the user that can be missing or fail is parsed at the boundary into a type whose variants name the miss. No valid-looking value stands for it, because a theme index of 0 saved over the user's theme, a console's process 0 and a cut at time 0 each passed review (2026-11-27).

## Commands

`cargo xtask ci` is the standard check, and exactly what GitHub Actions runs for a change to anything but Markdown files, `docs/` and `books/` (a documentation-only change runs only `cargo xtask docs` there): the tier check (every workspace member is classed in `xtask/src/tiers.rs`, and the graph keeps the tiers' rules under NVDA provenance, for every target, over normal and build edges), a check that the generated `crates/workspace-hack` crate is current (it needs `cargo install cargo-hakari --locked`; after adding a package or changing a third-party dependency, run `cargo hakari generate` and `cargo hakari manage-deps`, as `books/dev/src/how-to/setup.md` explains), a check that every document's links and backticked repository paths resolve (`cargo xtask docs`), rustfmt, clippy (pedantic via workspace lints, warnings denied), and unit tests, all for the host's architecture and into `target/debug`, the same output the end-to-end suite uses. On a Linux host it runs the tier check, the scans and the documentation check, then Clippy and unit tests for the crates listed in `LINUX_CRATES` (`xtask/src/main.rs`); GitHub Actions runs it there as the `ci-linux` job on `ubuntu-latest`, and the documentation-only check also runs on Linux. On Linux xtask has only `ci`, `docs`, `replay`, `e2e-plan` (which sizes the end-to-end groups in the `plan` job) and `coverage` (which merges a coverage run's levels in the `coverage` job); every other command is Windows-only.

`cargo xtask park` moves this Remote Desktop session onto the console, unlocked, so a local end-to-end run works with no RDP client connected. It needs a one-time, elevated `vm\scripts\Register-VerbatimParkTask.ps1`, and disconnects any connected RDP client, so run it only when Dickson is away or has agreed.

The end-to-end suite runs against this machine, or another one through `--endpoint` (`books/dev/src/how-to/e2e.md`, "Running against another machine"), by pointing it at a locally running `verbatim-agent`. It launches a real Verbatim and injects real keystrokes, so it takes over the desktop while it runs and does nothing useful on a locked one; `books/dev/src/how-to/e2e.md` has the details. Run scenarios locally with `cargo xtask e2e <scenario>... --runs <n>`, which builds and starts the agent, runs each scenario and ends the agent (`books/dev/src/how-to/e2e.md`); "How work is done" says which scenarios, and GitHub's run from the push is the wider check.

The `orchestrate` skill (`.claude/skills/orchestrate/`) holds the procedure for planning and delegating work; its `references/` folder holds the brief template every subagent brief is written from.

Work lands on main with no pull requests unless asked: a lane in a worktree rebases onto `origin/main`, runs `cargo xtask ci`, and pushes with `git push origin HEAD:main`. When a scenario is added, removed or changes length, run `cargo xtask e2e-durations` once its GitHub run finishes and commit the table.
