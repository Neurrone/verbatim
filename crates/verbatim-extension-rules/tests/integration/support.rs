//! What a Verbatim cannot act on at the moment a rule is judged is refused by
//! its name.

use std::collections::BTreeSet;

use verbatim_extension_rules::{
    Action, ControlKey, EventWord, Fact, Judged as _, Moment, OnEvent, Supported, WindowKey, load,
};
use verbatim_model::Backend;
use verbatim_rule_types::{
    Event, FocusKind, FurtherName, MsaaKind, NumberTest, OneOrMore, OneStep, OrMissing, Origin,
    Pattern, Relative, UiaKind, VersionTest, window_facts,
};

use crate::cases::file;
use crate::supported::all;

/// Everything that the judging of a rule may have to be able to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thing {
    Action(Action),
    Fact(Fact),
    Pattern(Pattern),
    Relative(Relative),
    CurrentFocus,
}

/// Every one: what the format gains is here by its own list, and does not
/// compile until [`sample`] says how a rule uses it.
fn things() -> Vec<Thing> {
    let facts = Fact::all().filter(|fact| {
        // Its own part of what is supported, the events.
        *fact != Fact::Kind
    });
    let whole = all();
    let relatives = whole.judged[&Moment::BackendChosen].relatives.clone();
    Action::all()
        .map(Thing::Action)
        .chain(facts.map(Thing::Fact))
        .chain(Pattern::ALL.iter().copied().map(Thing::Pattern))
        .chain(relatives.into_iter().map(Thing::Relative))
        .chain([Thing::CurrentFocus])
        .collect()
}

/// A line of a rule that uses it: of its action, or of its match.
enum Line {
    Action(&'static str),
    Match(String),
}

fn action(action: Action) -> &'static str {
    match action {
        Action::Window(WindowKey::ReadWith) => "read-with = \"uia\"",
        Action::Window(WindowKey::ReadClassAs) => "read-class-as = \"b\"",
        Action::Event(OnEvent::RedirectFocus) => "redirect-focus = \"parent\"",
        Action::Event(OnEvent::Word(word)) => match word {
            EventWord::Refuse => "event = \"refuse\"",
            EventWord::Silent => "event = \"silent\"",
            EventWord::SilentInSpeech => "event = \"silent-in-speech\"",
            EventWord::AllowAnySource => "event = \"allow-any-source\"",
            EventWord::TrustFocus => "event = \"trust-focus\"",
            EventWord::AllowRepeat => "event = \"allow-repeat\"",
            EventWord::UseInnerWindow => "event = \"use-inner-window\"",
        },
        Action::Control(key) => match key {
            ControlKey::Set => "set.name = \"b\"",
            ControlKey::Transform => "transform.name = \"strip-ampersand\"",
            ControlKey::Clear => "clear = \"name\"",
            ControlKey::AddStates => "add-states = \"checked\"",
            ControlKey::RemoveStates => "remove-states = \"checked\"",
            ControlKey::AddBehaviours => "add-behaviours = \"dialog\"",
            ControlKey::RemoveBehaviours => "remove-behaviours = \"dialog\"",
        },
    }
}

/// A value that a test of this type is written with.
trait Sample {
    const SAMPLE: &str;
}

impl Sample for OneOrMore<NumberTest> {
    const SAMPLE: &str = "3";
}

impl Sample for OrMissing<VersionTest> {
    const SAMPLE: &str = "{ at-least = \"1.0\" }";
}

macro_rules! samples {
    ($($group:ident { $(
        $(#[$doc:meta])+
        $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
    )+ })+) => {
        /// The value of a fact of a window beside its classes, by the type of its
        /// test, so that a new fact of a type above adds nothing here.
        const fn further(name: FurtherName) -> &'static str {
            match name {
                $($(FurtherName::$fact => <$test as Sample>::SAMPLE,)+)+
            }
        }
    };
}

window_facts! { samples! {} }

fn sample(thing: Thing) -> Line {
    Line::Match(match thing {
        Thing::Action(does) => return Line::Action(action(does)),
        Thing::Fact(fact) => {
            let value = match fact {
                Fact::Kind => panic!("it is not a thing"),
                Fact::Role => "\"button\"",
                Fact::ControlType => "\"Button\"",
                Fact::States => "\"checked\"",
                Fact::Presentation => "\"content\"",
                Fact::Property => "\"name\"",
                Fact::Further(name) => further(name),
                Fact::ObjectId | Fact::ChildId | Fact::ChildCount => "3",
                Fact::Supports => "\"text\"",
                Fact::Attributes => "{ tag = \"a\" }",
                Fact::IsWindowContent
                | Fact::IsCurrentFocus
                | Fact::InCurrentFocusWindow
                | Fact::FocusInside
                | Fact::WindowFocused => "true",
                Fact::WindowClass
                | Fact::RawWindowClass
                | Fact::UnwrappedWindowClass
                | Fact::TopLevelWindowClass
                | Fact::ParentWindowClass
                | Fact::Name
                | Fact::Value
                | Fact::Description
                | Fact::AutomationId
                | Fact::UiaClassName
                | Fact::Framework
                | Fact::ProviderDescription
                | Fact::Activity => "\"c\"",
            };
            format!("{} = {value}", fact.name())
        }
        Thing::Pattern(pattern) => format!("supports = \"{}\"", pattern.name()),
        Thing::Relative(relative) => format!("{}.role = \"button\"", relative.name()),
        Thing::CurrentFocus => "current-focus.role = \"button\"".to_owned(),
    })
}

