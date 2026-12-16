# The new shell's start and exit sounds, tray icon and menu: design

Two skeleton items (`docs/roadmap/skeleton.md` 59 and 96):

- "The start and exit sounds played by the new shell, as the old app plays them; the guardian's restart relies on the start sound."
- "The tray icon and Verbatim's menu kept when the rewrite's shell takes over `verbatim-gui`, opened by Verbatim+V and from the tray icon, the menu holding one item, Exit, for now; the control plane's `OpenMenu` request built with it."

Terms used here:

- **Core's shell**: `crates/verbatim-core-shell`, the rewrite's Core process: Core's thread, which steps the reducer and applies its effects, and the process's main thread.
- **The old app**: legacy:old/verbatim-app with today's Core (legacy:old/verbatim-core), still built and still what the end-to-end suite runs.
- **Exit-only menu**: the menu the rewrite's shell shows, with the one item Exit; the old app keeps its full menu, Settings and Exit, until it is deleted.
- **Quit source**: one of the four ways Core is asked to end: the menu's Exit, the control plane's `Quit`, the guardian's `stop_quit` and the guardian's `stop_replaced`.

## Assessment

- Both items are built on what exists: the start sound is played by Core's shell once speech has started and before Core's first step, through today's speech pipeline as the old app plays it, where the speech reducer's design places it (`docs/design/speech-reducer.md` 139); the exit sound is played and waited for, within a bound, by Core's shell as it exits, after the reducer has cancelled speech, as the old app did and as the speech reducer's design already plans (`docs/design/speech-reducer.md`, section 7, "Sounds outside an utterance").
- The GUI runs on the process's main thread, as Dickson ruled (`docs/design/protocol.md` 117, 2026-12-08), with the exit-only menu. `verbatim-gui` gains a second entry, `menu()`, beside `run_gui`, which the old app keeps. Its settings pages move into a type of their own that only the old app's GUI holds, so the exit-only menu cannot reach a settings page by construction rather than by a defect path in forty callbacks.
- Verbatim+V becomes a Core command, NVDA's `script_showGui`, run in turn like any command, which moves the pointer to the desktop's centre and pops the menu there, as NVDA's `showGui` does; the tray icon and `OpenMenu` open the menu directly at the pointer, as NVDA's tray click does.
- No new kind of request in Core's protocol and no new control-plane request: `OpenMenu` exists in control protocol version 6 (`Request` in `crates/verbatim-control/src/protocol.rs`). New reducer inputs and effects inside Core's process are not Core's protocol (ADR 0003 names the requests to readers).
- One item waits for Dickson: the pending parity entry for the menu's Exit, which quits at once where NVDA shows its Exit dialog (sections 6 and 9). Everything else is final.
- Before live focus is built, pressing Verbatim+V opens the menu and says nothing more, because the rewrite speaks no focus yet; the menu's speech comes with live focus, which reads Verbatim's own windows as any other.
- Size: about 555 production lines added or changed and about 335 test lines, besides about 400 lines moved unchanged in `verbatim-gui`, against about 105 lines of NVDA's for the behaviour and about 460 of the old code's (section 12): about 5 times NVDA's, over the 2-times target, because the GUI crate serves two menus until the old app is deleted and the exit's waits are bounded and typed.

## 1. Rulings, records and parity entries that apply

- The two roadmap items, and the menu's one item.
- The GUI stays a thread in Core, on the process's main thread, "kept for the GUI and the tray, whose modal loops would otherwise stall Core" (`docs/design/protocol.md` 19 and 117); its interface to other reducers is posted messages of plain types (change 14, built in the product phase).
- The GUI thread's rules (`docs/design/containment.md`, section 2): wx only on its thread; no synchronous wait across threads, hand-offs posted or bounded; a real message loop; no new modal once shutdown starts, and Core's shutdown ends open dialogs and waits for the GUI only within a bound.
- wxWidgets failing to initialize makes Verbatim fail to start, `CoreEnd::StartFailed`, with no restart (containment, section 1.4, Dickson).
- The guardian: a new Core plays the start sound, then speaks the focus, after a panic or a hang, with no announcement of the restart (`docs/design/guardian.md`, section 2.5); a replaced Core stops with no exit sound (section 3.3); `exiting` is set by the thread that begins the exit, and while the guardian is `Stopping` it judges only the 15-second exiting limit, never the step limit (sections 4 and 6; `Guardian::wait_set` in `crates/verbatim-guardian/src/run.rs` waits on no stamp while stopping).
- A Verbatim being replaced plays no exit sound and stops at once; every other way Verbatim quits plays it (`docs/parity/system.md` 12, approved by Dickson).
- Verbatim's menu is on Verbatim+V (`docs/parity/input.md` 9).
- The speech reducer's plan for sounds outside an utterance (`docs/design/speech-reducer.md` 139 to 140): Core's shell plays the start sound as Core starts and the exit sound at Core's exit, waiting for the exit sound's answer within the guardian's clean-exit wait. This build does the same over today's pipeline, which the speech reducer replaces in the product phase.
- The recording's design: every start says the recording's announcement after the start sound (`docs/design/recording.md` 667 to 669). The start sound, played before Core's first step, keeps that order.
- Planned scenario verbs for the startup and exit scenario: `start body`, `start-reader`, `quit-reader`, `until exit`, `check exit-code`, and `reference none` for Verbatim's own menu (`docs/design/rewrite/scenarios.md`, "Header fields", "Steps", "How a step ends").
- Design principles of CLAUDE.md: one owner per fact, a lifecycle as one state value, misses as variants, one answer path per request, no sleeps or retries, a COM release only on a thread allowed to block.

## 2. The old counterpart, traced from its entry points

### 2.1 The start sound

Entry: the old app's start (legacy:old/verbatim-app/src/main.rs 476 to 479) sends `Input::Started` to the reducer once the hook and the control server are up and before the GUI runs; the reducer's `started` (legacy:old/verbatim-core/src/shell.rs 134 to 138) returns `Effect::PlayEarcon(Earcon::Start)`; the reducer thread plays it with `SpeechManager::play_earcon` (`main.rs` 1676; `crates/verbatim-speech/src/manager.rs`), which plays the theme's sound on the earcon lane, reports `sound_played`, and queues the theme's words when the theme speaks the indication instead.

| Old input or output | What relies on it | In the rewrite |
|---|---|---|
| `Input::Started`, after the hook and control server | the reducer's one start signal | no input: Core's shell plays the sound before the first step (section 4.1) |
| `Effect::PlayEarcon(Earcon::Start)` | the start sound heard | `Devices::play(Earcon::Start)`, called by Core's shell (section 4.1) |
| The theme's choice of sound, words or nothing for `Indication::Start` (`Indication::default_setting` in `crates/verbatim-config/src/theme/indication.rs`) | users who changed the theme | the same: today's pipeline renders it (`SpeechStart::new` loads the configured theme, `crates/verbatim-core-shell/src/speech.rs` 77 to 105) |
| `Frame::Sound { indication: "start" }` to speech subscribers, kept in the plane's history for the first subscriber (`SpeechHistory` in `crates/verbatim-control/src/server.rs`) | the harness's `startup_speech()` (`crates/verbatim-e2e/src/registry.rs` 613 to 621), asserted at every scenario's start | the same frame: `ToCoreEvents::sound_played` (`speech.rs` 385) posts it to the plane, which starts before speech so the frame is in its history (`CoreShell::start`, `shell.rs`) |
| No start message spoken (NVDA speaks none, `nvda/source/core.py` 737 to 741) | the scenarios' startup speech | unchanged |
| Test `the_start_and_error_sounds_play_their_earcons` (legacy:old/verbatim-core/tests/shell.rs) | the start sound's effect | `the_start_sound_is_played_before_the_first_step` (section 10) |
| The error sound, `Earcon::Error`, from the same reducer function file | errors heard | not this design's: the logging design's part A (`docs/design/logging-latency.md` 57) |

### 2.2 The exit sound

