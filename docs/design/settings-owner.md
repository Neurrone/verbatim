# Who writes `settings.toml` in the rewrite: design

Status: reviewed once (2026-12-10); its build waits for Dickson's decision below. Item: `docs/roadmap/skeleton.md`, "Who writes `settings.toml` in the rewrite, a short ownership design before its build, saving every change as the guardian design relies on" (Dickson, 2026-12-07).

Terms used here:

- Saver: the one thread in Core's process that writes `settings.toml`, `verbatim-settings-saver`, moved from `crates/verbatim-app/src/saver.rs` into `verbatim-core-shell`.
- Section: one top-level table of the file whose value one owner writes: `[reader]`, `[speech]`, `[theme]`. The global fields (`locale`, `log_filter`, `verbatim_keys`, `keyboard`, `uia`) are read once at start and have no writer while Verbatim runs.
- Section writer: a handle that is not `Clone`, held by a section's one owner, whose save is one post to the saver's port.
- In effect and persisted: two facts named apart. A setting in effect is the owner's value, judged by the owner. A setting persisted is the value the saver last took for the file, judged by nothing: it is only written.

Rules applied:

- The guardian (`docs/design/guardian.md`). Section 2.2, step 2: Core's panic path ends the process with `TerminateProcess` and no other teardown. Section 3.3, "Running": a replaced Core "stops with no exit sound, closes its children's pipes and exits", which the shell does through the same quit as a menu or control-plane quit (`Item::Stop` taken as `ControlInput::Quit`, `crates/verbatim-core-shell/src/shell.rs` 1036 to 1042). Section 6: Core's step limit of 1 second; before `started`, Core "reads one file, creates a port and starts one thread"; the exiting limit of about 15 seconds from `exiting`; in `Stopping`, entered as Core sets `exiting`, the guardian reads no stamp (`crates/verbatim-guardian/src/run.rs` 513 to 517). Section 8: the last restart reads the saved settings "as usual, since loading and applying them never panics". Limitations: a panic on "the saver" costs a restart of Core.
- The guardian relies on two things of this design only: loading and applying the file never panics, and the saver is a thread of Core's process whose panic restarts Core. Its sentence that "the built Core writes no settings ... so nothing is lost" (guardian.md 42) becomes false once the saver writes, and is changed by the build to the loss this design accepts (sequence 5).
- The protocol (`docs/design/protocol.md`, approved 2026-12-07): the speech root a thread in Core's process with its own posted inbox (change 11); the GUI's interface to other reducers posted messages of plain serializable types, rewired in the product phase (change 14).
- The skeleton's tray item (`docs/roadmap/skeleton.md`, Dickson, 2026-12-10): the skeleton's menu holds one item, Exit; its other items, the settings dialog among them, are the product phase's ("Verbatim's own windows: menu, settings and exit").
- The state plan (`docs/porting/state.md` 102 to 103: `core.settings`, and `enum Loaded { File(Config), Missing, Unreadable(ParseError) }`; 273: the speech root's `wanted: BTreeMap<ProfileName, Values>`); the configurability phase (`docs/roadmap/configurability.md` 25: the format for profiles, triggers, gestures and themes is decided when that phase starts, Dickson, 2026-12-03); the settings file is a public contract (CLAUDE.md, "Who decides", 1).
- The AsOf item (`docs/roadmap/skeleton.md` 76): no settings value here is kept and judged later outside its owner. The saver's copy is never judged; `Loaded` is moved to the saver, not copied. The one candidate, a settings dialog showing values read as it opens and writing them at OK, is the product phase's GUI rewiring's.

## Decision for Dickson

**Which thread writes the file** ("Who decides", 3). Recommended: the saver stays one dedicated thread in Core's process, as in the old app and as the guardian's Limitations already name it, and each section's owner posts its own value to it directly. Reasons:

- Core's thread must not block on a file write: a write with its flush takes milliseconds, and a slow disk, an antivirus scan or a locked file could hold Core's step past its 1-second limit (guardian, section 6).
- A pool of workers gives no order between two writes of the file, so an older section could land after a newer one; one thread draining one port writes in the order posted.
- Each section's owner posts its own value, so the saver judges nothing: it keeps the newest value of each section and serializes. Rejected with it: the speech root handing its section to Core to forward, since Core would hold a copy of a fact the speech root owns and each speech commit would cost Core a step.
- Moving the start's work on the file (the bad file's backup, the first write of a missing file, the `themes` folder) from the main thread onto the saver is part of the same question: it makes the saver the file's one writer from Core's start, and keeps that work off Core's start to `started`.

