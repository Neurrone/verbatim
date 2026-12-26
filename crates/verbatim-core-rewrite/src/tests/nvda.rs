//! Verbatim's settings and commands against NVDA's at the pinned commit, as
//! the port list holds them (`docs/porting/port-list/items.tsv`): a setting's
//! name, default and range, and a command's desktop and laptop keys. Verbatim's
//! side is read from the settings' own types and [`features::COMMANDS`]. A
//! difference passes only where the declaration names its parity entry, which
//! must exist, and an entry named where nothing differs fails too.
//!
//! Not checked: a synthesizer's own settings, whose defaults NVDA gives in
//! code; the values a text setting of NVDA's takes, which its rules do not
//! state; and the range of a setting no file holds yet, which nothing can set.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;
use verbatim_settings::Settings;
use verbatim_settings::nvda::{Against, Nvda, SETTINGS, Values};

use crate::features;
use crate::machinery::settings::{Held, unfiled};

const ITEMS: &str = include_str!("../../../../docs/porting/port-list/items.tsv");

/// The values a setting takes, as NVDA writes them, in lower case.
#[derive(Debug, PartialEq, Eq)]
enum Range {
    /// Not stated: any text, or any number.
    Any,
    /// The numbers from the first to the last.
    Numbers(i64, i64),
    /// These alone.
    Each(BTreeSet<String>),
}

impl Range {
    fn each<'a>(values: impl IntoIterator<Item = &'a str>) -> Self {
        Self::Each(values.into_iter().map(str::to_lowercase).collect())
    }

    /// Whether both hold the same values.
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Each(values), Self::Numbers(least, most))
            | (Self::Numbers(least, most), Self::Each(values)) => {
                let numbers = usize::try_from(most - least).ok();
                numbers == values.len().checked_sub(1)
                    && (*least..=*most).all(|number| values.contains(&number.to_string()))
            }
            _ => self == other,
        }
    }
}

/// NVDA's rule for a setting, such as `integer(default=1,min=0,max=2)`: its
/// default, in lower case, and its range.
fn rule(text: &str) -> (String, Range) {
    let (kind, arguments) = text.split_once('(').expect("a rule with arguments");
    let arguments = arguments.strip_suffix(')').expect("a rule's end");
    let (arguments, options) = match arguments.split_once(", options=[") {
        Some((arguments, options)) => (arguments, options.strip_suffix(']')),
        None => (arguments, None),
    };
    let mut named = BTreeMap::new();
    let mut bare = Vec::new();
    for argument in arguments.split(',') {
        let value = |text: &str| text.trim().trim_matches('"').to_lowercase();
        match argument.split_once('=') {
            Some((name, given)) => {
                named.insert(name.trim(), value(given));
            }
            None => bare.push(value(argument)),
        }
    }
    let number = |name, place: usize| {
        let given = named.get(name).or(bare.get(place))?;
        Some(given.parse::<i64>().expect("a bound"))
    };
    let range = match kind {
        "boolean" => Range::each(["true", "false"]),
        "integer" => match (number("min", 0), number("max", 1)) {
            (Some(least), Some(most)) => Range::Numbers(least, most),
            (None, None) => Range::Any,
            one => panic!("{text}: {one:?}"),
        },
        "option" => Range::each(bare.iter().map(String::as_str)),
        "featureFlag" => Range::each(options.expect("a flag's options").split(", ")),
        "string" => Range::Any,
        _ => panic!("no way to read {text}"),
    };
    let default = named.get("default").or(named.get("behaviorOfDefault"));
    (default.expect("a default").clone(), range)
}

/// The names of NVDA's items of `kind` in `items`, each with its form and detail.
fn of_kind<'a>(items: &'a str, kind: &str) -> Vec<(&'a str, &'a str, &'a str)> {
    let rows = items
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>());
    rows.filter(|row| row[0] == kind)
        .map(|row| (row[2], row[4], row[5]))
        .collect()
}

/// The rule of NVDA's setting `name`.
fn nvdas(items: &str, name: &str) -> Option<(String, Range)> {
    let settings = of_kind(items, "setting");
    let (_, _, detail) = settings.into_iter().find(|(found, ..)| *found == name)?;
    Some(rule(detail))
}

