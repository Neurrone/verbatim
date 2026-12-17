# verbatim-config

Portable configuration next to `verbatim.exe`. `settings.toml` is the
configuration, the base of Core's profile stack
([verbatim-core-rewrite](verbatim-core-rewrite.md), "Settings"); profiles
are not yet stored in it. The `themes` folder holds
the user's themes, one directory each, and the `sounds` folder beside the
program holds the shared sounds the built-in default theme plays.

Public API:

- `Settings` — the `settings.toml` schema: `locale`, `log_level`,
  `verbatim_keys`, `keyboard`, `uia`, `speech`, `reader`,
  and `theme` (see "Themes" below).
- `Level`, `LevelSetting` — re-exported from
  [verbatim-log](verbatim-log.md): `log_level` is `"disabled"`, `"info"`, the
  default, `"debug_warning"`, `"input_output"` or `"debug"`. Any other text is
  kept as it was written, and Core warns of it and logs at `info`.
- `Theme`, `Indication` and the other theme types ("Theme types" below).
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
    the newest are kept. Both limits are `TerminalLines`, kept between 1
    and `MAX_TERMINAL_LINES` as they are made or read from the file
    (`verbatim-model`).

  `report_terminal_output`, the two limits and `speak_terminal_passwords` are the Terminal settings
  (`docs/parity/system.md`, "The terminal settings"), set on the settings dialog's Terminal page and, for "Report new
  output", with Verbatim+5.
- `VerbatimKeys` — re-exported from `verbatim-model`, which the hook's
  `DecisionConfig` holds it from: which keys act as the Verbatim modifier (`caps_lock`,
  `insert`, `numpad_insert`) plus `share_modifier`, which passes the
  modifier's own transitions down the hook chain for a screen reader
  running behind Verbatim.
- `KeyboardConfig`, `KeyboardLayout` — the active gesture-binding layout
  (`desktop`, the default, or `laptop`), the `keyboard` section, with
  NVDA's two speech interrupt settings, both `true` by default:
  `speech_interrupt_for_characters` (a typed character, or Shift, cuts
  speech off) and `speech_interrupt_for_enter` (Enter cuts speech off),
  which the app maps to `verbatim-input`'s `DecisionConfig`. Exposed
  only in `settings.toml`; a GUI choice arrives with the configurability phase's
  gesture remapping. `KeyboardLayout` is `verbatim-model`'s, which `verbatim-input`'s
  `bindings_for` takes too.
- `UiaConfig` — the `uia` section, developer settings for the UIA client:
  `remote_operations` (on by default) lets outposts read a UIA focus's
  ancestry with one remote operation inside the application's provider;
  `remote_operations = false` forces the classic walk, one round trip per
  ancestor, for diagnosing a provider and for before-and-after
  measurements. Read once at startup: `verbatim-app` hands it to the
  supervisor, which passes `--classic-uia` to each outpost when it is off.
- `SpeechConfig`, `ConfigValue` — active synthesizer plus per-synthesizer
  setting values, keyed by synth id then setting id so switching synths
  never loses the other synth's values.
- `ThemeConfig` — the `[theme]` section (the theme's `id`, `default` for
  the built-in default theme, and the `ThemeOptions` flattened beside it).
- `ConfigStore` — `load(root)`, `from_settings(root, settings)`,
  `settings()`, `settings_mut()`, `save_settings()`,
  `ensure_files_exist()`, `themes_dir()`, and `sounds_dir()`
  (the `THEMES_DIR` and `SOUNDS_DIR` folders beside the executable). In
  Verbatim it is the startup load and the file's format only: nothing
  shares it while Verbatim runs, and the app's saver thread writes the
  file whole with `from_settings` and `save_settings`, each section handed
  to it by the one thread that owns it (verbatim-app).

- `themes` (a public module) — theme files, described under "Theme
  files" below: `LoadedTheme` (a theme, its directory, and its
  problems; `builtin()` and `sound_path`), `ThemeError`, `MANIFEST`,
  `parse_theme`, `theme_to_toml`, `is_valid_theme_id`, `sound_path`,
  `validate_theme`, `find_theme`, `list_themes`,
  `save_theme`, `theme_id_for_name`, `new_theme`, `rename_theme`,
  `remove_theme`, `add_sound`, `import_theme`, and `export_theme`.

## Themes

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
- `sound_volume`: the volume of sounds relative to speech, from 0 to 100,
  100 by default; a `SoundVolume`, so a value past 100 reads as 100.
- `sounds_during_say_all`: whether sounds play while say-all reads,
  `true` by default.
- `speak_sounded_indications`: whether indications reported by a sound
  alone are spoken as well, for learning a theme's sounds, `false` by
  default.

Configuration profiles (the configurability phase) are to name a different theme, such as a
proofreading theme for a word processor, and change the three settings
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
listed in "Theme types" below. A sound file the
theme's directory does not have is looked for in the shared `sounds`
folder. A theme is shared as a package, its directory zipped.

What loading a theme finds wrong is listed rather than refused: an
indication this version does not know, an indication reported by sound
alone with no sound, a sound file that is missing or cannot be decoded,
an unknown voice style, a gain above 400 percent. An indication whose
sound is unavailable is spoken instead, so nothing is lost by accident.