fn without(supported: &Supported, moment: Moment, thing: Thing) -> Supported {
    let mut supported = supported.clone();
    let judges = supported.judged.get_mut(&moment).unwrap();
    let was_there = match thing {
        Thing::Action(action) => judges.actions.remove(&action),
        Thing::Fact(fact) => judges.facts.remove(&fact),
        Thing::Pattern(pattern) => judges.patterns.remove(&pattern),
        Thing::Relative(relative) => judges.relatives.remove(&relative),
        Thing::CurrentFocus => std::mem::take(&mut judges.current_focus),
    };
    assert!(was_there, "{moment:?}: {thing:?}");
    supported
}

/// Where every moment but these judges nothing.
fn only(mut supported: Supported, kept: &[Moment]) -> Supported {
    supported.judged.retain(|moment, _| kept.contains(moment));
    supported
}

/// The actions whose rules are judged at the moment, with the backend and the
/// kind such a rule names.
fn rules_at(moment: Moment) -> (Vec<Action>, &'static str, String) {
    let word = |backend| match backend {
        Backend::Uia => "uia",
        Backend::Msaa => "msaa",
    };
    let of_event = |event: Event| {
        let is_on_event = |action: &Action| matches!(action, Action::Event(_));
        let kind = format!("kind = \"{}\"\n", event.name());
        let actions = Action::all().filter(is_on_event).collect();
        (actions, word(event.backend()), kind)
    };
    let of_kind = |is_it: fn(&Action) -> bool| Action::all().filter(is_it).collect();
    match moment {
        Moment::BackendChosen => {
            let actions = of_kind(|action| matches!(action, Action::Window(_)));
            (actions, "both", String::new())
        }
        Moment::ControlRead(backend) => {
            let actions = of_kind(|action| matches!(action, Action::Control(_)));
            (actions, word(backend), String::new())
        }
        Moment::Early(event) | Moment::Arrived(event) | Moment::Turn(event) => of_event(event),
        Moment::FocusRead(kind) => of_event(Event::Msaa(match kind {
            FocusKind::Focus => MsaaKind::Focus,
            FocusKind::Foreground => MsaaKind::Foreground,
            FocusKind::MenuStart => MsaaKind::MenuStart,
        })),
    }
}

/// The first rule that uses the thing and is judged at the moment alone.
fn rule_with(thing: Thing, moment: Moment, supported: &Supported) -> Option<String> {
    let (actions, backend, kind) = rules_at(moment);
    let (actions, matched) = match (sample(thing), thing) {
        (Line::Action(line), Thing::Action(does)) if actions.contains(&does) => {
            (vec![line], String::new())
        }
        (Line::Action(_), _) => return None,
        (Line::Match(line), _) => (actions.into_iter().map(action).collect(), line),
    };
    // Some actions and facts need another that says which controls they are of.
    let known = [
        "",
        "raw-window-class = \"a\"\n",
        "automation-id = \"a\"\n",
        "role = \"list\"\n",
    ];
    let texts = actions.iter().flat_map(|does| {
        known.map(|known| {
            let matched = format!("{kind}{known}{matched}");
            file("applications = [\"a\"]", backend, &matched, does)
        })
    });
    let is_judged_there = |text: &String| {
        load(text, Origin::BuiltIn, supported).is_ok_and(|module| {
            let mut events = module.event_rules.iter();
            events.all(|rule| rule.rule.moments(Origin::BuiltIn) == [moment])
        })
    };
    texts.into_iter().find(is_judged_there)
}

