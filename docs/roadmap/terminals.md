# Terminals

Terminal reading rebuilt on NVDA's loop in Core, with Verbatim's own terminal features, on the console host and Windows Terminal.

Rules: [the terminal rebuild study](../design/terminal-rebuild.md), [the terminal model](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/terminal-model.md) and [the terminals parity entry](../parity/terminals.md).

Designs: the rebuild on NVDA's loop, with its state table, one adversarial review and Dickson's approval. It decides the `owed` field's shape (Claude's), how the monitor learns that one Windows Terminal tab has ended, and how what an outpost sends Core about a terminal's text is kept small in the run recording.

Ruled: skip counts, memory across focus changes, and a read out when a key is pressed or the focus moves ([the terminal rebuild](../design/terminal-rebuild.md), "Rulings so far" and "The questions, as ruled").

Kept possible: a program inside a terminal that sends its own controls and takes the terminal's place while it speaks ([the guide](other-platforms.md#a-program-inside-a-terminal)). It is built with [the sources of trees](extension-scope.md#nonstandard-sources-of-accessibility-trees).

Waiting for Dickson:

- Reading only the last two screens, which the design assumes ("Who does what").
- Whether a key's ownership of output rests on firmer evidence than its time window ([the evidence](../../experiments/a-redraw-in-a-keys-window-is-spoken-as-its-answer/readme.md)); and Windows Terminal's typed "." shown 472 ms late and spoken "." rather than echoed "dot" (Claude, 2026-11-04, pending Dickson's acceptance).

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [terminals](../parity/terminals.md), shown to him with what each reader says (Dickson, 2026-12-27).

### NVDA's terminals

- [ ] Class `EnhancedLegacyWinConsole`: a legacy console with enhanced typed character support. `nvda/source/NVDAObjects/IAccessible/winConsole.py:15`. Typed characters are said at once and not held for the text to change, since a legacy console tells of new text late; without this, typing is echoed late (`nvda/source/NVDAObjects/IAccessible/winConsole.py:23`).
- [ ] Class `LegacyWinConsole`: a legacy console read without UI Automation. `nvda/source/NVDAObjects/IAccessible/winConsole.py:26`.
- [ ] Class `ConsoleUIATextInfo`: the console host's text, with its range quirks. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:39`. Legacy: "Console windows".
- [ ] Class `ConsoleUIATextInfoWorkaroundEndInclusive`: the older console host's end-inclusive ranges. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:130`. Legacy: "Console windows".
- [x] Class `consoleUIAWindow`: the console window around the console's text. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:356`. Legacy: "Console windows".
- [ ] Class `WinConsoleUIA`: a console read through UI Automation. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:361`. Legacy: "Console windows". With it ships the rule `console-text-is-a-terminal`.
- [ ] Class `_WinTerminalUIATextInfo`: Windows Terminal's text. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:450`. Legacy: "Review cursor in terminals".
- [ ] Class `_DiffBasedWinTerminalUIA`: Windows Terminal read by comparing its text. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:463`. Legacy: "New output and floods".
- [ ] Class `_NotificationsBasedWinTerminalUIA`: Windows Terminal read from its notifications. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:479`.
- [ ] Class `WinConsole`: a legacy console window. `nvda/source/NVDAObjects/window/winConsole.py:16`.
- [ ] `toggleReportDynamicContentChanges`: Toggles on and off the reporting of dynamic content changes, such as new text in dos console windows. `nvda/source/globalCommands.py:3374`. Legacy: "Report new output".
- [ ] `Terminal.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/behaviors.py:519`. Legacy: "Focus announcement".
- [ ] `Terminal.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/behaviors.py:523`.
- [ ] `LiveText.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:420`. Legacy: "New output and floods".
- [ ] `Terminal.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:532`. Legacy: "New output and floods".
- [ ] `EnhancedTermTypedCharSupport.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/behaviors.py:572`. Legacy: "Typed character echo".
- [ ] `EnhancedTermTypedCharSupport.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:591`. Legacy: "New output and floods".
- [ ] `EnhancedTermTypedCharSupport.flush_queuedChars`: Enter, Tab, Control+C, Control+D and Control+Pause in a terminal: the typed characters held back and the typed word are thrown away unspoken, then the key goes on. `nvda/source/NVDAObjects/behaviors.py:605`. Legacy: "Typing in terminals".
- [ ] `WinConsoleUIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:431`. Legacy: "UIA notifications".
- [ ] `_DiffBasedWinTerminalUIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:474`. Legacy: "UIA notifications".
- [ ] `_NotificationsBasedWinTerminalUIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:494`. Legacy: "UIA notifications".
- [ ] `WinConsole.event_becomeNavigatorObject`: runs when the object becomes the navigator. `nvda/source/NVDAObjects/window/winConsole.py:48`.
- [ ] `WinConsole.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/window/winConsole.py:59`. Legacy: "Focus announcement".
- [ ] `WinConsole.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/window/winConsole.py:66`.
- [ ] `WinConsole.event_nameChange`: speaks a changed name. `nvda/source/NVDAObjects/window/winConsole.py:71`. Legacy: "Focus announcement".
- [ ] `WinConsole.caret_backspaceCharacter`: Backspace: speaks the character erased. `nvda/source/NVDAObjects/window/winConsole.py:77`. Legacy: "Backspace and Delete".
- [ ] `WinConsole.close`: Alt+F4 in a console window: closes it. The key ends every process attached to the console, so NVDA detaches from it, sends the key and attaches again 200 ms later if the focus is still there; without this, the key can end the reader too. `nvda/source/NVDAObjects/window/winConsole.py:84`. Legacy: "Console windows".
- [ ] `WinConsole.flush_queuedChars`: Enter, Tab, Control+C, Control+D and Control+Pause in a terminal: the key goes on and the typed word is forgotten, so that it is not said later. Nothing is spoken. `nvda/source/NVDAObjects/window/winConsole.py:107`. Legacy: "Typing in terminals".
- [ ] Setting `terminals.speakPasswords`, `boolean(default=false)`. `nvda/source/config/configSpec.py:316`. port: terminal setting. Legacy: "Terminal settings". Generated.
- [ ] Setting `terminals.keyboardSupportInLegacy`, `boolean(default=True)`. `nvda/source/config/configSpec.py:317`. port: terminal setting. Generated.
- [ ] Setting `terminals.diffAlgo`, `option("auto", "dmp", "difflib", default="auto")`. `nvda/source/config/configSpec.py:318`. covered: Verbatim's terminal model (parity/terminals.md). Legacy: "New output and floods". Generated.
- [ ] Setting `terminals.wtStrategy`, `featureFlag(optionsEnum="WindowsTerminalStrategyFlag", behaviorOfDefault="diffing")`. `nvda/source/config/configSpec.py:319`. covered: Verbatim's terminal model (parity/terminals.md). Legacy: "New output and floods". Generated.
- [ ] Class `LiveText`: text watched for changes, new lines spoken (the terminal's loop). `nvda/source/NVDAObjects/behaviors.py:372`. Legacy: "New output and floods".
- [ ] Class `Terminal`: a terminal: live text while focused. `nvda/source/NVDAObjects/behaviors.py:511`. Legacy: "New output and floods".
- [ ] Class `EnhancedTermTypedCharSupport`: terminal typing: characters held and echoed once the terminal shows them. `nvda/source/NVDAObjects/behaviors.py:540`. Legacy: "Typing in terminals".
- [ ] Class `KeyboardHandlerBasedTypedCharSupport`: typed characters taken from the keyboard rather than the application. `nvda/source/NVDAObjects/behaviors.py:622`. Legacy: "Typing in terminals".

### Verbatim's own features

- [ ] Previous and next command in a terminal (Verbatim+Alt+Up, Verbatim+Alt+Down).
- [ ] Report status bar on a terminal's status rows (Verbatim+End).
- [ ] The terminal's own reading features: keys owning the changes they cause, lists and colours (fzf, tig, Microsoft Edit), holding reads while speech waits during a flood, an unfinished word held, volatile rows. Where Verbatim computes the words, they are segmented by `verbatim-text`'s ICU rules (jieba for Chinese) per Dickson's ruling ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"), not by NVDA's Uniscribe or its own rules.

### Verbatim's work

- [ ] Terminal reading in Core's `features/terminal/` on NVDA's loop (`nvda/source/NVDAObjects/behaviors.py:372` to 636, with `diffHandler.py` and `NVDAObjects/UIA/winConsoleUIA.py`): wait for a change, read, compare with the one previous text, queue the inserted lines' speech. Core keeps the one previous text, at most one read out and whether a change was told since it began; the outpost reads at Core's request and keeps nothing; the inserted lines join the event queue with the queue's own fence.
- [ ] The rebuild's structural rules: the reading, the terminal's follow among it, is the terminal monitor's alone ([the state plan](../porting/state.md)), which jobs tell of each focus change, so no second reset path exists; the terminal stores no fence, cut time or spoken flag and asks the queue at its entry's turn; every answer and queue policy names the terminal's case with no catch-all; reading never waits on speech, nor speech on reading.
- [ ] Before the build: a recording confirming the screen ends at the document's end in both terminals, and NVDA captures for every expectation that moves to NVDA's speech.
- [ ] The skip count exact where that is easy and cheap, otherwise an estimate.
- [ ] The comparison of an old and a new screen bounded below quadratic time (U5), with generated invariant tests: it gives back the new screen exactly.
- [ ] The cases each scenario or test pins: a lost read answered by one whole-document read; Enter erasing a grey suggestion not speaking the input line again; Up Arrow then "e" typed before the recalled line is read; Backspace erasing "o", Control+Backspace erasing "tw", and tab completion; a caret ahead of the typing; a trimmed caret line taller than the kept screen; late colours; a review command's history read placed by its start.
- [ ] The console host's say-all repeating one row: a unit that does not contain its point taken as the end of the text, judged by a unit test, a mockapp provider whose expansion clamps, and a console host step from a fresh NVDA capture.
- [ ] A console host write that leaves the cursor in place raises no text change: confirmed on the installed build, then NVDA followed, which has the same gap.
- [ ] An unsettled terminal read with nothing queued behind it is retried, so an empty new console says "blank".
- [ ] Windows Terminal raising no `TextChanged` for a typed character: settled with at most 20 runs and a second, independent UI Automation client listening.
- [ ] A key Windows Terminal takes for itself (Control+Shift+Tab) starts no caret wait that waits on its tab switcher.
- [ ] `conhost_long_lines` hearing "r" after Enter, `conhost_typing` missing a typed "o", and Windows Terminal's launch focus without "window": each cause found ([the known failures](../flaky-tests.md)).
- [ ] The hosted end-to-end failures of `windows_terminal_two_windows` and `windows_terminal_leave_flood` root-caused from GitHub's run logs; `line_key_flood`, which once read a half-written line, repeated on GitHub's runner; the "hellook1" heard in the recorded hand streams explained.
- [ ] A console window read through MSAA: NVDA's legacy console overlay with the terminal role (`nvda/source/NVDAObjects/IAccessible/__init__.py:731`) where Verbatim says "pane". The legacy console stays in scope: conhost is still reachable on Windows 11 (Win+R, `conhost`), and NVDA uses its legacy console when the console's UI Automation level is below formatted or its setting forces it (`nvda/source/UIAHandler/utils.py:337`).
- [ ] The console host's line feed confirmed with a recording: its default output mode turns a bare line feed into a carriage return and line feed.
- [ ] An outpost crash inside UI Automation's saved-event delivery (`ProtobufHelper::GetCacheResponse` reading a null element reference): its kept dump read and the cause found.
- [ ] A stuck flood console is cleaned up when its scenario ends.
- [ ] End-to-end scenarios: cargo's build bar below its output; the landing rule's keys; Control+W, Control+U and Control+K; tab completion; suggestions; a completion list; menu completion; history search; output while typing; pasting; slow echo; a spinner with a message; several progress lines; resizing; a list shown by colour; a checkbox list; a refreshing full-screen script; fzf-like filtering; the review cursor kept through a footer redraw and moved with its text through a scroll; output just after the focus with an interactive shell; the console host's real password prompt; and Pi in both modes. Then real command-line programs that stream at up to 60 frames a second, in each way programs stream, replacing Verbatim's hand-written streaming program `verbatim-stream-test`, and a case no real program produces goes to Dickson, with a footer, a header and a middle status row, speaking the streamed text once, in order, with no word split, whatever the reads' timing.
- [ ] Pi's regular mode in the moving-by-command and status bar scenarios once Pi is installed; an fzf recording once Dickson installs it; Pi resized once a recording can capture a resize; htop dropped.
- [ ] The measurements in [performance](../../books/dev/src/reference/performance.md) for typing, a 20,000-line flood, a Pi stream at its recorded pace, a clock ticking once a second and a full-screen program refreshing rows: processor time, wake-ups, change-to-speech time and memory.
- [ ] The caret wait's figures in the console host and Windows Terminal, as Notepad's ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md), "The measurements").
- [ ] [The terminals parity entry](../parity/terminals.md) and the terminal model's explanation brought in line.