Entries: the menu's Exit (`menu_chosen`, `crates/verbatim-gui/src/gui_core.rs`, `exit_chosen` in the same file, raising `GuiEvent::QuitRequested`), the control plane's `Quit` (`main.rs` 2443, `request_shutdown`), and a replacing instance's `WM_QUIT` (legacy:old/verbatim-app/src/single_instance.rs 19 to 26, with the `Local\Verbatim.Replacing.<pid>` event). Each ends the GUI's loop; the main thread then (`main.rs` 520 to 584) drops the hook, starts the supervisor's shutdown on a thread, sends `ShellCommand::Exiting { replaced, heard }`, and waits up to `EXIT_SOUND_TIMEOUT`, 2 seconds (`main.rs` 587 to 590), for the exit sound. The reducer thread (`main.rs` 1371 to 1378) steps `Input::Exiting`, whose `exiting` (legacy:old/verbatim-core/src/shell.rs 140 to 151) is `StopSpeech` then `PlayEarcon(Exit)`, or nothing when replaced; the exit sound is played with `play_earcon_heard` (`main.rs` 1666 to 1675; `manager.rs`), whose `EarconHeard` the main thread waits on. After it, the old app settles speech and saves the settings within `EXIT_SAVE_TIMEOUT`, and joins the shutdown.

| Old input or output | What relies on it | In the rewrite |
|---|---|---|
| `replaced` read from the replacing event | no exit sound when replaced (parity, system.md 12) | `Leaving::Replaced` from the guardian's `stop_replaced` (section 4.2) |
| The menu's Exit, the control plane's `Quit` | the exit sound at a quit | `Leaving::Quit` from each quit source, the guardian's `stop_quit` among them (section 4.2) |
| `StopSpeech` then the exit sound | NVDA's order: speech ended, then `exit.wav` played synchronously (`nvda/source/core.py` 1138 to 1145) | `StopAllSpeech` then `Exit(Farewell::ExitSound)` (section 4.2) |
| `SrState.exiting`: no input after `Exiting` does anything, so nothing is said after the exit sound (legacy:old/verbatim-core/src/state.rs 562 to 565) | `verbatim_lifecycle`'s "the exit sound is the last thing played" | by construction: applying `Effect::Exit` never returns (section 4.2) |
| The wait for the sound, bounded by 2 seconds, with a warning when it is not heard and an info line when replaced | the sound heard before the process ends | the same bound and lines, in `CoreShell::exit` (section 4.2) |
| `Frame::Sound { indication: "exit" }` | `Scenario::send_keys_exiting`'s `expect_last_at_the_end("sound: exit")` (`crates/verbatim-e2e/src/scenario/keys.rs`) | the same frame, written before the plane finishes (section 4.2) |
| Exit code 0 | the harness, the guardian (`Ended(Stopped)` means a quit) | `CoreEnd::Stopped`, as built |
| Settle speech and save the settings within 2 seconds | settings changed just before exiting kept | not needed now: the rewrite's shell saves nothing (`ReadOnly`, `speech.rs` 277); the roadmap item "Who owns the settings and writes `settings.toml` in the rewrite" (`docs/roadmap/skeleton.md`) |
| The outposts and listener shut down while the sound plays | clean ends of children | as built: the reducer's quit closes every child's pipe and the guardian waits out the generation (`crates/verbatim-core-rewrite/src/machinery/harness.rs` 531 to 545; guardian.md section 7) |
| Test `exiting_cancels_speech_then_plays_the_exit_sound_and_nothing_follows` (legacy:old/verbatim-core/tests/shell.rs 90 to 110) | the order and the silence after | `a_quit_cuts_speech_then_exits_with_the_exit_sound` and `a_replacement_exits_with_no_sound` (section 10) |
| Test `shutdown_ignores_later_requests_and_results` (`crates/verbatim-gui/src/lifecycle.rs` 477) | the GUI's shutdown | kept unchanged |
| End-to-end `verbatim_lifecycle` (legacy:crates/verbatim-e2e/src/scenarios/verbatim_lifecycle.rs) | start sound, replacement, menu Exit with the exit sound last, exit code 0 | the scenario file `verbatim_menu_exit.scenario` and the guardian's process tests (section 10) |

What the rewrite does today, which this replaces: the guardian's `stop_replaced` is taken as the same quit as `stop_quit` ("today's Core plays no exit sound, so a replacement's stop is the same quit", `CoreShell::take` in `crates/verbatim-core-shell/src/shell.rs`); the control plane's `Quit` and both stops step `ControlInput::Quit`, which closes every child's pipe and exits at the end of the step with `Effect::Exit`, silently (`harness.rs` 531 to 563); `CoreShell::exit` sets `exiting`, runs the test fault at exit, finishes the plane within `PLANE_FINISH` (1 second) and ends the process with `CoreEnd::Stopped` (`CoreShell::exit` in `shell/children.rs`). What relies on it: the guardian's process tests `a_core_that_quits_ends_its_guardian` and `a_crash_as_core_exits_stops_verbatim` (`crates/verbatim-guardian/tests/guardian.rs`), the scenario replay's stop at `Effect::Exit` (`crates/verbatim-scenario-replay/src/lib.rs` 681), and the rewrite's tests of the quit (`crates/verbatim-core-rewrite/src/tests/control.rs` 279 to 334, `crates/verbatim-core-shell/src/control_tests.rs` 203). Each keeps passing with the new names (section 7).

### 2.3 The tray icon and the menu

