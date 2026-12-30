//! Every load check, on files with one mistake each, and what a good file
//! becomes.

use crate::cases::{file, rule};
use crate::supported::all;
use verbatim_extension_rules::{Fact, Module, Moment, Supported, load};
use verbatim_rule_types::{
    Backends, Behaviour, ControlPath, Event, EventAction, FurtherName, MsaaKind, Origin, Relative,
    SpokenText, StateName, Text, TextChange, TextSource, UiaKind, Vocabulary as _,
};

/// What is refused, each as an author reads it but without the name of a
/// rule `a`.
fn refusals(text: &str, origin: Origin) -> Vec<String> {
    refusals_by(&all(), text, origin)
}

/// The same, of a Verbatim that can act on `supported`.
fn refusals_by(supported: &Supported, text: &str, origin: Origin) -> Vec<String> {
    let refusals = load(text, origin, supported).err().unwrap_or_default();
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
    for case in crate::cases::valid() {
        assert_eq!(good(&case.file).warnings, [], "{}", case.shows);
        if !case.file.contains("use-inner-window") {
            let installed = refusals(&case.file, Origin::Installed);
            assert!(installed.is_empty(), "{}: {installed:#?}", case.shows);
        }
    }
}

/// Everything, but a program's version only for a rule that says `read-with`.
fn version_to_read_with() -> Supported {
    let mut supported = all();
    let version = Fact::Further(FurtherName::ApplicationVersion);
    for judges in supported.judged.values_mut() {
        assert!(judges.facts.remove(&version));
    }
    let windows = supported.judged.get_mut(&Moment::BackendChosen).unwrap();
    windows.facts_to_read_with.insert(version);
    supported
}

/// A mistake that hides what a rule on windows does has nothing refused beside
/// it that only some of those rules may name.
#[test]
fn every_broken_file_has_its_one_refusal() {
    let (all, of_windows) = (all(), version_to_read_with());
    let mut wrong = Vec::new();
    for case in crate::cases::broken() {
        let is_on_windows = case.file.contains("[[window-rules]]");
        let supported = if is_on_windows { &of_windows } else { &all };
        let found = refusals_by(supported, &case.file, Origin::BuiltIn);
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
        "event = \"use-inner-window\"",
    );
    good(&text);
    for origin in [Origin::Installed, Origin::DeveloperFolder] {
        assert_eq!(
            refusals(&text, origin),
            ["action.event: `use-inner-window` is only for Verbatim's own rules"]
        );
    }
}

