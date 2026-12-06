# Positional sound

Sounds placed in space: NVDA's sound split, which puts Verbatim's audio in one channel and other applications in the other; NVDA's mouse audio coordinates, a tone whose pitch and pan follow the pointer; and Verbatim's own positioned earcons, which say where an object is on the screen or in a list, as NVDA's Unspoken and audio-theme add-ons do. It depends on the mixer in the speech and audio process and on mouse tracking.

NVDA's behaviour is described in [Audio](../nvda/audio.md) and [Sonification](../nvda/sonification.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the sound split, not yet shaped); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions", "Source organization" and "How the port is run".
- [ADR 0007: The rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "What lives in Core and what in extensions", "How the source is organized" and "Verification".
- CLAUDE.md, "Who decides": the items below marked as waiting for Dickson are his; work on everything else goes on.

## Designs needed before building

- The positional sound design. It must decide:
  - the mixer playing a sound at a position, and a theme naming a position as an attribute of an indication's sound;
  - positioned playback for extensions through packaged sounds;
  - sound split's per-session volume changes on other applications' audio sessions, and their restoration when Verbatim exits or is replaced (`nvda/source/audio/soundSplit.py:159`, `nvda/source/audio/soundSplit.py:227`), with the process that owns them.
- Waiting for Dickson:
  - positioned playback in the extension API, an addition;
  - which process changes other applications' session volumes.

## NVDA's items

Every row of the port list in this phase (11 rows), one item per behaviour, with key bindings grouped onto their command. A disposition names where the behaviour goes; "Verbatim: not yet" is replaced by the feature's home once built.

### Mouse audio coordinates

- [ ] Command `toggleMouseAudioCoordinates`: Toggles beeps that report mouse coordinates as the mouse moves. NVDA: `nvda/source/globalCommands.py:3166`. Disposition: Core; mouse position as stereo tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinatesOnMouseMove`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:157`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinates_detectBrightness`, `boolean(default=False)`. NVDA: `nvda/source/config/configSpec.py:158`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinates_blurFactor`, `integer(default=3)`. NVDA: `nvda/source/config/configSpec.py:159`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinates_minVolume`, `float(default=0.1)`. NVDA: `nvda/source/config/configSpec.py:160`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones; Verbatim's themes have no mouse tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinates_maxVolume`, `float(default=1.0)`. NVDA: `nvda/source/config/configSpec.py:161`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones; Verbatim's themes have no mouse tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinates_minPitch`, `integer(default=220)`. NVDA: `nvda/source/config/configSpec.py:162`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones; Verbatim's themes have no mouse tones. Verbatim: not yet.
- [ ] Setting `mouse.audioCoordinates_maxPitch`, `integer(default=880)`. NVDA: `nvda/source/config/configSpec.py:163`. Disposition: port to the speech and audio process's settings; mouse position as stereo tones; Verbatim's themes have no mouse tones. Verbatim: not yet.

### Sound split

- [ ] Command `cycleSoundSplit`: Cycles through sound split modes (NVDA: `kb:NVDA+alt+s`). NVDA: `nvda/source/globalCommands.py:5417`. Disposition: Core; sound split places speech and sounds by channel. Verbatim: not yet.
- [ ] Setting `audio.soundSplitState`, `integer(default=0)`. NVDA: `nvda/source/config/configSpec.py:69`. Disposition: port to the speech and audio process's settings; sound split places speech and sounds by channel. Verbatim: not yet.
- [ ] Setting `audio.includedSoundSplitModes`, `int_list(default=list(0, 2, 3))`. NVDA: `nvda/source/config/configSpec.py:70`. Disposition: port to the speech and audio process's settings; sound split places speech and sounds by channel. Verbatim: not yet.

### NVDA mechanisms behind the items

- [ ] Sound split applied to every audio session, new sessions included, by setting channel volumes; Verbatim's own output panned to its side. NVDA: `nvda/source/audio/soundSplit.py:184`, `nvda/source/audio/soundSplit.py:127`. Disposition: port. Verbatim: not yet.
- [ ] Volumes restored when sound split is turned off or Verbatim exits. NVDA: `nvda/source/audio/soundSplit.py:227`. Disposition: port. Verbatim: not yet.
- [ ] Mouse audio coordinates: a tone at each mouse move, pitch by height, pan by horizontal place, volume by brightness when detection is on. NVDA: `nvda/source/mouseHandler.py:74`, `nvda/source/mouseHandler.py:215`. Disposition: port to Core's mouse feature. Verbatim: not yet.

## Verbatim's own work

- [ ] The mixer plays a sound at a position.
- [ ] A theme names a position as an attribute of an indication's sound.
- [ ] Positioned playback for extensions through packaged sounds.
- [ ] An earcon theme with positions ships.

## Verification

- Unit tests of the mixer's panning against exact sample values.
- WASAPI loopback capture on this machine checks the channels of a positioned sound and of sound split.
- Live end-to-end: one scenario hears an object's sound panned by its place on the screen.
- Matrix cells: none beyond the bounding rectangle reads already listed.

## Exit

- Every item above is checked, or ruled out with its reason written on the item.
- Each difference from NVDA's speech in this phase's recordings has its parity ledger entry.
- Once all of NVDA's functionality in this area is implemented, the area's NVDA recordings are retired.
- A scripted scenario hears an object's sound panned by its place on the screen.

## Progress

Parity: 0 of 14 NVDA items in scope done.

Verbatim's own: 0 of 4 done.

Out of scope: 0 rows of this phase (no discontinued application, add-on store or usage statistics row falls in it).