/// `value` as a table of [`Values::Words`] writes it.
fn written(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// Each key of `value`, with its sections', and what it holds. A table with
/// nothing in it is a key.
fn keys(value: &Value, within: &str, into: &mut Vec<(String, Value)>) {
    match value {
        Value::Object(section) if !section.is_empty() => {
            for (key, value) in section {
                let within = if within.is_empty() {
                    ""
                } else {
                    &format!("{within}.")
                };
                keys(value, &format!("{within}{key}"), into);
            }
        }
        value => into.push((within.to_owned(), value.clone())),
    }
}

/// `settings` read back with `key` holding `value`.
fn with(settings: &Settings, key: &str, value: Value) -> Result<Settings, serde_json::Error> {
    let mut file = serde_json::to_value(settings).expect("settings are JSON");
    let place = format!("/{}", key.replace('.', "/"));
    *file.pointer_mut(&place).expect("a key of the file") = value;
    serde_json::from_value(file)
}

/// The words `key` takes, by what refusing another one names: none where it
/// takes any text.
fn words(settings: &Settings, key: &str) -> Option<Vec<String>> {
    let error = with(settings, key, Value::from("no such word"))
        .err()?
        .to_string();
    let (_, expected) = error.split_once(", expected ").expect("the words it takes");
    let words: Vec<_> = expected
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    assert!(words.len() > 1, "{key}: {error}");
    Some(words)
}

/// The range `key`, which holds `default`, is read within, as NVDA writes it.
fn range(settings: &Settings, key: &str, default: &Value, values: Values) -> Result<Range, String> {
    let takes = match default {
        Value::Bool(_) => Some(vec!["true".to_owned(), "false".to_owned()]),
        Value::Number(_) => {
            let end = |written: i64| {
                let read =
                    with(settings, key, written.into()).map_err(|error| error.to_string())?;
                let told = read.out_of_range().into_iter().find(|it| it.setting == key);
                Ok::<_, String>(told.map_or(written, |told| told.used.into()))
            };
            return Ok(Range::Numbers(end(i64::MIN)?, end(i64::MAX)?));
        }
        _ => words(settings, key),
    };
    let Some(takes) = takes else {
        return Ok(Range::Any);
    };
    match values {
        Values::Words(pairs) => {
            let unmatched = |word: &&String| !pairs.iter().any(|(ours, _)| ours == word);
            match takes.iter().find(unmatched) {
                Some(word) => Err(format!("`{word}` has no value of NVDA's")),
                None => Ok(Range::each(pairs.iter().map(|(_, nvdas)| *nvdas))),
            }
        }
        Values::Same | Values::Bit(_) => Ok(Range::each(takes.iter().map(String::as_str))),
    }
}

/// What NVDA's `nvda` and `key` differ in, for a report, once `entry` is
/// judged: it is there where they differ, and only there.
fn judged(key: &str, nvda: &Nvda, differences: &[String]) -> Vec<String> {
    match (nvda.entry, differences) {
        (None, differences) => differences
            .iter()
            .map(|it| format!("{key}: {it}"))
            .collect(),
        (Some(entry), []) => vec![format!("{key}: names {entry}, and nothing differs")],
        (Some(entry), _) => is_an_entry(entry)
            .err()
            .map(|error| format!("{key}: {error}"))
            .into_iter()
            .collect(),
    }
}

/// That `entry`, a parity file and a heading's anchor, is there.
#[expect(
    clippy::disallowed_methods,
    reason = "the check's own input, not one of Core's"
)]
fn is_an_entry(entry: &str) -> Result<(), String> {
    let missing = || format!("{entry} is no parity entry");
    let (file, anchor) = entry.split_once('#').ok_or_else(missing)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(root.join(file))
        .map_err(|error| format!("{}: {error}", missing()))?;
    let mut headings = text.lines().filter_map(|line| line.strip_prefix("### "));
    let anchored = |heading: &str| {
        let kept = |c: &char| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ');
        heading
            .to_lowercase()
            .chars()
            .filter(kept)
            .collect::<String>()
            .replace(' ', "-")
    };
    let found = file.starts_with("docs/parity/") && headings.any(|it| anchored(it) == anchor);
    found.then_some(()).ok_or_else(missing)
}