- [ ] A review command in a terminal whose whole history is too large for one answer. The old product's Review top then said nothing. What it says is decided with NVDA's speech beside it.
- [ ] A reviewed line stays on its text as new output is written below it, in both terminals; once the history is full, staying on the same row is acceptable.
- [ ] The typed word is forgotten when a terminal shows new lines of output (`nvda/source/NVDAObjects/behaviors.py:568`).
- [ ] The console's caret events follow NVDA's ([text](../parity/text.md), "The system caret beside other caret events").
- [ ] The terminal simulator's missing tests: its oracle finding `OutOfOrder`, `Misquoted` and `Padded`.

### Moved from the skeleton

- [ ] The old product's terminal reading in `verbatim-text` (`terminal_rows`, `terminal_reading` and their tests, about 10,000 lines) deleted once the rebuild above is done; until then it is the reference for the features kept. `crates/deterministic/verbatim-text/src/lib.rs` is brought in line.
- [ ] The terminal monitor record.
- [ ] `verbatim-term-sim` and `record-terminal-streams` kept until recordings cover them, their guide rewritten.
- [ ] Terminal alignment in less than quadratic time.

### The old product's features

- [ ] Re-add: Terminals as the old product had them: new output with the flood policy (lines spoken in full, last lines, a cut line), typing echo waiting for the terminal, Control, Shift and line keys while output plays, command marks (Verbatim+Alt+Up and Down), the review cursor over the rows, full-screen programs, long and growing lines, progress lines, marker lists, pagers, the status bar, windows and tabs, reading past the history, report new output (Verbatim+5), clearing keys, a console window's typed text read with the console's own keyboard thread, as its event named it, in the hook's view (NVDA issue 10113), and the conformance corpus with its `cargo xtask` commands, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `windows_terminal_commands`, `conhost_commands`, `windows_terminal_flood`, `conhost_flood`, `windows_terminal_control_flood`, `conhost_control_flood`, `windows_terminal_line_key_flood`, `conhost_line_key_flood`, `windows_terminal_leave_flood`, `conhost_leave_flood`, `windows_terminal_two_windows`, `windows_terminal_tabs`, `windows_terminal_scrollback_overflow_during_group`, `conhost_scrollback_overflow_during_group`, `windows_terminal_editing`, `conhost_editing`, `windows_terminal_review_grid`, `conhost_review_grid`, `windows_terminal_progress`, `conhost_progress`, `windows_terminal_typing`, `conhost_typing`, `windows_terminal_long_lines`, `conhost_long_lines`, `windows_terminal_full_screen`, `conhost_full_screen`, `windows_terminal_marker_list`, `conhost_marker_list`, `windows_terminal_pager_history`, `conhost_pager_history`, `windows_terminal_status_bar`, `conhost_status_bar`, `demo_terminal_session`; tests `legacy:crates/verbatim-core/tests/shell.rs`'s `a_console_window_takes_the_thread_its_event_named`, `legacy:crates/verbatim-core/tests/terminal_answerers.rs`, `legacy:crates/verbatim-core/tests/terminal_cost.rs`, `legacy:crates/verbatim-core/tests/terminal_floods.rs`, `legacy:crates/verbatim-core/tests/terminal_reading.rs`, `legacy:crates/verbatim-core/tests/terminal_support/mod.rs`, `legacy:crates/verbatim-core/tests/terminal_support/steps.rs`, `legacy:crates/verbatim-core/tests/terminal_transcripts.rs`, `legacy:crates/verbatim-core/src/terminal/commands.rs`, `legacy:crates/verbatim-core/src/terminal/items.rs`, `legacy:crates/verbatim-core/src/terminal/reader.rs`, `legacy:crates/verbatim-core/src/terminal/reading_tests.rs`, `legacy:crates/verbatim-core/src/terminal/tests.rs`, `legacy:crates/verbatim-core/src/terminal_model/tests.rs`, `legacy:crates/verbatim-core/tests/fixtures/terminal_transcripts`, `legacy:xtask/src/conformance.rs`. Legacy rows: "Review cursor in terminals", "Alternate screen, pagers and full screen", "Lists and progress lines", "Windows and tabs", "Clearing keys", "Previous and next command". Two things here vary from run to run, so their scenarios wait for evidence or leave the span out. Windows Terminal raises a new terminal's focus under a second runtime id in some launches, about 40 ms after the first, so "<title> terminal" is said again, with or without its line; NVDA repeats it too. A second window opened in a running Windows Terminal does the same under more than one other id, so there the repeats, two at most in the old scenarios, come before or after the announcement heard in full, until the first prompt. The rule that drops the second identity is [the Windows built-ins'](windows-builtins.md). Which bursts a flood is read in depends on timing: of a flood stopped with Control, the old scenarios asserted only the first line, the last line queued before Control and how each utterance ended, then everything after Control exactly (Dickson, 2026-10-15).

## Verification

- Recorded here for the first time, since they use this piece's output and review: `terminal_in_use` and `terminal_output`.
- Scenarios on the console host and Windows Terminal for the cases above, recorded and replayed.

## Exit

- The terminal scenarios pass on both console hosts.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
