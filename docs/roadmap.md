# Verbatim Roadmap

The rewrite is the plan: Verbatim is rebuilt on main, today's product kept on the `legacy` branch with a `pre-rewrite` tag, and every outstanding milestone is absorbed into the rewrite's phases (Dickson, 2026-11-28 and 2026-12-03). The decisions it rests on, with its design, are in [the rewrite's design](design/rewrite/design.md), with [the extensions design](design/rewrite/extensions-design.md); the reasons for them are in [ADR 0007, the rewrite](../books/dev/src/reference/adr/0007-the-rewrite.md). Every port of NVDA behaviour is written as [the porting guide](porting/readme.md) says: how each NVDA pattern is expressed in Verbatim, the planned records, and the rules every porter follows.

Each phase has a file of its own, with the designs it needs, the decisions waiting for Dickson, the work as checklists (every NVDA behaviour from the port list, with its source, its disposition and where Verbatim has it today, and Verbatim's own work), its verification, its exit and its parity as one number. The phases, in Dickson's order (2026-12-03): skeleton, product, extensions, browse, configurability, installation, office, remote, OCR, screen curtain and focus highlight, positional sound, maths, Java Access Bridge, display model, extension console, braille and magnifier. The phases keep that order but overlap: an item starts when its prerequisites land, not when the phase before it ends (Dickson, 2026-12-06). Each slice's NVDA checklist comes from NVDA's trace of the slice's recordings; a function a trace finds that no phase lists is added to the slice's phase and named in that week's report (Dickson, 2026-12-06).

The published site's homepage, `books/index.html`, carries one line of status for the rewrite and its phases, and changes with this page.

## Skeleton

The rewrite's foundation: the processes and their transport, Core's queue first, with its async reducer, records and monitors, the trace and run recording, the whole-run checks, the scenario format with live NVDA's reference speech beside Verbatim's own snapshot and recordings of Verbatim's live runs ([ADR 0008](../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)), the real-API matrix with its build check and the remote-program contract suite, and the porting tooling. It carries containment, the guardian, and the lints and unsafe rules from its first commit, and lists every tool and crate the rewrite replaces with when it goes. It is proved on the prototype slice: a focus, a caret key and "run what's pending".

- Depends on: the decisions of record.
- Exit: every item checked or ruled and the questions about replaced tools answered; the slice's scenarios pass live on every push.
- Built: the shells, their transport and most of their protocol, the guardian, the control plane, logging's first part, Verbatim's recording of its own runs with its writers, live focus with NVDA's pump and focus speech, the typed protocol's first two parts, and most of the porting tooling.
- Remaining: the replay's leak check and its remaining recordings, classic edit text, the walk kinds, the rest of logging and latency, containment, most of the verification tooling, the approved layout moves, and the old crates' deletion, each an open item of the phase file.
- [The skeleton phase](roadmap/skeleton.md).

## Product

Today's Verbatim rebuilt on the skeleton, area by area against NVDA: focus and announcements; text and editing over the text interface; review and navigation, with the review key; say-all; terminals, with terminal reading in Core on NVDA's loop; keys, with Core's key line sending the held caret key; the speech reducer, on its own thread in Core's process; hung and flooding applications; outpost retirement; the settings everyday use needs; the small parity items; and the security fixes that need no phase of their own.

- Depends on: the skeleton, and the text interface's design.
- Exit: every item checked or ruled, so that Verbatim does everything today's product does; each area's NVDA reference runs retired once every NVDA item in it is implemented, and mockapp's tests that drive Core in it removed.
- [The product phase](roadmap/product.md).

## Extensions

The extension API and its host, the built-in extensions that port NVDA's application modules, window-class overlays and the global commands that need only the API, and the synthesizers as extensions (eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4 and Eloquence), all passing one contract suite. It audits the extension design against what each built-in needs and sends the interface additions to Dickson as one list, and settles which borderline commands leave Core.

- Depends on: the skeleton, and from the product phase Core's queue and jobs, the readers and the generic batch, the committed focus, the speech reducer, and Core's shell launching, holding and ending its children.
- Exit: an app module edited and hot-reloaded without restarting Verbatim; a host function a module did not import unreachable from it; every synthesizer passing the contract suite, Eloquence speaking under the sandbox; the inbox built-ins' scenarios green.
- [The extensions phase](roadmap/extensions.md).

## Browse

Browse mode over web documents and every other document NVDA reads in browse mode: quick navigation, the elements list, find, table navigation, browse and focus mode switching, and the browseable message. It brings IAccessible2 and the in-process injection helper for Firefox and Chromium, UI Automation in browsers, MSAA live-region events, MSHTML hosts, the EdgeHTML check, wxWidgets web views, Adobe Acrobat and the application modules over web documents.

- Depends on: the skeleton and product phases, the text interface's design, and the extensions phase for its built-ins.
- Exit: real browsing works day to day in Firefox, Chrome and Edge; the large-page scenario passes; the corpus report against NVDA is written.
- [The browse phase](roadmap/browse.md).

## Configurability

What users set and how they control Verbatim beyond the defaults: symbol levels, speech dictionaries, automatic language switching and speech modes; document formatting and navigation options; configuration profiles' triggers and their dialogs, over the profile stack the skeleton built; localization; input help, gesture remapping and layered commands, Sticky Keys, mouse and touch, input composition and IME candidates; and audio themes with an earcon theme.

- Depends on: the skeleton and product phases, browse for the injection helper that composed text needs, and extensions for layers and themes declared by extensions; audio ducking needs the installation phase's UIAccess.
- Exit: every item checked or ruled; the earcon theme ships beside the default theme, whose output is unchanged; Verbatim ships in at least two languages.
- [The configurability phase](roadmap/configurability.md).

## Installation

Verbatim as an installed product: UIAccess, so that elevated windows and UAC prompts are read and receive the keys Verbatim sends; the installer, the installed copy's folders, a portable copy and the updater; first run and help; logging, the log viewer and the support tools beside it, the speech viewer among them; and the secure-screen security rules. The lock and logon screens are listed here, their placement waiting for Dickson.

- Depends on: the skeleton and product phases, and the extensions phase for the extension file type it registers.
- Exit: a UAC prompt, an elevated console and, once placed, the sign-in screen are read in the VM; a user can reproduce a bug, open the log viewer and read what happened without developer tooling.
- [The installation phase](roadmap/installation.md).

## Office

The extension interface's second set (acting in the application, text providers, timers, the mouse, clipboard events and the rest) and the applications that need it: Word, Excel, PowerPoint and Outlook with their charts and Office's shared controls, LibreOffice, Visual Studio, Notepad++, Kindle and Adobe Digital Editions. Its designs are the Office object-model bridge, the text provider hook and browse documents supplied by a module.

- Depends on: the extensions and browse phases; Kindle's maths waits for maths, and the parts read through the display model for the display model.
- Exit: every item checked or ruled, every item of the second set used by at least one ported built-in or add-on, each boundary rule tested, and no cost in the call ledger for a module that imports none of them.
- [The office phase](roadmap/office.md).

## Remote

One Verbatim controlling another across a network: keys go one way, speech, sounds and braille come back. It also carries Verbatim inside a Remote Desktop or Citrix session through a channel plug-in, as NVDA's rdAccess add-on does. The Remote protocol, a public contract, and whether Verbatim speaks NVDA's are Dickson's.

- Depends on: the skeleton's keyboard hook, Core's queue and the speech reducer; its braille forwarding waits for braille.
- Exit: one Verbatim controls a second instance between the VM and the host end to end.
- [The remote phase](roadmap/remote.md).

## OCR

Windows OCR over the navigator object, its result a focus Core commits itself and reviewed with the cursor keys; OCR as screen review's second text source; and the recogniser provider module kind, through which extensions recognise images Core captures.

- Depends on: the extensions phase's recogniser kind and screen review in Core.
- Exit: every item checked or ruled, with each difference from NVDA's speech explained by a parity entry.
- [The OCR phase](roadmap/ocr.md).

## Screen curtain and focus highlight

The screen curtain, built to be trustworthy to someone who cannot see it, and the focus highlight around the focus, the navigator object and browse mode's caret, both on one overlay component that also hosts the magnifier.

- Depends on: location reads in the readers, and browse for the browse caret's rectangle.
- Exit: every item checked or ruled, with each difference from NVDA explained by a parity entry.
- [The screen curtain and focus highlight phase](roadmap/curtain.md).

## Positional sound

Sounds placed in space: NVDA's sound split and mouse audio coordinates, and Verbatim's own positioned earcons, which say where an object is on the screen or in a list.

- Depends on: the speech reducer's mixer, and mouse tracking.
- Exit: an earcon theme with positions ships, and a scripted scenario hears an object's sound panned by its place on the screen.
- [The positional sound phase](roadmap/positional-sound.md).

## Maths

MathML in documents spoken and navigable by subexpression through MathCAT, adopted (Dickson, 2026-12-03), with NVDA's interaction gestures and settings; LaTeX input; wording in other languages as rule sets.

- Depends on: browse, and the office phase's Word support for Word's native maths.
- Exit: MathML in a browser document is spoken and navigable by subexpression.
- [The maths phase](roadmap/maths.md).

## Java Access Bridge

The Java Access Bridge as a reader of its own, mapped into the same model as UI Automation and MSAA, with a Swing fixture application as its matrix target; it unblocks the javaw and Eclipse application modules.

- Depends on: the skeleton's readers and the extensions phase's module host.
- Exit: a mainstream Swing application is readable and navigable end to end.
- [The Java Access Bridge phase](roadmap/java.md).

## Display model

A GDI display model, delivered by the browse phase's in-process helper, for applications with no text API: PuTTY, SecureCRT, Tera Term, mIRC, and window classes NVDA reads through it in other applications. It is built, tentatively, with no re-triage gate (Dickson, 2026-12-03), and gives screen review its third text source.

- Depends on: the browse phase's helper.
- Exit: a PuTTY session readable with live output announcement and the screen review commands.
- [The display model phase](roadmap/display-model.md).

## Extension console

The equivalent of NVDA's Python console: an interpreter compiled to Wasm that is itself an extension, evaluating against exactly the extension API, with NVDA-style convenience aliases; and scripted modules, the same interpreter loaded with a module's script.

- Depends on: the extensions phase.
- Exit: from the console, a user inspects the focused object, walks its tree, speaks and binds a gesture against a live Verbatim, without restarting anything.
- [The extension console phase](roadmap/console.md).

## Braille

Braille output and input: liblouis translation, display drivers as extensions in their own hosts with Core opening their devices, the braille viewer so tests need no hardware, routing keys, tethering, and speech and braille kept in step through index marks; it completes Remote's braille forwarding.

- Depends on: the extensions phase's hosts, Core's focus, caret and review, and the text interface.
- Exit: the braille viewer's end-to-end scenarios pass, and at least one hardware display is verified when hardware is available.
- [The braille phase](roadmap/braille.md).

## Magnifier

NVDA's magnifier (Dickson, 2026-12-03): full-screen, docked, lens and fixed views, zoom, panning, colour filters, and tracking of the focus, the mouse, the review cursor and the navigator object.

- Depends on: the curtain phase's overlay component and location reads.
- Exit: every item checked or ruled, with a live scenario that follows the focus through a dialog.
- [The magnifier phase](roadmap/magnifier.md).

## Lanes and schedule

The lanes work as `CLAUDE.md` says ("Agents"), with their claims in [`lanes.md`](../lanes.md). The lanes, their crates, the shared files' owners and the plan's rows below are decided (Dickson, 2026-12-06).

### Lanes, by crate

Each lane owns the crates and folders below, and checks a kept crate it owns just before building on it.

| Lane | Owns | Builds |
|---|---|---|
| Windows | A new crate for the Windows `Platform`, the readers' Windows executors and the shells; `verbatim-process`, `verbatim-supervisor`, `verbatim-app`, `verbatim-input-windows`, `verbatim-speech`, `verbatim-audio`, `verbatim-audio-wasapi`, the synthesizer crates but `verbatim-synth-capture`, `verbatim-uia`, `verbatim-uia-rops`, `verbatim-ia2`, `verbatim-win32`, `verbatim-gui` and `verbatim-control`; the extension host; the injection helper; `extensions/builtin/` (planned); the recorder's capture in the readers' reducers; deleting today's crates in the deletion's order | Incremental, 2 jobs |
| Core | `verbatim-core-rewrite` (`machinery/` and `features/`), `verbatim-reader-rules-rewrite`, `verbatim-listener-logic-rewrite`, `verbatim-outpost-logic-rewrite`, `verbatim-model`, `verbatim-names-ids`, `verbatim-input`, `verbatim-text`, `verbatim-i18n` and `verbatim-config`: all porting outside the built-in extensions. It starts at the live focus. | Incremental, 2 jobs |
| Tooling | `verbatim-event-record`, `verbatim-scenario`, `verbatim-scenario-replay`, `verbatim-e2e`, `verbatim-agent`, `mockapp`, `verbatim-term-sim`, `verbatim-test-console`, `verbatim-faults`, `verbatim-trace-waits`, `verbatim-inspect` and `verbatim-synth-capture`; `xtask/`; the skills and brief tuning; `docs/` and `books/` but the crate guides, which belong to each crate's owner | Only while fewer than two lanes build: until the Core lane starts, then in a slot released in `lanes.md` |

### Shared files

Each shared file has one owner. A change to one lands first as its own small commit, its callers fixed so that `cargo xtask ci` passes, before either lane builds on it. Until the Core lane starts, the Windows lane claims the Core-owned files the shells need.

- The `Platform` trait, `crates/verbatim-reader-rules-rewrite/src/platform.rs`: Core's; the Windows lane implements it.
- The reader reducers, `reader.rs`, `crew.rs`, `worker.rs`, `run.rs`, `arena.rs` and `outbox.rs` beside it: Core's.
- The step list, `crates/verbatim-protocol/src/peer/` (`step.rs`, `batch.rs`, `plan.rs`, `message.rs`): Core's, each new step Dickson's.
- `crates/verbatim-scenario-replay`: Tooling's; a Core change that breaks it fixes it.
- The root `Cargo.toml`, `crates/workspace-hack` and `xtask/src/tiers.rs`: edited by the lane adding a crate.

### Plan

Each lane's cell gives its own dates, which come from the loads by the method below (Claude, 2026-12-08); a lane's row starts when its own row before it ends. Loads are effort-hours, low to high. The desktop's hours are booked per row, and the Core lane's NVDA reference runs take it first.

The Windows lane builds in the order of builds in [the skeleton phase](roadmap/skeleton.md), "Shells first" (Dickson, 2026-12-09): after the hardening, the protocol changes, the hook and speech, the tests' rework and the control plane, all built, come the guardian (built), a failed call saying why, logging and latency, the run recording's writers with `verbatim-recorder`, live focus, the replay, and classic edit text. The rows below predate that order and keep their dates until the plan is next derived. Until the Core lane starts, the Windows lane claims the other lanes' files the hardening needs (Claude, 2026-12-08).

| Windows lane | Core lane | Tooling lane, with the desktop hours booked |
|---|---|---|
| **Done on 2026-12-07.** The checks of `verbatim-process`, `verbatim-win32`, `verbatim-uia`, `verbatim-uia-rops` and `verbatim-ia2`; transport; the Windows `Platform` with its text adapter; the reader reducers' executors; the listener walk (14 to 17 planned; 9 spent). Brief tuning, done on 2026-12-07: results were unsuccessful, with no substantial improvement (Dickson, 2026-12-07) | Not started | **2026-12-07 to 2026-12-08.** Done on 2026-12-07: the real-API matrix's file and build check, the focus slice's cells and the remote-program contract suite; parity and the port markers; the world format's version 2 with its converter; the light recorder; the slice's recordings, made with the light recorder; the builder's self-check; the fast local check. Open (3 to 4): the rest of the scenario format; the matrix's run on the ARM64 runner; run recording's remote-program values; the measure of a change. Done on 2026-12-08: the disturbance experiment's Notepad caret and review steps, run again with the recorder that reads children without `IsOffscreen` |
| **2026-12-08 to 2026-12-11.** The compile-time hardening's open parts ([the skeleton phase](roadmap/skeleton.md), "Lints and unsafe"): the hook's callback type, the audio device made on its thread, the launch token and the thread markers, being built; the remaining bug-only paths removed; `wildcard_enum_match_arm` denied; the self-check's four new prompts; every crate's public fields audited, in place of a sealing check over every rewrite crate; Core's rig in domain terms; the renames (12 to 31: the lint two to five L, each other part up to two L, and one to three L for ordering rules and thread confinement not yet named) | | |
| **2026-12-12.** The protocol change live focus needs, change 9: the outpost status and `OutpostEnded` read from Core's records, as the slice's outpost-ending scenario reads them (the skeleton phase's "Shells first") (0.3 to 2) | | |
| **Begun on 2026-12-07; open 2026-12-13 to 2026-12-14.** The checks of `verbatim-input-windows`, `verbatim-audio` and `verbatim-audio-wasapi`; the launcher in Core's shell, done on 2026-12-08; the hook and today's `verbatim-speech` wired in, then the tests' rework, the control plane and Verbatim's recording before the live focus, and the replay after it (Dickson, 2026-12-09), with the outpost's window-reading rules and the key tests the deleted recordings covered restored as unit tests (Dickson, 2026-12-09; the skeleton phase's "Shells first", the hook's item); the live focus in Notepad, about 2026-12-14; the focus matrix cells, done on 2026-12-07; the capture moved into the readers' reducers, as Verbatim's recording of its live runs (the skeleton phase's recording item, with Dickson's scope of 2026-12-09); a followed element's window as NVDA judges it, done on 2026-12-09 (10 to 15 planned; 6 to 11 open) | **2026-12-14 to 2026-12-15.** From the live focus: the slice's six NVDA items with focus speech itself, the records, the foreground record and the last queued focus, tickets, out-of-turn input with Shift's speech pause, `features.rs` and `msg!`; classic edit text's caret, selection and line through window messages begun; ten intake ports, measured (6 to 12) | **2026-12-14 to 2026-12-15.** Desktop 6 hours: the slice live; live NVDA's reference speech and Verbatim's recordings of `switching_windows`, `notepad_caret` and `explorer_focus` (Dickson, 2026-12-09); intake recordings |
| **2026-12-15 to 2026-12-16.** Logging and latency, built from [its design](design/logging-latency.md) with the protocol's change 20; the control plane's requests into the new Core (8 to 17, logging and latency three to six L, the requests one to three) | **2026-12-16 to 2026-12-19.** The rest of intake; classic edit text's caret, selection and line finished; the navigator and the had-focus mark shaped in the state plan; base, MSAA, UI Automation and window objects; the terminal monitor; the keys design (12 to 36) | **2026-12-16 to 2026-12-19.** Documents. Desktop 6 hours |
| **2026-12-17 to 2026-12-19.** Containment and the guardian; the `verbatim-synth-host` check; outpost retirement's design; the injection helper's design starts (13 to 20) | **2026-12-20 to 2026-12-23.** Focus announcements and dialogs, with dropping stale speech for a focus with no identity; then the navigator's record and object navigation (Dickson, 2026-12-09); the text interface's product half in `machinery/text.rs` (14 to 37) | **2026-12-20 to 2026-12-23.** Desktop 6 hours |
| **2026-12-20 to 2026-12-22.** The speech reducer built, with say-all's resumption; hung applications, retirement and security; the extension design restated; the helper's design finished (12 to 20) | **2026-12-24 to 2026-12-28.** The rest of text, lists and trees; review; say-all; the keys build; the browse designs (16 to 45) | **2026-12-24 to 2026-12-28.** Desktop 6 hours |
| **2026-12-23 to 2026-12-25.** The extension machinery and host; the synthesizer suite's design; the `verbatim-gui` and `verbatim-control` checks; Verbatim's own windows and settings windows; deletions as `verbatim-app` moves (15 to 23) | **2026-12-29 to 2027-01-02.** The IAccessible2 backend and the virtual buffer; Core's side of an extension call; terminals (20 to 45) | **2026-12-29 to 2027-01-02.** Desktop 6 hours |
| **2026-12-26 to 2026-12-28.** Synthesizers, extension security and installing; the helper out of process; built-ins: reports, File Explorer, the input panel and Calculator (10 to 23) | **2027-01-03 to 2027-01-06.** Quick navigation, the elements list, find, the cursor, tables and browse settings (15 to 35) | **2027-01-03 to 2027-01-06.** Desktop 6 hours |
| **2026-12-29 to 2026-12-31.** The helper in process, measured on the corpus; built-ins: the inbox applications, third-party applications and toolkits (10 to 20) | **2027-01-07 to 2027-01-10.** UI Automation browse, live regions, MSHTML and EdgeHTML; settings features; small parity (14 to 30) | **2027-01-07 to 2027-01-10.** Desktop 6 hours |
| **2027-01-01 to 2027-01-02.** Browse built-ins: Acrobat, wxWidgets and the application modules; the last deletions and their documents (6 to 15) | | |

The Core lane has no slack: a row whose Core work overruns moves every later Core row.

The rows end on 2027-01-02 in the Windows lane and 2027-01-10 in the Core lane, 21 days before the full-web target of 2027-01-31 (Dickson, 2026-12-06).

### How loads and dates are estimated

- **Unit.** An effort-hour is 60 agent-minutes. An agent's minutes run from its first message to its last, so its build and test waits are inside them; waits for the desktop or for Dickson are counted apart.
- **Sizes.** Each item is sized by rules over NVDA's source, and Verbatim's own items by reading them. The rate per size covers the whole cycle of design, review, build and fixes:
  - S, 5 to 20 agent-minutes;
  - M, 15;
  - L, 114;
  - a process-level item, such as a shell, the guardian, the extension host or the injection helper, 190.
- **Capacity.** A building lane does 9.6 effort-hours of planned load a day, 67 a week. That is 60 effort-minutes per wall hour, over 16 hours a day, with 60 percent of agent time on planned items; the rest goes to the fixes and rework those items raise.
- **Dates.** Each lane's row lasts as many whole days as its high load needs at that capacity, and the lane's next row starts the day after. The Core lane starts at the live focus, about a day into the Windows lane's row that builds it, and the Tooling lane's desktop bookings after its first row run with the Core lane's rows, whose recordings they make.
- **Unfinished items.** A row stays until its own items are done; unfinished items are never moved into a later row (Dickson, 2026-12-07).
- **Check.** When a row ends, its cost is measured the same way and the dates after it are derived again.
- **Evidence.**
  - L and M were measured on four pieces on 2026-12-05, by their agents' timestamps.
  - A process-level item's rate, the lane rate (60 to 70 measured), the share (61 percent measured) and the hours a day (18.5 to 24 measured on 2026-12-04 to 2026-12-06) come from the agent transcripts of the session of 2026-12-07, against `git log`; the measurements and their scripts are in [the schedule rates experiment](../experiments/schedule-rates/readme.md).

### Decisions the schedule waits on

Each is Dickson's, asked by the date or at the walkthrough given, before the build it blocks; the dates follow the plan's rows (Claude, 2026-12-08).

| Asked by | Decision | Kind | Blocks |
|---|---|---|---|
| At the guardian's walkthrough, before its build | Containment's and the guardian's open points, which the Windows lane lists, since neither design has an "Open" section | Trust boundaries; which process runs which work | Their build, 2026-12-17 |
| 2026-12-16 | Batch steps for the objects, from the objects' traces | A new kind of request | The objects, 2026-12-16 |
| 2026-12-17 | Speech: the size of a long utterance's piece, and OneCore's first activation ([the product phase](roadmap/product.md)) | A budget | The speech reducer's build, 2026-12-20 |
| 2026-12-20 | The terminals' waiting decisions: [the terminal rebuild study](design/terminal-rebuild.md)'s questions Q1 to Q10, and the product phase's terminal lines | What users hear | Terminals, 2026-12-29 |
| 2026-12-20 | The extension API's review | Public contracts | The extension machinery, 2026-12-23 |
| 2026-12-20 | The helper's trust boundary, once its design exists, and browse's placement | Trust boundaries; which process runs which work | The helper's build, 2026-12-26 |
| 2026-12-24 | The wait of a holding call ([design.md](design/rewrite/design.md), "Open") | A new kind of waiting request | Core's side of an extension call, 2026-12-29 |
| 2026-12-24 | Batch steps for IAccessible2, from the IAccessible2 reads' design | A new kind of request | The IAccessible2 backend, 2026-12-29 |
| Each feature's row | Every new settings-file key | Public contracts | That feature's commit only |

## Standing tracks

These apply to every phase.

- **Latency**: the end-to-end suite records each step's response time. Enforcing the response-time budgets is decided (Dickson, 2026-10-08, reaffirmed 2026-10-09): enforced by default in local runs, recorded but not enforced on GitHub's runners, and with them a failure when `verbatim.exe`'s relay takes over 2 ms. The budgets are today's (design.md, "Goals").
- **Memory growth** (Dickson, 2026-10-08): a scenario of about 25 seconds in every suite, ten iterations of a Windows Forms text box window opened, edited, reviewed and closed, and the settings dialog Tabbed through. After two warm-up iterations, the counts Verbatim reports through the control plane return to exactly the same values after every iteration, and each process's private memory grows from iteration 3 to 10 by no more than a small bound, enforced in local runs and recorded on GitHub's runners.
- **MSAA behaviour** (Dickson, 2026-10-08): a matrix of standard controls recorded with live NVDA and with Verbatim, each difference explained by a parity entry.
- **Medium integrity on GitHub's runner** (Dickson, 2026-10-10): the end-to-end job tries running Verbatim and the test applications at medium integrity, as users run them, after measuring that it behaves with the runner's UAC disabled. The runner is elevated (`runneradmin`), which is what puts "Administrator: " in console titles.
- **Localization**: no hardcoded user-visible strings, ever, and a pseudo-locale test.
- **Trace dumps into regression tests**: every reproduced field or VM bug lands as a replay test.
- **Extension API growth**: only through porting real application modules and add-ons; each addition needs a consumer.
- **Continuous integration** (D3): GitHub-hosted Windows runners run the end-to-end suite runner-direct and silently, with recordings from the audio tee (D16), and every scenario runs live on every push.
- **Housekeeping**: Cargo warns that `proc-macro-error2` 2.0.1, which `i18n-embed-fl` depends on, will be rejected by a future Rust (`cargo report future-incompatibilities`: it re-exports the private `proc_macro` crate, E0365); move off it before the pinned toolchain reaches a Rust that rejects it.
