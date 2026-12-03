# The rewrite's agreed scope

Everything Dickson has agreed for Verbatim's rewrite, as it stands on 2026-12-03. Where this page and [design.md](design.md) differ, this page wins until design.md is revised around it. Each decision is Dickson's unless marked "(Claude, 2026-12-03)". The evidence behind each is in the session studies named at the end; the ones a standing decision cites move into this folder when the design is revised.

## Goals

- Development speed and correctness against NVDA are both critical.
- Feature code reads as plainly as NVDA's Python, so that a behaviour can be checked against NVDA's source line by line.
- Once the per-process infrastructure exists, a behaviour costs about 2 times NVDA's source lines for it. No file-count target, since a fair count depends on the behaviour's scope; how quickly a behaviour's code is found and changed is judged by the source organization study. A new message type per feature is acceptable when it is cheap, since it buys compiler checks.
- One way of doing each thing: where two mechanisms could express a pattern, one is removed or a rule says which applies.
- Extensions, built-in and third-party, can be written against the same model; this is tested against real NVDA add-ons.
- A change is verified in as few test lines and as little time as possible without losing coverage, and real accessibility API calls are tested, since many bugs lie there.
- Performance budgets are today's.
- The rewrite goes ahead; no gate stops it. Gates decide how far its verification is trusted or grown.
- The simplification work is part of the rewrite.

## Measures of success

All Dickson's, 2026-12-03. Sizes are NVDA's lines for the behaviour.

- Time to build a feature, from starting its item to its change committed with its local checks passing, including writing and recording its scenario and reviewing its snapshot: under 50 lines, 10 minutes; 50 to 300, 30 minutes; 300 to 1,500, 30 minutes to 2.5 hours, scaling with size; larger behaviours are split along NVDA's module boundaries into parts held to those figures.
- Edits outside the feature's own folder, shared declarations (a batch step, a property, an extension import) counted apart: none for a small feature, at most 1 for a medium one, at most 3 for a large one.
- Product code within about twice NVDA's lines; tests in proportion.
- A one-feature change's local checks finish in under 5 minutes.
- No defect from a copied fact, a race or bookkeeping beside a lifecycle; defects found after an item is checked off are counted per phase; at most one review round per feature.
- Today's performance budgets, measured at each phase's end.
- Each item records its start and end time, its lines against NVDA's and its review rounds; a feature over its target is reported with where the time went, and the cause is fixed in the tooling or the guide.

## Placement

- The rewrite happens on main. Today's product moves to a `legacy` branch, with a `pre-rewrite` tag, kept for checking against.
- The process split stays: Core, the listener, one outpost per application, the hosts, the speech and audio process, the supervisor (ADR 0003).
- `verbatim-core` is in the GPL logic tier (commit 7fa902e17).
- All of the roadmap's outstanding milestones are absorbed into the rewrite, and the roadmap is rewritten as its phases.

## Core's state and control flow

- Core's jobs are async functions run one at a time from its queue; the compiler splits them at each wait. Features wait only through `cx.ask` and Core's approved waits, tests drive whole jobs, and the driver's step-runner is one small module, so a later switch to explicit state machines stays cheap.
- Behaviour that outlives one job (say-all, terminals, progress bars, browse documents) lives in records.
- State is in two parts:
  - `decided`: values Core chose by running a job, changed only by the running job.
  - `observed`: Core's latest picture of the outside world, and Core's own requests in flight.
