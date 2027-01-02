# Extension host and API

The extension host on Wasmtime, the interface, Core's side of a call, rules as data, hooks, commands, reload, the breaker, boundary enforcement, security and the install dialogs. Dickson decides the API's gaps during this work.

Rules: [the extension system](../design/extensions.md) and [the rules of extensions](../design/extension-rules.md); [the text interface](../design/rewrite/text-interface.md), "Extensions"; [the security model](../design/security-model.md). Built-ins may port NVDA's modules; the API crate and SDK are original code (CLAUDE.md, "NVDA provenance and tiers").

Designs: the extension system is designed. Owed before the build: `REVIEW.md`'s tables of order, failures and lifetimes for the host, and the messages, field by field. What each built-in needs is in `docs/porting/rules/hooks.tsv`; an addition to the API goes to Dickson with its users.

Waiting for Dickson:

- **What an installed extension may do:** the list in the extension system, "An installed extension", with updates that ask again when they add something. *Recommend yes.*
- **Third parties' rules for every application,** shown at install as "Changes how Verbatim reads every application". Their code for every application waits for Office's second set. *Recommend yes:* someone can then fix a toolkit without waiting for Verbatim.
- **While Windows is locked:** the list under that heading in the extension system. *Recommend yes.* The price is that a module's corrections by code do not apply on the lock screen.
- **Whether an extension's rules or Core serve the sign-in and lock screens** ([secure screens](secure-screens.md)). *No recommendation yet.* Four rules wait for it: `sign-in-window-is-a-dialog`, `sign-in-window-passes-its-focus`, `lock-screen-is-content` and `frame-before-the-lock-screen`.
- **Four changes to [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md):** one read at a time for each module instance, not each extension; an event's own job waits for its hook, as it waits for a read; no time limit on that wait ([the extension system](../design/extensions.md), "What each disturbance does"); and a global module may declare that it reads the focus or the foreground anywhere, shown at install. *Recommend yes:* a frozen program then does not delay another program's module, and Report title works everywhere. Core's side of an extension call waits for this.
- **The API's shape:** handles with functions, names instead of fixed lists, seven plain reads. *Recommend yes:* an extension built for one version keeps loading in later ones. The price is that each read is a separate request; three take 3.3 to 4.8 ms by today's figures, within budget.
- **Defaults for the first proof only,** back to Dickson before 1.0: `on-cancel` is `pass`; cancelling is cooperative; a guest's processor time is limited; guests get Verbatim's clock, random numbers and log but no sockets; a module may change its own settings; and 0.x promises nothing. *Recommend yes.*
- **Packages that hold only speech dictionaries, symbol dictionaries or braille tables.** New scope, each with the phase that reads the file. *Recommend yes.*
- **Winamp's playlist.** Reading a track's name means writing into Winamp's memory, sending it a message and reading the memory back (`winamp.py` 107 to 127). *Recommend keeping it:* Core gets one neutral operation, "read a structure by window message", for built-ins only, with the message and layout in the built-in's data, built once the text phase has settled how list views are read, which may need it too. Without it, shuffle and repeat still work and the playlist does not speak track names.
- **Whether a module's own rules count when it reads a control,** as built-in rules do. Another installed extension's never count, and no hook's changes do. *Recommend yes:* otherwise an author gets back the very bug the module corrects.
- **Whether a hook's change of a control holds for the whole event and the events run from it,** as NVDA's does, since each handler acts on the same object. Today a change is lost in an event that carries nothing, such as a selection, and in one run from another, which reads the control again. *Recommend yes,* kept with the control for as long as the event runs.
- **Whether built-in code stays on after Verbatim crashes twice in two minutes.** *Recommend yes:* it runs in its own process, so it can crash Core only through a fault in Core. The price is that if it does, the third crash ends Verbatim. Leaving it out would lose Report title, the clock and the tray lists, and add a second way of running to build and test.
- **The messages between Core and a host,** kinds and fields (the extension system, "Hosts and messages"). *Recommend* those there, walked through before the build.
- **Whether speech-text stages also skip Verbatim's own windows.** They apply there (Dickson, 2026-11-06), because skipping them would make it unclear when an extension works. The ruling of 2026-12-24, that installed rules and hooks never apply to Verbatim's own windows and menu, does not name stages. *Recommend skipping them there too:* the speech needed to turn a stage off then never depends on that stage. The cost is that a translator leaves Verbatim's own dialogs untranslated.
- **Five open points of the API for code:** the first of the extension system's "Limits" lists them. *Recommend* settling them as the host is designed, with an error from `on-event` treated as `pass`.
- **Whether a plain text in `module.toml` is spoken as written or names a text of `locale/`.** `set.name = "x"` is spoken as written, and `description` of a command and `label` of a setting name a text. *Recommend* `{ message = "x" }` wherever a text of `locale/` is meant, so that one form means one thing.
- **How a holding call's entry waits for the reads it wants,** a new kind of waiting request, and **guest handles that last one call.** Both are settled as the host is designed, by the changes to ADR 0003 and the API's shape above.
- **Vision provider modules and speech observers:** whether an extension may be either. *No recommendation yet.* The extension system has no counterpart of NVDA's vision enhancement providers ("More on commands").

