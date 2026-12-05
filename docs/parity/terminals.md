# Terminals

Deliberate differences in how a terminal is read.

Verbatim's reading of terminals is [the terminal model](../../books/dev/src/explanation/design/terminal-model.md), which states each rule with its reason; a rule cited as "rule N" is that reading rule of the terminal model. The terminal scenarios named below each run in both terminals, as `conhost_` and `windows_terminal_` scenarios.

### New terminal output

NVDA ([Editable text and terminals](../nvda/editable-text-and-terminals.md), "Terminals", "Terminal details at the pinned source", and "What NVDA says in terminals, captured live") diffs the whole document on each text change, speaking only what was inserted; reads the console host on UIA's text changes alone; blocks terminal notifications; speaks every new line, queued, until a key cancels speech; drops a change that adds one line holding a single character, white space aside, as probably typed (`NVDAObjects/behaviors.py` 490 to 494); and speaks typed characters on the terminal's next text change of any kind.

Verbatim differs case by case, in the entries that follow. End-to-end steps declaring a difference against this entry show the flood policy ("The backlog"), output a key's answer leaves out ("Line keys and lists a program draws"), and short output ("Typing").

Its status is each case's, in the entries that follow.

### Terminal output read row by row

NVDA diffs the whole document by character, on a monitor thread of its own (`NVDAObjects/behaviors.py` 466 to 500).

Verbatim (rules 5, 12 and 13):

- Each read is aligned with the rows last read, row by row, so that every row is new, kept wherever it moved, or rewritten. A line still being written speaks what it gained, but holds back its unfinished last word until the line grows past it, the caret leaves the line, or the quiet period passes, so a streamed word is not spoken in pieces. **Approved** (Dickson, 2026-10-23).
- Only terminals with UIA text are read; NVDA's legacy console support, for consoles without UIA text, is not ported, since every supported Windows has the console host with UIA. **Approved** (Dickson, 2026-10-08).
- In the console host, the console's own update `WinEvents` are change signals as well as UIA's text changes, since UIA's text changes stopped reaching the outpost in the middle of large writes in 2 of 14 runs. Changes told while a read is out are read once after it, unless it began after them. **Approved** (Dickson, 2026-11-16).
- A program that erases the screen and the history and prints them again, as Pi's regular mode does on Control+O to expand or collapse its tool output, is heard only within the screens Verbatim last read: Pi's "Tool output: expanded" is spoken, and lines the program added above them are not, read with the review cursor instead (pi-changed-above recording). NVDA's character diff of the whole document would speak those added lines too, with its usual fragments; no capture exists. **Approved** (Dickson, 2026-10-25), a listed limit.
- Symbol names in flowing text: NVDA says "ready greater" for the prompt `ready>`, Verbatim "ready>", until symbol processing is built. **Pending**: until the configurability phase.

### Redrawn rows

NVDA's character diff speaks the inserted characters of a changed row, every change it reads.

Verbatim (rules 16 and 17):

