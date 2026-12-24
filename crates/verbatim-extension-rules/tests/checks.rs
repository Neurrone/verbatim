//! Every load check, on files with one mistake each, and what a good file
//! becomes.

#![allow(clippy::panic, clippy::unwrap_used)]

#[expect(clippy::too_many_lines, reason = "each is a list of cases")]
mod cases;

use std::collections::BTreeSet;

use cases::{ANY, NOTEPAD, file, msaa, rule, uia};
use verbatim_extension_rules::{Check, Module, Origin, Refusal, RuleName, load};

fn refusals(text: &str, origin: Origin) -> Vec<Refusal> {
    load(text, origin).err().unwrap_or_default()
}

fn checks(text: &str, origin: Origin) -> Vec<(Check, String)> {
    let refusals = refusals(text, origin).into_iter();
    refusals.map(|each| (each.check, each.key)).collect()
}

fn good(text: &str) -> Module {
    load(text, Origin::BuiltIn).unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"))
}

#[test]
fn every_valid_file_loads() {
    for (shows, text) in cases::valid::cases() {
        let loaded = load(&text, Origin::BuiltIn);
        assert!(loaded.is_ok(), "{shows}: {loaded:#?}");
        assert_eq!(loaded.unwrap().warnings, [], "{shows}");
        if !text.contains("use-inner-window") {
            assert!(load(&text, Origin::Installed).is_ok(), "{shows}, installed");
        }
    }
}

