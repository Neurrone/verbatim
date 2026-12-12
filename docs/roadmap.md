# Verbatim Roadmap

The rewrite is the plan: Verbatim is rebuilt on main, and the product before it is kept on the `legacy` branch with a `pre-rewrite` tag. The old product's code is deleted from main; each of its features returns in the piece that owns its area, as a re-add item with its tests from `legacy`. The decisions are in [the rewrite's design](design/rewrite/design.md) and [the extensions design](design/rewrite/extensions-design.md), their reasons in [ADR 0007](../books/dev/src/reference/adr/0007-the-rewrite.md), and every port of NVDA's behaviour follows [the porting guide](porting/readme.md).

Each phase file holds its designs, the decisions waiting for Dickson, its work as checklists, its verification, its exit and its parity as one number. The pieces below run in order, one at a time; commands stay in Core. Where a piece has no phase file yet, its items are in the file named.

The published site's homepage, `books/index.html`, carries one line of status for the rewrite and its phases, and changes with this page.

## Before the deadline

Full web, with every feature of the old product restored, by 2027-01-31.

### Skeleton

The processes and transport, Core's queue and records, logging, recording and replay, the scenario format, the API matrix, containment, the guardian, the lints and the porting tooling.

- Depends on: the decisions of record.
- Exit: every item checked or ruled; the slice's scenarios recorded in the current format, replayed in CI and passing live on every push.
- [The skeleton phase](roadmap/skeleton.md).

### Generated settings and gesture tables

The settings table generated from NVDA's `config/configSpec.py`, and the gesture and command map from its `@script` decorators and `__gestures` tables, feeding Core's commands.

- Depends on: the skeleton.
- Exit: the hand-ported setting and gesture-map entries are replaced by the generated tables, each feature keeping its behaviour item.
- Items today: the "Setting" entries across the phase files, and the gesture maps in [braille](roadmap/braille.md) and [configurability](roadmap/configurability.md).

### Speech reducer

Speech in Core's process on its own thread: one record per utterance, stale focus speech dropped at each commit, say-all's resumption, and audio containment.

- Depends on: the skeleton's shells, and Dickson's walkthrough of the protocol's change 11.
- Exit: the old speech lanes and locks are gone, and the speech scenarios pass.
- Items today: [the product phase](roadmap/product.md), "Speech and audio".

### Events and objects

Event intake as NVDA queues it, and MSAA, UI Automation and window objects with sleep mode, built on the objects pack: roles and states generated from NVDA's list, one read set approved as a whole list, overlay tables from NVDA's maps, and NVDA's object speech with the phrase macro.

- Depends on: the skeleton's live focus and walk kinds.
- Exit: every event kind is queued and judged as NVDA's, and each object class is chosen as NVDA chooses it.
- Items today: [the product phase](roadmap/product.md), "Event intake", the three object sections and "Applications and sleep mode".

### Text, editing and native lists

The text interface's product half, classic, rich and UI Automation text, and lists, trees and tables.

