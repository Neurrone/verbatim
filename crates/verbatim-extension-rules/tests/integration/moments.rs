//! When each rule is judged, and what it makes Verbatim read.

use std::collections::BTreeSet;

use verbatim_extension_rules::{Judged, Module, Moment, Origin, load};
use verbatim_model::Backend;
use verbatim_rule_types::{Event, FocusKind, MsaaKind, Rule, UiaKind};

use crate::cases::file;

/// The moments of a file's one rule, and what it reads at the first of them.
fn judged(
    backend: &str,
    matched: &str,
    action: &str,
    origin: Origin,
) -> (Vec<Moment>, Vec<String>) {
    let text = file("applications = [\"a\"]", backend, matched, action);
    let module = load(&text, origin, &crate::supported::all())
        .unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
    let rules = judgeable(&module);
    let (_, rule) = rules.first().unwrap();
    let moments = rule.moments(origin);
    let reads = rule.reads(*moments.first().unwrap());
    (moments, reads.iter().map(ToString::to_string).collect())
}

/// Every rule of a module, with its id.
fn judgeable(module: &Module) -> Vec<(&str, &dyn Judged)> {
    fn with_id<R: Judged>(rule: &Rule<R>) -> (&str, &dyn Judged) {
        (rule.id.as_str(), &rule.rule)
    }
    let windows = module.window_rules.iter().map(with_id);
    let events = module.event_rules.iter().map(with_id);
    let controls = module.control_rules.iter().map(with_id);
    windows.chain(events).chain(controls).collect()
}

const SHOW: Event = Event::Msaa(MsaaKind::Show);
const NOTIFICATION: Event = Event::Uia(UiaKind::Notification);
const SELECTION: Event = Event::Uia(UiaKind::Selection);
const UIA_FOCUS: Event = Event::Uia(UiaKind::Focus);

#[test]
fn a_refusal_is_judged_as_early_as_what_it_names_is_there() {
    let moment = |backend, matched, origin, reads: &[&str]| {
        let (moments, found) = judged(backend, matched, "event = \"refuse\"", origin);
        assert_eq!(found, reads, "{matched}");
        assert_eq!(moments.len(), 1);
        moments.first().copied().unwrap()
    };
    let cases: [(&str, &str, Moment, Moment, &[&str]); 9] = [
        // The listener judges only Verbatim's own rules.
        (
            "msaa",
            "kind = \"show\"\nwindow-class = \"x\"\nobject-id = 3",
            Moment::Early(SHOW),
            Moment::Arrived(SHOW),
            &[],
        ),
        (
            "uia",
            "kind = \"notification\"\nautomation-id = \"x\"",
            Moment::Early(NOTIFICATION),
            Moment::Arrived(NOTIFICATION),
            &[],
        ),
        // The listener has no version, name or activity.
        (
            "msaa",
            "kind = \"show\"\nwindows-build = 1",
            Moment::Arrived(SHOW),
            Moment::Arrived(SHOW),
            &[],
        ),
        (
            "uia",
            "kind = \"notification\"\nactivity = \"x\"",
            Moment::Arrived(NOTIFICATION),
            Moment::Arrived(NOTIFICATION),
            &[],
        ),
        (
            "uia",
            "kind = \"focus\"\nname = \"x\"",
            Moment::Arrived(UIA_FOCUS),
            Moment::Arrived(UIA_FOCUS),
            &[],
        ),
        // One fact more waits for a read.
        (
            "msaa",
            "kind = \"show\"\nrole = \"pane\"",
            Moment::Turn(SHOW),
            Moment::Turn(SHOW),
            &["role"],
        ),
        (
            "uia",
            "kind = \"notification\"\nstates = \"busy\"",
            Moment::Turn(NOTIFICATION),
            Moment::Turn(NOTIFICATION),
            &["states"],
        ),
        (
            "uia",
            "kind = \"selection\"\nstates = \"selected\"",
            Moment::Turn(SELECTION),
            Moment::Turn(SELECTION),
            &["states"],
        ),
        (
            "msaa",
            "kind = \"focus\"\nrole = \"pane\"",
            Moment::FocusRead(FocusKind::Focus),
            Moment::FocusRead(FocusKind::Focus),
            &[],
        ),
    ];
    for (backend, matched, built_in, installed, reads) in cases {
        assert_eq!(
            moment(backend, matched, Origin::BuiltIn, reads),
            built_in,
            "{matched}"
        );
        assert_eq!(
            moment(backend, matched, Origin::Installed, reads),
            installed,
            "{matched}"
        );
    }
}

