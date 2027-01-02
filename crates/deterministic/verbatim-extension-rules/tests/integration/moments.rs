//! When each rule is judged.

use verbatim_extension_rules::{Fact, Judged, Module, Moment, Used, load};
use verbatim_model::Backend;
use verbatim_rule_types::{Event, FocusKind, MsaaKind, Origin, Rule, UiaKind};

use crate::cases::file;

/// The moments of a file's one rule.
fn judged(backend: &str, matched: &str, action: &str, origin: Origin) -> Vec<Moment> {
    let text = file("applications = [\"a\"]", backend, matched, action);
    let module = load(&text, origin, &crate::supported::all())
        .unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
    let rules = judgeable(&module);
    let (_, rule) = rules.first().unwrap();
    rule.moments()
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
    let moment = |backend, matched, origin| {
        let moments = judged(backend, matched, "event = \"refuse\"", origin);
        assert_eq!(moments.len(), 1);
        moments.first().copied().unwrap()
    };
    let cases: [(&str, &str, Moment, Moment); 9] = [
        // The listener judges only Verbatim's own rules.
        (
            "msaa",
            "kind = \"show\"\nwindow-class = \"x\"\nobject-id = 3",
            Moment::Early(SHOW),
            Moment::Arrived(SHOW),
        ),
        (
            "uia",
            "kind = \"notification\"\nautomation-id = \"x\"",
            Moment::Early(NOTIFICATION),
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
fn the_listener_judges_no_half_of_a_refusal() {
    let moments = judged(
        "both",
        "kind = \"focus\"\nwindow-class = \"x\"\nis-window-content = true",
        "event = \"refuse\"",
        Origin::BuiltIn,
    );
    // Of the two, only MSAA's events bring it to the listener.
    assert_eq!(
        moments,
        [
            Moment::Arrived(UIA_FOCUS),
            Moment::Arrived(Event::Msaa(MsaaKind::Focus)),
        ]
    );
}

#[test]
fn every_other_action_has_its_one_moment() {
    let focus = "kind = \"focus\"\nwindow-class = \"x\"";
    let first = |backend, matched, action| {
        let moments = judged(backend, matched, action, Origin::BuiltIn);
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
    let moments = judged(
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

/// A fact of the event alone is told by the events that bring it, and by no other, of
/// the other interface or of its own.
#[test]
fn a_fact_of_an_event_is_told_by_the_events_that_bring_it() {
    let change = Event::Uia(UiaKind::NameChange);
    let events = [SHOW, NOTIFICATION, SELECTION, change];
    for (name, bring) in [
        ("object-id", [SHOW].as_slice()),
        ("child-id", &[SHOW]),
        ("property", &[change]),
        ("activity", &[NOTIFICATION]),
    ] {
        let fact = Fact::all().find(|fact| fact.name() == name).unwrap();
        let tells = |event: &Event| Moment::Turn(*event).always_tells(Used::Fact(fact));
        let told: Vec<_> = events.into_iter().filter(tells).collect();
        assert_eq!(told, bring, "{name}");
    }
}

#[test]
fn any_covers_the_kinds_of_version_1_0() {
    let moments = judged(
        "both",
        "kind = \"any\"\nwindow-class = \"x\"",
        "event = \"refuse\"",
        Origin::Installed,
    );
    // What version 1.0 sends: a kind added later is not among them.
    assert_eq!(moments.len(), 16 + 17);
}

/// A refusal is the listener's, and so costs Core nothing, where this Verbatim's
/// listener has all it names, and Core's where only Core has. Who judges it is what
/// Core then holds. With UI Automation alone "any" has no foreground, which only
/// Core could judge there.
#[test]
fn a_refusal_is_cores_only_where_the_listener_lacks_what_it_names() {
    let mut supported = crate::supported::all();
    for (moment, judges) in &mut supported.judged {
        if let Moment::Early(Event::Msaa(_)) = moment {
            judges.facts.remove(&Fact::WindowClass);
            judges.programs = false;
        }
    }
    let (any, one) = ("applications = \"any\"", "applications = [\"a\"]");
    let raw = "kind = \"show\"\nraw-window-class = \"x\"";
    let seen = "kind = \"show\"\nwindow-class = \"x\"";
    let every = "kind = \"any\"\nwindow-class = \"x\"";
    for (head, backend, matched, is_cores) in [
        (any, "msaa", raw, false),
        (any, "msaa", seen, true),
        (one, "msaa", raw, true),
        (any, "uia", every, false),
        (one, "uia", every, false),
        (any, "both", every, true),
    ] {
        let text = file(head, backend, matched, "event = \"refuse\"");
        let module = load(&text, Origin::BuiltIn, &supported)
            .unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
        let rule = &module.event_rules.first().unwrap().rule;
        let is_early = |moment: &Moment| matches!(moment, Moment::Early(_));
        assert_eq!(rule.early().is_none(), is_cores, "{text}");
        assert_eq!(rule.moments().iter().any(is_early), !is_cores, "{text}");
        let (held, _) = module.held();
        let parted = (held.refusals.len(), held.event_rules.len());
        assert_eq!(parted, if is_cores { (0, 1) } else { (1, 0) }, "{text}");
    }
}
