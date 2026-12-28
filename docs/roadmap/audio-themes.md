# Audio themes

Themes map span semantics to presentation: a role becomes an earcon plus shorter speech, formatting becomes a sound, and capitals, quotes and emphasis become pitch or voice changes. Themes are data, switched at run time, and later packaged by extensions. Audio ducking waits for UIAccess, as NVDA offers it only in an installed copy (`nvda/source/audioDucking.py:180`).

Rules: NVDA's behaviour in [sonification](../nvda/sonification.md) and [audio](../nvda/audio.md).

## The work

### Own work

- [ ] An earcon theme beside the default theme, which matches NVDA's defaults plus Verbatim's own cues and the error sound for a spelling error (decided 2026-10-07).
- [ ] Themes switched at run time with no restart, and themes as packages from extensions.

### Audio and general options

- [ ] **`cycleAudioDuckingMode`**: Cycles through audio ducking modes which determine when NVDA lowers the volume of other sounds. `nvda/source/globalCommands.py:242`.
- [ ] **Setting `general.preventDisplayTurningOff`**: default boolean(default=true). `nvda/source/config/configSpec.py:31`. Legacy: the old product keeps the display on during say-all; the rewrite keeps that behaviour and adds the setting. Generated.
- [ ] **Setting `audio.audioDuckingMode`**: default integer(default=0). `nvda/source/config/configSpec.py:64`. Generated.
- [ ] Setting `speech/__many__.beepForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:58`. covered: themes' capital indication by word or sound. Legacy: "Themes and sounds". Generated.

## Exit

- The earcon theme ships beside the default theme, whose output is unchanged.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
