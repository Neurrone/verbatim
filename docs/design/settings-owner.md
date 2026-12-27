# Who owns and writes `settings.toml` in the rewrite: design

Status: reviewed; the saver thread and the speech messages approved.

In halves. The saver half, part of [the commands' keys and saved settings](../roadmap/command-keys-settings.md), is the saver, with Core as the one owner saving the whole file. The speech half is the apply step: its first part, `ApplySpeech`, Core's side of it and [the speech reducer](../../books/dev/src/explanation/design/speech.md)'s, is built, and so are the commands of the synthesizer settings ring, which change a speech setting while the synthesizer runs and save it; changing the synthesizer, the theme's apply and the settings themselves come with the speech phase's second part ([its order](../roadmap/speech-reducer.md)). The saver half is built (`crates/verbatim-core-shell/src/saver.rs`, `crates/verbatim-config/src/store.rs`). Each section says which half it belongs to.

Terms used here:

- Saver: the one thread in Core's process that writes `settings.toml`, `verbatim-settings-saver`, moved from legacy:crates/verbatim-app/src/saver.rs into `verbatim-core-shell`.
- Applier: a part of Core's process that puts a setting to use and can refuse it: the speech reducer ([Speech](../../books/dev/src/explanation/design/speech.md)), the keyboard hook's thread, and the theme's load on a worker of Core's shell.
- Layer: the base (the file's top-level values) or one profile, as Core's profile stack holds them.
- In effect and persisted: two facts named apart. A setting in effect is Core's value, judged only by Core. A setting persisted is what the file holds, judged by nothing: it is only written.

Rules applied:

- Core owns every setting, the speech, theme and keyboard settings included, because Core decides which profiles are active and its process holds the saver. When a setting an applier puts to use changes, on a user's change or a profile switch, Core asks the applier to apply it, and only once it has does Core take it as in effect and save it. Reason: one owner per setting, and a value that could not be applied is never saved. Rare overlaps (a synthesizer replaced while a request is out, the profile changing again before an answer) get no machinery: they are logged and can cost at most a stale value until the next change.
- The guardian (`books/dev/src/reference/adr/0010-the-guardian.md`) relies on two things of this design only: loading and applying the file never panics, and the saver is a thread of Core's process whose panic restarts Core. The loss sequence 6 accepts is one of its limits.
- [Speech](../../books/dev/src/explanation/design/speech.md), "The messages", says what passes between Core's shell and speech.
- The state plan (`docs/porting/state.md`, "Core: feature records") and the configurability phase (`docs/roadmap/profiles.md`: the format for profiles is decided when that phase starts); the file is a public contract (CLAUDE.md, "Who decides", 1).

## Decision

- **Core owns every setting.** `core.settings` holds the whole file as the base, and the profiles over it; no other thread holds a saved value. The speech reducer keeps only what its running host runs, a separate fact.
- **One thread writes the file** ("Who decides", 3): the saver, since Core's thread must not block on a write and flush (milliseconds, or longer under a scan or a lock, against its 1-second limit), and one thread draining one port writes in the order posted. Its only poster is Core's thread, through `Effect::Save(Settings)`, the whole file; the per-section writers go.
- **The start's file work** (the bad file's backup, the defaults written for a missing file, the `themes` folder) is the saver's first act, so it is the file's one writer from Core's start and the work stays off Core's way to `started`.
- **Apply, then take and save.** A change to a setting an applier uses is sent to it as a request; the applier's answer, naming what it applied, is the input that makes those values in effect and saved. For speech, only a value the user asked for that the answer gives is saved. A setting no applier refuses (the reader settings, which Core applies itself) is in effect and saved in the step that changes it.

`Effect::Save` is an effect of Core's driver to its own shell, not a message of Core's protocol with its children (Claude, 2026-12-07). `ApplySpeech` and its answer `SpeechApplied` are messages of Core's protocol ("Who decides", 4), approved. A change of one setting has no message of its own (Dickson, 2026-12-27).

## Scope

The saver half delivers the saver with `Finish` at a clean exit; the start's file work on it; `Loaded`; Core holding the whole file and emitting `Effect::Save` from `Cx::set_setting`; and the step's exit as a typestate (sequence 7). Of the speech section, only a change of the running synthesizer's settings writes anything ("Speech"). Nothing changes a theme or keyboard setting at run time: Core holds those in the base and writes them back as loaded.

The speech half is the apply step, built with its appliers: speech's in the two parts above, the theme's in the second, the keyboard's when a command or dialog first changes a keyboard setting; profiles in the file are the configurability phase's.

## The apply step

### Speech

**Built in the first part:**

- **What Core holds.** The file's `[speech]` section, `SpeechConfig`, in the base with the rest of the file (`core.settings`), and no second form of it. `Settings::speech_wanted` (`crates/verbatim-core-rewrite/src/machinery/settings.rs`), the one function that makes a request, takes each synthesizer's `Wanted` from it, leaving out a number out of range, of which Core's main thread warns at the start (`warn_of_numbers`, `crates/verbatim-core-shell-logic/src/start.rs`). `Wanted` and the types of the request and its answer are `verbatim-model`'s (`synth.rs`), since Core depends on neither `verbatim-speech` nor `verbatim-config`.
- **What Core asks.** `Effect::ApplySpeech { request, asked }` is the first effect of Core's first step. `asked`, a `SynthRequest` (`crates/verbatim-model/src/synth.rs`), is one complete form for every request (Dickson, 2026-12-27): the synthesizer to run, those to try after it, and whether leading silence is left out. A setting not named is to have the synthesizer's own value. The first request's number is Core's first, so that the numbers minted later do not move (Claude, 2026-12-23). The synthesizers are the one that runs, if one does, then the chosen one, eSpeak NG and OneCore, each once and with its own settings, so the reducer needs no other list. The one that runs is first because after a fallback the chosen one would else be started again at every step of the ring. With none chosen, eSpeak NG is. Speech is told of no change of the profile stack, since no profile holds a speech value.
- **What Core keeps.** `SpeechSettings`: `Starting(RequestNumber)` until the first answer, which its `Ready` waits for, then `Runs`, with the synthesizer, its settings as last answered, and what is asked and not answered.
- **`Input::SpeechApplied { request, running }`**, in `FellBack`'s place. Where the running synthesizer is not the first listed, Core says "Windows OneCore voices could not be started. Using eSpeak NG.": owed to the first focus if none is committed, as today, else said by a job of its own, as `Input::Say` is. A synthesizer the settings name that Verbatim has not is said as written: its host answers `Unavailable`.
- **`NoSpeech(tried)`** ends Core with `CoreEnd::NoSpeech`.
- **`drop_stale_focus_speech`**, `true` by default, is NVDA's `cancelExpiredFocusSpeech` (`nvda/source/config/configSpec.py` 371). With `false`, a focus's announcement is said as speech about nothing (`Shared::say_of`, `machinery/reducer/calls.rs`), as NVDA then gives it no command to cancel it by (`nvda/source/eventHandler.py` 296 to 309), so `commit_and_run` finds nothing stale to drop, and one made after the focus left its control is still said (Claude, 2026-12-23). The reducer is never told of it.
- **`trim_leading_silence`**, `true` by default, is NVDA's `trimLeadingSilence` (`nvda/source/config/configSpec.py` 51). Every request says it, and the reducer uses it from the next part on. With `false`, a part's audio is played from its first frame, as that of a part that begins with a break is whatever the setting says, since its silence was asked for (`nvda/source/nvwave.py` 336 to 339). NVDA's own dialog starts the synthesizer again to change it (`nvda/source/gui/settingsDialogs.py` 4920 to 4924 and 4963 to 4966), only because its player reads the setting as it opens (`nvda/source/nvwave.py` 259 to 264).
- **The first answer saves nothing.** A value a host refused is logged with the one it runs, and the file keeps what the user wrote, as today.

**A change while the synthesizer runs**, made by the synthesizer settings ring's commands (`crates/verbatim-core-rewrite/src/features/synth_settings_ring.rs`, `crates/verbatim-core-rewrite/src/machinery/settings/speech.rs`, `crates/verbatim-speech/src/reducer/hosts/changing.rs`):

- **The request** is `ApplySpeech` again, whole, with the values asked and not yet answered in place of the file's for the synthesizer that runs. Once answered, a value not taken is asked for no more, and the file's is named in its place.
- **A command's part.** `Core::ring_settings` gives each setting with its bounds, at the value last asked of it or else the one speech last answered. While no synthesizer runs yet there are none, and the ring's keys say and do nothing (Dickson, 2026-12-27). A step asks also for the value Core believes the setting has, as at the end of its range, since only speech knows what runs (Claude, 2026-12-27). `Cx::ask_speech_setting` sends the request; the command then says the value it computed, as NVDA's ring does (`nvda/source/synthSettingsRing.py` 38 to 41), and the host sets the value before it speaks those words.
- **The reducer** finds each value that differs from what it holds for its next host, gives it to the one that runs, and holds it. It leaves out one it remembers its hosts were lost at or refused ([Speech](../../books/dev/src/explanation/design/speech.md), "The synthesizer's hosts"). It answers the newest request alone, once a host that has started owes no setting, which is at once where nothing differs. With no host up it starts none: the words that follow do.
- **The answer** is again `SpeechApplied`, with every value the host now runs. A job takes it, and judges by it every value asked and not answered, those of requests the newest replaced among them. One to any but the newest request is late, and changes nothing.
- **Saving.** Only a value the answer gives that the user asked for since the last answer Core took is written, into the base's section of the running synthesizer, and saved. A newer step may have replaced it: from 70 to 72 and quickly to 75, which is refused, the answer gives 72, and 72 is saved, since NVDA's ring puts each step in its configuration (`nvda/source/synthSettingsRing.py` 63 to 65). Core keeps each value asked once, so never more than the setting can have. A newest value refused, clamped or dropped is logged with the one that runs; where that one was never asked for, the file keeps the user's.
- **A value that differs and was not asked is never saved**, though NVDA's ring saves them all after a voice change (`synthSettingsRing.py` 92 to 98): it may be one a restart dropped, of which Core is not told, and saving it would replace the user's. No driver of Verbatim's changes another setting with the voice. The first that does needs the reducer to tell Core which values moved with the voice's own `SettingApplied`.
- **The synthesizer's choice** is never written by a change of its settings, so a fallback never becomes the user's choice.

**Not built:**

- **Core's side of another synthesizer while one runs**, with the Select Synthesizer dialog ([the GUI phase](../roadmap/gui.md)). Speech's is built. Core will list the one switched to first and the one that runs next. Once a switch begins, it lists only saved values, asks nothing until the answer, and saves the choice only where the answer names the synthesizer switched to, as NVDA's `isFallback` (`nvda/source/synthDriverHandler.py` 543 and 544).
- **A profile's speech values**, with [configuration profiles](../roadmap/profiles.md).

### Keyboard and theme

- **The keyboard hook** applies its `DecisionConfig` and layout tables (`crates/verbatim-core-shell-logic/src/start.rs`, `KeysStart`) as plain values and cannot refuse them, so Core takes a keyboard change in effect and saves it in its step and posts it to the hook thread, with no answer. No path from Core to the hook thread exists today; whether that post is a new kind of message is Dickson's ("Who decides", 4), asked when the first keyboard setting becomes changeable.
- **The theme** is loaded by `Work(LoadTheme)` (second part), whose one `Worked` answer is the apply's: a loaded theme commits the choice and saves it; one that fails leaves the last choice, logged, nothing saved.

### What NVDA does on a profile switch whose synthesizer settings fail

NVDA commits the switch first, then tells its handlers: `_handleProfileSwitch` rebuilds the configuration and notifies `post_configProfileSwitch` (`nvda/source/config/__init__.py` 522 to 534), whose handlers' exceptions are logged and do not undo it. So the profile stays active whatever fails. `handlePostConfigProfileSwitch` (`nvda/source/synthDriverHandler.py` 582 to 600) then:

- For another synthesizer, cancels speech and calls `setSynth`; one that fails falls back to the previous synthesizer or the next default with `isFallback`, which leaves `config.conf["speech"]["synth"]` naming the profile's (504 to 579).
- For the same one, `loadSettings(onlyChanged=True)`: a voice that cannot be set is logged and the configuration is corrected to the running voice, `c["voice"] = self.voice` (386 to 399); other values are set by `setattr` (400 to 408). At the next save, `pre_configSave` writes the synthesizer's running values into the configuration (`nvda/source/autoSettingsUtils/autoSettings.py` 48, 173 to 180), so what NVDA saves is what the synthesizer runs.

Verbatim matches this with no new state: the stack stays switched, a fallback writes no synthesizer, and a refused or clamped value is logged, and the profile keeps the user's value ([the parity entry](../parity/speech-audio.md)). NVDA's ring also writes its value into the top profile in memory as it sets it (`synthSettingsRing.py` 63 to 65), which a switch keeps. Within a session Verbatim's layers hold what NVDA's do, but for a refused or clamped value and, until its answer's job has run, a value just asked. When the file is written differs too: Verbatim at every change, NVDA at exit or NVDA+Control+C, already ruled (the skeleton item: "saving every change as the guardian design relies on").

## The code replaced, mapped

The rows naming `ReadOnly` and the old app's speech `Commit` change with speech; the rest with the saver.

Listed by grep of `ConfigStore`, `settings_of`, `read_settings`, `SpeechStart`, `ReadOnly`, `SpeechSettingsStore`, `KeysStart`, `set_setting`, `Profile::base`, `Effect::Exit`, `saver` and `settings.toml` over `crates/` and `xtask/`.

| Item | Where | Becomes |
|---|---|---|
| The file read once, recorded raw and parsed by the start shared with the replay: `read_settings`, `settings_of` over `ConfigStore::from_read`, the defaults with the error for a bad file, nothing written | `crates/verbatim-core-shell/src/first.rs` 44; `crates/verbatim-core-shell-logic/src/start.rs` 56 to 63 | `settings_of` returns `Loaded { File(Settings), Missing, Unreadable(LoadError) }`, for the live shell and the replay alike; the consumers take the file's values or the defaults; `Loaded` then moves to the saver, whose first act backs up, writes the defaults and makes `themes` |
| The warning "the settings file could not be read; the defaults are used" | `crates/verbatim-core-shell/src/main.rs` 152 to 154 | Kept for `Unreadable`; the first act logs how the backup went |
| Read-at-start consumers: `log_level` (124), `uia` (172), `KeysStart::new` (180), the locale (219), `SpeechStart::new` (220), `settings.reader` into `Start::new` (226) | `main.rs` | Unchanged, except that `Start::new` takes the whole `Settings` for Core's base, after the others have read it, and before `Saver::start` takes `Loaded` |
| `SpeechStart`'s settings and `ReadOnly` | `crates/verbatim-core-shell/src/speech.rs` | The `[speech]` section in Core's base and Core's first `ApplySpeech`. Built |
| `SpeechProgress::FellBack` | `reducer/inputs.rs`, `speech_progress` in `reducer/arrivals.rs` | `Input::SpeechApplied` |
| `Profile::base`, the base's file keys as `Option`s | `crates/verbatim-core-rewrite/src/machinery/settings.rs` 103 to 133 | `Base { file: verbatim_config::Settings, unfiled: Unfiled }`: every key held as a value, the unfiled ones (`MultiPressTimeout`, `AllowSkimReadingInSayAll`, `ReportFormats`) starting at NVDA's default. Core reads speech's values from the file's section, and holds no second form of them |
| `Core::set_setting` writing the stack's top unless the stack gives the value | `settings.rs` 528 to 536, `Cx::set_setting` 566 to 568 | Returns `#[must_use] Wrote { Base, Profile(ProfileName), Unchanged }`; `Cx::set_setting` pushes `Effect::Save(core.settings.file())` on `Wrote::Base`. A write into a profile saves nothing while the file holds no profiles (Limits) |
| `Effect::Exit(Leaving)` returning `!` from the shell, dropping the effects `write` pushes after `exit_rule` | `Shared::exit_rule` in `reducer.rs`; `CoreShell::leave` in `shell/children.rs` and `effects::apply` | A step returns `Stepped { effects, end: Option<Exit> }`, `Exit` holding the `Leaving`, made only by `exit_rule`; `steps` applies every effect, then ends the loop with it; `CoreShell::leave` posts `Finish` first, beside its other waits, and waits for it until their one 2-second bound |
| The old app's saver: drain the port, keep the newest of each section, write the whole file, `Finish` | legacy:crates/verbatim-app/src/saver.rs 25, 102 to 192 | Moved, over a standard channel; its `Message` is `Save(Settings)` or `Finish(Sender<()>)`, and it writes the newest `Settings` of those waiting, with no sections, no `Changed` flags, and none held between two writes, since each post is the whole file |
| The old app's `load_config`, `ensure_files_exist`, the `.corrupted.bak` backup, the exit save within `EXIT_SAVE_TIMEOUT` | legacy:crates/verbatim-app/src/main.rs 602, 627; `verbatim-config` `ensure_files_exist` | The first act, and the 2-second `Finish` at Core's exit; the Configuration File Error box is the product phase's (`docs/roadmap/focus.md`) |
| The old app's speech `Commit`, `persist(synth, chosen, values)`, the GUI's theme mutex and `ReaderView` | legacy:crates/verbatim-app and its `verbatim-speech` | The speech reducer's answers to Core; Core's values, read by the GUI through Core with the second part |
| The atomic write, `settings.toml.tmp` renamed with no flush | `crates/verbatim-config/src/lib.rs` `write_atomic` | Kept, the temporary file flushed before the rename, as NVDA's `FaultTolerantFile` (`nvda/source/fileUtils.py` 37 to 43) (Claude, 2026-12-07) |
| The end-to-end harness's fresh file before every launch | `crates/verbatim-e2e/src/scenario.rs` | Unchanged: the first act writes only for `Missing` or `Unreadable` |
| The replay and the real-API matrix matching `Effect::Exit` | `crates/verbatim-scenario-replay/src/core.rs` 626; `crates/verbatim-core-rewrite/src/machinery/acts.rs` 28, 38 | The replay steps `Stepped`, holds `Save` against its recorded line, hands `ApplySpeech` to the reducer it runs, and stops at `end: Some(Exit)`; `acts.rs` gives `Save` and `ApplySpeech` `None` rows |

### API changes

- `verbatim-config`: `enum Loaded { File(Settings), Missing, Unreadable(LoadError) }`, `enum LoadError { Io(PathBuf, io::Error), Parse(PathBuf, toml::de::Error) }`, a not-found read giving `Missing` in one function; `ensure_files_exist` goes, and `ConfigStore` keeps only the files' names. The file seam `trait Disk` (create, write, flush, rename, create_dir_all), `RealDisk`, and the two functions written over it: `write_atomic` (create, write, flush, drop, rename) and `first_act(disk, root, &Loaded)`, which gives `Standing`: whether a file Verbatim never read may stand there, by whose `write` alone the saver writes. The test tool `ScriptedDisk`, behind a `fixtures` feature.
- `verbatim-core-rewrite` takes `Settings` from `verbatim-settings`, a vocabulary crate that does no file work and holds the file's types, which `verbatim-config` re-exports: the determinism rule refuses `verbatim-config`, which reads and writes files and uses `toml`, `toml_edit` and `zip`, and `verbatim-model` cannot hold them, since `log_level`'s type is `verbatim-log`'s, which depends on `verbatim-model` (Claude, 2026-12-27). `Core::new` takes the whole `Settings`; `Settings::file()` returns the base's.
- `Effect::Save(Settings)`, `Effect::Exit` going, and `Stepped`, whose `Exit` ends the loop as the shell's `Exited`, carried out by `CoreShell::leave` once the turn has closed (the saver half). `Reducing` no longer holds settings: live and replay each parse the read in Core's `Start` with `Loaded::of` and give Core's reducer the whole file; `Effect::ApplySpeech`, `Input::SpeechApplied` for `FellBack` (speech's first part).
- The state plan's `Unreadable(ParseError)` widens to `Unreadable(LoadError)`, `File(Config)` is `File(Settings)`.

