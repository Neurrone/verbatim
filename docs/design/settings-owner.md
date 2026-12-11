# Who owns and writes `settings.toml` in the rewrite: design

Status: revised to Dickson's ruling of 2026-12-12 that Core owns every setting, reviewed once; the saver thread approved (Dickson, 2026-12-10); the speech messages approved (Dickson, 2026-12-12).

Split by phase (Dickson, 2026-12-12): the skeleton builds the saver and Core as the one owner saving the whole file, the speech section passed through unchanged (`docs/roadmap/skeleton.md`, "Who owns the settings and writes `settings.toml` in the rewrite"); the apply step with the speech side, the ring's and dialog's answers and the theme's apply are built with the speech reducer in the product phase (`docs/roadmap/product.md`, "The speech reducer"). Each section below says which half it belongs to.

Terms used here:

- Saver: the one thread in Core's process that writes `settings.toml`, `verbatim-settings-saver`, moved from `crates/verbatim-app/src/saver.rs` into `verbatim-core-shell`.
- Applier: a part of Core's process that puts a setting to use and can refuse it: the speech reducer (a thread with its own posted inbox, `docs/design/protocol.md` change 11), the keyboard hook's thread, and the theme's load on a worker of Core's shell.
- Layer: the base (the file's top-level values) or one profile, as Core's profile stack holds them.
- In effect and persisted: two facts named apart. A setting in effect is Core's value, judged only by Core. A setting persisted is the value the saver last took for the file, judged by nothing: it is only written.

Rules applied:

- The ruling (Dickson, 2026-12-12): Core owns every setting, the speech, theme and keyboard settings included, because Core decides which profiles are active and its process holds the saver. When a setting an applier puts to use changes, on a user's change or a profile switch, Core asks the applier to apply it, and only once it has does Core take it as in effect and save it. Reason: one owner per setting, and a value that could not be applied is never saved. Rare overlaps (a synthesizer replaced while a request is out, the profile changing again before an answer) get no machinery: they are logged and can cost at most a stale value until the next change (Dickson, 2026-12-12).
- The guardian (`docs/design/guardian.md`) relies on two things of this design only: loading and applying the file never panics, and the saver is a thread of Core's process whose panic restarts Core. Its sentence that "the built Core writes no settings ... so nothing is lost" (line 42) becomes false once the saver writes, and the build changes it to the loss sequence 6 accepts. Section 6 gives Core's 1-second step limit and the 15-second exiting limit; line 174 what Core does before `started`.
- The protocol (`docs/design/protocol.md`, change 11): Core's shell posts the speech reducer `Say`, `Profiles`, `StopAllSpeech` and `DropStaleSpeech`; the speech reducer posts Core `SpeechProgress`. The speech reducer's design (`docs/design/speech-reducer.md`, section 7) gives it the saved speech values (`wanted`), a `Commit` that saves them and the speech section's writer; this ruling moves those to Core.
- The state plan (`docs/porting/state.md` 103 to 104, 274) and the configurability phase (`docs/roadmap/configurability.md`: the format for profiles is decided when that phase starts, Dickson, 2026-12-03); the file is a public contract (CLAUDE.md, "Who decides", 1).

## Decision

- **Core owns every setting.** `core.settings` holds the whole file as the base, and the profiles over it; no other thread holds a saved value. The speech reducer keeps only what its running host applied, the state plan's `Applied` version, a separate fact.
- **One thread writes the file** ("Who decides", 3, Dickson, 2026-12-10): the saver, since Core's thread must not block on a write and flush (milliseconds, or longer under a scan or a lock, against its 1-second limit), and one thread draining one port writes in the order posted. Its only poster is Core's thread, through `Effect::Save(Settings)`, the whole file; the per-section writers go.
- **The start's file work** (the bad file's backup, the defaults written for a missing file, the `themes` folder) is the saver's first act, so it is the file's one writer from Core's start and the work stays off Core's way to `started`.
- **Apply, then take and save.** A change to a setting an applier uses is sent to it as a request; the applier's answer, naming what it applied, is the input that makes those values in effect and saved. Core holds no waiting state: the answer carries everything Core needs, and a later answer supersedes an earlier one. A setting no applier refuses (the reader settings, which Core applies itself) is in effect and saved in the step that changes it.