/// What fails of `settings`, its keys declared by `declared`, against `items`.
fn wrong_settings(settings: &Settings, declared: &[(&str, Against)], items: &str) -> Vec<String> {
    let mut held = Vec::new();
    keys(
        &serde_json::to_value(settings).expect("settings are JSON"),
        "",
        &mut held,
    );
    let held: BTreeMap<_, _> = held.into_iter().collect();
    let undeclared = held
        .keys()
        .filter(|key| !declared.iter().any(|(name, _)| name == key));
    let mut wrong: Vec<_> = undeclared
        .map(|key| format!("{key}: neither compared with NVDA's nor said to be Verbatim's own"))
        .collect();
    let mut bits: BTreeMap<&str, (Nvda, i64, i64)> = BTreeMap::new();
    for (key, against) in declared {
        let Some(default) = held.get(*key) else {
            wrong.push(format!("{key}: no such setting"));
            continue;
        };
        let Against::Nvda(nvda) = against else {
            continue;
        };
        if let Values::Bit(bit) = nvda.values {
            let (_, set, all) = bits.entry(nvda.name).or_insert((*nvda, 0, 0));
            *set += if *default == Value::Bool(true) {
                bit
            } else {
                0
            };
            *all += bit;
            continue;
        }
        let Some((nvdas_default, nvdas_range)) = nvdas(items, nvda.name) else {
            wrong.push(format!("{key}: NVDA has no setting {}", nvda.name));
            continue;
        };
        let ours = written(default);
        let mut differences = Vec::new();
        let same_default = match nvda.values {
            Values::Words(pairs) => pairs
                .iter()
                .any(|(word, nvdas)| *word == ours && nvdas.to_lowercase() == nvdas_default),
            Values::Same | Values::Bit(_) => ours.to_lowercase() == nvdas_default,
        };
        if !same_default {
            differences.push(format!("its default is {ours}, and NVDA's {nvdas_default}"));
        }
        match range(settings, key, default, nvda.values) {
            Ok(ours) if nvdas_range == Range::Any || ours.is(&nvdas_range) => {}
            Ok(ours) => differences.push(format!("it takes {ours:?}, and NVDA {nvdas_range:?}")),
            Err(why) => differences.push(why),
        }
        wrong.extend(judged(key, nvda, &differences));
    }
    for (name, (nvda, set, all)) in bits {
        let Some((default, range)) = nvdas(items, name) else {
            wrong.push(format!("NVDA has no setting {name}"));
            continue;
        };
        let mut differences = Vec::new();
        if set.to_string() != default {
            differences.push(format!("the default is {set}, and NVDA's {default}"));
        }
        if !Range::Numbers(0, all).is(&range) {
            differences.push(format!("it takes 0 to {all}, and NVDA {range:?}"));
        }
        wrong.extend(judged(name, &nvda, &differences));
    }
    wrong
}

/// The keys `gestures` bind in the keyboard layout `layout`: each gesture's,
/// in any order.
fn bound<'a>(
    gestures: impl IntoIterator<Item = &'a str>,
    layout: &str,
) -> BTreeSet<BTreeSet<String>> {
    let mut bound = BTreeSet::new();
    for gesture in gestures {
        let (source, keys) = gesture.split_once(':').expect("a gesture's source");
        if source == "kb" || source == format!("kb({layout})") {
            let keys = keys.to_lowercase();
            let key = |key: &str| if key == "nvda" { "verbatim" } else { key }.to_owned();
            bound.insert(keys.split('+').map(key).collect());
        }
    }
    bound
}