## What users hear

Nothing changes with the saver half, and nothing differs from NVDA within a session. A save is silent. Verbatim saves every change, as the old app does and the guardian relies on; NVDA saves at exit when `general.saveConfigurationOnExit` is on and at NVDA+Control+C (`nvda/source/config/__init__.py` 717 to 737), so the two differ only after a crash or with that setting off. A ring step speaks the value it computed, as NVDA's does. What is heard at a start is in [Speech](../../books/dev/src/explanation/design/speech.md), "Sequences a change must not break".

## The tables

Rows naming speech, the hook or the theme are the speech half's, as "The apply step" splits it; the rest the saver half's.

### Facts and owners

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| Every setting in effect: the base (the whole file), the profiles, triggers, choice and hold | Core, `core.settings` | jobs in turn: `Cx::set_setting`, and the job of each `SpeechApplied` and theme `Worked` | `Core::setting`, `Core::stack`; `Settings::file` for `Effect::Save` |
| The running synthesizer and its settings, as speech last answered | Core's reducer, `Runs::answered` | the first `SpeechApplied`; the job of each later one | Core's `Ready`, whether one runs; `Core::ring_settings`; `Core::voice_volume`, for the sounds that follow the voice |
| The values asked and not answered, with the newest request's number | Core's reducer, `Runs::asked` | `Cx::ask_speech_setting`; the job of the newest answer, which ends them | `Core::ring_settings`; `Core::voice_volume`; the answer's job |
| What the running host runs, with its descriptors, and what its next is given | the speech reducer, `Running` | a request; the host's `SettingApplied` answers | the comparison with a request; a restarted host; Core, by `SpeechApplied` |
| The synthesizer's own values | the speech reducer, `Running::own` | each host's `Ready` | the comparison with a request |
| The values left out | the speech reducer, `State::left_out` | a host's loss at a value or refusal of it; a different value asked for | the comparison with a request; a start |
| The ring's position | Core, `core.features.synth_settings_ring` | the ring's next and previous | the ring's commands |
| The keyboard settings the hook decides with | the hook thread | at start; later Core's post | the hook |
| `settings.toml`, its temporary file, its backup, `themes\` | the saver | the saver | Core's main thread once, before the saver starts; the harness; the user |
| `Loaded` | Core's main thread, then the saver | the read, once | the consumers at start, then the first act |

No saved value is held outside Core: checked by grep, the copies are the old app's `ReaderView` and theme mutex (deleted with it). The host's values and the hook's config are separate facts, and Core never judges them.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| The file loaded, was missing or could not be read | Core's main thread at start | the file | yes: before any writer exists |
| Back up a bad file, write the defaults, make `themes` | the saver's first act | `Loaded` | yes: moved to it before its port is read |
| What a host runs for a request's values, and which synthesizer starts | the speech reducer | its host's answers, in pipe order | yes; Core takes the outcome only from the answer |
| The newest file value | the saver | Core's posts | yes: one poster, a first-in, first-out port |

### Lifecycle states added and removed

- Added: `Loaded`; `Wrote`; `Base { file, unfiled }`; `Stepped`; `SpeechSettings`.
- Kept: the saver's `Finish`, a one-shot whose drop answers "not finished"; the exit's 2-second bound.
- Removed: the per-section writers, `Changed`'s flags, `ensure_files_exist`, `Effect::Exit`, `FellBack`; with the second part `Commit` and `Revert` (the dialog's Cancel becomes a change back to the values it opened with, sent through Core).
- Timers: none added.

### States

| Type | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `LoadError` | `Io` with `NotFound`, which must be `Missing` | an `io::Error`'s kind is not a type; one function makes it, unit-tested |
| `Base` | none: a filed key always has a value | |
| `Standing` | `Unread` once the file is gone or mended by hand; `Replaceable` once another program wrote the file | the disk is another's; the next write moves an unread file to the backup, or finds none and writes, and replaces one that came between those two or since the last write, as any change made by hand while Verbatim runs |
| `Wrote` | none; ignoring it is refused by `#[must_use]` | |
| `Stepped` | none: `Exit` is not an `Effect`, and only `exit_rule` makes one | |
| `SpeechSettings` | something asked whose answer never comes | a host may never start again; only the save waits for it, and the answer to the next request tells of the value too |
| `Asked` | no values | only `Cx::ask_speech_setting` makes one, with its value |
| `RingSetting` | a value outside its bounds or its list | `holding` refuses any other value, and the ring's steps stop at the bounds |