`Effect::Save` is an effect of Core's driver to its own shell, not a message of Core's protocol with its children (Claude, 2026-12-07). `ApplySpeech` replacing `Profiles(Stack)`, and the reply `SpeechApplied` to Core's reducer, are approved ("Who decides", 4; Dickson, 2026-12-12); they are built in the product phase.

## Scope

The skeleton half delivers the saver with `Finish` at a clean exit; the start's file work on it; `Loaded`; Core holding the whole file and emitting `Effect::Save` from `Cx::set_setting`; and the step's exit as a typestate (sequence 7). The speech section is passed through unchanged: Core holds it in the base and writes it back as loaded, nothing changes a speech, theme or keyboard setting at run time, `Effect::Profiles` stays as built, and today's speech pipeline keeps `ReadOnly`, started from Core's loaded file.

The product half is the apply step, built with its appliers: the speech side's and the theme's with the speech reducer, the keyboard's when a command or dialog first changes a keyboard setting; profiles in the file are the configurability phase's.

## The apply step (product phase)

### Speech

Requests, from Core's shell to the speech reducer's inbox, each carrying one `Responder<Applied>` (`crates/verbatim-model/src/protocol/responder.rs`), made by Core's shell from the effect, whose answer or drop posts `Input::SpeechApplied` to Core's inbox:

- `ApplySpeech { values: SpeechValues, asked: Asked }`, from `Effect::ApplySpeech`, which replaces `Effect::Profiles` and `tell_stack`'s push (`crates/verbatim-core-rewrite/src/machinery/reducer.rs` 720 to 727). `values` is the stack's whole speech section: the synthesizer and every synthesizer's values, so that a fallback has its own. `asked` is `Start`, `Stack` (the stack changed) or `Choice` (the user chose a synthesizer, the dialog's `Switch`).
- `ChangeSpeechSetting { setting, change, from }`, kept from the speech reducer's design for the ring's keys and the dialog's controls (a step or a value, clamped to the running host's descriptor), now always sent by Core's shell, the GUI's change going through Core (protocol change 14's rewiring).

Core's shell builds the responder's closure from the effect, so that its answer or its drop posts `Input::SpeechApplied { layer: Layer, kind: Kind, asked: SpeechValues, answer: Option<Applied> }`: the layer the request writes (the stack's top at the step, or the base), `Kind::Apply(Asked)` or `Kind::Change`, and the values asked (for a step, none). These are data of the request, carried by it, not a record Core keeps.

A layer holds its speech values as `SpeechLayer { synthesizer: Option<SynthId>, synths: BTreeMap<SynthId, BTreeMap<SettingId, SettingValue>> }`, the base's every one present; the stack gives each synthesizer's each setting from the newest layer that holds it, then the base, as `Core::setting` reads the reader keys. `SpeechValues` is that merge for the stack.

The speech reducer answers once every `SetSetting` of the request has its host's `SettingApplied` (its `Owed`, in pipe order), with `Applied { running: Running, values: Vec<(SynthId, SettingId, SettingValue)> }`: `Running::AsAsked(SynthId)` or `Running::Fallback(SynthId)`, and the value the host runs for each setting the request named, `Unsupported` ones left out. A voice's change names every setting the host runs after it, since a voice can move the others, as NVDA's ring saves all the synthesizer's settings after a voice change (`nvda/source/synthSettingsRing.py` 95 to 97). A ring step speaks the value it computed, the step clamped to the descriptor's bounds, as NVDA's ring speaks `_getReportValue(val)` (`synthSettingsRing.py` 38 to 41), and the answer names the value the host runs.

Before `Ready`, requests wait in order and are answered at `Ready`; only an `ApplySpeech` replaces a waiting `ApplySpeech` of `Start` or `Stack`, whose dropped responder Core ignores, since the newer one supersedes it. A `Choice` or a `ChangeSpeechSetting` is never replaced.

Core, at `Input::SpeechApplied { answer: Some(applied), .. }`, in turn:

- For `Kind::Change`, every value the answer names is written into `layer` and saved. For `Kind::Apply`, only the values that differ from `asked`, a refused or clamped one, are; `Running::AsAsked` after `Choice` also writes the synthesizer; a `Fallback` writes none, as NVDA's fallback leaves the configured one.
- The same job records each value it wrote in `told_stack`, the speech values last asked, so the stack change the write makes is never asked of the host again. Without it, two ring steps out at once (55, then 60) would have the first answer's write queue an `ApplySpeech` of 55 behind the second step.

At `answer: None` for a `Change` or a `Choice` (the host ended with it owed) Core logs "a speech setting's apply was not answered; the values in effect stand" and changes nothing.

### Keyboard and theme

- **The keyboard hook** applies its `DecisionConfig` and layout tables (`crates/verbatim-core-shell-logic/src/start.rs`, `KeysStart`) as plain values and cannot refuse them, so Core takes a keyboard change in effect and saves it in its step and posts it to the hook thread, with no answer. No path from Core to the hook thread exists today; whether that post is a new kind of message is Dickson's ("Who decides", 4), asked when the first keyboard setting becomes changeable.
- **The theme** is loaded by `Work(LoadTheme)` (speech reducer design, "Rendering moves to Core's shell"), whose one `Worked` answer is the apply's: a loaded theme commits the choice and saves it; one that fails leaves the last choice, logged, nothing saved.

### What NVDA does on a profile switch whose synthesizer settings fail

NVDA commits the switch first, then tells its handlers: `_handleProfileSwitch` rebuilds the configuration and notifies `post_configProfileSwitch` (`nvda/source/config/__init__.py` 522 to 534), whose handlers' exceptions are logged and do not undo it. So the profile stays active whatever fails. `handlePostConfigProfileSwitch` (`nvda/source/synthDriverHandler.py` 582 to 600) then:

- For another synthesizer, cancels speech and calls `setSynth`; one that fails falls back to the previous synthesizer or the next default with `isFallback`, which leaves `config.conf["speech"]["synth"]` naming the profile's (504 to 579).
- For the same one, `loadSettings(onlyChanged=True)`: a voice that cannot be set is logged and the configuration is corrected to the running voice, `c["voice"] = self.voice` (386 to 399); other values are set by `setattr` (400 to 408). At the next save, `pre_configSave` writes the synthesizer's running values into the configuration (`nvda/source/autoSettingsUtils/autoSettings.py` 48, 173 to 180), so what NVDA saves is what the synthesizer runs.

Verbatim matches this with no new state: the stack stays switched, a fallback writes no synthesizer, and a refused or clamped value is written as the host runs it into the profile that was on top. NVDA's ring also writes its value into the top profile in memory as it sets it (`synthSettingsRing.py` 63 to 65), which a switch keeps, so within a session Verbatim's layers hold what NVDA's do. The one difference is when the file is written: Verbatim at every change, NVDA at exit or NVDA+Control+C, already ruled (Dickson, 2026-12-07, the skeleton item: "saving every change as the guardian design relies on").

## The code replaced, mapped

The rows naming `Effect::Profiles`, `ReadOnly` and the old app's speech `Commit` change in the product phase; the rest in the skeleton.

Listed by grep of `ConfigStore`, `settings_of`, `read_settings`, `SpeechStart`, `ReadOnly`, `SpeechSettingsStore`, `KeysStart`, `Effect::Profiles`, `tell_stack`, `told_stack`, `set_setting`, `Profile::base`, `Effect::Exit`, `saver` and `settings.toml` over `crates/` and `xtask/`.

| Item | Where | Becomes |
|---|---|---|
| The file read once, recorded raw and parsed by the start shared with the replay: `read_settings`, `settings_of` over `ConfigStore::from_read`, the defaults with the error for a bad file, nothing written | `crates/verbatim-core-shell/src/first.rs` 44; `crates/verbatim-core-shell-logic/src/start.rs` 56 to 63 | `settings_of` returns `Loaded { File(Settings), Missing, Unreadable(LoadError) }`, for the live shell and the replay alike; the consumers take the file's values or the defaults; `Loaded` then moves to the saver, whose first act backs up, writes the defaults and makes `themes` |
| The warning "the settings file could not be read; the defaults are used" | `crates/verbatim-core-shell/src/main.rs` 152 to 154 | Kept for `Unreadable`; the first act logs how the backup went |
| Read-at-start consumers: `log_filter` (124), `uia` (172), `KeysStart::new` (180), the locale (219), `SpeechStart::new` (220), `settings.reader` into `Start::new` (226) | `main.rs` | Unchanged, except that `Start::new` takes the whole `Settings` for Core's base, after the others have read it, and before `Saver::start` takes `Loaded` |
| `SpeechStart.section` and `ReadOnly`, whose `persist` logs a defect | `crates/verbatim-core-shell/src/speech.rs` 55 to 57, 108, 213, 321 to 355 | Unchanged in the skeleton, the comment at 55 to 56 naming this design; the speech reducer replaces it, started by Core's `ApplySpeech { asked: Start }` |
| `Effect::Profiles(Stack)`, logged by the shell; `told_stack` | `reducer.rs` 218 to 220, 720 to 727; `crates/verbatim-core-shell/src/shell.rs` 1349 to 1353 | `Effect::ApplySpeech(SpeechValues, Asked)`, pushed by the same one path when the stack's speech values change, `told_stack` keeping the speech values last asked; logged by today's shell, posted by the speech reducer's |
| `Profile::base`, the base's file keys as `Option`s | `crates/verbatim-core-rewrite/src/machinery/settings.rs` 103 to 133 | `Base { file: verbatim_config::Settings, unfiled: Unfiled }`: every filed key held as a value, the unfiled ones (`MultiPressTimeout`, `AllowSkimReadingInSayAll`) optional |
| `Core::set_setting` writing the stack's top unless the stack gives the value | `settings.rs` 528 to 536, `Cx::set_setting` 566 to 568 | Returns `#[must_use] Wrote { Base, Profile(ProfileName), Unchanged }`; `Cx::set_setting` pushes `Effect::Save(core.settings.file())` on `Wrote::Base`. A write into a profile saves nothing while the file holds no profiles (Limits) |
| `Effect::Exit(Leaving)` returning `!` from the shell, dropping the effects `write` pushes after `exit_rule` | `reducer.rs` 698 to 710; `shell.rs` 939, 1339 | A step returns `Stepped { effects, end: Option<Exit> }`, `Exit` holding the `Leaving`, made only by `exit_rule`; `steps` applies every effect, then `serve` calls `Shell::exit(Exit) -> !`, which posts `Finish` and waits up to 2 seconds |
| The old app's saver: drain the port, keep the newest of each section, write the whole file, `Finish` | `crates/verbatim-app/src/saver.rs` 25, 102 to 192 | Moved; its `Message` is `Save(Settings)` or `Finish(Sender<()>)`, and it keeps the newest `Settings`, with no sections and no `Changed` flags |
| The old app's `load_config`, `ensure_files_exist`, the `.corrupted.bak` backup, the exit save within `EXIT_SAVE_TIMEOUT` | `crates/verbatim-app/src/main.rs` 602, 627; `verbatim-config` `ensure_files_exist` | The first act, and the 2-second `Finish` at Core's exit; the Configuration File Error box is the product phase's (`docs/roadmap/product.md`) |
| The old app's speech `Commit`, `persist(synth, chosen, values)`, the GUI's theme mutex and `ReaderView` | `crates/verbatim-speech` `SpeechSettingsStore`; `crates/verbatim-app` | The speech reducer's answers to Core; Core's values, read by the GUI through Core in the product phase |
| The atomic write, `settings.toml.tmp` renamed with no flush | `crates/verbatim-config/src/lib.rs` `write_atomic` | Kept, the temporary file flushed before the rename, as NVDA's `FaultTolerantFile` (`nvda/source/fileUtils.py` 37 to 43) (Claude, 2026-12-07) |
| The end-to-end harness's fresh file before every launch | `crates/verbatim-e2e/src/scenario.rs` | Unchanged: the first act writes only for `Missing` or `Unreadable` |
| The replay and the real-API matrix matching `Effect::Exit` and `Effect::Profiles` | `crates/verbatim-scenario-replay/src/core.rs` 626; `crates/verbatim-core-rewrite/src/machinery/acts.rs` 28, 38 | The replay steps `Stepped`, ignores `Save` and `ApplySpeech`, and stops at `end: Some(Exit)`; `acts.rs` gives `Save` and `ApplySpeech` `None` rows |

### API changes

- `verbatim-config`: `enum Loaded { File(Settings), Missing, Unreadable(LoadError) }`, `enum LoadError { Io(PathBuf, io::Error), Parse(PathBuf, toml::de::Error) }`, a not-found read giving `Missing` in one function; `ensure_files_exist` goes. The file seam `trait Disk` (create, write, flush, rename, remove, create_dir_all), `RealDisk`, and the two functions written over it: `write_atomic` (create, write, flush, drop, rename) and `first_act(disk, root, Loaded) -> Settings`. The test tool `ScriptedDisk`, behind a `fixtures` feature.
- `verbatim-core-rewrite` depends on `verbatim-config` (platform-neutral, so the tier rule holds) for `Settings` (Claude, 2026-12-12). `Core::new` takes the whole `Settings`; `Settings::file()` returns the base's.
- `Effect::Save(Settings)` (skeleton); `Effect::ApplySpeech(SpeechValues, Asked)` (product), `Input::SpeechApplied { layer, kind, asked, answer: Option<Applied> }`, `SpeechLayer` in each layer and `Effect::Profiles` going (product); `Effect::Exit` going, `Stepped` and `Shell::exit(Exit) -> !`.
- The state plan's `Unreadable(ParseError)` widens to `Unreadable(LoadError)`, `File(Config)` is `File(Settings)`, and the speech reducer's `wanted` goes (`docs/porting/state.md` 103, 274).

## What users hear

Nothing changes in the skeleton, and nothing differs from NVDA within a session. A save is silent. Verbatim saves every change, as the old app does and the guardian relies on (Dickson, 2026-12-07); NVDA saves at exit when `general.saveConfigurationOnExit` is on and at NVDA+Control+C (`nvda/source/config/__init__.py` 717 to 737), so the two differ only after a crash or with that setting off. A ring step speaks the value it computed, as NVDA's does.

## The tables

Rows naming the speech reducer, the hook, the theme, `ApplySpeech`, `SpeechApplied` or a responder are the product phase's; the rest the skeleton's.

### Facts and owners

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| Every setting in effect: the base (the whole file), the profiles, triggers, choice and hold | Core, `core.settings` | jobs in turn: `Cx::set_setting`, and the job of each `SpeechApplied` and theme `Worked` | `Core::setting`, `Core::stack`; `Settings::file` for `Effect::Save` |
| The speech values last asked | Core's reducer, `told_stack` in place of the stack | `tell_stack`, and the job of each `SpeechApplied` for the values it wrote | `tell_stack`, to ask once per change; never judged against what runs |
| What the running host applied, with its descriptors | the speech reducer, `Running.settings` | the host's `SettingApplied` answers | the speech reducer: the ring, a restarted host |
| The keyboard settings the hook decides with | the hook thread | at start; later Core's post | the hook |
| The persisted value, the whole file | the saver | `first_act`, then each `Save` | the saver, to serialize |
| `settings.toml`, its temporary file, its backup, `themes\` | the saver | the saver | Core's main thread once, before the saver starts; the harness; the user |
| `Loaded` | Core's main thread, then the saver | the read, once | the consumers at start, then the first act |

No saved value is held outside Core: checked by grep, the copies today are `SpeechStart.section` and `ReadOnly` (read only, the skeleton's), the speech reducer design's `wanted` (removed by this design), and the old app's `ReaderView` and theme mutex (deleted with it). The host's applied values and the hook's config are the applied versions, separate facts, and Core never judges them.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| The file loaded, was missing or could not be read | Core's main thread at start | the file | yes: before any writer exists |
| Back up a bad file, write the defaults, make `themes` | the saver's first act | `Loaded` | yes: moved to it before its port is read |
| What a host runs for a request's values, and which synthesizer starts | the speech reducer | its host's answers, in pipe order | yes; Core takes the outcome only from the answer |
| The newest file value | the saver | Core's posts | yes: one poster, a first-in, first-out port |

### Lifecycle states added and removed

- Added: `Loaded`; `Wrote`; `Base { file, unfiled }`; `Stepped`; in the speech reducer, the request's `Responder<Applied>` held with its last `Owed::Setting` (an `Owed` variant, not a new state).
- Core: no waiting state. The responder carries the request's layer and what was asked to the answer.
- Kept: the saver's `Finish`, a one-shot whose drop answers "not finished"; the exit's 2-second bound.
- Removed: the per-section writers, `Changed`'s flags, `ensure_files_exist`, `Effect::Exit`, `Effect::Profiles`, the speech reducer's `wanted`, `Commit` and `Revert` (the dialog's Cancel becomes a change back to the values it opened with, sent through Core).
- Timers: none added.

### States

| Type | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `LoadError` | `Io` with `NotFound`, which must be `Missing` | an `io::Error`'s kind is not a type; one function makes it, unit-tested |
| `Base` | none: a filed key always has a value | |
| `Wrote` | none; ignoring it is refused by `#[must_use]` | |
| `Stepped` | none: `Exit` is not an `Effect`, and only `exit_rule` makes one | |
| `Applied` | a value the request did not name | the speech reducer builds it from the request's own `Owed` entries; Core writes only settings its request named |
| The responder's layer | a profile no longer in the stack | Core's profiles are never removed (`Profiles` has no remove), so the key names one; when the configurability phase removes profiles, an answer for a removed one is dropped and logged |

### Order

| Rule | What keeps it |
|---|---|
| A value is in effect and saved only after its applier applied it | Core writes speech values only in the job of `SpeechApplied`, which only the responder posts; a theme only in its `Worked` |
| Two requests answered in the order sent | one inbox, first in, first out, and one host pipe; each answer writes only its own request's layer |
| An answer's write never asks the host again | the job that writes an answer's values records them in `told_stack` in the same step, before `tell_stack` runs at the step's end |
| The load before the saver; the saver after tracing | the main thread's sequence; `Loaded` moved into `Saver::start` after the consumers' reads, so the borrow checker refuses a later read |
| The first act before any post is read | `run` calls `first_act` for the value its loop starts from |
| A step's `Save` handled before the exit | typestate: `Exit` is not an `Effect`; `steps` returns it only after applying the step's effects |
| Every post before `Finish` written before `Finish` is answered | the port's order; one poster, Core's thread |
| The temporary file flushed before the rename; the backup before the defaults | one function each over `Disk`, unit-tested over `ScriptedDisk` |

### Threads

| Resource | Used by | Blocks on it | Dropped by |
|---|---|---|---|
| The file's read handle | Core's main thread at start | the main thread, before other threads | the main thread |
| The file, its temporary file, backup and `themes\` | the saver | the saver | the saver |
| The saver's port | Core's thread posts, the saver drains | nothing waits to post | the process's end |
| `Finish`'s reply | Core's thread waits up to 2 seconds after `exiting` | Core's thread, only at exit | the saver after answering |
| A request's `Responder<Applied>` | made on Core's thread, answered or dropped on the speech reducer's | nothing: its answer is a post to Core's inbox | the speech reducer |

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The saver thread and its persisted `Settings` | Core's process | the process's end |
| `Loaded` | the main thread, then the saver | the end of the first act |
| A request's responder | the speech reducer: its queue, then its host's `Owed` | the answer; the host's end, or the request's replacement before `Ready`, drops it |
| A post | the saver's port | the next write, or the process's end |

### Failures

| Failure | Becomes |
|---|---|
| The file cannot be read, or does not parse | `Unreadable`: the defaults, a warning; the first act backs it up |
| The backup's remove or rename fails | a warning; no defaults written; the bad file stays until the first save |
| Creating, writing, flushing or renaming the temporary file fails | one warning; the next save writes the whole file again |
| `themes` cannot be made | a warning; the built-in theme |
| A waiting `ApplySpeech` replaced by a newer one before `Ready` | its `answer: None`, ignored: the newer one is answered |
| The host refuses or clamps a value | the value it runs is written into the request's layer and saved; a ring step speaks the value it computed, as NVDA's |
| The asked synthesizer does not start | `Running::Fallback`: no synthesizer written; its values from the request apply |
| The host ends with a request owed | the responder's drop: `answer: None`, logged for a `Change` or a `Choice`; Core's values stand. Rare; the host may run a value Core lacks, or lack one Core holds, until the next change |
| A theme fails to load | the last choice stays, logged, nothing saved |
| The saver panics | containment's restart of Core; its unwritten posts lost |
| `Finish` not answered in 2 seconds | a warning; Core exits |

### Test tools

| Tool | Can produce that the real thing cannot | Cannot produce |
|---|---|---|
| `ScriptedDisk` (`verbatim-config`, `fixtures`) | any `io::Error` at any call; a call held, then released | real error codes, a partial write at power loss |
| `RealDisk` over a temporary folder | none | a full disk, a power loss; a sharing violation is made by opening with no sharing |
| The test `Cx` | a `Cx::set_setting` or a `SpeechApplied` with no command or host behind it | none relevant |
| The speech reducer's scripted host (speech reducer design, Tests) | any `SettingApplied`, in pipe order only | an order the pipe cannot give |

## Sequences

Sequences 2 to 5 are the product phase's; the rest the skeleton's.

1. **A reader setting** (a product port): Verbatim+5's job writes "report new output" off in the base, says "report new output off", and `Effect::Save(file)` goes with the step's effects; the saver writes, flushes, renames.
2. **A ring step.** NVDA+Control+Up Arrow at rate 50 in Notepad, whose profile P is on top: Core's shell sends `ChangeSpeechSetting { Selected, Step, Key }` with a responder for layer P. The speech reducer sets 55, the host accepts, "rate 55" is spoken, and `Applied` names 55; Core writes 55 into P and saves. Two fast steps give 55 then 60, answered and saved in order.
3. **A refused value at a switch.** Focus moves to Word, whose profile asks a voice the host no longer has: Core's stack changes; `ApplySpeech { Stack }` goes before the next `Say`; the host keeps its voice; `Applied` names the kept voice, which differs from the one asked, so Core writes it into Word's profile and saves, as NVDA corrects its configuration's voice.
4. **A synthesizer that does not start at a switch.** The profile names OneCore, which fails; the speech reducer falls back to eSpeak NG with that synthesizer's values from the request; `Running::Fallback(espeak)`: Core writes no synthesizer, as NVDA's `isFallback`.
5. **A switch while a step is out** (rare). A ring step in P is out when focus moves to Q: the inbox keeps the step before Q's `ApplySpeech`, so the host runs Q's values after it, and the step's answer writes into P, its layer. If the host ends meanwhile, the dropped responder is logged and the change is not saved.
6. **The guardian restarts Core.** A change whose step panics is never posted; one posted at the end of step T is lost if Core dies before the saver's rename, the old file whole; a terminated Core's write already in the kernel can land after the new Core loaded the file (protocol, change 18). A restart can read a good file as `Unreadable(Io)` while a dead Core's I/O on it has not ended; the first act then backs it up and writes the defaults, NVDA's behaviour (`config/__init__.py` 545 to 562).
7. **A quit in the same step as a save.** `Stepped { effects: [.., Save(file), ..], end: Some(Exit) }`: `steps` posts the save and every other effect, then `serve` calls `Shell::exit`, which posts `Finish` after it and waits up to 2 seconds.
8. **A bad file at start.** The defaults are used and the error logged; the first act removes the older backup, renames the bad file, and writes the defaults only if both succeeded.

## Cost and limits

- Per change on Core's thread: one clone of the file's value (a few hundred bytes) and one post; only a command or an apply's answer makes one, never an event. Per speech apply: one post each way, in turn, no wait.
- On the saver: one wake per drain; serializing, writing, flushing and renaming, measured by the build (20 runs).
- At exit: at most 2 seconds, inside the guardian's 15-second exiting limit.
- Size: NVDA's save, fault-tolerant write and switch handling are about 70 lines (`config/__init__.py` 713 to 737, `fileUtils.py` 20 to 43, `synthDriverHandler.py` 582 to 600); the skeleton adds about 60 over the moved saver, and the apply step about 60 with the speech reducer. A figure, not a gate.

Limits:

- A change made within one write's time of Core's death is lost; the old file is whole.
- A change whose host ends with it owed is not saved; the host may run a value other than Core's until the next change (sequence 5).
- A hand edit while Verbatim runs is overwritten by the next write. Unknown keys are dropped at the next save: there is no schema version.
- A write into a profile saves nothing while the file holds no profiles; profiles are loaded only in tests until the configurability phase.
- A write that fails is not retried until the next change. In the skeleton a bad file shows no box.
- Until the old app is deleted, its saver and Core's can both write the file, since neither refuses the other's single-instance check; the harness runs one at a time. A secure-desktop copy would run a second saver; NVDA's secure copy writes nothing (`config/__init__.py` 721 to 723), and its placement waits for Dickson (`docs/roadmap/installation.md`).

## Tests

No recording is involved for the skeleton: unit tests and the harness's existing use of the file.

- `verbatim-core-rewrite`, through the test `Cx`: a base write emits `Effect::Save` with the new file; one the stack gives emits none; one into a profile emits none; and, in the product phase, a stack change emits `Effect::ApplySpeech` once; a `Change` answer writes every value it names into its layer, an `Apply` answer only those differing from `asked`, the synthesizer only for `AsAsked` after `Choice`, and `None` changes nothing; two step answers in a row emit no `Effect::ApplySpeech`; a quitting step returns `end: Some(Exit)` after its effects. Each run first against today's code where it can fail.
- `verbatim-config`: `Missing`, `Unreadable(Parse)`, `Unreadable(Io)` from a file opened with no sharing; `write_atomic`'s and `first_act`'s call orders and failures over `ScriptedDisk`.
- The saver (moved): its two tests, the bad file's backup (`crates/verbatim-app/src/main.rs`, run first on the old code), a post before the defaults' write landing after it, a refused rename then a whole write, `Finish` after a post.
- `verbatim-core-shell`: a real `Reducer` stepped through `ControlInput::Quit` applies every effect and returns `Some(Exit)`.
- Product phase, with the speech reducer: its unit tests answer each request once, including a host ended with a request owed and an `ApplySpeech` replaced before `Ready` and a `ChangeSpeechSetting` never replaced; a voice change naming every setting the host runs; an end-to-end step changes the rate by the ring, panics Core and checks the new Core speaks at it.

## Documents the build changes

- `docs/design/guardian.md` 42 (the loss of sequence 6) and 174 (Core reads one file, starts tracing, then the saver's port and thread).
- `docs/design/speech-reducer.md` section 7 and its message tables, : `Profiles` becomes `ApplySpeech`, `SpeechApplied` added, `wanted`, `Commit`, `Revert` and the section writer removed (protocol change 11 already names the two messages).
- `docs/porting/state.md` 103 and 274.
- `books/dev/src/reference/crates/verbatim-core-shell.md`, `verbatim-config.md` and `verbatim-core-rewrite.md` ("Settings"); `books/dev/src/reference/test-coverage.md` rows "Settings persistence" and "A settings file that fails to load".