## The work

### The first proof

Report title, then File Explorer's tab switch, through everything a call needs. The rules themselves, their loader, their generations and the reload by the control protocol are built before this phase, in [rules-only extensions](rules-only-extensions.md). Each item's behaviour is in [the extension system](../design/extensions.md), under the heading named.

- [ ] The API crate ("Shape" and "One source"): WIT files as the single source of the host's and guests' bindings and of the Extensions guide's API reference, checked current by `cargo xtask ci`. The event, the focus and any object are handles with functions; roles, states, properties and event kinds are text.
- [ ] Hosts as children Core's shell launches, holds and ends, each in an AppContainer: one for the built-ins, one for each installed extension, one for the developer folder. When each starts and ends waits for Dickson, above.
- [ ] The host program on Wasmtime ("Hosts and messages", "Guests"): a lane for each instance, asynchronous functions for every import that can wait, a memory limit for each instance, a limit on the guest's own processor time, and a virtual WASI.
- [ ] The messages `Instance`, `Call` and `Resume`, and the records in Core: an instance's in its application's or its extension's, with its calls in order. Waits for Dickson's walk through every field.
- [ ] Core's side of a hook that holds an event: later events wait, a key or click ends the wait, and `on-cancel` says what becomes of the event. Waits for the changes to ADR 0003 above. To settle here: an event that a hook asked for, that Core would not read itself, and that a `refuse` with a relative also names. The rule is judged before the hook, so either it causes a read for each such event, which "A rule never causes a read of an event's control" ([the rules](../design/extension-rules.md)) denies, or the hook speaks what the rule was to stop. `touch-keyboard-name-floods` names a `parent` for a flood of name changes that its module's hook also hears.
- [ ] Registrations matched in Core by one index of application and event kind, naming only what the event carries.
- [ ] The seven reads, and the refusal of anything outside the module's applications, `reads` and imports before it is sent, by the process Dickson chooses above, with the lock-screen rule at every send and answer. Handles counted by Core, with their limits.
- [ ] A read of a property named at run time, by a typed step of its own, whose parse checks that the reader answered the property asked.
- [ ] Commands: the hook thread's gesture map published at a version, so that module commands follow install, enable and reload; a number of presses for each binding, every press run at once; and the order of commands that share a key ("Commands").
- [ ] A module that binds a caret key takes its hold away, and passing it through sends the key on unheld; a gesture bound only by an app module, pressed before Core commits the new focus, reaches the application.
- [ ] The first effects: `message`, `announce`, `spell`, `cancel-speech` and `copy-text`, each owned by its call.
- [ ] Strings: each built-in's Fluent strings in its own `locale/` folder (Claude, 2026-12-03); a built-in porting NVDA uses NVDA's English text. With them ship the rules whose names are a module's own texts: `taskbar-name`, `old-candidate-window-is-a-list` and `candidate-list-name`, for MSAA and for UI Automation.
- [ ] The guest workspace under `extensions/` (planned), with the SDK's bindings and a test helper; every built-in in Rust, under `extensions/builtin/<module>/`.
- [ ] Extensions in Verbatim's recording of its own runs, built with the hosts: the line kinds `guest`, `import`, `limit` and `guest_end` written by each host's lanes, each host's log in its own subfolder of the recording's folder with the loader's reading of it, and Core's shell granting a host's AppContainer the right to create files in that subfolder only, in a recorded run ([the recording's design](../../books/dev/src/explanation/design/recording.md); what is recorded and what runs again is in [the extension system](../design/extensions.md), "Recording and replay").
- [ ] The life of a child process is modelled again with the host as its fourth kind, beside the listener, a program's outpost and a spare (Dickson, 2027-01-02): each kind a type with only the states it can have. Today one type (`ChildState`, `crates/deterministic/verbatim-core/src/machinery/processes/links/child.rs`) serves the three, so that a spare can be written with questions waiting for it.
- [ ] With it, Core no longer takes every source of controls for a child process (Dickson, 2027-01-02), so that one in Core's own process, as on Linux or the Mac, can be added: whether a child is alive, asked by a `Ping`, belongs to the child process and not to the requests (`RunRequests`, `crates/deterministic/verbatim-core/src/machinery/requests`), and outside `machinery/processes` Core asks by meaning, such as whether the sources are ready, and names neither the listener nor an outpost.
- [ ] With it, a child's launch says once what the child is, in one value from which its command line, its log and how its messages are decoded all follow (`crates/verbatim-core-shell/src/launch.rs`).
- [ ] Every extension host gets what Core and the readers have for finding a fault ([the ring, checkpoints and dumps](../../books/dev/src/explanation/design/dumps.md), [how a recording is replayed](../../books/dev/src/explanation/design/replay.md)): a trace always on, in a ring its parent creates; a dump when it crashes, hangs or is ended, and its ring in every dump Core's shell writes, 2 kept of each kind; checkpoints, so that a dump and a recording replay from a start point; its inputs, calls and hand-offs through the same recorded types, so that live and replay run one loop and a wrong order does not compile; and the same containment of panics, native crashes, fast fails and hangs. A panic in a lane's job ends that lane's instance as a trap does, `Trapped`, which the breaker counts, since a store unwound in the middle of a call cannot be trusted; any other panic ends the host at once, since none of its threads is inside an application's call. The synthesizers get it as extensions. The host's design says how much of a guest's own code replays, and who writes a dump of a contained process, which may write only to its own folder. That is a security question to settle before a host gets a crash link: `MiniDumpWriteDump` runs in the process that writes the minidump and reads the crashed one's memory, which for a reader, at Core's own level, crosses no boundary, and for a sandboxed host in Core does. The host's launch allows its job breakaway, which the snapshot needs, only together with refusing child processes (`crates/verbatim-process/src/watch_host_tests.rs`).
- [ ] Measurements on both architectures before any built-in with a hook ships: a real Rust guest, asynchronous imports, the memory and processor caps, and what a read costs in the program being read. What is measured already is in [what calling an extension costs](../../experiments/what-calling-an-extension-costs/readme.md). The `ci-arm64` job ratifies Cranelift on ARM64; Pulley is switched on only if that ratification or a Cranelift fault requires it.

