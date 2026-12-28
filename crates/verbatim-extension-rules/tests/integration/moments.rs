//! When each rule is judged, and what it makes Verbatim read.

use crate::cases::file;
use verbatim_extension_rules::{Judged as _, Moment, Origin, Read, load};
use verbatim_model::Backend;
use verbatim_rule_types::{Event, FocusKind, MsaaKind, OneStep, Pattern, Relative, UiaKind};

/// The moments and reads of a file's one rule, on an event or a control.
fn judged(backend: &str, matched: &str, action: &str, origin: Origin) -> (Vec<Moment>, Vec<Read>) {
    let text = file("applications = [\"a\"]", backend, matched, action);
    let module = load(&text, origin, &crate::supported::all())
        .unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
    let (moments, reads) = if let Some(event) = module.event_rules.first() {
        (event.rule.moments(origin), event.rule.reads())
    } else {
        let control = module.control_rules.first().unwrap();
        (control.rule.moments(origin), control.rule.reads())
    };
    (moments, reads.into_iter().collect())
}

const SHOW: Event = Event::Msaa(MsaaKind::Show);
const NOTIFICATION: Event = Event::Uia(UiaKind::Notification);
const SELECTION: Event = Event::Uia(UiaKind::Selection);
const UIA_FOCUS: Event = Event::Uia(UiaKind::Focus);

#[test]
fn a_refusal_is_judged_as_early_as_what_it_names_is_there() {
    let moment = |backend, matched, origin| {
        let (moments, reads) = judged(backend, matched, "event = \"refuse\"", origin);
        assert_eq!(reads, []);
        assert_eq!(moments.len(), 1);
        moments.first().copied().unwrap()
    };
    let cases = [
        // The listener judges only Verbatim's own rules.
        (
            "msaa",
            "kind = \"show\"\nwindow-class = \"x\"\nobject-id = 3",
            Moment::Heard(SHOW),
            Moment::Arrived(SHOW),
        ),
        (
            "uia",
            "kind = \"notification\"\nautomation-id = \"x\"",
            Moment::Heard(NOTIFICATION),
            Moment::Arrived(NOTIFICATION),
        ),
        // The listener has no version, name or activity.
        (
            "msaa",
            "kind = \"show\"\nwindows-build = 1",
            Moment::Arrived(SHOW),
            Moment::Arrived(SHOW),
        ),
        (
            "uia",
            "kind = \"notification\"\nactivity = \"x\"",
            Moment::Arrived(NOTIFICATION),
            Moment::Arrived(NOTIFICATION),
        ),
        (
            "uia",
            "kind = \"focus\"\nname = \"x\"",
            Moment::Arrived(UIA_FOCUS),
            Moment::Arrived(UIA_FOCUS),
        ),
        // One fact more waits for a read.
        (
            "msaa",
            "kind = \"show\"\nrole = \"pane\"",
            Moment::Turn(SHOW),
            Moment::Turn(SHOW),
        ),
        (
            "uia",
            "kind = \"notification\"\nstates = \"busy\"",
            Moment::Turn(NOTIFICATION),
            Moment::Turn(NOTIFICATION),
        ),
        (
            "uia",
            "kind = \"selection\"\nstates = \"selected\"",
            Moment::Turn(SELECTION),
            Moment::Turn(SELECTION),
        ),
        (
            "msaa",
            "kind = \"focus\"\nrole = \"pane\"",
            Moment::FocusRead(FocusKind::Focus),
            Moment::FocusRead(FocusKind::Focus),
        ),
    ];
    for (backend, matched, built_in, installed) in cases {
        assert_eq!(
            moment(backend, matched, Origin::BuiltIn),
            built_in,
            "{matched}"
        );
        assert_eq!(
            moment(backend, matched, Origin::Installed),
            installed,
            "{matched}"
        );
    }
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
    assert_eq!(first("uia", focus, to), Moment::Turn(UIA_FOCUS));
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
fn a_rule_says_what_it_reads_on_demand() {
    let parent = Read::Relative(Relative::One(OneStep::Parent));
    let previous = Read::Relative(Relative::One(OneStep::Previous));
    let cases = [
        (
            "both",
            "role = \"pane\"\nvalue.blank = true",
            "clear = \"name\"",
            vec![],
        ),
        (
            "both",
            "role = \"pane\"\nparent.parent.missing = true",
            "clear = \"name\"",
            vec![parent],
        ),
        (
            "both",
            "role = \"pane\"\nnot.child.role = \"list\"",
            "clear = \"name\"",
            vec![Read::Relative(Relative::Child)],
        ),
        (
            "both",
            "role = \"pane\"",
            "set.name = { from = \"previous.name\" }",
            vec![previous],
        ),
        (
            "both",
            "role = \"pane\"\nnot = { child-count = 1 }",
            "clear = \"name\"",
            vec![Read::ChildCount],
        ),
        (
            "both",
            "role = \"pane\"\nparent.child-count = 1",
            "clear = \"name\"",
            vec![parent, Read::ChildCount],
        ),
        (
            "uia",
            "role = \"pane\"\nsupports = { any-of = [\"text\", \"table\"] }",
            "clear = \"name\"",
            vec![Read::Pattern(Pattern::Table)],
        ),
        (
            "uia",
            "role = \"list-item\"",
            "set.level = { from = \"parent.name\" }",
            vec![parent],
        ),
        (
            "uia",
            "kind = \"focus\"\nrole = \"list-item\"\nancestor = { role = \"list\", supports = \"selection\" }",
            "redirect-focus = \"ancestor\"",
            vec![
                Read::Relative(Relative::Ancestor),
                Read::Pattern(Pattern::Selection),
            ],
        ),
        (
            "msaa",
            "kind = \"focus\"\nrole = \"pane\"\nfocus-inside = true",
            "event = \"refuse\"",
            vec![Read::FocusInside],
        ),
    ];
    for (backend, matched, action, reads) in cases {
        assert_eq!(
            judged(backend, matched, action, Origin::BuiltIn).1,
            reads,
            "{matched}"
        );
    }
}