/// What fails of a command run by `gestures` against `items`.
fn wrong_command(name: &str, gestures: &[&str], against: Against, items: &str) -> Vec<String> {
    let Against::Nvda(nvda) = against else {
        return Vec::new();
    };
    let every = of_kind(items, "gesture");
    let nvdas: Vec<_> = every
        .iter()
        .filter_map(|(name, ..)| name.split_once(": "))
        .filter(|(script, gesture)| *script == nvda.name && gesture.starts_with("kb"))
        .map(|(_, gesture)| gesture)
        .collect();
    if nvdas.is_empty() {
        return vec![format!("{name}: NVDA has no keys for {}", nvda.name)];
    }
    let mut differences = Vec::new();
    for layout in ["desktop", "laptop"] {
        let ours = bound(gestures.iter().copied(), layout);
        let nvdas = bound(nvdas.iter().copied(), layout);
        if ours != nvdas {
            differences.push(format!(
                "its {layout} keys are {ours:?}, and NVDA's {nvdas:?}"
            ));
        }
    }
    judged(name, &nvda, &differences)
}

/// What fails of the settings no file holds yet.
fn wrong_unfiled(items: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for (name, against, held) in unfiled() {
        let Against::Nvda(nvda) = against else {
            continue;
        };
        let Some((default, _)) = nvdas(items, nvda.name) else {
            wrong.push(format!("{name}: NVDA has no setting {}", nvda.name));
            continue;
        };
        let (same, ours) = match held {
            Held::Text(text) => (text == default, text),
            Held::On(on) => {
                let nvdas = !matches!(default.as_str(), "false" | "0");
                (on == nvdas, on.to_string())
            }
        };
        let differs = format!("its default is {ours}, and NVDA's {default}");
        let differences: Vec<_> = (!same).then_some(differs).into_iter().collect();
        wrong.extend(judged(&name, &nvda, &differences));
    }
    wrong
}

const NONE: [String; 0] = [];

#[test]
fn the_settings_are_nvdas_or_differ_by_a_parity_entry() {
    assert_eq!(wrong_settings(&Settings::default(), SETTINGS, ITEMS), NONE);
    assert_eq!(wrong_unfiled(ITEMS), NONE);
}

#[test]
fn the_commands_keys_are_nvdas_or_differ_by_a_parity_entry() {
    let commands = features::COMMANDS.iter().flat_map(|feature| feature.iter());
    let mut wrong = Vec::new();
    let mut checked = 0;
    for command in commands {
        let name = command.name();
        wrong.extend(wrong_command(
            &format!("{name:?}"),
            command.gestures(),
            name.nvda(),
            ITEMS,
        ));
        checked += 1;
    }
    assert!(checked > 0);
    assert_eq!(wrong, NONE);
}

/// NVDA's list with one line's text changed.
fn changed(from: &str, to: &str) -> String {
    assert_eq!(ITEMS.matches(from).count(), 1, "{from}");
    ITEMS.replace(from, to)
}

/// `SETTINGS` with `key` declared as `against`, or left out.
fn declared(key: &str, against: Option<Against>) -> Vec<(&'static str, Against)> {
    let others = SETTINGS.iter().copied().filter(|(name, _)| *name != key);
    let named = SETTINGS
        .iter()
        .find(|(name, _)| *name == key)
        .expect("a key")
        .0;
    others
        .chain(against.map(|against| (named, against)))
        .collect()
}

/// The check fails on each kind of difference no entry records.
#[test]
fn a_setting_that_differs_fails_the_check() {
    let settings = Settings::default();
    for (from, to, says) in [
        (
            "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=100)",
            "\taudio.soundVolume\t66\t\tinteger(default=90, min=0, max=100)",
            "theme.sound_volume: its default is 100, and NVDA's 90",
        ),
        (
            "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=100)",
            "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=200)",
            "theme.sound_volume: it takes Numbers(0, 100), and NVDA Numbers(0, 200)",
        ),
        (
            "speakTypedWords\t206\t\tinteger(default=0,min=0,max=2)",
            "speakTypedWords\t206\t\tinteger(default=0,min=0,max=3)",
            "reader.speak_typed_words: it takes Each({\"0\", \"1\", \"2\"}), and NVDA Numbers(0, 3)",
        ),
        (
            "options=[DEFAULT, SENTENCE, PARAGRAPH, LINE]",
            "options=[DEFAULT, SENTENCE, LINE]",
            "reader.say_all_unit: it takes Each({\"default\", \"line\", \"paragraph\", \"sentence\"}), \
             and NVDA Each({\"default\", \"line\", \"sentence\"})",
        ),
        (
            "\treviewCursor.followCaret\t",
            "\treviewCursor.followsCaret\t",
            "reader.follow_caret: NVDA has no setting reviewCursor.followCaret",
        ),
    ] {
        assert_eq!(
            wrong_settings(&settings, SETTINGS, &changed(from, to)),
            [says]
        );
    }
    let timeout = changed(
        "integer(default=500, min=100, max=20000)",
        "integer(default=400)",
    );
    assert_eq!(
        wrong_unfiled(&timeout),
        ["multi_press_timeout: its default is 500, and NVDA's 400"]
    );
}