#[test]
fn every_broken_file_is_refused_by_its_own_check_alone() {
    let mut wrong = Vec::new();
    for (shows, check, key, text) in cases::broken() {
        let found = refusals(&text, Origin::BuiltIn);
        let is_right = matches!(found.as_slice(), [one] if one.check == check && one.key == key);
        if !is_right {
            wrong.push(format!(
                "{shows}: wanted {check:?} at {key}, found {found:#?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_check_has_a_broken_file() {
    let mut shown: BTreeSet<Check> = cases::broken().into_iter().map(|case| case.1).collect();
    // Shown by `an_action_only_for_built_in_rules`, which needs an origin.
    shown.insert(Check::BuiltInOnly);
    let all: BTreeSet<Check> = Check::ALL.iter().copied().collect();
    assert_eq!(
        all.difference(&shown).collect::<Vec<_>>(),
        Vec::<&Check>::new()
    );
}

#[test]
fn an_action_only_for_built_in_rules() {
    let text = file(
        ANY,
        "msaa",
        "kind = \"focus\"\nwindow-class = \"bosa_sdm\"",
        "\"use-inner-window\"",
    );
    assert_eq!(checks(&text, Origin::BuiltIn), []);
    for origin in [Origin::Installed, Origin::DeveloperFolder] {
        assert_eq!(
            checks(&text, origin),
            [(Check::BuiltInOnly, "action".to_owned())]
        );
    }
}

#[test]
fn every_mistake_is_reported() {
    let text = file(
        NOTEPAD,
        "java",
        "roll = \"a\"\nstates = [\"busy\", \"ticked\"]",
        "set.role = \"edit\"\nclear = \"role\"",
    );
    let found: BTreeSet<_> = checks(&text, Origin::BuiltIn).into_iter().collect();
    let wanted = [
        (Check::UnknownBackend, "backend"),
        (Check::ActionValue, "action.set.role"),
        (Check::ActionValue, "action.clear"),
        (Check::UnknownFact, "match.roll"),
        (Check::PlainList, "match.states"),
        (Check::UnknownValue, "match.states"),
    ];
    let wanted = wanted.map(|(check, key)| (check, key.to_owned()));
    assert_eq!(found, BTreeSet::from(wanted));
}

#[test]
fn a_refusal_names_the_rule_the_key_and_the_reason() {
    let one = |text: &str, origin| {
        let found = refusals(text, origin);
        assert_eq!(found.len(), 1, "{found:#?}");
        found.into_iter().next().unwrap()
    };
    let unknown = rule("role = \"butto\"", "clear = \"name\"");
    let refusal = one(&unknown, Origin::Installed);
    assert_eq!(refusal.rule, Some(RuleName::Id("a".to_owned())));
    assert_eq!(
        refusal.to_string(),
        "rule \"a\": match.role: \"butto\" is not one of the names for `role`; did you mean \
         \"button\"?"
    );
    assert_eq!(
        one(&unknown, Origin::DeveloperFolder).to_string(),
        format!("{refusal}; a newer Verbatim may know it")
    );
    let nameless = rule("role = \"pane\"", "clear = \"name\"").replace("id = \"a\"", "");
    assert_eq!(
        one(&nameless, Origin::BuiltIn).to_string(),
        "rule number 1: id: is not written"
    );
    let name = msaa("kind = \"focus\"\nname = \"x\"", "\"refuse\"");
    assert_eq!(
        one(&name, Origin::BuiltIn).to_string(),
        "rule \"a\": match.name: cannot be used by `refuse` before an MSAA \"focus\" event is \
         accepted: name, value, description and presentation are not read before an MSAA focus \
         is accepted"
    );
    assert_eq!(
        one(&format!("roles = 1\n{NOTEPAD}"), Origin::BuiltIn).to_string(),
        "roles: is not a key of `module.toml`; did you mean \"rules\"?"
    );
}

#[test]
fn a_renamed_class_is_a_warning_in_a_built_in_file() {
    let renamed = [
        ("RichEdit20A", "RichEdit20"),
        ("WindowsForms10.EDIT.app.0", "Edit"),
        ("ATL:Foo", "Foo"),
        ("ATL:WindowsForms10.EDIT.app.0", "WindowsForms10.EDIT.app.0"),
    ];
    for (name, seen) in renamed {
        let text = rule(&format!("window-class = \"{name}\""), "clear = \"name\"");
        let warnings = good(&text).warnings;
        assert_eq!(warnings.len(), 1, "{name}");
        let warning = warnings.first().unwrap().to_string();
        assert!(warning.contains(&format!("use \"{seen}\"")), "{warning}");
        let installed = load(&text, Origin::Installed).unwrap();
        assert_eq!(installed.warnings, []);
    }
    for name in [
        "WindowsForms10.app.0",
        "WindowsForms10..app.0",
        "ATL:",
        "WindowsForms10.EDIT",
        "windowsforms10.EDIT.app.0",
    ] {
        let text = rule(&format!("window-class = \"{name}\""), "clear = \"name\"");
        assert_eq!(good(&text).warnings, [], "{name}");
    }
}

#[test]
fn a_file_with_a_byte_order_mark_loads() {
    good(&format!(
        "\u{feff}{}",
        rule("role = \"pane\"", "clear = \"name\"")
    ));
}

/// Every value of every case is replaced in turn by one of a wrong type:
/// nothing panics, and a file is only ever refused with a reason.
#[test]
fn no_value_of_a_wrong_type_stops_the_parser() {
    use toml::Value;

    /// Calls `see` with the file once for each place, `wrong` standing there.
    fn at_each_place(value: &Value, wrong: &Value, see: &mut dyn FnMut(Value)) {
        match value {
            Value::Table(table) => {
                for (key, inner) in table {
                    let mut with = |changed| {
                        let mut table = table.clone();
                        table.insert(key.clone(), changed);
                        see(Value::Table(table));
                    };
                    with(wrong.clone());
                    at_each_place(inner, wrong, &mut with);
                }
            }
            Value::Array(list) => {
                for (index, inner) in list.iter().enumerate() {
                    let mut with = |changed| {
                        let mut list = list.clone();
                        *list.get_mut(index).unwrap() = changed;
                        see(Value::Array(list));
                    };
                    with(wrong.clone());
                    at_each_place(inner, wrong, &mut with);
                }
            }
            Value::String(_)
            | Value::Integer(_)
            | Value::Float(_)
            | Value::Boolean(_)
            | Value::Datetime(_) => {}
        }
    }

    let empty = || Value::Table(toml::Table::new());
    let mut nested = toml::Table::new();
    nested.insert("x".to_owned(), empty());
    let wrongs = [
        Value::Integer(1),
        Value::Float(1.5),
        Value::Boolean(true),
        Value::String(String::new()),
        Value::String("x".to_owned()),
        Value::Array(Vec::new()),
        Value::Array(vec![Value::Array(Vec::new())]),
        Value::Array(vec![empty()]),
        empty(),
        Value::Table(nested),
    ];
    let valid = cases::valid::cases().into_iter().map(|case| case.1);
    let broken = cases::broken().into_iter().map(|case| case.3);
    let mut tried = 0_usize;
    for text in valid.chain(broken) {
        let Ok(table) = text.parse::<toml::Table>() else {
            continue;
        };
        for wrong in &wrongs {
            at_each_place(&Value::Table(table.clone()), wrong, &mut |changed| {
                tried += 1;
                let text = toml::to_string(&changed).unwrap();
                if let Err(refusals) = load(&text, Origin::Installed) {
                    assert!(!refusals.is_empty(), "{text}");
                    assert!(
                        refusals.iter().all(|each| each.check != Check::Toml),
                        "{text}"
                    );
                }
            });
        }
    }
    assert!(tried > 10_000, "{tried}");
}

#[test]
fn a_text_test_names_every_way_a_text_can_match() {
    use verbatim_extension_rules::{About, Matcher, ObjectFact, RuleFact, Text, TextTest};
    let module = good(&uia(
        "name = { prefix = [\"a\", \"b\"], has-word = \"c\" }",
        "clear = \"name\"",
    ));
    let about = &module.rules.first().unwrap().about;
    let About::Control { when, .. } = about else {
        panic!("{about:?}")
    };
    let Matcher::Fact(RuleFact::Object(ObjectFact::Text(Text::Name, tests))) = when else {
        panic!("{when:?}")
    };
    let tests: Vec<&TextTest> = tests.iter().collect();
    assert_eq!(tests.len(), 2, "{tests:?}");
}