Entries: the tray icon's left click (`crates/verbatim-gui/cpp/gui.cpp` 1504 to 1505, `GuiCore::tray_clicked`, `gui_core.rs`), the tray icon's right click (wxWidgets' `CreatePopupMenu`, `gui.cpp` 286 to 292, a fresh copy of the menu at the pointer, with no `prePopup`), Verbatim+V (the hook's table binds `kb:verbatim+v` as `show_menu`, `crates/verbatim-input/src/tables.rs` 28 to 47; the old ports turn it into `Script::ShowMenu`, `crates/verbatim-input-windows/src/ports.rs` 709 to 711; the old reducer's `Effect::Show(GuiRequest::Menu)` becomes `GuiCommand::ShowMenu`, `main.rs` 1684 to 1689), and the control plane's `OpenMenu` (`main.rs` 2435 to 2442, posting `GuiCommand::ShowMenu` from the server's thread, answered "the GUI is not up" before the GUI's handle exists).

The GUI (`crates/verbatim-gui/src/lib.rs`): `run_gui` runs wxWidgets' loop on the calling thread, the old app's main thread, with the four hosts of the settings pages; once the hidden frame, tray icon and menu exist it marks the frame for the readers (`hidden_frame.rs`) and hands out a `GuiHandle` (`ready`), which the old app counts in its readiness. `show_menu` asks the lifecycle whether a menu may pop (once at a time), centres the frame on the screen and pops the menu at the frame's origin, whatever opened it (`centre_frame` and `popup_menu`, `gui.cpp` 1578 to 1607), does NVDA's `prePopup` (shows the frame and forces the foreground), pops the menu in its nested loop, logs "popped the Verbatim menu" with `held_ms`, then `postPopup`. The menu is Settings, a separator, Exit (`gui.cpp` 264 to 271), labels from `menu-settings` and `menu-exit`, the tooltip `tray-tooltip` (`crates/verbatim-i18n/i18n/en/verbatim.ftl` 17 to 19), the icon a blank 16 by 16 image (`gui.cpp` 1494 to 1502). Exit is refused while a native modal box is up, with "Action unavailable while a dialog requires a response" (`lifecycle.rs` 204 to 214). `GuiCommand::Shutdown` (`shut_down`, `gui_core.rs`, `gui.cpp` 1695 to 1732) ends the lifecycle, unmarks the frame, ends nested loops (the popped menu with `EndMenu`), removes the tray icon, destroys the dialogs and frame and schedules the loop's exit; a loop ended by `WM_QUIT` removes the icon in `OnExit` (`gui.cpp` 1512 to 1524).

| Old input or output | What relies on it | In the rewrite |
|---|---|---|
| `run_gui` on the main thread, with four hosts | the old app | kept for the old app; the rewrite calls `verbatim_gui::menu()` (section 4.3) |
| `GuiHandle` handed out at the GUI's ready | every sender | `MenuHandle`, made before the GUI runs, so no "not up" state exists (section 4.3) |
| The GUI's ready counted in the old app's readiness | `OpenMenu` sent right after readiness | not needed: a command posted before the GUI runs is kept and taken as it starts (section 4.3) |
| The tray icon, tooltip "Verbatim", blank icon | users finding Verbatim in the tray | kept |
| Left click: the menu at the screen's centre with `prePopup` and `postPopup` | users | ported from NVDA: either button pops the menu at the pointer, with no move, between `prePopup` and `postPopup` (`nvda/source/gui/__init__.py` 752 to 753 and 763 to 775; section 4.3) |
| Right click: wxWidgets' fresh copy of the menu at the pointer, with no `prePopup` | users | replaced by the same pop as the left click, as NVDA binds both buttons to `onActivate` (752 to 753); the copy and its `CreatePopupMenu` are removed |
| The menu: Settings, separator, Exit | the old app | the exit-only menu holds Exit alone; the old app keeps both |
| Verbatim+V: `Script::ShowMenu`, then `Effect::Show(GuiRequest::Menu)` | users; `open_verbatim_menu` in the end-to-end suite (`crates/verbatim-e2e/src/scenarios/mod.rs` 167 to 172) | a Core command, `script_show_gui`, whose job's effect is `Effect::ShowMenu`, which pops the menu after moving the pointer to the desktop's centre, NVDA's `showGui` (`gui/__init__.py` 202 to 207; section 4.4) |
| The rewrite today: Core has no command for `kb:verbatim+v`, so `resolve` (`resolve` and `unmapped` in `crates/verbatim-core-rewrite/src/machinery/commands/binding.rs`, with `features::COMMANDS` holding only the edit field's) refuses the swallowed press as unbound and nothing opens | nothing | replaced by the command |
| `OpenMenu`: a post from the control thread, answered `Ok`, or an error before the GUI is up | `xtask nvda --open-menu` (`open_menu` in `xtask/src/nvda/capture.rs` and `Entry` in `xtask/src/nvda.rs`), the control client's tests (`crates/verbatim-control/src/client.rs` 527, 597) | taken by Core's shell between turns and posted to the GUI, popping the menu at the pointer as a tray click does, answered `Ok` once posted or an error once the GUI has ended (section 4.5); the plane's `NO_MENU` answer removed |
| The hidden frame's title "Verbatim" (`verbatim_model::HIDDEN_FRAME_TITLE`) | the old app's single-instance search (`single_instance.rs` 212 to 236), which acts only on a process whose image is named as its own, `verbatim.exe` | kept; the rewrite's Core is `verbatim-core-rewrite.exe`, so an old launch never posts it `WM_QUIT` |
| The hidden frame's mark, `HIDDEN_FRAME_WINDOW_PROP` | the old app's readers, which suppress the frame; the rewrite's readers read it into the tell's `hidden_frame` facts (`crates/verbatim-live/src/reader/platform.rs` 584; `crates/verbatim-protocol/src/peer/window.rs` 52 to 59), which no Core code reads, so nothing in the rewrite suppresses the frame | kept for the old app: `ready` marks it in both GUIs. Live focus drops the facts from the rewrite's tells and silences a focus on the frame by NVDA's rule for its own program ([the live focus design](live-focus.md), section 6.11) |
| Exit refused under a native modal box | NVDA's `blockAction` for modal dialogs | kept in the lifecycle; the exit-only GUI shows no box, so it cannot happen there (section 8, States) |
| `GuiEvent::QuitRequested` to the old app's event thread | the old app's shutdown | the exit-only GUI calls the quit closure Core's shell gave it, which posts `Item::Quit` to Core's inbox (section 4.3) |
| `GuiEvent::BlockedByMessageBox`, `ShellItemGone`, `ShellItemUnclickable`, `ShellItemClickFailed` | the old app's speech of them | the old app only: they come from boxes and the tray list, which the exit-only GUI does not have |
| `GuiCommand::ShowMessage` (the Configuration File Error box) | NVDA's box for a bad settings file | not in the rewrite yet: the product phase's item "The settings file that fails to load" (`docs/roadmap/speech-reducer.md` 515); the rewrite logs the error (`crates/verbatim-core-shell/src/main.rs` 112 to 114) |
| `GuiCommand::OpenSettings`, the settings dialog and its pages | the old app | the product phase's "Verbatim's own windows" (`product.md` 51 and 448 to 474) |
| `GuiCommand::OpenShellItemList`, the tray and taskbar list (Verbatim+F11) | the old app | its row in the test coverage list names the extensions phase (`books/dev/src/reference/test-coverage.md` 14) |
| `WM_QUIT` from a replacing old instance ends the loop, `OnExit` removes the icon | the old app's replacement | the guardian's instance pipe replaces it (guardian.md section 3); a loop the rewrite did not end is a defect and takes Core's restart path (section 4.6) |
| Shutdown ends the popped menu's loop and every native modal | `quit_inside_the_verbatim_menu` and the other `quit_inside_*` scenarios | kept: Core's exit asks the GUI to shut down (section 4.2) |
| The log lines "popped the Verbatim menu" and the native box lines | debugging; the harness reads the box lines (`log_native_modal` in `gui_core.rs`) | kept |
| Tests: lifecycle `the_menu_is_popped_once_at_a_time`, `a_dialog_opened_from_the_menu_keeps_the_frame`, `a_message_box_blocks_settings_and_exit_but_not_the_menu`; `verbatim-input` `verbatim_v_is_not_in_either_table`; `verbatim-win32`'s hidden-frame marks | the GUI's rules | kept unchanged |
| End-to-end `menu_and_settings_dialog`, `second_application_and_verbatim_menu`, `quit_inside_the_verbatim_menu`, `verbatim_lifecycle` | the menu live | run against the old app until it moves; the rewrite's counterparts are the scenario files of section 10, the settings dialog's with the product phase |

### 2.4 NVDA's behaviour, read at its source

- Start: once `nvwave` is initialized, `start.wav` is played if `playStartAndExitSounds` is on (`nvda/source/core.py` 737 to 741), before anything else is spoken; no start message.
- Exit at the end of `main`: after speech and the other modules are terminated, `exit.wav` is played synchronously (`core.py` 1138 to 1145). At the end of the session: speech is cancelled, then `exit.wav` is played synchronously (`core.py` 662 to 676).
- NVDA+N: `script_showGui` (`nvda/source/globalCommands.py` 2630 to 2637), blocked while a modal dialog is open, calls `gui.showGui`, which posts `mainFrame.showGui` (`gui/__init__.py` 939 to 940); that moves the pointer to the desktop's centre and calls the tray icon's `onActivate` (202 to 207), which does `prePopup`, pops the menu and does `postPopup` (763 to 775; `prePopup` 170 to 188, `postPopup` 190 to 200).
- The tray icon: left and right button down both call `onActivate` (752 to 753). The menu's last item is Exit (743 to 750), which calls `onExitCommand`; with `askToExit` on, its default, that shows `ExitDialog` and NVDA exits only from it (331 to 340).
- NVDA's app module for itself names its tray menu with NVDA's name, since a context menu is otherwise named "Context" (`appModules/nvda.py` 196 to 202).

## 3. What the design keeps from NVDA, and how

The behaviour is ported, not the mechanism: the start sound before anything else Core does; speech cancelled, then the exit sound played to its end before the process ends; the menu opened from a command run in turn, which first moves the pointer to the desktop's centre, and from the tray icon directly at the pointer; `prePopup` and `postPopup` around it, as the old GUI already does.

## 4. The design

### 4.1 The start sound

- Core's shell plays `Earcon::Start` through `Devices::play` once speech has started (`Attached::start` starts speech before the hook, `Attached::start` in `shell/devices.rs`) and before it steps the reducer for the first time (`crates/verbatim-core-shell/src/lib.rs`, `serve`). Reason: NVDA plays it before anything else (`core.py` 737 to 741); the guardian's restart relies on every Core start playing it (guardian.md 2.5); and the speech reducer's design has Core's shell play it as Core starts, outside any utterance (`docs/design/speech-reducer.md` 139). Nothing the reducer judges depends on it, so it is not an effect, and the scenario replay is unchanged.
- `Devices::play(&mut self, earcon)` is today's `SpeechManager::play_earcon`, which renders the theme's sound or words; `verbatim_model::Earcon` is reused (`crates/verbatim-model/src/event.rs` 835 to 857).
- Every start plays it: the first, each restart, the breaker's last restart with `--extensions-off`, and a replacing launch's Core. The recording's announcement, when that build adds it, follows it.

### 4.2 The quit and the exit sound

The reducer:

- `ControlInput::Quit` is replaced by `Input::Quit(Leaving)`, with `enum Leaving { Quit, Replaced }`. Reason: two of the four quit sources are not the control plane, and the replacement must be told apart, so the input names how Core leaves.
- `Lifetime` (`harness.rs` 307 to 317) becomes `Running`, `Quitting(Leaving)`, `Exiting`, and moves with `quit`, `quitting` and `exit_rule` from `machinery/harness.rs` to `machinery/reducer.rs` beside `Readiness`. Reason: the quit is no longer only the harness's request. A second quit while not `Running` does nothing, as now.
- The exit rule, at the end of the step that quits, as now: the keys Windows has down named for release (`SendKeys`, as built), then for `Leaving::Quit` `Effect::StopAllSpeech` followed by `Effect::Exit(Farewell::ExitSound)`, and for `Leaving::Replaced` `Effect::Exit(Farewell::Silent)` alone. `enum Farewell { ExitSound, Silent }`. Reason: the reducer decides what is heard; a replaced Verbatim plays nothing (system.md 12).

Core's shell:

- Each quit source is taken between turns, the keyboard hook stopped first, as built for two of them (`CoreShell::take` and `CoreShell::control` in `shell.rs`): `Item::Stop(Stop::Quit)` and `Control::Quit` become `Input::Quit(Leaving::Quit)`; `Item::Stop(Stop::Replaced)` becomes `Input::Quit(Leaving::Replaced)`; the new `Item::Quit`, which the menu's Exit posts, becomes `Input::Quit(Leaving::Quit)`.
- `CoreShell::exit(farewell)`, which never returns, does in order:
  1. sets `exiting` for the guardian, as now, so the guardian moves to `Stopping` and judges only the exiting limit;
  2. runs the test fault at exit, as now;
  3. fixes one deadline, `EXIT_LIMIT`, 2 seconds from now, the old app's bound for the exit sound;
  4. asks the GUI to end (`MenuHandle::end`, section 4.3), which removes the tray icon and ends any open menu, and takes its `Ending`;
  5. for `Farewell::ExitSound`, plays the exit sound with `SpeechManager::play_earcon_heard` and waits on its `EarconHeard` until the deadline, logging a warning when it is not heard; for `Farewell::Silent`, logs that Core is replaced and plays nothing;
  6. waits on the `Ending` until the same deadline, logging a warning when the GUI has not ended;
  7. finishes the control plane within `PLANE_FINISH`, as now, so the `sound: exit` frame is written;
  8. once the logging and recording builds land, `log::finish(recorder::quit())`, which writes the recording log's `stopped` line and drains the log's writer, on Core's thread as Core's deliberate end (`docs/design/logging-latency.md` 3.4, line 151; `docs/design/recording.md` 8.2, line 721); until then nothing;
  9. ends the process with `CoreEnd::Stopped`, as now.
- The longest exit is about 3 seconds before the log's drain, inside the guardian's 15-second exiting limit. The GUI's end overlaps the sound, which takes about a second (system.md 12: 1.08 seconds), so one bound serves both waits.
- Nothing is said after the exit sound: `exit` returns `!`, so no later effect of the list and no later step is applied, and the keyboard hook was stopped before the quit was stepped.

### 4.3 The GUI in Core's process

`verbatim-gui` gains the rewrite's entry beside `run_gui`, which the old app keeps unchanged in what it does:

- `verbatim_gui::menu() -> (MenuHandle, MenuLoop)`: the GUI's channel, made before the GUI runs. `MenuHandle` is `Clone + Send`; it can only `show(&self, Placement) -> Posted` and `end(&self) -> Ending`, so no settings or list command can be sent to the exit-only GUI. `Posted` is `Taken` or `Ended` (the GUI's loop has returned and dropped its receiver). `Ending::wait(self, deadline) -> Ended`, `Ended` being `Gone` or `TimedOut`; the token inside the shutdown message is dropped by the GUI once its shutdown has removed the tray icon and ended the nested loops, and an `end` posted after the loop has returned is `Gone` at once.
- `MenuLoop::run(self, quit: Box<dyn Fn() + Send>) -> Result<LoopEnd, GuiError>` runs the exit-only GUI on the calling thread. `quit` is called on the GUI thread when Exit is chosen and allowed. `LoopEnd` is `Asked`, the loop ended by `end`'s shutdown, or `Unasked`, ended any other way, such as a `WM_QUIT` posted by another program. `GuiError` as today, when wxWidgets cannot start or the GUI already ran in this process.
- At its ready, after marking the frame and setting the wake window, the GUI calls `wake_event_loop()` (`gui.cpp` 1564) instead of draining, so its first drain runs from the main loop, and a `show` or `end` posted before the GUI ran is taken there. Reason: `ready` is called inside `OnInit` (`gui.cpp` 1507 to 1508), before `OnRun` makes the main loop (1546 to 1549), and `shut_down` aborts when there is no main loop (1717 to 1731), so an `end` drained inside `OnInit` would abort the process; a `wake_event_loop` from another thread before the wake window is set does nothing, so the post at ready is the one that reaches those commands. The handle exists before the GUI runs, so there is no "the GUI is not up" state; for the old app, whose handle is handed out at ready, the extra wake drains an empty channel.
- `enum Placement { CentreOfDesktop, Pointer }`, NVDA's two ways of popping: `CentreOfDesktop` first moves the pointer to the centre of the desktop window's rectangle, as `showGui` does with `api.getDesktopObject().location` (`gui/__init__.py` 202 to 207), and both then pop the menu at the pointer, as `onActivate`'s `PopupMenu` does (763 to 775). The C++ layer's `centre_frame` and `popup_menu(0, 0)` (`gui.cpp` 1578 to 1607) become `pop_menu(Placement)`, which calls `SetCursorPos` for `CentreOfDesktop` and pops with wxWidgets' default position, the pointer. Both tray buttons call `tray_clicked`, which pops at `Pointer` (NVDA's 752 to 753), and the right button's `CreatePopupMenu` copy is removed. The old app's `GuiCommand::ShowMenu` takes the `Placement`: its Verbatim+V passes `CentreOfDesktop` and its `OpenMenu` passes `Pointer`, so both GUIs follow NVDA.
- The menu's items are given to the C++ layer as a list of `(MenuChoice, label)` in the `ShellText` it is started with, in place of the fixed `settings_item` and `exit_item`: the old app passes Settings and Exit, the rewrite Exit alone. `BuildMenu` (`gui.cpp` 264 to 271) appends them in order, with a separator before Exit when another item precedes it, Reason: no label stands for an item that is not there.
- `GuiCore` holds `menu: Menu`, `enum Menu { Full(Pages), ExitOnly }`. `Pages` takes the settings pages' state and hosts that `GuiCore` holds today (the four hosts, the theme and terminal panels, the speech controls, the synthesizer switch, the list dialog's buttons) and the callbacks the C++ dialogs call into them, which become methods of `Pages`, a second opaque Rust type of the bridge (`bridge.rs`, the `extern "Rust"` block from 644). `open_settings` and the list dialog hand the C++ dialog a reference to `Pages`, which it calls instead of `GuiCore`; `Pages` lives in `GuiCore`, which outlives the loop. The menu's and the frame's callbacks stay on `GuiCore` (`ready`, `drain`, `tray_clicked`, `menu_chosen`, `dialog_closed`, the native modal pair). The old app's own commands (`ShowMessage`, `OpenSettings`, `OpenShellItemList`) and the answers of its pages arrive on a second channel that only `Menu::Full` holds, and `GuiHandle` posts to both. Reason: the exit-only GUI then has no settings page by construction, where keeping the fields would need a defect path with a made-up return value in each of about forty callbacks, and a defect arm for the old app's commands would be a path only a bug reaches. `Pages` and the second channel both go when the old app is deleted.
- `menu_chosen` matches on the menu and the choice: Exit asks the lifecycle, then calls `exit_chosen(exit, kind, &impl Act)` (`gui_core.rs`, gaining the menu's fieldless `Kind`, `Full` or `ExitOnly`), where `Act` gains `post_quit`, which calls the quit closure: under `ExitOnly`, `Exit::Quit` posts the quit and `Exit::Blocked` is a defect log; under `Full` both are as today. Settings under `Menu::Full` opens the settings dialog. The remaining arms, Settings under `ExitOnly` and the C++ shared enum's unknown values, which `cxx` requires, are logged as defects.

Core's shell's main thread (`crates/verbatim-core-shell/src/main.rs`):

1. Before Core's thread, it calls `verbatim_gui::menu()` and puts the `MenuHandle` in `Start` (for `Attached`).
2. It spawns Core's thread, whose closure now handles `run_core`'s ends itself, as `main` does today after `join` (`main.rs` 181 to 205), with `catch_unwind` around it for a panic before Core's loop, ending with `CoreEnd::Panicked`. Reason: the main thread no longer joins Core's thread, since it runs the GUI.
3. It waits for Core's inbox in the one place it is handed over today: `core_exit::connect` (`core_exit.rs` 37 to 45, called by `run_core`, `shell.rs`) sets `INBOX`, and the new `core_exit::inbox()` returns it with `OnceLock::wait`. It then runs `MenuLoop::run` with a quit closure that posts `Item::Quit` to that inbox and ignores a refused post, which happens only as the process ends. When Core's thread fails before it connects, it ends the process, and the wait ends with it.
4. `MenuLoop::run`'s ends: `Err(GuiError)` is logged and reported, and the process ends with `CoreEnd::StartFailed` (containment 1.4); `LoopEnd::Asked` parks the main thread, since Core's thread is ending the process in `exit`; `LoopEnd::Unasked` takes `core_exit::restart(Lost::GuiLoopEnded)` (section 4.6).

Reason for the order: the GUI's quit needs Core's inbox, which Core's thread makes (`RootPort` is made and waited on by its own thread, `crates/verbatim-process/src/link/root_port.rs`), and the menu's handle must exist before Core's thread uses it. The main thread's one wait is before it is the GUI thread, and ends at Core's shell's start or the process's end.

`Attached` (`shell/devices.rs`) holds the `MenuHandle`. The `Devices` trait gains:

- `play(&mut self, earcon)`, today's `play_earcon`, called once, for the start sound;
- `farewell(&mut self, until) -> Heard`, the exit sound played and waited for (`Heard` or `NotHeard`);
- `show_menu(&self, Placement) -> Posted` and `end_menu(&self) -> Ending`.

`speak` takes `&mut self`, since playing an earcon takes the pipeline's `SpeakToken` mutably (`manager.rs`). `Detached`, the test devices, logs the earcon it drops as it logs a dropped speech effect (`Detached::speak` in `shell/devices.rs`), hears the exit sound at once and answers every menu post `Ended`.

### 4.4 Verbatim+V: NVDA's `script_showGui`

- A new feature module, `crates/verbatim-core-rewrite/src/features/gui.rs` (planned), NVDA's `gui` calls from `globalCommands.py`: `pub const SHOW_GUI: &str = "kb:verbatim+v"`; `Script::ShowGui`; one `Command` with `CommandName::Gui(Script::ShowGui)`, `Scope::Global`, gestures `&[SHOW_GUI]` and `Flags::DEFAULT`; and a `Job` holding its `Pressed`, whose run calls `cx.show_menu()`. It joins `COMMANDS`, `Job`, `CommandName`, `Job::command` and the `entries!` list in `features.rs`. It lives in Core until the extensions phase places NVDA's global commands (`docs/porting/map.md` 37 to 38).
- `Cx::show_menu` pushes `Effect::ShowMenu`; Core's shell posts it to the GUI as `show(Placement::CentreOfDesktop)`, NVDA's `showGui`, and logs a post the GUI no longer takes.
- `crates/verbatim-core-shell/src/keys.rs` builds the hook's menu gesture from `verbatim_core_rewrite::features::gui::SHOW_GUI` in place of its own `SHOW_MENU_GESTURE` (25), so the gesture is written once. The roadmap item that builds the hook's table from Core's commands (`skeleton.md` 85) later removes the separate `show_menu` entry.
- The press is resolved as any command's (`commands::resolve`), so the gate (lock screen, sleep mode, input help) and the press tally apply; the hook's speech cut for the key is unchanged. NVDA's block while a modal dialog is open is the lifecycle's in the GUI; the exit-only GUI shows no modal dialog.

### 4.5 `OpenMenu`

- The plane forwards `Request::OpenMenu` as `Forwarded::OpenMenu(Responder)` (`Forwarded` in `crates/verbatim-control/src/plane.rs` and `Plane::request` in `crates/verbatim-control/src/plane/serving.rs`), in place of answering `NO_MENU`, which is removed with its plane test row (`plane/tests.rs` 384).
- Core's shell turns it into `Control::OpenMenu(Responder)` and takes it between turns without stepping the reducer, as a read is taken (`CoreShell::control`, `shell.rs`): `devices.show_menu(Placement::Pointer)`, then the responder is answered `ReplyPayload::Ok` for `Posted::Taken`, or `Answer::Error("Verbatim's menu has ended")` for `Posted::Ended`. One answer path: the `Responder` is consumed by its answer, and its drop answers it abandoned if Core's inbox refuses the request (`forward_to`, `shell.rs`).
- Reason: `OpenMenu` is documented as "a click on its tray icon" (`Request` in `protocol.rs`), which pops at the pointer and does not wait in Core's queue; it carries no key number.

### 4.6 The GUI's loop ending unasked

A `WM_QUIT` posted to the main thread by another program ends wxWidgets' loop, as it does for any wxWidgets application. The rewrite never posts one. On `LoopEnd::Unasked` the main thread calls `core_exit::restart(Lost::GuiLoopEnded)`, which posts `ReleaseHeldKeys` and parks (`crates/verbatim-core-shell/src/core_exit.rs` 87 to 96). `restart` takes `enum Lost { Panicked { thread: String }, GuiLoopEnded }` in place of the thread's name, `Released` carries it, and Core's serve loop ends with `Ended::GuiLoopEnded` beside `Ended::Released` (`crates/verbatim-core-shell/src/lib.rs` 150 to 178), logged on the defect target as "the GUI's loop ended without being asked; the process ends" rather than "another thread of Core's panicked" (`end_core` in `shell.rs`). Core ends with `CoreEnd::Panicked`'s code and the guardian restarts it, counted by its breaker. Reason: a Core without its GUI cannot open its menu, and the restart path is the one way Core recovers a thread it cannot trust (containment, section 1.1); a quit would stop Verbatim on another program's message.

A panic on the GUI thread is already Core's restart path: Core's panic hook runs the handshake and parks every thread but Core's (`core_exit.rs` 48 to 62), so no unwind reaches C++. The GUI's edges catching, and C++ exceptions, are containment's open item (`skeleton.md` 141).

## 5. What is heard

| Sequence | Verbatim before this build | Verbatim after it | NVDA |
|---|---|---|---|
| Verbatim starts | nothing | the start sound; then, once live focus is built, the focus | `start.wav`, then the focus (`core.py` 737 to 741) |
| Core restarts after a panic, crash or hang | nothing | the start sound; then, with live focus, the focus; no announcement of the restart | no counterpart |
| Verbatim+V | nothing; the key is swallowed and nothing opens | the hook's cut of speech, as for any command; the pointer moves to the desktop's centre and the menu opens there; before live focus nothing more; with live focus the menu's focus speech, which the old app says as "Context menu" | NVDA+N moves the pointer to the desktop's centre and opens its menu there (`gui/__init__.py` 202 to 207), named "NVDA" by its app module (`appModules/nvda.py` 196 to 202) |
| Down Arrow in the menu | nothing | with live focus, "Exit x", the only item | NVDA's menu has more items |
| A click on the tray icon, either button | no tray icon | the menu opens at the pointer, with no cut of speech | the menu opens at the pointer (`gui/__init__.py` 752 to 753 and 763 to 775) |
| Exit chosen | no menu | speech cancelled, then the exit sound, the last thing heard; exit code 0 | the Exit dialog, with `askToExit` on (`gui/__init__.py` 331 to 340) |
| The control plane's `Quit` | nothing; exit code 0 | speech cancelled, then the exit sound; exit code 0 | no counterpart |
| Restart Manager closes Verbatim (the guardian's `stop_quit`) | nothing | speech cancelled, then the exit sound | speech cancelled, then `exit.wav` (`core.py` 662 to 676) |
| A new Verbatim replaces this one (`stop_replaced`) | nothing | nothing; the new Verbatim's start sound | NVDA plays its exit sound to the end (system.md 7); the difference is approved (system.md 12) |
| The breaker stops Verbatim; a confirmed end of the session | nothing | nothing, unchanged (guardian.md 2.5 and 3.5) | at the end of the session, `exit.wav` (`core.py` 662 to 676); the guardian's design, not changed here |

## 6. Differences from NVDA

- **The menu's Exit quits at once.** NVDA's Exit shows its Exit dialog when `askToExit` is on, its default, and exits only from that dialog (`gui/__init__.py` 331 to 340); Verbatim's Exit cancels speech, plays the exit sound and exits, as the old app's did. NVDA's Exit dialog and `askToExit` are the product phase's items (`product.md` 464 and 467). The build adds the entry to `docs/parity/system.md` as pending, with NVDA's behaviour beside Verbatim's.
- The menu holds Exit alone; its other items are the product phase's.
- A replacement plays no exit sound (approved, system.md 12).

## 7. Changes by crate and file

`crates/verbatim-core-rewrite`:

- `src/machinery/reducer.rs`: `Input::Quit(Leaving)`; `Leaving`; `Farewell`; `Effect::ShowMenu`, `Effect::Exit(Farewell)`; `Lifetime`, `quit`, `quitting` and `exit_rule` moved here from `harness.rs`, with `Quitting(Leaving)`; the step's match takes `Input::Quit`.
- `src/machinery/harness.rs`: `ControlInput::Quit` and the moved items removed.
- `src/machinery/cx.rs`: `Cx::show_menu`.
- `src/machinery/acts.rs`: `ShowMenu` and `Exit(_)` make no act on Windows outside Verbatim's processes (a popped menu is Verbatim's own window).
- `src/features/gui.rs` (new) and `src/features.rs`: the command, as section 4.4.
- `src/lib.rs`: re-exports of `Leaving`, `Farewell`, `features::gui::SHOW_GUI`.
- Tests: `src/tests/control.rs` (the quit tests use `Input::Quit`), `src/tests.rs`, `src/tests/requests.rs`, `src/tests/cx.rs` (effect names), `src/tests/commands.rs`, and the new tests of section 10.

`crates/verbatim-core-shell`:

- `src/main.rs`: the main thread's new order (section 4.3), `menu()`, the wait on `core_exit::inbox()`, the Core thread's closure handling `run_core`'s ends and a panic, the GUI's ends.
- `src/core_exit.rs`: `inbox()` over `INBOX.wait()`; `restart(Lost)`.
- `src/lib.rs`: `Lost` carried by `Released`; `Ended::GuiLoopEnded`.
- `src/shell.rs`: `Start` gains the `MenuHandle`; the start sound played before the first step; `Item::Quit`; `Ended::GuiLoopEnded`'s log line and end; the quit sources mapped to `Leaving`; `Attached` holds the `MenuHandle`; `Devices` gains `play`, `farewell`, `show_menu`, `end_menu`, and `speak` takes `&mut self`; `apply` takes `ShowMenu` and `Exit(farewell)`; `exit` as section 4.2, with `EXIT_LIMIT`.
- `src/speech.rs`: `Speech::play(earcon)` and `Speech::farewell(until)`, over `play_earcon` and `play_earcon_heard`; `apply` takes `&mut self`.
- `src/control.rs`: `Control::OpenMenu(Responder)` and its answer.
- `src/keys.rs`: the menu gesture from `SHOW_GUI`.
- `src/tests.rs`, `src/control_tests.rs`: the quit sources, `OpenMenu` with `Detached`.
- `Cargo.toml`: depends on `verbatim-gui`; `cargo hakari generate` and `cargo hakari manage-deps` run after.

`crates/verbatim-gui`:

- `src/lib.rs`: `menu()`, `MenuHandle`, `MenuLoop`, `Placement`, `Posted`, `Ending`, `Ended`, `LoopEnd`; `GuiCore` with `Menu::{Full(Pages), ExitOnly}`; `Pages` with the moved fields and page callbacks; the wake at ready; `menu_chosen` by menu, `exit_chosen` taking the menu's `Kind`, `Act::post_quit`; `GuiCommand::ShowMenu(Placement)`; `shut_down` dropping the ending token; `run_gui` builds `Menu::Full` and its two channels.
- `src/bridge.rs`: `Pages` as a second opaque Rust type; the page callbacks moved to it; `ShellText` carries the item list; `open_settings_dialog` and the list dialog take `&Pages`.
- `cpp/gui.cpp`, `cpp/gui.h`: `BuildMenu` from the item list; `ready` called before `wake_event_loop()`; `pop_menu(Placement)` in place of `centre_frame` and `popup_menu`; both tray buttons bound to `tray_clicked`, and `TrayIcon::CreatePopupMenu` removed; the settings and list dialogs hold the `Pages` reference and call it; `SetIcon`'s result returned to Rust and logged.
- `src/lifecycle.rs`: unchanged.

`crates/verbatim-control`:

- `src/plane.rs`: `Forwarded::OpenMenu(Responder)`; `NO_MENU` removed.
- `src/plane/tests.rs`: the `NO_MENU` row becomes a forwarded request's test.

`crates/verbatim-scenario-replay`:

- `src/lib.rs`: `Effect::Exit(_)` as `Exit` today; `Effect::ShowMenu` stops the replay as `Press` does, since no recording holds a menu yet.

legacy:old/verbatim-app:

- `src/main.rs`: `GuiCommand::ShowMenu(Placement::CentreOfDesktop)` for its Verbatim+V (1684 to 1689) and `ShowMenu(Placement::Pointer)` for its `OpenMenu` (2435 to 2442).

`crates/verbatim-guardian`:

- `tests/guardian.rs`: the process tests of section 10.

Scenario files (new), under `crates/verbatim-core-rewrite/src/features/gui/scenarios/` (planned): `verbatim_menu_exit.scenario` and `quit_with_the_verbatim_menu_open.scenario` (section 10).

Documents:

- `books/dev/src/reference/crates/verbatim-gui.md`: `menu()` and its types, the two menus, `Pages`.
- `books/dev/src/reference/crates/verbatim-core-shell.md`: the main thread's order, the GUI, the exit's steps and bounds, `OpenMenu`.
- `books/dev/src/reference/crates/verbatim-core-rewrite.md`: `Input::Quit`, the new effects, the `gui` feature.
- `books/dev/src/reference/crates/verbatim-control.md`: `OpenMenu` answered by the rewrite.
- `books/dev/src/reference/test-coverage.md`: the rows "Show menu (Verbatim+V)", "Startup announcement", "Starting and exiting", "Quitting with the Verbatim menu open", "The rewrite's Core under the guardian".
- `docs/parity/system.md`: the pending Exit difference (section 6).
- `docs/roadmap/skeleton.md`: both items ticked with the build's commits.

## 8. Tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| Core is quitting, and how it leaves (`Lifetime::Quitting(Leaving)`) | Core's reducer | the step of `Input::Quit` | the exit rule; `quitting`, which runs no child |
| What is played at start | Core's shell, once, before the first step; the theme renders it | Core's shell's start | the speech pipeline |
| What is played at exit | Core's reducer, as `Exit(Farewell)`; the theme renders it | the exit rule | Core's shell's `exit` |
| The exit sound has been heard | today's pipeline's waiters, through one `EarconHeard` | the speech queue thread, at the sound's or its words' end | Core's thread in `exit`, once |
| The menu is up, the GUI is shutting down | the GUI's `Lifecycle` (unchanged) | the GUI thread | the GUI thread |
| Which menu the GUI shows | `GuiCore.menu`, set once at its start | `menu()` or `run_gui` | the C++ menu builder, `menu_chosen` |
| The GUI has ended its tray icon and loops | the `Ending` token's drop | the GUI thread, in `shut_down` | Core's thread in `exit`, once |
| Where the GUI posts a quit | `core_exit`'s `INBOX`, set once by `connect`, of which the quit closure holds a clone | `run_core`, through `connect` | the panic path; the main thread through `inbox()`, once |
| Where a menu pops | the `Placement` of each `show` | Core's shell (`CentreOfDesktop` for Verbatim+V, `Pointer` for `OpenMenu`); the GUI for tray clicks | the GUI thread's `pop_menu` |
| The menu's gesture | `features::gui::SHOW_GUI` | none | the command; the hook's table (`keys.rs`), whose own constant is removed |

No fact is held twice: a grep for `kb:verbatim+v` across the rewrite's crates after the build finds only `features/gui.rs` (the old app's and scenario replay's copies belong to code being deleted and to the replay's NVDA-shaped keys, `crates/verbatim-scenario-replay/src/keys.rs` 38, which its own roadmap item changes, `skeleton.md` 81).

