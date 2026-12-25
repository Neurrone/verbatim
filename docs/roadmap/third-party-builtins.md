# Third-party built-ins

The application modules for third-party applications, each triaged against stock behaviour first, then ported or ruled. An application counts as supported only once it has live scenarios on the runner; until then its module is replayed only.

## The work

### Third-party applications

Each application is one extension, named at the start of its items. Each is triaged first against stock Verbatim, and only what is still needed is ported.

- [ ] 1Password: name, item status and enabled property changes ignored, which it floods (`nvda/source/appModules/1password.py:1`, `nvda/source/appModules/1password.py:11`).
- [ ] Audacity: ampersands removed from button names (`nvda/source/appModules/audacity.py:1`, `nvda/source/appModules/audacity.py:11`, `nvda/source/appModules/audacity.py:12`).
- [ ] Eclipse: the module, with tree views' early focus on the old item refused (`nvda/source/appModules/eclipse.py:1`, `nvda/source/appModules/eclipse.py:167`, `nvda/source/appModules/eclipse.py:177`, `nvda/source/appModules/eclipse.py:187`). Eclipse's SWT widgets are read through MSAA, not the Java bridge.
- [ ] Eclipse's editor: value changes from selection ignored, suggestions announced and closed with the caret, Enter and Escape closing the completion list, Tab completing (`nvda/source/appModules/eclipse.py:23`, `nvda/source/appModules/eclipse.py:24`, `nvda/source/appModules/eclipse.py:29`, `nvda/source/appModules/eclipse.py:36`, `nvda/source/appModules/eclipse.py:49`, `nvda/source/appModules/eclipse.py:123`). The suggestion is a selection hook that reads up to five steps away, or by `path`. Tab sends Enter, which waits for sending keys in Office's second set; the caret handler is an `on-event` hook for `caret-moved`, built with this module as its first user ([the extension system](../design/extensions.md), "Hooks"): it closes the suggestions when the chosen one has no name any more.
- [ ] Eclipse: read the selected completion's documentation (Verbatim+D) (`nvda/source/appModules/eclipse.py:63`). Waits for say all started by a module, in [Office's second set](office-second-set.md), which comes later.
- [ ] Eclipse: completion list items spoken on selection (`nvda/source/appModules/eclipse.py:137`, `nvda/source/appModules/eclipse.py:138`).
- [ ] ESET: descriptions cleared, focus always accepted, a value equal to the name dropped (`nvda/source/appModules/egui.py:1`, `nvda/source/appModules/egui.py:10`, `nvda/source/appModules/egui.py:11`).
- [ ] foobar2000: the module, its status bar times and focus on the playlist (`nvda/source/appModules/foobar2000.py:1`, `nvda/source/appModules/foobar2000.py:110`, `nvda/source/appModules/foobar2000.py:119`, `nvda/source/appModules/foobar2000.py:122`).
- [ ] foobar2000: report remaining, elapsed and total time (Control+Shift+R, Control+Shift+E, Control+Shift+T) (`nvda/source/appModules/foobar2000.py:157`, `nvda/source/appModules/foobar2000.py:183`, `nvda/source/appModules/foobar2000.py:201`). A time of a day or more is written "1d 02:03:04"; without a form for it beside the three usual ones, such a file's times are said not to be available (`nvda/source/appModules/foobar2000.py:28`, 76).
- [ ] Media Player Classic: the status window read as a status bar (`nvda/source/appModules/mplayerc.py:1`, `nvda/source/appModules/mplayerc.py:11`, `nvda/source/appModules/mplayerc.py:12`).
- [ ] Microsoft Management Console: tables read as lists, cells as list items without position (`nvda/source/appModules/mmc.py:1`, `nvda/source/appModules/mmc.py:16`, `nvda/source/appModules/mmc.py:25`, `nvda/source/appModules/mmc.py:31`, `nvda/source/appModules/mmc.py:58`, `nvda/source/appModules/mmc.py:59`). The cells and the move to the active cell are rules, `graphical-cells-are-list-items` and `graphical-table-to-its-selected-cell`; the selection event that moves the focus to a cell is a hook that hands the focus on.
- [ ] Poedit: the module and its window control ids, its rich edit fields labelled and list items fixed (`nvda/source/appModules/poedit.py:1`, `nvda/source/appModules/poedit.py:30`, `nvda/source/appModules/poedit.py:82`, `nvda/source/appModules/poedit.py:231`, `nvda/source/appModules/poedit.py:241`, `nvda/source/appModules/poedit.py:254`). The asterisk before an item with a warning is `on-node`, its tone a focus hook. The fields' labels wait for finding a control by its place on the screen, in Office's second set; until then a field is heard with no label.
- [ ] Poedit: report translator notes, comments, old source text and translation warnings (Control+Shift+A, C, O, W), twice in a browseable message (`nvda/source/appModules/poedit.py:135`, `nvda/source/appModules/poedit.py:160`, `nvda/source/appModules/poedit.py:186`, `nvda/source/appModules/poedit.py:212`).
- [ ] Spotify: focus on dead Chromium objects ignored, and focus fixed when Spotify comes to the foreground (`nvda/source/appModules/spotify.py:1`, `nvda/source/appModules/spotify.py:15`, `nvda/source/appModules/spotify.py:16`, `nvda/source/appModules/spotify.py:26`).
- [ ] TeamTalk 4 Classic: the VU meter not read as a progress bar, the chat window's text read as ANSI (`nvda/source/appModules/teamtalk4classic.py:1`, `nvda/source/appModules/teamtalk4classic.py:11`, `nvda/source/appModules/teamtalk4classic.py:12`, `nvda/source/appModules/teamtalk4classic.py:17`). Gap: the reader text variant (design above). The meter is a rule; the chat text waits for reading text, since its encoding is not what the window says.
- [ ] Total Commander: "left" or "right" said on moving between panels, and selected items read (`nvda/source/appModules/totalcmd.py:1`, `nvda/source/appModules/totalcmd.py:16`, `nvda/source/appModules/totalcmd.py:17`, `nvda/source/appModules/totalcmd.py:22`, `nvda/source/appModules/totalcmd.py:23`). Traversal: typed-protocol site 37. A focus hook that remembers the last panel, 4.4 to 6.4 ms on a change of panel by estimate.
- [ ] uTorrent: a list view's focus every second ignored (`nvda/source/appModules/utorrent.py:1`, `nvda/source/appModules/utorrent.py:21`, `nvda/source/appModules/utorrent.py:64`, `nvda/source/appModules/utorrent.py:65`).
- [ ] VIP Mud: new output spoken and kept, and the last messages read (Control+1 to Control+9) (`nvda/source/appModules/vipmud.py:1`, `nvda/source/appModules/vipmud.py:21`, `nvda/source/appModules/vipmud.py:26`, `nvda/source/appModules/vipmud.py:37`, `nvda/source/appModules/vipmud.py:45`, `nvda/source/appModules/vipmud.py:46`). A value-change hook that remembers how much it has spoken, and nine commands.
- [ ] Web conference plugin: its redundant progress bar not announced (`nvda/source/appModules/webconferenceplugin.py:1`, `nvda/source/appModules/webconferenceplugin.py:13`, `nvda/source/appModules/webconferenceplugin.py:14`).
- [ ] Zoom: alerts from its chat notification window spoken (`nvda/source/appModules/zoom.py:1`, `nvda/source/appModules/zoom.py:11`). Gap: an `alert` event kind.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 3 rows (classic Teams, whose end of availability was 2025-07-01, 3).
