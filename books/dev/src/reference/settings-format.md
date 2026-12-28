# Settings file format

`settings.toml` sits next to `verbatim.exe` and is the base of Core's profile stack; profiles are not yet stored in it. The `themes` folder holds the user's themes, one directory each, and the `sounds` folder beside the program holds the shared sounds the built-in default theme plays. The keys below are `verbatim-settings`' `Settings`, which `verbatim-config` reads and writes.

## Sections

- `Settings` — the `settings.toml` schema: `locale`, `log_level`, `windows_crash_dumps`,
  `general`, `verbatim_keys`, `keyboard`, `uia`, `speech`, `reader`,
  and `theme` (see "Themes" below).

  A number beyond its setting's range, however far, costs only that setting: it
  is used as the nearer end of the range, Core warns in the log with the
  setting's key, and a save keeps the number as it was written until the user
  sets another. Any other value a key does not take, such as text or a fraction
  for a number, and a number TOML itself cannot hold (beyond 64 bits), makes the
  whole file one that fails to load, but for a `log_level` that is other text.
- `Level`, `LevelSetting` — re-exported from
  `verbatim-log`: `log_level` is `"disabled"`, `"info"`, the
  default, `"debug_warning"`, `"input_output"` or `"debug"`. Any other text is
  kept as it was written, and Core warns of it and logs at `info`.
- `verbatim_keys`: the keys that act as the Verbatim key. `caps_lock`, `insert`
  (the Insert key apart from the numpad) and `numpad_insert` are each `true` or
  `false`, and left out until chosen. With none of the three given, the default
  of the keyboard layout holds: both Insert keys, and Caps Lock too in the
  laptop layout. With any given, they are the user's choice in every layout, and
  one left out is as the default of the file's layout has it. If that leaves no
  key, the layout's default is used, Core warns in the log, and the next save
  leaves the three out. `share_modifier`, `false` by default, passes the Verbatim
  key's own presses on, for another screen reader running behind Verbatim.
- `windows_crash_dumps`: `true` lets Windows Error Reporting handle a Core
  or a reader that fails fast, an end no code of Verbatim's can see, so
  that Windows keeps its own crash dump of it where the machine is set to
  keep any ("Crash dumps" in [troubleshooting](../how-to/troubleshooting.md)).
  `false`, the default, ends the process at once. Windows holds a process it
  reports for seconds, with no speech meanwhile, and the guardian can end a
  Core held so and log it as a hang, not a crash. Core reads it as Verbatim
  starts and hands it to each reader, so a change takes effect at Verbatim's
  next start. A fast fail before Core has read the file, and the guardian's
  own, are never left to Windows.
- `GeneralConfig`: the `[general]` section. `play_start_and_exit_sounds`,
  `true` by default, plays a sound as Verbatim starts and as it exits. A change
  holds from the next start or exit. NVDA's "Play sounds when starting or
  exiting NVDA".
- `ReaderSettings`, `TypingEcho`, `SayAllUnit` — re-exported from
  `verbatim-model`, which the reducer reads them from; the `[reader]`
  section, every key with NVDA's default:
  - `speak_typed_characters`: `"off"`, `"edit_controls"` (only in edit
    controls and other places text can be typed), the default, or
    `"always"`. NVDA's "Speak typed characters".
  - `speak_typed_words`: the same choices, `"off"` by default. NVDA's
    "Speak typed words".
  - `follow_caret`: the review cursor follows the caret, `true` by default
    ("caret moves review cursor", toggled with Verbatim+6).
  - `delayed_character_descriptions`: describe the character the caret moves
    to by a key that moves it by one, "b", then "Bravo" after a second, `false`
    by default. A character with no description, such as a comma, has none.
    The synthesizer makes the pause, and Windows OneCore voices shorten it at
    a fast rate, in NVDA too.
    NVDA's "Delayed descriptions for characters on cursor movement". The
    command that turns it on and off has no key, as in NVDA.
  - `say_all_unit`: `"sentence"` (by sentence where the text can be split
    into sentences, by line otherwise; the default), `"paragraph"`, or
    `"line"`. NVDA's "Say all reads by".
  - `keep_display_on`: keep the display on while say-all reads, `true` by
    default. NVDA's "Prevent display from turning off during say all".
  - `speak_terminal_passwords`: echo characters typed into a terminal at
    once rather than when the terminal shows them, `false` by default.
    NVDA's "Speak passwords in all enhanced terminals".
  - `report_terminal_output`: speak new output in terminals, `true` by
    default ("Report new output", toggled with Verbatim+5).
  - `report_background_progress_bars`: indicate progress bars in
    background windows as well, `false` by default, NVDA's "Report
    background progress bars", with no place in the dialog yet.
  - `terminal_full_lines`: "Lines spoken in full", 30 by default: up to
    this many lines of terminal output waiting to be spoken are all
    spoken.
  - `terminal_last_lines`: "Last lines to speak", 30 by default: when more
    are waiting, the older ones become "skipped N lines" and this many of
    the newest are kept. Both limits are `TerminalLines`, used within 1
    and `MAX_TERMINAL_LINES` (`verbatim-model`).

  `report_terminal_output`, the two limits and `speak_terminal_passwords` are the Terminal settings
  (`docs/parity/system.md`, "The terminal settings"), set on the settings dialog's Terminal page and, for "Report new
  output", with Verbatim+5.
