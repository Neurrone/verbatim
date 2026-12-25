//! When each rule is judged, and what it makes Verbatim read.

#![allow(clippy::panic, clippy::unwrap_used, clippy::wildcard_enum_match_arm)]

mod supported;

use verbatim_extension_rules::{
    Event, FocusKind, Moment, MsaaKind, OneStep, Origin, Pattern, Read, Relative, UiaKind, load,
};
use verbatim_model::Backend;

/// The moments and reads of a file's one rule.
fn judged(backend: &str, matched: &str, action: &str, origin: Origin) -> (Vec<Moment>, Vec<Read>) {
    let backend = match backend {
        "" => String::new(),
        name => format!("backend = \"{name}\""),
    };
    let text = format!(
        "applications = [\"a\"]\n[[rules]]\nid = \"a\"\n{backend}\naction = {action}\n\
         [rules.match]\n{matched}\n"
    );
    let module = load(&text, origin, &supported::all())
        .unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
    let rule = module.rules.first().unwrap();
    (rule.moments(origin), rule.reads().into_iter().collect())
}

const SHOW: Event = Event::Msaa(MsaaKind::Show);
const NOTIFICATION: Event = Event::Uia(UiaKind::Notification);
const SELECTION: Event = Event::Uia(UiaKind::Selection);
const UIA_FOCUS: Event = Event::Uia(UiaKind::Focus);

#[test]
fn a_refusal_is_judged_as_early_as_what_it_names_is_there() {
    let moment = |backend, matched, origin| {
        let (moments, reads) = judged(backend, matched, "\"refuse\"", origin);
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
            "kind = \"show\"\nwindows-version = 1",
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
        first("msaa", focus, "\"accept\""),
        Moment::Arrived(msaa_focus)
    );
    assert_eq!(first("msaa", focus, "\"silent\""), Moment::Turn(msaa_focus));
    assert_eq!(
        first("uia", focus, "\"trust-focus\""),
        Moment::Arrived(UIA_FOCUS)
    );
    for action in [
        "\"trust-focus\"",
        "\"allow-repeat\"",
        "\"use-inner-window\"",
    ] {
        assert_eq!(
            first("msaa", focus, action),
            Moment::FocusRead(FocusKind::Focus)
        );
    }
    assert_eq!(
        first("", "window-class = \"x\"", "{ read-with = \"uia\" }"),
        Moment::BackendChosen
    );
    let (moments, _) = judged(
        "",
        "role = \"pane\"",
        "{ clear = \"name\" }",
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
fn any_covers_every_kind_each_backend_sends() {
    let (moments, _) = judged(
        "",
        "kind = \"any\"\nwindow-class = \"x\"",
        "\"refuse\"",
        Origin::Installed,
    );
    assert_eq!(moments.len(), UiaKind::ALL.len() + MsaaKind::ALL.len());
}

#[test]
fn a_rule_says_what_it_reads_on_demand() {
    let parent = Read::Relative(Relative::One(OneStep::Parent));
    let previous = Read::Relative(Relative::One(OneStep::Previous));
    let cases = [
        (
            "",
            "role = \"pane\"\nvalue.blank = true",
            "{ clear = \"name\" }",
            vec![],
        ),
        (
            "",
            "role = \"pane\"\nparent.parent.missing = true",
            "{ clear = \"name\" }",
            vec![parent],
        ),
        (
            "",
            "role = \"pane\"\nnot.child.role = \"list\"",
            "{ clear = \"name\" }",
            vec![Read::Relative(Relative::Child)],
        ),
        (
            "",
            "role = \"pane\"",
            "{ set.name = { from = \"previous.name\" } }",
            vec![previous],
        ),
        (
            "",
            "role = \"pane\"\nnot = { child-count = 1 }",
            "{ clear = \"name\" }",
            vec![Read::ChildCount],
        ),
        (
            "",
            "role = \"pane\"\nparent.child-count = 1",
            "{ clear = \"name\" }",
            vec![parent, Read::ChildCount],
        ),
        (
            "uia",
            "role = \"pane\"\nsupports = { any-of = [\"text\", \"table\"] }",
            "{ clear = \"name\" }",
            vec![Read::Pattern(Pattern::Table)],
        ),
        (
            "uia",
            "role = \"list-item\"",
            "{ redirect-focus = \"active-child\", set.level = { from = \"parent.name\" } }",
            vec![parent],
        ),
        (
            "uia",
            "role = \"list-item\"\nancestor = { role = \"list\", supports = \"selection\" }",
            "{ redirect-focus = \"ancestor\" }",
            vec![
                Read::Relative(Relative::Ancestor),
                Read::Pattern(Pattern::Selection),
            ],
        ),
        (
            "msaa",
            "kind = \"focus\"\nrole = \"pane\"\nfocus-inside = true",
            "\"refuse\"",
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