- Depends on: events and objects, and [the text interface's design](design/rewrite/text-interface.md).
- Exit: caret, selection and line speech match NVDA in Notepad, WordPad and the Windows Forms text box.
- Items today: [the product phase](roadmap/product.md), "Text and editing" and "Native lists, trees and tables".

### Focus and announcements

The committed focus's announcements, dialogs, menus, toasts and progress bars, the navigator record and the had-focus mark.

- Depends on: events and objects.
- Exit: the focus scenarios in File Explorer, Settings, dialogs and Alt+Tab match NVDA's reference.
- Items today: [the product phase](roadmap/product.md), "Focus and announcements".

### Keys and commands

Every caret and editing key sent by Core's key line, typed echo, and the generated gesture map published to the hook.

- Depends on: events and objects, the generated tables, and the keys design.
- Exit: every key has one sender, and NVDA's map is generated and checked.
- Items today: [the product phase](roadmap/product.md), "Keys and typing".

### Extension host and API

The host on Wasmtime, the interface, Core's side of a call, rules as data, hooks, commands, reload, the breaker, boundary enforcement, security and the install dialogs. Dickson decides the API's gaps during this work.

- Depends on: the speech reducer and the focus.
- Exit: a module is hot-reloaded, an import a module lacks is unreachable, and File Explorer's first built-in works.
- Items today: [the extensions phase](roadmap/extensions.md), "The extension machinery", "Security", "Installing extensions" and "Global commands in Core".

### Review, navigation and say-all

The review cursor, object navigation, say-all and the small parity items.

- Depends on: text, focus and the speech reducer.
- Exit: the review and say-all scenarios match NVDA.
- Items today: [the product phase](roadmap/product.md), "Review and navigation".

### Synthesizers

eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4, no speech and Eloquence, as extensions passing one contract suite.

- Depends on: the speech reducer and the extension host.
- Exit: every synthesizer passes the suite, and Eloquence speaks under the sandbox.
- Items today: [the extensions phase](roadmap/extensions.md), "Synthesizers".

### Windows built-ins and global commands

The built-ins for Windows: reports, time and battery, the clipboard, tray lists, File Explorer, the input panel, Calculator, Start, the inbox applications, common controls and toolkits.

- Depends on: the focus and the extension host.
- Exit: the inbox built-ins' scenarios pass against NVDA's reference.
- Items today: [the extensions phase](roadmap/extensions.md), "Built-in extensions" but "Third-party applications".

### Terminals

Terminal reading rebuilt on NVDA's loop, with Verbatim's own terminal features.

- Depends on: keys, text, and Dickson's terminal decisions ([the terminal rebuild study](design/terminal-rebuild.md)).
- Exit: the terminal scenarios pass on both console hosts.
- Items today: [the product phase](roadmap/product.md), "Terminals".

### Resilience and security

Hung and flooding applications, outpost retirement, and the security fixes.

- Depends on: the skeleton's launcher and containment.
- Exit: each mitigation has its test.
- Items today: [the product phase](roadmap/product.md), "Hung and flooding applications", "Outpost retirement" and "Security".

### Verbatim's own windows and everyday settings

The menu, the settings dialogs and exit, over the generated settings table, and Verbatim's own features.

- Depends on: the speech reducer and the generated tables.
- Exit: each of the old product's windows and settings is restored with its tests.
- Items today: [the product phase](roadmap/product.md), "Verbatim's own windows" and "Settings everyday use needs".

### IAccessible2 and the injection helper

IAccessible2's reads and ids, then the helper out of process and in process, for Firefox and Chromium. The helper's design is written when this piece starts.

- Depends on: events and objects, the focus, and Dickson's ruling on the helper's trust boundary.
- Exit: Firefox's and Chrome's focus and caret are read through IAccessible2 with the helper loaded.
- Items today: [the browse phase](roadmap/browse.md), "IAccessible2, Firefox and Chromium".

### Browse mode

The browse document, quick navigation, the elements list, find, the cursor, tables, browse settings, browse mode over UI Automation and live regions. Whether it holds a page buffer is decided when it is built.

- Depends on: text, IAccessible2 and the helper.
- Exit, the deadline's: real browsing works day to day in Firefox, Chrome and Edge, the large-page scenario passes, the corpus report is written, and every feature of the old product is restored.
- [The browse phase](roadmap/browse.md).

## After the deadline

### Third-party built-ins

The application modules for third-party applications, each triaged, then ported or ruled.

- Depends on: the extension host.
- Items today: [the extensions phase](roadmap/extensions.md), "Third-party applications".

### Other browse documents

MSHTML and HTML Help, the EdgeHTML check, wxWidgets web views, Adobe Acrobat and the application modules over web documents.

- Depends on: the extension host and browse mode.
- Items today: [the browse phase](roadmap/browse.md), from "MSHTML, WebKit and web dialogs" on.

### Logging and support tools

The log ring and viewer, the log commands, the speech viewer and the support tools beside them.

- Depends on: the skeleton's logging.
- Exit: a user reads what happened without developer tooling.
- Items today: [the installation phase](roadmap/installation.md), "Logging, the log viewer and support tools" and "Speech viewer".

### Configurability

Speech text processing, document formatting, configuration profiles, input help and localization, mouse and touch, input composition and IME, and audio themes with an earcon theme.

- Depends on: the speech reducer, browse mode for formatting, the helper for composition, and the extension host for layers and themes.
- Exit: Verbatim ships in two languages, and the earcon theme ships beside the default.
- [The configurability phase](roadmap/configurability.md).

### Installation

The installed copy with UIAccess, the installer, portable copy, first run and updater, then the secure screens.

- Depends on: Verbatim's own windows; the secure screens' placement is Dickson's.
- Exit: a UAC prompt, an elevated console and the sign-in screen are read in the VM.
- [The installation phase](roadmap/installation.md).

### Office

The extension interface's second set with the small applications that need it, then Word and Outlook with Office's shared controls, then Excel, PowerPoint, charts and LibreOffice.

- Depends on: the extension host and browse mode.
- Exit: every second-set item is used by a ported built-in, each boundary rule tested.
- [The office phase](roadmap/office.md).

### Remote

One Verbatim controlling another across a network, and Verbatim inside a Remote Desktop or Citrix session. The Remote protocol is Dickson's.

- Depends on: the keyboard hook, Core's queue and the speech reducer; braille forwarding waits for braille.
- Exit: one Verbatim controls a second between the VM and the host.
- [The remote phase](roadmap/remote.md).

### OCR

Windows OCR over the navigator object, reviewed with the cursor keys, and the recogniser module kind.

- Depends on: the extension host and screen review.
- Exit: every item checked or ruled.
- [The OCR phase](roadmap/ocr.md).

### Screen curtain and focus highlight

The screen curtain and the focus highlight, on one overlay component the magnifier also uses.

- Depends on: location reads, and browse mode's caret.
- Exit: every item checked or ruled.
- [The screen curtain and focus highlight phase](roadmap/curtain.md).

### Positional sound

NVDA's sound split and mouse audio coordinates, and Verbatim's positioned earcons.

- Depends on: the speech reducer's mixer and mouse tracking.
- Exit: a scenario hears an object's sound panned by its place on the screen.
- [The positional sound phase](roadmap/positional-sound.md).

### Maths

MathML spoken and navigable by subexpression through MathCAT.

- Depends on: browse mode, and Word for its native maths.
- Exit: MathML in a browser document is spoken and navigable by subexpression.
- [The maths phase](roadmap/maths.md).

### Java Access Bridge

The Java Access Bridge as a reader of its own, with a Swing fixture as its matrix target.

- Depends on: the readers and the extension host.
- Exit: a mainstream Swing application is readable end to end.
- [The Java Access Bridge phase](roadmap/java.md).

### Display model

A GDI display model, through the helper, for applications with no text API.

- Depends on: the injection helper.
- Exit: a PuTTY session is readable with live output and screen review.
- [The display model phase](roadmap/display-model.md).

### Extension console

An interpreter compiled to Wasm as an extension, evaluating against the extension API, and scripted modules.

- Depends on: the extension host.
- Exit: a user inspects, walks, speaks and binds from the console against a live Verbatim.
- [The extension console phase](roadmap/console.md).

### Braille

Braille's core with HID braille and BRLTTY, then the dedicated drivers.

- Depends on: the extension host, the focus, review and text.
- Exit: the braille viewer's scenarios pass, and a HID display is verified when hardware is available.
- [The braille phase](roadmap/braille.md).

### Magnifier

NVDA's magnifier views, zoom, filters and tracking.

- Depends on: the curtain's overlay component and location reads.
- Exit: a live scenario follows the focus through a dialog.
- [The magnifier phase](roadmap/magnifier.md).

## Plan

One line of work builds the pieces in order. The loads are the open checklist items of each piece's sections on 2026-12-12, at 0.54 to 0.93 effort-hours an item, the average of the method below over the web path's mix of NVDA and own items (Claude, 2026-12-12); the old product's features add no count of their own, since their NVDA items are already listed.

| Piece | Items | Load, effort-hours | Ends |
|---|---|---|---|
| Skeleton | 90 | 48 to 84 | 2026-12-18 to 2026-12-21 |
| Generated tables | 2 | 1 to 2 | 2026-12-19 to 2026-12-22 |
| Speech reducer | 39 | 21 to 36 | 2026-12-22 to 2026-12-26 |
| Events and objects | 113 | 61 to 106 | 2026-12-29 to 2027-01-07 |
| Text, editing and native lists | 82 | 44 to 77 | 2027-01-03 to 2027-01-15 |
| Focus and announcements | 82 | 44 to 77 | 2027-01-08 to 2027-01-23 |
| Keys and commands | 31 | 17 to 29 | 2027-01-10 to 2027-01-27 |
| Extension host and API | 55 | 30 to 51 | 2027-01-14 to 2027-02-02 |
| Review, navigation and say-all | 52 | 28 to 49 | 2027-01-17 to 2027-02-08 |
| Synthesizers | 15 | 8 to 14 | 2027-01-18 to 2027-02-10 |
| Windows built-ins | 61 | 33 to 57 | 2027-01-22 to 2027-02-16 |
| Terminals | 53 | 29 to 50 | 2027-01-25 to 2027-02-22 |
| Resilience and security | 26 | 14 to 24 | 2027-01-27 to 2027-02-25 |
| Verbatim's own windows | 59 | 32 to 55 | 2027-01-31 to 2027-03-03 |
| IAccessible2 and the helper | 65 | 35 to 61 | 2027-02-04 to 2027-03-10 |
| Browse mode | 142 | 76 to 133 | 2027-02-12 to 2027-03-24 |

At this rate browse mode ends 12 to 52 days after 2027-01-31.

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
| Whether the API matrix's cases run against real applications | Scope and order | The skeleton's matrix item |
| Logging and latency's part B, `Latency` | Public contracts | The skeleton's logging item |
| Containment's and the guardian's open points | Trust boundaries; which process runs which work | Containment's build |
| The walkthrough of the protocol's change 11; a long utterance's piece size and OneCore's first activation | A new kind of request; a budget | The speech reducer |
| The objects' read set, approved as one list | A new kind of request | Events and objects |
| The extension API's gaps | Public contracts | The extension host and its built-ins |
| The wait of a holding call ([design.md](design/rewrite/design.md), "Open") | A new kind of waiting request | Core's side of an extension call |
| The terminal rebuild study's questions | What users hear | Terminals |
| The helper's trust boundary, once its design exists | Trust boundaries; which process runs which work | IAccessible2 and the helper |
| Batch steps for IAccessible2 | A new kind of request | IAccessible2 and the helper |
| Every new settings-file key | Public contracts | That feature only |

## Standing tracks

These apply to every phase.

- **Latency**: the end-to-end suite records each step's response time, enforced by default in local runs and recorded but not enforced on GitHub's runners; a relay by `verbatim.exe` over 2 ms fails. The budgets are design.md's "Goals".
- **Memory growth**: a scenario of about 25 seconds in every suite, ten iterations of a Windows Forms text box opened, edited, reviewed and closed, and the settings dialog Tabbed through. After two warm-up iterations the control plane's counts return to the same values after every iteration, and each process's private memory grows from iteration 3 to 10 by no more than a small bound, enforced locally and recorded on GitHub's runners.
- **MSAA behaviour**: a matrix of standard controls run with live NVDA and with Verbatim, each difference explained by a parity entry.
- **Medium integrity on GitHub's runner**: the end-to-end job tries running Verbatim and the test applications at medium integrity, after measuring that it behaves with the runner's UAC disabled. The runner is elevated (`runneradmin`), which puts "Administrator: " in console titles.
- **Localization**: no hardcoded user-visible strings, and a pseudo-locale test.
- **Trace dumps into regression tests**: every reproduced field or VM bug lands as a replay test.
- **Extension API growth**: only through porting real application modules and add-ons; each addition needs a consumer.
- **Continuous integration**: GitHub's Windows runners run the end-to-end suite runner-direct and silently, with recordings from the audio tee, and every scenario runs live on every push.
- **Housekeeping**: move off `proc-macro-error2` 2.0.1, which `i18n-embed-fl` depends on and a future Rust will reject (E0365), before the pinned toolchain reaches it; and a new worktree's first build made faster now that the old crates are gone.