Nothing else here is Dickson's: the format is unchanged, and `Effect::Save` is an effect of Core's driver to its own shell, like `Effect::Profiles`, not a message of Core's protocol with its children, so it is not a new kind of request under ADR 0003 (Claude, 2026-12-07).

## Scope

The skeleton build delivers:

- The saver in `verbatim-core-shell`, with one section writer, `[reader]`'s, held by Core's shell, and `Finish` at a clean exit.
- The start's file work on the saver: the defaults written for a missing file, a bad file's backup then the defaults, the `themes` folder.
- `Loaded` and its `LoadError` in `verbatim-config`, replacing `ConfigStore::load`'s result (below).
- `Effect::Save`, emitted by `Cx::set_setting` on `Written`, and `Base { file, unfiled }`. Nothing writes a setting at run time in the skeleton: `Cx::set_setting` is called only in Core's tests (`crates/verbatim-core-rewrite/src/tests/review.rs` 149, `tests/settings.rs` 247), so `Effect::Save` is tested through the test `Cx` and the shell's handling by a unit test of the shell.
- The step's exit as a typestate (sequence 6).

Moved to later phases:

- The product phase's GUI rewiring (`docs/roadmap/product.md` 51 and "Verbatim's own windows"; protocol change 14): the Terminal page's read and write of the reader section, a GUI-to-Core ask and answer, the replacement of `ReaderView`, the widening of `Cx::set_setting`'s proof from a press to a press or a dialog's change, the speech section's writer (the speech root's, replacing the `ReadOnly` store), the theme section's writer, and NVDA's Configuration File Error box (`product.md` 515).
- The phase that ports the first toggle that writes a setting (the old toggles at `crates/verbatim-core/src/reduce.rs` 1093, 1101 and 1143 and `terminal.rs` 1226 are product ports): the end-to-end step that toggles, waits for the file to change, panics Core and checks the new Core has the value.
- The configurability phase: profiles in the file.

## The code replaced, its inputs and outputs, each mapped

The code replaced is the new shell's: it reads the file once and writes nothing. The old app's saver and load are the behaviour carried over, since `verbatim-app` moves onto the new crates (skeleton, the deletion item, line 104). Listed by grep of `ConfigStore`, `read_settings`, `own_folder`, `ReadOnly`, `SpeechSettingsStore`, `save_settings`, `ensure_files_exist`, `SETTINGS_FILE`, `settings.toml`, `SpeechWriter`, `ReaderWriter`, `ThemeWriter`, `set_setting`, `Effect::SettingsChanged`, `Input::Settings`, `for_e2e` and `VERBATIM_` over `crates/` and `xtask/`.

### The new shell

| Item | Where | Becomes |
|---|---|---|
| `own_folder`: `current_exe().parent()`, a failure ending Core with `CoreEnd::StartFailed` (no `"."` fallback) | `crates/verbatim-core-shell/src/main.rs` 92 to 95, 235 to 240 | Unchanged; the saver's folder is the same one |
| `read_settings`: `ConfigStore::load`, read once and never written; a file that fails to load gives the defaults with its error, with no backup, no `themes` folder, no file written for a missing one, and no box | `main.rs` 96, 242 to 249 | `verbatim_config::load(folder) -> Loaded`, once, on the main thread, before any other thread starts. The settings handed to consumers are the file's, or the defaults for `Missing` and `Unreadable`. `Loaded` then moves to the saver, whose first act does the backup, the defaults' write and the `themes` folder |
| The warning "the settings file could not be read; the defaults are used" | `main.rs` 113 to 115 | Kept for `Unreadable`, logged after tracing starts as today; the saver's first act logs how the backup went |
| Read-at-start consumers: `log_filter` (`init_tracing`, 97), `uia.remote_operations` (127), the keys (`KeysStart::new`, 130), speech and theme (`SpeechStart::new`, 162), `reader` (164) | `main.rs` | Unchanged; none is re-read. `locale` has no consumer in the new shell; it is the i18n item's |
| The speech section: `SpeechStart.section`, applied whenever a synthesizer starts through the `ReadOnly` store, whose `persist` logs a defect, since nothing commits a speech setting with no settings dialog | `crates/verbatim-core-shell/src/speech.rs` 44 to 48, 197, 272 to 306 | Unchanged in the skeleton: nothing commits. The speech root's writer replaces `ReadOnly` in the product phase. The comment at 46 to 48 ("until the rewrite decides who writes `settings.toml`") is changed to name the product phase's GUI rewiring |
| The theme: read at start in `SpeechStart::new`, a theme that cannot be loaded logged and the built-in one used | `speech.rs` 80 to 90 | Unchanged; no writer in the skeleton |
| `Effect::Exit => self.exit()`, `exit` returning `!` after setting `exiting` and finishing the control plane | `shell.rs` 677 to 693, 958 | The exit leaves `Effect`: a step returns `Stepped { effects, end: Option<Exit> }`, and `steps` applies every effect before it calls the exit, which posts `Finish` and waits up to 2 seconds after `exiting` is set (sequence 6) |
| The crate guide's start | `books/dev/src/reference/crates/verbatim-core-shell.md` 27 to 30 ("reads `settings.toml` once and writes nothing") | Rewritten to this design when built |

