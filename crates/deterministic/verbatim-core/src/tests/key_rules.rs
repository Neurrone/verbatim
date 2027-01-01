//! The keyboard hook's rules as the settings file changes: the step that changes them
//! gives the hook one table of them, before it saves.

use verbatim_settings::ConfigValue::{self, Flag, Integer};
use verbatim_settings::Settings;

use super::rig::Rig;
use super::settings_dialog::{file, keeps};
use super::speech_settings::{AT_START, runs};
use crate::machinery::commands_and_events::commands::hook_rules;

/// A setting of the dialog's, by name, and a value of it.
type Named = (&'static str, ConfigValue);

/// Keeps `named` and gives the one table of the hook's it gave, which is that of the
/// file as it is now.
fn table_of(rig: &mut Rig, of: u64, named: &[Named]) -> verbatim_input::HookRules {
    let did = keeps(rig, of, named);
    assert_eq!(did, ["key table".to_owned(), format!("save for {of}")]);
    let [rules] = &std::mem::take(&mut rig.key_rules)[..] else {
        panic!("not one table");
    };
    assert_eq!(*rules, hook_rules(&file(rig)), "{named:?}");
    rules.clone()
}

/// The Verbatim keys are the keyboard layout's own, Caps Lock among a laptop's alone,
/// until some are chosen, which every layout then has.
#[test]
fn the_verbatim_keys_are_the_layouts_until_chosen() {
    use verbatim_model::{KeyboardLayout, ModifierKeys};
    use verbatim_settings::KeysChoice;
    let caps_lock = ModifierKeys::new(true, false, false).unwrap();
    let mut settings = Settings::default();
    for (layout, own) in [
        (
            KeyboardLayout::Desktop,
            ModifierKeys::new(false, true, true),
        ),
        (KeyboardLayout::Laptop, ModifierKeys::new(true, true, true)),
    ] {
        settings.per_profile.keyboard.layout = layout;
        settings.per_profile.verbatim_keys.keys = KeysChoice::OfLayout;
        assert_eq!(Some(hook_rules(&settings).config.keys), own, "{layout:?}");
        settings.per_profile.verbatim_keys.keys = KeysChoice::Chosen(caps_lock);
        assert_eq!(hook_rules(&settings).config.keys, caps_lock, "{layout:?}");
    }
}

/// Each setting the hook's rules come from gives the hook its new rules as it is kept,
/// changing its own field of the hook's configuration and no other, with no field left
/// over; and several of both the file's sections in one keep give it one table with them all.
#[test]
fn a_keep_of_keyboard_settings_gives_the_hook_one_table() {
    let laptop = || ConfigValue::Text("laptop".to_owned());
    let every: [Named; 6] = [
        ("keyboard.layout", laptop()),
        ("verbatim_keys.insert", Flag(false)),
        ("verbatim_keys.share_modifier", Flag(true)),
        ("keyboard.multi_press_timeout_ms", Integer(900)),
        ("keyboard.speech_interrupt_for_characters", Flag(false)),
        ("keyboard.speech_interrupt_for_enter", Flag(false)),
    ];
    let fields = |rules: &verbatim_input::HookRules| {
        let config = serde_json::to_value(rules.config).unwrap();
        config.as_object().unwrap().clone()
    };
    let at_start = fields(&hook_rules(&Settings::for_e2e("espeak")));
    let mut changed = Vec::new();
    for named in &every {
        let mut rig = runs(None, &[], &AT_START);
        let now = fields(&table_of(&mut rig, 1, std::slice::from_ref(named)));
        let differ = at_start.keys().filter(|name| at_start[*name] != now[*name]);
        changed.push(differ.map(String::as_str).collect::<Vec<_>>());
    }
    assert_eq!(
        changed,
        [
            ["keys"],
            ["keys"],
            ["share_modifier"],
            ["multi_press_timeout_us"],
            ["interrupt_for_characters"],
            ["interrupt_for_enter"]
        ]
    );
    changed.sort();
    changed.dedup();
    let all: Vec<_> = at_start.keys().map(String::as_str).collect();
    assert_eq!(changed.concat(), all, "no field is left over");

    let mut rig = runs(None, &[], &AT_START);
    let rules = table_of(&mut rig, 1, &every);
    let config = rules.config;
    assert!(!config.keys.insert() && config.share_modifier);
    assert!(!config.interrupt_for_characters && !config.interrupt_for_enter);
    assert_eq!(config.multi_press_timeout.as_millis(), 900);

    // The same again changes nothing, and neither does another setting.
    assert_eq!(keeps(&mut rig, 2, &every), ["save for 2"]);
    let other = [("reader.follow_caret", Flag(false))];
    assert_eq!(keeps(&mut rig, 3, &other), ["save for 3"]);
    // A keep refused for one value gives the hook nothing of the rest.
    let refused = [
        ("keyboard.speech_interrupt_for_enter", Flag(true)),
        ("audio.sound_volume", Integer(101)),
    ];
    let problem = "not allowed audio.sound_volume";
    let answer = format!("dialog answer 4, {problem}");
    assert_eq!(keeps(&mut rig, 4, &refused), [answer]);
    assert_eq!(rig.decided(), [format!("refused change 4: {problem}")]);
    assert_eq!(rig.key_rules, []);
    // Nor does one that leaves no Verbatim key, whatever else it asks for.
    let keys = [
        "verbatim_keys.caps_lock",
        "verbatim_keys.numpad_insert",
        "verbatim_keys.insert",
    ];
    let mut none = vec![("keyboard.layout", laptop())];
    none.extend(keys.map(|key| (key, Flag(false))));
    let problems = keys.map(|key| format!("not allowed {key}")).join(", ");
    let answer = format!("dialog answer 5, {problems}");
    assert_eq!(keeps(&mut rig, 5, &none), [answer]);
    assert_eq!(rig.decided(), [format!("refused change 5: {problems}")]);
    assert_eq!(rig.key_rules, []);
}