### Order

| Rule | What keeps it |
|---|---|
| A value is in effect and saved only after its applier applied it | Core writes speech values only in the job of the newest request's `SpeechApplied`; a theme only in its `Worked` |
| An older answer never undoes a newer change | the request's number, checked in the answer's job |
| A value is asked before the words that say it | the command asks, then says; one inbox, first in, first out, and one host pipe |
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

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The saver thread | Core's process | the process's end |
| `Loaded` | the main thread, then the saver | the end of the first act |
| A post | the saver's port | the next write, or the process's end |

### Failures

| Failure | Becomes |
|---|---|
| The file cannot be read, or does not parse | `Unreadable`: the defaults, a warning; the first act backs it up, as it does a file that came since a read that found none |
| The backup's rename fails, as when another program holds the file | a warning; nothing written; `Standing::Unread` stays, so each save tries the backup first and writes nothing while it fails. This goes beyond NVDA, whose next save writes over the file |
| Creating, writing, flushing or renaming the temporary file fails | one warning; the next save writes the whole file again |
| `themes` cannot be made | a warning; the built-in theme |
| An `ApplySpeech` replaced by a newer one before it is answered | not answered; an answer that crossed the newer one is late, and ignored |
| The host refuses or clamps a value | logged with the value it runs, and the file keeps the user's |
| The synthesizer asked first does not start | the next in the list; Core says so and writes none |
| None in the list starts | `NoSpeech`, and Core's restart, at a start and at a switch, whose list names the synthesizer before it |
| The host ends with a setting owed | at the start, the next synthesizer, and the last one is started again without that setting and those after it; later, a restart with every value; [Speech](../../books/dev/src/explanation/design/speech.md) says which value it then goes on without |
| No host starts again after a change | no answer, so no save |
| A theme fails to load | the last choice stays, logged, nothing saved |
| The saver panics | containment's restart of Core; its unwritten posts lost |
| `Finish` not answered in 2 seconds | a warning; Core exits |

