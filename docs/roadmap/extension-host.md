# Extension host and API

The extension host on Wasmtime, the interface, Core's side of a call, rules as data, hooks, commands, reload, the breaker, boundary enforcement, security and the install dialogs. Dickson decides the API's gaps during this work.

Rules: [the extension system](../design/extensions.md) and [the rules of extensions](../design/extension-rules.md); [the text interface](../design/rewrite/text-interface.md), "Extensions"; [the security model](../design/security-model.md). Built-ins may port NVDA's modules; the API crate and SDK are original code (CLAUDE.md, "NVDA provenance and tiers").

Designs: the extension design restated against the skeleton as built, then audited item by item against what each built-in needs; every gap ("Gap:" on an item) goes to Dickson as one list, each with its consumers.

Waiting for Dickson:

- **What an installed extension may do:** the list in the extension system, "An installed extension", with updates that ask again when they add something. *Recommend yes.*
- **Third parties' rules for every application,** shown at install as "Changes how Verbatim reads every application". Their code for every application waits for Office's second set. *Recommend yes:* someone can then fix a toolkit without waiting for Verbatim.
- **While Windows is locked:** the list under that heading in the extension system. *Recommend yes.* The price is that a module's corrections by code do not apply on the lock screen.
- **Whether an extension's rules or Core serve the sign-in and lock screens** ([secure screens](secure-screens.md)). *No recommendation yet.* Four rules wait for it: `sign-in-window-is-a-dialog`, `sign-in-window-passes-its-focus`, `lock-screen-is-content` and `frame-before-the-lock-screen`.
- **Four changes to [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md):** one read at a time for each module instance, not each extension; an event's own job waits for its hook, as it waits for a read; no time limit on that wait ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Limits"); and a global module may declare that it reads the focus or the foreground anywhere, shown at install. *Recommend yes:* a frozen program then does not delay another program's module, and Report title works everywhere. Core's side of an extension call waits for this.
- **The API's shape:** handles with functions, names instead of fixed lists, seven plain reads. *Recommend yes:* an extension built for one version keeps loading in later ones. The price is that each read is a separate request; three take 3.3 to 4.8 ms by today's figures, within budget.
- **Defaults for the first proof only,** back to Dickson before 1.0: `on-cancel` is `pass`; cancelling is cooperative; a guest's processor time is limited; guests get Verbatim's clock, random numbers and log but no sockets; a module may change its own settings; and 0.x promises nothing. *Recommend yes.*
- **Packages that hold only speech dictionaries, symbol dictionaries or braille tables.** New scope, each with the phase that reads the file. *Recommend yes.*
- **Winamp's playlist.** Reading a track's name means writing into Winamp's memory, sending it a message and reading the memory back (`winamp.py` 107 to 127). *Recommend keeping it:* Core gets one neutral operation, "read a structure by window message", for built-ins only, with the message and layout in the built-in's data, built once the text phase has settled how list views are read, which may need it too. It would need an exception from the token planned to stop outposts writing into other programs ([resilience](resilience.md)). Without it, shuffle and repeat still work and the playlist does not speak track names.
- **Whether a module's own rules count when it reads a control,** as built-in rules do. Another installed extension's never count, and no hook's changes do. *Recommend yes:* otherwise an author gets back the very bug the module corrects.
- **Whether built-in code stays on after Verbatim crashes twice in two minutes.** *Recommend yes:* it runs in its own process, so it can crash Core only through a fault in Core. The price is that if it does, the third crash ends Verbatim. Leaving it out would lose Report title, the clock and the tray lists, and add a second way of running to build and test.
- **The messages between Core and a host,** kinds and fields (the extension system, "Hosts and messages"). *Recommend* those there, walked through before the build.
- Speech observers: Repeat and Copy last spoken information need a read of speech history.

## The work

### The extension machinery

