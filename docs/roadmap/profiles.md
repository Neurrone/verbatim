# Configuration profiles

Profiles layered over the base settings, their triggers (application, say-all, manual), and their management.

Rules: NVDA's behaviour in [configuration and profiles](../nvda/config-and-profiles.md).

Designs: the layering, the triggers, and a switch applied in order with speech, as a stage of the executed focus entry in NVDA's place; the profile stack is Core's fact, and the settings a read needs travel in its request.

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [system](../parity/system.md) on configuration profiles, shown to him with what each reader says (Dickson, 2026-12-27).

### Own work

- [x] Configuration profiles' stack in Core: the user's chosen profile, say-all's trigger and each program's on the focus ancestry, read through at each setting's read (`crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/settings.rs`, `stack` and `get`).
- [ ] Profiles loaded from the settings file into Core's stack, and saved to it. The format is a public contract, decided when this work starts ([the settings and their dialog](../../books/dev/src/explanation/design/settings.md)). Until then a change written into a profile is not saved, and only tests load one.
  - Speech is told of no change of the stack yet, since no profile holds a speech value. A step of the settings ring made in one profile may still be out as the focus moves to another: the step's value belongs in the first, and how it is written there is designed with this.
  - No profile holds a value of the keyboard's settings either. With them, `hook_rules` is given what the stack gives, at each change of it, the multiple key press timeout among it, so that the hook and Core's count of presses go by one time.
  - What NVDA does where the synthesizer settings of the profile switched to fail. It commits the switch first and tells its handlers after (`_handleProfileSwitch`, `nvda/source/config/__init__.py` 522 to 534), so the profile stays active whatever fails. Then `handlePostConfigProfileSwitch` (`nvda/source/synthDriverHandler.py` 582 to 600) does one of two things. For another synthesizer or audio output device it cancels speech and calls `setSynth`; one that fails falls back to the one before it, or to the next default, with `isFallback`, so the configuration still names the profile's (504 to 579). For the same one it calls `loadSettings(onlyChanged=True)`: a voice that cannot be set is logged, and the configuration is given the running one (386 to 399). As NVDA saves, `pre_configSave` writes the synthesizer's running values into the configuration (`nvda/source/autoSettingsUtils/autoSettings.py` 48 and 173 to 180).
  - Verbatim is to match this with no new state: the stack stays switched and a fallback writes no synthesizer. A refused or clamped value is logged and the profile keeps the user's, an approved difference ([Speech settings model](../parity/speech-audio.md#speech-settings-model)). NVDA's ring also writes each step into the top profile in memory at once (`nvda/source/synthSettingsRing.py` 63 to 65), which a switch keeps; Verbatim's layers have a value only once its answer's job has run.
- [ ] Every setting that a profile may change, those of `per_profile` in the settings file's type, is read through the stack, and the settings dialog shows and writes the profile being edited. Today only `[reader]`'s settings are read through it: how characters are said, the theme and its options, sounds, speech's values, the multiple key press timeout, dropping stale speech and the audio output are read from the file, and the dialog shows and writes the file alone.
- [ ] Configuration profiles' management: creating, renaming and deleting them, choosing their triggers, and suspending the triggers, with the dialogs and commands below. "Editing profile" and its name are said when the profile that the settings dialog edits changes; without this, the user is not told which one it is (`nvda/source/appModules/nvda.py:173`). Triggers stay suspended while that dialog is open (`nvda/source/appModules/nvda.py:212`).
- [ ] With that management, two cases tested in Core: a second choice of profile replaces the first, and a trigger given to another profile no longer starts the one it had.
- [ ] Generated tests for loading and applying settings over arbitrary files and values: no panic, and every value used, clamped or refused with a warning.
- [ ] NVDA's five cases of `nvda/tests/unit/test_speechManager/` that switch profiles, as behaviour cases of the speech reducer beside those built (`crates/verbatim-speech/src/reducer/tests/nvda.rs`).
- [ ] The active profile's name in the settings dialog's title, as NVDA's `NVDASettingsDialog` has it.
- [ ] Before the first profile loads: the hold of the user's profile while the focus is in Verbatim's own window knows that window by its process, or by the GUI's word that it opened and closed. Today it looks for a program named `verbatim`, which has no windows (`VERBATIM`, `crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/settings.rs`).

### Profiles and configuration management

- [ ] **`reportActiveConfigurationProfile`**: Reports the name of the current NVDA configuration profile. `nvda/source/globalCommands.py:3710`.
- [ ] **`revertConfiguration`**: Pressing once reverts the current configuration to the most recently saved state. `nvda/source/globalCommands.py:3743`.
- [ ] **`activateConfigProfilesDialog`**: Shows the NVDA Configuration Profiles dialog. `nvda/source/globalCommands.py:4793`.
- [ ] **`toggleConfigProfileTriggers`**: Toggles disabling of all configuration profile triggers. `nvda/source/globalCommands.py:4804`.
- [ ] **Dialog `FactoryResetUndoDialog`** `nvda/source/gui/configManagement.py:22`.
- [ ] **Dialog `ProfilesDialog`** `nvda/source/gui/configProfiles.py:16`.
- [ ] **Dialog `TriggersDialog`** `nvda/source/gui/configProfiles.py:391`.
- [ ] **Dialog `NewProfileDialog`** `nvda/source/gui/configProfiles.py:483`.
- [ ] **Dialog `RenameProfileDialog`** `nvda/source/gui/configProfiles.py:649`.
- [ ] **Menu item "Configuration profiles"** `nvda/source/gui/__init__.py:813`.
- [ ] **Menu item "Revert to saved configuration"**: Reset all settings to saved state. `nvda/source/gui/__init__.py:815`.
- [ ] **Menu item "Reset configuration to factory defaults"**: Reset all settings to default state. `nvda/source/gui/__init__.py:823`.
- [ ] **Menu item "New"** `nvda/source/gui/configProfiles.py:184`.
- [ ] **Menu item "Triggers"** `nvda/source/gui/configProfiles.py:186`.
- [ ] **Menu item "Rename"** `nvda/source/gui/configProfiles.py:199`.
- [ ] **Menu item "Delete"** `nvda/source/gui/configProfiles.py:201`.

## Verification

- Scenarios: a profile triggered by an application and by say-all, and a manual profile.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