### Test tools

| Tool | Can produce that the real thing cannot | Cannot produce |
|---|---|---|
| `ScriptedDisk` (`verbatim-config`, `fixtures`) | any `io::Error` at any call; a call held, then released | real error codes, a partial write at power loss |
| `RealDisk` over a temporary folder | none | a full disk, a power loss; a sharing violation is made by opening with no sharing |
| The test `Cx` | a `Cx::set_setting` or a `SpeechApplied` with no command or host behind it | none relevant |

## Sequences

Sequences 2 and 3 are the speech half's; 4 and 5 come with the profiles; the rest are the saver half's. The first part's are in [Speech](../../books/dev/src/explanation/design/speech.md).

1. **A reader setting** (a product port): Verbatim+5's job writes "report new output" off in the base, says "report new output off", and `Effect::Save(file)` goes with the step's effects; the saver writes, flushes, renames.
2. **Two quick steps.** At rate 50, 55 then 60 are asked, and "rate 55" and "rate 60" said. If both reach speech before a host's answer, one answer names 60. If the first answer crosses the second request, it is late and ignored. Either way 60 is saved, once.
3. **A refused value.** The user asks for a voice that eSpeak NG no longer has: the host keeps its voice and the answer names it. That is logged, and the file keeps the voice it had. So it is, with either synthesizer, with a rate its hosts fail at twice: the one before it runs again. OneCore's refusal of a voice comes later ("Limits").
4. **A synthesizer that does not start at a switch.** The profile names OneCore, which fails; the next in Core's list speaks with its own values; Core writes no synthesizer, as NVDA's `isFallback`.
5. **A switch while a step is out** (rare). A ring step in P is out when focus moves to Q: the inbox keeps the step before Q's `ApplySpeech`, so the host runs Q's values after it, and the step's value is to be written into P. How is designed with the profiles.
6. **The guardian restarts Core.** A change whose step panics is never posted; one posted at the end of step T is lost if Core dies before the saver's rename, the old file whole; a terminated Core's write already in the kernel can land after the new Core loaded the file (protocol, change 18). A restart can read a good file as `Unreadable(Io)` while a dead Core's I/O on it has not ended; the first act then backs it up and writes the defaults, or keeps it where it stands while it cannot, NVDA's behaviour but for the last (`config/__init__.py` 545 to 562).
7. **A quit in the same step as a save.** `Stepped { effects: [.., Save(file), ..], end: Some(Exit) }`: `steps` posts the save and every other effect, then ends the loop; `CoreShell::leave` posts `Finish` after it and waits up to 2 seconds.
8. **A bad file at start.** The defaults are used and the error logged; the first act renames the bad file over the older backup, and writes the defaults only if that succeeded; until it does, no save writes.

