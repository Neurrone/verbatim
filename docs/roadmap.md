# Verbatim Roadmap

The rewrite is the plan: Verbatim is rebuilt on main, and the product before it is kept on the `legacy` branch with a `pre-rewrite` tag. The old product's code is deleted from main; each of its features returns in the piece that owns its area, as a re-add item with its tests from `legacy`. The decisions and their reasons are in [ADR 0007](../books/dev/src/reference/adr/0007-the-rewrite.md) and [the extensions design](design/extensions.md), and every port of NVDA's behaviour follows [the porting guide](porting/readme.md).

Each piece's file under `docs/roadmap/`, which the closed skeleton no longer has, holds its designs, the decisions waiting for Dickson, its work as checklists, its verification, its exit and its parity as one number. The pieces below run in order, one at a time, with three exceptions: the [speech reducer](roadmap/speech-reducer.md)'s first part, built, came before the rest of the skeleton; the GUI, [synthesizers](roadmap/synthesizers.md) and rule files may go on beside [the redesign](roadmap/redesign.md); and [checks and cleanup](roadmap/logging-tools.md#checks-and-cleanup), the tests, checks and cleanup no feature depends on, are done between pieces or when something needs one. Commands stay in Core. Every piece follows the porting guide, [the state plan](porting/state.md), ADR 0007 and [the testing standard](../books/dev/src/reference/testing.md).

In an NVDA entry `Legacy: "X"`, and in a "Re-add:" item "Legacy rows:", names the row of [the old product's test coverage table](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/reference/test-coverage.md), on the `legacy` branch, whose tests return with it, and "Generated." (or "Local layouts generated") marks a setting or binding that is work of the feature it stands under and lands with the code that reads it, or never where the entry says "covered:" or "not applicable:" ([what a ported item carries](porting/verification.md#what-a-ported-item-carries)); whether a behaviour goes to Core or a built-in extension is in the port list's rulings ([the port list](porting/port-list/readme.md)). A "Re-add:" item brings back a feature of the old product with the tests it names, where a test of the port does not already cover it.

The published site's homepage, `books/index.html`, carries one line of status for the rewrite and its phases, and changes with this page.

## Out of scope

Application modules for discontinued applications, AkelPad, the add-on store, and usage statistics sent to NV Access. EdgeHTML is ported only if the browse mode phase finds a Windows 11 screen that still renders with it. NVDA's handling of particular kinds of window (the month calendar, Delphi, Qt, wxWidgets web views, the HTML Help keyword list, the Internet Explorer engine in HTML Help and other hosts, Adobe Acrobat) is ported, as extensions where that fits.

## Up to full web

Full web, with every feature of the old product restored. No date binds it: the foundations are made sound first.

### Skeleton

A narrow slice that shows whether the rewrite meets its goals, and the foundation for everything else. It is closed, with the 2-times target missed: the code that only one feature uses is 2.6 to 3.3 times NVDA's lines in the three features counted ([the count](../experiments/feature-size/readme.md)).

- Built: the processes and their protocol; Core's queue, records and jobs; the guardian and containment; logging and latency; recordings, dumps and their replay; the scenarios and the real-API matrix; the lints and the porting tools.
- Built for speech: the focus and the caret keys, NVDA's `gainFocus` and `caret_moveByLine` among them; the common reads; text read with its controls and formatting, of which only the text is spoken so far; and the changes of a focused classic control.
- Replaced: the old product's code, deleted and kept on `legacy`; its simulator, by Core's tests and the replay of recordings; and nineteen older scenarios, by ten that judge the same, one of which later work extends before it adds another.
- Dropped: a check that lists Core's state, since review judges it by `REVIEW.md`'s tables; an ownership rule for Core's reducers, since the determinism rule covers them; and the readers' memory cap, until values are measured near the product's end ([the security model](design/security-model.md), A2).
- Moved: the tests, checks and cleanup that no feature depends on, to the phases that own them and to [checks and cleanup](roadmap/logging-tools.md#checks-and-cleanup).
- Exit, met: every item checked or ruled; the three features measured; the architecture reviewed; the scenarios recorded again after the last foundation, replayed on every push and run live on Dickson's machine.

### Compile times

Shorter builds after an edit, for a new worktree and on GitHub, before the phases that build the most. It is closed: builds after an edit and a push's checks on GitHub take about half as long as before.

- Depends on: the skeleton, and a machine on which nothing else builds while it measures.
- Exit, met: each change listed is measured, and kept or ruled out with its figure; neither Mr Boxington nor sccache is adopted.
- [Compile times](roadmap/compile-times.md).

### Commands' keys and saved settings

The keyboard hook's table built from Core's commands, the thread that saves the settings file, and a check of Verbatim's settings and keys against NVDA's. Each setting and command lands with the feature that reads it. It is closed: the hook swallows only gestures Core has a command for, and every settings change is saved.

- Depends on: the skeleton.
- Exit, met: the hook swallows only gestures Core has a command for; every settings change is saved; the check runs in `cargo xtask ci`.
- [Commands' keys and saved settings](roadmap/command-keys-settings.md).

### Recording fixes

What an audit of the recording and its replay found missing: decisions the replay re-runs and does not compare, and lines for finding the cause of a rare bug. What changes the recordings comes first, so the scenarios are recorded again once. It is closed: what the replay decides again is compared, and `cargo xtask recording open` tells the rest.

- Depends on: the commands' keys and saved settings, whose table of keys lands with its first part.
- Exit, met: every item checked or ruled, and every committed scenario replays from a recording in the new format.
- [Recording fixes](roadmap/recording-fixes.md).

### Speech reducer

Speech in Core's process on its own thread: one record per utterance, stale focus speech dropped at each commit, and audio containment. Built (2026-12-29).

- Depends on: the skeleton's shells.
- Exit: the old speech lanes and locks are gone, and the speech scenarios pass.
- [Speech reducer](roadmap/speech-reducer.md).

### Changes in few files

The codebase prepared so that a change which adds one thing, such as a property, an event, a setting or a rule, touches about 5 product files, and at most 15 files in all with its tests and documents. It comes before the rest of rules-only extensions.

- Depends on: nothing still open.
- Exit: each kind of change is measured by adding one, and takes at most 15 files or has a ruling.
- [Changes in few files](roadmap/few-files.md).

### Rules-only extensions

Extensions that hold only rules, which correct what applications report wrongly: read from a folder beside Verbatim, sent to the readers by generation, and reloaded while Verbatim runs.

- Depends on: the skeleton's typed protocol and common reads; for what is still open, changes in few files.
- Exit: a rule is edited and reloaded with no build and no restart, and no focus is lost during a reload.
- [Rules-only extensions](roadmap/rules-only-extensions.md).

### The GUI

The settings dialog and what every later window stands on, ready for windows of extensions, so that each setting of the phases after it arrives with its control.

- Depends on: the speech reducer, whose one message with all the settings changes the synthesizer. It comes after rules-only extensions, which need nothing of it, and before the first piece that adds settings.
- Exit: every setting Verbatim reads can be changed in the dialog, or has a stated reason, and a check holds that.
- [The GUI](roadmap/gui.md).

### The redesign of Core and the crates around it

Core's types, owners and layers made sound before the phases that build on them, and the crates around Core with it. Its table of controls, which events and objects, focus, text and review waited for, is built.

- Depends on: Dickson's approval of the layers and crates, for all but its guards.
- Exit: the states it names as impossible cannot be written, every scenario replays, and nothing is heard that was not decided.
- [The redesign](roadmap/redesign.md).

### Events and objects

Event intake as NVDA queues it, and MSAA, UI Automation and window objects with sleep mode, built on the skeleton's roles and common reads: states generated from NVDA's list, overlay tables from NVDA's maps, and NVDA's object speech.

- Depends on: rules-only extensions, and the skeleton's live focus, walk kinds, event queueing and common reads.
- Exit: every event kind is queued and judged as NVDA's, and each object class is chosen as NVDA chooses it.
- [Events and objects](roadmap/events-objects.md).

### Focus and announcements

The committed focus's announcements, dialogs, menus, toasts and progress bars, the navigator record and the had-focus mark.

- Depends on: events and objects.
- Exit: the focus scenarios in File Explorer, Settings, dialogs and Alt+Tab match NVDA's reference.
- [Focus and announcements](roadmap/focus.md).

### Text, editing and native lists

The text interface's product half, classic, rich and UI Automation text, and lists, trees and tables.

- Depends on: events and objects, the focus, whose navigator the column commands move, the skeleton's text read with its controls and formatting, and [the text interface's design](design/rewrite/text-interface.md).
- Exit: caret, selection and line speech match NVDA in Notepad and the Windows Forms text box and rich text box.
- [Text, editing and native lists](roadmap/text.md).

### Keys and commands

Every caret and editing key sent by Core from its unsent keys, and typed echo.

- Depends on: events and objects, the commands' keys and saved settings, and the keys design.
- Exit: every key has one sender.
- [Keys and commands](roadmap/keys.md).

### Recovery from hung programs

What Verbatim says and does when a program stops answering or floods it, and once it answers again.

- Depends on: events and objects, and the focus. It comes before browse mode, whose large pages stop a browser for longer than Windows waits before it calls a window hung.
- Exit: every item of its section checked or ruled, but for what terminals need, which their phase finishes.
- [Resilience and security, "Hung and flooding applications"](roadmap/resilience.md#hung-and-flooding-applications).

### Review, navigation and say-all

The review cursor, object navigation, say-all and the small parity items.

- Depends on: text, focus and the speech reducer.
- Exit: the review and say-all scenarios match NVDA.
- [Review, navigation and say-all](roadmap/review.md).

### Developer mode and the split control endpoint

A setting, `developer_mode`, off in releases and on in development builds. While it is off, recordings, dumps, sent keys and rule reloads through the control pipe are refused.

- Depends on: the saved settings. The extension host uses both.
- Exit: each refusal has its test.
- [Resilience and security](roadmap/resilience.md).

### Extension host and API

The host on Wasmtime, the interface, Core's side of a call, rules as data, hooks, commands, reload, the breaker, boundary enforcement, security and the install dialogs. Dickson is present for this work and decides the API's gaps in it. If he is away when review ends, [Verbatim's own windows](#verbatims-own-windows-and-everyday-settings) come next and then [terminals](#terminals), whose design he approves first.

- Depends on: rules-only extensions, the speech reducer, the focus, and developer mode with the split control endpoint.
- Exit: a module with code is hot-reloaded, an import a module lacks is unreachable, and File Explorer's first built-in works.
- [Extension host and API](roadmap/extension-host.md).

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

Outpost retirement, the security fixes, and what is left of containment, the guardian and the compile-time hardening. Recovery from hung programs, and developer mode, are built earlier.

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
- Exit, full web's: real browsing works day to day in Firefox, Chrome and Edge, the large-page scenario passes, the corpus report is written, and every feature of the old product is restored.
- [Browse mode](roadmap/browse.md).

## After full web

### UI Automation performance

The outpost's reads by UI Automation made quicker, step by step of the batch protocol, so that every feature and extension that asks by those steps gains.

- Depends on: browse mode, by which the steps are settled. It comes before Office, whose reads by UI Automation then start with it.
- Exit: every step of the batch has its way of reading chosen by a measurement, and each way answers as calls do.
- [UI Automation performance](roadmap/uia-performance.md).

### Third-party built-ins

The application modules for third-party applications, each triaged, then ported or ruled.

- Depends on: the extension host.
- [Third-party built-ins](roadmap/third-party-builtins.md).

### Extension network and data

The speech-text stage kind, the network imports, and the data folder with its secret store, waiting for Dickson's scope ruling. Also accessibility trees from nonstandard sources.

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

### Sound handling and audio themes

How many sounds are loaded and played without holding up speech, designed together with the audio themes that need it; an earcon theme; and audio ducking.

- Depends on: the speech reducer, the extension host for themes as packages, and UIAccess for ducking.
- Exit: the earcon theme ships beside the default, and no sound's loading or conversion holds up Core or speech.
- [Sound handling and audio themes](roadmap/audio-themes.md).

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

### Starting, restarting and ending

Verbatim speaks within a few seconds however it starts, is replaced, restarts or ends, and tells the user when it gives up.

- Depends on: recovery from hung programs, whose ending of a hung reader it uses; and the installed copy and secure screens, since some of its cases are best tried with an installed Verbatim.
- Exit: every item checked or ruled, and its three live runs made.
- [Starting, restarting and ending](roadmap/starting-and-ending.md).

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

### Help

F1 help in the settings dialog.

- [Help](roadmap/help.md).

### Explore porting to other platforms

What the Mac and Linux would need, tried on each, and a recommendation.

- [Explore porting to other platforms](roadmap/other-platforms.md).

## Plan

One line of work builds the pieces in order. The items are the open ones of each piece's file on 2026-12-28, sized one by one, and the dates follow from the sized work finished until then (Claude, 2026-12-28). "Small" to "Process" count the changes that build the items, by size. The figures and dates predate the order of the rows, and the items that moved with it: "Resilience and security" still counts recovery from hung programs and developer mode, which come before review and before the extension host.

| Piece | Open items | Small | Medium | Large | Process | Hours | Ends, likely | Ends, slow |
|---|---|---|---|---|---|---|---|---|
| Rules-only extensions | 26 | 6 | 11 | 5 | 0 | 13.5 | 2026-12-31 | 2027-01-01 |
| The GUI | 3 | 1 | 1 | 0 | 0 | 0.5 | 2026-12-31 | 2027-01-01 |
| Events and objects | 107 | 35 | 21 | 11 | 0 | 33.4 | 2027-01-04 | 2027-01-06 |
| Focus and announcements | 84 | 20 | 22 | 9 | 0 | 26.8 | 2027-01-11 | 2027-01-16 |
| Text, editing and native lists | 91 | 17 | 21 | 13 | 0 | 33.5 | 2027-01-08 | 2027-01-11 |
| Keys and commands | 27 | 9 | 10 | 2 | 0 | 8.2 | 2027-01-12 | 2027-01-17 |
| Review, navigation and say-all | 62 | 6 | 16 | 5 | 0 | 14.8 | 2027-01-20 | 2027-01-28 |
| Extension host and API | 59 | 5 | 24 | 22 | 1 | 52.0 | 2027-01-18 | 2027-01-26 |
| Synthesizers | 22 | 2 | 11 | 9 | 0 | 20.3 | 2027-01-22 | 2027-01-31 |
| Windows built-ins | 63 | 11 | 25 | 4 | 0 | 16.1 | 2027-01-24 | 2027-02-03 |
| Terminals | 64 | 13 | 13 | 11 | 0 | 26.9 | 2027-01-27 | 2027-02-07 |
| Resilience and security | 41 | 7 | 27 | 7 | 0 | 21.5 | 2027-01-30 | 2027-02-11 |
| Verbatim's own windows | 38 | 8 | 7 | 4 | 0 | 11.0 | 2027-01-31 | 2027-02-13 |
| IAccessible2 and the helper | 62 | 5 | 9 | 7 | 2 | 22.9 | 2027-02-03 | 2027-02-16 |
| Browse mode | 173 | 13 | 26 | 15 | 0 | 37.7 | 2027-02-07 | 2027-02-22 |
| All | 937 | 164 | 252 | 125 | 3 | 344 | | |

The dates leave out [the redesign](roadmap/redesign.md), which is not sized: every row after it moves by what it takes, and some of its work changes the sizes too.

### How the dates are estimated

The rules, every size and the script are in [the schedule's rates](../experiments/schedule-rates/readme.md).

- **Sizes.** An item is small, medium, large or process-level by the NVDA functions it cites, or by what it asks for; items that one change builds count once. An hour is 60 agent-minutes at that study's rates: 12.5 minutes for a small change, 15, 114 and 190. The large ones are nearly seven tenths of the load.
- **Pace.** The finished items were sized by the same rules. The likely date takes the five days after recording and replay were finished on 2026-12-23, 10.5 hours a day; the slow one all 17 days from 2026-12-12, two of them idle, 7.6 a day. Both leave out work outside the pieces and the skeleton, 16 percent of the later days' work.
- **Found on the way.** For each hour finished, 0.19 hours of new items were added to these pieces; the dates include it. That leaves out 2026-12-24 and 25, when 67 hours were added at once, most by the designs of extensions and the web. At the rate since 2026-12-26, 0.49, the likely date of browse mode becomes 2027-03-02, and with those two days counted as well, 0.63, about 2027-03-26, so this is the least certain figure.
- **Waiting for a decision** is not in the dates.
- **Changes in few files** was added on 2026-12-29 and is not in the table: it is not sized, and every date moves by what it takes.
- **Starting, restarting and ending** was added on 2027-01-02 and is not in the table either.
- **Rules-only extensions** was split out of events and objects on 2026-12-28, after the count: 17 of its items keep their sizes, and what is new was sized by the same rules, which adds 4.2 hours.
- **Unfinished items.** A piece stays open until its own items are done, and holds none that needs a later piece; its unfinished items are never moved into a later piece.
- **Check.** When a piece ends, its finished items and what was added are sized again, and the dates after it are derived again.

### Decisions the plan waits on

Each is Dickson's, asked before the piece it blocks (Claude, 2026-12-12).

| Decision | Kind | Blocks |
|---|---|---|
| OneCore's first activation | A budget | The synthesizers |
| The extension API's gaps | Public contracts | The extension host and its built-ins |
| The wait of a holding call ([the extension host phase](roadmap/extension-host.md), "Waiting for Dickson") | A new kind of waiting request | Core's side of an extension call |
| The terminal rebuild study's questions | What users hear | Terminals |
| Whether the helper's code runs in Verbatim's own process, for composed text in its dialogs | Which process runs which work | Input composition and IME |
| Batch steps for IAccessible2 | A new kind of request | IAccessible2 and the helper |
| Every new settings-file key | Public contracts | That feature only |

## Standing tracks

These apply to every phase.

- **Latency**: the end-to-end suite records each step's response time; from [events and objects](roadmap/events-objects.md) on it is enforced by default in local runs, and recorded but not enforced on GitHub's runners; a relay by `verbatim.exe` over 2 ms fails. The budgets are in [Performance](../books/dev/src/reference/performance.md).
- **Memory growth**: a scenario of about 25 seconds in every suite, ten iterations of a Windows Forms text box opened, edited, reviewed and closed, and the settings dialog Tabbed through. After two warm-up iterations the control plane's counts return to the same values after every iteration, and each process's private memory grows from iteration 3 to 10 by no more than a small bound, enforced locally and recorded on GitHub's runners.
- **MSAA behaviour**: a matrix of standard controls run with live NVDA and with Verbatim, each difference explained by a parity entry.
- **Medium integrity on GitHub's runner**: the end-to-end job tries running Verbatim and the test applications at medium integrity, after measuring that it behaves with the runner's UAC disabled. The runner is elevated (`runneradmin`), which puts "Administrator: " in console titles.
- **Localization**: no hardcoded user-visible strings, and a pseudo-locale test.
- **Trace dumps into regression tests**: every reproduced field or VM bug lands as a replay test.
- **Extension API growth**: only through porting real application modules and add-ons; each addition needs a consumer.
- **Continuous integration**: GitHub's Windows runners run the end-to-end suite runner-direct and silently, with recordings from the audio tee; every scenario is replayed on every push and run live on Dickson's machine.
- **Documents**: [the architecture](../books/dev/src/explanation/architecture.md), [the performance ledger](../books/dev/src/reference/performance.md), [the glossary](../books/dev/src/reference/glossary.md) and each [parity entry](parity/readme.md) rewritten as the piece that replaces what they describe lands; the guide of `verbatim-e2e`, `books/dev/src/how-to/nvda.md`, `books/dev/src/how-to/e2e.md` and `docs/flaky-tests.md` rewritten with the harness.
- **Regression tests**: each piece that re-adds an old feature brings its cases from [the regression list](porting/regressions/readme.md) and from the ten old fixes with no row, each named in its phase's file, as that feature's tests.