Theme files, implementation notes (`themes.rs` and `package.rs`). The
manifest is parsed with indications keyed by id, so an unknown id is a
problem rather than a parse error. An installed theme's id has one
source, its directory's name, whatever its manifest says (each way in,
listing, finding by id, making and importing, checks the name is a theme
id before loading); a package's id is its
manifest's, which `export_theme` writes from the directory's name, so a
folder copied and renamed by hand exports and imports under its new
name. `save_theme` writes the manifest atomically
and refuses the built-in default theme, which has no directory.
`new_theme` copies a theme's indications, voice styles, gain,
description, and the sound files in its directory under an id made from
the new name (numbered when taken); based on the default theme, it starts
with no differences. `rename_theme` changes only the name, so every
reference by id stays. `add_sound` copies a WAV file into a theme under
its own name, numbered when the theme has a different file by that name.
`export_theme` writes a zip of the manifest, its `id` set to the theme's
through `toml_edit` so the rest, comments and key order included, stays
as written (Claude, 2026-11-28), and the sound files in the theme's
directory that it uses, deflated, through a temporary file renamed into
place. `import_theme` reads a package whose manifest is at
its top level or in its single top-level folder, takes only the manifest
and WAV files with plain names there (at most 256 files, 16 MB each, and
64 MB in all), refuses an id that is invalid, taken, or `default`,
unpacks into a staging directory beside the themes, and renames it into
place, so a failure leaves nothing installed. Packages are read and
written with the `zip` crate, using a pure-Rust deflate. Unit tests round
trip a theme through its manifest and through export and import (a
folder renamed by hand included), parse
the documented example, list problems, list and find themes, and check
new, rename, remove, add-sound, a package zipped as a folder, and that
stray paths in a package are left out.

### Theme types

The types are in `theme.rs` and its folder, over the names of
[verbatim-model](verbatim-model.md). The reducer puts every fact into the
utterance as a typed span and consults the theme only to skip fetching
what is off; the presentation stage,
[verbatim-speech](verbatim-speech.md)'s, turns each span into words, a
sound, both, or nothing.

- `Indication`: one entry of the catalogue of everything Verbatim can
  report, with a stable id (`id`, `from_id`) that theme files use, and a
  `category` (`IndicationCategory`: roles, states, properties, text
  formatting, structure, events). `Indication::catalogue()` lists them all
  in display order: every role of `Role::ALL` (`role-link`), the spoken
  states (`state-checked`) and those spoken by their absence
  (`state-not-checked`), the properties (`description`, `shortcut`,
  `position`, `level`, `cell-coordinates`), text formatting
  (`spelling-error`, `grammar-error`, `font-name`, `font-size`, `color`,
  `background-color`, `font-attributes`, `strikethrough`,
  `underline-style`, `bullet-style`, `link`, `capital`), structure
  (`blank`, `skipped-lines`), and events (`app-not-responding`, `start`,
  `exit`, `error`, `browse-mode`, `focus-mode`, `suggestions-opened`,
  `suggestions-closed`, `progress`). A role's or state's id is its variant
  name in kebab case, so variants are never renamed. `of_segment` finds
  the indication a span reports, `None` for content, which is always
  spoken; `of_earcon` finds an event's.
- `Presentation`: `Off`, `Speech`, `Sound`, or `SpeechAndSound`; `speaks`
  and `sounds` read it.
- `IndicationSetting`: `report`, `sound` (a `SoundSource`, a WAV file name
  or a generated `Tone` of a frequency and duration), `gain` in percent
  (`DEFAULT_GAIN` 100, up to `MAX_GAIN` 400), replacement `words`, and a
  `voice` style's name.
- `VoiceStyle`: a named change of relative pitch, rate, and volume; only
  the pitch is applied.
- `Theme`: id, name, author, description, version, overall gain, voice
  styles, and the indications where it differs from the default.
  `builtin_default()` is the built-in default theme, id `default`, each
  indication with `Indication::default_setting`; `setting(indication)`
  falls back to the default for anything not mentioned (no chains);
  `differs` says whether an indication is changed; `problems` finds what
  is wrong without reading files; `reported` gives the details it reports
  (`ReportedDetails`).
- The default theme matches NVDA's defaults: everything spoken as NVDA
  speaks it; sounds where NVDA plays them by default (NVDA's files in the
  top-level `sounds` directory); Verbatim's own cues as tones (an
  application not responding, skipped terminal lines, and progress bars
  rising three octaves from 220 Hz, the pitch `verbatim-speech` computes);
  font name, size, color, background color, font attributes, and
  strikethrough off;
  links in text spoken; the kind of underline and bullet style off; and a
  capital raised in pitch.
- `ThemeProblem` and `is_plain_file_name`: what loading a theme found
  wrong (an unknown indication id, sound alone with no sound, a sound
  missing or unreadable, a sound file name that is not a plain name, an
  unknown voice style, a gain too high); a theme with problems still
  loads.
- `ThemeOptions`: the settings that go with a theme, the `[theme]` keys
  above but its `id`.
  `sound_gain(theme, setting, options)` is the gain a sound plays at: the
  theme's, the indication's and the sound volume together, for speech and
  the Theme page alike.
- `ReportedDetails`: the details the theme reports, each unless its
  indication is off: the node details (a `NodeDetailSet` of description,
  keyboard shortcut, position, level and a cell's row and column) and the
  text details (`TextDetails`). Core keeps it and chooses each request's
  details from it; no reader holds a copy. The property table names the
  setting that switches each property (`PropertyEntry::detail`), so a
  property set names its details (`NodeDetailSet::named_by`) and the
  settings choose a set (`NodeDetailSet::choose`).

## Settings files

Implementation notes: the settings file and a theme's manifest are
written through one atomic write (a temporary file renamed over the
target; `std::fs::rename` replaces on Windows).
`ensure_files_exist` materializes missing files with defaults at startup
(`settings.toml`, and an empty `themes` folder) so
they are discoverable and hand-editable, but never touches existing files.
A file that fails to load is an error from `load`; the app keeps it as
`settings.toml.corrupted.bak` and starts on the defaults, as NVDA does
(verbatim-app). The corollary: fields added to the schema later do not
appear in an existing file; they read as defaults until the file is
regenerated or saved.