### Decisions made outside Core's running job

| Decision | Made by | Facts it depends on | Does it see them, in order |
|---|---|---|---|
| Whether a menu request pops a menu | the GUI thread | the lifecycle's stage | yes, its own |
| Whether Exit quits or is refused | the GUI thread | the lifecycle's box count | yes, its own |
| `OpenMenu`'s answer | Core's shell | whether the GUI's channel took the post | yes, the send's result |
| Whether the GUI's loop ended as asked | the GUI, returned to the main thread | the lifecycle's `ShuttingDown` at the loop's end | yes, its own |
| When the exit's waits end | Core's thread | the heard answer, the ending token, the one deadline | yes, each its own answer |
| Swallowing Verbatim+V | the hook | the gesture table | unchanged |

### Mechanisms added for speed

None.

### States: invalid values each new type can hold

| Type | Invalid values | Why the type cannot remove them |
|---|---|---|
| `Leaving`, `Farewell`, `Lifetime`, `LoopEnd`, `Posted`, `Ended`, `Placement`, `Lost` | none | |
| `GuiCore.menu` with `MenuChoice` | `ExitOnly` with `MenuChoice::Settings`, and unknown values | `MenuChoice` is a `cxx` shared enum, which can carry any value across the boundary; both arms are defect logs |
| `ExitOnly` with `Exit::Blocked` | Exit refused under a box in a GUI that shows none | the lifecycle's box count is shared by both menus; a defect log |

