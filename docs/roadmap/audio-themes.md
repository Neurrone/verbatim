# Sound handling and audio themes

Themes map span semantics to presentation: a role becomes an earcon plus shorter speech, formatting becomes a sound, and capitals, quotes and emphasis become pitch or voice changes. Themes are data, switched at run time, and later packaged by extensions. Audio ducking waits for UIAccess, as NVDA offers it only in an installed copy (`nvda/source/audioDucking.py:180`).

Rules: NVDA's behaviour in [sonification](../nvda/sonification.md) and [audio](../nvda/audio.md).

## The work

### Sound handling, designed with the themes

How sounds are loaded, converted, kept and played is one design with the themes that need it, because a theme may bring many sound files.

- [ ] The design: when a theme's files are read and converted to the output's rate, on which thread, how much is kept in memory, and what happens as the theme or the output device changes.
- [ ] No sound's conversion holds up Core or speech. Today a sound is converted the first time it is played, on the thread that plays it, and again after the mixer's format changes (`crates/verbatim-audio/src/sound.rs`): about 3 ms for the start and exit sounds and 1.2 ms for the error sound in a release build, with a lock held that the other thread may wait for. NVDA leaves the conversion to Windows (`nvda/nvdaHelper/local/wasapi.cpp:287`).

### Own work

- [ ] One wrong value in a theme's file, such as a report word of a later version or a negative gain, costs that indication alone: it is named as a `ThemeProblem` and the rest of the theme is used. Today it refuses the whole theme, and only the log says so (`Manifest`, `crates/verbatim-themes/src/installed.rs`).
- [ ] An earcon theme beside the default theme, which matches NVDA's defaults plus Verbatim's own cues and the error sound for a spelling error (decided 2026-10-07).
- [ ] Themes switched at run time with no restart, and themes as packages from extensions.

### Audio and general options

- [ ] **`cycleAudioDuckingMode`**: Cycles through audio ducking modes which determine when NVDA lowers the volume of other sounds. `nvda/source/globalCommands.py:242`.
- [ ] **Setting `general.preventDisplayTurningOff`**: default boolean(default=true). `nvda/source/config/configSpec.py:31`. Legacy: the old product keeps the display on during say-all; the rewrite keeps that behaviour and adds the setting. Generated.
- [ ] **Setting `audio.audioDuckingMode`**: default integer(default=0). `nvda/source/config/configSpec.py:64`. Generated.
  - Its control is unavailable without UIAccess. With it, when a control can be used is said in one way, for every control: today `off_while` makes one unavailable, and a kind of its own, `Kind::SkipEffects`, hides one (`crates/deterministic/verbatim-settings/src/pages.rs`).
  - If the audio thread does the ducking, all that it is told of as it changes, and cannot refuse, goes to it as one value. Today the awake time alone is passed on by hand through some six files. This changes a recorded line, so recordings that hold it are made again.
- [ ] Setting `speech/__many__.beepForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:58`. covered: themes' capital indication by word or sound. Legacy: "Themes and sounds". Generated.

## Exit

- The earcon theme ships beside the default theme, whose output is unchanged.
- No sound's loading or conversion holds up Core or speech, with a theme of many sounds.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
