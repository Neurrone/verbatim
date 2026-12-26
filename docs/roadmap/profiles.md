# Configuration profiles

Profiles layered over the base settings, their triggers (application, say-all, manual), and their management.

Rules: NVDA's behaviour in [configuration and profiles](../nvda/config-and-profiles.md).

Designs: the layering, the triggers, and a switch applied in order with speech, as a stage of the executed focus entry in NVDA's place; the profile stack is Core's fact, and the settings a read needs travel in its request.

## The work

### Own work

- [x] Configuration profiles' stack in Core: the user's chosen profile, say-all's trigger and each program's on the focus ancestry, read through at each setting's read (`crates/verbatim-core-rewrite/src/machinery/settings.rs`, `stack` and `get`).
- [ ] Profiles loaded from the settings file into Core's stack, and saved to it. The format is a public contract, decided when this work starts ([the settings owner](../design/settings-owner.md)).
- [ ] Speech told of a profile's speech values: Core asks for them with `ApplySpeech` where a switch changes them, ahead of any later speech, and a changed value is saved to the profile that was on top ([the settings owner](../design/settings-owner.md), "Speech").
- [ ] Configuration profiles' management: creating, renaming and deleting them, choosing their triggers, and suspending the triggers, with the dialogs and commands below. "Editing profile" and its name are said when the profile that the settings dialog edits changes; without this, the user is not told which one it is (`nvda/source/appModules/nvda.py:173`). Triggers stay suspended while that dialog is open (`nvda/source/appModules/nvda.py:212`).
- [ ] Generated tests for loading and applying settings over arbitrary files and values: no panic, and every value used, clamped or refused with a warning.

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