### Order

| Rule | What keeps it |
|---|---|
| The start sound before anything else Core plays or says | Core's shell plays it before its first step; statement order; the process test reads `sound: start` first |
| The hook stopped before any quit is stepped | Core's shell's take, for all four sources; unit tests |
| Speech cancelled before the exit sound | the exit rule's order; unit test |
| Nothing applied after `Exit` | `CoreShell::exit` returns `!`; compile-time |
| `exiting` set before any of the exit's waits | the statement order of `exit`; the guardian process test under `--judge-steps` quits with code 0 |
| The GUI asked to end before the sound's wait, and waited for after it, both until one deadline | the statement order of `exit` |
| The log's drain after the plane's finish, as the last thing before the end | the statement order of `exit`; `log::finish` takes the `Quit` only `recorder::quit()` makes (recording.md 8.2) |
| The plane finished after the exit sound | the statement order of `exit`; the process test reads `sound: exit` last |
| A command posted before the GUI runs is taken | `menu()` makes both ends before Core's thread starts (typestate); the wake at ready; `an_end_posted_before_the_gui_runs_ends_it_as_asked` (section 10) |
| A quit while wxWidgets starts: Core's exit posts `end` before the GUI's main loop exists, or while `OnInit` runs | `ready` only wakes the loop, so the drain, and with it `shut_down`, runs from the main loop, never inside `OnInit`, where `shut_down` would abort (`gui.cpp` 1717 to 1731); an `end` posted before the wake window is set waits in the channel for ready's wake; `an_end_posted_before_the_gui_runs_ends_it_as_asked` (section 10) |
| The quit closure exists only once Core's inbox does | `MenuLoop::run` takes the closure by value, made from what `core_exit::inbox()` returns |
| `OpenMenu` answered once | `Responder` consumed by its answer; its drop answers abandoned |

