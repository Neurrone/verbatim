//! Configuration.
//!
//! Verbatim is portable: everything lives next to `verbatim.exe`.
//! `settings.toml` is the configuration, whose types are
//! `verbatim-settings`', re-exported here: this crate reads and writes it
//! ([`Loaded`], [`save`], [`first_act`]). The crate root also holds the theme
//! types, and [`themes`] the theme files.
//!
//! Writes are atomic: a temporary file, flushed, then renamed over the target.
//!
//! Tier: vocabulary. It has no thread: Core's main thread reads the file once and gives what the read gave to [`Loaded::of`], as the replay does with the recorded read, and Core's saver thread does every write of it while Core runs (`verbatim-core-shell`'s `saver`); a theme is to be written on the GUI's thread, by its theme page, which nothing opens yet. Start reading at `store.rs`, then `theme.rs` and `themes.rs`.
//!
//! - What a read of the file gives is [`Loaded`]: its settings, no file, or an error, never defaults that look valid. [`first_act`] keeps a file that could not be used as `settings.toml.corrupted.bak` and writes the defaults only once it is kept, as NVDA does; it writes them for a missing file, and never touches one that loaded. Until a file was loaded, kept or written, one Verbatim never read may stand there, a good one another program held or one that came since: [`Standing`] says so, and a save keeps it first or writes nothing.
//! - A field added to the schema later reads as its default until the file is saved.
//! - An installed theme's id has one source, its directory's name; a package's id is its manifest's, which `export_theme` writes from the directory's name.
//! - A theme stores only where it differs from the built-in default, which cannot be changed; what loading a theme finds wrong is listed as `ThemeProblem`s, never refused, and an indication whose sound is unavailable is spoken instead.
//! - `import_theme` takes only the manifest and WAV files with plain names, within fixed limits, unpacks into a staging directory beside the themes and renames it into place, so a failure installs nothing.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub use verbatim_log::{Level, LevelSetting};
pub use verbatim_model::{
    KeyboardLayout, ModifierKeys, OutputDevice, ReaderSettings, SayAllUnit, TypingEcho,
};
pub use verbatim_settings::{
    AudioConfig, AwakeSeconds, ConfigValue, E2E_RATE, FileRead, KeyboardConfig, KeysChoice,
    PitchChange, PlayerConfig, Rendering, Settings, SoundSettings, SoundVolume, SpeechConfig,
    SpellingConfig, ThemeConfig, ThemeOptions, UiaConfig, VerbatimKeys, WhiteNoiseVolume, nvda,
};

mod files;
mod package;
mod store;
mod theme;
pub mod themes;

#[cfg(any(test, feature = "fixtures"))]
pub use store::scripted::ScriptedDisk;
pub use store::{
    Disk, FirstAct, LoadError, Loaded, RealDisk, SaveError, Standing, Write, Written, first_act,
    save,
};
pub use theme::{
    DEFAULT_GAIN, Indication, IndicationCategory, IndicationSetting, MAX_GAIN, Presentation,
    ReportedDetails, SoundSource, Theme, ThemeProblem, Tone, VoiceStyle, is_plain_file_name,
    sound_gain,
};

/// The names of what sits beside the executable.
#[derive(Debug)]
pub enum ConfigStore {}

impl ConfigStore {
    /// File name of the settings file next to the executable.
    pub const SETTINGS_FILE: &'static str = "settings.toml";
    /// File name of the copy kept of a settings file that could not be loaded.
    pub const BACKUP_FILE: &'static str = "settings.toml.corrupted.bak";
    /// Folder name of the user's themes folder next to the executable: one
    /// directory per theme, named by its id ([`themes`]).
    pub const THEMES_DIR: &'static str = "themes";
    /// Folder name of the shared sounds next to the executable, which the
    /// built-in default theme plays and any theme may name.
    pub const SOUNDS_DIR: &'static str = "sounds";
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use std::collections::BTreeMap;

    use std::fs;
    use std::io;
    use std::path::Path;

    use super::*;

    fn temp_root(name: &str) -> TempFolder {
        TempFolder::new(&format!("config-{name}"))
    }