- `KeyboardConfig`, `KeyboardLayout` — the active gesture-binding layout
  (`desktop`, the default, or `laptop`), the `keyboard` section, with
  how soon a press counts with the one before it, and
  NVDA's two speech interrupt settings, both `true` by default:
  `speech_interrupt_for_characters` (a typed character, or Shift, cuts
  speech off) and `speech_interrupt_for_enter` (Enter cuts speech off).
  `multi_press_timeout_ms`, a `MultiPressMs`, is NVDA's "Multiple key press
  timeout", from 100 to 20000 milliseconds and 500 by default: a command that
  differs by how often it is pressed counts presses by it, and a Verbatim key
  tapped twice within it goes to Windows. The hook gets the two
  interrupts and this time in `verbatim-input`'s `DecisionConfig`. Exposed
  only in `settings.toml`: the settings dialog's Keyboard panel is built in
  [the GUI phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/gui.md), and the controls for these four in
  [the keys phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/keys.md). The layout chooses the gestures of the commands whose
  gestures differ by it, and the default keys of `verbatim_keys`.
- `UiaConfig` — the `uia` section, developer settings for the UIA client:
  `remote_operations` (on by default) lets outposts read a UIA focus's
  ancestry with one remote operation inside the application's provider;
  `remote_operations = false` forces the classic walk, one round trip per
  ancestor, for diagnosing a provider and for before-and-after
  measurements. Read once at startup: Core passes
  `--classic-uia` to each outpost when it is off.
- `SpeechConfig`, `ConfigValue` — active synthesizer plus per-synthesizer
  setting values, keyed by synth id then setting id so switching synths
  never loses the other synth's values. `drop_stale_focus_speech`, on by
  default, drops a focus's announcement once the focus has left it; off,
  only what stops all speech cuts it, as with NVDA's "Attempt to cancel
  speech for expired focus events" off. `trim_leading_silence`, on by
  default, leaves out the silence a synthesizer starts each part of its
  speech with, as NVDA's "Trim leading silence in speech audio" does; a
  change holds from the next part on. Of this section Verbatim saves
  only a synthesizer's value changed by the settings ring, once it runs: one
  a synthesizer refuses is logged, and the file keeps its own.
- `SpellingConfig`: the `[speech.spelling.<synthesizer>]` sections, how each
  synthesizer says characters, with NVDA's defaults for a synthesizer or a key
  left out. The values of the synthesizer that runs hold; none is given to it.
  `capital_pitch_change`, -100 to 100 and 30 by default, is added to the pitch
  setting for a capital said on its own; 0 leaves the pitch.
  `say_cap_for_capitals`, off by default, says "cap" before it, unless the theme
  has its own words for a capital. A theme that does not have speech tell of
  capitals has neither. `use_spelling_functionality`, on by default, tells a
  synthesizer that has a spelling mode, which eSpeak NG alone does, that a
  letter or a digit is a character.
- `AudioConfig`: the `[audio]` section, for the sounds Verbatim plays and the
  audio device.
  `output_device`, `awake_seconds` and `white_noise_volume` are its
  `PlayerConfig`, which the audio device and the audio thread are made from.
  `output_device`, an `OutputDevice`, is the device that speech and sounds are
  played on, as NVDA's "Audio output device": `default`, or the ID Windows gives
  an output device, such as
  `{0.0.0.00000000}.{2f3b1c8e-0d4a-4b7e-9a61-5c0e7d1f2a34}`. While the ID names
  no device that is there, the default one is played on, with no warning. The
  file is read as Verbatim starts; a change in the settings dialog holds at once,
  if the device opens.
  `sound_volume`, a `SoundVolume`, is the sounds' volume, from 0 to 100
  percent of how loud each is recorded, 100 by default. Speech has no volume
  here: each synthesizer has its own, among its settings, and no volume is over
  both. A `sound_volume` in `[theme]` is ignored without a warning, like any key
  no field names, and the next save leaves it out.
  `sound_volume_follows_voice`, off by default, is NVDA's "Volume of NVDA
  sounds follows voice volume": sounds are as loud as the running
  synthesizer's volume says, and `sound_volume` counts only while there is
  none to follow: before a synthesizer runs, with one that has no volume, and
  for the exit sound.
  `awake_seconds`, an `AwakeSeconds`, is how long the audio device is kept
  awake after the last sound, from 0 to 3600 seconds, 30 by default, as NVDA's
  "Time to keep audio device awake after speech"; with 0 it never is. The
  file is read as Verbatim starts; a change in the settings dialog holds at once.
  `white_noise_volume`, a `WhiteNoiseVolume`, is how loud white noise is, from 0
  to 100, as NVDA's `whiteNoiseVolume`, which its settings dialog does not show.
  Above 0, the noise is played from speech or a sound to the end of
  `awake_seconds`, for a device that sleeps through silence; at 0, the default,
  or with `awake_seconds` 0, there is none. It is read as Verbatim starts.