### The old app's behaviour carried over

| Old item | Where | Becomes |
|---|---|---|
| The file's path beside the executable, `exe_dir`, with `"."` when it fails | `crates/verbatim-app/src/main.rs` 605 to 610; `ConfigStore::SETTINGS_FILE` | The path unchanged; the `"."` fallback is already gone from the new shell |
| The format: TOML of `verbatim_config::Settings`, every table `#[serde(default)]`, unknown keys ignored | `crates/verbatim-config/src/lib.rs`; `verbatim-model/src/settings.rs` | Unchanged, a public contract |
| `load_config`: a missing file loads as the defaults and `ensure_files_exist` writes them and makes `themes`; a bad file is renamed to `settings.toml.corrupted.bak`, an older backup removed first, the defaults used, a warning naming how the rename went | `main.rs` 155 to 168, 620 to 646; `docs/parity/system.md`, "A settings file that fails to load" | The saver's first act, from `Loaded`: `Missing` writes the defaults; `Unreadable` removes the older backup and renames the file, and only when both succeed writes the defaults, so the file stays when they fail, until the first saved change overwrites it, as `main.rs` 166 says today; every start makes `themes`. Test `a_bad_settings_file_is_kept_as_its_backup_and_the_first_save_leaves_it` (`main.rs` 2685 to 2710) moves with the saver and runs first on the old code |
| The Configuration File Error box, shown once the GUI is up | `main.rs` 510 | The skeleton shows no box: it logs the error, keeps the backup and uses the defaults. The box is the product phase's (`product.md` 515, "The settings file that fails to load ... NVDA's Configuration File Error box shown"), with Verbatim's own windows |
| Atomic write: `settings.toml.tmp`, then `fs::rename` over the file, with no flush | `lib.rs` 347 to 355 | Kept, and the temporary file is flushed (`File::sync_all`) before the rename, as NVDA's `FaultTolerantFile` flushes and calls `os.fsync` before `MoveFileEx` (`nvda/source/fileUtils.py` 37 to 43), so a power loss after the rename cannot leave an empty file (Claude, 2026-12-07) |
| The saver's loop: drain the port, keep the newest of each section, write the whole file once, log a failure per section carried, answer every `Finish` | `crates/verbatim-app/src/saver.rs` 131 to 192 | Kept, with `Changed`'s three flags replaced by the list of sections the write carried, named in one warning. Its `Message` holds `Reader` and `Finish` in the skeleton, and gains a variant per section as its owner gains a writer |
| The section writers, all three made at `Saver::start` | `saver.rs` 57 to 120 | `[reader]`'s only, held by Core's shell; the others are made with their owners in the product phase |
| The reader section's save from `Effect::SettingsChanged` | `main.rs` 1665; `reduce.rs` 1093, 1101, 1143; `terminal.rs` 1226 | `Effect::Save(ReaderSettings)`, pushed by `Cx::set_setting` on `Written`; the toggles that emit it are product ports |
| The speech section's writer in `SpeechSettings`; the theme's in `AppThemeHost`; the GUI's `SettingsHost` mirror; the Terminal page's `ReaderView` and `ShellCommand::TerminalSettings` | `speech_settings.rs`; `themes.rs` 35; `terminal_settings.rs` 22; `main.rs` 1380 | The product phase's GUI rewiring (Scope). The skeleton's menu holds only Exit, so no page reaches them |
| The exit save: speech settled, then `Saver::finish`, within `EXIT_SAVE_TIMEOUT`, 2 seconds, a warning if either misses | `main.rs` 561 to 580, 595 | Core's clean exit (quit, menu, control plane, replaced): the saver's `Finish` within 2 seconds after `exiting` is set; the speech root's settle before it once the speech root has a writer |
| Profiles: none in the file | | The skeleton saves the base only; `Effect::Save`'s value grows to the file's shape when the configurability phase decides the format |
| Environment and flags: `RUST_LOG`; `--extensions-off` | | `RUST_LOG` overrides `log_filter`, as built. `--extensions-off` reads the settings as usual (guardian, section 8). No variable or flag names the file |
| Messages logged: "could not save the settings", "the reader settings could not be saved", "could not save the theme settings", "the settings saver has stopped; a change is not saved", the load warnings | `saver.rs` 90, 181 to 187; `main.rs` 160 to 168 | One warning per failed write naming its sections; the stopped-saver warning kept; the load warning and the backup's outcome kept |
| The end-to-end harness: writes `settings.toml` fresh before every launch from `Settings::for_e2e` and the scenario's `configure`, never load-modify-save | `crates/verbatim-e2e/src/scenario.rs` 4473 to 4520; its tests 6358 to 6390 | Unchanged. It relies on the path, the format, and Verbatim never rewriting a file that loads: the saver's first act writes only for `Missing` or `Unreadable` |
| Tests | `saver.rs` tests (2); `verbatim-config` tests; `main.rs` 2685 | Moved with the saver and kept; the config tests change with `load`'s result |