/// Every thing the format has, at every moment at which some rule may use it:
/// such a rule loads, and where that moment alone lacks the thing, the rule is
/// refused by its name and the moment's, though another moment has it.
#[test]
fn a_rule_is_refused_by_the_name_of_what_its_moment_lacks() {
    let mut unused: BTreeSet<Thing> = things().into_iter().collect();
    // Of the events, those that differ in what a rule may name.
    let events = [
        Event::Msaa(MsaaKind::Focus),
        Event::Msaa(MsaaKind::Show),
        Event::Uia(UiaKind::Focus),
        Event::Uia(UiaKind::Notification),
        Event::Uia(UiaKind::ItemStatusChange),
        Event::Uia(UiaKind::NameChange),
    ];
    let is_tried = |moment: &Moment| match moment {
        Moment::Early(event) | Moment::Arrived(event) | Moment::Turn(event) => {
            events.contains(event)
        }
        Moment::BackendChosen | Moment::FocusRead(_) | Moment::ControlRead(_) => true,
    };
    for moment in all().judged.into_keys().filter(is_tried) {
        let kept = only(all(), &[moment, moment_beside(moment)]);
        for thing in things() {
            let Some(text) = rule_with(thing, moment, &kept) else {
                continue;
            };
            let refusals = load(&text, Origin::BuiltIn, &without(&kept, moment, thing));
            let refusals = refusals.expect_err(&format!("{moment:?}, {thing:?}: {text}"));
            let said: Vec<String> = refusals.iter().map(ToString::to_string).collect();
            let name = name(thing);
            let end = format!("is not supported by this version of Verbatim yet {moment}");
            let is_named = |said: &String| said.contains(name) && said.ends_with(&end);
            assert!(
                !said.is_empty() && said.iter().all(is_named),
                "{moment:?}, {thing:?}: {said:#?}\n{text}"
            );
            unused.remove(&thing);
        }
    }
    assert_eq!(unused, BTreeSet::new());
}

/// Another moment, which has every thing.
fn moment_beside(moment: Moment) -> Moment {
    if moment == Moment::BackendChosen {
        Moment::ControlRead(Backend::Uia)
    } else {
        Moment::BackendChosen
    }
}

/// The word of the format.
const fn name(thing: Thing) -> &'static str {
    match thing {
        Thing::Action(Action::Window(key)) => key.name(),
        Thing::Action(Action::Event(OnEvent::Word(word))) => word.name(),
        Thing::Action(Action::Event(OnEvent::RedirectFocus)) => "redirect-focus",
        Thing::Action(Action::Control(key)) => key.name(),
        Thing::Fact(fact) => fact.name(),
        Thing::Pattern(pattern) => pattern.name(),
        Thing::Relative(relative) => relative.name(),
        Thing::CurrentFocus => "current-focus",
    }
}

/// `kind = "any"` covers the kinds that come: of none, it is refused, and of
/// one whose moment judges nothing, by that moment.
#[test]
fn a_rule_on_any_kind_needs_what_each_kind_that_comes_needs() {
    let text = file(
        "applications = [\"a\"]",
        "msaa",
        "kind = \"any\"\nwindow-class = \"a\"",
        "event = \"refuse\"",
    );
    let refused = |events: &[Event], judged: &[Event]| {
        let mut supported = all();
        supported.events = events.iter().copied().collect();
        supported
            .judged
            .retain(|moment, _| matches!(moment, Moment::Early(event) if judged.contains(event)));
        let refusals = load(&text, Origin::BuiltIn, &supported);
        let refusals = refusals.err().unwrap_or_default().into_iter();
        refusals.map(|each| each.to_string()).collect::<Vec<_>>()
    };
    let show = Event::Msaa(MsaaKind::Show);
    let alert = Event::Msaa(MsaaKind::Alert);
    let not_yet = "is not supported by this version of Verbatim yet";
    assert_eq!(refused(&[show], &[show]), [""; 0]);
    let of_uia = Event::sent_by(Backend::Uia);
    assert_eq!(
        refused(&of_uia, &[show]),
        [format!("rule \"a\": match.kind: \"any\" {not_yet}")]
    );
    let moment = "before Core is told of an MSAA \"alert\" event";
    assert_eq!(
        refused(&[show, alert], &[show]),
        [
            format!("rule \"a\": action.event: `refuse` {not_yet} {moment}"),
            format!("rule \"a\": match.window-class: {not_yet} {moment}"),
        ]
    );
}

/// What an action goes to and copies needs the same as what a match names.
#[test]
fn an_actions_own_path_is_refused_too() {
    let moment = Moment::ControlRead(Backend::Uia);
    let text = file(
        "applications = [\"a\"]",
        "uia",
        "role = \"button\"",
        "set.name = { from = \"previous.name\" }",
    );
    let not_yet = "is not supported by this version of Verbatim yet when a control is read";
    let previous = Relative::One(OneStep::Previous);
    for (thing, name) in [
        (Thing::Relative(previous), "previous"),
        (Thing::Fact(Fact::Name), "name"),
    ] {
        let refusals = load(&text, Origin::BuiltIn, &without(&all(), moment, thing)).unwrap_err();
        let said: Vec<String> = refusals.iter().map(ToString::to_string).collect();
        assert_eq!(
            said,
            [format!("rule \"a\": action.set.name: `{name}` {not_yet}")]
        );
    }
}
