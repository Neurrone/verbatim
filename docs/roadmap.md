# Verbatim Roadmap

The rewrite is the plan: Verbatim is rebuilt on main, and the product before it is kept on the `legacy` branch with a `pre-rewrite` tag. The old product's code is deleted from main; each of its features returns in the piece that owns its area, as a re-add item with its tests from `legacy`. The decisions are in [the rewrite's design](../books/dev/src/reference/adr/0007-the-rewrite.md) and [the extensions design](design/extensions.md), their reasons in [ADR 0007](../books/dev/src/reference/adr/0007-the-rewrite.md), and every port of NVDA's behaviour follows [the porting guide](porting/readme.md).

Each piece's file under `docs/roadmap/` holds its designs, the decisions waiting for Dickson, its work as checklists, its verification, its exit and its parity as one number. The pieces below run in order, one at a time, with two exceptions: the [speech reducer](roadmap/speech-reducer.md)'s first part, built, came before the rest of the skeleton; and [checks and cleanup](roadmap/logging-tools.md#checks-and-cleanup), the tests, checks and cleanup no feature depends on, are done between pieces or when something needs one. Commands stay in Core. Every piece follows the porting guide, [the state plan](porting/state.md), the rewrite's design and [the testing standard](../books/dev/src/reference/testing.md).

In an NVDA entry `Legacy: "X"`, and in a "Re-add:" item "Legacy rows:", names the row of [the old product's test coverage table](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/reference/test-coverage.md), on the `legacy` branch, whose tests return with it, and "Generated." (or "Local layouts generated") marks a setting or binding that is work of the feature it stands under and lands with the code that reads it, or never where the entry says "covered:" or "not applicable:" ([what a ported item carries](porting/verification.md#what-a-ported-item-carries)); whether a behaviour goes to Core or a built-in extension is in the port list's rulings ([the port list](porting/port-list/readme.md)). A "Re-add:" item brings back a feature of the old product with the tests it names, where a test of the port does not already cover it.

The published site's homepage, `books/index.html`, carries one line of status for the rewrite and its phases, and changes with this page.

## Out of scope

Application modules for discontinued applications, AkelPad, the add-on store, and usage statistics sent to NV Access. EdgeHTML is ported only if the browse mode phase finds a Windows 11 screen that still renders with it. NVDA's handling of particular kinds of window (the month calendar, Delphi, Qt, wxWidgets web views, the HTML Help keyword list, the Internet Explorer engine in HTML Help and other hosts, Adobe Acrobat) is ported, as extensions where that fits.

## Before the deadline

Full web, with every feature of the old product restored, by 2027-01-31.

### Skeleton

A narrow slice that shows whether the rewrite meets its goals, and the foundation for everything else. Its processes, Core's queue, recording and replay, containment and tooling are built. So are the common reads, the text read with its controls and formatting, the changes of a focused classic control, and the scenarios recorded again. It is closed: its goals are measured, and the 2-times target is missed, which the study below takes up (Dickson, 2026-12-26).

- Depends on: the decisions of record; Dickson's approval of the text answer's new shape.
- Exit, met: every item checked or ruled; three features built in the phase measured against the 2-times target; the scenarios recorded again after the last foundation, replayed on every push and run live on Dickson's machine.
- [Skeleton](roadmap/skeleton.md).

### Why a feature costs its lines

A study, before any other piece, of why a feature's own code is several times NVDA's, and what would lower it (Dickson, 2026-12-26). [The count that showed it](../experiments/feature-size/readme.md) is of three features the skeleton built: a change on a focused classic control, which is to be counted again first, a selection's changes, and the table and headers of a focused cell. It looks at the type and accessors each kind of change has, at a property declared in five places, at the finding and updating of what Core keeps of a control, at a comparison written in several forms, and at the number of files a feature touches outside its folder. Beside the property table (`crates/verbatim-model/src/property/table.rs`), these lists of properties are still written by hand:

- `cached_ids!` and its 45 lines (`crates/verbatim-protocol/src/peer/properties.rs`).
- The `cached` table, and the matches `uia` and `msaa` (`crates/verbatim-reader-rules-rewrite/src/api_reads.rs`).
- The match of what a plain window answers (`crates/verbatim-reader-rules-rewrite/src/values.rs`).
- The properties NVDA has no name for, `Unnamed` (`crates/verbatim-core-rewrite/src/machinery/named.rs`).
- `ValueKind`, with `PropertyValue` and its `kind()` (`crates/verbatim-model/src/property.rs` and `property/value.rs`).
- The matrix's rows (`crates/verbatim-protocol/matrix.txt`).

Then a study of how facts are represented and kept, for the whole rewrite (Dickson, 2026-12-26), because each feature describes, remembers and asks for its own facts beside the shared machinery. The process split is not in question. It starts from the trials of the first study's proposals, on real code, and holds:

- Every fact that crosses a process or is kept in Core, with each shape it takes and what that shape is for.
- Every rule or mechanism written more than once.
- Two or three designs for keeping a fact and asking for one, tested against the three features, the review cursor, browse mode and [the extension design](design/extensions.md), which none may make harder to build.
- One design for Dickson to approve, with the order to build it in.

- Depends on: the skeleton.
- Exit: each proposal names the lines it saves in those features, what every later feature saves, and the behaviour and checks it keeps; Dickson has decided which are built, and those are built before the next piece.

### Compile times

Shorter builds after an edit, for a new worktree and on GitHub, before the phases that build the most.

- Depends on: the skeleton, and a machine on which nothing else builds while it measures.
- Exit: each change listed is measured, and kept or ruled out with its figure; Dickson has decided on Mr Boxington and sccache.
- [Compile times](roadmap/compile-times.md).

### Commands' keys and saved settings

The keyboard hook's table built from Core's commands, the thread that saves the settings file, and a check of Verbatim's settings and keys against NVDA's. Each setting and command lands with the feature that reads it.

- Depends on: the skeleton.
- Exit: the hook swallows only gestures Core has a command for; every settings change is saved; the check runs in `cargo xtask ci`.
- [Commands' keys and saved settings](roadmap/command-keys-settings.md).

### Speech reducer

Speech in Core's process on its own thread: one record per utterance, stale focus speech dropped at each commit, say-all's resumption, and audio containment.

- Depends on: the skeleton's shells, and Dickson's walkthrough of the protocol's change 11.
- Exit: the old speech lanes and locks are gone, and the speech scenarios pass.
- [Speech reducer](roadmap/speech-reducer.md).

### Events and objects

Event intake as NVDA queues it, and MSAA, UI Automation and window objects with sleep mode, built on the skeleton's roles and common reads: states generated from NVDA's list, overlay tables from NVDA's maps, and NVDA's object speech with the phrase macro.

- Depends on: the skeleton's live focus, walk kinds, event queueing and common reads.
- Exit: every event kind is queued and judged as NVDA's, and each object class is chosen as NVDA chooses it.
- [Events and objects](roadmap/events-objects.md).

### Text, editing and native lists

The text interface's product half, classic, rich and UI Automation text, and lists, trees and tables.

- Depends on: events and objects, the skeleton's text read with its controls and formatting, and [the text interface's design](design/rewrite/text-interface.md).
- Exit: caret, selection and line speech match NVDA in Notepad, WordPad and the Windows Forms text box.
- [Text, editing and native lists](roadmap/text.md).

### Focus and announcements

The committed focus's announcements, dialogs, menus, toasts and progress bars, the navigator record and the had-focus mark.

- Depends on: events and objects.
- Exit: the focus scenarios in File Explorer, Settings, dialogs and Alt+Tab match NVDA's reference.
- [Focus and announcements](roadmap/focus.md).

### Keys and commands

Every caret and editing key sent by Core from its unsent keys, and typed echo.

- Depends on: events and objects, the commands' keys and saved settings, and the keys design.
- Exit: every key has one sender.
- [Keys and commands](roadmap/keys.md).

### Extension host and API

The host on Wasmtime, the interface, Core's side of a call, rules as data, hooks, commands, reload, the breaker, boundary enforcement, security and the install dialogs. Dickson decides the API's gaps during this work.

- Depends on: the speech reducer and the focus.
- Exit: a module is hot-reloaded, an import a module lacks is unreachable, and File Explorer's first built-in works.
- [Extension host and API](roadmap/extension-host.md).

### Review, navigation and say-all

The review cursor, object navigation, say-all and the small parity items.

- Depends on: text, focus and the speech reducer.
- Exit: the review and say-all scenarios match NVDA.
- [Review, navigation and say-all](roadmap/review.md).

### Synthesizers

eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4, no speech and Eloquence, as extensions passing one contract suite.

- Depends on: the speech reducer and the extension host.
- Exit: every synthesizer passes the suite, and Eloquence speaks under the sandbox.
- [Synthesizers](roadmap/synthesizers.md).

### Windows built-ins and global commands

The built-ins for Windows: reports, time and battery, the clipboard, tray lists, File Explorer, the input panel, Calculator, Start, the inbox applications, common controls and toolkits.

- Depends on: the focus and the extension host.
- Exit: the inbox built-ins' scenarios pass against NVDA's reference.
- [Windows built-ins and global commands](roadmap/windows-builtins.md).

### Terminals

Terminal reading rebuilt on NVDA's loop, with Verbatim's own terminal features.

- Depends on: keys, text, and Dickson's terminal decisions ([the terminal rebuild study](design/terminal-rebuild.md)).
- Exit: the terminal scenarios pass on both console hosts.
- [Terminals](roadmap/terminals.md).

### Resilience and security

Hung and flooding applications, outpost retirement, the security fixes, and what is left of containment, the guardian and the compile-time hardening.

- Depends on: the skeleton's launcher and containment.
- Exit: each mitigation has its test.
- [Resilience and security](roadmap/resilience.md).

### Verbatim's own windows and everyday settings

The menu, the settings dialogs and exit, over the saved settings, and Verbatim's own features.

- Depends on: the speech reducer, and the commands' keys and saved settings.
- Exit: each of the old product's windows and settings is restored with its tests.
- [Verbatim's own windows and everyday settings](roadmap/own-windows.md).

### IAccessible2 and the injection helper

IAccessible2's reads beyond the skeleton's basic ones, and its ids, then the helper out of process and in process, for Firefox and Chromium. The helper's design is written when this piece starts.

- Depends on: the skeleton's common reads, events and objects, and the focus.
- Exit: Firefox's and Chrome's focus and caret are read through IAccessible2 with the helper loaded.
- [IAccessible2 and the injection helper](roadmap/ia2-helper.md).

### Browse mode

The browse document, quick navigation, the elements list, find, the cursor, tables, browse settings, browse mode over UI Automation and live regions. How web pages are read is [ADR 0012](../books/dev/src/reference/adr/0012-reading-web-pages.md)'s.

- Depends on: text, IAccessible2 and the helper.
- Exit, the deadline's: real browsing works day to day in Firefox, Chrome and Edge, the large-page scenario passes, the corpus report is written, and every feature of the old product is restored.
- [Browse mode](roadmap/browse.md).

## After the deadline

### Third-party built-ins

The application modules for third-party applications, each triaged, then ported or ruled.

- Depends on: the extension host.
- [Third-party built-ins](roadmap/third-party-builtins.md).

### Extension network and data

The speech-text stage kind, the network imports, and the data folder with its secret store, waiting for Dickson's scope ruling.

- Depends on: the extension host, and Dickson's scope ruling.
- Exit: every item checked or ruled once he has ruled.
- [Extension network and data](roadmap/extension-scope.md).

### Other browse documents

MSHTML and HTML Help, the EdgeHTML check, wxWidgets web views, Adobe Acrobat and the application modules over web documents.

- Depends on: the extension host and browse mode.
- [Other browse documents](roadmap/browse-documents.md).

### Logging and support tools

The log ring and viewer, the log commands, the speech viewer and the support tools beside them. Its file also holds the rewrite's checks and cleanup, done between pieces.

- Depends on: the skeleton's logging.
- Exit: a user reads what happened without developer tooling.
- [Logging and support tools](roadmap/logging-tools.md).

### Speech text processing

Symbol levels and processing, speech dictionaries, automatic language switching, Unicode normalization and speech modes.

- Depends on: the speech reducer.
- Exit: every item checked or ruled.
- [Speech text processing](roadmap/speech-text.md).

### Document formatting

Document formatting and navigation options and their toggles.

- Depends on: browse mode.
- Exit: every item checked or ruled.
- [Document formatting](roadmap/document-formatting.md).

### Configuration profiles

Profiles, their triggers and their management.

- Depends on: the speech reducer and the settings owner.
- Exit: every item checked or ruled.
- [Configuration profiles](roadmap/profiles.md).

### Input help, gestures and localization

Input help, the input gestures dialog, layered commands, Sticky Keys, key names and localization.

- Depends on: the commands' keys and saved settings, and the extension host for layers.
- Exit: Verbatim ships in two languages.
- [Input help, gestures and localization](roadmap/input-help.md).

### Mouse and touch

Mouse tracking and clicks, and touch interaction.

- Depends on: location reads.
- Exit: every item checked or ruled.
- [Mouse and touch](roadmap/mouse-touch.md).

### Input composition and IME

Composition, reading strings and candidates.

- Depends on: the injection helper.
- Exit: every item checked or ruled.
- [Input composition and IME](roadmap/ime.md).

### Audio themes

Audio themes with an earcon theme, and audio ducking.

- Depends on: the speech reducer, the extension host for themes as packages, and UIAccess for ducking.
- Exit: the earcon theme ships beside the default.
- [Audio themes](roadmap/audio-themes.md).

### Installed copy and UIAccess

The installed copy with UIAccess, the installer, portable copy, first run and updater.

- Depends on: Verbatim's own windows.
- Exit: a UAC prompt and an elevated console are read in the VM.
- [Installed copy and UIAccess](roadmap/installed-copy.md).

### Secure screens

The lock and logon screens and the secure desktop. Their placement is Dickson's.

- Depends on: the installed copy.
- Exit: the sign-in screen is read in the VM.
- [Secure screens](roadmap/secure-screens.md).

### Office: the second set and small applications

The extension interface's second set with the small applications that need it.

- Depends on: the extension host and browse mode.
- Exit: every second-set item is used by a ported built-in, each boundary rule tested.
- [Office: the second set](roadmap/office-second-set.md).

### Office: Word and Outlook

Word and Outlook with Office's shared controls, over the object-model bridge.

- Depends on: the second set.
- Exit: every item checked or ruled.
- [Office: Word and Outlook](roadmap/office-word-outlook.md).

### Office: Excel, PowerPoint and LibreOffice

Excel with its charts, PowerPoint and LibreOffice.

- Depends on: Word's bridge.
- Exit: every item checked or ruled.
- [Office: Excel, PowerPoint and LibreOffice](roadmap/office-excel.md).

### Remote

One Verbatim controlling another across a network, and Verbatim inside a Remote Desktop or Citrix session. The Remote protocol is Dickson's.

- Depends on: the keyboard hook, Core's queue and the speech reducer; braille forwarding waits for braille.
- Exit: one Verbatim controls a second between the VM and the host.
- [Remote](roadmap/remote.md).

### OCR

Windows OCR over the navigator object, reviewed with the cursor keys, and the recogniser module kind.

- Depends on: the extension host and screen review.
- Exit: every item checked or ruled.
- [OCR](roadmap/ocr.md).

### Screen curtain and focus highlight

The screen curtain and the focus highlight, on one overlay component the magnifier also uses.

- Depends on: location reads, and browse mode's caret.
- Exit: every item checked or ruled.
- [Screen curtain and focus highlight](roadmap/curtain.md).

### Positional sound

NVDA's sound split and mouse audio coordinates, and Verbatim's positioned earcons.

- Depends on: the speech reducer's mixer and mouse tracking.
- Exit: a scenario hears an object's sound panned by its place on the screen.
- [Positional sound](roadmap/positional-sound.md).

### Maths

MathML spoken and navigable by subexpression through MathCAT.

- Depends on: browse mode, and Word for its native maths.
- Exit: MathML in a browser document is spoken and navigable by subexpression.
- [Maths](roadmap/maths.md).

### Java Access Bridge

The Java Access Bridge as a reader of its own, with a Swing fixture as its matrix target.

- Depends on: the readers and the extension host.
- Exit: a mainstream Swing application is readable end to end.
- [Java Access Bridge](roadmap/java.md).

### Display model

A GDI display model, through the helper, for applications with no text API.

- Depends on: the injection helper.
- Exit: a PuTTY session is readable with live output and screen review.
- [Display model](roadmap/display-model.md).

### Extension console

An interpreter compiled to Wasm as an extension, evaluating against the extension API, and scripted modules.

- Depends on: the extension host.
- Exit: a user inspects, walks, speaks and binds from the console against a live Verbatim.
- [Extension console](roadmap/console.md).

### Braille: core, HID braille and BRLTTY

Braille's core, the viewer, and the HID braille and BRLTTY drivers.

- Depends on: the extension host, the focus, review and text.
- Exit: the braille viewer's scenarios pass, and a HID display is verified when hardware is available.
- [Braille: core](roadmap/braille-core.md).

### Braille: dedicated drivers

The dedicated display drivers with their commands and gesture maps.

- Depends on: braille's core.
- Exit: every item checked or ruled.
- [Braille: dedicated drivers](roadmap/braille-drivers.md).

### Magnifier

NVDA's magnifier views, zoom, filters and tracking.

- Depends on: the curtain's overlay component and location reads.
- Exit: a live scenario follows the focus through a dialog.
- [Magnifier](roadmap/magnifier.md).

## Plan

One line of work builds the pieces in order. The loads are the open checklist items of each piece's file on 2026-12-12, at 0.54 to 0.93 effort-hours an item, the average of the method below over the web path's mix of NVDA and own items (Claude, 2026-12-12); each re-add item counts as one.

| Piece | Items | Load, effort-hours | Ends |
|---|---|---|---|
| Skeleton | 98 | 53 to 91 | 2026-12-18 to 2026-12-22 |
| Commands' keys and saved settings | 4 | 2 to 4 | 2026-12-19 to 2026-12-23 |
| Speech reducer | 44 | 24 to 41 | 2026-12-22 to 2026-12-28 |
| Events and objects | 116 | 63 to 108 | 2026-12-29 to 2027-01-09 |
| Text, editing and native lists | 85 | 46 to 79 | 2027-01-03 to 2027-01-18 |
| Focus and announcements | 82 | 44 to 76 | 2027-01-08 to 2027-01-26 |
| Keys and commands | 33 | 18 to 31 | 2027-01-10 to 2027-01-30 |
| Extension host and API | 57 | 31 to 53 | 2027-01-14 to 2027-02-05 |
| Review, navigation and say-all | 52 | 28 to 48 | 2027-01-17 to 2027-02-11 |
| Synthesizers | 20 | 11 to 19 | 2027-01-19 to 2027-02-13 |
| Windows built-ins | 62 | 33 to 58 | 2027-01-23 to 2027-02-20 |
| Terminals | 61 | 33 to 57 | 2027-01-27 to 2027-02-26 |
| Resilience and security | 29 | 16 to 27 | 2027-01-29 to 2027-03-01 |
| Verbatim's own windows | 59 | 32 to 55 | 2027-02-02 to 2027-03-07 |
| IAccessible2 and the helper | 61 | 33 to 57 | 2027-02-06 to 2027-03-13 |
| Browse mode | 163 | 88 to 152 | 2027-02-16 to 2027-03-29 |

At this rate browse mode ends 16 to 57 days after 2027-01-31.

### How loads and dates are estimated

- **Unit.** An effort-hour is 60 agent-minutes, from an agent's first message to its last, build and test waits included; waits for the desktop or for Dickson are counted apart.
- **Sizes.** Each item is sized by rules over NVDA's source, and Verbatim's own items by reading them. The rate per size covers design, review, build and fixes:
  - S, 5 to 20 agent-minutes;
  - M, 15;
  - L, 114;
  - a process-level item, such as a shell, the guardian, the extension host or the injection helper, 190.
- **Capacity.** 9.6 effort-hours of planned load a day: 60 effort-minutes per wall hour, 16 hours a day, 60 percent of agent time on planned items and the rest on the fixes and rework they raise.
- **Dates.** Each piece lasts as many whole days as its high load needs at that capacity, and the next starts the day after.
- **Unfinished items.** A piece stays open until its own items are done; they are never moved into a later piece.
- **Check.** When a piece ends, its cost is measured the same way and the dates after it are derived again.
- **Evidence.** L and M were measured on four pieces on 2026-12-05 by their agents' timestamps; the process-level rate, the capacity, the share and the hours a day come from the agent transcripts of 2026-12-07 against `git log` ([the schedule rates experiment](../experiments/schedule-rates/readme.md)).

### Decisions the plan waits on

Each is Dickson's, asked before the piece it blocks (Claude, 2026-12-12).

| Decision | Kind | Blocks |
|---|---|---|
| Containment's and the guardian's open points | Trust boundaries; which process runs which work | Containment's build |
| The walkthrough of the protocol's change 11; a long utterance's piece size and OneCore's first activation | A new kind of request; a budget | The speech reducer |
| The text answer's new shape, with controls and formatting | A new kind of request | The skeleton's text read |
| The extension API's gaps | Public contracts | The extension host and its built-ins |
| The wait of a holding call ([ADR 0007](../books/dev/src/reference/adr/0007-the-rewrite.md), "Limits") | A new kind of waiting request | Core's side of an extension call |
| The terminal rebuild study's questions | What users hear | Terminals |
| Whether the helper's code runs in Verbatim's own process, for composed text in its dialogs | Which process runs which work | Input composition and IME |
| Batch steps for IAccessible2 | A new kind of request | IAccessible2 and the helper |
| Every new settings-file key | Public contracts | That feature only |

## Standing tracks

These apply to every phase.

- **Latency**: the end-to-end suite records each step's response time, enforced by default in local runs and recorded but not enforced on GitHub's runners; a relay by `verbatim.exe` over 2 ms fails. The budgets are books/dev/src/reference/adr/0007-the-rewrite.md's "Goals".
- **Memory growth**: a scenario of about 25 seconds in every suite, ten iterations of a Windows Forms text box opened, edited, reviewed and closed, and the settings dialog Tabbed through. After two warm-up iterations the control plane's counts return to the same values after every iteration, and each process's private memory grows from iteration 3 to 10 by no more than a small bound, enforced locally and recorded on GitHub's runners.
- **MSAA behaviour**: a matrix of standard controls run with live NVDA and with Verbatim, each difference explained by a parity entry.
- **Medium integrity on GitHub's runner**: the end-to-end job tries running Verbatim and the test applications at medium integrity, after measuring that it behaves with the runner's UAC disabled. The runner is elevated (`runneradmin`), which puts "Administrator: " in console titles.
- **Localization**: no hardcoded user-visible strings, and a pseudo-locale test.
- **Trace dumps into regression tests**: every reproduced field or VM bug lands as a replay test.
- **Extension API growth**: only through porting real application modules and add-ons; each addition needs a consumer.
- **Continuous integration**: GitHub's Windows runners run the end-to-end suite runner-direct and silently, with recordings from the audio tee; every scenario is replayed on every push and run live on Dickson's machine.
- **Documents**: [the architecture](../books/dev/src/explanation/architecture.md), [the performance ledger](../books/dev/src/reference/performance.md), [the glossary](../books/dev/src/reference/glossary.md) and each [parity entry](parity/readme.md) rewritten as the piece that replaces what they describe lands; the guide of `verbatim-e2e`, `books/dev/src/how-to/nvda.md`, `books/dev/src/how-to/e2e.md` and `docs/flaky-tests.md` rewritten with the harness.
- **Harness upkeep**: folder windows opened without minimizing one left behind; the agent's bring-forward fast path; a fresh runner's first start speaking the Start button; an agent mouse request; `cargo xtask trace scenario` honouring `CARGO_TARGET_DIR`; ARM64X symbol lookup in `verbatim-trace-waits`.
- **Regression tests**: each piece that re-adds an old feature brings its cases from [the regression list](porting/regressions/readme.md) and from the ten fixes with no row (de8f50cb5, ed6a539a3, 3ebb7be05, c60ae1e35, 6869fcf28, 5b4d1ad83, b842c487b, f2ff96d86, b85340dfb, 08252555d) as that feature's tests.
- **Housekeeping**: move off `proc-macro-error2` 2.0.1, which `i18n-embed-fl` depends on and a future Rust will reject (E0365), before the pinned toolchain reaches it; and a new worktree's first build made faster now that the old crates are gone.