### API changes

- `verbatim-config` (platform-neutral: original code only): `ConfigStore::load(root) -> Result<Self, ConfigError>` (`lib.rs` 246 to 261), which reads a missing file as the defaults through `read_toml_or_default` (333 to 345), becomes `load(root) -> Loaded`, with `enum Loaded { File(Settings), Missing, Unreadable(LoadError) }` and `enum LoadError { Io(PathBuf, io::Error), Parse(PathBuf, toml::de::Error) }`, a not-found read giving `Missing` in that one function. `ensure_files_exist` goes, its work the saver's first act. `ConfigError::Serialize` stays only on the save path. The old app's `load_config` matches `Loaded` until it moves.
- The state plan's `Unreadable(ParseError)` widens to `Unreadable(LoadError)`, since a file that exists and cannot be read (a sharing violation, access denied) is as unusable as one that does not parse; and `File(Config)` is `File(Settings)`. A change to `docs/porting/state.md` 103.
- `Core::set_setting` (`crates/verbatim-core-rewrite/src/machinery/settings.rs` 528 to 535) returns `#[must_use] enum Written { Written, Unchanged }`; `Cx::set_setting` (563 to 568) pushes `Effect::Save` on `Written`.
- `Steps::step` (`crates/verbatim-core-shell/src/lib.rs` 52) and `Reducer::step` (`machinery/reducer.rs` 768 to 774) return `Stepped { effects: Vec<Effect>, end: Option<Exit> }`; `Effect::Exit` (pushed by `exit_rule`, `machinery/harness.rs` 557 to 562) goes, its matches in `acts.rs` 37 and the tests with it.

## The owners

- **The file** has one owner and one writer: the saver. It alone creates, writes, renames and backs up `settings.toml`, its temporary file and its backup, from Core's start to its exit. Core's main thread reads the file once before the saver starts, and writes nothing.
- **`[reader]` and, later, the profiles and triggers**: Core's `core.settings`, written only by jobs in turn through `Cx::set_setting`.
- **`[speech]`**: in the skeleton, the section the new shell's speech pipeline was started with, read only (`ReadOnly`), with no writer; in the product phase, the speech root.
- **`[theme]`**: in the skeleton, read at start, with no writer; in the product phase, the root the GUI rewiring names.
- **The global fields**: the file. Read at start, handed to their consumers, written back unchanged by every save.

### How a change reaches the file

