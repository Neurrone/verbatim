# Logging and support tools

User-facing logging, the log viewer and its commands, the speech viewer, and the support tools beside them.

Rules: NVDA's behaviour in [logging](../nvda/logging.md); [the security model](../design/security-model.md), L3.

Designs: [logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md) for the levels, the categories, the line and each launch's log files; to be written, the in-memory ring, and the tracing spans and panic dumps brought into one log.

## The work

### Own work

- [x] User-facing log levels, `settings.toml`'s `log_level`, and categories, one typed call each ([verbatim-log](../../books/dev/src/reference/crates/verbatim-log.md)).
- [x] Logging to a file: each launch's folder, with standard error and panic lines in `verbatim.log`.
- [ ] Settings that switch categories on, and one log for tracing and panic dumps.
- [ ] The log viewer readable with Verbatim at every level and category.
- [ ] Commands to open the log viewer, report the most recent error and cycle the log level at run time.
- [ ] The in-memory log ring and a minimal log viewer window, built during the extension host piece so that module failures and rule provenance can be read; the Verbatim+F1 focus report is `navigatorObject_devInfo` below.
- [ ] The installer carries the recorder, so a user can record what an application raises while Verbatim runs.
- [ ] No content in logs at default levels ([security model](../design/security-model.md), L3), tested by scanning a full suite run's logs for planted text. Built: every scenario fails on its own random document text at the default level; a full suite run has not been scanned.

### Logging, the log viewer and support tools

- [ ] **`navigatorObject_devInfo`**: Logs information about the current navigator object which is useful to developers and activates the log viewer so the information can be examined. `nvda/source/globalCommands.py:3278`.
- [ ] **`log_markStartThenCopy`**: Mark the current end of the log as the start of the fragment to be copied to clipboard by pressing again. `nvda/source/globalCommands.py:3304`.
- [ ] **`openUserConfigurationDirectory`**: Opens NVDA configuration directory for the current user. `nvda/source/globalCommands.py:3334`.
- [ ] **Setting `general.loggingLevel`**: default string(default="INFO"). `nvda/source/config/configSpec.py:29`. Legacy: tracing and the flight recorder only. Generated.
- [ ] **Setting `debugLog.hwIo`**: default boolean(default=false). `nvda/source/config/configSpec.py:336`. Generated.
- [ ] **Setting `debugLog.MSAA`**: default boolean(default=false). `nvda/source/config/configSpec.py:337`. Generated.
- [ ] **Setting `debugLog.UIA`**: default boolean(default=false). `nvda/source/config/configSpec.py:338`. Generated.
- [ ] **Setting `debugLog.audioDucking`**: default boolean(default=false). `nvda/source/config/configSpec.py:339`. Generated.
- [ ] **Setting `debugLog.timeSinceInput`**: default boolean(default=false). `nvda/source/config/configSpec.py:342`. Generated.
- [ ] **Setting `debugLog.speech`**: default boolean(default=false). `nvda/source/config/configSpec.py:344`. Generated.
- [ ] **Setting `debugLog.speechManager`**: default boolean(default=false). `nvda/source/config/configSpec.py:345`. Generated.
- [ ] **Setting `debugLog.synthDriver`**: default boolean(default=false). `nvda/source/config/configSpec.py:346`. Generated.
- [ ] **Setting `debugLog.nvwave`**: default boolean(default=false). `nvda/source/config/configSpec.py:347`. Generated.
- [ ] **Setting `debugLog.annotations`**: default boolean(default=false). `nvda/source/config/configSpec.py:348`. Generated.
- [ ] **Setting `debugLog.events`**: default boolean(default=false). `nvda/source/config/configSpec.py:349`. Generated.
- [ ] **Setting `debugLog.bdDetect`**: default boolean(default=False). `nvda/source/config/configSpec.py:353`. Generated.
- [ ] **Setting `featureFlag.playErrorSound`**: default integer(0, 2, default=0). `nvda/source/config/configSpec.py:372`. Generated.
- [ ] **Dialog `LogViewer`** `nvda/source/gui/logViewer.py:19`.
- [ ] **Menu item "View log"** `nvda/source/gui/__init__.py:679`.
- [ ] **Menu item "Refresh F5"** `nvda/source/gui/logViewer.py:51`.
- [ ] **Menu item "Save as Ctrl+S"** `nvda/source/gui/logViewer.py:54`.
- [ ] **Menu item "Exit"** `nvda/source/gui/logViewer.py:58`.
- [ ] **Menu item "Log"** `nvda/source/gui/logViewer.py:61`.

### Speech viewer

- [ ] **`toggleSpeechViewer`**: Toggles the NVDA Speech viewer, a floating window that allows you to view all the text that NVDA is currently speaking. `nvda/source/globalCommands.py:3786`.
- [ ] **Setting `speechViewer.showSpeechViewerAtStartup`**: default boolean(default=false). `nvda/source/config/configSpec.py:168`. Generated.
- [ ] **Setting `speechViewer.autoPositionWindow`**: default boolean(default=True). `nvda/source/config/configSpec.py:169`. Generated.
- [ ] **Setting `speechViewer.x`**: default integer(). `nvda/source/config/configSpec.py:173`. Generated.
- [ ] **Setting `speechViewer.y`**: default integer(). `nvda/source/config/configSpec.py:174`. Generated.
- [ ] **Setting `speechViewer.width`**: default integer(). `nvda/source/config/configSpec.py:175`. Generated.
- [ ] **Setting `speechViewer.height`**: default integer(). `nvda/source/config/configSpec.py:176`. Generated.
- [ ] **Setting `speechViewer.displays`**: default string_list(). `nvda/source/config/configSpec.py:177`. Generated.
- [ ] **Dialog `SpeechViewerFrame`** `nvda/source/speechViewer.py:21`.
- [ ] **Menu item "Speech viewer"** `nvda/source/gui/__init__.py:682`.

### The old product's features

- [ ] Re-add: The trace, as designed (`docs/roadmap/skeleton.md`): every reducer's always-on input ring, dumped on request (`DumpRecorder`) or after a death in the recording's format and replayed by the recording's replay, replacing the old flight recorder and `cargo xtask replay`; its commit stamp; and an outpost attached by hand to a running application (`--attach <pid>`). The old product's tests from `legacy` where a test of the port does not already cover them: `legacy:old/verbatim-app/src/flight_dump.rs`, `legacy:old/verbatim-core/src/dump.rs`, `legacy:old/verbatim-core/src/flight_recorder.rs`, `legacy:old/verbatim-core/src/recorder.rs`.

## Exit

- A user reproduces a bug, opens the log viewer and reads what happened without developer tooling.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Parity: 0 of 33 NVDA items in scope done.

Out of scope: 0 rows.