- Rule: an input handled out of turn may change `observed`, queue a job or end an owner, and never changes `decided`. The compiler enforces it: an out-of-turn handler, a request's answer included, receives a view that reaches only the `observed` halves, so anything it wants decided becomes a queued job.
- Each owner's record (for example `Application`, keyed by process) holds its own `decided` and `observed` halves inside it: one map, one removal at the owner's end, so the halves cannot fall out of step.
- The committed focus keeps the focus, its line of ancestors and its ids, plus a `FocusKind` whose variants carry only the facts that kind of control has (an edit field's selection and IME composition, a tree item's announced states). The whole value is replaced at the next commit, so those facts end with it by containment.
- Make invalid states unrepresentable across every record: 43 of about 65 inventoried records change shape for it (Claude, 2026-12-03), including one output value in the speech process, a single front of the queue, lifecycle enums for the outpost and supervisor roots, and the four valid-looking values standing for "missing" that the matrix and the shapes study found.
- Sealing what a job carries across a wait is not adopted: the decided/observed split removes the one harmful case found (Dickson, 2026-12-03).
- Sleep mode is a `decided` field of the application's record.
- Out-of-turn edits follow NVDA: a key's speech cut is a queued job (NVDA `inputCore.py` 594 to 603), and say-all stops inside it; a desktop switch becomes a queued focus, and it ends the running job's wait through the existing pending-focus end cause, with no new hook.
- New waits approved: "run what's pending" (NVDA's nested event pump) and a wait for blocking work on Core's own side (the clipboard, slow shell calls).
- The speech process becomes one root in the rewrite, with no shared locks. It holds the speech settings ring and the per-profile speech values.

## How Core asks the readers

- Every question goes through the generic batch of steps (`Op` in `verbatim-model`); it already covers the caret watch (`WaitForCaret`) and UI Automation remote programs, which are an execution strategy for batch steps.
- Named requests are the exception, only for what cannot be a step, and each is available to extensions too.
- Dickson approves every new batch step.
- An act's remote program ends after the act, and when the program fails the ordinary-call fallback runs the act again, which is harmless for Select; whether a non-repeatable act such as Invoke may run twice is decided again when one is added (Dickson, 2026-11-21).
- The outpost sends a held caret key into the application itself, so reading the caret, sending the key and polling run as one request, as NVDA's script does (Dickson, 2026-12-03). Core still decides each key's fate in order; once handed over, the stroke is the outpost's alone. Sending to higher-privilege windows relies on UIAccess. An outpost ending after taking a stroke and before sending it loses that key; this rare case is accepted and logged (Dickson, 2026-12-03).
- The listener walks a kept element's ancestors by plain calls, never by a remote program, to avoid UI Automation's hang when two processes run remote operations at once.

## Verification

- Each scenario is one file that drives NVDA's recording, Verbatim's recording and the live end-to-end run, with video.
- A recording is the whole run, setup included. Speech is compared from the first step of the scenario's body, marked in the recording. A step ends on the application's state plus the screen reader going quiet, and the end is saved as a marker. Common setups are named fixtures. Startup speech is asserted once, by a dedicated startup and exit scenario.
- Each recording stores Verbatim's own expected speech (its snapshot) beside live NVDA's speech. CI checks Verbatim against its snapshot exactly. Each difference between the snapshot and NVDA's speech is explained by a parity ledger entry. NVDA's speech is a reference, never Verbatim's expectation.
- Live runs of the same scenario compare with the same snapshot. A live run whose speech differs, where the replay of the run's own captured world reproduces it, has met a new world: a rare situation becomes a new recording with a reviewed expectation, and drift is re-recorded. Ordering differences with the same speech are ignored.
- The detail only NVDA needs is captured behind a setting passed to Verbatim, always on in development and on the runner.
- Headless NVDA runs when a recording or the harness changes, and for generated worlds, timing outcomes and settings sweeps. A recording is checked against live NVDA's logged calls, including those its native in-process code makes.
- Generated worlds follow four rules: cited evidence, measured timing, failures count only when reproduced live, headless NVDA judges. Further investment depends on how many real bugs they find.
- NVDA is a scaffold: an area's NVDA recordings come down once Verbatim implements all of NVDA's functionality in that area, from the port list. No drift job.
- The real-API matrix (every batch step, read, event and action by UI Automation plain and remote, MSAA, window messages, IAccessible2, the Java bridge and Office's object models) has every cell supported, planned or not applicable, with a build check. It replaces the design's live API tests. Its remote-program column is tested by the contract suite: every kind of program the builder can produce runs against the real UI Automation and real providers, checked against the same reads by ordinary calls, and a build check fails on a kind with no case.
- A recording holds the world (properties, the tree, text and boundaries, over time), never the answers to anyone's reads, so headless NVDA's plain calls and Verbatim's batches replay against the same recording; in a replay Verbatim's remote programs run as ordinary reads served at one simulated instant.
- An application counts as supported only once it has live end-to-end scenarios.
- Every scenario runs live on every push, kept affordable by keeping recordings and scenarios short.
- Local end-to-end runs are made only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions (a change to CLAUDE.md, to be made with the rewrite).
- mockapp's tests that drive Core are removed area by area, once that area's recordings pass and the matrix covers its calls.
- Synthesizers, built-in ones included, are extensions; one contract suite every synthesizer passes. WASAPI is tested on this machine with loopback capture. One local audible scenario family.
- `cargo xtask nvda compare` is superseded by recording with live NVDA. When that lands, CLAUDE.md's "Evidence" line on compare mode becomes: "NVDA's speech is a reference, never Verbatim's expectation: each recording stores live NVDA's speech beside Verbatim's own snapshot, Verbatim is checked only against its snapshot, and every difference from NVDA's speech is explained by a parity ledger entry, because pinning NVDA's speech as what Verbatim must say failed across 80 scenarios (2026-11-21)." (wording approved 2026-12-03).

## What lives in Core and what in extensions

- Core is kept as small as possible: deciding exactly what lives in extensions and what in Core is part of the rewrite (Dickson, 2026-12-03).
- Anything an NVDA add-on could implement through Verbatim's extension API is an extension; what add-ons build on stays in Core; anything on the hot path stays in Core (Dickson, 2026-11-28, [extensions-first.md](extensions-first.md)). Commands such as Report title (Verbatim+T) are extensions.
- The port list classes every piece of functionality as Core or extension, with the reason. Once it exists, the extension design is audited item by item against what each built-in needs, and additions to the extension interface go to Dickson.
- Whether Core shrinks further (the review and navigation commands, say-all's commands, the status bar, previous and next command, toasts, help balloons) is decided later, once the extension interface's needed additions are known and whether they serve other extensions.
- Built-in extensions are GPL tier, and each keeps its strings in its own `locale/` folder as an installed extension does (Claude, 2026-12-03). Running extensions under wasmtime in the simulator is intended.

## Source organization

- Crates stay split by process and tier; readers by accessibility API.
- Core is a small `machinery/` part plus one `features/<area>/` folder per feature, named after the NVDA module it ports. Built-in extensions are in `extensions/builtin/<module>/`.
- Each feature or module folder holds its code, record, phrases, tests, scenarios, recordings, snapshot and description; the scenario runner finds scenarios by walking folders. One central `features.rs` list, a line per feature, declares the enums features extend.
- Terminal reading moves from `verbatim-text` into Core's `features/terminal/`, so the terminal has one home.
- A change is measured by its outside touches (files edited outside the homes of the behaviours it changes, shared declarations counted apart) and its spread against the files NVDA touches for the same behaviour.
- Per-read types stay: a feature declares the properties a read asks for, and a generated type holds exactly those, so an answer is parsed once and a property not asked for does not compile.

## How the port is run

From the study of large rewrites, all approved:

- The port list is generated mechanically from NVDA's source as a superset (every script, event handler, app module, overlay class, gesture binding and setting), then each item is ported, placed in an extension or ruled out with a reason. Parity is tracked as one number per phase.
- GPL-tier feature code matches NVDA's structure (names, order, control flow), so it can be reviewed side by side.
- Porters flag rather than guess: `TODO(port)` and `PERF(port)` markers, counted in CI. The translation guide has a "don't translate" list of the NVDA mechanisms replaced rather than ported.
- Each scenario is recorded twice when first recorded, to learn its noise. Recorded facts nobody used are reported. Failures are grouped by where speech first differs, one agent per group. A script regenerates the known-differences list. A failing generated world is shrunk automatically and its seed stored with the commit.
- Reviewers see only the diff (a `REVIEW.md` change). A wrong output is fixed in the brief or guide that produced it as well. A workaround needing a paragraph of justification is wrong code; no git command lets parallel agents destroy each other's work (CLAUDE.md changes). Work is batched around review as the bottleneck.

## Verifying extensions

- Built-in extensions are verified as Core's features are: scenarios, recordings and snapshot in the module's folder, the real module run in the simulator, NVDA's own app module or command as the reference, live end-to-end scenarios for an application, the synthesizer contract suite, and the guest test helper for unit tests.
- Extension authors get the guest test helper, the same scenario format, a published headless replay tool that runs their recordings with their module on any operating system, contract checks (declared capabilities, no element held past its instance, each hook's cost on the path to speech) and live runs. No NVDA comparison is offered to authors.
- The scenario and recording formats become public contracts, versioned like the extension API. Authors may opt their recordings and snapshots into a compatibility corpus replayed before each Verbatim release.
- The built-ins' verification is in the extensions phase; the author tools come later in that phase, once the extension API is stable (all Dickson, 2026-12-03).

## Replaced tools

- One recorder in the readers, at two levels (the trace and world capture), replaces the flight recorder and the separate event recorder tool, whose hooks it reuses (Dickson, 2026-11-28). Recording with live NVDA replaces `cargo xtask nvda compare`. Scenarios found in feature folders replace the central scenario registry. The skeleton phase lists every replaced tool, crate and command with when it is removed.

## Functionality added to scope

- MSAA live-region change events.
- NVDA's handling of particular kinds of window, as extensions where that fits: the month calendar, Delphi, Qt, wxWidgets web views, the HTML Help keyword list, the Internet Explorer engine in HTML Help and other hosts, and Adobe Acrobat. AkelPad is out of scope (Dickson, 2026-12-03).
- The full list of NVDA functionality to port, divided into phases, is the next document.
- Out of scope (Dickson, 2026-12-03): application modules for discontinued applications, the add-on store, and usage statistics sent to NV Access.
- NVDA's magnifier is a phase after braille (Dickson, 2026-12-03).
- SAPI 4 voices are planned (Dickson, 2026-12-03), as a synthesizer extension.
- Speech Platform voices are a variant of the SAPI 5 synthesizer extension (Dickson, 2026-12-03).
- EdgeHTML stays in the browse mode phase, which first checks whether any Windows 11 screen still renders with it; it is ported if one does and dropped, with the evidence, if none does (Dickson, 2026-12-03).

## Open

- The ADR for the rewrite (0007): table of contents approved, with a section on what lives in Core and what in extensions; being written.
- The prototype's slice, and the order of work within each phase. The phases and their order are decided (`docs/roadmap.md`).
- The text interface's design: how Core's features and extensions read and move through text (NVDA's `TextInfo`: ranges, units, the caret and selection, formatting), over the batch's text steps. Needed before the prototype grows past the focus slice.
- Extension API additions, decided at their phases.
- Scope questions: an add-on store, vision provider modules, speech observers, Remote across the secure desktop.
- When the rewrite is ready for daily use.
- The terminal model's `owed` field shape (Claude).
- The cost of full world capture in live runs, to be measured.

## Studies behind this page

In the session scratchpad of 2026-12-03, to move here when the design is revised: `research/rust-state-machines.md`, `research/rust-state-machine-forms.md`, `model/stale-state-options.md`, `model/caret-key-simplest.md`, `model/state-inventory.md`, `model/state-shapes.md`, `studies/verification-strategy.md`, `studies/api-matrix.md`.