- `ThemeConfig` — the `[theme]` section (the theme's `id`, `default` for
  the built-in default theme, and the `ThemeOptions` flattened beside it).


One model for verbosity, speech, and sounds. A theme decides, for
everything Verbatim can report (each an indication: a role such as "link", a state such as "checked", a
description, a spelling error, browse mode switching on, and so on),
whether it is reported, and how: in words, by a sound, by both, or not at
all. It also holds the sounds, replacement words, and voice styles that
go with them. NVDA's separate verbosity checkboxes, such as reporting
object descriptions, are indications in the theme rather than settings
of their own.

The built-in default theme speaks everything as NVDA speaks it and plays
sounds where NVDA plays them by default, with NVDA's own sounds: the
browse and focus mode sounds, suggestions appearing and going away,
errors, start and exit, and the spelling error sound alongside the words
"spelling error". Verbatim adds tones of its own for an application that
is not responding, for terminal output skipped as too much to read, and
for progress bars. It cannot be changed; a changed version of it is a new
theme. Every other theme stores only where it differs from the default,
so anything it does not mention, including what later versions of
Verbatim add, is reported as the default theme reports it.

The `[theme]` section of `settings.toml`, each key optional:

- `id`: the theme in use, `default` for the built-in default theme or
  the id of a theme in the themes folder.
- `sounds_during_say_all`: whether sounds play while say-all reads,
  `true` by default.
- `speak_sounded_indications`: whether indications reported by a sound
  alone are spoken as well, for learning a theme's sounds, `false` by
  default.

Configuration profiles ([their phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/profiles.md)) are to name a different theme, such as a
proofreading theme for a word processor, and change the two settings
beside it, a profile that names none using the theme of `settings.toml`.
They are to hold no per-indication settings: to present something
differently in one application, make a theme for it and choose it in that
application's profile.

Theme files. A theme is a directory in the `themes` folder named by its
id (lowercase letters, digits, hyphens, and underscores): a manifest,
`theme.toml`, and its sound files. The manifest holds `id`, `name`,
`author`, `description`, `version`, `gain` (percent, applied to all its
sounds), `[voice_styles.<name>]` tables (`pitch`, `rate`, and `volume`
changes from -100 to 100; only the pitch is applied so far), and an
`[indications.<id>]` table for each indication where it differs from the
default theme, with `report` (`off`, `speech`, `sound`, or
`speech-and-sound`), `sound` (a WAV file name, or a tone such as
`{ frequency = 880, duration = 40 }` in hertz and milliseconds), `gain`
(percent, 100 by default), `words` (spoken in place of the indication's
own words, or before them when it carries content of its own, such as a
description), and `voice` (a voice style's name). Indication ids are
listed by `Indication::catalogue()`; a role's or state's id is its variant name in kebab case (`role-link`, `state-checked`).
A theme file may also name the states a web page adds that are spoken, which
that list leaves out: `state-on` and `state-not-on` ("on" and "off"),
`state-autocomplete` ("has auto complete"), `state-iconified`,
`state-pinned` and `state-editable`. A sound file the
theme's directory does not have is looked for in the shared `sounds`
folder. A theme is shared as a package, its directory zipped.

What loading a theme finds wrong is listed rather than refused: an
indication this version does not know, an indication reported by sound
alone with no sound, a sound file that is missing or cannot be decoded,
an unknown voice style, a gain above 400 percent. An indication whose
sound is unavailable is spoken instead, so nothing is lost by accident.



Implementation notes: the settings file and a theme's manifest are
written through one atomic write (a temporary file, flushed, then renamed
over the target; `std::fs::rename` replaces on Windows).
Core's saver thread does every write of `settings.toml`
(`crates/verbatim-core-shell/src/saver.rs`); a theme's manifest is written by
the GUI thread, as its theme page saves it.
Its first act at start (`first_act`) writes a missing `settings.toml` with the
defaults and makes an empty `themes` folder, so that
they are discoverable and hand-editable, but never touches a file that loaded.
A file that fails to load is `Loaded::Unreadable`; it is kept as
`settings.toml.corrupted.bak`, in place of an older one, and Core starts on the defaults, as NVDA does.
While it cannot be kept, as when another program holds it, no save writes over it. The corollary: fields added to the schema later do not
appear in an existing file; they read as defaults until the file is
regenerated or saved.
