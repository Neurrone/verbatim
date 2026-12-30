# Don't translate

Part of [the porting guide](readme.md). NVDA mechanisms that are replaced rather than ported. When a function you port uses one, keep the function's logic and write the replacement named here in its place, its doc comment saying how it differs from NVDA's where the reshape would surprise a reader. Each replacement's details are in the idiom or part linked.

| NVDA mechanism | Replaced by |
|---|---|
| The event pump and its queues: `queueHandler`, `core`'s main loop, `api.processPendingEvents` | Core's queue and reducer; a nested pump is the drain, `cx.drain` ([idioms](idioms-flow.md#nested-pump-inside-a-handler)) |
| `queueHandler.queueFunction`, `wx.CallAfter` | a job queued from a transition, or a `Say` from a job ([idioms](idioms-focus.md#queuing-speech-to-the-event-queue-from-a-handler)) |
| `core.callLater`, `wx.CallLater`, `wx.Timer`, `time.sleep` in a handler | `cx.queue_after(delay, job)`, its ticket in the owning record's variant; `cx.run_ahead_after(delay, job)` for `wx.CallLater`; `cx.sleep(delay)` for a `time.sleep` in a loop NVDA runs on its main thread ([idioms](idioms-flow.md#one-shot-delayed-call)) |
| `isScriptWaiting`, `eventHandler.isPendingEvents` | a predicate over Core's queue, which a caret key's wait also reads at each pass ([idioms](idioms-flow.md#is-anything-of-this-kind-pending)) |
| Python's dynamic overlay classes: `chooseNVDAObjectOverlayClasses`, `findOverlayClasses`, `initOverlayClass` | control rules ([the table](extensions.md#from-nvdas-pattern-to-a-rule)), and for what no rule can say a pure classification in Core over a typed read, `behaviours::choose`; the result is the ancestry entry's `Composed` ([idioms](idioms-focus.md#overlay-chosen-by-predicates)) |
| `AutoPropertyObject` and `_get_` properties that read when accessed | per-read types fetched in one batch ([idioms](idioms-state.md#property-memoised-on-the-object)) |
| `NVDAObject` instances held as live objects, and weak tables of them | ids held by records and released by held views ([readers](readers.md#ids-in-answers)) |
| ctypes structures and COM wrappers read in feature code, `winUser` calls | batch steps run by the readers' platform layer ([readers](readers.md)) |
| ctypes structures read across processes, `NVDAHelper` RPC | the injection helper's channel, designed in the browse phase |
| Threads, locks and events in feature code: `threading.Thread`, `Lock`, `Event` | a worker's job whose completion is an input to its owner's record ([idioms](idioms-flow.md#background-work-with-its-result-posted-to-the-main-thread)) |
| `extensionPoints`: `Action`, `Decider`, `Filter` | a record's transition and its effects in a process; hooks or rules for extensions ([idioms](idioms-focus.md#handler-chains-and-extension-points)) |
| `speech.setSpeechMode` around an action | a commit or transition that emits no `Say` ([idioms](idioms-focus.md#speech-switched-off-around-an-action)) |
| `config.conf` read anywhere, `globalVars` | the `Settings` record read at the job's turn, settings travelling in requests ([idioms](idioms-state.md#setting-gated-behaviour)) |
| `globalVars.appArgs.secure` checked at each site | the instance mode parsed once into a type ([idioms](idioms-state.md#process-wide-mode-flag-or-guard-repeated-at-every-site)) |
| Module globals and class attributes holding state | a field of the owning record ([idioms](idioms-state.md#module-or-class-level-mutable-state)) |
| `_()`, `pgettext` and NVDA's translation catalogues | a message of `verbatim-i18n` with NVDA's English text; NVDA's translations never imported ([speech](speech.md#phrases)) |
| `wx` dialogs and helpers in feature code, `gui.message` | the GUI shell, told by and telling Core through inputs |
| The add-on loader: `addonHandler`, `appModuleHandler`'s module loading, `globalPluginHandler` | the extension host, `module.toml` and the loader ([extensions](extensions.md)) |
| `scriptHandler`'s script lookup and `__gestures` tables | the command table in `features.rs` and the hook's published gesture map |
| `log` calls deciding nothing | the `Log` effect in a reducer, elsewhere a call of [verbatim-log](../../crates/deterministic/verbatim-log/src/lib.rs): `log.debugWarning` is `handled!`, `log.io` is `io!`, `log.debug` is `debug!`, and `log.info` is `info!` only for a start, a stop or a launch, else `debug!`; `log.error`, `log.exception` and `log.warning` go by whose failure it is, an application's being `handled!` and Verbatim's own `defect!`, `error!` or `warning!` |
| `watchdog` and its cancellable calls | Core's half-second check, which gives up a wait the user has left, and the outpost's worker abandonment on Core's foreground stop |
| `garbageHandler`, `__del__` | an owner's end dropping its record |
| Try and except that swallow a failed read | the request's typed outcome, matched exhaustively |
