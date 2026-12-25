//! Every load check, on files with one mistake each, and what a good file
//! becomes.

#![allow(clippy::panic, clippy::unwrap_used)]

mod cases;
mod supported;

use cases::{file, rule};
use supported::{all, core_of_today};
use verbatim_extension_rules::{About, Behaviour, Module, Origin, Redirect, load};

/// What is refused, each as an author reads it but without the name of a
/// rule `a`.
fn refusals(text: &str, origin: Origin) -> Vec<String> {
    let refusals = load(text, origin, &all()).err().unwrap_or_default();
    let read = |refusal: String| match refusal.strip_prefix("rule \"a\": ") {
        Some(rest) => rest.to_owned(),
        None => refusal,
    };
    refusals.iter().map(|each| read(each.to_string())).collect()
}

fn good(text: &str) -> Module {
    load(text, Origin::BuiltIn, &all()).unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"))
}

#[test]
fn every_valid_file_loads() {
    for case in cases::valid() {
        assert_eq!(good(&case.file).warnings, [], "{}", case.shows);
        if !case.file.contains("use-inner-window") {
            let installed = refusals(&case.file, Origin::Installed);
            assert!(installed.is_empty(), "{}: {installed:#?}", case.shows);
        }
    }
}

#[test]
fn every_broken_file_has_its_one_refusal() {
    let mut wrong = Vec::new();
    for case in cases::broken() {
        let found = refusals(&case.file, Origin::BuiltIn);
        if case.refusal.is_empty() || found != [case.refusal] {
            wrong.push(format!(
                "{}: wanted {}, found {found:#?}",
                case.shows, case.refusal
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_action_only_for_built_in_rules() {
    let text = file(
        "applications = \"any\"",
        "msaa",
        "kind = \"focus\"\nwindow-class = \"bosa_sdm\"",
        "\"use-inner-window\"",
    );
    good(&text);
    for origin in [Origin::Installed, Origin::DeveloperFolder] {
        assert_eq!(
            refusals(&text, origin),
            ["action: `use-inner-window` is only for Verbatim's own rules"]
        );
    }
}

/// Core has three of the format's behaviours today, and hears a part of its
/// events. A rule that names another one is refused by that name.
#[test]
fn what_core_does_not_have_yet_is_refused_by_name() {
    let today = |text: &str| {
        let refusals = load(text, Origin::BuiltIn, &core_of_today()).err();
        let refusals = refusals.unwrap_or_default().into_iter();
        refusals.map(|each| each.to_string()).collect::<Vec<_>>()
    };
    let three = "[\"editable-text\", \"tree-view-item\", \"dialog\"]";
    for key in ["add-behaviours", "remove-behaviours"] {
        let change = |names: &str| rule("role = \"pane\"", &format!("{key} = {names}"));
        assert_eq!(today(&change(three)), [""; 0]);
        for fourth in Behaviour::ALL {
            if !core_of_today().behaviours.contains(fourth) {
                let name = fourth.name();
                assert_eq!(
                    today(&change(&format!("[\"dialog\", \"{name}\"]"))),
                    [format!(
                        "rule \"a\": action.{key}: `{name}` is not supported by this version of \
                         Verbatim yet"
                    )]
                );
            }
        }
    }
    let heard = |matched| today(&rule(matched, "\"refuse\""));
    assert_eq!(heard("kind = \"focus\""), [""; 0]);
    // Every kind is a rule on those that come, and names none.
    assert_eq!(heard("kind = \"any\"\nwindow-class = \"a\""), [""; 0]);
    // With no backend, both must send it.
    assert_eq!(
        heard("kind = [\"focus\", \"alert\"]"),
        ["UI Automation", "MSAA"].map(|backend| format!(
            "rule \"a\": match.kind: {backend} \"alert\" is not supported by this version of \
             Verbatim yet"
        ))
    );
}

#[test]
fn every_mistake_is_reported() {
    let text = file(
        "applications = [\"notepad\"]",
        "java",
        "roll = \"a\"\nstates = [\"busy\", \"ticked\"]",
        "set.role = \"edit\"\nclear = \"role\"",
    );
    let mut found = refusals(&text, Origin::BuiltIn);
    found.sort();
    let wanted = [
        "action.clear: \"role\" is not a name it takes",
        "action.set.role: \"edit\" is not a role; did you mean \"editable-text\"?",
        "backend: \"java\" is not \"uia\" or \"msaa\"",
        "match.roll: is not a fact; did you mean \"role\"?",
        "match.states: \"ticked\" is not one of the names for `states`; did you mean \"linked\"?",
        "match.states: can hold several at once, so write { any-of = [...] } or { all-of = [...] }",
    ];
    assert_eq!(found, wanted);
}

/// The two refusals that no file has alone, each after the other mistake that
/// brings it.
#[test]
fn a_mistake_that_comes_with_another_is_reported_too() {
    let head = "applications = [\"notepad\"]";
    let part = rule("control-id = 1", "read-class-as = { after = \":\" }");
    assert_eq!(
        refusals(&part, Origin::BuiltIn),
        [
            "match.control-id: is not allowed: a rule taking a part of the class names only \
             `raw-window-class`",
            "match: must name `raw-window-class`, whose part it takes",
        ]
    );
    let of_event = file(head, "java", "property = \"name\"", "clear = \"name\"");
    assert_eq!(
        refusals(&of_event, Origin::BuiltIn),
        [
            "backend: \"java\" is not \"uia\" or \"msaa\"",
            "match.property: cannot stand here",
        ]
    );
}

#[test]
fn a_refusal_names_its_rule_and_in_the_developer_folder_a_newer_verbatim() {
    let unknown = rule("role = \"butto\"", "clear = \"name\"");
    let found = load(&unknown, Origin::DeveloperFolder, &all()).unwrap_err();
    assert_eq!(
        found.first().unwrap().to_string(),
        "rule \"a\": match.role: \"butto\" is not one of the names for `role`; did you mean \
         \"button\"?; a newer Verbatim may know it"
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
        let installed = load(&text, Origin::Installed, &all()).unwrap();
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
    // An editor shows no mark, so it counts for no column.
    assert_eq!(
        refusals("\u{feff}rules = [", Origin::BuiltIn),
        ["line 1, column 10 is not valid TOML: unclosed array, expected `]`"]
    );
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
    let mut tried = 0_usize;
    for case in cases::valid().into_iter().chain(cases::broken()) {
        let Ok(table) = case.file.parse::<toml::Table>() else {
            continue;
        };
        for wrong in &wrongs {
            at_each_place(&Value::Table(table.clone()), wrong, &mut |changed| {
                tried += 1;
                let text = toml::to_string(&changed).unwrap();
                if let Err(refusals) = load(&text, Origin::Installed, &all()) {
                    let is_toml = |each: &str| !each.contains("is not valid TOML");
                    let mut each = refusals.iter().map(ToString::to_string);
                    assert!(
                        !refusals.is_empty() && each.all(|each| is_toml(&each)),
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
    let module = good(&rule(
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

#[test]
fn a_relative_in_braces_with_dots_and_in_a_section_is_one_rule() {
    let action = "redirect-focus = { ancestor = { role = \"menu\", states = \"focused\" } }";
    let dotted = "redirect-focus.ancestor.role = \"menu\"\n\
                  redirect-focus.ancestor.states = \"focused\"";
    let braces = good(&rule(
        "role = \"pane\"\nparent = { role = \"list\", next = { name = \"a\" } }",
        action,
    ));
    for other in [
        "role = \"pane\"\nparent.role = \"list\"\nparent.next.name = \"a\"",
        "role = \"pane\"\n[rules.match.parent]\nrole = \"list\"\nnext.name = \"a\"",
    ] {
        assert_eq!(good(&rule(other, dotted)), braces, "{other}");
    }
    let another = "role = \"pane\"\nparent.role = \"list\"\nnext.name = \"a\"";
    assert_ne!(good(&rule(another, dotted)), braces);
}

#[test]
fn a_redirect_goes_where_it_says() {
    let redirect = |written: &str| {
        let action = format!("redirect-focus = \"{written}\"");
        let mut module = good(&rule("role = \"pane\"", &action));
        match module.rules.remove(0).about {
            About::Control { changes, .. } => changes.redirect_focus,
            About::Window(_) | About::Event(_) => None,
        }
    };
    assert_eq!(redirect("first-child"), Some(Redirect::FirstChild));
    assert_eq!(redirect("active-child"), Some(Redirect::ActiveChild));
}