- [ ] Behaviours added or removed for one control under a condition, as NVDA's app modules do in `chooseNVDAObjectOverlayClasses` with `clsList.remove` (`nvda/source/appModules/systemsettings.py:13`): a behaviour rule with a matcher on the control, including one that reads a relative, applied once where a control's behaviours are chosen, in place of dropping the events a behaviour reacts to; the extensions design's limit that a rule cannot match a relative ([the extensions design](../design/extensions.md), its matcher) changes with it. Built before the first built-in module that needs it.
- [ ] The API hands an extension Core's facts (the focus, the foreground, the last queued focus, an object) as opaque WIT `resource` handles, judged only by calling the host, never as raw ids it can store and compare, as Core's own `AsOf` values are; the extensions design is checked for it before this phase's build.
- [ ] The API crate: WIT files as the single source of host and guest bindings and of the Extensions guide's API reference, checked current by `cargo xtask ci`; manifest types and validation that refuse any unrecognised key by name; the matcher grammar with one type and evaluator in `verbatim-model`, its parser in the API crate (extensions-design, sections 4 and 16).
- [ ] Packaging: a `.vext` zip made by hand, installed through a small helper executable and the control plane, never by a flag on `verbatim.exe`; or from the Extensions dialog's Install from file button. Extraction through a hidden staging folder renamed into place once every file is checked; the checks run again at every load.
- [ ] Claims: at most one installed extension claims an application, above the built-in, and no two modules of one extension claim the same one; a second is refused at install.
- [ ] A module's opt-ins to events NVDA otherwise drops, such as show events from one control, filled into one table as NVDA's `requestEvents` does (`nvda/source/eventHandler.py:451`).
- [ ] Core's rules that extensions can override sent to the readers as messages, designed with the extensions: the good and bad UI Automation class lists with the app modules' `isGoodUIAWindow` and `isBadUIAWindow`, the event requests (`requestEvents`, the item above), and the shell roots, which `verbatim-window-classes` holds as defaults.
- [ ] The developer folder as one extension in a host of its own; its module replaces an installed extension's module for the application it claims while present.
- [ ] Folders: every folder Verbatim writes (settings, installed extensions and their staging folders, the developer folder, compiled code, logs) comes from one resolver of the configuration root, which answers the folder beside the executable in portable mode; built-ins are found from the program folder; compiled code is named by its content, the runtime's version and the architecture, in a cache that can always be rebuilt; the `.vext` helper finds Verbatim only through the control plane and shows a message box that Verbatim must be running when nothing answers; no file association is registered.
- [ ] Hosts as children Core's shell launches, holds and ends: the built-in host started with Verbatim and always running; an installed extension's host started when first needed and ended when no instance is open; one host per installed extension; the ordinary AppContainer with a memory cap and a processor rate cap (extensions-design, section 6).
- [ ] The host program on Wasmtime with the component model: a lane per open instance, its store in the worker's arena; the virtual WASI under `wasm32-wasip2`; per-instance memory limits; asynchronous host functions for every blocking import; the abandoned lane after the grace (extensions-design, sections 6 and 16).
- [ ] Core's side of an extension call, built by the Core lane after Dickson decides the wait of a holding call ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Limits"), which this one item waits for while the rest goes on.
- [ ] The protocol steps `Instance` with its `Holding` item, `Call` and `Resume`; the instance record in each `Application` with its four variants and the order rule; the `Extensions` record with its five states (extensions-design, sections 6 and 7).
- [ ] Capabilities derived from each component's imports, WASI imports included; the install and Extensions dialogs laid out as lists to tab through (applications, commands with their conflicts, warnings only when there are any), worded as the Extensions guide's capabilities page says.
- [ ] Core's enforcement of the application boundary on every read, made by its one parse of each `read` request into a typed batch ([the extensions design](../design/extensions.md), "Typed reads in one request"): its 18 ops (`read-node`, `test` and the sixteen walk kinds) in place of `related`, `ancestors` and `descendants`; matchers and UI Automation conditions as TOML text parsed by Core; refused as `bad-request` before anything is sent, where WIT cannot hold the Rust guarantee: a path over 10, a zero or over-bound budget, count or depth, a pause past its walk's depth, a step naming a later step or one of another API's nodes, a property the slot's API cannot read, and a matcher that does not parse or holds a value of the wrong kind; the context filled only within the instance's scope, ids given to guests as resources Core issued, one resource per API (`uia-node`, `plain-msaa-node`, `ia2-node`, `window-node`) so an API's op takes only its handles, and a paused walk as a resource the guest owns and moves into `resume`; and the lock-screen rule at every send and arrival (extensions-design, section 5).
- [ ] The breaker: three failures to respond within a minute disable an installed extension for the session, spoken with its name, or one built-in module alone; three ends of the built-in host in a minute with no module named turn off every built-in for the session (extensions-design, section 6). Resource figures per extension in developer mode.
- [ ] Loading on a loader thread of Core's: rules then code, each final; Core takes no input until the built-in extension has left `Loading`; gesture bindings published with the rules; a failed built-in spoken at once (extensions-design, section 7).
- [ ] During a reload the code version travels only on the call: a host is sent no version, a lane never goes back to an older one, and a version no longer in memory is loaded again from the compiled-code cache.
- [ ] Hot reload of developer and built-in module folders in developer mode by validate-then-swap, the folder watch from the `notify` crate with `notify-debouncer-full`, adopted once its source and idle wake-ups are checked; "Loaded", "Reloaded" and "Reload of <module> failed" with the reason's first line.
- [ ] Application identity resolved once per process by the listener (executable, a console's client, the hosted application of `wwahost.exe`, the parent of `msedgewebview2.exe`) and sent before the first item naming that process.
- [ ] Rules as data: a matcher and an action with a required id and an explicit backend, scoped to the application; window rules, event drops and focus vetoes on cached properties in the listener's filters; node rules and `accept` applied in Core to every focus report, recovery reads included; within a module the later rule wins a property two rules set; layers lowest first, then holding hooks from the highest down. A reload of rules re-sends the filters and clears Core's backend verdicts.
- [ ] Focus vetoes and redirects make no read NVDA would not make: a declared veto is judged by the listener from the event's cache; a hook's veto or redirect runs after Core's own read, as NVDA runs `event_gainFocus` after its walk.
- [ ] Registration matching in Core by one index keyed by application identity and event kind; matchers name only what the event carries, each property a registration names joining that kind's cache request; the sixteen event kinds; `on-node` on the reads a queue entry makes for Core's own speech (extensions-design, section 8).
- [ ] The extra UI Automation registrations (`window-opened`, `item-status`, `live-region-change`) made while an active module registers the kind, after measuring their event rate on a busy desktop.
- [ ] The hooks of extensions-design section 9 with their speech rules, and section 11's behaviours: `ends-on` and `on-cancel` per holding registration, cooperative cancellation, the compute bound set from the built-ins' measured guest time.
- [ ] Objects an extension supplies: today an instance names only nodes a reader made and it holds (`hand-on-focus(node)`, its held ids), and a recogniser returns data to Core, so no extension makes an object. One whose facts the extension owns (NVDA's recognition results and maths objects, made as a `Window` of the focus's window) takes the same shape as Verbatim's own: a reader's node, the window's plain node for these, with a behaviour whose facts the instance supplies on each read, through one new hook in the API, not a second way to hold an object ([Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), "Objects no application serves").
- [ ] Commands and gestures: the hook thread's gesture map published at a version, so module commands follow install, enable and reload; a binding names a number of presses, every press fires at once, the hook thread alone judges whether the same keys are bound to a higher count and stamps the press; a list dialog a command opens is held until that press's multi-press window has closed and every later press of the same keys has answered. Gesture conflicts listed in the install dialog, not refused.
- [ ] Command order: the user's gesture map first; then by layer, the developer folder or installed extensions, then built-in extensions, then Core's commands, global before application within a layer, so an installed application extension overrides a built-in global one; an application extension's commands follow Core's committed focus; a command bound with `pass-through = true` sends its key unheld and does not hold the queue.
- [ ] Load failures: "Built-in modules failed to load" when the built-in folder cannot be read; installed extensions' failures are one sentence, "<n> extensions failed to load", with each marked failed in the Extensions dialog.
- [ ] The Extensions dialog sits in the Verbatim menu before Preferences.
- [ ] A developer-folder DLL is loaded from a copy in the compiled-code cache, named by its content, never from the folder, so a build can overwrite it; since a DLL cannot be unloaded safely, a changed DLL restarts the developer folder's host with the new copy; the developer folder's modules are counted by the breaker per module, as built-ins are.
- [ ] Allowlisting an extension for secure screens is the user's consent, and the allowlist dialog shows the extension's warnings as the install dialog does.
- [ ] A reload clears the breaker's turned-off set.
- [ ] Authoring tools are on demand, not in every report: `verbatim-inspect matcher`, `dump-tree --properties` and `match '<matcher>'`; Verbatim+F1's record holds no matcher.
- [ ] A module that binds a caret key takes its hold away, and passing it through sends the key on unheld; a gesture bound only by an app module, pressed before Core commits the new focus, reaches the application.
- [ ] The list dialog's record held in the instance record, which sees every press in key order and every command's answer.
- [ ] Effects: `speak`, `speak-node`, `speak-spelling`, `cancel-speech`, `tone`, `browseable-message`, `show-list-dialog`, `click`, `copy-text`, `log`, `set-own`, and the reads `windows-version`, `clock` and `clipboard-text` (extensions-design, section 13).
- [ ] Module settings declared in `module.toml`, shown by Core on a page under the extension's name and kept in the settings file under the extension and module ids; `reads-settings` by public names; values in the context (decided 2026-11-28).
- [ ] Declarations applied as data on the hot path: `sleep-mode` seeding Core's per-application sleep list, and `[typing-echo]`.
- [ ] Strings: each built-in's Fluent strings in its own `locale/` folder (Claude, 2026-12-03); a built-in porting NVDA uses NVDA's English text.
- [ ] Provenance: for every property a rule or hook changed, the module and rule that set it, shown in the focus report.
- [ ] The guest workspace under `extensions/` (planned) with a permissively licensed SDK (bindings, the `Properties` derive, `matcher!`, request builders typed per `read` op whose handles answer the Rust answer types of the extensions design's "Typed reads in one request", a test helper); every built-in written in Rust, under `extensions/builtin/<module>/`.
- [ ] Verbatim starts with every extension off when asked, for recovery (security model, A8).
- [ ] Extensions in Verbatim's recording of its own runs, built with the hosts: the line kinds `guest`, `import`, `limit` and `guest_end` written by each host's lanes, each host's log in its own subfolder of the recording's folder with the loader's reading of it, and Core's shell granting a host's AppContainer the right to create files in that subfolder only, in a recorded run ([the recording's design](../../books/dev/src/explanation/design/recording.md); what is recorded and what runs again is in [the extensions design](../design/extensions.md), section 17).
- [ ] Every extension host gets what Core and the readers have for finding a fault ([the crash trace](../design/trace.md), [replay by types](../design/replay-by-types.md)): a trace always on, in a ring its parent creates; a dump when it crashes, hangs or is ended, and its ring in every dump Core's shell writes, 2 kept of each kind; checkpoints, so that a dump and a recording replay from a start point; its inputs, calls and hand-offs through the same recorded types, so that live and replay run one loop and a wrong order does not compile; and the same containment of panics, native crashes, fast fails and hangs. The synthesizers get it as extensions. The host's design says how much of a guest's own code replays, and who writes a dump of a contained process, which may write only to its own folder.
- [ ] Measurements on both architectures before any built-in with a hook ships: the crossing, the host turn, instantiation, guest time, a contained host's start, instance memory with many outposts open, and the size each registration adds to an event's cache request; the ledger check names each registration's added cost. The `ci-arm64` job ratifies Cranelift on ARM64; Pulley is switched on only if that ratification or a Cranelift fault requires it.

### Security

From [the security model](../design/security-model.md), with the mitigation ids in brackets, each with the test that proves it.

- [ ] The extension surface's rules (extensions-design, section 5), each with a test, every navigation import at every boundary included.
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

- [ ] Built-ins under `extensions/builtin/<module>/` (planned) with their `locale/` folders.
- [ ] `verbatim-ext` and `verbatim-ext-api` replaced, with `books/extensions/` and the extension install dialog's page rewritten.

## Verification

- The contract suite: a test component per import and export round-tripping every type; refusal of each import outside the world, with the exact message; capability derivation, the matcher grammar and the rules' layering as unit tests; the package reader against paths that escape.
- Matrix cells: every read, step and effect an extension can name, through Core, for UI Automation plain and remote, MSAA and window messages; the registered UI Automation events `window-opened`, `item-status` and `live-region-change`.

## Exit

- An app module is edited and hot-reloaded without restarting Verbatim; a host function a module did not import is unreachable, and a manifest item outside the design is refused at load, both tested.
- File Explorer's first built-in works.

## Progress

Out of scope: 80 rows (Add-on Store, out of scope, 80).