- Any row a program rewrites in place is a redrawn row, wherever it is on the screen. Its change speaks from the start of the word where it first differs (Unicode's word rules with ICU's dictionaries, whole graphemes); a single symbol replaced in place (a spinner) is silent; and a rewrite while the earlier version is still waiting replaces it. So Verbatim speaks a rewritten status line from the word that changed (vim's ruler, "2,1 Top"; tig's commit count). **Approved** (Dickson, 2026-10-07 and 2026-10-23).
- A redrawn row that keeps changing (one that changed twice within 2 seconds, each a change the program owns) has its first change heard, and is then silent until it has been unchanged for the quiet period, 1 second or 1.5 times the interval between its last two changes if that is longer, when its text is spoken once. So a timer says "Working... 1s" and then "Working... 34s" when the work ends, where NVDA speaks every change it reads. **Approved** (Dickson, 2026-10-07 and 2026-10-23).
- Colours that change with no key and no text change are not heard, and panes a program draws side by side (tmux) are not told apart, since they share rows. **Approved** (Dickson, 2026-10-23; the model's "Limits").

### The backlog

NVDA speaks every new line, queued, until a key cancels speech, and its monitor thread diffs on every change; it cuts the lines queued before a key's cancel (`inputCore.py` 583 to 605) but speaks the lines of a change it handles after it (`NVDAObjects/behaviors.py` 497 to 501).

Verbatim (the model's "Features and settings", Core's flood policy):

- With more than "Lines spoken in full" (30) lines waiting once a group's last line has been heard, the older ones become "skipped N lines" and the newest "Last lines to speak" (30) are kept; every line is still there for the review cursor. **Approved** (Dickson, 2026-10-06 and 2026-10-07).
- The summary is "skipped lines" when the count is lost; "skipped more than N lines" when the lines went by past the terminal's history; and "skipped about N lines" after Windows Terminal's clear followed by more than a screen of output before the next read, such as `clear; dir` typed as one line. **Approved** (Dickson, 2026-10-25); the counted case after the clear **Pending** (Claude, 2026-11-27).
- Output not yet read when a held caret key is pressed, which its starting read then finds, is part of the key's cut: the key's answer is the first thing heard. Up Arrow after `.\long.ps1` says "ready> .\long.ps1" first (`windows_terminal_line_key_flood`). **Approved** (Dickson, 2026-11-27).
- Once the history is full, a flood that carries the last read's rows above the next read says "skipped more than N lines", N the lines that read shows and does not speak. 2,000 lines into a full history at limits of 10: Verbatim says "flood line 1" to "flood line 10", "skipped more than 50 lines", "flood line 1992" to "flood line 2000", the prompt (`crates/verbatim-core/tests/terminal_floods.rs`); NVDA speaks all 2,000 lines, queued. **Approved** (Dickson, 2026-11-26 and 2026-11-27).
- A lost read, one that keeps nothing of the last read and is no new screen, speaks only its own lines. A three-row console host with a full history of nine, 28 lines written: Verbatim says "skipped lines", "line 36" to "line 40"; NVDA speaks every new line. **Approved** (Dickson, 2026-11-27).
- After Windows Terminal's clear, the rows above the count read are counted, not read. Five lines after the clear on a three-row screen, then a sixth: Verbatim says "skipped about 1 line", "line 14" to "line 18"; NVDA speaks every line. **Approved** (Dickson, 2026-11-27).
- A lost read that arrives while a review command's history read is out is spoken as it arrives, its first line ahead of the command's words. Review current line with the review position's line carried out of a tiny terminal's buffer: Verbatim says "skipped lines", "line 36", "line 32", "line 37" to "line 40". **Approved** (Dickson, 2026-11-27).
- Output written while Core held and before the new baseline, after the focused terminal is taken again with its release read out, as after the listener or the outpost is replaced, is neither heard nor counted as skipped, because the first read after a focus is silent. At limits of 30, with lines 1 to 40 read and 41 to 60 written while Core held, Verbatim says lines 1 to 40, then later output as it comes; NVDA never holds and speaks lines 1 to 60. **Approved** (Dickson, 2026-11-27).
- When the rules owe a whole read after the release read, the look at the backlog waits for that read's speech even when the group's last line was heard first (rule 17), so its lines are in the one skip. At limits of 30, lines 1 to 40 read, the release reading 41 to 70 and the owed read 71 to 100: Verbatim says lines 1 to 30, "skipped 40 lines", lines 71 to 100; NVDA speaks all 100 lines. **Approved** (Dickson, 2026-11-27).

### Typing

NVDA speaks typed characters on the terminal's next text change of any kind, however late, drops a change that adds one line holding a single character, white space aside, as probably typed, and forgets its queued characters on Enter, Tab, Control+C, Control+D and Control+Pause (`NVDAObjects/behaviors.py` 490 to 494, 591 to 592, 615 to 619).

Verbatim (rule 20):

- In place of NVDA's rule, the typing Core holds is echoed when the terminal shows it at the end of the line and not spoken again as output, and a line changed some other way (a password prompt's asterisks) drops the held typing unspoken, so a tab completion's added text is read and a password is never spoken. A line of a single character is output like any other. **Approved** (Dickson, 2026-10-08, 2026-10-09 and 2026-10-23).
- A line rewritten in place echoes the typing only when what it gained is exactly the typing, so a clock ticking on a password prompt's line never speaks the password. At such a prompt Verbatim speaks the count ("1", "2", "3") and never the characters; NVDA speaks the characters and not the count. At a password prompt that shows asterisks Verbatim speaks the asterisks the console shows, where NVDA echoes each typed character. **Approved** (Dickson, 2026-10-08, 2026-10-09 and 2026-10-23).
- A typed character the terminal has not shown within 300 milliseconds of reaching the program is dropped unspoken, so a late echo over a slow connection is heard as output. **Approved** (Dickson, 2026-11-27).
- The keys go with the focus, so the first key after the focus returns has no interval before it, and a row it owns (rule 21) is held for one second, the shortest quiet period; NVDA has no such hold. **Approved** (Dickson, 2026-11-27).
- Typing is echoed only when nothing but spaces follows it at the caret. A password prompt that writes "Sorry, try again" at the caret while "S" is held says "Sorry, try again" as text gained, and the character typed is never spoken; NVDA says "S" there too. **Approved** (Dickson, 2026-11-27).
- An input line the shell reprints at the caret, below a completion list or below output that arrived while the user typed, is not spoken again (rule 14). **Approved** (Dickson, 2026-10-08, 2026-10-09 and 2026-10-23).
- Each key a script reads without showing it is not echoed, where NVDA echoes it ("space"). **Approved** (Dickson, 2026-10-08, 2026-10-09 and 2026-10-23).
- Held typing is also forgotten on Escape: NVDA speaks characters typed at a prompt that showed nothing when Escape then changes the line, before the line's new text; Verbatim speaks only the new text. **Approved** (Dickson, 2026-10-09).
- Up Arrow and a character typed at once: NVDA says the character, "x", as it is typed and then the recalled line with it, "echo onex"; Verbatim reads the line's change once, both in it, and says "echo onex" without the character's own echo. When a read shows the recalled line before the "x", as at human speed, the line is spoken and the "x" echoed (`*_line_key_flood`). **Approved** (Dickson, 2026-10-09 and 2026-10-26).

