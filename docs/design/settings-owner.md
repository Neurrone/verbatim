# Who owns the settings, and how a change is applied

Core owns every setting and has the whole file saved at each change. A setting that another part puts to use is applied there first, and only then in effect and saved. Built: the saver, the reader settings Core applies itself, changes to the running synthesizer's settings, and changing the synthesizer, the audio device, how long that is kept awake and the keyboard's settings, which no page has yet ([the GUI phase](../roadmap/gui.md)). Not built: changing the theme while Verbatim runs, and values in profiles.

Terms used here:

- **Saver**: the one thread that writes `settings.toml` ([`saver.rs`](../../crates/verbatim-core-shell/src/saver.rs)).
- **Applier**: a part of Core's process that puts a setting to use: the speech reducer, the keyboard hook's thread, the audio thread, and the renderer, which holds the theme.
- **In effect** and **persisted**: a setting in effect is Core's value, judged only by Core. A persisted one is what the file holds. It is only written, and nothing judges it.

## Decision

- **Core owns every setting**, those of speech, the theme and the keyboard included, because Core decides which profiles are active and its process holds the saver. `core.settings` holds the whole file as the base, with the profiles over it ([`machinery/settings.rs`](../../crates/verbatim-core-rewrite/src/machinery/settings.rs)).
- **One thread writes the file**, approved by Dickson: the saver. Core's thread must not wait for a write and a flush, which take milliseconds, or longer under a scan or a lock. The saver also does the start's file work, before any save, so the file has one writer from Core's start.
- **Apply, then take and save.** A change to a setting that an applier can refuse is sent to it as a request. Its answer, which names what it applied, puts those values in effect and has them saved, so a value that could not be applied is never saved. A setting that nothing can refuse is in effect and saved in the step that changes it.
- **One function replaces the file in memory**, `Shared::replace_file`, for every command, speech's answer and the settings dialog, so what has to follow a change of the file is asked for in one place: today the keyboard hook's table and how long the audio device is kept awake. No other code can write the field, and only Core's start makes the settings whole. It does not save, since a change of the dialog saves once for all it names.
- **The dialog keeps all of a change or none of it**, but for the audio device, as NVDA's checks every panel before it saves one (`nvda/source/gui/settingsDialogs.py`, `_doSave`), and it is answered once the saver has written or failed. `Effect::Save` carries the change's number, and what went wrong with its audio device if that was refused alone (`WaitingKeep`); the saver hands back all that its write covered in one `Saved`, and Core keeps no list of those that wait ([`machinery/settings/dialog.rs`](../../crates/verbatim-core-rewrite/src/machinery/settings/dialog.rs)). The settings dialog sends one at each OK and Apply.
- **The command that saves the settings** waits for the saver's word in the same way (`WaitingKeep::Command`), and saves though nothing changed. Core then says NVDA's "Configuration saved", or has the GUI show NVDA's box (`ToDialog::Notice`, provisional), whose text is by the cause that the saver's word carries (`SaveOutcome`).
- **A settings file that could not be used** is told of in a box, through the same message, once a synthesizer runs to say it. The one read of the file (`Loaded::begins`) gives both what Core starts with and whether there is something to tell, live and in a replay. Until then it waits in `SpeechSettings::Starting`, whose end takes it, so each start of Core tells it once. A quit or a crash of Core before that tells nobody of a file that was moved to the backup, since the next start finds the defaults; the log has it. A file that could not be moved stands, so the next start reads it again, and tells of it if it still cannot be read.
- **Every request to speech is one complete form** (Dickson, 2026-12-27): `ApplySpeech`, answered by `SpeechApplied`, messages of Core's protocol that he approved. A change of one setting has no message of its own.
- **`Effect::Save` is no message of the protocol.** It goes from Core's driver to its own shell (Claude, 2026-12-07).
- **Rare overlaps get no machinery**, such as a synthesizer replaced while a request is out, or the profile changing again before an answer. They are logged, and cost at most a stale value until the next change.

## What holds what

Core's is the only copy that is judged or saved. These parts were given values of the file as Core started:

- **The speech reducer** holds what its host runs, what its next host is given, and whether leading silence is trimmed. Each `ApplySpeech` changes them.
- **The renderer**, on Core's thread, holds the theme (`ActiveTheme`, `crates/verbatim-speech/src/theme.rs`) and the language, and no setting. How characters are said, the options that go with the theme and how loud sounds are come from Core with each thing said or played, in its `Rendering` (`Core::rendering`), so a change of one in Core's records is heard from the next. `Renderer::switch` changes the theme, but nothing calls it yet.
- **The audio thread** holds the output device, how long the device is kept awake and the white noise (`PlayerConfig`, `crates/verbatim-settings/src/lib.rs`). It never asks for them again: Core asks it for another device (`Effect::OpenDevice`) and tells it of a changed awake time (`Effect::KeepAwake`).
- **The hook's thread** decides each key by its table (`HookRules`, `crates/verbatim-input/src/map.rs`), which Core makes whole from the file in one place (`hook_rules`, `crates/verbatim-core-rewrite/src/machinery/commands.rs`): the Verbatim keys, what a typed character or Enter does to speech and the time within which a second press counts (`DecisionConfig`, `crates/verbatim-input/src/state/decision.rs`). The keyboard layout decides its table of keys and, while the user has chosen no Verbatim keys, those too. It is given another table in the step that changes any of these.
- **Core's process and those it launches** have the log level from their start, and Core's process `windows_crash_dumps`; the readers have `windows_crash_dumps` too, and the outposts `remote_operations`.

Core's settings with no key in the file are declared by `unfiled` (`machinery/settings.rs`).

## The apply step

### Speech

How a request and its answer work is in [Speech](../../books/dev/src/explanation/design/speech.md), "The messages" and "The synthesizer's hosts"; Core's side is in the docs of [`settings/speech.rs`](../../crates/verbatim-core-rewrite/src/machinery/settings/speech.rs). What a command or a dialog that changes a speech setting stands on:

- `Core::ring_settings` gives the running synthesizer's settings, each with its label's message, its bounds, its steps and the value last asked of it. The dialog is shown the same, as `RunningSynth`.
- A command asks for the value, then says it, so the words are heard with it.
- Of the values stepped to, only one that the answer gives is saved. One refused, clamped or dropped is logged, and the file keeps the user's.
- **The dialog tries a value** (`How::Try`), which is heard and never saved, and is answered with speech's answer. A Keep of the dialog writes each try, at the value that runs, where speech owes no answer. While it owes one, every try becomes a step, as the ring's are, also one that an earlier answer gave, so it is saved only once the answer to come gives it: a value written untested could end the synthesizer's host at every start. Cancel ends the tries, and speech is asked for what they were laid over. A Keep asks speech for nothing. No page sends a try yet.
- **The last act on a setting decides.** A step of the ring ends a try of the same setting, so OK and Cancel leave the step, as NVDA's do. A try ends a step not yet answered, which goes unsaved.
- Before a synthesizer runs there is no setting to change, and the ring's keys say and do nothing (Dickson, 2026-12-27).
- A change of a synthesizer's settings never writes which synthesizer is chosen, so a fallback never becomes the user's choice.
- **Another synthesizer chosen while one runs** (`Switching`) is listed first, the one that runs next, and then the rest, each with the file's values alone. The steps and tries of the one that ran end unsaved, since no answer will tell that they ran. Until the answer nothing is tried, no second switch begins, and the ring's keys say and do nothing. The choice is saved only where the answer names the one chosen, as NVDA's `isFallback` (`nvda/source/synthDriverHandler.py` 543 and 544); where another runs, the dialog is told that the choice could not be used.
- A value that differs and was not asked for is never saved. NVDA's ring saves them all after a voice change (`nvda/source/synthSettingsRing.py` 92 to 98). Here such a value may be one that a restart dropped, of which Core is not told, and saving it would replace the user's. No driver of Verbatim's changes another setting with the voice. The first that does needs the reducer to tell Core which values moved with the voice's own `SettingApplied`.

**Not built:**

- **A profile's speech values**, with [configuration profiles](../roadmap/profiles.md). Speech is told of no change of the profile stack, since no profile holds a speech value yet.

### Keyboard, theme and audio

The theme's is not built, the others are.