## Cost and limits

- Per change on Core's thread: one clone of the file's value (a few hundred bytes) and one post; only a command or an apply's answer makes one, never an event. Per speech apply: one post each way, in turn, no wait.
- On the saver: one wake per drain; serializing, writing, flushing and renaming, about 1.5 ms at the median and 2.3 ms at the worst of 20 saves on the development machine.
- At exit: at most 2 seconds, inside the guardian's 15-second exiting limit.
- Size: NVDA's save, fault-tolerant write and switch handling are about 70 lines (`config/__init__.py` 713 to 737, `fileUtils.py` 20 to 43, `synthDriverHandler.py` 582 to 600); the saver half adds about 60 over the moved saver, and the apply step about 60 with the speech reducer. A figure, not a gate.

Limits:

- A change to a speech setting is lost where Core dies, or quits, before the answer's job has run. That is after the way to the host and back, the host's start if it is down, the speech it has still to finish, and the jobs ahead in Core's queue. NVDA keeps such a change at a clean quit ([the parity entry](../parity/speech-audio.md)).
- Any change is lost where Core dies within one write's time of its save; the old file is whole.
- A speech value that a restart dropped is told to Core only by the answer to a request. Until the next one, next and previous say the older value, and sounds that follow the voice keep to an older volume.
- A voice OneCore no longer has is accepted, since its driver checks one against the list it read at its start and asks Windows for it only at the next words: it is saved, and words fail until another voice is asked for or a host starts again, which refuses it.
- A value a host accepts and then crashes at as it speaks is saved too, and given again at each start.
- A hand edit while Verbatim runs is overwritten by the next write. Unknown keys are dropped at the next save: there is no schema version.
- A write into a profile saves nothing while the file holds no profiles; profiles are loaded only in tests until the configurability phase.
- A write that fails is not retried until the next change. With the saver half alone a bad file shows no box.
- A secure-desktop copy would run a second saver; NVDA's secure copy writes nothing (`config/__init__.py` 721 to 723), and its placement waits for Dickson (`docs/roadmap/installed-copy.md`).