#[test]
fn a_setting_declared_wrongly_fails_the_check() {
    let volume = Nvda::same("audio.soundVolume");
    let modifiers = Nvda::matched("keyboard.NVDAModifierKeys", Values::Bit(1));
    let words = Values::Words(&[("off", "0"), ("always", "1")]);
    for (key, against, says) in [
        (
            "theme.sound_volume",
            None,
            "theme.sound_volume: neither compared with NVDA's nor said to be Verbatim's own",
        ),
        (
            "theme.sound_volume",
            Some(volume.differs("docs/parity/system.md#no-such-entry")),
            "theme.sound_volume: names docs/parity/system.md#no-such-entry, and nothing differs",
        ),
        (
            "locale",
            Some(Nvda::same("general.language").differs("docs/parity/system.md#no-such-entry")),
            "locale: docs/parity/system.md#no-such-entry is no parity entry",
        ),
        (
            "locale",
            Some(Nvda::same("general.language")),
            "locale: its default is null, and NVDA's windows",
        ),
        (
            "reader.speak_typed_words",
            Some(Nvda::matched("keyboard.speakTypedWords", words)),
            "reader.speak_typed_words: `edit_controls` has no value of NVDA's",
        ),
    ] {
        let declared = declared(key, against.map(Against::Nvda));
        assert_eq!(
            wrong_settings(&Settings::default(), &declared, ITEMS),
            [says]
        );
    }
    // One modifier alone, so that both its default and its range differ.
    let mut alone = declared("verbatim_keys.caps_lock", Some(Against::Nvda(modifiers)));
    alone
        .retain(|(key, _)| !matches!(*key, "verbatim_keys.insert" | "verbatim_keys.numpad_insert"));
    let wrong = wrong_settings(&Settings::default(), &alone, ITEMS);
    assert!(
        wrong
            .iter()
            .any(|it| it.contains("the default is 1, and NVDA's 6")),
        "{wrong:?}"
    );
    assert!(
        wrong.iter().any(|it| it.contains("it takes 0 to 1")),
        "{wrong:?}"
    );
}

#[test]
fn a_command_whose_keys_differ_fails_the_check() {
    let words = Against::Nvda(Nvda::same("EditableText.script_caret_moveByWord"));
    let both = ["kb:control+leftarrow", "kb:rightarrow+control"];
    assert_eq!(wrong_command("word", &both, words, ITEMS), NONE);
    let wrong = wrong_command("word", &both[..1], words, ITEMS);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(
        wrong[0].starts_with("word: its desktop keys are"),
        "{wrong:?}"
    );
    // NVDA's for the laptop layout alone.
    let laptop = "EditableText.script_caret_moveByWord: kb:control+rightArrow";
    let items = changed(laptop, &laptop.replace("kb:", "kb(laptop):"));
    let wrong = wrong_command("word", &both, words, &items);
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(
        wrong[0].starts_with("word: its desktop keys are"),
        "{wrong:?}"
    );
    let none = Against::Nvda(Nvda::same("EditableText.script_none"));
    assert_eq!(
        wrong_command("none", &both, none, ITEMS),
        ["none: NVDA has no keys for EditableText.script_none"]
    );
}