- **A gesture** (a product port, such as "report new output"): its command's job calls `Cx::set_setting`, which writes the stack's newest layer unless the stack already gives the value; on `Written` it pushes `Effect::Save(core.settings.file())`, the base's file values as one `ReaderSettings`. The shell hands it to its `ReaderWriter`: one post.
- **A profile switch** changes the derived stack, never the file: it is told to speech by `Effect::Profiles` (`machinery/reducer.rs` 177 to 179, `tell_stack` 410 to 417) and saves nothing, as NVDA writes a profile only when its values change (`config/__init__.py` 717 to 737, `_dirtyProfiles`).
- **The saver** takes everything waiting, keeps the newest value of each section, and writes the whole file: serialize, write the temporary file, flush it, rename it over the file. A failure is logged and the next post writes the whole file again; nothing retries.

### The base's file values held as values

`Profile::base` today puts each of the file's ten keys into an `Option` (`machinery/settings.rs` 106 to 132), so reading the base back for the file would need a default for a `None` that cannot occur. The build makes it unrepresentable: `settings!` declares each key as filed, with its `ReaderSettings` field, or unfiled; the base becomes `Base { file: ReaderSettings, unfiled: Unfiled }`, where `Unfiled` holds only the unfiled keys (`MultiPressTimeout`, `AllowSkimReadingInSayAll`), each optional; `Settings::file()` returns `self.base.file`. A write of an unfiled key into the base is not saved: no command writes one, and a key gains its file field, a public contract, when a command first writes it (Claude, 2026-12-07).

## What users hear

Nothing changes. A save is silent. NVDA saves at exit when `general.saveConfigurationOnExit` is on, and at NVDA+Control+C (`config/__init__.py` 110 to 119; `globalCommands.py` 3731); Verbatim saves every change, as the old app does and the guardian relies on. Not heard, so no parity entry is pending; `product.md` 463's port of `saveConfigurationOnExit` must decide what that setting does when every change is saved. In the skeleton a bad file is logged with no box, where the old app showed NVDA's; the box returns with the product phase's windows.

## The tables

### Facts and owners

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| The reader settings in effect, the base's file values | Core, `core.settings.base.file` | jobs in turn, through `Cx::set_setting` | `Core::setting` in turn; `Settings::file` for `Effect::Save` |
| The unfiled keys' base values | Core, `core.settings.base.unfiled` | jobs in turn | `Core::setting` |
| The profiles, triggers, user's choice and hold | Core, `core.settings` | as today | `Core::setting`, `Core::stack` |
| The speech values in effect | skeleton: the new shell's speech pipeline, its section read only (`ReadOnly`); product: the speech root | skeleton: none; product: its commit, switch and revert | the speech pipeline as each synthesizer starts |
| The theme in use | skeleton: `SpeechStart`, read at start | none in the skeleton | the speech pipeline |
| The global fields | the file, as loaded | none while running | each consumer, once at start |
| The settings persisted: the saver's value of the whole file | the saver | the saver, from `Loaded` then its port, newest per section | the saver, to serialize |
| `settings.toml`, `settings.toml.tmp`, `settings.toml.corrupted.bak`, `themes\` | the saver | the saver | Core's main thread at start, before the saver exists; the harness before launch; the user |
| How the file loaded, `Loaded` | Core's main thread, then the saver, moved | the load, once | the saver's first act |
| The reader section's writer | Core's shell, one handle, not `Clone` | made once by `Saver::start` | Core's shell, at `Effect::Save` |

No fact is held twice where it is judged. The saver's copy of each section is the persisted version, a separate fact from the version in effect: nothing judges it, and the saver holds every section because the file is written whole. Checked by grep: the copies the GUI reads today, `ReaderView` (`verbatim-app/src/terminal_settings.rs` 22) and the theme mutex (`verbatim-app/src/themes.rs` 35), are the old app's and go with its GUI's rewiring; the new shell holds none.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| The file loaded, was missing, or could not be read | Core's main thread, at start | the file then | yes: read before any writer exists |
| Back up a bad file, write the defaults, make `themes` | the saver's first act | `Loaded` | yes: moved to it at its start, before its port is read. A hand edit between the load and the first act is overwritten, as any hand edit (Limits) |
| The newest value of a section | the saver | the posts of that section | yes: one poster per section, the port first in, first out; sections are disjoint |
| Every save before exit is written | Core's thread, at its exit, through `Finish` | the saver's port | yes: `steps` applies the step's effects, `Effect::Save` among them, before the exit posts `Finish` from the same thread (Order) |

### Mechanisms added to save calls, round trips, wake-ups or time

None added. The saver's drain, which writes once for every post waiting, is kept from the old code.

### Lifecycle states added and removed

- Added: `Loaded { File, Missing, Unreadable }`, already planned (state plan 103). `Written | Unchanged`. `Base { file, unfiled }` in place of the base's `Profile`. `Stepped { effects, end }`.
- Kept: the saver's `Finish(reply)`, a one-shot whose drop answers "not finished"; the exit's 2-second bound.
- Removed: `Changed`'s three flags; `Effect::Exit`; `ensure_files_exist`.
- Timers: none added.

### States

| Type | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `Loaded` | none of its own; `File(Settings)` holds whatever the schema parses | the schema's range checks are `verbatim-config`'s, unchanged here |
| `LoadError` | `Io` with `NotFound`, which must be `Missing` | `io::Error`'s kind is not a type; one function makes `LoadError`, and a unit test reads a missing file as `Missing` |
| `Base` | none: a filed key always has a value, an unfiled one may not | |
| `Written \| Unchanged` | none; ignoring it is refused by `#[must_use]` | |
| `Stepped` | none: `Exit` is not an `Effect`, so no effect can follow it; `Exit` is made only by `exit_rule` | |
| The saver's `Message` | none: `Reader(ReaderSettings)` or `Finish(Sender<()>)` | |

