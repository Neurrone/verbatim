# Who writes `settings.toml` in the rewrite: design

Status: draft, not yet reviewed (Claude, 2026-12-07); to be checked against the code and reviewed before its build. Item: `docs/roadmap/skeleton.md`, "Who writes `settings.toml` in the rewrite, a short ownership design before its build, saving every change as the guardian design relies on" (Dickson, 2026-12-07).

Terms used here:

- Saver: the one thread in Core's process that writes `settings.toml`, today `verbatim-settings-saver` (`crates/verbatim-app/src/saver.rs`).
- Section: one top-level table of the file whose value one thread owns: `[reader]`, `[speech]`, `[theme]`. The global fields (`locale`, `log_filter`, `verbatim_keys`, `keyboard`, `uia`) are read once at start and have no writer while Verbatim runs.
- Section writer: a handle that is not `Clone`, held by a section's one owner, whose save is one post to the saver's port.
- In effect and persisted: two facts named apart. A setting in effect is the owner's value, judged by the owner. A setting persisted is the value the saver last took for the file, judged by nothing: it is only written.

Rules applied: the guardian (`docs/design/guardian.md`, section 2.2 step 3: "the settings are already on disk, since the saver writes on every change"; section 3: a replaced Core "saves and exits"; section 8: the last restart reads "the saved settings ... as usual, since loading and applying them never panics"; Limitations: a panic on "the saver" restarts Core); the protocol (`docs/design/protocol.md`, approved 2026-12-07: no supervisor or speech process, the speech root a thread in Core's process with its own posted inbox, change 11; the GUI in Core with posted messages of plain serializable types, change 14); the state plan (`docs/porting/state.md` 102 to 103: `core.settings`, and `enum Loaded { File(Config), Missing, Unreadable(ParseError) }`; 275: the speech root's `wanted: BTreeMap<ProfileName, Values>`); the configurability phase (`docs/roadmap/configurability.md` 25: the file format for profiles, triggers, gestures and themes is decided when that phase starts, Dickson, 2026-12-03); the settings file is a public contract (CLAUDE.md, "Who decides", 1).

## Decisions for Dickson

1. **Which thread writes the file** ("Who decides", 3). Recommended: the saver stays one thread in Core's process, as today and as the guardian's Limitations already name it, and each section's owner posts to it directly: Core's shell thread for `[reader]`, the speech root for `[speech]`, the GUI thread for `[theme]` until the product phase's GUI rewiring names the theme's root. The saver also does the start's work on the file (the bad file's backup, the first write of a missing file, the `themes` folder), which the main thread does today, so that it is the file's one writer; and at a clean exit Core's thread, after its last step and with `exiting` set, posts the speech root's settle and then the saver's `Finish` and waits up to 2 seconds for both, as today's main thread waits, its busy stamp at 0 so the guardian judges only its exiting limit (guardian, sections 2.1 and 6). Rejected: Core's thread writing the file, since a write with its flush takes milliseconds and a slow disk, an antivirus scan or a locked file could hold Core's step past its 1-second limit (guardian, section 6); the speech root handing its section to Core to forward, since Core would hold a copy of a fact the speech root owns and every speech commit would cost Core a step.

Nothing else here is Dickson's: the format is unchanged (below), and `Effect::Save` is an effect of Core's driver to its own shell, like `Effect::Profiles`, not a message of Core's protocol with its children, so it is not a new kind of request under ADR 0003 (Claude, 2026-12-07).

## The old code's inputs and outputs, each mapped

Listed by grep of `ConfigStore`, `save_settings`, `settings_mut`, `for_e2e`, `ensure_files_exist`, `SETTINGS_FILE`, `settings.toml`, `SpeechWriter`, `ReaderWriter`, `ThemeWriter`, `SpeechSettingsStore`, `SettingsHost`, `Effect::SettingsChanged`, `Input::Settings` and `VERBATIM_` over `crates/` and `xtask/`.