- **The keyboard hook** uses its configuration as plain values and cannot refuse them. So Core takes a keyboard change in effect and saves it in its step, and passes it to the hook's thread, which gives no answer.
  - It goes in the hook's table, the configuration and the gestures together (`HookRules`), so the two change as one (`crates/verbatim-input-windows/src/lib.rs`, "The table of keys"). `Shared::replace_file` makes the rules of the file before and after the change and asks for a table (`Effect::KeyTable`) where they differ, so a change of several settings gives one table, and one that alters nothing gives none.
  - Core keeps no copy of the rules it sent: they are worked out from the file. The shell numbers the table, after the one in force.
  - A key held through the change is [the hook's](../../books/dev/src/explanation/design/key-holding.md), "Keys held as the rules change".
- **The theme** will be loaded by blocking work on a worker of Core's shell, whose one answer is the apply's. A theme that loads commits the choice and saves it. One that fails leaves the last choice, is logged, and saves nothing.
- **The audio settings.** The sounds' volume needs no applier: once Core's step has changed it, `Core::rendering` gives it. The awake time cannot be refused, so a Keep that changes it puts it in effect and saves it in its step, and tells the audio thread. Where that takes no more, a warning in the log says that the time holds from the next start. The white noise's volume is only read at the start, as no page changes it.
- **Another output device** is Core's to ask the audio thread for directly (Dickson, 2026-12-28), and only the one answer to that puts it in effect ([`settings/device.rs`](../../crates/verbatim-core-rewrite/src/machinery/settings/device.rs)). How the audio thread changes over is in [The audio device](../../books/dev/src/explanation/design/audio-device.md), "Its settings".
  - A Keep that names another device than the file's has all else it names kept and saved at once, with no number, since the dialog is not answered yet. The device waits in Core (`DeviceAsked`). If that save fails, the one after the answer writes the same settings again, and the dialog is told of that one.
  - If it opens, it is written, and the save that follows carries the Keep's number. If not, it is never written, the one before stays in use, and the file is saved once more, so that the dialog is told both that the device could not be used and whether the rest was saved (Claude, 2026-12-28).
  - While one is out, a Keep that names any device, the file's own among them, is refused for the device alone, as `NotRunning`: the one on its way would replace it unasked. The rest of that Keep is taken, and its save carries the refusal (Claude, 2026-12-28).
  - A value that is no name of a device refuses the whole Keep, since only a defect sends one (Claude, 2026-12-28).
  - A choice that finds the audio thread's lane full, or the mixer stopped, has not opened: its token's drop answers it, so that Keep does not wait.

## Sequences

- **A refused value.** The user asks for a voice that eSpeak NG no longer has. The host keeps its voice and the answer names that one. The refusal is logged, and the file keeps the voice it had. A rate that two hosts fail at ends the same way: the rate before it runs again.
- **A synthesizer that does not start at a switch** (not built). A profile names OneCore, which fails. The next in Core's list speaks, with its own values, and Core writes no synthesizer.
- **A switch of profile while a step is out** (rare, not built). A step of the ring in profile P is out when the focus moves to Q. The step reaches speech before Q's request, so the host runs Q's values after it, and the step's value belongs in P. How it is written there is designed with the profiles.
- **An audio device chosen, and Verbatim quits or Core dies before it has opened.** The choice is lost with Core's records, and the file has the one before. What else the Keep named was saved as it was taken.
- **The guardian restarts Core.** A change whose step panics is never posted, and one posted is lost if Core dies before the saver's rename; the old file is then whole. A dead Core's write that is already in the kernel can land after the new Core has read the file. Its unfinished work can also make a good file unreadable to the new Core, which then starts on the defaults and moves the file to the backup, or leaves it and saves nothing while it cannot be moved.

## Cost and limits

A save takes the saver about 1.5 ms at the median and 2.3 ms at the worst, of 20 on the development machine. Core's exit waits at most 2 seconds for it.

- A change to a speech setting is lost where Core dies or quits before it has taken the answer, which waits for the host's start if it is down, for the speech the host has still to finish, and for the jobs ahead in Core's queue. NVDA keeps such a change at a clean quit ([the parity entry](../parity/speech-audio.md)).
- A try kept by OK or Apply while speech owes an answer is lost by a quit at once, as a step is. After an Apply of a value that speech then refuses, the file keeps its older value, though another runs, until that setting is next changed. A value applied before its answer, then replaced by another try of the same setting and cancelled, goes back to the file's older one. A step of the ring just after Escape may start from the value tried.
- A command pressed while the keyboard layout is being changed may be lost (Dickson, 2026-12-28). Where the new layout gives its gesture another command, that one runs (Claude, 2026-12-28); no gesture has two such commands yet. The hook judged the key by the old table, and Core finds its command by the new settings. NVDA runs the old layout's, since it finds the script as the key is pressed (`keyboardHandler.py` 518, `inputCore.py` 564).
- A failed save of a try kept that way is only logged, as a step's is. The Keep's own save, a moment before, has told of a disk that fails.
- Core learns of a speech value that a restart dropped only from the answer to its next request. Until then the ring says the older value, and sounds that follow the voice keep to an older volume.
- A voice that OneCore no longer has is accepted and saved, since its driver checks against the list it read at its start. Words then fail until another voice is asked for or a host starts again, which refuses it.
- A value that a host accepts, and then crashes at as it speaks, is saved too, and given again at each start.
- If a driver hangs as a device opens, the Keep is not answered and no other device can be chosen until Verbatim starts again, and a failed save of what else that Keep named is told to nobody.
- A hand edit while Verbatim runs is overwritten by the next save, and a key Verbatim does not know is dropped by it. The file has no schema version.
- A change written into a profile is not saved: the file holds no profiles, and only tests load them.
- A write that fails is not tried again until the next change, or until the user saves by the command.
- A copy of Verbatim on the secure desktop would run a second saver. NVDA's secure copy writes nothing (`nvda/source/config/__init__.py` 721 to 723). What Verbatim's does waits for Dickson, with [the secure screens](../roadmap/secure-screens.md).
