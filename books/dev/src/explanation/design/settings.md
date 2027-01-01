# The settings and their dialog

Core owns every setting and has the whole settings file saved at each change. The settings dialog shows what Core has and asks for changes by messages; it decides nothing about a setting. A setting that another part puts to use is applied there first where that part can refuse it, and only then in effect and saved. The file's keys are in [Settings file format](../../reference/settings-format.md), NVDA's differences in [the parity ledger's system entries](https://github.com/Neurrone/verbatim/blob/main/docs/parity/system.md), and the options weighed in [ADR 0006](../../reference/adr/0006-one-owner-per-fact.md) and [ADR 0007](../../reference/adr/0007-the-rewrite.md), "The speech reducer".

Not built: a change of the theme while Verbatim runs, values in [profiles](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/profiles.md), and [extensions'](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md) pages.

Terms used here:

- **In effect** and **persisted**: a setting in effect is Core's value, judged only by Core. A persisted one is what the file holds. It is only written, and nothing judges it.
- **Keep**, **Try** and **Cancel**: what the dialog asks of Core. A Keep has changes kept and saved, a Try has them heard, and a Cancel ends what was tried and not kept.
- **Step**: a change of the running synthesizer's setting that is to be saved once it runs, as the settings ring's are.
- **Saver**: the one thread that writes `settings.toml` ([`saver.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/saver.rs)).

## Who owns each fact

| Fact | Owner |
|---|---|
| The settings in effect, which a Cancel goes back to | Core, the settings file in memory, with the profiles over it (`machinery/settings_apps_and_rules/settings.rs`) |
| The running synthesizer's steps and tries, and the change that speech owes an answer | Core, `SpeechSettings` (`machinery/settings_apps_and_rules/settings/speech.rs`) |
| The synthesizer being switched to, and the page that waits for one to run | Core, the same value |
| The audio device asked for and not yet opened | Core, `DeviceAsked` (`machinery/settings_apps_and_rules/settings/device.rs`) |
| The notice that the settings file could not be used, until a synthesizer runs to say its box | Core, `SpeechSettings::Starting` |
| Which Keeps wait for a write | The saver's queue |
| Whether the settings dialog is closed, asked for from the menu or open, whether the menu is up, and how many message boxes are | The GUI's thread, `Lifecycle` (`lifecycle.rs`) |
| Edits not sent, the Keep that is out, whether Select Synthesizer is open, the number of the newest change, the list of audio devices and which of them can play without effects | The GUI's thread, `Dialog` (`dialog.rs`) |
| What Core said that the dialog has not taken, since the menu is up, and the boxes still to be shown, since the menu or another box is | The GUI's thread, `OfCore`, its `told` and `later` (`of_core.rs`) |
| The windows themselves | The GUI's thread, the widget layer (`Shell`, `cpp/gui.cpp`) |

The paths under `machinery` are in `crates/deterministic/verbatim-core/src`, and the GUI's are in `crates/verbatim-gui`, its Rust files in `src`.

`Dialog` holds a window's edits only while that window is open, and the widget layer a pointer to each window that exists. Both follow what `Lifecycle` and `Dialog` decide, in the same step on the one thread, and neither decides whether the settings dialog may open.

Core's is the only copy that is judged or saved. These parts hold values given to them:

- **The speech reducer** holds what its host runs, what its next host is given, and whether leading silence is trimmed. Each `ApplySpeech` changes them.
- **The keyboard hook** decides each key by its table (`HookRules`, `crates/deterministic/verbatim-input/src/map.rs`), which one function makes whole from the file (`hook_rules`, `machinery/commands_and_events/commands.rs`): the Verbatim keys, what typing does to speech, the time within which a second press counts, and the layout's gestures.
- **The audio thread** holds the output device, how long it is kept awake and the white noise's volume (`PlayerConfig`, `crates/deterministic/verbatim-settings/src/lib.rs`).
- **The renderer**, on Core's thread, holds the theme and the language, and no setting. Core gives it how characters are said, the options that go with the theme and how loud sounds are with each thing said or played (`Core::rendering`), so a change of one is heard from the next.
- **Core's process and those it launches** have the log level from their start, and Core's process `windows_crash_dumps`; the readers have `windows_crash_dumps` too, and the outposts `remote_operations`.

## How a change is made

- **One function replaces the file in memory,** `Shared::replace_file`, for every command, speech's answer and the dialog, and no other code can write the field. So what follows a change of the file is asked for in one place: the hook's table and the awake time, each where it differs from before.
- **Saving is its caller's,** since a Keep saves once for all it names. `ShellAct::Save` carries the whole file and what waits for the write, if anything does. The saver writes the newest file that waits and hands back all that the write covered in one `Saved`, so Core keeps no list of those that wait. It could not go by the newest number written, since a Keep that waited for a synthesizer or a device is saved after a later one. `ShellAct::Save` goes to Core's own shell and is no message of the protocol (Claude, 2026-12-07).
- **One thread writes,** because Core's must not wait for a write and a flush. It also does the start's file work, before any save, so the file has one writer from Core's start.
- **What can be refused is applied, then taken and saved.** The synthesizer, its own settings and the audio device are requests, and only the answer, which names what runs, puts them in effect. So a value that could not be applied is never saved. One written untested could end the synthesizer's host at every start.
- **What cannot be refused is in effect and saved in the step that changes it.**
- **Overlaps that are rare get no machinery,** such as a synthesizer replaced while a request is out. They are logged, and cost at most a stale value until the next change.

## The messages

They are declared once, in [`crates/deterministic/verbatim-settings/src/dialog.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-settings/src/dialog.rs), and Core, the recording and the GUI carry the same values whole. Their number does not grow with the settings: a setting goes by its name, which for Verbatim's own is its path in the settings file. The name says whose the setting is. A try names the synthesizer and that synthesizer's own name for the setting, so one that comes after a switch cannot reach another.

The dialog never waits for Core, nor Core for the dialog. What the dialog says becomes a job in Core's queue, since only the running job writes Core's records. Every answer carries all that the windows are to show (`Shown`), so moving between pages asks nothing.

The settings dialog opens in the centre of the screen, and can be resized, maximized and minimized; Select Synthesizer has one size. Minimized, it goes to the taskbar, and comes back when it is chosen in the menu or something opens over it ([the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/system.md#a-minimized-settings-dialog)).

Each setting goes one way. A running synthesizer's own is sent in a `Try` of it alone as it is changed. The synthesizer is sent in a `ChooseSynthesizer`, from Select Synthesizer. Every other waits in the dialog until OK or Apply sends it in a `Keep`, with only what the user changed; the check boxes of one list go together, since they are one choice. A Keep names its settings by text, so it could name what has to run before the file may have it: that is `NotAllowed`.

Three judges say whether a setting can have a value (`SettingAt::judge`, `crates/deterministic/verbatim-settings/src/named.rs`). `Settings::with` judges the file's, by reading the file's own type with the changes in it, all together, so no rule of a setting is written twice. The running synthesizer's description judges its own. A switch judges the synthesizer, which the file has only once that runs, so `Settings::with` refuses it as it does a synthesizer's own.

### What a Keep does

- **It is judged whole.** With any problem nothing of it is taken, and it is answered at once. NVDA too checks every panel before it saves one.
- **Otherwise all of it is in effect and saved in one step,** and the answer comes with the saver's word, which may be `NotSaved`: the change then holds, and is not in the file. A Keep is saved though it changes nothing, so OK pressed again after a failed save tries again.
- **It keeps what was tried,** without naming it. Where speech owes no answer, each try is written at the value that runs. Where it owes one, every try becomes a step, written once the answer gives it. The Keep's own answer does not wait for that.
- **The audio device alone is judged by itself** ("Another audio device").

### What a Try does

A try is laid over the file and never saved. Speech is asked for the file's values with the tries and steps in their place, always as one whole request (Dickson, 2026-12-27), and its answer to the newest request answers the newest try and settles every earlier one. The control then shows the value that runs. A try with a problem is answered at once.

**The last act on a setting decides.** A step of the ring ends a try of the same setting, so OK and Cancel leave the step, as NVDA's do. A try ends a step not yet answered, which goes unsaved.

### What a Cancel does

It ends the tries, and speech is asked for what they were laid over. Where there is none, as after an Apply, it does nothing. Every other edit is dropped with the window, since Core was never told of it. Only the settings dialog sends it: closing Select Synthesizer leaves the tries.

### Opening, and boxes with no question

The menu's Settings item and the button that opens Select Synthesizer both ask Core for a page (`Open`), and Core shows it. Before a synthesizer first runs, and for the settings dialog during a switch, the newest page asked for waits in Core, so no window opens without the synthesizer's controls.

`Notice` has the GUI tell the user of something in a box that no change of the dialog's asked for:

- **The settings file could not be used.** The one read of the file gives both what Core starts with and whether there is something to tell (`Loaded::begins`, `crates/deterministic/verbatim-settings/src/read.rs`). It waits in `SpeechSettings::Starting` until a synthesizer runs to say it, so each start of Core tells it once.
- **The command that saves the settings, or the menu's Save configuration, failed.** It waits for the saver's word as a Keep does, and saves though nothing changed. Where it is written, Core says so instead.

## The dialog's own state

`Dialog` holds it with no window code, and the C++ layer shows what it says. Its rules are in the docs of [`dialog.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-gui/src/dialog.rs). What a change to it has to keep:

- **One Keep is out at a time.** An edit made meanwhile stays an edit, and OK sends one more Keep before it closes. A Keep of which nothing was taken makes its controls edits again.
- **A control with an edit does not take what Core shows,** so the edit is not lost. One without takes it and is not sent, so a value that a command changed meanwhile stays.
- **The window's state ends before any control is destroyed.** A control tells of changes as it goes, and none is sent after `Cancel`.
- **No box is opened inside another's action,** nor before all that was read of what Core said has been acted on, since the box's loop runs other events.
- **Select Synthesizer is modal over the settings dialog,** as NVDA's is: its state is part of that window's, nothing of the settings dialog can be used until it has closed, and it runs no loop of its own.
- **A failure whose window has closed** is still told, where a synthesizer or a device could not be used or the file was not written.
- **When another synthesizer runs,** only its own controls are built again, and the settings the file has for each synthesizer become the new one's. Every other control keeps its edit and the focus.

## Adding a setting, a control or a page

The GUI builds its windows from [`crates/deterministic/verbatim-settings/src/pages.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-settings/src/pages.rs) and has no list of its own. The tests beside it hold that every setting of the file is on one page, has a reason for none or is marked as one that nothing reads, and that the settings take every value its control gives and none beyond.

**A setting:**

1. Its row in its section, in `crates/deterministic/verbatim-settings/src/lib.rs`: its docs, its field, whose name is its key, its type, its default, and how it stands to NVDA's. The field, the check of a number's range and the check against NVDA's are made of the row. The type holds only valid values: a number is a `Bounded`, one of a few is declared by `choices!` (`crates/deterministic/verbatim-model/src/settings.rs`) with its words in the file, and a new type of any kind but a number joins `no_number!` there. A key that is not one of NVDA's settings is Dickson's to decide. What a row holds beyond that is its section's:
   - `[reader]`, `reader_settings!`: the row begins with a key, by which Core reads the setting through the profiles, so its type is `Copy`. The type is written with `$crate`, since Core names it too, and one of `verbatim-model`'s joins the `pub use` there. Core's keys come only from this section until a second one needs them.
   - `[audio]` and `[theme]`: a setting that the audio device and the audio thread start with is also a field of `PlayerConfig`, and one that the renderer is given a field of `ThemeOptions`.
   - `[speech]`: what every synthesizer has a value of its own for is a row of `SpellingConfig`, not of `SpeechConfig`.
   - Any section: a row whose type is itself a section ends with that type's `keys` in place of how it stands to NVDA's.
2. A control on a page, or its line in `NO_CONTROL` with the reason. A setting that nothing reads yet has neither: its row ends with `until` and the work that will read it, and the test fails one that has the mark and a control or a line.
3. What reads it, which no test can tell: the review checks that something does, or that the row is marked. Core makes no key of a marked row of `[reader]`, so reading it through the profiles does not compile until the mark is taken off. Nothing stops a read of a marked field from the file's own types, so for any other section the review checks that too. The work that first reads the setting takes the mark off and gives it its control or its line. A part that holds a copy is told from `Shared::replace_file`. One that can refuse the value needs a request and an answer, as the audio device has.
4. Its line in `crates/deterministic/verbatim-settings/src/defaults.toml`, which pins the file's text, and its entry in [Settings file format](../../reference/settings-format.md), which a test asks for.

A new section is a `section!` and its row in `file!`, which begins with the struct of `Settings` it is in: `global` if no configuration profile may change it, `per_profile` if one may. A section is wholly in one of the two, so a setting of the other kind goes to another section. NVDA's sections that only its base configuration has are `BASE_ONLY_SECTIONS` in `nvda/source/config/__init__.py`. The file shows nothing of it: its sections follow the order of the rows.

**A control** is one line of a page: a call that names the setting, the message of its label (`crates/verbatim-i18n/i18n/en/verbatim.ftl`) and its kind. A choice (`choice`) takes its values, with their words and order, from the setting's type, and beside it goes a function that gives each its label, in which the compiler asks for a new one. With a control can go a text that explains it (`explained`), a question before some of its values are kept (`asking`) and a check box that makes it unavailable (`off_while`). A synthesizer's own controls need no line, since they are made from what it describes; a text that explains one goes by the setting's id, for every synthesizer that has it (`explains`, `crates/verbatim-gui/src/dialog/own.rs`).

**A new kind of control** is a variant of `Kind`. Then the compiler asks for its value in `dialog.rs` and its form in `dialog/window.rs`, a variant of `ControlKind` (`bridge.rs`). It asks for nothing in `cpp/gui.cpp`, where `Build` makes the widget and `ShowPosition` gives it its value: `Build` ends Verbatim at a kind it does not know, and `ShowPosition` passes over a widget it does not know.

**A page** is an entry of `pages`, its name in `PageId` and its title's message. It gets no key of its own ([the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/system.md#keys-that-open-a-window-of-the-settings)).

**An explanation** is shown on the screen and heard too: a page's once as the focus enters the page, a control's each time the control is focused, and that of a list of check boxes as the focus enters the list, not with each item. The shown text is a multi-line field outside the Tab order, and the page or the control has the same words as its accessible description. A typed number is two native windows, and the description is that of its text field, which has the focus (`crates/verbatim-gui/src/description.rs`). The types let three be written that are neither shown nor heard: the explanation of one check box in a list, of a name with its button, and of Select Synthesizer or its list. A group has none to write. Each is built with its first use. A page that does not fit scrolls to the control focused, with its label and its text, since Tab stops at neither. A static text or a single-line field would be said twice, since both readers take those as the dialog's own text.

`cargo run -p verbatim-gui --example settings_dialog` shows the dialog without Core.

## The synthesizer and its settings

How a request and its answer work in speech is in [Speech](speech.md), "The messages" and "The synthesizer's hosts". The rules on Core's side are in the docs of `machinery/settings_apps_and_rules/settings/speech.rs`; those that a command or a control stands on:

- A setting and its value are one, `verbatim_model::synth::Setting`, from the synthesizer's host to the dialog's control. Its value is always one it can have, checked as the host's message is read. After a change the host tells the values alone, without its lists of voices, and speech puts them in; one that a setting cannot have is logged, and the setting left out.
- `Core::ring_settings` gives the running synthesizer's settings, each at the value last asked of it. The dialog is shown the same.
- A command asks for the value, then says it, so the words are heard with it.
- Of the values stepped to, Core holds the newest alone, and saves it only where the answer gives it. One refused, clamped or dropped is logged, and the file keeps the user's, also where an earlier step then runs.
- A value that differs and was not asked for is never saved. It may be one that a restart dropped, of which Core is not told, and saving it would replace the user's. The first driver that changes another setting with the voice needs the reducer to tell Core which values moved.
- Before a synthesizer runs, and in a switch, there is no setting to change, and the ring's keys say and do nothing (Dickson, 2026-12-27).

### Another synthesizer

A `ChooseSynthesizer` waits for speech, which is asked for the one chosen, then the one that runs, then the rest, each with the file's values alone. The steps and tries of the one that ran end unsaved, since no answer will tell that they ran. Until the answer nothing is tried and no second switch begins.

**The choice is saved once the synthesizer runs,** whatever the settings dialog then does: Cancel there does not undo it, and closing Select Synthesizer does not stop it. Where another runs in its place, nothing is written, so a fallback never becomes the user's choice, and the user is told in a box. Choosing the one that runs saves the choice and starts nothing.

## The keyboard

The hook cannot refuse its rules, so a change is in effect and saved in its step, and the hook gives no answer. It gets the configuration and the gestures as one table, so a change of several settings gives one, one that alters nothing gives none, and no key is judged by half of a change. Core keeps no copy of the rules it sent: they are worked out from the file before and after. How the table is handed over is in [`verbatim-input-windows`' docs](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs), "The table of keys", and a key held through a change in [Holding caret keys](key-holding.md), "Keys held as the rules change".

## The audio settings

The sounds' volume is read as each sound is played. The awake time is in effect and saved at once, and the audio thread is told. Where that takes no more, a warning in the log says that the time holds from the next start.

### Another audio device

Core asks the audio thread for it directly, and only the answer puts it in effect. How the audio thread changes over is in [The audio device](audio-device.md), "Its settings".

- **All else that the Keep names is taken and saved at once.** The Keep is not answered yet: the device waits in Core.
- **If the device opens,** it is written, and the save that follows answers the Keep.
- **If not,** it is never written and the one before stays in use. The file is saved once more, so that the answer tells both that the device could not be used and whether the rest was saved (Claude, 2026-12-28).
- **While one is out,** a Keep that names any device, the file's own among them, is refused for the device alone, as `NotRunning`: the one on its way would replace it unasked (Claude, 2026-12-28).
- **A value that is no name of a device** refuses the whole Keep, since only a defect sends one (Claude, 2026-12-28).
- **There is always one answer.** A choice that finds the audio thread's lane full, or the mixer stopped, has not opened.
- **Whether its effects are left out** is one choice with the device: a Keep that names either or both asks once, and what is said of the device here is said of the two. A refusal names the device, whichever was changed (Claude, 2027-01-01).

**The list of devices** is the Audio page's. The GUI's thread asks Windows for it as the page is first shown, once each time the dialog is opened, and Core has no part in it.

- A device in the settings that is not in the list is shown as the default, and the next OK or Apply asks for that, as in NVDA. A page never shown changes nothing.
- With each device goes whether it can play without effects, the default one's too. The check box for that (`Kind::SkipEffects`) is on the page only while the device shown there can, which the dialog's state decides and the C++ shows. Hidden, it is disabled too, since Windows still acts on the mnemonic of a control that is only hidden; Tab passes it and the page is laid out without it; what it holds is kept, and is sent if the user changed it, which cuts speech as any change of it does, though the device plays as before.
- Where Windows gives an error the control is unavailable, so OK cannot replace the user's device, and the page's explanation says so.

## Sequences a change must not break

- **A voice that is gone is asked for.** The host keeps its voice, and the answer names that one. The refusal is logged, and the file keeps the voice it had.
- **A rate tried, applied, and refused by speech.** The file keeps what it had, and the control shows what runs.
- **A value tried ends the host, and the user applies it and quits before the answer.** It never reaches the file, so the next start is unharmed.
- **A rate tried, stepped by the ring, then OK or Cancel.** The step stays.
- **Select Synthesizer's OK, Escape twice, then the menu's Settings item.** The page waits until a synthesizer runs. If the switch failed, the page opens and the box comes over it: Core shows the page first, and the GUI opens no box while the menu's Settings item waits for its page with the settings dialog closed, since a box refuses a page. With the dialog open the box may come first, and the user then hears the refusal for a window that is already there. A page asked for while a box is up is refused.
- **A switch ends, or a failure is told of, while Verbatim's menu is up.** What Core says is taken, and any box shown, once the menu has closed. A window that opened or closed under it would end the menu, and the keys meant for it would go to the settings dialog. A quit does not wait.
- **The settings dialog is shown and a switch begins before the GUI has acted on either.** The dialog opens as its own message shows, with the synthesizer that ran then, and takes what came after.
- **A new audio device does not open, with the sounds' volume changed beside it.** The volume is saved. The box comes over the dialog, which stays open and shows the device before.
- **A failure is told of while Select Synthesizer is open over the settings dialog.** The box comes over Select Synthesizer, whichever asked, so closing it leaves the user there. One that comes while another box is up, a question among them, opens once that has closed: two over one window would leave the focus on that window, still disabled, as the second closed. Any box goes over the front dialog, or over the hidden frame where none is open.
- **OK, then Change... before Core has answered.** Select Synthesizer opens, and the settings dialog stays open under it and after it, as after Apply.
- **An audio device chosen, and Verbatim quits before it has opened.** The file has the one before.
- **Core is started again.** A change whose step panics is never posted, and one posted is lost if Core dies before the saver's rename; the old file is then whole. A dead Core's write already in the kernel can land after the new Core has read the file. Its unfinished work can also make a good file unreadable to the new Core, which then starts on the defaults and moves the file to the backup, or saves nothing while it cannot be moved.

## Cost and limits

A save takes the saver about 1.5 ms at the median and 2.3 ms at the worst, of 20 on the development machine. Core's exit waits at most 2 seconds for it.

- **A quit before speech's answer loses the value,** a step's or a kept try's. The answer waits for the host's start if it is down, for the speech it has still to finish, and for the jobs ahead in Core's queue. NVDA keeps such a change at a clean quit ([the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/speech-audio.md)).
- After an Apply of a value that speech then refuses, the file keeps its older value, though another runs, until that setting is next changed. A value applied before its answer, then replaced by another try of the same setting and cancelled, goes back to the file's older one. A step of the ring just after Escape may start from the value tried.
- A failed save of a step, or of a try kept before its answer, is only logged.
- An open dialog is not told of a value that the ring or another command changes, until Core next answers it. Nor is one opened again before speech has gone back from a Cancel, which may show the value tried.
- Core learns of a speech value that a restart dropped only from the answer to its next request. Until then the ring says the older value, and sounds that follow the voice keep to an older volume.
- A voice that OneCore no longer has is accepted and saved, since its driver checks against the list it read at its start. Words then fail until another voice is asked for or a host starts again, which refuses it.
- A value that a host accepts, and then crashes at as it speaks, is saved too, and given again at each start.
- If a driver hangs as a device opens, the Keep is not answered and no other device can be chosen until Verbatim starts again, and a failed save of what else that Keep named is told to nobody. While Windows is slow to list the devices, Verbatim's windows are frozen.
- A command pressed while the keyboard layout is being changed may be lost (Dickson, 2026-12-28). Where the new layout gives its gesture another command, that one runs (Claude, 2026-12-28); no gesture has two such commands yet. The hook judged the key by the old table, and Core finds its command by the new settings. NVDA runs the old layout's.
- A settings file that was moved to the backup is told of to nobody where Verbatim quits or Core ends before a synthesizer runs, since the next start finds the defaults. The log has it.
- A hand edit while Verbatim runs is overwritten by the next save, and a key Verbatim does not know is dropped by it. The file has no schema version.
- A write that fails is not tried again until the next change, Keep or save command.
- A copy of Verbatim on the secure desktop would run a second saver. What it is to do waits for Dickson, with [the secure screens](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/secure-screens.md).