### The rest for built-ins

- [ ] `on-node`, on the controls Core reads for its own speech, with the module and rule or hook that set each property shown in the focus report.
- [ ] The `status-bar` hook.
- [ ] The time or date as text in the user's own format, and the battery's charge with the time left: two reads, for Speak time and date and for Battery status ([the extension system](../design/extensions.md), "Reads").
- [ ] Asking Windows again which control has the focus: a request with no answer, for the emoji panel and clipboard history ([the extension system](../design/extensions.md), "Effects").
- [ ] Handing an event on: `hand-on`, `raise` and `navigate`, each with its first user. Settled with it: what stops a module whose hook raises, or hands on, an event that calls the same hook again, without end.
- [ ] `show-list` and `on-list-dialog`, a list held until the time for a further press has passed, its record in the instance's; and the remaining effects: `tone`, `browseable-message`, `click` for built-ins, and `log`; and the read `clipboard-text`, for Report clipboard text.
- [ ] `pass-through` commands, a module's settings with a page of their own, `reads-settings`, and the `typing-echo` declaration ("Settings and declarations"). For a page: how its description reaches the GUI ([the GUI phase](gui.md) has the dialog and its messages ready), and the kinds of control Verbatim's own pages have no use for, a text and a button that stands by itself. A unit test has a page's owner that does not answer: OK, Apply and Cancel do not wait for it.
  - Each extension's settings are saved apart from Verbatim's. Today OK sends all that waits in one Keep, Core refuses a setting whose extension has gone, and then nothing of the Keep is taken. How they are parted is designed with this page's description.
