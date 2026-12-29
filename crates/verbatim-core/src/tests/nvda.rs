//! Verbatim's settings and commands against NVDA's at the pinned commit, as
//! the port list holds them (`docs/porting/port-list/items.tsv`): a setting's
//! name, default and range, and a command's desktop and laptop keys. Verbatim's
//! side is read from the settings' own types and [`features::COMMANDS`]. A
//! difference passes only where the declaration names its parity entry, which
//! must exist, and states what Verbatim has there; an entry named, or a value
//! stated, where nothing differs so fails too.
//!
//! Not checked: a synthesizer's own settings, whose defaults NVDA gives in
//! code; the values a text setting of NVDA's takes, which its rules do not
//! state; and the range of a setting no file holds yet, which nothing can set.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use verbatim_model::{KeyboardLayout, ModifierKeys};
use verbatim_settings::nvda::{self, Against, Nvda, Ours, Values};
use verbatim_settings::{KeysChoice, LevelSetting, Settings, SpellingConfig};

use crate::features;
use crate::machinery::settings::unfiled;

const ITEMS: &str = include_str!("../../../../docs/porting/port-list/items.tsv");

/// The parity files the declarations name, built in because this crate reads no
/// file. One missing here fails the check.
const PARITY: [(&str, &str); 3] = [
    (
        "docs/parity/input.md",
        include_str!("../../../../docs/parity/input.md"),
    ),
    (
        "docs/parity/speech-audio.md",
        include_str!("../../../../docs/parity/speech-audio.md"),
    ),
    (
        "docs/parity/system.md",
        include_str!("../../../../docs/parity/system.md"),
    ),
];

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