### Order

| Rule | What keeps it |
|---|---|
| The load before the saver starts, and before any writer | the main thread's sequence; `Loaded` is moved into `Saver::start`, so no first act exists without it |
| The first act before any post is read | the saver's `run` does it before its loop; posts wait in the port |
| A step's `Effect::Save` handled before the exit | typestate: `Stepped.end` is applied by `steps` only after every effect of the step |
| Every post before `Finish` written before `Finish` is answered | the port is first in, first out; `Finish` is posted by Core's thread after its last step's effects; the saver answers each `Finish` after the write that follows it |
| `exiting` set before the `Finish` wait | `exit` sets it first, as built (`shell.rs` 678 to 682); the guardian, then `Stopping`, reads no stamp, so the wait is judged only by the exiting limit |
| The temporary file flushed before the rename | one function, `write_atomic`; a unit test over a recording file seam shows the order |
| One writer per section | the writer is not `Clone` and made once, by `Saver::start` |

### Threads

| Resource | Used by | Blocks on it | Dropped by |
|---|---|---|---|
| `settings.toml`'s read handle | Core's main thread, at start | the main thread, before any other thread starts | the main thread, inside `load` |
| `settings.toml`, its temporary file, its backup, `themes\` | the saver | the saver: write, flush, rename, remove | the saver, at the end of each write |
| The saver's port | Core's thread posts (`Effect::Save`, `Finish`); the saver drains | nothing posts and waits; the saver waits on its queue | the process's end |
| `Finish`'s reply | the saver answers; Core's thread waits | Core's thread, up to 2 seconds, only after `exiting` | the saver after answering, or with its thread |

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The saver thread | Core's process | the process's end, by exit, panic, crash or the guardian, mid-write or not |
| The reader section's writer and the `Finish` handle | Core's shell | the process's end |
| `Loaded` | the main thread, then the saver | the end of the first act |
| The persisted `Settings` | the saver | the process's end |
| The temporary file | the saver | its rename, or the next write after a crash left it; never read |
| A post | the port | the next write, or the process's end |

### Failures

| Failure | Becomes |
|---|---|
| The file cannot be read at start: access denied, a sharing violation | `Loaded::Unreadable(LoadError::Io)`: defaults, a warning; the first act tries the backup |
| The file does not parse | `Loaded::Unreadable(LoadError::Parse)`: the same |
| The older backup cannot be removed, or the rename to it fails | a warning naming the error; no defaults written; the bad file stays until the first saved change |
| The temporary file cannot be created or written: a full disk, a sharing violation on it | `ConfigError::Io(tmp path, error)`: one warning naming the sections; they are kept for the next write |
| The flush fails | the same, on the temporary file's path |
| The rename is refused: the file held open by an editor or an antivirus scan without delete sharing | `ConfigError::Io(settings.toml, error)`: the same; the old file stays whole |
| The `themes` folder cannot be made | a warning; Verbatim starts, its theme the built-in one |
| Serializing fails | `ConfigError::Serialize`, logged at the defect target, since only a schema defect produces it |
| The port or the thread cannot be made at start | a start error: Core ends with `CoreEnd::StartFailed`, as the old app's start fails |
| A post after the saver has gone | "the settings saver has stopped; a change is not saved" |
| `Finish` not answered in 2 seconds | a warning; Core exits |
| The saver panics | containment's restart of Core (guardian, Limitations); its unwritten posts are lost |

### Test tools

| Tool | Can produce that a disk cannot | Cannot produce |
|---|---|---|
| `TestFile` (`saver.rs` tests), a `SettingsFile` that records writes and can hold one | a write held indefinitely, then released; any error at any call; the order of create, write, flush and rename as calls | a real sharing violation, a full disk, a rename refused by another process, a partial write at a power loss, I/O landing after `TerminateProcess` |
| `DiskFile` over a temporary folder | none: it is the disk | a full disk, a power loss, an antivirus scan; a sharing violation is produced by opening the file with no sharing (`OpenOptionsExt::share_mode(0)`) |
| The test `Cx` (`crates/verbatim-core-rewrite/src/tests`) | a `Cx::set_setting` with no command behind it, which no code path makes in the skeleton | none relevant: the effect list is the reducer's own |

## Sequences

1. **A setting is written** (a product port; in the skeleton, a test). Verbatim+5: its job writes "report new output" off (`Written`) and says "report new output off"; `Effect::Save(file)` goes out with the step's other effects; the shell posts it to the saver and returns. The saver writes the temporary file, flushes, renames.
2. **A change during a write.** The saver is inside a write of change A. Core's job writes B and posts: the post returns at once. The write of A ends; the saver drains, keeps the newest reader section, and writes one file holding B. If B and C both arrive during A's write, the file holds C.
3. **A crash mid-write.** `settings.toml` is the last complete write, since the rename has not happened; the partial temporary file is never read. A crash between the flush and the rename leaves the old file and loses the newest change. A crash after the rename leaves the new file. A power loss after the rename keeps the flushed file.
4. **A profile switch.** The stack changes; `tell_stack` emits `Effect::Profiles`; nothing is posted to the saver. A later write goes into the newest layer. In the skeleton no profile is loaded outside tests (`Settings::add` is `cfg(test)`).
5. **The guardian restarts Core.** The loss this design accepts, in place of guardian.md 42's "nothing is lost": a change whose step panics is never handed to the shell, so never posted; a change posted at the end of step T is lost if Core's thread panics, or Core crashes or is terminated, before the saver's rename, and the old file is whole; a saver's panic restarts Core and loses its unwritten posts; a terminated Core's write or rename already in the kernel can land after the new Core loaded the file (protocol, change 18), so the file holds a value the new Core lacks until its next save. A replaced Core takes the quit path (Rules applied), so its exit waits for `Finish`. In the skeleton nothing posts at run time, so the only work a death can interrupt is the first act: after the backup and before the defaults' write, the next start finds the file missing and writes the defaults, the backup kept.
6. **A quit in the same step as a save.** A job writes a setting and the step ends with Core quitting: `exit_rule` gives `Stepped { effects: [.., Save(file), ..], end: Some(Exit) }`. `steps` applies every effect, posting the save, then calls the exit: `exiting` is set, the control plane finishes, `Finish` is posted after the save and waited for up to 2 seconds, and the process ends. Inputs an effect of that step gave are not stepped, as today.
7. **A write fails.** The rename is refused or the disk is full: the saver logs one warning naming the sections, keeps them, and the next post writes the whole file again. At exit, `Finish` answers after the failed write, and the change is lost.
8. **A bad file at start.** Core's main thread loads `Unreadable`, starts with the defaults; after tracing starts it logs the error. The saver's first act removes the older backup, renames the bad file, logs how, and writes the defaults only if both succeeded. No box in the skeleton.

## Cost per change, and limits

- **Per change on Core's thread**: building one `ReaderSettings` (ten small fields) and one post to the saver's port, a system call that never waits. Only a command makes one, never an event.
- **On the saver**: one wake per drain; serializing, writing, flushing and renaming, whose time the build measures (20 runs) and reports; the flush is the largest part and runs off every path a user waits on.
- **At exit**: at most 2 seconds, inside the guardian's 15-second exiting limit.
- **Size**: the old app's save and load paths are about 300 lines (`saver.rs` without tests, `load_config`, `ConfigStore`); the skeleton build moves the saver with one section and adds about 60 (`Loaded`, the first act, the `Base` split, `Effect::Save`, `Stepped`). NVDA's save and its fault-tolerant write are about 50 lines (`config/__init__.py` 713 to 737, `fileUtils.py` 20 to 43), since it saves on its main thread at exit; the saver's thread and port are the difference. A figure, not a gate.

Limits:

- A change made within one write's time of Core's death is lost (sequence 5); the old file is whole.
- A terminated Core's write still in the kernel can land after the new Core loaded the file (sequence 5).
- A hand edit to the file while Verbatim runs, or between the load and the first act, is overwritten by the next write.
- Unknown keys are dropped at the next save, and a renamed key reads as its default: there is no schema version. Adding one is a format change, Dickson's, when a key is first renamed.
- A write of an unfiled key into the base is not saved until the key gains its file field.
- A write that fails is not retried until the next change.
- In the skeleton a bad file shows no box, only the log.
- A secure-desktop copy (guardian, Limitations: one guardian per desktop) would run a second saver over the same file; NVDA's secure copy writes nothing (`config/__init__.py` 721 to 723, `shouldWriteToDisk`). Its placement waits for Dickson (`docs/roadmap/installation.md` 36); this design must not be read as allowing two savers.

## Tests

No recording is involved, since nothing here is NVDA behaviour seen in an application: unit tests of logic, and the harness's existing end-to-end use of the file.

- Unit, `verbatim-core-rewrite`, through the test `Cx`: a `Cx::set_setting` that writes emits `Effect::Save` with the new base values; one the stack already gives emits none; a profile switch emits `Effect::Profiles` and no `Effect::Save`; a step that quits returns its effects with `end: Some(Exit)`. Each run first against today's code, where no `Effect::Save` exists.
- Unit, `verbatim-config`: a missing file loads `Missing`, a bad one `Unreadable(Parse)`, one opened with no sharing `Unreadable(Io)`.
- Unit, the saver (moved): today's two tests; the bad file's backup (`main.rs` 2685, run first on the old code); `Missing` writes the defaults and a post made before that write lands after it; every start makes `themes`; a rename refused by a file held with no sharing logs and the next post writes the whole file; the flush comes before the rename (`TestFile` recording the calls). Each shown failing once on a broken case.
- Unit, `verbatim-core-shell`: `steps` over a stepped list holding `Save` and `end: Some(Exit)` posts the save before `Finish`, through a test shell.
- End to end: the harness's fresh settings per run, unchanged. The step that toggles a setting, waits for the file to change, panics Core and checks the new Core has the value goes into the injected-panic scenarios (`docs/roadmap/skeleton.md` 156) when the first toggle is ported.

## Documents the build changes

- `docs/design/guardian.md` 42 (the loss of sequence 5 in place of "nothing is lost") and 174 (before `started` Core also makes the saver's port and starts its thread, neither waiting on another process).
- `docs/porting/state.md` 103 (`Unreadable(LoadError)`, `File(Settings)`).
- `books/dev/src/reference/crates/verbatim-core-shell.md` 27 to 30 (the start reads the file once, starts the saver and writes nothing itself), and its effects and exit sections.
- `books/dev/src/reference/crates/verbatim-config.md` 76 to 83 (`load` returning `Loaded`, no `ensure_files_exist`, Core's saver in place of the app's) and 194 to 200 (the first act in place of `ensure_files_exist` and the app's backup).
- `books/dev/src/reference/test-coverage.md` rows "Settings persistence" (the saver's tests in `verbatim-core-shell`) and "A settings file that fails to load" (no box until the product phase; the moved test).
- The comment at `crates/verbatim-core-shell/src/speech.rs` 46 to 48.
- `books/dev/src/explanation/design/ownership.md` 12, 27 to 29, and `books/dev/src/reference/crates/verbatim-app.md`'s saver, when the old app's saver is deleted.
