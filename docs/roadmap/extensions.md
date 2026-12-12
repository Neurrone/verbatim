# Phase: extensions

This phase delivers the extension API and its host, the built-in extensions that port NVDA's application modules, window-class overlays and the global commands that need only the API, and the synthesizers as extensions: eSpeak NG, OneCore, SAPI 5 with Speech Platform voices, SAPI 4 and Eloquence, all passing one contract suite. It ends with every Windows inbox application's module running as a built-in, an app module editable and hot-reloaded without restarting Verbatim, and every in-scope NVDA item below checked or ruled.

It depends on the skeleton and product phases: Core's queue and jobs, the readers and the generic batch, the committed focus, the speech reducer, and Core's shell launching, holding and ending its children. Office, and the extension interface's second set (acting in the application, text providers, timers and the rest), are the `office` phase's.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (`Extensions`, the extension instances in `Application`, and the hosts' lanes); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "What lives in Core and what in extensions", "What Core may ask", "Verifying extensions", "How the port is run" and "The extensions phase: extensions".
- [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), sections "What lives in Core and what in extensions", "How Core asks the readers", "How the source is organized" and "Verification".
- The design: [extensions-design.md](../design/rewrite/extensions-design.md), with its open questions on their recommended defaults until Dickson rules (its section "Open questions"). [extension-api-additions.md](../design/rewrite/extension-api-additions.md) holds the interfaces it summarises; the `read` interface is [the typed protocol's](../design/typed-protocol.md) section 18 (Dickson, 2026-12-11), whose text replaces the `read` block of both documents, and [extensions-first.md](../design/rewrite/extensions-first.md) the line between Core and built-ins.
- Containment and capabilities: [security-model.md](../design/security-model.md); the synthesizer host: [verbatim-synth-host](../../books/dev/src/reference/crates/verbatim-synth-host.md), to restate against the speech reducer.
- CLAUDE.md, "NVDA provenance": built-ins are GPL tier and may port NVDA's modules; the API crate and SDK are original code.

## Designs needed before building

- The extension design restated against the rewrite's skeleton as built, then audited item by item against what each built-in in this file needs. Every gap named below ("Gap:") goes to Dickson as one list of interface additions, each with the built-ins that need it and whether it serves third-party extensions. It must also settle which borderline commands leave Core (design.md, "What lives in Core and what in extensions"), which waits on that list.
- The synthesizer contract suite and host, restated against the speech reducer: what every synthesizer must pass (speak, stop, marks in order, PCM length exact, settings applied and refused, a cancelled utterance never heard, a hung host judged hung), how native and Wasm synthesizers share one host, and how SAPI 4 and 32-bit SAPI 5 voices reach the reduced x86 host.
- A reader text variant chosen by a rule: TeamTalk's text needs a text provider the reader runs (window messages into the application), which a Wasm module cannot reach. The design decides between a rule action naming a reader-side text variant and the office phase's text provider hook.

Decisions waiting for Dickson:

- The extension design's questions on their provisional defaults: the trust model, the lock-screen rule and the reach of global modules; the API as a contract and its version policy; effects owned by their call with the clipboard's result kind; long-running handlers; scope, taken here on its default as the speech-text stage, the network imports and the data folder with the secret store, the timer staying in `office`; WASI under `wasm32-wasip2`; a focus veto needing a live read before the commit, for Start search and Qt's containers; which process registers the extra UI Automation events.
- The interface additions the audit lists (public contracts, which Dickson decides).
- Speech observers, an open scope question: Repeat and Copy last spoken information need a read of speech history.

Decided: Remote across the secure desktop, the scope question beside speech observers, is in scope, and its item is in [the remote phase](remote.md) (Dickson, 2026-12-03).

## The work

Dispositions: "built-in" is a built-in extension, "core" stays in Core, "not applicable" carries its reason. Each item names what the port needs from the extension interface; "Gap:" marks a need the design does not yet offer.

### The extension machinery

- [ ] Behaviours added or removed for one control under a condition, as NVDA's app modules do in `chooseNVDAObjectOverlayClasses` with `clsList.remove` (`nvda/source/appModules/systemsettings.py:13`): a behaviour rule with a matcher on the control, including one that reads a relative, applied once where a control's behaviours are chosen, in place of dropping the events a behaviour reacts to; the extensions design's limit that a rule cannot match a relative ([the extensions design](../design/rewrite/extensions-design.md), its matcher) changes with it. Built before the first built-in module that needs it (Dickson, 2026-12-10).
- [ ] The API hands an extension Core's facts (the focus, the foreground, the last queued focus, an object) as opaque WIT `resource` handles, judged only by calling the host, never as raw ids it can store and compare, as Core's own `AsOf` values are (Dickson, 2026-12-10); the extensions design is checked for it before this phase's build.
- [ ] The API crate: WIT files as the single source of host and guest bindings and of the Extensions guide's API reference, checked current by `cargo xtask ci`; manifest types and validation that refuse any unrecognised key by name; the matcher grammar with one type and evaluator in `verbatim-model`, its parser in the API crate (extensions-design, sections 4 and 16).
- [ ] Packaging: a `.vext` zip made by hand, installed through a small helper executable and the control plane, never by a flag on `verbatim.exe`; or from the Extensions dialog's Install from file button. Extraction through a hidden staging folder renamed into place once every file is checked; the checks run again at every load (Dickson, 2026-11-09).
- [ ] Claims: at most one installed extension claims an application, above the built-in, and no two modules of one extension claim the same one; a second is refused at install (Dickson, 2026-11-09).
- [ ] A module's opt-ins to events NVDA otherwise drops, such as show events from one control, filled into one table as NVDA's `requestEvents` does (`nvda/source/eventHandler.py:451`).
- [ ] Core's rules that extensions can override sent to the readers as messages, designed with the extensions (Dickson, 2026-12-12): the good and bad UI Automation class lists with the app modules' `isGoodUIAWindow` and `isBadUIAWindow`, the event requests (`requestEvents`, the item above), and the shell roots, which `verbatim-window-classes` holds as defaults.
- [ ] The developer folder as one extension in a host of its own; its module replaces an installed extension's module for the application it claims while present (Dickson, 2026-11-09).
- [ ] Folders: every folder Verbatim writes (settings, installed extensions and their staging folders, the developer folder, compiled code, logs) comes from one resolver of the configuration root, which answers the folder beside the executable in portable mode; built-ins are found from the program folder; compiled code is named by its content, the runtime's version and the architecture, in a cache that can always be rebuilt; the `.vext` helper finds Verbatim only through the control plane and shows a message box that Verbatim must be running when nothing answers; no file association is registered (Dickson, 2026-11-09).
- [ ] Hosts as children Core's shell launches, holds and ends: the built-in host started with Verbatim and always running; an installed extension's host started when first needed and ended when no instance is open; one host per installed extension; the ordinary AppContainer with a memory cap and a processor rate cap (Dickson, 2026-11-09; extensions-design, section 6).
- [ ] The host program on Wasmtime with the component model: a lane per open instance, its store in the worker's arena; the virtual WASI under `wasm32-wasip2`; per-instance memory limits; asynchronous host functions for every blocking import; the abandoned lane after the grace (extensions-design, sections 6 and 16).
- [ ] Core's side of an extension call, built by the Core lane after Dickson decides the wait of a holding call ([design.md](../design/rewrite/design.md), "Open"), which this one item waits for while the rest goes on (Dickson, 2026-12-06).
- [ ] The protocol steps `Instance` with its `Holding` item, `Call` and `Resume`; the instance record in each `Application` with its four variants and the order rule; the `Extensions` record with its five states (extensions-design, sections 6 and 7) (Dickson, 2026-11-28).
- [ ] Capabilities derived from each component's imports, WASI imports included; the install and Extensions dialogs laid out as lists to tab through (applications, commands with their conflicts, warnings only when there are any), worded as the Extensions guide's capabilities page says (Dickson, 2026-11-09).
- [ ] Core's enforcement of the application boundary on every read, made by its one parse of each `read` request into a typed batch ([typed protocol](../design/typed-protocol.md), section 18): its 18 ops (`read-node`, `test` and the sixteen walk kinds) in place of `related`, `ancestors` and `descendants`; matchers and UI Automation conditions as TOML text parsed by Core; refused as `bad-request` before anything is sent, where WIT cannot hold the Rust guarantee: a path over 10, a zero or over-bound budget, count or depth, a pause past its walk's depth, a step naming a later step or one of another API's nodes, a property the slot's API cannot read, and a matcher that does not parse or holds a value of the wrong kind; the context filled only within the instance's scope, ids given to guests as resources Core issued, one resource per API (`uia-node`, `plain-msaa-node`, `ia2-node`, `window-node`) so an API's op takes only its handles, and a paused walk as a resource the guest owns and moves into `resume`; and the lock-screen rule at every send and arrival (extensions-design, section 5).
- [ ] The breaker: three failures to respond within a minute disable an installed extension for the session, spoken with its name, or one built-in module alone; three ends of the built-in host in a minute with no module named turn off every built-in for the session (Dickson, 2026-11-09; extensions-design, section 6). Resource figures per extension in developer mode.
- [ ] Loading on a loader thread of Core's: rules then code, each final; Core takes no input until the built-in extension has left `Loading`; gesture bindings published with the rules; a failed built-in spoken at once (extensions-design, section 7).
- [ ] During a reload the code version travels only on the call: a host is sent no version, a lane never goes back to an older one, and a version no longer in memory is loaded again from the compiled-code cache.
- [ ] Hot reload of developer and built-in module folders in developer mode by validate-then-swap, the folder watch from the `notify` crate with `notify-debouncer-full`, adopted once its source and idle wake-ups are checked; "Loaded", "Reloaded" and "Reload of <module> failed" with the reason's first line (Dickson, 2026-11-09).
- [ ] Application identity resolved once per process by the listener (executable, a console's client, the hosted application of `wwahost.exe`, the parent of `msedgewebview2.exe`) and sent before the first item naming that process.
- [ ] Rules as data: a matcher and an action with a required id and an explicit backend, scoped to the application; window rules, event drops and focus vetoes on cached properties in the listener's filters; node rules and `accept` applied in Core to every focus report, recovery reads included; within a module the later rule wins a property two rules set (Dickson, 2026-11-09); layers lowest first, then holding hooks from the highest down (Dickson, 2026-10-22 and 2026-10-28). A reload of rules re-sends the filters and clears Core's backend verdicts.
- [ ] Focus vetoes and redirects make no read NVDA would not make: a declared veto is judged by the listener from the event's cache; a hook's veto or redirect runs after Core's own read, as NVDA runs `event_gainFocus` after its walk (Dickson, 2026-10-29).
- [ ] Registration matching in Core by one index keyed by application identity and event kind; matchers name only what the event carries, each property a registration names joining that kind's cache request; the sixteen event kinds; `on-node` on the reads a queue entry makes for Core's own speech (extensions-design, section 8).
- [ ] The extra UI Automation registrations (`window-opened`, `item-status`, `live-region-change`) made while an active module registers the kind, after measuring their event rate on a busy desktop.
- [ ] The hooks of extensions-design section 9 with their speech rules, and section 11's behaviours: `ends-on` and `on-cancel` per holding registration, cooperative cancellation, the compute bound set from the built-ins' measured guest time.
- [ ] Objects an extension supplies: today an instance names only nodes a reader made and it holds (`hand-on-focus(node)`, its held ids), and a recogniser returns data to Core, so no extension makes an object. One whose facts the extension owns (NVDA's recognition results and maths objects, made as a `Window` of the focus's window) takes the same shape as Verbatim's own: a reader's node, the window's plain node for these, with a behaviour whose facts the instance supplies on each read, through one new hook in the API, not a second way to hold an object ([live focus](../design/live-focus.md), section 8.5, "What NVDA makes itself"; Dickson, 2026-12-10).
- [ ] Commands and gestures: the hook thread's gesture map published at a version, so module commands follow install, enable and reload; a binding names a number of presses, every press fires at once, the hook thread alone judges whether the same keys are bound to a higher count and stamps the press; a list dialog a command opens is held until that press's multi-press window has closed and every later press of the same keys has answered (Dickson, 2026-11-09). Gesture conflicts listed in the install dialog, not refused.
- [ ] Command order: the user's gesture map first; then by layer, the developer folder or installed extensions, then built-in extensions, then Core's commands, global before application within a layer, so an installed application extension overrides a built-in global one (Dickson, 2026-11-09, 2026-11-10 and 2026-12-03); an application extension's commands follow Core's committed focus (Dickson, 2026-11-10); a command bound with `pass-through = true` sends its key unheld and does not hold the queue (Dickson, 2026-11-28).
- [ ] Load failures: "Built-in modules failed to load" when the built-in folder cannot be read; installed extensions' failures are one sentence, "<n> extensions failed to load", with each marked failed in the Extensions dialog (Dickson, 2026-11-09).
- [ ] The Extensions dialog sits in the Verbatim menu before Preferences (Dickson, 2026-11-09).
- [ ] A developer-folder DLL is loaded from a copy in the compiled-code cache, named by its content, never from the folder, so a build can overwrite it; since a DLL cannot be unloaded safely, a changed DLL restarts the developer folder's host with the new copy; the developer folder's modules are counted by the breaker per module, as built-ins are (Dickson, 2026-11-09).
- [ ] Allowlisting an extension for secure screens is the user's consent, and the allowlist dialog shows the extension's warnings as the install dialog does (Dickson, 2026-11-06).
- [ ] A reload clears the breaker's turned-off set (Dickson, 2026-11-09).
- [ ] Authoring tools are on demand, not in every report: `verbatim-inspect matcher`, `dump-tree --properties` and `match '<matcher>'`; Verbatim+F1's record holds no matcher (Dickson, 2026-11-09).
- [ ] A module that binds a caret key takes its hold away, and passing it through sends the key on unheld; a gesture bound only by an app module, pressed before Core commits the new focus, reaches the application (Dickson, 2026-11-11).
- [ ] The list dialog's record held in the instance record, which sees every press in key order and every command's answer.
- [ ] Effects: `speak`, `speak-node`, `speak-spelling`, `cancel-speech`, `tone`, `browseable-message`, `show-list-dialog`, `click`, `copy-text`, `log`, `set-own`, and the reads `windows-version`, `clock` and `clipboard-text` (extensions-design, section 13).
- [ ] Module settings declared in `module.toml`, shown by Core on a page under the extension's name and kept in the settings file under the extension and module ids; `reads-settings` by public names; values in the context (decided 2026-11-28).
- [ ] Declarations applied as data on the hot path: `sleep-mode` seeding Core's per-application sleep list, and `[typing-echo]`.
- [ ] Strings: each built-in's Fluent strings in its own `locale/` folder (Claude, 2026-12-03); a built-in porting NVDA uses NVDA's English text.
- [ ] Provenance: for every property a rule or hook changed, the module and rule that set it, shown in the focus report.
- [ ] The guest workspace under `extensions/` (planned) with a permissively licensed SDK (bindings, the `Properties` derive, `matcher!`, request builders typed per `read` op whose handles answer the Rust answer types of the typed protocol's section 18, a test helper); every built-in written in Rust, under `extensions/builtin/<module>/`.
- [ ] The speech-text stage kind, a step of the speech reducer's pipeline in a host of its own asked only by the speech pipeline (Dickson, 2026-11-28); its registration names the utterance kinds it takes; Verbatim's own interface speech and its messages about extensions never pass through it; a stage that fails speaks its declared failure indication, never the original text (Dickson, 2026-11-02). What gives speech back from a stage that never answers waits for the ruling on long-running handlers.
- [ ] The network imports (HTTP with every method and streamed bodies, and WebSockets) to named hosts or a host the user enters, in the extension's own host, with loopback reachability from the container measured; re-consent on an update that adds a flow (a new exit, host or device, or a new source in an extension that has an exit).
- [ ] The data folder each extension reads and writes, with its size cap, through a `wasi:filesystem` preopen resolved by `cap-std` once checked from its source; a secret store outside the settings file, shipped with the network imports ([security model](../design/security-model.md), X14).
- [ ] Verbatim starts with every extension off when asked, for recovery (security model, A8).
- [ ] Extensions in Verbatim's recording of its own runs, built with the hosts: the line kinds `guest`, `import`, `limit` and `guest_end` written by each host's lanes, each host's log in its own subfolder of the recording's folder with the loader's reading of it, and Core's shell granting a host's AppContainer the right to create files in that subfolder only, in a recorded run ([the recording's design](../design/recording.md), sections 3.7, 3.10, 3.12 and decision 7) (Dickson, 2026-12-10).
- [ ] Measurements on both architectures before any built-in with a hook ships: the crossing, the host turn, instantiation, guest time, a contained host's start, instance memory with many outposts open, and the size each registration adds to an event's cache request; the ledger check names each registration's added cost. The `ci-arm64` job ratifies Cranelift on ARM64; Pulley is switched on only if that ratification or a Cranelift fault requires it.

### Security

From [the security model](../design/security-model.md), with the mitigation ids in brackets, each with the test that proves it.

- [ ] The extension surface's rules (extensions-design, section 5), each with a test, every navigation import at every boundary included.
- [ ] Installed extensions in hosts of their own, with the round trip measured (X4); a probe inside the host whose every attempt to write outside its data folder, follow a planted junction or hard link out of it, open a socket without importing a network interface, start a process or read the clipboard fails.
- [ ] Compiled code mapped only from where ordinary processes cannot write (X5).
- [ ] The user endpoint takes requests and never commands, with one install dialog at a time (C1, C9), tested by a second request refused while the dialog is open.
- [ ] Installation writes only inside the extension's own folder (X13), tested by the malicious package corpus.

### Synthesizers

Each synthesizer is an extension in a host of its own and passes the one contract suite.

- [ ] The `verbatim_synth_v1` C ABI, the `SynthDriver` trait spelled as C exports, and the adapter crate that generates them; the `verbatim:synth` world with a tone synthesizer component, served by the same host, so Wasm and native engines share one host.
- [ ] Adapters matched by architecture, read from each DLL's file header; the manifest lists only the DLLs; Core picks the machine's own architecture, then x64, then x86, and an extension with none is refused at install (Dickson, 2026-11-09). A reduced x86 host carrying only the adapter loader and the protocol, cross-built for `i686-pc-windows-msvc` by `cargo xtask`, serves 32-bit engines on x64 and ARM64; a full x64 host under emulation serves x64 engines on ARM64 (Dickson, 2026-11-09).
- [ ] Each host's container sets its access entries in the contained launch itself, with a probe child asserting every denial (Dickson, 2026-11-09).
- [ ] The synthesizer container (security model, X6): confirmed before any native code loads, read-only, limited at creation, with the host's messages checked; tested by a probe child asserting every denial on x64 and ARM64 and by a host started with the wrong token loading nothing. A host using processor time with nothing to say is ended (A7), tested by an engine that spins; the fallback after repeated crashes (A3) tested by an engine that crashes on a string; x86 emulation inside the container measured.
- [ ] The host's recovery: a backoff between starts; a start that can be cancelled, so a host that never becomes ready does not hold each utterance; after repeated failures a fallback to eSpeak NG, or to OneCore when eSpeak NG is the one failing, never to silence, saying why (security model, A3); a memory cap.
- [ ] The host's command handling as one pure module both host builds share, and the speech reducer's view of a host as pure state (what the host owes, what drains, a host hung once it has owed a message for the timeout with nothing sent), unit-tested against a model of the pair: every `Speak` ends once, nothing of a cancelled utterance plays, a host that stops answering is judged hung within the timeout. The adapters' mark tables: every mark reported once and in order, the PCM length exact.
- [ ] Pipes carry the audio; a shared-memory PCM ring only if the pipes miss the budget for Eloquence, and then a well-tested crate or one with a `loom` model.
- [ ] eSpeak NG: NVDA's eSpeak driver (`nvda/source/synthDrivers/espeak.py:31`); built-in. Verbatim: `verbatim-synth-espeak` (test-coverage, "Synthesizer drivers").
- [ ] OneCore voices: NVDA's OneCore driver (`nvda/source/synthDrivers/oneCore.py:165`); built-in. Verbatim: `verbatim-synth-onecore`, scenario `switch_to_onecore`.
- [ ] SAPI 5 voices: NVDA's SAPI 5 driver (`nvda/source/synthDrivers/sapi5.py:529`); built-in, x64 host.
- [ ] 32-bit SAPI 5 voices: NVDA's 32-bit SAPI 5 driver (`nvda/source/synthDrivers/sapi5_32.py:12`); built-in, the same extension in the x86 host.
- [ ] Speech Platform voices: NVDA's `mssp` driver, SAPI 5 with Speech Platform's COM classes (`nvda/source/synthDrivers/mssp.py:10`); a variant of the SAPI 5 synthesizer extension (Dickson, 2026-12-03).
- [ ] SAPI 4 voices: NVDA's 32-bit SAPI 4 driver (`nvda/source/synthDrivers/sapi4_32.py:15`); a synthesizer extension in the x86 host (Dickson, 2026-12-03).
- [ ] No speech: NVDA's silence driver, which speaks nothing (`nvda/source/synthDrivers/silence.py:11`); built-in.
- [ ] Eloquence: an adapter written from IBM's documented SDK as `eloquence-x86.dll`, with the engine files supplied by the user; the `eloquence_` scenarios run by Dickson by hand, never in CI. Not an NVDA item.

Ruled not applicable:

- SAPI 4 through WASAPI, NVDA's setting choosing how SAPI 4 audio is played (`nvda/source/config/configSpec.py:52`): every synthesizer returns its audio to Verbatim's mixer, as the contract suite requires.

### Global commands in Core

These global commands stay in Core, because they report or change the extension host's own state.

- [ ] Report the application's module (Verbatim+Control+F1): speaks the active application's file name and the module loaded for it (`nvda/source/globalCommands.py:3453`). Core: the extension host's own state.
- [ ] Reload extensions (Verbatim+Control+F3, and the Tools menu's item): reloads modules without restarting (`nvda/source/globalCommands.py:4521`, `nvda/source/gui/__init__.py:725`). Core: the extension host's own state.

### Installing extensions

- [ ] The install confirmation dialog (`nvda/source/gui/addonGui.py:48`): Verbatim's install dialog built from capabilities. Port.
- [ ] The install error dialogs (`nvda/source/gui/addonGui.py:86`, `nvda/source/gui/addonStoreGui/controls/messageDialogs.py:71`): an extension refused at install, with the reason. Port.
- [ ] The incompatible extensions dialog, listing extensions that cannot load and why (`nvda/source/gui/addonGui.py:272`): an extension whose API track Verbatim no longer serves. Port.

### Built-in extensions

A built-in extension groups related commands and modules by theme, never one command per extension (Dickson, 2026-12-03): the global commands by what they report, and the application modules one extension per application, or per family of applications where NVDA's modules share code. The extensions below are that grouping (Claude, 2026-12-03). A global command is a command of its extension's global module.

#### Window and focus reports

A global module with the commands that report the foreground window and the focus. Report the status bar stays in Core; if the extension design moves it out of Core, it joins this extension.

- [ ] Report title (Verbatim+T): speaks the foreground window's title, falling back to the application's name and then "No title"; twice spells it; three times copies it and says so; refuses below the lock screen while Windows is locked (`nvda/source/globalCommands.py:3210`). Built-in, `reads = ["focus", "foreground"]`. Verbatim: not built.
- [ ] Report focus (Verbatim+Tab): speaks the focused object; twice spells it; three times spells it with character descriptions (`nvda/source/globalCommands.py:2956`). Built-in, `reads = ["focus"]`. Verbatim: in Core (test-coverage, "Report focus"). It speaks Core's committed focus, as NVDA's script does (`nvda/source/globalCommands.py:2957` to 2979), where today's product reads the application's live focus; Verbatim+Tab followed at once by Tab is captured with NVDA first and then matched, since today it says only the new focus or names it twice (Dickson, 2026-11-10).
- [ ] Report the focus's shortcut key (Shift+Numpad 2, laptop Verbatim+Control+Shift+Period, and the Arabic, French, Russian and Ukrainian layouts' own keys): speaks the focused object's keyboard shortcut (`nvda/source/globalCommands.py:3133`; `nvda/source/locale/ar/gestures.ini:9`, `nvda/source/locale/fr/gestures.ini:6`, `nvda/source/locale/ru/gestures.ini:9`, `nvda/source/locale/uk/gestures.ini:11`). Built-in.
- [ ] Read the active window (Verbatim+B): reads every control in the foreground window (`nvda/source/globalCommands.py:3239`). Built-in. Gap: saying all of a node's subtree. Its walk (`docs/design/typed-protocol.md`, site 17; `nvda/source/speech/sayAll.py:171` to 200): the foreground object, then in pre-order its simple first child and simple next siblings, one object per utterance, ending with the walk.

#### Time, date and battery

A global module with the commands that report the system's clock and power.

- [ ] Speak time and date (Verbatim+F12): the time on a first press, the date on a second (`nvda/source/globalCommands.py:486`). Built-in, needs `clock`. Verbatim: in Core (test-coverage, "Speak time and date").
- [ ] Battery status (Verbatim+Shift+B): speaks the battery's charge and, off mains power, the time remaining (`nvda/source/globalCommands.py:3427`). Built-in. Gap: a power-status import.

#### Spoken text and the clipboard

A global module with the commands that speak, show or copy text Verbatim holds or the clipboard holds.

- [ ] Report clipboard text (Verbatim+C): speaks the clipboard's text; twice spells it; three times with descriptions (`nvda/source/globalCommands.py:4101`). Built-in, needs `clipboard-text`.
- [ ] Repeat last spoken information (Verbatim+X): speaks the last utterance again; twice shows it in a browseable message (`nvda/source/globalCommands.py:5566`). Built-in. Gap: reading speech history, which waits on the speech observers scope question.
- [ ] Copy last spoken information (Verbatim+Control+X) to the clipboard (`nvda/source/globalCommands.py:5589`). Built-in, the same gap.

#### System tray and taskbar lists

- [ ] The system tray and taskbar lists (Verbatim+F11, once and twice) as a global module reading File Explorer through `reads` (Dickson, 2026-11-03). They read the MSAA children of the taskbar's `Windows.UI.Input.InputSite.WindowClass` window, the taskbar's buttons under its first child, and click an item at its location, as the `systrayList` add-on does. Verbatim: in Core (test-coverage, "System tray list and task bar").

#### File Explorer

The module `explorer` (`nvda/source/appModules/explorer.py:1`), class choice at `nvda/source/appModules/explorer.py:231`; the extension also holds the `dllhost` module's properties window class, which NVDA takes from the `explorer` module. Verbatim has the shell staging windows' silence, the Alt+Tab switcher and the folder window in Core today (test-coverage, "Shell staging windows", "Alt+Tab switcher", "File Explorer folder window").

- [ ] The Alt+Tab switcher: items spoken alone while Alt is held, and the frame's own focus dropped (`nvda/source/appModules/explorer.py:35`, `nvda/source/appModules/explorer.py:40`). Built-in: a node rule on `alt-held` and a focus veto.
- [ ] The search band's redundant MSAA focus refused (`nvda/source/appModules/explorer.py:48`). Built-in: a focus veto, needed on Windows 11 24H2 and not on 25H2.
- [ ] A list view's duplicate focus on its parent dropped (`nvda/source/appModules/explorer.py:56`). Core's duplicate-focus test, verified against a capture; a rule only if Core's test does not drop it.
- [ ] The notification area: its focus redirected to the focused icon, said nothing while a focus is pending, and the mouse moved out of the way (`nvda/source/appModules/explorer.py:75`, `nvda/source/appModules/explorer.py:80`). Built-in, a holding `on-focus` hook. Gap: the mouse move, which comes with the office phase's mouse imports. A focused toolbar's focused child is found among its children by their focused state (`docs/design/typed-protocol.md`, site 39; `nvda/source/appModules/explorer.py:98` to 106).
- [ ] The Start button as a button whose selected state is not spoken (`nvda/source/appModules/explorer.py:158`). Built-in: a node rule.
- [ ] Details view columns without left-to-right and right-to-left marks in their values (`nvda/source/appModules/explorer.py:176`). Built-in: a node rule `transform`.
- [ ] Read-only edit boxes in properties windows without those marks (`nvda/source/appModules/explorer.py:188`); the same class chosen by the `dllhost` module for older properties windows (`nvda/source/appModules/dllhost.py:18`, `nvda/source/appModules/dllhost.py:19`). Built-in: a node rule.
- [ ] Metadata edit fields read as rich edit text (`nvda/source/appModules/explorer.py:200`). Built-in: a rule choosing the reader's rich edit text.
- [ ] The desktop's WorkerW focus dropped, so "pane" is not said when minimizing (`nvda/source/appModules/explorer.py:207`, `nvda/source/appModules/explorer.py:208`). Built-in: a focus veto.
- [ ] Object fix-ups: the taskbar group menu's name "Application" cleared, context menus unnamed, the address bar's progress bar made layout, and the module's other initial fix-ups (`nvda/source/appModules/explorer.py:396`). Built-in: node rules, `on-node` where one needs a relation.
- [ ] The menu bar's exit focus dropped while another focus is pending, and the shell staging windows (`ForegroundStaging`, `LauncherTipWnd`, `ApplicationManager_DesktopShellWindow`) silent (`nvda/source/appModules/explorer.py:428`). Built-in: a `silent` window rule and a holding `on-focus` hook reading `pending.focus`.
- [ ] Tab switches spoken as a focus when a tab in `TabListView` is selected (`nvda/source/appModules/explorer.py:499`). Built-in: a holding `on-event` on `selection` with one read; the first built-in built, once Dickson has reviewed the extension API.
- [ ] Snap layout results notifications accepted (`nvda/source/appModules/explorer.py:537`). Built-in: an event `accept` rule.
- [ ] A window open in the input panel's process re-sent to its own module (`nvda/source/appModules/explorer.py:484`). Built-in with the emoji panel below. Gap: a verdict handing an event to another application's module.
- [ ] Good UI Automation shell roots, and the module's own application version (`nvda/source/appModules/explorer.py:214`). Built-in: `backend` rules.
- [ ] File Explorer's status bar found by its UI Automation walker and read from its children and grandchildren (`nvda/source/appModules/explorer.py:315` to 389) (Dickson, 2026-12-11).

#### The input panel

The emoji panel, clipboard history, the modern keyboard and the input method candidate window, all NVDA's one module for the input panel's process.

- [ ] The emoji panel, clipboard history and modern keyboard: the module, with browse mode off for clipboard history (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:1`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:167`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:404`). Built-in, after the product phase's input method candidate support.
- [ ] The input method candidate window: the current page and selected candidate spoken when shown and when focus enters it (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:29`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:35`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:54`). Built-in, `on-event` on `shown` and `focus-entered`.
- [ ] Candidate items: numbered, named and described, duplicate selections ignored, a new page spoken whole (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:63`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:104`). Built-in.
- [ ] Emoji panel category items: selection handled around focus restored, repeated or stuck (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:132`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:140`). Built-in. Gap: moving Core's navigator from a hook.
- [ ] Selections in the panel: the new category spoken first, the candidate list itself not spoken, "no emoji" on an empty search (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:175`). Built-in, the same gap.
- [ ] The panel's opening: the most recently used emoji, hardware keyboard suggestions, dictation and clipboard history each announced as they open (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:250`). Built-in, `on-event` on `window-opened`.
- [ ] Name changes in the panel left to the candidate items (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:321`). Built-in.
- [ ] The modern keyboard's notifications spoken (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:372`). Built-in.
- [ ] Focus stuck in the modern keyboard after clipboard history closes, released (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:391`). Built-in.
- [ ] Clipboard history's closing live region not spoken (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:439`). Built-in: a node rule.

#### Calculator

- [ ] Calculator: the module itself, with its name-change cache (`nvda/source/appModules/calculator.py:1`, `nvda/source/appModules/calculator.py:45`). Built-in.
- [ ] Calculator: history and memory items named from their children (`nvda/source/appModules/calculator.py:52`). Built-in: `on-node`.
- [ ] Calculator: typed characters echoed whenever typing echo is "edit controls only" (`nvda/source/appModules/calculator.py:61`). Built-in: a `[typing-echo]` declaration bound to a module setting.
- [ ] Calculator: name changes spoken at once except for results and expressions (`nvda/source/appModules/calculator.py:72`). Built-in: a holding `on-event`.
- [ ] Calculator: the display's update notification, speaking the result unless a digit was typed (`nvda/source/appModules/calculator.py:94`). Built-in: a holding `on-event` with `on-cancel = "drop"`. The result is found by a condition walker's first child, which in a conditional view is the first matching descendant in pre-order, not only a child (`docs/design/typed-protocol.md`, site 36; `nvda/source/appModules/calculator.py:107` to 140).
- [ ] Calculator: Enter, Escape and Delete speak the result (`nvda/source/appModules/calculator.py:153`). Built-in: pass-through commands.
- [ ] Calculator: the digit and operator keys set the flag that stops the result being spoken (`nvda/source/appModules/calculator.py:188`). Built-in: a pass-through command.

#### Start and search

- [ ] Start and search: the search field's text not spoken when Start closes, suggestion names and ancestry fixed (`nvda/source/appModules/searchui.py:1`, `nvda/source/appModules/searchui.py:21`, `nvda/source/appModules/searchui.py:54`, `nvda/source/appModules/searchui.py:55`, `nvda/source/appModules/searchui.py:68`). Built-in: rules and `on-node`.
- [ ] Start and search: the results document's stray focus refused unless an ancestor is focused (`nvda/source/appModules/searchui.py:32`). Built-in, by the ruling on a focus veto needing a live read before the commit (recommended: a rule action reading an ancestor's live focused state in Core's focus read).

#### Other Windows inbox applications

Each application here is one extension, named at the start of its item: Notepad, Settings, Task Manager, Quick Settings, Open With, Voice access and Windows Terminal. NVDA's modules for them share no code.

- [ ] Notepad: tab switches announced on selection, the status bar found for Notepad 11, and the "go to line" field not taken for a dialog (`nvda/source/appModules/notepad.py:1`, `nvda/source/appModules/notepad.py:24`, `nvda/source/appModules/notepad.py:25`, `nvda/source/appModules/notepad.py:81`). Built-in: an `on-event` hook, `status-bar`, a node rule. Its status bar is a condition walker's first match below the foreground, the first matching descendant in pre-order (`docs/design/typed-protocol.md`, site 36; `nvda/source/appModules/notepad.py:45` to 77).
- [ ] Settings: the sound page's volume meters not read as progress bars (`nvda/source/appModules/systemsettings.py:1`, `nvda/source/appModules/systemsettings.py:12`, `nvda/source/appModules/systemsettings.py:13`). Built-in: a node rule. Verbatim: the pages themselves are Core (test-coverage, "Settings app").
- [ ] Task Manager: layout children of a row read as content, its row icons skipped, and its bad UI Automation windows (`nvda/source/appModules/taskmgr.py:1`, `nvda/source/appModules/taskmgr.py:25`, `nvda/source/appModules/taskmgr.py:30`, `nvda/source/appModules/taskmgr.py:31`). Built-in: node rules `presentation`, `backend` rules. Read end to end once the installation phase's UIAccess lets Verbatim read an elevated window; `mockapp` stands in until then. The row is found up from a node while its parent is not content, to automation id `TmViewRow` (`docs/design/typed-protocol.md`, site 37; `nvda/source/appModules/taskmgr.py:14` to 22).
- [ ] Quick Settings: calendar day items named from their text, toggle buttons' repeated item status and value suppressed, the brightness button a button (`nvda/source/appModules/shellexperiencehost.py:1`, `nvda/source/appModules/shellexperiencehost.py:21`, `nvda/source/appModules/shellexperiencehost.py:31`, `nvda/source/appModules/shellexperiencehost.py:38`, `nvda/source/appModules/shellexperiencehost.py:41`, `nvda/source/appModules/shellexperiencehost.py:49`, `nvda/source/appModules/shellexperiencehost.py:50`, `nvda/source/appModules/shellexperiencehost.py:58`). Built-in: node rules, `on-event` on `item-status` and `value-change`.
- [ ] Open With: unlabelled application tiles named from their second child, and the flyout given focus when focus enters it (`nvda/source/appModules/openwith.py:1`, `nvda/source/appModules/openwith.py:15`, `nvda/source/appModules/openwith.py:25`, `nvda/source/appModules/openwith.py:30`, `nvda/source/appModules/openwith.py:35`). Built-in: `on-node`, `on-event` on `focus-entered`. Gap: a node action to focus, from the office phase's node actions.
- [ ] Voice access: its main window read through UI Automation and its notifications always processed and spoken (`nvda/source/appModules/voiceaccess.py:1`, `nvda/source/appModules/voiceaccess.py:19`, `nvda/source/appModules/voiceaccess.py:38`). Built-in: a `backend` rule and a notification `accept` rule.
- [ ] Windows Terminal's second identity as a focus veto rule of the Terminal built-in, judged in the listener: every focus event from a `TermControl` whose UI Automation runtime id starts 14 is dropped, so only the identity starting 42 is announced and followed (Dickson, 2026-11-09). In each of the 156 focus events measured from a 14 identity, a 42 from the same process arrived within 1 second, in either order; where the 14 comes first, "terminal" is said when the 42 arrives instead, the rule's one cost, measured by rerunning the experiment's judge with the order and the gap recorded. Node matchers gain the runtime id, exact and prefix, and the listener's cache carries it. Tests: the terminal announced once and followed for each order of the two identities, and with two panes in one window; the `windows_terminal_` scenarios without the optional repeated "terminal". Evidence: `experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`.

Not a built-in extension:

- [ ] Hosted applications (`wwahost`) named by the application they host, their content not taken for a browse document (`nvda/source/appModules/wwahost.py:1`, `nvda/source/appModules/wwahost.py:41`). Core: application identity, which extensions build on.

Ruled not applicable:

- The Client Server Runtime process's module (`nvda/source/appModules/csrss.py:1`, `nvda/source/appModules/csrss.py:16`): it works around NVDA's own check of whether a process is alive, which Verbatim does not make.

#### Self-voicing applications

One extension of `sleep-mode` declarations for applications with speech of their own.

- [ ] Sleep mode on by default for Cicero, DocTTS, Dosvox, EsySuite and OBU, applications with speech of their own (`nvda/source/appModules/cicero.py:6`, `nvda/source/appModules/doctts.py:4`, `nvda/source/appModules/dosvox.py:4`, `nvda/source/appModules/esysuite.py:16`, `nvda/source/appModules/obu.py:12`). Built-in: `sleep-mode` declarations seeding Core's list.

#### Third-party applications

Each application is one extension, named at the start of its items. Each is triaged first against stock Verbatim, and only what is still needed is ported.

- [ ] 1Password: name, item status and enabled property changes ignored, which it floods (`nvda/source/appModules/1password.py:1`, `nvda/source/appModules/1password.py:11`). Built-in: event drop rules.
- [ ] Audacity: ampersands removed from button names (`nvda/source/appModules/audacity.py:1`, `nvda/source/appModules/audacity.py:11`, `nvda/source/appModules/audacity.py:12`). Built-in: a node rule `transform`.
- [ ] Eclipse: the module, with tree views' early focus on the old item refused (`nvda/source/appModules/eclipse.py:1`, `nvda/source/appModules/eclipse.py:167`, `nvda/source/appModules/eclipse.py:177`, `nvda/source/appModules/eclipse.py:187`). Built-in: a focus veto. Eclipse's SWT widgets are read through MSAA, not the Java bridge.
- [ ] Eclipse's editor: value changes from selection ignored, suggestions announced and closed with the caret, Enter and Escape closing the completion list, Tab completing (`nvda/source/appModules/eclipse.py:23`, `nvda/source/appModules/eclipse.py:24`, `nvda/source/appModules/eclipse.py:29`, `nvda/source/appModules/eclipse.py:36`, `nvda/source/appModules/eclipse.py:49`, `nvda/source/appModules/eclipse.py:123`). Built-in, pass-through commands and hooks.
- [ ] Eclipse: read the selected completion's documentation (Verbatim+D) (`nvda/source/appModules/eclipse.py:63`). Built-in, a command with one read.
- [ ] Eclipse: completion list items spoken on selection (`nvda/source/appModules/eclipse.py:137`, `nvda/source/appModules/eclipse.py:138`). Built-in.
- [ ] ESET: descriptions cleared, focus always accepted, a value equal to the name dropped (`nvda/source/appModules/egui.py:1`, `nvda/source/appModules/egui.py:10`, `nvda/source/appModules/egui.py:11`). Built-in: node rules.
- [ ] foobar2000: the module, its status bar times and focus on the playlist (`nvda/source/appModules/foobar2000.py:1`, `nvda/source/appModules/foobar2000.py:110`, `nvda/source/appModules/foobar2000.py:119`, `nvda/source/appModules/foobar2000.py:122`). Built-in.
- [ ] foobar2000: report remaining, elapsed and total time (Control+Shift+R, Control+Shift+E, Control+Shift+T) (`nvda/source/appModules/foobar2000.py:157`, `nvda/source/appModules/foobar2000.py:183`, `nvda/source/appModules/foobar2000.py:201`). Built-in, commands reading the status bar.
- [ ] Media Player Classic: the status window read as a status bar (`nvda/source/appModules/mplayerc.py:1`, `nvda/source/appModules/mplayerc.py:11`, `nvda/source/appModules/mplayerc.py:12`). Built-in: a node rule.
- [ ] Microsoft Management Console: tables read as lists, cells as list items without position (`nvda/source/appModules/mmc.py:1`, `nvda/source/appModules/mmc.py:16`, `nvda/source/appModules/mmc.py:25`, `nvda/source/appModules/mmc.py:31`, `nvda/source/appModules/mmc.py:58`, `nvda/source/appModules/mmc.py:59`). Built-in: node rules.
- [ ] Poedit: the module and its window control ids, its rich edit fields labelled and list items fixed (`nvda/source/appModules/poedit.py:1`, `nvda/source/appModules/poedit.py:30`, `nvda/source/appModules/poedit.py:82`, `nvda/source/appModules/poedit.py:231`, `nvda/source/appModules/poedit.py:241`, `nvda/source/appModules/poedit.py:254`). Built-in: node rules.
- [ ] Poedit: report translator notes, comments, old source text and translation warnings (Control+Shift+A, C, O, W), twice in a browseable message (`nvda/source/appModules/poedit.py:135`, `nvda/source/appModules/poedit.py:160`, `nvda/source/appModules/poedit.py:186`, `nvda/source/appModules/poedit.py:212`). Built-in, commands.
- [ ] Spotify: focus on dead Chromium objects ignored, and focus fixed when Spotify comes to the foreground (`nvda/source/appModules/spotify.py:1`, `nvda/source/appModules/spotify.py:15`, `nvda/source/appModules/spotify.py:16`, `nvda/source/appModules/spotify.py:26`). Built-in.
- [ ] Microsoft Teams: menus opened as pop-overs raise no menu start (`nvda/source/appModules/teams.py:1`, `nvda/source/appModules/teams.py:12`, `nvda/source/appModules/teams.py:16`, `nvda/source/appModules/teams.py:17`). Built-in: an event drop rule.
- [ ] TeamTalk 4 Classic: the VU meter not read as a progress bar, the chat window's text read as ANSI (`nvda/source/appModules/teamtalk4classic.py:1`, `nvda/source/appModules/teamtalk4classic.py:11`, `nvda/source/appModules/teamtalk4classic.py:12`, `nvda/source/appModules/teamtalk4classic.py:17`). Built-in. Gap: the reader text variant (design above).
- [ ] Total Commander: "left" or "right" said on moving between panels, and selected items read (`nvda/source/appModules/totalcmd.py:1`, `nvda/source/appModules/totalcmd.py:16`, `nvda/source/appModules/totalcmd.py:17`, `nvda/source/appModules/totalcmd.py:22`, `nvda/source/appModules/totalcmd.py:23`). Built-in, an `on-focus` hook. The panel is found up by window class, then by `previous` to class `TPanel` (`docs/design/typed-protocol.md`, site 37; `nvda/source/appModules/totalcmd.py:28` to 32).
- [ ] uTorrent: a list view's focus every second ignored (`nvda/source/appModules/utorrent.py:1`, `nvda/source/appModules/utorrent.py:21`, `nvda/source/appModules/utorrent.py:64`, `nvda/source/appModules/utorrent.py:65`). Built-in: a focus veto.
- [ ] VIP Mud: new output spoken and kept, and the last messages read (Control+1 to Control+9) (`nvda/source/appModules/vipmud.py:1`, `nvda/source/appModules/vipmud.py:21`, `nvda/source/appModules/vipmud.py:26`, `nvda/source/appModules/vipmud.py:37`, `nvda/source/appModules/vipmud.py:45`, `nvda/source/appModules/vipmud.py:46`). Built-in, a following `on-event` and commands.
- [ ] Web conference plugin: its redundant progress bar not announced (`nvda/source/appModules/webconferenceplugin.py:1`, `nvda/source/appModules/webconferenceplugin.py:13`, `nvda/source/appModules/webconferenceplugin.py:14`). Built-in: a node rule.
- [ ] Zoom: alerts from its chat notification window spoken (`nvda/source/appModules/zoom.py:1`, `nvda/source/appModules/zoom.py:11`). Built-in. Gap: an `alert` event kind.

#### Windows common controls

Global modules for NVDA's overlays on standard Windows controls, chosen by window class.

- [ ] The month calendar: read as a calendar with its date as the value, and the date spoken after each arrow, Home, End, Page Up and Page Down (`nvda/source/NVDAObjects/IAccessible/SysMonthCal32.py:11`, `nvda/source/NVDAObjects/IAccessible/SysMonthCal32.py:21`, `nvda/source/NVDAObjects/IAccessible/SysMonthCal32.py:40`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2889`). Built-in: a node rule and pass-through commands in a global scope for the class.
- [ ] The HTML Help keyword list: no sibling navigation, and its focused item spoken when the list gains focus (`nvda/source/NVDAObjects/IAccessible/hh.py:13`, `nvda/source/NVDAObjects/IAccessible/hh.py:45`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2890`). Built-in: an `on-focus` redirect.

#### UI toolkits

Global modules for NVDA's overlays on the Delphi, Qt and DevExpress toolkits, chosen by window or element class.

- [ ] Delphi: rich views read without a name as static text or edit fields, group boxes as groupings, forms as dialogs, tab sheets as property pages (`nvda/source/NVDAObjects/IAccessible/delphi.py:6`, `nvda/source/NVDAObjects/IAccessible/delphi.py:14`, `nvda/source/NVDAObjects/IAccessible/delphi.py:22`, `nvda/source/NVDAObjects/IAccessible/delphi.py:27`, `nvda/source/NVDAObjects/IAccessible/delphi.py:31`, `nvda/source/NVDAObjects/IAccessible/delphi.py:35`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2853` to 2883). Built-in: node rules by window class.
- [ ] Qt: a client with one widget redirects focus to it, containers and table rows bounce focus to their active child, a menu's late focus refused, layered panes and the application's description fixed (`nvda/source/NVDAObjects/IAccessible/qt.py:35`, `nvda/source/NVDAObjects/IAccessible/qt.py:60`, `nvda/source/NVDAObjects/IAccessible/qt.py:76`, `nvda/source/NVDAObjects/IAccessible/qt.py:109`, `nvda/source/NVDAObjects/IAccessible/qt.py:115`, `nvda/source/NVDAObjects/IAccessible/qt.py:121`, `nvda/source/NVDAObjects/IAccessible/qt.py:127`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2898` to 2910). Built-in: rules and `on-focus` redirects; a container's focus accepted when it has an active child waits on the same ruling. The active child (`docs/design/typed-protocol.md`, site 24; `nvda/source/NVDAObjects/IAccessible/qt.py:13` to 52) is the first child then `next` for `childCount` steps, guarded against a self-loop, to the first focused or selected, else over `children`; the one-widget client reads its first child, that child's `next`, and the latter's first child's role.
- [ ] Qt table cells: Tab and the arrows move by column and speak the newly focused cell (`nvda/source/NVDAObjects/IAccessible/qt.py:84`, `nvda/source/NVDAObjects/IAccessible/qt.py:87`, `nvda/source/NVDAObjects/IAccessible/qt.py:94`). Built-in, pass-through commands.
- [ ] DevExpress rich edit: its broken text pattern not used (`nvda/source/NVDAObjects/UIA/__init__.py:2921`). Built-in: a rule.

#### Visual Studio

- [ ] Visual Studio IntelliSense: the selected item spoken at once, the list's live region silenced, completion tool tips' duplicate opens dropped (`nvda/source/NVDAObjects/UIA/VisualStudio.py:18`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:22`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:41`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:44`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:61`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:69`). Built-in.

## Verification

- The contract suite for extensions: a test component per import and export round-tripping every type; refusal of each import outside the world, with the exact message; capability derivation as a generated test; the matcher grammar and the rules' layering as generated tests; the package reader against paths that escape.
- The synthesizer contract suite, run against every synthesizer in this file; WASAPI by loopback capture on this machine; the one local audible scenario family.
- Each built-in that ports NVDA has its scenarios run with live NVDA, its module or `globalCommands` script the reference; the tray lists use transcripts Dickson approves.
- Recordings and live scenarios for: Report title, time and date, Report focus, the shortcut key report, clipboard text, the tray and taskbar lists (`tray_list_and_task_bar`), File Explorer (`explorer_folder_window`, `quick_link_menu`, `alt_tab_switcher`, its tab switch and notification area), Notepad's tabs and status bar, Calculator, Settings (`settings_combo_box_expanded`, `settings_search_suggestions_reentered`), Task Manager once UIAccess exists, Quick Settings, Open With, Start search (after the `browse` phase, since its results are a Chromium document read through IAccessible2), the emoji panel and clipboard history, Windows Terminal's two identities, and `switch_to_onecore`. Eloquence: the `eloquence_` scenarios, run by Dickson by hand.
- Each third-party application above counts as supported only once it has live scenarios on the runner, which needs the application installed there; until then its module is replayed only.
- Matrix cells this phase fills: the UI Automation events `window-opened`, `item-status` and `live-region-change` as registered by the listener; every read, step and effect an extension can name, through Core, for UI Automation plain and remote, MSAA and window messages.

## Exit

- Every item above checked or ruled; the interface additions decided by Dickson.
- An app module can be edited and hot-reloaded without restarting Verbatim; a host function a module did not import is unreachable from it, and a manifest item outside the design is refused at load, both tested.
- Every synthesizer passes the contract suite; Eloquence speaks through Verbatim under the sandbox, with the latency scenario green in Dickson's run of the `eloquence_` scenarios.
- The inbox built-ins' scenarios are green, and their NVDA reference runs come down once every NVDA item of their module is implemented.

## Progress

Parity: 0 of 94 NVDA items in scope done.

Out of scope: 104 rows (AkelPad, 8 rows, by Dickson's ruling of 2026-12-03; application modules for discontinued applications: AIM, Azardi, Instantbird, LoudTalks, Miranda IM, MSN Messenger, Lotus Symphony, Tween, Windows Live Mail, Outlook Express and the Windows 7 Calculator; and the add-on store).