/// Whether `key` takes `word`, written as [`Values::Words`] writes it. A log
/// level that names none is kept, not taken.
fn is_taken(settings: &Settings, key: &str, word: &str) -> bool {
    let value = match word {
        "null" => Value::Null,
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        word => Value::from(word),
    };
    with(settings, key, value).is_ok_and(|read| !matches!(read.log_level, LevelSetting::Unknown(_)))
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
    if let Values::Words(pairs) = values
        && let Some((word, _)) = pairs
            .iter()
            .find(|(word, _)| !is_taken(settings, key, word))
    {
        return Err(format!("it does not take `{word}`, matched with NVDA's"));
    }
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

/// Something of Verbatim's that is not NVDA's.
enum Difference {
    /// Its default, as [`Ours::Default`] writes it.
    Default(String),
    /// Its default in the laptop layout, as [`Ours::LaptopDefault`] writes it.
    LaptopDefault(String),
    /// What it takes.
    Range(Range),
    /// Its keys in the keyboard layout named.
    Keys(&'static str, Bound),
    /// The two cannot be matched, which no parity entry excuses.
    Unmatched,
}

impl Difference {
    /// Whether it is what `ours` states.
    fn is(&self, ours: &Ours) -> bool {
        match (self, ours) {
            (Self::Default(found), Ours::Default(stated))
            | (Self::LaptopDefault(found), Ours::LaptopDefault(stated)) => found == stated,
            (Self::Range(found), Ours::Range(least, most)) => {
                *found == Range::Numbers(*least, *most)
            }
            (Self::Keys(layout, found), Ours::Keys(stated)) => {
                bound(stated.iter().copied(), layout).as_ref() == Ok(found)
            }
            _ => false,
        }
    }
}

/// What fails of `key`, which differs from NVDA's `nvda` by `differences`, each
/// with its report: one its declaration does not state, one stated that is not
/// there, and a parity entry that is not.
fn judged(key: &str, nvda: &Nvda, differences: &[(Difference, String)]) -> Vec<String> {
    let Some(declared) = nvda.differs else {
        let unrecorded = differences.iter().map(|(_, says)| format!("{key}: {says}"));
        return unrecorded.collect();
    };
    let entry = declared.entry;
    if differences.is_empty() {
        return vec![format!("{key}: names {entry}, and nothing differs")];
    }
    let mut wrong: Vec<_> = differences
        .iter()
        .filter(|(found, _)| !declared.ours.iter().any(|ours| found.is(ours)))
        .map(|(_, says)| format!("{key}: {says}, which is not stated with {entry}"))
        .collect();
    let absent = declared
        .ours
        .iter()
        .filter(|ours| !differences.iter().any(|(found, _)| found.is(ours)));
    wrong.extend(absent.map(|ours| format!("{key}: states {ours:?}, and does not differ so")));
    wrong.extend(
        is_an_entry(entry)
            .err()
            .map(|error| format!("{key}: {error}")),
    );
    wrong
}

/// That `entry`, a parity file and a heading's anchor, is there.
fn is_an_entry(entry: &str) -> Result<(), String> {
    let missing = || format!("{entry} is no parity entry");
    let (file, anchor) = entry.split_once('#').ok_or_else(missing)?;
    let (_, text) = PARITY
        .iter()
        .find(|(name, _)| *name == file)
        .ok_or_else(|| format!("{entry}: {file} is not among this check's parity files"))?;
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
    let found = headings.any(|it| anchored(it) == anchor);
    found.then_some(()).ok_or_else(missing)
}

/// A key of Verbatim's that is a bit of one number of NVDA's, and the bit.
type Bit<'a> = (&'a str, i64);

/// NVDA's number that `bits` make up while `settings` act in `layout`.
fn number(settings: &Settings, bits: &[Bit<'_>], layout: KeyboardLayout) -> i64 {
    let mut acting = settings.clone();
    let keys = &mut acting.verbatim_keys.keys;
    *keys = KeysChoice::Chosen(keys.in_layout(layout));
    let file = serde_json::to_value(acting).expect("settings are JSON");
    let set =
        |key: &str| file.pointer(&format!("/{}", key.replace('.', "/"))) == Some(&true.into());
    let set = bits.iter().filter(|(key, _)| set(key));
    set.map(|(_, bit)| bit).sum()
}

/// Whether a file that writes each of `bits` as `written` has it is read so.
fn takes(settings: &Settings, bits: &[Bit<'_>], written: i64) -> bool {
    let read = bits
        .iter()
        .try_fold(settings.clone(), |settings, (key, bit)| {
            with(&settings, key, (written & bit != 0).into())
        });
    read.is_ok_and(|read| number(&read, bits, KeyboardLayout::Desktop) == written)
}

/// What fails of `settings`, its keys declared by `declared`, against `items`.
/// One synthesizer has its settings for characters written, by NVDA's name for
/// each synthesizer.
fn wrong_settings(settings: &Settings, declared: &[(String, Against)], items: &str) -> Vec<String> {
    let mut settings = settings.clone();
    let spelling = &mut settings.speech.spelling;
    spelling.insert("__many__".to_owned(), SpellingConfig::default());
    let settings = &settings;
    let mut held = Vec::new();
    keys(
        &serde_json::to_value(settings).expect("settings are JSON"),
        "",
        &mut held,
    );
    let held: BTreeMap<_, _> = held.into_iter().collect();
    let undeclared = held
        .keys()
        .filter(|key| !declared.iter().any(|(name, _)| name == *key));
    let mut wrong: Vec<_> = undeclared
        .map(|key| format!("{key}: neither compared with NVDA's nor said to be Verbatim's own"))
        .collect();
    let mut bits: BTreeMap<&str, (Nvda, Vec<Bit>)> = BTreeMap::new();
    for (key, against) in declared {
        let Some(default) = held.get(key) else {
            wrong.push(format!("{key}: no such setting"));
            continue;
        };
        let Against::Nvda(nvda) = against else {
            continue;
        };
        if let Values::Bit(bit) = nvda.values {
            let (_, held) = bits.entry(nvda.name).or_insert((*nvda, Vec::new()));
            held.push((key, bit));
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
            let says = format!("its default is {ours}, and NVDA's {nvdas_default}");
            differences.push((Difference::Default(ours), says));
        }
        match range(settings, key, default, nvda.values) {
            Ok(ours) if nvdas_range == Range::Any || ours.is(&nvdas_range) => {}
            Ok(ours) => {
                let says = format!("it takes {ours:?}, and NVDA {nvdas_range:?}");
                differences.push((Difference::Range(ours), says));
            }
            Err(why) => differences.push((Difference::Unmatched, why)),
        }
        wrong.extend(judged(key, nvda, &differences));
    }
    for (name, (nvda, held)) in bits {
        let Some((default, range)) = nvdas(items, name) else {
            wrong.push(format!("NVDA has no setting {name}"));
            continue;
        };
        let mut differences = Vec::new();
        let [desktop, laptop] = [KeyboardLayout::Desktop, KeyboardLayout::Laptop]
            .map(|layout| number(settings, &held, layout).to_string());
        if desktop != default {
            let says = format!("the default is {desktop}, and NVDA's {default}");
            differences.push((Difference::Default(desktop), says));
        }
        if laptop != default {
            let says =
                format!("the default in the laptop layout is {laptop}, and NVDA's {default}");
            differences.push((Difference::LaptopDefault(laptop), says));
        }
        let all: i64 = held.iter().map(|(_, bit)| bit).sum();
        let taken = (0..=all).filter(|written| takes(settings, &held, *written));
        let (least, most) = taken.fold((all, 0), |(least, most), it| (least.min(it), most.max(it)));
        let ours = Range::Numbers(least, most);
        if !ours.is(&range) {
            let says = format!("it takes {least} to {most}, and NVDA {range:?}");
            differences.push((Difference::Range(ours), says));
        }
        wrong.extend(judged(name, &nvda, &differences));
    }
    wrong
}

/// The keys bound in one keyboard layout, each gesture's in any order.
type Bound = BTreeSet<BTreeSet<String>>;

/// The keys `gestures` bind in the keyboard layout `layout`, or the first
/// gesture whose source is no keyboard's, in every layout or in one of NVDA's.
fn bound<'a>(gestures: impl IntoIterator<Item = &'a str>, layout: &str) -> Result<Bound, String> {
    let mut bound = BTreeSet::new();
    for gesture in gestures {
        let unknown = || format!("no way to read the source of {gesture}");
        let (source, keys) = gesture.split_once(':').ok_or_else(unknown)?;
        let of = match source {
            "kb" => layout,
            "kb(desktop)" => "desktop",
            "kb(laptop)" => "laptop",
            _ => return Err(unknown()),
        };
        if of == layout {
            let keys = keys.to_lowercase();
            let key = |key: &str| if key == "nvda" { "verbatim" } else { key }.to_owned();
            bound.insert(keys.split('+').map(key).collect());
        }
    }
    Ok(bound)
}

/// Whether `gesture`, one of NVDA's, comes from a touch screen or a braille
/// display, whose gestures are not compared.
fn is_no_keys(gesture: &str) -> bool {
    let source = gesture.split([':', '(']).next();
    matches!(source, Some("ts" | "br" | "bk"))
}

/// What fails of a command run by `gestures`, the desktop layout's and then
/// the laptop's, against `items`.
fn wrong_command(name: &str, gestures: [&[&str]; 2], against: Against, items: &str) -> Vec<String> {
    let every = of_kind(items, "gesture");
    let mut nvdas = Vec::new();
    if let Against::Nvda(nvda) = against {
        let named = every.iter().filter_map(|(name, ..)| name.split_once(": "));
        nvdas.extend(
            named
                .filter(|(script, gesture)| *script == nvda.name && !is_no_keys(gesture))
                .map(|(_, gesture)| gesture),
        );
        let scripts = of_kind(items, "script");
        if nvdas.is_empty() && !scripts.iter().any(|(script, ..)| *script == nvda.name) {
            return vec![format!("{name}: NVDA has no command {}", nvda.name)];
        }
    }
    let mut differences = Vec::new();
    for (layout, gestures) in ["desktop", "laptop"].into_iter().zip(gestures) {
        // Verbatim's own command's gestures are read too, so that each source
        // is known.
        let both = bound(gestures.iter().copied(), layout)
            .and_then(|ours| Ok((ours, bound(nvdas.iter().copied(), layout)?)));
        let (ours, nvdas) = match both {
            Ok(both) => both,
            Err(why) => return vec![format!("{name}: {why}")],
        };
        if ours != nvdas {
            let says = format!("its {layout} keys are {ours:?}, and NVDA's {nvdas:?}");
            differences.push((Difference::Keys(layout, ours), says));
        }
    }
    match against {
        Against::Own => Vec::new(),
        Against::Nvda(nvda) => judged(name, &nvda, &differences),
    }
}

/// What fails of the commands of NVDA's said to be left out, `left_out`, against `items`
/// and the scripts Verbatim's commands are.
fn wrong_left_out(left_out: &[(&str, &str)], ours: &[Against], items: &str) -> Vec<String> {
    let scripts = of_kind(items, "script");
    let mut wrong = Vec::new();
    for (left, entry) in left_out {
        if !scripts.iter().any(|(script, ..)| script == left) {
            wrong.push(format!("{left}: NVDA has no such command"));
        }
        let is_it = |one: &Against| matches!(one, Against::Nvda(nvda) if nvda.name == *left);
        if ours.iter().any(is_it) {
            wrong.push(format!(
                "{left}: Verbatim has it, and it is said to be left out"
            ));
        }
        wrong.extend(is_an_entry(entry).err());
    }
    wrong
}

/// What fails of the settings no file holds yet.
fn wrong_unfiled(items: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for (name, against, on) in unfiled() {
        let Against::Nvda(nvda) = against else {
            continue;
        };
        let Some((default, _)) = nvdas(items, nvda.name) else {
            wrong.push(format!("{name}: NVDA has no setting {}", nvda.name));
            continue;
        };
        let nvdas = !matches!(default.as_str(), "false" | "0");
        let (same, ours) = (on == nvdas, on.to_string());
        let says = format!("its default is {ours}, and NVDA's {default}");
        let differs = (!same).then_some((Difference::Default(ours), says));
        let differences: Vec<_> = differs.into_iter().collect();
        wrong.extend(judged(&name, &nvda, &differences));
    }
    wrong
}

const NONE: [String; 0] = [];

#[test]
fn the_settings_are_nvdas_or_differ_by_a_parity_entry() {
    assert_eq!(
        wrong_settings(&Settings::default(), &nvda::settings(), ITEMS),
        NONE
    );
    assert_eq!(wrong_unfiled(ITEMS), NONE);
}

#[test]
fn the_commands_keys_are_nvdas_or_differ_by_a_parity_entry() {
    let commands = features::COMMANDS.iter().flat_map(|feature| feature.iter());
    let mut wrong = Vec::new();
    let mut checked = 0;
    let [desktop, laptop] = &*super::commands::LAYOUTS;
    for command in commands {
        let name = command.name();
        let keys = |file| command.gestures(file).collect::<Vec<_>>();
        wrong.extend(wrong_command(
            &format!("{name:?}"),
            [&keys(desktop), &keys(laptop)],
            name.nvda(),
            ITEMS,
        ));
        checked += 1;
    }
    assert!(checked > 0);
    assert_eq!(wrong, NONE);
}

/// How each of Verbatim's commands stands to NVDA's.
fn commands() -> Vec<Against> {
    let every = features::COMMANDS.iter().flat_map(|feature| feature.iter());
    every.map(|command| command.name().nvda()).collect()
}

#[test]
fn the_commands_left_out_are_nvdas_and_have_a_parity_entry() {
    let left_out = features::gui::LEFT_OUT;
    assert_eq!(wrong_left_out(left_out, &commands(), ITEMS), NONE);
}

#[test]
fn a_command_wrongly_left_out_fails_the_check() {
    const ENTRY: &str = "docs/parity/system.md#keys-that-open-a-window-of-the-settings";
    let save = "GlobalCommands.script_saveConfiguration";
    for (left, entry, why) in [
        (
            save,
            ENTRY,
            "GlobalCommands.script_saveConfiguration: Verbatim has it, and it is said to be left out",
        ),
        (
            "GlobalCommands.script_none",
            ENTRY,
            "GlobalCommands.script_none: NVDA has no such command",
        ),
        (
            "GlobalCommands.script_activateVoiceDialog",
            "docs/parity/system.md#none",
            "docs/parity/system.md#none is no parity entry",
        ),
    ] {
        assert_eq!(wrong_left_out(&[(left, entry)], &commands(), ITEMS), [why]);
    }
}

/// NVDA's list with one line's text changed.
fn changed(from: &str, to: &str) -> String {
    assert_eq!(ITEMS.matches(from).count(), 1, "{from}");
    ITEMS.replace(from, to)
}

/// [`nvda::settings`] with `key` declared as `against`, or left out.
fn declared(key: &str, against: Option<Against>) -> Vec<(String, Against)> {
    let others = nvda::settings()
        .into_iter()
        .filter(|(name, _)| *name != key);
    let named = nvda::settings()
        .into_iter()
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
            "audio.sound_volume: its default is 100, and NVDA's 90",
        ),
        (
            "capPitchChange\t56\t\tinteger(default=30,min=-100,max=100)",
            "capPitchChange\t56\t\tinteger(default=30,min=-90,max=100)",
            "speech.spelling.__many__.capital_pitch_change: it takes Numbers(-100, 100), \
             and NVDA Numbers(-90, 100)",
        ),
        (
            "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=100)",
            "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=200)",
            "audio.sound_volume: it takes Numbers(0, 100), and NVDA Numbers(0, 200)",
        ),
        (
            "integer(default=500, min=100, max=20000)",
            "integer(default=400, min=100, max=20000)",
            "keyboard.multi_press_timeout_ms: its default is 500, and NVDA's 400",
        ),
        (
            "integer(default=500, min=100, max=20000)",
            "integer(default=500, min=100, max=30000)",
            "keyboard.multi_press_timeout_ms: it takes Numbers(100, 20000), \
             and NVDA Numbers(100, 30000)",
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
            wrong_settings(&settings, &nvda::settings(), &changed(from, to)),
            [says]
        );
    }
    let skims = changed(
        "\tkeyboard.allowSkimReadingInSayAll\t211\t\tboolean(default=False)",
        "\tkeyboard.allowSkimReadingInSayAll\t211\t\tboolean(default=True)",
    );
    assert_eq!(
        wrong_unfiled(&skims),
        ["allow_skim_reading: its default is false, and NVDA's true"]
    );
}