    /// The settings file in `root`, read as Core's start reads it.
    fn load(root: &Path) -> Loaded {
        Loaded::of(root, fs::read(root.join(ConfigStore::SETTINGS_FILE)))
    }

    /// The settings of the file in `root`, which is there and loads.
    #[track_caller]
    fn read(root: &Path) -> Settings {
        match load(root) {
            Loaded::File(read) => read.settings,
            other => panic!("{other:?}"),
        }
    }

    /// Every section survives a save and a reload, and the file names a
    /// value as its documented word.
    #[test]
    fn save_and_reload_round_trips() {
        let root = temp_root("roundtrip");
        let mut settings = Settings {
            locale: Some("de".into()),
            windows_crash_dumps: true,
            ..Settings::default()
        };
        settings.verbatim_keys.keys =
            KeysChoice::Chosen(ModifierKeys::new(true, true, false).expect("two keys"));
        settings.keyboard.layout = KeyboardLayout::Laptop;
        settings.keyboard.speech_interrupt_for_enter = false;
        settings.speech.synthesizer = Some("onecore".into());
        settings.speech.drop_stale_focus_speech = false;
        settings.speech.trim_leading_silence = false;
        settings.speech.synth_settings.insert(
            "onecore".into(),
            BTreeMap::from([
                ("rate".into(), ConfigValue::Integer(60)),
                ("voice".into(), ConfigValue::Text("Microsoft David".into())),
                ("rate-boost".into(), ConfigValue::Flag(true)),
            ]),
        );
        settings.speech.spelling.insert(
            "onecore".into(),
            SpellingConfig {
                capital_pitch_change: PitchChange::new(-20),
                say_cap_for_capitals: true,
                use_spelling_functionality: false,
            },
        );
        settings.reader.speak_typed_words = TypingEcho::EditControls;
        settings.reader.say_all_unit = SayAllUnit::Line;
        settings.reader.follow_caret = false;
        settings.audio.player.output_device =
            OutputDevice::Chosen("{0.0.0.00000000}.{none}".to_owned());
        settings.audio.sound_volume = SoundVolume::new(40);
        settings.audio.player.awake_seconds = AwakeSeconds::new(0);
        settings.theme.id = "calm".to_owned();
        settings.theme.options.sounds_during_say_all = false;
        save(&mut RealDisk, &root, &settings).expect("saves settings");

        let text =
            fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads the file");
        let file: toml::Table = text.parse().expect("the file is TOML");
        assert_eq!(
            file["reader"]["speak_typed_words"],
            toml::Value::String("edit_controls".to_owned()),
            "{text}"
        );
        assert_eq!(read(&root), settings);
    }

    /// A level is stored by its name, one that names none survives a save
    /// for Core to warn of, and a file holding the old `log_filter` loads
    /// as one without it, the key gone at the next save.
    #[test]
    fn the_log_level_is_read_by_name_and_an_old_filter_is_ignored() {
        let root = temp_root("log-level");
        let file = root.join(ConfigStore::SETTINGS_FILE);
        for (text, setting, kept) in [
            (
                "log_level = \"input_output\"\n",
                LevelSetting::Known(Level::InputOutput),
                "input_output",
            ),
            (
                "log_level = \"loud\"\n",
                LevelSetting::Unknown("loud".to_owned()),
                "loud",
            ),
            (
                "log_filter = \"verbatim=trace\"\n",
                LevelSetting::Known(Level::Info),
                "info",
            ),
        ] {
            fs::write(&file, text).expect("writes");
            let settings = read(&root);
            assert_eq!(settings.log_level, setting, "{text}");
            save(&mut RealDisk, &root, &settings).expect("saves settings");
            let saved = fs::read_to_string(&file).expect("reads the file");
            let saved: toml::Table = saved.parse().expect("the file is TOML");
            assert_eq!(saved["log_level"], toml::Value::String(kept.to_owned()));
            assert!(!saved.contains_key("log_filter"), "{saved}");
        }
    }