## Tests

Core's save is in the recording and the replay compares it (`verbatim-core-shell-logic`'s `act`): the whole file, written as a hand-off just before the save is done, and compared as settings, so that one added later counts as its default. What each file act came to, the first act's among them, is written where the saver's thread learns it, before it answers a `Finish`; Core decides nothing by it. The replay does not run the saver, so these lines are kept for debugging and are not judged (Claude, 2026-12-27; [the recording's limits](../../books/dev/src/explanation/design/recording.md#limits)); the saver's own unit tests and the guardian's live tests of the settings file hold what it does. The rest of the saver half has unit tests and the harness's existing use of the file.

- `verbatim-core-rewrite`, through the test `Cx`: a base write emits `Effect::Save` with the new file; one the stack gives emits none; one into a profile emits none; a quitting step returns `end: Some(Exit)` after its effects. Each run first against today's code where it can fail.
- `verbatim-config`: `Missing`, `Unreadable(Parse)`, `Unreadable(Io)` from a file opened with no sharing; `write_atomic`'s and `first_act`'s call orders and failures over `ScriptedDisk`.
- The saver (moved): its two tests, the bad file's backup (legacy:crates/verbatim-app/src/main.rs, run first on the old code), a post before the defaults' write landing after it, a refused rename then a whole write, `Finish` after a post.
- `verbatim-core-shell`: a real `Reducer` stepped through `ControlInput::Quit` applies every effect and returns `Some(Exit)`.
- Speech's first part, in `verbatim-core-rewrite`: the first step sends one `ApplySpeech`, listing the chosen synthesizer, then the defaults, each once; an answer naming another says so, before the first focus and after it; `Ready` waits for the answer; `NoSpeech` ends Core; with `drop_stale_focus_speech` off a commit sends no `DropStaleSpeech`. In `verbatim-config`: the key absent is `true`. In `verbatim-core-shell-logic`: the section parsed, a number out of range left out.
- A change while the synthesizer runs: `tests/speech_settings.rs` in `verbatim-core-rewrite`, `reducer/tests/changing.rs` in `verbatim-speech`, and with real hosts, the same words shorter once the rate is raised, `crates/verbatim-synth-host/tests/speaking.rs`.
- What comes later has its tests chosen with it.
