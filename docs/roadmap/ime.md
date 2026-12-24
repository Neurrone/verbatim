# Input composition and IME

Composition, reading strings and candidates, read through UI Automation where it serves and through the injection helper where NVDA reads from inside the application.

Designs: which source echoes typed characters (`nvda/source/keyboardHandler.py:178`), how the helper tells of a composition without the application waiting ([ADR 0013](../../books/dev/src/reference/adr/0013-the-helper-in-applications.md)), a password flag on a focus tell, and the composition as a focus Core owns.

## The work

### Own work

- [ ] Typed-character echo of composed text from the injection helper, as NVDA speaks a composition's inserted and committed text and suppresses character messages after a composition ends (`nvda/nvdaHelper/remote/ime.cpp:496`, `nvda/nvdaHelper/remote/tsf.cpp:490`) (Windows' text-service keyboards outside Chinese, Japanese and Korean: Vietnamese Telex and VNI, the Indic Phonetic keyboards); until then Verbatim stays silent while such a keyboard is active rather than echoing raw keys (decided 2026-10-08).

### Input composition and IME candidates

- [ ] An input mode change spoken, such as "hiragana" in Japanese, or "Native input" and "Full shaped mode" in other input methods (`handleInputConversionModeUpdate`, `nvda/source/NVDAHelper/__init__.py:552`).
- [ ] "IME opened" and "IME closed" spoken as an input method is turned on and off (`nvdaControllerInternal_IMEOpenStatusUpdate`, `nvda/source/NVDAHelper/__init__.py:587`; `nvda/nvdaHelper/remote/ime.cpp:171`).
- [ ] **`activateInputCompositionDialog`**: Shows NVDA's input composition settings. `nvda/source/globalCommands.py:3580`.
- [ ] **`event_stateChange` on `MSCandUI_candidateListItem`**: a state changed. `nvda/source/NVDAObjects/IAccessible/mscandui.py:78`.
- [ ] **`nextItem` (`MSCandUI21_candidateMenuItem`)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:115`.
- [ ] **`previousItem` (`MSCandUI21_candidateMenuItem`)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:121`.
- [ ] **`changePage` (`MSCandUI21_candidateMenuItem`)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:127`.
- [ ] **`activate` (`MSCandUI21_candidateMenuItem`)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:141`.
- [ ] **`event_show` on `MSCandUI21`**: it was shown. `nvda/source/NVDAObjects/IAccessible/mscandui.py:167`. Traversal: typed-protocol site 19.
- [ ] **`event_show` on `MSCandUIWindow`**: it was shown. `nvda/source/NVDAObjects/IAccessible/mscandui.py:232`.
- [ ] **`event_stateChange` on `ModernCandidateUICandidateItem`**: a state changed. `nvda/source/NVDAObjects/IAccessible/mscandui.py:281`.
- [ ] **`CandidateItem` in `behaviors`**: a kind of NVDAObject. `nvda/source/NVDAObjects/behaviors.py:636`. Traversal: typed-protocol site 19.
- [ ] **`BaseCandidateItem` in `mscandui`**: a kind of CandidateItemBehavior, IAccessible. `nvda/source/NVDAObjects/IAccessible/mscandui.py:37`.
- [ ] **`MSCandUI_candidateListItem` in `mscandui`**: a kind of BaseCandidateItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:72`.
- [ ] **`MSCandUI21_candidateMenuItem` in `mscandui`**: a kind of BaseCandidateItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:83`.
- [ ] **`MSCandUI21` in `mscandui`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/mscandui.py:163`.
- [ ] **`MSCandUIWindow_candidateListItem` in `mscandui`**: a kind of MSCandUI_candidateListItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:194`.
- [ ] **`MSCandUIWindow` in `mscandui`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/mscandui.py:222`.
- [ ] **`ModernCandidateUICandidateItem` in `mscandui`**: a kind of BaseCandidateItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:240`.
- [ ] **`InputCompositionTextInfo` in `inputComposition`**: a kind of OffsetsTextInfo. `nvda/source/NVDAObjects/inputComposition.py:37`.
- [ ] **`InputComposition` in `inputComposition`**: a kind of EditableTextWithAutoSelectDetection, Window. `nvda/source/NVDAObjects/inputComposition.py:55`.
- [ ] **`CandidateList` in `inputComposition`**: a kind of Window. `nvda/source/NVDAObjects/inputComposition.py:129`.
- [ ] **`CandidateItem` in `inputComposition`**: a kind of CandidateItemBehavior, Window. `nvda/source/NVDAObjects/inputComposition.py:148`.
- [ ] **Setting `inputComposition.autoReportAllCandidates`**: default boolean(default=True). `nvda/source/config/configSpec.py:329`. Generated.
- [ ] **Setting `inputComposition.announceSelectedCandidate`**: default boolean(default=True). `nvda/source/config/configSpec.py:330`. Generated.
- [ ] **Setting `inputComposition.alwaysIncludeShortCharacterDescriptionInCandidateName`**: default boolean(default=True). `nvda/source/config/configSpec.py:331`. Generated.
- [ ] **Setting `inputComposition.reportReadingStringChanges`**: default boolean(default=True). `nvda/source/config/configSpec.py:332`. Generated.
- [ ] **Setting `inputComposition.reportCompositionStringChanges`**: default boolean(default=True). `nvda/source/config/configSpec.py:333`. Generated.
- [ ] **Settings panel `InputCompositionPanel`**: the "Input Composition" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:2341`.

## Verification

- Scenarios with the Windows IMEs for composition and candidates.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Parity: 0 of 29 NVDA items in scope done.

Out of scope: 0 rows.