#[test]
fn the_listener_judges_no_half_of_a_refusal() {
    let (moments, _) = judged(
        "both",
        "kind = \"foreground\"\nwindow-class = \"x\"\nis-window-content = true",
        "event = \"refuse\"",
        Origin::BuiltIn,
    );
    // Of the two, only MSAA's events bring it to the listener.
    assert_eq!(
        moments,
        [
            Moment::Arrived(Event::Uia(UiaKind::Foreground)),
            Moment::Arrived(Event::Msaa(MsaaKind::Foreground)),
        ]
    );
}

#[test]
fn every_other_action_has_its_one_moment() {
    let focus = "kind = \"focus\"\nwindow-class = \"x\"";
    let first = |backend, matched, action| {
        let (moments, _) = judged(backend, matched, action, Origin::BuiltIn);
        moments.first().copied().unwrap()
    };
    let msaa_focus = Event::Msaa(MsaaKind::Focus);
    assert_eq!(
        first("msaa", focus, "event = \"allow-any-source\""),
        Moment::Arrived(msaa_focus)
    );
    assert_eq!(
        first("msaa", focus, "event = \"silent\""),
        Moment::Turn(msaa_focus)
    );
    assert_eq!(
        first("uia", focus, "event = \"trust-focus\""),
        Moment::Arrived(UIA_FOCUS)
    );
    for action in [
        "event = \"trust-focus\"",
        "event = \"allow-repeat\"",
        "event = \"use-inner-window\"",
    ] {
        assert_eq!(
            first("msaa", focus, action),
            Moment::FocusRead(FocusKind::Focus)
        );
    }
    let to = "redirect-focus = \"parent\"";
    let identified = format!("{focus}\nrole = \"pane\"");
    assert_eq!(first("uia", &identified, to), Moment::Turn(UIA_FOCUS));
    let (moments, _) = judged(
        "both",
        "role = \"pane\"",
        "clear = \"name\"",
        Origin::BuiltIn,
    );
    assert_eq!(
        moments,
        [
            Moment::ControlRead(Backend::Uia),
            Moment::ControlRead(Backend::Msaa)
        ]
    );
}

#[test]
fn any_covers_the_kinds_of_version_1_0() {
    let (moments, _) = judged(
        "both",
        "kind = \"any\"\nwindow-class = \"x\"",
        "event = \"refuse\"",
        Origin::Installed,
    );
    // What version 1.0 sends: a kind added later is not among them.
    assert_eq!(moments.len(), 17 + 17);
}