/// A rule that names a behaviour or an event that the Verbatim loading it does not
/// have is refused by that name.
#[test]
fn what_core_does_not_have_yet_is_refused_by_name() {
    let supported = Supported {
        behaviours: [Behaviour::Dialog].into(),
        events: [Event::Uia(UiaKind::Focus), Event::Msaa(MsaaKind::Focus)].into(),
        ..all()
    };
    let refused = |text: &str| {
        let refusals = load(text, Origin::BuiltIn, &supported).err();
        let refusals = refusals.unwrap_or_default().into_iter();
        refusals.map(|each| each.to_string()).collect::<Vec<_>>()
    };
    for key in ["add-behaviours", "remove-behaviours"] {
        let change = |names: &str| refused(&rule("role = \"pane\"", &format!("{key} = {names}")));
        assert_eq!(change("[\"dialog\"]"), [""; 0]);
        for other in Behaviour::ALL.iter().filter(|it| **it != Behaviour::Dialog) {
            let name = other.name();
            assert_eq!(
                change(&format!("[\"dialog\", \"{name}\"]")),
                [format!(
                    "rule \"a\": action.{key}: `{name}` is not supported by this version of \
                     Verbatim yet"
                )]
            );
        }
    }
    let heard = |matched| refused(&rule(matched, "event = \"refuse\""));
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

/// Of nothing supported, every kind of rule is refused by its action and by
/// each fact it names, and a module's silence too; what needs nothing loads.
#[test]
fn a_verbatim_that_supports_nothing_refuses_every_rule() {
    let refused = |text: &str| {
        let refusals = load(text, Origin::BuiltIn, &Supported::default()).err();
        let refusals = refusals.unwrap_or_default().into_iter();
        refusals.map(|each| each.to_string()).collect::<Vec<_>>()
    };
    let not_yet = "is not supported by this version of Verbatim yet";
    let of = |kind: &str, matched: &str, action: &str| {
        let head = "applications = [\"notepad\"]\n";
        refused(&format!(
            "{head}[[{kind}]]\nid = \"a\"\n[{kind}.match]\n{matched}\n[{kind}.action]\n{action}\n"
        ))
    };
    let class = "window-class = \"a\"";
    for (kind, action, named) in [
        ("window-rules", "read-with = \"uia\"", "read-with:"),
        ("control-rules", "set.name = \"b\"", "set:"),
        ("control-rules", "add-states = \"clickable\"", "add-states:"),
    ] {
        let found = of(kind, class, action);
        let first = format!("rule \"a\": action.{named} {not_yet}");
        assert!(found.contains(&first), "{found:#?}");
        let fact = format!("rule \"a\": match.window-class: {not_yet}");
        assert_eq!(found.last(), Some(&fact));
    }
    let event = format!("kind = \"focus\"\n{class}");
    assert_eq!(
        of("event-rules", &event, "event = \"refuse\""),
        [
            format!("rule \"a\": match.kind: UI Automation \"focus\" {not_yet}"),
            format!("rule \"a\": match.kind: MSAA \"focus\" {not_yet}"),
            format!("rule \"a\": action.event: `refuse` {not_yet}"),
            format!("rule \"a\": match.window-class: {not_yet}"),
        ]
    );
    let sleeps = |sleeps| refused(&format!("applications = [\"a\"]\nsleep-mode = {sleeps}"));
    assert_eq!(sleeps(true), [format!("sleep-mode: {not_yet}")]);
    assert_eq!(sleeps(false), [""; 0]);
}

/// A state of the design that the model lacks is refused by name, in a match and in
/// an action: no control has it.
#[test]
fn a_name_the_model_lacks_is_refused() {
    let is_planned = |name: &String| StateName::named(name).is_some_and(StateName::is_planned);
    let mut names = StateName::names().into_iter();
    let name = names.find(is_planned);
    let name = name.expect("when the model has every state, nothing is planned and this can go");
    let text = rule(
        &format!("states = \"{name}\""),
        &format!("add-states = \"{name}\""),
    );
    good(&text);
    let supported = Supported {
        planned_names: false,
        ..all()
    };
    let refusals = load(&text, Origin::BuiltIn, &supported).unwrap_err();
    let refusals: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    assert_eq!(
        refusals,
        ["action.add-states", "match.states"].map(|key| format!(
            "rule \"a\": {key}: `{name}` is not supported by this version of Verbatim yet"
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
        "action.clear: \"role\" is not a name it takes; there are name, value, description, position",
        "action.set.role: \"edit\" is not a role; did you mean \"editable-text\"?",
        "backend: \"java\" is not \"uia\" or \"msaa\"",
        "match.roll: is not a fact; did you mean \"role\"?",
        "match.states: \"ticked\" is not one of the names for `states`; did you mean \"linked\"?",
        "match.states: can hold several at once, so write `states.any-of = [...]` or `states.all-of = [...]`",
    ];
    assert_eq!(found, wanted);
}

/// The two refusals that no file has alone, each after the other mistake that
/// brings it.
#[test]
fn a_mistake_that_comes_with_another_is_reported_too() {
    let head = "applications = [\"notepad\"]";
    let part = rule("window-control-id = 1", "read-class-as = { after = \":\" }");
    assert_eq!(
        refusals(&part, Origin::BuiltIn),
        [
            "match.window-control-id: is not allowed: a rule taking a part of the class names only \
             `raw-window-class`",
            "match: must name `raw-window-class`, whose part it takes",
        ]
    );
    let of_event = file(head, "java", "property = \"name\"", "clear = \"name\"");
    assert_eq!(
        refusals(&of_event, Origin::BuiltIn),
        [
            "backend: \"java\" is not \"uia\" or \"msaa\"",
            "match.property: a control rule cannot use `property`, a fact of an event",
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
        // No fact is the real class of the parent.
        let text = text.replace("window-class", "parent-window-class");
        let warning = good(&text).warnings.first().unwrap().to_string();
        assert!(warning.ends_with(&format!("use \"{seen}\"")), "{warning}");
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

/// Every value of every good case is replaced in turn by one of a wrong type:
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
    let supported = all();
    let mut tried = 0_usize;
    for case in crate::cases::valid() {
        let Ok(table) = case.file.parse::<toml::Table>() else {
            continue;
        };
        for wrong in &wrongs {
            at_each_place(&Value::Table(table.clone()), wrong, &mut |changed| {
                tried += 1;
                let text = crate::supported::inline(&changed);
                if let Err(refusals) = load(&text, Origin::Installed, &supported) {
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
    assert!(tried > 9_000, "{tried}");
}

#[test]
fn a_text_test_names_every_way_a_text_can_match() {
    use verbatim_rule_types::{Matcher, ObjectFact, RuleFact, Text, TextTest};
    let module = good(&rule(
        "name = { prefix = [\"a\", \"b\"], has-word = \"c\" }",
        "clear = \"name\"",
    ));
    let when = &module.control_rules.first().unwrap().rule.when;
    let Matcher::Fact(RuleFact::Object(ObjectFact::Text(Text::Name, tests))) = when else {
        panic!("{when:?}")
    };
    let tests: Vec<&TextTest> = tests.iter().collect();
    assert_eq!(tests.len(), 2, "{tests:?}");
}

/// The match of a rule for MSAA with this one.
fn matched(written: &str) -> Module {
    let action = "clear = \"name\"";
    good(&file(
        "applications = [\"notepad\"]",
        "msaa",
        written,
        action,
    ))
}

#[test]
fn dots_and_braces_are_one_rule() {
    let braces = matched("role = \"pane\"\nparent = { role = \"list\", next = { name = \"a\" } }");
    let dots = matched("role = \"pane\"\nparent.next.name = \"a\"\nparent.role = \"list\"");
    assert_eq!(dots, braces);
    let another = matched("role = \"pane\"\nparent.role = \"list\"\nnext.name = \"a\"");
    assert_ne!(another, braces);
}

/// Lines on one path are said of one control, and an entry of a list looks
/// for its own.
#[test]
fn one_child_or_perhaps_two() {
    let lines = matched("role = \"list\"\nchild.role = \"list-item\"\nchild.states = \"focused\"");
    let grouped = "child.all-of = [{ role = \"list-item\" }, { states = \"focused\" }]";
    assert_eq!(matched(&format!("role = \"list\"\n{grouped}")), lines);
    let entries = "all-of = [{ child.role = \"list-item\" }, { child.states = \"focused\" }]";
    assert_ne!(matched(&format!("role = \"list\"\n{entries}")), lines);
}

/// A question that could not be answered counts as false, so its denial and
/// its `false` must be one rule.
#[test]
fn a_false_is_a_not() {
    for asked in [
        "is-window-content",
        "name.blank",
        "value.missing",
        "next.missing",
        "attributes.tag.missing",
        "parent-window-class.missing",
    ] {
        // In a list, since a table's names have an order of their own.
        let with = |test: &str| matched(&format!("all-of = [{{ role = \"pane\" }}, {{ {test} }}]"));
        let is_false = with(&format!("{asked} = false"));
        assert_eq!(is_false, with(&format!("not.{asked} = true")), "{asked}");
        assert_ne!(is_false, with(&format!("{asked} = true")), "{asked}");
    }
}

#[test]
fn an_action_keeps_the_path_it_names() {
    let text = rule(
        "role = \"pane\"",
        "set.name = { from = \"previous.value\" }",
    );
    let changes = good(&text).control_rules.remove(0).rule.changes;
    let steps = |path: &ControlPath| path.steps().map(Relative::name).collect::<Vec<_>>();
    let Some(TextChange::Set(TextSource::Of(of, Text::Value), None)) =
        changes.get().texts.get(&SpokenText::Name)
    else {
        panic!("{changes:?}")
    };
    assert_eq!(steps(of), ["previous"]);
    let text = rule(
        "kind = \"focus\"\nrole = \"pane\"\nancestor.role = \"menu\"",
        "redirect-focus = \"ancestor.first-child\"",
    );
    let EventAction::RedirectFocus(to, Backends::Both) =
        good(&text).event_rules.remove(0).rule.rule.action
    else {
        panic!("{text}")
    };
    assert_eq!(steps(&to), ["ancestor", "first-child"]);
}

/// A person mends every mistake of TOML after one load, not one a load.
#[test]
fn every_mistake_of_the_toml_is_reported() {
    let found = refusals(
        "applications = notepad\nsleep-mode = True\n",
        Origin::BuiltIn,
    );
    assert_eq!(
        found,
        [
            "line 1, column 16 is not valid TOML: `notepad` is not a value; a text must stand in \
             straight quotes, \"like this\"",
            "line 2, column 14 is not valid TOML: `True` must be written `true`",
        ]
    );
}