#[test]
fn a_setting_declared_wrongly_fails_the_check() {
    let volume = Nvda::same("audio.soundVolume");
    let modifiers = Nvda::matched("keyboard.NVDAModifierKeys", Values::Bit(1));
    let words = Values::Words(&[("off", "0"), ("always", "1")]);
    let more = Values::Words(&[
        ("off", "0"),
        ("edit_controls", "1"),
        ("sometimes", "2"),
        ("always", "2"),
    ]);
    let levels = Values::Words(&[("info", "INFO"), ("loud", "DEBUG")]);
    for (key, against, says) in [
        (
            "audio.sound_volume",
            None,
            "audio.sound_volume: neither compared with NVDA's nor said to be Verbatim's own",
        ),
        (
            "audio.sound_volume",
            Some(volume.differs("docs/parity/system.md#no-such-entry", &[])),
            "audio.sound_volume: names docs/parity/system.md#no-such-entry, and nothing differs",
        ),
        (
            "locale",
            Some(Nvda::same("general.language").differs(
                "docs/parity/system.md#no-such-entry",
                &[Ours::Default("null")],
            )),
            "locale: docs/parity/system.md#no-such-entry is no parity entry",
        ),
        (
            "locale",
            Some(
                Nvda::same("general.language")
                    .differs("docs/parity/none.md#entry", &[Ours::Default("null")]),
            ),
            "locale: docs/parity/none.md#entry: docs/parity/none.md is not among this check's \
             parity files",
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
        (
            "reader.speak_typed_words",
            Some(Nvda::matched("keyboard.speakTypedWords", more)),
            "reader.speak_typed_words: it does not take `sometimes`, matched with NVDA's",
        ),
        (
            "log_level",
            Some(Nvda::matched("general.loggingLevel", levels)),
            "log_level: it does not take `loud`, matched with NVDA's",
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
    alone.retain(|(key, _)| {
        !matches!(
            key.as_str(),
            "verbatim_keys.insert" | "verbatim_keys.numpad_insert"
        )
    });
    let wrong = wrong_settings(&Settings::default(), &alone, ITEMS);
    assert!(
        wrong
            .iter()
            .any(|it| it.contains("the default is 0, and NVDA's 6")),
        "{wrong:?}"
    );
    assert!(
        wrong.iter().any(|it| it.contains("it takes 0 to 1")),
        "{wrong:?}"
    );
}

/// A parity entry excuses only what is stated with it.
#[test]
fn a_difference_other_than_the_one_stated_fails_the_check() {
    const ENTRY: &str = "docs/parity/input.md#spoken-vocabulary-and-key-layouts";
    let mut settings = Settings::default();
    let numpad = ModifierKeys::new(false, false, true).unwrap();
    settings.verbatim_keys.keys = KeysChoice::Chosen(numpad);
    settings.locale = Some("de".to_owned());
    let language = "docs/parity/system.md#the-language-before-one-is-chosen";
    assert_eq!(
        wrong_settings(&settings, &nvda::settings(), ITEMS),
        [
            format!(
                "locale: its default is de, and NVDA's windows, which is not stated with {language}"
            ),
            "locale: states Default(\"null\"), and does not differ so".to_owned(),
            format!(
                "keyboard.NVDAModifierKeys: the default is 2, and NVDA's 6, \
                 which is not stated with {ENTRY}"
            ),
            format!(
                "keyboard.NVDAModifierKeys: the default in the laptop layout is 2, and NVDA's 6, \
                 which is not stated with {ENTRY}"
            ),
            "keyboard.NVDAModifierKeys: states LaptopDefault(\"7\"), and does not differ so"
                .to_owned(),
        ]
    );
    let volume = Nvda::same("audio.soundVolume").differs(ENTRY, &[Ours::Range(0, 90)]);
    let volume = declared("audio.sound_volume", Some(Against::Nvda(volume)));
    let items = changed(
        "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=100)",
        "\taudio.soundVolume\t66\t\tinteger(default=100, min=0, max=200)",
    );
    let wrong = wrong_settings(&Settings::default(), &volume, &items);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    let menu = features::gui::Script::ShowGui.nvda();
    assert_eq!(
        wrong_command("menu", [&[features::gui::SHOW_GUI]; 2], menu, ITEMS),
        NONE
    );
    let show: &[&str] = &[features::gui::SHOW_GUI];
    let other: &[&str] = &["kb:f9"];
    for moved in [[other; 2], [show, &[]]] {
        let wrong = wrong_command("menu", moved, menu, ITEMS);
        assert!(!wrong.is_empty(), "{moved:?}");
        assert!(wrong[0].contains("which is not stated with"), "{wrong:?}");
    }
}

#[test]
fn a_gesture_of_an_unknown_source_fails_the_check() {
    let words = Against::Nvda(Nvda::same("EditableText.script_caret_moveByWord"));
    let gestures = [
        "kb:control+leftarrow",
        "kb:control+rightarrow",
        "kb(destkop):f5",
    ];
    for against in [words, Against::Own] {
        assert_eq!(
            wrong_command("word", [&gestures; 2], against, ITEMS),
            ["word: no way to read the source of kb(destkop):f5"]
        );
    }
    let nvdas = "EditableText.script_caret_moveByWord: kb:control+rightArrow";
    let items = changed(nvdas, &nvdas.replace("kb:", "kb(destkop):"));
    assert_eq!(
        wrong_command("word", [&gestures[..2]; 2], words, &items),
        ["word: no way to read the source of kb(destkop):control+rightArrow"]
    );
}

#[test]
fn a_command_whose_keys_differ_fails_the_check() {
    let words = Against::Nvda(Nvda::same("EditableText.script_caret_moveByWord"));
    let both = ["kb:control+leftarrow", "kb:rightarrow+control"];
    assert_eq!(wrong_command("word", [&both; 2], words, ITEMS), NONE);
    let wrong = wrong_command("word", [&both[..1]; 2], words, ITEMS);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(
        wrong[0].starts_with("word: its desktop keys are"),
        "{wrong:?}"
    );
    // NVDA's for the laptop layout alone.
    let laptop = "EditableText.script_caret_moveByWord: kb:control+rightArrow";
    let items = changed(laptop, &laptop.replace("kb:", "kb(laptop):"));
    let wrong = wrong_command("word", [&both; 2], words, &items);
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(
        wrong[0].starts_with("word: its desktop keys are"),
        "{wrong:?}"
    );
    let none = Against::Nvda(Nvda::same("EditableText.script_none"));
    assert_eq!(
        wrong_command("none", [&both; 2], none, ITEMS),
        ["none: NVDA has no command EditableText.script_none"]
    );
}

/// A layout's keys are compared with NVDA's for it, and a command NVDA gives
/// no keys has none.
#[test]
fn keys_of_the_wrong_layout_fail_the_check() {
    let next = Against::Nvda(Nvda::same("GlobalCommands.script_nextSynthSetting"));
    let desktop: &[&str] = &["kb:control+rightarrow+verbatim"];
    let laptop: &[&str] = &["kb:control+rightarrow+shift+verbatim"];
    assert_eq!(wrong_command("next", [desktop, laptop], next, ITEMS), NONE);
    assert_eq!(
        wrong_command("next", [laptop, desktop], next, ITEMS).len(),
        2
    );
    let wrong = wrong_command("next", [desktop; 2], next, ITEMS);
    assert!(
        wrong[0].starts_with("next: its laptop keys are"),
        "{wrong:?}"
    );
    let first = Against::Nvda(Nvda::same("GlobalCommands.script_firstValueSynthRing"));
    assert_eq!(wrong_command("first", [&[]; 2], first, ITEMS), NONE);
    assert_eq!(wrong_command("first", [desktop; 2], first, ITEMS).len(), 2);
}