#[test]
fn a_rule_says_what_it_reads() {
    let cases: &[(&str, &str, &str, &[&str])] = &[
        // Of the control itself.
        (
            "both",
            "role = \"pane\"\nstates = \"busy\"\nwindow-control-id = 1",
            "clear = \"name\"",
            &[],
        ),
        // A control of a dialog's text is read without these.
        (
            "both",
            "role = \"pane\"\nname = \"a\"\nvalue.blank = true\ndescription = \"b\"\n\
             presentation = \"layout\"",
            "clear = \"name\"",
            &["description", "name", "presentation", "value"],
        ),
        (
            "both",
            "role = \"pane\"\nnot = { child-count = 1 }",
            "clear = \"name\"",
            &["child-count"],
        ),
        (
            "uia",
            "role = \"pane\"\nsupports = { any-of = [\"text\", \"table\"] }",
            "clear = \"name\"",
            &["supports.table"],
        ),
        ("uia", "is-window-content = true", "clear = \"name\"", &[]),
        (
            "msaa",
            "is-window-content = true",
            "clear = \"name\"",
            &["is-window-content"],
        ),
        (
            "msaa",
            "role = \"pane\"\nattributes.tag = \"p\"\napplication-version.below = \"2\"",
            "clear = \"name\"",
            &["application-version", "attributes"],
        ),
        // Of others, each on the way too.
        (
            "both",
            "role = \"pane\"\nparent.parent.missing = true",
            "clear = \"name\"",
            &["parent", "parent.parent"],
        ),
        (
            "both",
            "role = \"pane\"\nnot.child.role = \"list\"",
            "clear = \"name\"",
            &["child", "child.role"],
        ),
        (
            "both",
            "role = \"pane\"\nparent.child-count = 1",
            "clear = \"name\"",
            &["parent", "parent.child-count"],
        ),
        (
            "both",
            "role = \"pane\"",
            "set.name = { from = \"previous.name\" }",
            &["previous", "previous.name"],
        ),
        (
            "uia",
            "role = \"list-item\"",
            "set.level = { from = \"parent.name\" }",
            &["parent", "parent.name"],
        ),
        // Where the focus goes.
        (
            "uia",
            "kind = \"focus\"\nrole = \"list-item\"\nancestor = { role = \"list\", supports = \"selection\" }",
            "redirect-focus = \"ancestor\"",
            &["ancestor.supports.selection", "ancestor as the focus"],
        ),
        (
            "both",
            "kind = \"focus\"\nrole = \"list\"",
            "redirect-focus = \"active-child\"",
            &["active-child", "active-child as the focus"],
        ),
        // The ancestors come with the focus, but what may have changed of one
        // that the last focus had too is asked again.
        (
            "msaa",
            "kind = \"focus\"\nrole = \"pane\"\n\
             ancestor = { role = \"list\", attributes.tag = \"p\" }",
            "event = \"silent\"",
            &[],
        ),
        (
            "both",
            "kind = \"focus\"\nrole = \"pane\"\nancestor = { name = \"a\", states = \"busy\", \
             parent.role = \"list\" }",
            "event = \"silent\"",
            &[
                "ancestor.name",
                "ancestor.states",
                "ancestor.parent",
                "ancestor.parent.role",
            ],
        ),
        // At the turn of a change: the property alone, by what the focus's
        // ancestry kept.
        (
            "msaa",
            "kind = \"name-change\"\nname = \"a\"\nrole = \"pane\"\nattributes.tag = \"p\"",
            "event = \"refuse\"",
            &[],
        ),
        (
            "both",
            "kind = \"state-change\"\nstates = \"busy\"\ndescription = \"a\"",
            "event = \"refuse\"",
            &["description"],
        ),
        (
            "both",
            "kind = \"description-change\"\nstates = \"busy\"\ndescription = \"a\"",
            "event = \"refuse\"",
            &["states"],
        ),
        // An edit field's value is not read as it changes.
        (
            "msaa",
            "kind = \"value-change\"\nstates = \"busy\"\nname = \"a\"\nvalue = \"b\"",
            "event = \"refuse\"",
            &["name", "states", "value"],
        ),
        // At the turn of any other event: what it carries.
        (
            "msaa",
            "kind = \"selection\"\nwindow-class = \"x\"\nobject-id = 3\nattributes.tag = \"p\"",
            "event = \"refuse\"",
            &["attributes"],
        ),
        (
            "uia",
            "kind = \"selection\"\nrole = \"list-item\"\nname = \"a\"\nstates = \"busy\"\n\
             value = \"b\"\nsupports = { all-of = [\"text\", \"value\"] }",
            "event = \"refuse\"",
            &["states", "supports.value", "value"],
        ),
        (
            "uia",
            "kind = \"item-status-change\"\ncontrol-type = \"Text\"\ndescription = \"a\"",
            "event = \"refuse\"",
            &["description"],
        ),
        // Before a focus is accepted.
        (
            "msaa",
            "kind = \"focus\"\nrole = \"pane\"\nstates = \"focused\"\nis-current-focus = true\n\
             attributes.tag = \"p\"\nfocus-inside = true\nwindow-focused = true",
            "event = \"refuse\"",
            &["attributes", "focus-inside", "window-focused"],
        ),
        (
            "msaa",
            "kind = \"focus\"\nwindow-class = \"x\"\n\
             current-focus = { role = \"menu\", states = \"focused\", attributes.tag = \"p\" }",
            "event = \"refuse\"",
            &["current-focus.states"],
        ),
        // Of the committed focus Core keeps its own window's class alone.
        (
            "msaa",
            "kind = \"focus\"\ncurrent-focus = { window-class = \"a\", \
             parent-window-class = \"b\", top-level-window-class = \"c\", \
             window-control-id = 1 }",
            "event = \"refuse\"",
            &[
                "current-focus.parent-window-class",
                "current-focus.top-level-window-class",
                "current-focus.window-control-id",
            ],
        ),
        (
            "uia",
            "kind = \"focus\"\ncurrent-focus = { uia-class-name = \"a\", framework = \"b\", \
             supports = \"text\", control-type = \"Text\" }",
            "event = \"silent\"",
            &["current-focus.control-type"],
        ),
        (
            "uia",
            "kind = \"focus\"\nname = \"x\"\napplication-version.below = \"2\"",
            "event = \"refuse\"",
            &["application-version"],
        ),
        (
            "msaa",
            "kind = \"focus\"\nstates = \"focused\"",
            "event = \"use-inner-window\"",
            &["the inner window as the focus"],
        ),
        // The accepted focus has been read whole.
        (
            "msaa",
            "kind = \"focus\"\nattributes.tag = \"p\"\nname = \"a\"\nvalue = \"b\"\n\
             description = \"c\"\npresentation = \"content\"\nstates = \"busy\"",
            "event = \"silent\"",
            &[],
        ),
        (
            "both",
            "window-class = \"x\"\napplication-version.below = \"2\"",
            "read-with = \"uia\"",
            &["application-version"],
        ),
    ];
    let mut wrong = Vec::new();
    for (backend, matched, action, reads) in cases {
        let (_, found) = judged(backend, matched, action, Origin::BuiltIn);
        let found: BTreeSet<&str> = found.iter().map(String::as_str).collect();
        if found != reads.iter().copied().collect() {
            wrong.push(format!(
                "{matched}\n{action}\nreads {found:?}, not {reads:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Against "What it costs" in the design, and the corrections to try first.
#[test]
fn the_ported_rules_read_what_the_design_says() {
    let expected: &[(&str, &[&str])] = &[
        ("qt-container-is-trusted", &["active-child"]),
        ("acrobat-document-before-its-field", &["focus-inside"]),
        ("acrobat-link-text-focus", &["ancestor", "ancestor.states"]),
        (
            "results-not-really-focused",
            &["ancestor", "ancestor.states", "ancestor.window-class"],
        ),
        ("page-turn-focus-is-bogus", &["current-focus.states"]),
        ("menus-that-only-appear", &["attributes"]),
        ("list-focus-every-second", &["current-focus.states"]),
        ("sdm-focus-elsewhere", &["window-focused"]),
        ("office-dialog-field", &["the inner window as the focus"]),
        (
            "qt-container-focus",
            &["active-child", "active-child as the focus"],
        ),
        ("object-tree-level", &["application-version", "value"]),
        ("rich-edit-uses-uia", &["application-version"]),
        ("web-block-quote", &["attributes"]),
        ("acrobat-field-value-change", &["states"]),
        (
            "empty-menu-item-is-its-menu",
            &["previous", "ancestor as the focus"],
        ),
        // Judged in the listener, or by what the event carries.
        ("terminal-notifications", &[]),
        ("list-view-unfocused-state-change", &[]),
        ("desktop-background-is-silent", &[]),
    ];
    let ported = crate::files::ported().0;
    let rules: Vec<_> = ported
        .iter()
        .flat_map(|(_, module)| judgeable(module))
        .collect();
    for (id, reads) in expected {
        let mut judged = rules.iter().filter(|(of, _)| of == id).peekable();
        assert!(judged.peek().is_some(), "{id}");
        for (_, rule) in judged {
            for moment in rule.moments(Origin::BuiltIn) {
                let found = rule.reads(moment);
                let found: BTreeSet<String> = found.iter().map(ToString::to_string).collect();
                let reads = reads.iter().map(|read| (*read).to_owned()).collect();
                assert_eq!(found, reads, "{id} {moment}");
            }
        }
    }
}