| Old item | Where | Becomes |
|---|---|---|
| The file's path: `settings.toml` beside the executable, `current_exe().parent()`, with `"."` when that fails | `verbatim-app/src/main.rs` 595 to 600; `ConfigStore::SETTINGS_FILE` | Unchanged path: `verbatim-core.exe` sits beside `verbatim.exe` (guardian, section 1). The `"."` fallback goes: an executable path that cannot be read is a startup error, since a relative fallback writes the user's settings wherever the process happens to run (Claude, 2026-12-07) |
| The format: TOML of `verbatim_config::Settings`, every table `#[serde(default)]`, unknown keys ignored | `verbatim-config/src/lib.rs` 168 to 194; `verbatim-model/src/settings.rs` 108 to 148 | Unchanged, a public contract. The rewrite reads and writes it through `verbatim-config` as today |
| Read once, on the main thread, before tracing starts (`load_config`) | `main.rs` 151, 612 to 635 | Core's main thread, once, before any other thread starts, parsed into the state plan's `Loaded { File(Settings), Missing, Unreadable(LoadError) }`, with `enum LoadError { Io(PathBuf, io::Error), Parse(PathBuf, toml::de::Error) }`, so a load cannot hold today's `ConfigError::Serialize` (Claude, 2026-12-07) |
| A missing file: the defaults, and `ensure_files_exist` writes them and makes the `themes` folder | `lib.rs` 297 to 305; `main.rs` 632 | `Loaded::Missing`: the saver's first act writes the defaults, so the saver is the file's one writer from Core's start. The saver's first act makes the `themes` folder at every start, whatever was loaded, as `ensure_files_exist` does today |
| A file that fails to load: renamed to `settings.toml.corrupted.bak` (an older backup removed first), the defaults used, a warning naming how the rename went, NVDA's box once the GUI is up | `main.rs` 155 to 166, 612 to 631, 495 to 503; `docs/parity/system.md` "A settings file that fails to load" | `Loaded::Unreadable`: Core's main thread logs the error; the saver's first act removes the older backup and renames the file, and logs how that went; only when both succeed does it write the defaults. When either fails it writes nothing, so the user's file stays until the first saved change overwrites it, as today (`lib.rs` 297 to 305, `main.rs` 162); Core's start posts the box to the GUI as today. Test `a_bad_settings_file_is_kept_as_its_backup_and_the_first_save_leaves_it` (`main.rs` 2610) moves with the saver and runs first on today's code |
| Atomic write: `settings.toml.tmp`, then `fs::rename` over the file, with no flush | `lib.rs` 346 to 354 | Kept, and the temporary file is flushed (`File::sync_all`) before the rename, as NVDA's `FaultTolerantFile` flushes and calls `os.fsync` before `MoveFileEx` (`nvda/source/fileUtils.py` 37 to 43), so a power loss after the rename cannot leave an empty file (Claude, 2026-12-07) |
| When written: each section's change; the start's missing file; never the global fields | `saver.rs` 120 to 155 | Unchanged |
| The saver's loop: drain the port, keep the newest of each section, write the whole file once, log a failure per section carried, answer every `Finish` | `saver.rs` 120 to 180 | Kept on the same thread, with one change: the per-section flags (`Changed`, three `bool`s) become the list of sections the write carried, which names them in one warning (Claude, 2026-12-07) |
| The reader section's writer, held by the reducer thread, fed by `Effect::SettingsChanged` | `main.rs` 387, 1643; `terminal_settings.rs` 38 to 51; `verbatim-core/src/reduce.rs` 1086; `verbatim-core/src/terminal.rs` 1217 | Held by Core's shell thread, fed by the new `Effect::Save(ReaderSettings)` (below) |
| The speech section's writer, held by the synth thread inside `SpeechSettings`, the speech manager's `SpeechSettingsStore`: `saved` at each synthesizer's start, `persist(synth, chosen, values)` at a commit, a fallback synthesizer never saved as the configured one | `speech_settings.rs`; `verbatim-speech/src/host.rs` 25 to 39; `manager.rs` 1268 to 1276 | Skeleton: unchanged, since the interim shells run today's `verbatim-speech` (skeleton item, Dickson, 2026-12-06). Product phase: the speech root holds it and posts its section after each commit, and per profile once the format holds profiles |
| The theme section's writer, held by the GUI thread inside `AppThemeHost` behind a mutex, saved at OK or Apply | `themes.rs` 31 to 85; `verbatim-gui/src/theme_panel.rs` 940 to 960 | Skeleton: unchanged. Product phase: the GUI rewiring (`docs/roadmap/product.md` 51; protocol change 14) names the root that owns the theme in use, and the writer moves with the fact |
| The theme files under `themes\` (save, rename, remove, import, export), written by the GUI thread | `verbatim-config/src/themes.rs` 385 to 640 | Not `settings.toml`: out of this item. Their format is the configurability phase's (`configurability.md` 25) |
| The GUI's live handle for speech: `SettingsHost` over the synth thread's `Mirror` (a mutex the GUI reads without a hop), `set_setting` live and unsaved, `commit` saving, `revert` | `verbatim-speech/src/host.rs` 41 to 234; `lib.rs` 90 to 165 | Skeleton: unchanged. Product phase: change 14 replaces the mirror with values the dialog asks for as it opens; `commit` still saves through the speech root's writer |
| The Terminal page's view: `ReaderView`, a mutex copy the reducer publishes; a change posted as `ShellCommand::TerminalSettings`, merged into the reducer's settings, given as `Input::Settings` (which drops waiting terminal output when "report new output" goes off) and saved | `terminal_settings.rs`; `main.rs` 1354, 1488 to 1493; `reduce.rs` 109 to 117 | In the skeleton, when `verbatim-app` moves onto the new Core and today's reducer, the only writer of `ReaderView`, is deleted: the page is rewired then, ahead of the rest of the GUI. As it opens, it asks Core's thread for the four values, which Core answers from `Core::setting` at that turn, so a change Core made itself (Verbatim+5) shows, as `terminal_settings_page.rs` asserts; its OK posts the four values to Core's thread as an input taken as a job, which writes each through the same write as a gesture, so the stack's write rule and `Effect::Save` apply, and runs the terminal feature's reaction to "report new output" going off. `Cx::set_setting` takes a press as proof that a command writes (`settings.rs` 488 to 491); its proof widens to a press or a dialog's change (Claude, 2026-12-07). No copy is published. The input and the answer are Core's own shell's, between threads of one process, not Core's protocol |
| Profiles: none in the old file ("M8.3's", `lib.rs` 6) | | The skeleton saves the base only; the configurability phase decides the format for profiles and triggers (Dickson, 2026-12-03), and `Effect::Save`'s value grows to the file's shape then |
| The exit save: speech settled, then `Saver::finish`, both within `EXIT_SAVE_TIMEOUT`, 2 seconds, with a warning if either misses it | `main.rs` 553 to 570, 585 | Core's clean exit (quit, menu, control plane, replaced): the speech root settles, then the saver finishes, within the same 2 seconds, inside the guardian's 15-second exit limit (guardian, section 6) |
| Read-at-start consumers: `locale` (i18n), `verbatim_keys` and `keyboard` (the hook's `DecisionConfig` and the layout's bindings), `uia.remote_operations` (outposts), `speech.synthesizer` (first synthesizer), `theme` (theme in use), `reader` (Core), `log_filter` (tracing) | `main.rs` 151, 263 to 310, 663, 807 to 827 | Each read from `Loaded` on Core's main thread and handed to its consumer at start: `reader` to `Settings::new`; `uia` as the outpost's `--classic-uia` (protocol, 112); `log_filter` per the logging design (`docs/design/logging-latency.md` 88 to 89); the keys and layout with the hook's wiring (skeleton line 52); `locale`: no skeleton item consumes it yet (`load_locales`, `main.rs` 663), so it is the one old item without a mapping, proposed for the live shells' item rather than added to the roadmap here; speech and theme with the interim speech wiring. None is re-read |
| Environment and flags | `RUST_LOG`; `--extensions-off` | `RUST_LOG` overrides `log_filter` (logging design). `--extensions-off` reads the settings as usual (guardian, section 8). No variable or flag names the file or its path |
| Messages logged: "could not save the settings", "the reader settings could not be saved", "could not save the theme settings", "the settings saver has stopped; a change is not saved", the load warnings | `saver.rs` 89, 170 to 181; `main.rs` 157 to 166 | One warning per failed write naming its sections; the stopped-saver warning kept; the load warnings kept |
| The end-to-end harness: writes `settings.toml` fresh before every launch from `Settings::for_e2e` (eSpeak NG, rate 80) and the scenario's `configure` (reader fields), locally or through the agent's `write_file`, never load-modify-save | `verbatim-e2e/src/scenario.rs` 4207 to 4258; `background_progress_bar.rs` 62; `terminal_flood.rs` 73 to 80 | Unchanged. It relies on the path, the format through `verbatim-config`, and Verbatim never rewriting a file that loads at start: the saver's first act writes only for `Missing` or `Unreadable` |
| The guardian | guardian.md 2.2, 3, 8, Limitations | Every change is posted at the end of the step that made it and on disk after one write, a few milliseconds later (sequence 5). The guardian's sentence "the settings are already on disk" holds after that write; a change whose write had not ended when Core died is lost (Limits). The guardian's wording should say so when it is next edited |
| Tests that rely on the old code | `saver.rs` tests (2); `verbatim-config` tests (6); `main.rs` 2610; `scenario.rs` 6011 to 6040; the end-to-end `terminal_settings_page.rs` (the page shows a change Core made itself) | Moved with the saver and kept; the config tests stay with `verbatim-config`; the scenario runs against the rewired page |
| Documents describing the old owner | `books/dev/src/explanation/design/ownership.md` 12, 27 to 29; `books/dev/src/reference/crates/verbatim-app.md` 176 to 207 | Rewritten to this design when it is built |

One old item has no mapping: `locale` read at start. Two map to the product phase's GUI rewiring (the theme section's root, the speech mirror), one to the configurability phase (profiles in the file); the Terminal page is rewired in the skeleton.

## The owners

- **The file** has one owner and one writer: the saver. It alone creates, writes, renames and backs up `settings.toml`, its temporary file and its backup, from Core's start to its exit. Core's main thread reads the file once before the saver starts, and writes nothing.
- **`[reader]` and, later, the profiles and triggers**: Core's `core.settings`, written only by jobs in turn through `Cx::set_setting` (`machinery/settings.rs` 486 to 493).
- **`[speech]`**: the speech root (state plan 275; design.md, "Core"); in the skeleton, today's synth thread.
- **`[theme]`**: the GUI thread's Theme page in the skeleton; the root the GUI rewiring names after.
- **The global fields**: the file. Read at start, handed to their consumers, written back unchanged by every save.

### How a change reaches its owner and the file

- **A gesture** (NVDA's toggles, such as "report new output"): its command's job calls `Cx::set_setting`, which writes the stack's newest layer unless the stack already gives the value. `Core::set_setting` returns `Written | Unchanged`. On `Written`, `Cx::set_setting` pushes `Effect::Save(core.settings.file())`, the base's file values as one `ReaderSettings`. The shell hands it to its `ReaderWriter`: one post.
- **The GUI**: a page's OK or Apply posts to the section's owner. A reader-section change is a job in Core, as above. A speech commit is the speech root's, which posts its section after the commit. A theme choice is the theme page's, which posts its section.
- **A profile switch** changes the derived stack, never the file: it is told to speech by `Effect::Profiles` (`driver.rs` 113 to 115, `tell_stack` 315 to 333) and saves nothing, as NVDA writes a profile only when its values change (`config/__init__.py` 717 to 737, `_dirtyProfiles`). A later write goes into the stack's newest layer; once the format holds profiles, `Effect::Save` carries that profile's values too.
- **The saver** takes everything waiting, keeps the newest value of each section, and writes the whole file: serialize, write the temporary file, flush it, rename it over the file. A failure is logged and the next post writes the whole file again; nothing retries.

### The base's file values held as values

`Profile::base` today puts each of the file's ten keys into an `Option` (`settings.rs` 104 to 131), so reading the base back for the file would need a default for a `None` that cannot occur. The build makes it unrepresentable: `settings!` declares each key as filed, with its `ReaderSettings` field, or unfiled; the base becomes `Base { file: ReaderSettings, unfiled: Unfiled }`, where `Unfiled` holds only the unfiled keys (`MultiPressTimeout`, `AllowSkimReadingInSayAll`), each optional; `Settings::file()` returns `self.base.file`. A write of an unfiled key into the base is not saved: no command writes one today (grep of `set_setting::<` finds only tests), and a key gains its file field, a public contract, when a command first writes it (Claude, 2026-12-07).

## What users hear

Nothing changes. No sequence below changes any speech: a save is silent, as it is today.

NVDA saves at exit when `general.saveConfigurationOnExit` is on, and at NVDA+Control+C (`config/__init__.py` 110 to 119; `globalCommands.py` 3731); Verbatim saves every change, as the old app does and the guardian relies on. Not heard, so no parity entry is pending; `product.md` 462's port of `saveConfigurationOnExit` must decide what that setting does when every change is saved.

## The tables

### Facts and owners

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| The reader settings in effect, the base's file values | Core, `core.settings.base.file` | jobs in turn, through `Cx::set_setting`, from a gesture or the Terminal page's posted change | `Core::setting` in turn, including the Terminal page's read as it opens; `Settings::file` for `Effect::Save` |
| The unfiled keys' base values | Core, `core.settings.base.unfiled` | jobs in turn | `Core::setting` |
| The profiles, triggers, user's choice and hold | Core, `core.settings` | as today (`settings.rs`) | `Core::setting`, `Core::stack` |
| The speech values in effect | the speech root (skeleton: the synth thread) | its commit, switch and revert | the speech root; the GUI's mirror in the skeleton |
| The theme in use | the GUI thread's Theme page (skeleton) | the page's OK or Apply | the page; the speech manager and Core through today's `activate` |
| The global fields | the file, as loaded | none while running | each consumer, once at start |
| The settings persisted: the saver's value of the whole file | the saver | the saver, from its port, newest per section | the saver, to serialize |
| `settings.toml`, `settings.toml.tmp`, `settings.toml.corrupted.bak` | the saver | the saver | Core's main thread at start, before the saver exists; the harness before launch; the user |
| How the file loaded, `Loaded` | Core's main thread at start | the load, once | the saver's first act; Core's start for the box |
| Each section writer | its section's owner, one handle, not `Clone` | made once at start | its owner |

No fact is held twice where it is judged. The saver's copy of each section is the persisted version, a separate fact from the version in effect: nothing judges it, it is only serialized, and the saver must hold every section because the file is written whole. Removing it would need one file per section, a format change. Checked by grep: `ReaderView` (`terminal_settings.rs` 22) and the theme section's mutex (`themes.rs` 35) are today's copies published to the GUI; both go with the GUI rewiring, and the rewrite adds no other.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| The file loaded, was missing, or could not be read | Core's main thread, at start | the file then | yes: read at the moment, before any writer exists |
| Back up a bad file, write the defaults | the saver's first act | `Loaded` | yes: handed at its start, before its port is read |
| The newest value of a section | the saver | the posts of that section | yes: one poster per section, and the port is first in, first out per poster; sections are disjoint, so their order against each other does not matter |
| When to post the speech section | the speech root | its own values after a commit | yes |
| When to post the theme section | the GUI thread's Theme page | its own choice | yes |
| Every save before exit is written | Core's thread, after its last step, through `Finish` | the saver's port | yes: Core's thread posts `Finish` only after the shell has handed the last step's `Effect::Save` to the saver, so every reader-section post precedes it on the port; the speech root settles first, so its last commit is posted before `Finish` |

### Mechanisms added to save calls, round trips, wake-ups or time

None added. The saver's drain, which writes once for every post waiting, is kept from the old code: it adds no state, timer or flag beyond the loop, and writing the whole file once per post would give the same file.

### Lifecycle states added and removed

- Added: `Loaded { File, Missing, Unreadable }`, already planned (state plan 103). `Core::set_setting`'s `Written | Unchanged`. `Base { file, unfiled }` in place of the base's `Profile`.
- Kept: the saver's `Finish(reply)`, a one-shot whose drop answers "not finished", so it has one answer path; the exit's 2-second bound.
- Removed: `Changed`'s three flags; `ReaderView` and the theme mutex with the GUI rewiring.
- Timers: none added.

Endings of what this design starts:

- The saver thread: it lives as long as Core's process. On a failed write it logs and goes on. At a clean exit Core waits for its `Finish` up to 2 seconds. When Core's process ends, by exit, panic, crash or the guardian, the thread ends with it, mid-write or not (sequence 3).
- A post: answered by nothing; it is either written in the next write or lost with the process.
- `Finish`: answered after the write that follows every earlier post, or dropped with the saver, which the exit path logs.
- The temporary file: renamed over the file, or left by a crash and overwritten by the next write; never read.

## Sequences

1. **A gesture toggles a setting.** Verbatim+5 at time T: its job reads "report new output" on, writes it off (`Written`), says "report new output off"; `Effect::Save(file)` goes out with the step's other effects; the shell posts it to the saver and returns. The saver wakes, writes the temporary file, flushes, renames. Core's step did one post; the speech thread did nothing.
2. **A change during a write.** The saver is inside a write of change A (the flush can take milliseconds). Core's job writes change B and posts its section: the post returns at once. The speech root commits a rate change and posts its section: also at once. The write of A ends; the saver drains both posts, keeps the newest reader and speech sections, and writes one file holding A, B and the rate. If B and a second reader change C both arrive during A's write, the file holds C, the newer.
3. **A crash mid-write.** Core panics, crashes or is ended by the guardian while the saver writes the temporary file: `settings.toml` is the last complete write, since the rename has not happened; the partial temporary file is overwritten by the next write and never read. A crash between the flush and the rename leaves the old file and loses the newest change. A crash after the rename leaves the new file. The new Core reads a whole file in every case. A power loss after the rename keeps the flushed file.
4. **A profile switch.** The focus moves into a program whose profile P sets a rate (once profiles load, configurability): the commit's stack changes; `tell_stack` emits `Effect::Profiles([P])` before any later speech; the speech root applies P's values. Nothing is posted to the saver. The user then presses a toggle: the write goes into P, the stack's newest layer, and `Effect::Save` carries the file's values, P's included under the configurability format. The user switches away: `Effect::Profiles([])`, nothing saved. In the skeleton no profile is loaded outside tests (`Settings::add` is `cfg(test)`), so every write goes to the base.
5. **The guardian restarts Core after a change.** A change at T is posted at the end of T's step; the saver's write ends at T plus one write's time. Core's thread panics at T + x. If x is past the write, the guardian's `TerminateProcess` finds the change on disk and the new Core reads it on its main thread. If x is within the write, the change is lost and the old file is whole (sequence 3). If the panic is inside the step that made the change, its effects were never handed to the shell, so nothing was posted: the change dies with the step that cannot be trusted. On a replacement (guardian, section 3) the old Core saves and exits, waiting for `Finish`, and the new instance starts only after every process of the old generation has exited. After a terminated Core, no thread of it runs again, so its saver starts no new write; but a write or rename already in the kernel can hold the process unsignalled past the guardian's 2-second bound (protocol, change 18), and the new Core may load the file before that I/O lands. The disk then holds a value, the dead Core's newest, that the new Core's state lacks, until the new Core's first save writes its own (Limits).
6. **Two GUI windows.** The settings dialog is one window (`verbatim-gui/src/lifecycle.rs` 11 to 12), as NVDA's settings dialog is one instance per class (`gui/settingsDialogs.py` 159 to 175). Two owners behind one dialog: its Speech and Terminal pages both changed, then OK. The Speech page's commit goes to the speech root, which posts the speech section; the Terminal page's values go to Core, whose job writes them and emits `Effect::Save`. Disjoint sections: the saver keeps both, in whichever order they arrive. A dialog and a gesture over one value (the Terminal page open while Verbatim+5 toggles "report new output"): the page's OK writes the value it showed at opening, after the gesture, so the page's value wins, as NVDA's dialog writes its controls' values at OK.
7. **A write fails.** The file is locked by an editor or an antivirus scan, or the disk is full: the rename or write fails, the saver logs one warning naming the sections, and keeps them; the next post writes the whole file again, this change included. At exit `Finish` answers after the failed write, and the change is lost.
8. **A bad file at start.** Core's main thread loads `Unreadable`, logs it, starts with the defaults; the saver's first act removes the older backup, renames the bad file to it, logs how, and writes the defaults only if both succeeded (otherwise the bad file stays until the first saved change); a section posted meanwhile waits in its port and is written after. The GUI shows NVDA's box once it is up.

## Cost per change, and limits

- **Per change on Core's thread**: building one `ReaderSettings` (ten small fields) and one post to the saver's port, one system call that never waits. No lock, no wake-up of Core, no call into another process. Only a command or a GUI change makes one, never an event.
- **On the speech root**: one post per commit, as today.
- **On the saver**: one wake per drain; serializing (microseconds), writing, flushing and renaming the file, whose time the build measures once (20 runs) and reports; the flush is the largest part and runs off every path a user waits on.
- **Size**: the save and load paths come to about 300 lines today (`saver.rs` without tests, `load_config`, `ConfigStore`); the rewrite adds about 40 (the `Base` split, `Effect::Save` and the saver's first act) and removes about 20 (`Changed`). NVDA's save and its fault-tolerant write are about 50 lines (`config/__init__.py` 713 to 737, `fileUtils.py` 20 to 43), since it saves on its main thread at exit; the saver's thread and port are the difference. A figure, not a gate.

Limits:

- A change made within one write's time of Core's death is lost (sequence 5); the old file is whole.
- A terminated Core's write still in the kernel can land after the new Core loaded the file (sequence 5): the file then holds a change the running Core does not have until its next save overwrites it.
- A hand edit to the file while Verbatim runs is overwritten by the next save, as today.
- Unknown keys are dropped at the next save, and a renamed key reads as its default: there is no schema version. Adding one is a format change, Dickson's, when a key is first renamed.
- A write of an unfiled key into the base is not saved until the key gains its file field.
- A write that fails is not retried until the next change.
- A secure-desktop copy (guardian, Limitations: one guardian per desktop) would run a second saver over the same file; NVDA's secure copy writes nothing (`config/__init__.py` 721 to 723, `shouldWriteToDisk`). Its placement waits for Dickson (`docs/roadmap/installation.md` 36); this design must not be read as allowing two savers.

## Tests

From the rewrite's verification strategy: no recording is involved, since nothing here is NVDA behaviour seen in an application; these are unit tests of logic and one end-to-end check that already exists.

- Unit, `verbatim-core-rewrite`: a toggle's job emits `Effect::Save` with the new base values; a write the stack already gives emits none; a profile switch emits `Effect::Profiles` and no `Effect::Save`. Each run first against today's code, where no `Effect::Save` exists.
- Unit, the saver (moved): today's two tests; a bad file's backup (`main.rs` 2610); `Missing` writes the defaults first and a post made before that write lands after it; a write failing on a read-only file logs and the next post writes the whole file; the temporary file is flushed before the rename (a `SettingsFile` that records the order of calls). Each shown failing once on a broken case.
- End to end: the harness's fresh settings per run, unchanged; the guardian's injected panic scenarios (skeleton line 103) gain a step that toggles a setting, waits for the file to change, panics Core, and checks the new Core's `DumpFocus` or speech reflects the setting.