    /// A file that does not parse is an error, whose text names the place and
    /// quotes nothing of the file.
    #[test]
    fn corrupt_config_is_an_error_not_a_default() {
        let root = temp_root("corrupt");
        fs::write(root.join(ConfigStore::SETTINGS_FILE), "not = [valid").expect("write");
        let loaded = load(&root);
        assert_eq!(loaded.settings(), Settings::default());
        let Loaded::Unreadable(error) = loaded else {
            panic!("it loaded");
        };
        assert_eq!(
            error.to_string(),
            format!(
                "config parse error in {}: TOML parse error at line 1, column 13",
                root.join(ConfigStore::SETTINGS_FILE).display()
            )
        );
    }

    #[test]
    fn a_file_can_turn_uia_remote_operations_off() {
        let settings: Settings =
            toml::from_str("[uia]\nremote_operations = false\n").expect("parses");
        assert!(!settings.uia.remote_operations);
    }

    /// A value of the wrong type is told of at its own line, not at its
    /// section's, since that one line of the log is all the user sees.
    #[test]
    fn a_value_of_the_wrong_type_is_told_of_at_its_own_line() {
        for (section, key) in [
            ("audio", "output_device"),
            ("audio", "sound_volume"),
            ("audio", "sound_volume_follows_voice"),
            ("audio", "awake_seconds"),
            ("audio", "white_noise_volume"),
            ("theme", "id"),
            ("theme", "sounds_during_say_all"),
            ("theme", "speak_sounded_indications"),
        ] {
            let text = format!("[{section}]\n# A note.\n{key} = [1]\n");
            let error = toml::from_str::<Settings>(&text).expect_err("a list is none of them");
            let line = format!("at line 3, column {}\n", key.len() + 4);
            assert!(error.to_string().contains(&line), "{key}: {error}");
        }
    }

    /// A value that is neither on nor off is an error, not the default.
    #[test]
    fn windows_crash_dumps_set_to_a_text_are_an_error() {
        assert!(toml::from_str::<Settings>("windows_crash_dumps = \"on\"\n").is_err());
    }

    #[test]
    fn typing_and_reading_settings_default_to_nvdas() {
        let settings = Settings::default();
        assert!(settings.keyboard.speech_interrupt_for_characters);
        assert!(settings.keyboard.speech_interrupt_for_enter);
        // A file written before these settings existed reads them as the
        // defaults.
        let old: Settings =
            toml::from_str("[keyboard]\nlayout = \"laptop\"\n[speech]\nsynthesizer = \"espeak\"\n")
                .expect("parses an older file");
        assert!(old.speech.drop_stale_focus_speech);
        assert!(old.speech.trim_leading_silence);
        assert!(old.keyboard.speech_interrupt_for_enter);
        assert_eq!(old.reader.speak_typed_characters, TypingEcho::EditControls);
    }

    /// A file with a `sound_volume` in `[theme]`, not `[audio]`, reads as one
    /// without it, whatever its value: the sound volume is the default, no
    /// number is out of range, every other setting is read, and a save leaves
    /// that key out.
    #[test]
    fn a_sound_volume_of_the_theme_section_is_ignored() {
        let root = temp_root("old-sound-volume");
        let file = |old: &str| {
            format!(
                "[keyboard]\nlayout = \"laptop\"\n[theme]\nid = \"calm\"\n{old}\
                 sounds_during_say_all = false\n[reader]\nfollow_caret = false\n"
            )
        };
        let without: Settings = toml::from_str(&file("")).expect("parses");
        assert_eq!(without.theme.id, "calm");
        assert!(!without.theme.options.sounds_during_say_all);
        assert!(!without.reader.follow_caret);
        for old in ["40", "300", "\"loud\""] {
            let text = file(&format!("sound_volume = {old}\n"));
            fs::write(root.join(ConfigStore::SETTINGS_FILE), text).expect("writes");
            let settings = read(&root);
            assert_eq!(settings, without);
            assert_eq!(settings.audio, AudioConfig::default());
            assert_eq!(settings.out_of_range(), []);
            save(&mut RealDisk, &root, &settings).expect("saves");
            let saved = fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads");
            let saved: toml::Table = saved.parse().expect("TOML");
            assert!(saved["theme"].get("sound_volume").is_none(), "{saved}");
            assert_eq!(saved["audio"]["sound_volume"], toml::Value::Integer(100));
        }
    }