- [ ] Windows of an extension's own, described as a page is (Dickson, 2026-12-27): it has only the kinds of control Verbatim offers and makes no window calls.
  - [ ] First, with a short design, since a window is a lifecycle: every window of Verbatim's is described as data, as a settings page is, by its controls, its buttons and what it opens over, and each call names its window by an id. Select Synthesizer moves onto it. Today each window is written by hand, in some nine code files for Select Synthesizer, and there is room for one of each kind. The profile dialogs use it later.
- [ ] An outpost's worker takes the event queue's requests ahead of the others; today it takes requests in the order they arrive ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md)). Whether a request carries that mark is part of this phase's design, which decides whether the job queue suits extensions: an extension must not be able to delay Verbatim's own reads. A reader makes one call at a time in the order asked, so an extension's reads would hold up a key's, and the mark does not help while a read is in progress.
- [ ] The breaker, and starting with every installed extension off ("Extensions off, or failing repeatedly"). Resource figures for each extension in developer mode.
- [ ] The built-in and developer folders watched in developer mode, over the reload that [rules-only extensions](rules-only-extensions.md) builds, and a module's code reloaded with its rules. The folder watch from the `notify` crate with `notify-debouncer-full`, adopted once its source and idle wake-ups are checked.
- [ ] The developer folder as one extension in a host of its own; its module replaces an installed extension's module for the application it claims while present.
- [ ] A developer-folder DLL is loaded from a copy in the compiled-code cache, named by its content, never from the folder, so a build can overwrite it; since a DLL cannot be unloaded safely, a changed DLL restarts the developer folder's host with the new copy; the developer folder's modules are counted by the breaker per module, as built-ins are.
- [ ] A reload clears the breaker's turned-off set.
- [ ] Objects an extension supplies: today an instance names only nodes a reader made and it holds (`hand-on`, its kept handles), and a recogniser returns data to Core, so no extension makes an object. One whose facts the extension owns (NVDA's recognition results and maths objects, made as a `Window` of the focus's window) takes the same shape as Verbatim's own: a reader's node, the window's plain node for these, with a behaviour whose facts the instance supplies on each read, through one new hook in the API, not a second way to hold an object ([Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), "Objects no application serves").
- [ ] The user's identity and a pipe's access rules, built twice today, have one owner in `verbatim-win32` before the host adds pipes and folders.

### For authors

- [ ] The loader thread: installed folders and packages read, their manifests and rules checked by the same parser as the built-ins', and their code compiled once, at install or update, by the extension's own host ("Loading").
- [ ] Installed rules: part of the generations that Core and the readers already have, judged in Core where a built-in rule may be judged in the listener, by their module's origin, which `Module` does not hold (`Generation::on_arrival` and the judge of windows take every module for a built-in one, so an installed rule's class is not compared with the real one too, as "Wrapped class names" there says it is), and never applied to Verbatim's own windows and menu, nor any hook called for them ("Trust, and what is refused"; "When the rules change while Verbatim runs" in [the rules](../design/extension-rules.md)).
- [ ] Packaging: a `.vext` zip made by hand, installed through a small helper executable and the control plane, never by a flag on `verbatim.exe`; or from the Extensions dialog's Install from file button. Extraction through a hidden staging folder renamed into place once every file is checked; the checks run again at every load.
- [ ] Claims: at most one installed extension claims an application, above the built-in, and no two modules of one extension claim the same one; a second is refused at install.
- [ ] One resolver, in the listener, of which application a process is, told to Core before the first event that names the process.
- [ ] Folders: every folder Verbatim writes (settings, installed extensions and their staging folders, the developer folder, compiled code, logs) comes from one resolver of the configuration root, which answers the folder beside the executable in portable mode; built-ins are found from the program folder; compiled code is named by its content, the runtime's version and the architecture, in a cache that can always be rebuilt; the `.vext` helper finds Verbatim only through the control plane and shows a message box that Verbatim must be running when nothing answers; no file association is registered.
- [ ] Capabilities derived from each component's imports, WASI imports included; the install and Extensions dialogs laid out as lists to tab through (applications, commands with their conflicts, warnings only when there are any), worded as the Extensions guide's capabilities page says.
- [ ] Load failures: "Built-in modules failed to load" when the built-in folder cannot be read; installed extensions' failures are one sentence, "<n> extensions failed to load", with each marked failed in the Extensions dialog.
- [ ] The Extensions dialog sits in the Verbatim menu before Preferences.
- [ ] The general message box, one for extensions and for Verbatim's own windows (Dickson, 2026-12-28): a title, a text, a type (standard, warning or error) and one or more buttons with their labels, so that one with OK alone is the basic box. Its form in the API is Dickson's. Proposed: the answer comes back later, as `on-list-dialog`'s does, so that nothing waits; the box says which extension it is from; it holds no other control. It covers NVDA's three:
  - It takes the place of the two boxes Verbatim's own windows have today, for a failure and for a question with Yes and No (`show_failure` and `ask_question`, `crates/verbatim-gui/cpp/gui.cpp`).
  - [ ] Dialog `MessageDialog` (bases: DpiScalingHelperMixinWithoutInit, ContextHelpMixin, wx.Dialog). `nvda/source/gui/message.py:390`. port: generic message box.
  - [ ] Dialog `MessageDialog` (bases: gui.message.MessageDialog). `nvda/source/gui/nvdaControls.py:274`. port: generic message box.
  - [ ] Dialog `_ContinueCancelDialog` (bases: MessageDialog). `nvda/source/gui/nvdaControls.py:331`. port: generic message box.