### Threads

| Resource | May use it | May block on it | Drops it |
|---|---|---|---|
| The hidden frame, tray icon, menus, `GuiCore`, `Pages` | the main thread only | the main thread, in wxWidgets' loops | the main thread |
| `MenuHandle` | Core's thread | none: a channel send and `PostMessageW` | Core's thread, at the process's end |
| `Ending` | Core's thread | Core's thread, in `exit`, until the exit's deadline | Core's thread |
| `EarconHeard` | Core's thread; answered by the speech queue thread | Core's thread, in `exit`, until the exit's deadline, 2 seconds after it began | Core's thread |
| The quit closure (a clone of Core's inbox) | the GUI thread | none: a post | the GUI thread, at the loop's end |
| `core_exit`'s `INBOX` | Core's thread sets it; the main thread and the panic path read it | the main thread, once, in `inbox()`, before it runs the GUI | never: a static |
| The pointer's position | the GUI thread, for `CentreOfDesktop` | none | |
| The tray icon's shell calls | the main thread, inside wxWidgets | wxWidgets' | the main thread |

No COM object is added. wxWidgets initializes OLE on the main thread, as in the old app.

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| `MenuHandle` | `Attached`, in Core's shell | the process's end |
| `MenuLoop`, `GuiCore`, `Pages` | the main thread's stack | the loop's end |
| The tray icon | the GUI | `shut_down`'s `RemoveIcon`, or `OnExit`; after a crash the icon stays until the taskbar next redraws it, as for any program that dies |
| The ending token | the shutdown message, then `GuiCore` | the end of `shut_down` |
| The quit closure | `GuiCore` | the loop's end |
| `EarconHeard` | `exit`'s frame | the process's end |

### Failures

| Failure | Input or variant | What follows |
|---|---|---|
| wxWidgets cannot start | `MenuLoop::run`'s `Err(GuiError)` | reported; `CoreEnd::StartFailed`, no restart (containment 1.4) |
| The tray icon cannot be added, as with no taskbar | `SetIcon`'s `false`, returned and logged | a warning; the menu still opens by Verbatim+V |
| A post to a GUI whose loop has returned | `Posted::Ended` | `OpenMenu` answered with the error; `Effect::ShowMenu` logged |
| The exit sound not heard within 2 seconds (a stalled device, a lane refusing it) | `Heard::NotHeard` | a warning; the exit goes on, as the old app's |
| The theme gives words for the exit sound | the words are spoken through the same `EarconHeard` | the wait covers them |
| The GUI not ended by the exit's deadline | `Ended::TimedOut` | a warning; the process ends; the tray icon may stay until the taskbar redraws |
| The GUI's loop ends unasked | `LoopEnd::Unasked`, then `Ended::GuiLoopEnded` | a defect with its own line; Core's restart path (section 4.6) |
| Core's thread fails to start before connecting its inbox | `INBOX` never set | Core's thread's closure ends the process with its code, which ends the main thread's wait |
| A panic on Core's thread before its loop | `catch_unwind` in the thread's closure | `CoreEnd::Panicked`, as `main`'s join gives today |
| `exiting` cannot be set | as built | a defect log, as built |

### Test tools

| Tool | Sequences it can produce that reality cannot | Real sequences it cannot produce |
|---|---|---|
| Core's rig (`verbatim-core-rewrite` tests) | none for these inputs: a quit and Verbatim+V can arrive at any point of a run | the time the exit sound takes; the GUI |
| Core's shell's tests with `Detached` | an exit sound heard at once; a menu that refuses every post | a real sound, a real menu |
| The GUI's unit tests of `exit_chosen` with a recording `Act` | none: the lifecycle's answer and the menu's kind are its inputs | the C++ menu, its nested loop |
| The guardian's process tests | none: the real Core, the real GUI, today's pipeline on silent test audio, which plays in real time | a popped menu (none is popped, since a pop injects input and takes the foreground, `GuiCore::pre_popup` in `crates/verbatim-gui/src/gui_core.rs`, `foreground.rs` 59 to 117); a key typed in the menu; any focus speech; Exit chosen in the menu |
| The scenario files | none | none for these sequences, once they run against the rewrite |

## 9. Decisions waiting for Dickson

- **The menu's Exit quits at once**, without NVDA's Exit dialog: the pending parity entry of section 6, with NVDA's behaviour beside Verbatim's.

## 10. Tests

Chosen from the rewrite's three kinds (`docs/design/rewrite/design.md`, "Three kinds of test"): unit tests for the reducer's and the GUI's logic, the guardian's process tests for the real start and exit, and scenario files for the whole product. No recording is written by hand. Each check is shown failing once on a broken case before it is trusted (CLAUDE.md, step 5).

Unit, `crates/verbatim-core-rewrite`:

- `a_quit_cuts_speech_then_exits_with_the_exit_sound`: `Input::Quit(Leaving::Quit)` closes each child's pipe, then `StopAllSpeech`, then `Exit(ExitSound)`, last.
- `a_replacement_exits_with_no_sound`: `Input::Quit(Leaving::Replaced)` ends with `Exit(Silent)` and no `StopAllSpeech`.
- The built quit tests (`tests/control.rs` 279 to 334) moved to `Input::Quit`, a second quit still doing nothing.
- `verbatim_v_runs_show_gui_and_shows_the_menu` (`tests/commands.rs`): `kb:verbatim+v` resolves to the `gui` job, whose run gives `ShowMenu`; under input help it is described, not run.
- `acts.rs`'s exhaustive match covers the new effects.

Unit, `crates/verbatim-core-shell`:

- Each quit source stops the hook and steps its `Leaving`: `Stop::Quit`, `Stop::Replaced`, `Control::Quit`, `Item::Quit`.
- `OpenMenu` is answered `Ok` once with devices whose menu takes the post, and with the ended error once with `Detached`.
- `a_lost_gui_loop_ends_core_with_its_own_reason`: `Item::ReleaseHeldKeys` carrying `Lost::GuiLoopEnded` ends the serve loop with `Ended::GuiLoopEnded`, and its log line is the GUI's, not a panic's.

Unit, `crates/verbatim-gui`, in the style of the existing tests of `exit_chosen` with a recording `Act` (`tests.rs`):

- `exit_under_the_exit_only_menu_posts_the_quit`: `Exit::Quit` under `Kind::ExitOnly` calls `post_quit` once and raises no `GuiEvent`.
- `a_blocked_exit_under_the_exit_only_menu_is_a_defect`: `Exit::Blocked` under `Kind::ExitOnly` posts no quit and logs a defect.
- `exit_under_the_full_menu_raises_quit_requested`: the old app's behaviour, unchanged.
- The menu's item list: the exit-only list is Exit alone; the full list is Settings, then Exit with a separator before it.
- `MenuHandle` after its loop's receiver is gone: `show` is `Ended`, `end` is `Gone` at once.
- The lifecycle's tests, unchanged.

GUI, `crates/verbatim-gui/tests/early_end.rs` (planned), a test binary of its own, since wxWidgets runs once per process:

- `an_end_posted_before_the_gui_runs_ends_it_as_asked`: `menu()`, then `end()`, then `MenuLoop::run` on the test's thread returns `LoopEnd::Asked` and the `Ending` is `Gone`; the process is not aborted. Shown failing first with the drain inside `ready`, where it aborts.

Process, `crates/verbatim-guardian/tests/guardian.rs` (each starts the real guardian and Core, with silent test audio, and subscribes to speech through the control pipe). None pops the menu, since a pop injects input and takes the foreground (`GuiCore::pre_popup` in `crates/verbatim-gui/src/gui_core.rs`, `crates/verbatim-gui/src/foreground.rs` 59 to 117):

- `a_core_plays_the_start_sound_first_and_the_exit_sound_last`: the first speech frame is `sound: start`; after `Quit`, the last is `sound: exit`, and the guardian exits with 0. With `--judge-steps`, so the exit's waits are shown not to be judged a hang.
- `a_restarted_core_plays_the_start_sound_again`: after Core is ended from outside, the new Core's first frame is `sound: start`.
- `a_replaced_core_plays_no_exit_sound`: a second launch replaces the first; the first Core's frames end with no `sound: exit`.
- `a_quit_ends_core_and_its_gui`: `Quit`, sent once Core's start sound is heard, ends Core with 0 within the exiting limit, its GUI ended by the exit, and the guardian exits with 0. A GUI that did not end would leave Core's exit at its deadline's warning, which the test reads as a failure.

`OpenMenu`'s `Ok` under the real GUI is not a process test, since its post pops the menu: the plane's forwarding is tested in `plane/tests.rs`, its answers in Core's shell's unit tests (`Taken` with a test `Devices` that takes posts, `Ended` with `Detached`), and the real pop in the scenario files.

wxWidgets starts on GitHub's Windows runners already: the end-to-end job runs on `windows-latest` with the old app's GUI (`.github/workflows/ci.yml` 299 to 302).

Scenario files, `crates/verbatim-core-rewrite/src/features/gui/scenarios/` (planned), with `reference none`, since the menu is Verbatim's own: they use the planned verbs `start body`, `start-reader`, `quit-reader`, `until exit` and `check exit-code` (scenarios.md), added with their agent requests when these files first run, which is when scenario files run against the rewrite with live focus's build (`skeleton.md` 74). The scenario parser refuses a verb it does not know and every file it parses runs as an end-to-end test against the old app, so the files are added by live focus's build with their verbs ([live focus](live-focus.md), section 8.3), not by this one.

- `verbatim_menu_exit.scenario`: the reader starts, and its start sound comes first; Verbatim+V opens the menu, `until focus Exit`, after Down Arrow; Enter, `until exit`; `check exit-code 0`; the snapshot's last speech is `sound: exit`.
- `quit_with_the_verbatim_menu_open.scenario`: Verbatim+V opens the menu; `quit-reader`, `until exit`; `check exit-code 0`. This is where a quit with the menu open is tested.

## 11. Limits

- Before live focus, Verbatim+V and the tray icon open the menu silently, and the menu's items are not spoken until live focus reads Verbatim's own process.
- A crash leaves the tray icon until the taskbar redraws it; the next Core adds its own.
- The rewrite's settings are not saved at exit, as built, until the settings owner's design is built.
- At a confirmed end of the session the guardian exits and the generation is killed, so no exit sound plays, where NVDA plays it (`core.py` 662 to 676); that is the guardian's design (section 3.5), unchanged here.

## 12. Size

- NVDA's lines for the behaviour: about 105 (`core.py` 737 to 741, 1138 to 1145 and 662 to 676; `globalCommands.py` 2630 to 2637; `gui/__init__.py` 170 to 207, 331 to 340, 743 to 753, 763 to 775 and 939 to 940).
- The old code's: about 120 for the sounds (`verbatim-app/src/main.rs` 476 to 479, 520 to 590, 1371 to 1378 and 1666 to 1675; `verbatim-core/src/shell.rs` 134 to 151) and about 340 for the tray and menu (`verbatim-gui/src/lib.rs`'s menu, tray, popup and shutdown methods, the lifecycle's menu and exit rules, `gui.cpp`'s menu, tray, loop and shutdown, the old app's glue).
- This build: about 555 production lines added or changed (Core about 80, Core's shell about 200, the GUI about 265 with its C++, the control plane, the replay and the old app about 10), about 400 lines of the GUI's page callbacks moved unchanged into `Pages`, and about 335 test lines. About 5 times NVDA's, over the 2-times target. Where it goes: the GUI crate serves two menus until the old app is deleted (about 150 of the 265), the two placements, and the exit's two waits under one deadline with their typed answers. When the old app is deleted, `Pages`, `Menu::Full` and `run_gui`'s second channel go with it.

## 13. Decisions made here (Claude, 2026-12-10)

- The start sound is played by Core's shell before its first step, as the speech reducer's design places it, not as a reducer effect.
- `Input::Quit(Leaving)` replaces `ControlInput::Quit`, and the quit's records move to `machinery/reducer.rs`.
- Core's thread waits at exit for the exit sound and the GUI's end, after setting `exiting`, as it already waits for the plane's finish (`CoreShell::exit` in `shell/children.rs`; speech-reducer.md 140), rather than a reducer state awaiting the sound with a timer, which would add a waiting state and gain nothing heard.
- The exit's order and bound: `exiting`, one 2-second deadline, the GUI asked to end, the exit sound and then the GUI's end each waited for until that deadline, the plane within its 1 second, then the log's drain once logging and recording land.
- The guardian's `stop_quit` plays the exit sound, as NVDA's end of the session by Restart Manager does.
- `verbatim_gui::menu()` with a handle made before the GUI runs, and a wake at ready so that the first drain runs from the main loop, in place of a "not up" answer.
- Verbatim+V moves the pointer to the desktop's centre and pops there; tray clicks, either button, and `OpenMenu` pop at the pointer, as NVDA does, in both GUIs.
- The settings pages split into `Pages` with a second channel, and the menu's items given as a list; `Pages` and the channel go with the old app.
- The main thread waits once for Core's inbox, through the `INBOX` that `core_exit::connect` already sets, before running the GUI.
- Verbatim+V is a Core command in `features/gui.rs` until the extensions phase places global commands.
- `OpenMenu` is taken by Core's shell between turns, without the reducer, as a tray click.
- The GUI's loop ending unasked takes Core's restart path with its own reason, `Ended::GuiLoopEnded`.
- No process test pops the menu; a quit with the menu open is the scenario file's.
- The scenario files use `reference none` and run once live focus makes scenario files run against the rewrite.