### The alternate screen

NVDA diffs the alternate screen as any text: opening it, NVDA speaks all thirty rows in Windows Terminal but only the last six in the console host.

Verbatim:

- Opening the alternate screen, Verbatim speaks all thirty rows in both terminals, within the flood limit (`*_full_screen`). **Pending**: built with no recorded decision.
- Closing the alternate screen over a long history, Verbatim tells the screen coming back from a flood by the shell's screen it set aside when the program opened, so it says no skip (`*_pager_history`; rule 8). A program already open when Verbatim first reads the terminal has no such screen set aside, so its close over a long history says the first 30 lines, "skipped more than N lines" and the last 30, a limit of the design. **Approved** (Dickson, 2026-10-24 and 2026-10-25).

### Review after a cleared screen

NVDA reviews the console's live text (`NVDAObjects/UIA/winConsoleUIA.py`, `ConsoleUIATextInfo` and `_WinTerminalUIATextInfo`), so a review command whose read lands between a program's clear and its reprint reviews the blank screen and says "blank" (`speech/speech.py` 1935 to 1939).

Verbatim reads the last read with text at its caret, since a read with no text changes nothing in Core's memory of the terminal (rule 10): with "one" then "ready> abc" on screen, cleared, review current line says "ready> abc".

**Approved** (Dickson, 2026-11-27).

### Windows and tabs

NVDA, captured live, says the terminal without its line after closing a tab with Control+Shift+W returns to the tab before it, and in Windows Terminal leaves the caret's line out when switching back to a window; in Windows Terminal it says no line for a window or tab with nothing written yet, not recognising the terminal's focus.

Verbatim:

- Closing a tab with Control+Shift+W returns to the tab before it, and Verbatim says its terminal and the prompt; NVDA says the line in its other captures of the focus returning to a tab, so Verbatim keeps it (`windows_terminal_tabs`). **Approved** (Dickson, 2026-10-09).
- Switching back to a window says the terminal and the caret's line, whatever it holds (`windows_terminal_two_windows`, `windows_terminal_leave_flood`). **Approved** (Dickson, 2026-11-21).
- A new terminal window or tab says "blank" for the empty line its caret is on as it takes the focus, in Windows Terminal as in the console host, NVDA's silence there being a bug not copied. **Approved** (Dickson, 2026-10-09).

### Line keys and lists a program draws

NVDA reads the caret's line at the first change of the caret's position after the key, or, finding none within its wait, at the end of it; what the program redraws elsewhere is new output to its diff, and it drops a single-character change as probably typed. Its wait is 100 ms in the console host and three times that in Windows Terminal (`NVDAObjects/UIA/winConsoleUIA.py` 374 to 376, 470, 486).

Verbatim credits a key with the changes found by reads that begin within 300 milliseconds after the key reached the program (rule 18), checking the caret every 5 ms in the console host (Dickson, 2026-10-26). A row away from the caret that gained text or emphasis and that the keys own is spoken whole at once; every other row the keys changed is spoken once, from the word that changed, when no key has been pressed for the quiet period (rule 21). What users hear:

- When the program redraws the list and leaves the caret below it, Verbatim says the line that gained the marker, whole, as the key's answer, where NVDA says "blank" for each key and drops the marker's change as probably typed (`windows_terminal_marker_list`, `conhost_marker_list`).
- A pager moving a line on its alternate screen (`windows_terminal_pager_history`, `conhost_pager_history`): Verbatim says the line the move brought onto the screen alone, where NVDA says the prompt, ":", at the end of its wait and then that line.
- For a key that leaves the caret where it was, Verbatim says the row that gained the marker or the highlight (tig's and Microsoft Edit's lists, PSReadLine's menu after its first move) and nothing when no row gained one (the pagers' ":" prompt), where NVDA says the caret's line at the end of its wait.
- With `relativenumber` every visible line changes on each move, which NVDA speaks as a run of numbers and Verbatim as the changed lines from their numbers once the keys pause, within its limits.
- A program that redraws a little at a time is read part-way by both, differently (the pagers' prompt in the console host, the prompt of `gh repo create`, nano's file browser).

**Approved** (Dickson, 2026-10-23 and 2026-10-26).

### Reading a terminal on demand

NVDA's "report status bar" (NVDA+End, NVDA+Shift+End in the laptop layout) reads a status bar object, else the application module's `statusBarTextInfo`, else the last line of the foreground object's flat review position, and says "No status line found" when all three find nothing (`globalCommands.py`, `script_reportStatusLine`; `api.getStatusBar`, `api.getStatusBarText`). By the pinned source no application module covers either terminal, and the flat review fallback starts at the foreground object's `simpleParent`, the desktop for a top-level window, which gives no text, so NVDA says "No status line found" in both terminals unless the lookup at the window's bottom-left corner finds a status bar; no capture has confirmed it. It has no command to move between commands entered, and uses NVDA+Alt+Up and Down Arrow to pan its magnifier.

Verbatim's own commands for a terminal ([the terminal model](../../books/dev/src/explanation/design/terminal-model.md), "Features and settings"):

- "Report status bar", on NVDA's gestures, reads the footer of a terminal as it is now, top to bottom: the lines below the caret's line, or else the rows at the screen's bottom a program has rewritten, or else the last line with text; a second press spells it and a third copies it, and a screen with no text says "no status bar information". In vim and less the same rule finds their last rows.
- Verbatim+Alt+Up Arrow and Verbatim+Alt+Down Arrow move the review cursor to the previous and next command the user entered and speak its line, from marks Verbatim sets when Enter is pressed on a line a key changed; commands entered before Verbatim watched the terminal have none, and no prompt is guessed.

**Approved** (Dickson, 2026-10-23 and 2026-10-26).