- [ ] Allowlisting an extension for secure screens is the user's consent, and the allowlist dialog shows the extension's warnings as the install dialog does.
- [ ] Authoring tools are on demand, not in every report: `verbatim-inspect matcher`, `dump-tree --properties` and `match '<matcher>'`; Verbatim+F1's record holds no matcher.
- [ ] `read-class-as` by a program's version, `application-version`, when a rule needs it (Dickson, 2026-12-31). No rule of Verbatim's own does, and a rule that tries is refused by name as it is loaded. The smallest design found: the version travels with a window's facts, as not asked, unreadable or read, filled by everything that makes those facts; about 20 files.
- [ ] The SDK, permissively licensed, and the guide published.

### Security

From [the security model](../design/security-model.md), with the mitigation ids in brackets, each with the test that proves it.

- [ ] What the extension system refuses and what runs while Windows is locked ("Trust, and what is refused"), each with a test, every read at every boundary included, and an installed rule and hook that name Verbatim's own window.
- [ ] Installed extensions in hosts of their own, with the round trip measured (X4); a probe inside the host whose every attempt to write outside its data folder, follow a planted junction or hard link out of it, open a socket without importing a network interface, start a process or read the clipboard fails.
- [ ] Compiled code mapped only from where ordinary processes cannot write (X5).
- [ ] The user endpoint takes requests and never commands, with one install dialog at a time (C1, C9), tested by a second request refused while the dialog is open.
- [ ] Installation writes only inside the extension's own folder (X13), tested by the malicious package corpus.

### Global commands in Core

These global commands stay in Core, because they report or change the extension host's own state.

- [ ] Report the application's module (Verbatim+Control+F1): speaks the active application's file name and the module loaded for it (`nvda/source/globalCommands.py:3453`).
- [ ] Reload extensions (Verbatim+Control+F3, and the Tools menu's item): reloads modules without restarting (`nvda/source/globalCommands.py:4521`, `nvda/source/gui/__init__.py:725`).

### Installing extensions

- [ ] The install confirmation dialog (`nvda/source/gui/addonGui.py:48`): Verbatim's install dialog built from capabilities.
- [ ] The install error dialogs (`nvda/source/gui/addonGui.py:86`, `nvda/source/gui/addonStoreGui/controls/messageDialogs.py:71`): an extension refused at install, with the reason.
- [ ] The incompatible extensions dialog, listing extensions that cannot load and why (`nvda/source/gui/addonGui.py:272`): an extension whose API track Verbatim no longer serves.

### Moved from the skeleton

- [ ] Built-ins under `extensions/builtin/<module>/` with their `locale/` folders.
- [ ] `verbatim-ext` and `verbatim-ext-api` replaced, with `books/extensions/` and the extension install dialog's page rewritten.

## Verification

- The contract suite: a test component per import and export round-tripping every type; refusal of each import outside the world, with the exact message; capability derivation, the matcher grammar and the rules' layering as unit tests; the package reader against paths that escape.
- Matrix cells: every read, step and effect an extension can name, through Core, for UI Automation plain and remote, MSAA and window messages; the registered UI Automation events `window-opened`, `item-status` and `live-region-change`.

## Exit

- An app module is edited and hot-reloaded without restarting Verbatim; a host function a module did not import is unreachable, and a manifest item outside the design is refused at load, both tested.
- File Explorer's first built-in works.

## Progress

Out of scope: 80 rows (Add-on Store, out of scope, 80).