    /// The output device is the default one unless the file names another, which is
    /// taken and saved as written whether or not it names a device.
    #[test]
    fn any_text_is_an_output_device() {
        let root = temp_root("output-device");
        assert_eq!(
            Settings::default().audio.player.output_device,
            OutputDevice::Default
        );
        for written in ["default", "", "Default", "{0.0.0.00000000}.{none}"] {
            let text = format!("[audio]\noutput_device = \"{written}\"\nsound_volume = 40\n");
            fs::write(root.join(ConfigStore::SETTINGS_FILE), text).expect("writes");
            let settings = read(&root);
            let device = match written {
                "default" => OutputDevice::Default,
                id => OutputDevice::Chosen(id.to_owned()),
            };
            assert_eq!(settings.audio.player.output_device, device);
            assert_eq!(settings.audio.sound_volume.get(), 40);
            save(&mut RealDisk, &root, &settings).expect("saves");
            let saved = fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads");
            let saved: toml::Table = saved.parse().expect("TOML");
            assert_eq!(saved["audio"]["output_device"].as_str(), Some(written));
        }
    }

    /// The file's three Verbatim keys: none given is the layout's default, which a
    /// save leaves unwritten; any given is the user's choice, a missing one as the
    /// file's layout has it; and all three off is the default, told of, with every
    /// other setting kept.
    #[test]
    fn the_verbatim_keys_are_chosen_or_the_layouts_default() {
        let root = temp_root("verbatim-keys");
        let (off, on) = (Some(false), Some(true));
        let default = (KeysChoice::OfLayout, false);
        let none = (KeysChoice::OfLayout, true);
        let chosen = |caps_lock, insert, numpad_insert| {
            let keys = ModifierKeys::new(caps_lock, insert, numpad_insert);
            (KeysChoice::Chosen(keys.expect("a key")), false)
        };
        for (written, desktop, laptop) in [
            ([None, None, None], default, default),
            ([off, off, off], none, none),
            (
                [on, on, on],
                chosen(true, true, true),
                chosen(true, true, true),
            ),
            (
                [off, on, on],
                chosen(false, true, true),
                chosen(false, true, true),
            ),
            (
                [off, on, off],
                chosen(false, true, false),
                chosen(false, true, false),
            ),
            (
                [on, None, None],
                chosen(true, true, true),
                chosen(true, true, true),
            ),
            (
                [None, off, None],
                chosen(false, false, true),
                chosen(true, false, true),
            ),
            ([None, off, off], none, chosen(true, false, false)),
        ] {
            for (layout, (keys, no_key)) in [("desktop", desktop), ("laptop", laptop)] {
                let names = ["caps_lock", "insert", "numpad_insert"];
                let lines = names
                    .iter()
                    .zip(written)
                    .filter_map(|(name, value)| value.map(|value| format!("{name} = {value}\n")));
                let text = format!(
                    "[verbatim_keys]\n{}share_modifier = true\n[keyboard]\nlayout = \"{layout}\"\n\
                     [reader]\nfollow_caret = false\n",
                    lines.collect::<String>()
                );
                fs::write(root.join(ConfigStore::SETTINGS_FILE), &text).expect("writes");
                let Loaded::File(read) = load(&root) else {
                    panic!("{text}");
                };
                assert_eq!(read.no_verbatim_key, no_key, "{text}");
                assert_eq!(read.settings.verbatim_keys.keys, keys, "{text}");
                assert!(read.settings.verbatim_keys.share_modifier);
                assert!(!read.settings.reader.follow_caret);
                save(&mut RealDisk, &root, &read.settings).expect("saves");
                let saved = fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE));
                let saved: toml::Table = saved.expect("reads").parse().expect("TOML");
                let is_written = names.map(|name| saved["verbatim_keys"].get(name).is_some());
                assert_eq!(is_written, [keys != KeysChoice::OfLayout; 3], "{saved}");
                assert_eq!(super::tests::read(&root), read.settings);
            }
        }
    }

    /// Each number of the settings file, found in the defaults' text: one beyond
    /// its range costs that setting alone, is told of by its key, and is saved
    /// as it was written.
    #[test]
    fn a_number_out_of_range_costs_only_its_setting() {
        let root = temp_root("numbers");
        let defaults: toml::Table = include_str!("defaults.toml").parse().expect("TOML");
        let numbers = defaults.iter().flat_map(|(section, keys)| {
            let keys = keys.as_table().into_iter().flatten();
            keys.filter(|(_, value)| value.is_integer())
                .map(move |(key, _)| (section, key))
        });
        assert!(!defaults.values().any(toml::Value::is_integer));
        let mut found = 0;
        for ((section, key), written) in
            numbers.flat_map(|number| [i64::MIN, -1, 65_536, i64::MAX].map(|n| (number, n)))
        {
            let mut file = defaults.clone();
            file["keyboard"]["layout"] = "laptop".into();
            file[section][key] = written.into();
            fs::write(root.join(ConfigStore::SETTINGS_FILE), file.to_string()).expect("writes");
            let settings = read(&root);
            assert_eq!(settings.keyboard.layout, KeyboardLayout::Laptop);
            let [told] = &settings.out_of_range()[..] else {
                panic!("{key}: {:?}", settings.out_of_range());
            };
            assert_eq!(told.setting, format!("{section}.{key}"));
            assert_eq!(told.written, written);
            save(&mut RealDisk, &root, &settings).expect("saves");
            let saved = fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads");
            let saved: toml::Table = saved.parse().expect("TOML");
            assert_eq!(saved, file);
            found += 1;
        }
        assert_eq!(found, 5 * 4);
    }

    /// The end-to-end suite's settings are the defaults with the named
    /// synthesizer chosen at the suite's rate.
    #[test]
    fn the_suites_settings_are_the_defaults_with_its_synthesizer() {
        let settings = Settings::for_e2e("espeak");
        let mut expected = Settings::default();
        expected.speech.synthesizer = Some("espeak".to_owned());
        expected.speech.synth_settings.insert(
            "espeak".to_owned(),
            BTreeMap::from([("rate".to_owned(), ConfigValue::Integer(100))]),
        );
        assert_eq!(settings, expected);
    }

    /// The defaults are written as this text, a public contract: each key by
    /// its name, in this order.
    #[test]
    fn the_defaults_are_written_as_this_text() {
        let root = temp_root("defaults-text");
        save(&mut RealDisk, &root, &Settings::default()).expect("saves");
        let text = fs::read_to_string(root.join(ConfigStore::SETTINGS_FILE)).expect("reads");
        assert_eq!(text, include_str!("defaults.toml"));
    }

    /// A settings file that is not UTF-8 is an unreadable file, not the
    /// defaults, naming the file; a read that failed is too, and one of a
    /// file not there is the defaults. Each error gives its cause.
    #[test]
    fn a_settings_read_that_failed_is_an_error_naming_the_file() {
        use std::error::Error as _;
        let root = temp_root("unreadable");
        let path = root.join(ConfigStore::SETTINGS_FILE);
        let unreadable = |read| match Loaded::of(&root, read) {
            Loaded::Unreadable(error) => error,
            other => panic!("{other:?}"),
        };
        let error = unreadable(Ok(vec![0xFF, 0xFE]));
        assert_eq!(
            error.to_string(),
            format!(
                "config I/O error at {}: invalid utf-8 sequence of 1 bytes from index 0",
                path.display()
            )
        );
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("invalid utf-8 sequence of 1 bytes from index 0")
        );
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let error = unreadable(Err(denied));
        assert!(
            matches!(&error, LoadError::Io(at, cause) if *at == path && cause.kind() == io::ErrorKind::PermissionDenied),
            "{error:?}"
        );
        let missing = Loaded::of(&root, Err(io::ErrorKind::NotFound.into()));
        assert!(matches!(missing, Loaded::Missing), "{missing:?}");
        let error = unreadable(Ok(b"not = [valid".to_vec()));
        let parse = "TOML parse error at line 1, column 13\n  |\n1 | not = [valid\n  |             ^\nunclosed array, expected `]`\n";
        assert!(
            matches!(&error, LoadError::Parse(at, cause) if *at == path && cause.to_string() == parse),
            "{error:?}"
        );
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some(parse)
        );
    }
}
