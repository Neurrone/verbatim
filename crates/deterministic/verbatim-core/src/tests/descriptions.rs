//! A character's delayed description: which keys have one said, and the command
//! that turns them on and off.

use verbatim_model::TextUnit;
use verbatim_settings::Settings as SettingsFile;

use super::caret::{edit_field, moves_onto};
use super::rig::Rig;
use super::synth_settings_ring::run_mapped;
use crate::features::CommandName;
use crate::features::speech_commands::Script;
use crate::machinery::settings_apps_and_rules::settings::Settings;

/// `rig` with the setting as `on` says.
fn describing(mut rig: Rig, on: bool) -> Rig {
    let mut file = SettingsFile::default();
    assert!(
        !file.per_profile.reader.delayed_character_descriptions,
        "as NVDA's"
    );
    file.per_profile.reader.delayed_character_descriptions = on;
    rig.change(move |core| core.settings = Settings::new(file))
        .nothing();
    rig
}

/// Only a key that moves the caret by a character has its description said,
/// behind the character, and only with the setting on
/// (`_getTextInfoSpeech_considerSpelling`, `speech/speech.py` 1965 to 1994).
/// Whether a character has one is for the renderer, which holds the table.
#[test]
fn a_caret_key_by_a_character_has_its_description_said() {
    for (on, unit, text, says) in [
        (
            true,
            TextUnit::Character,
            "b",
            &["say b", "say the description of b"][..],
        ),
        (
            true,
            TextUnit::Character,
            "B",
            &["say B", "say the description of B"],
        ),
        (
            true,
            TextUnit::Character,
            ",",
            &["say ,", "say the description of ,"],
        ),
        (true, TextUnit::Character, "", &["say Blank"]),
        (true, TextUnit::Word, "a ", &["say a"]),
        (true, TextUnit::Line, "a", &["say a"]),
        (false, TextUnit::Character, "b", &["say b"]),
    ] {
        let (rig, said) = moves_onto(describing(edit_field(), on), unit, text);
        assert_eq!(said, says, "{on} {unit:?} {text:?}");
        assert!(rig.idle());
    }
}

/// The command turns them on and off, says so in NVDA's words and has the
/// settings file saved (`script_toggleDelayedCharacterDescriptions`,
/// `globalCommands.py` 1363 to 1377).
#[test]
fn the_command_turns_descriptions_on_and_off_and_saves() {
    let mut rig = describing(edit_field(), false);
    let command = CommandName::Speech(Script::ToggleDelayedCharacterDescriptions);
    for (on, says) in [
        (true, "say DelayedCharacterDescriptionsOn"),
        (false, "say DelayedCharacterDescriptionsOff"),
        (true, "say DelayedCharacterDescriptionsOn"),
    ] {
        assert_eq!(run_mapped(&mut rig, command), ["save", says]);
        let saved = rig.saved.last().expect("a save");
        assert_eq!(saved.per_profile.reader.delayed_character_descriptions, on);
    }
    let (_, said) = moves_onto(rig, TextUnit::Character, "b");
    assert_eq!(said, ["say b", "say the description of b"]);
}
