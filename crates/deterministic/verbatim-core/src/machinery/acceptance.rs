//! Whether an event's window counts: NVDA's `shouldAcceptEvent`
//! (`eventHandler.py` 481 to 599), ported rule for rule as a pure function over
//! the facts of the event's window (ADR 0003, "Acceptance judged in Core"). The
//! first rule that decides ends it.

use verbatim_extension_rules::{EventWord, OnEvent};
use verbatim_model::Pid;
use verbatim_model::class::Class;
use verbatim_model::objects::WindowRelation;
use verbatim_model::window::ServingProcess;
use verbatim_protocol::peer::window::{Topmost, WindowFacts};
use verbatim_window_classes::SHOW_CLASSES;

use super::gate::Matched;
use super::named::Named;

/// The parent class of a toast's window (517).
const TOAST_PARENT: &str = "ToastChildWindowClass";

/// The class prefix of a Windows Runtime core window (536).
const CORE_WINDOW_PREFIX: &str = "Windows.UI.Core";

/// The answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Acceptance {
    /// Accepted, by this rule.
    Accepted(Why),
    /// Refused, for this reason.
    Refused(WhyNot),
}

/// Which rule of its own `shouldAcceptEvent` tests an event by, before those that
/// test every event by its window. Each event's is in its row (`machinery/named.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Test {
    /// Accepted while background progress bars are reported (rule 3).
    Progress,
    /// Refused from any window (rule 4).
    Never,
    /// Accepted from one of six classes, and refused from any other (rule 5).
    ShowClass,
    /// Accepted where its window's parent is a toast's (rule 6).
    Toast,
    /// Accepted from any window, whether or not it is still there (rule 7).
    AnyWindow,
    /// None: its window alone decides (rules 8 to 12).
    Window,
}

/// The rule that accepted an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// A kind NVDA tests at no point, accepted without its window.
    Untested,
    /// It has no window, so nothing can be tested (rule 1).
    NoWindow,
    /// Something asked for events of its name from its window's process
    /// and class (rule 2).
    Requested,
    /// A module's rule takes it from any window (`allow-any-source`).
    ByRule,
    /// A value change, with background progress bars reported (rule 3).
    BackgroundProgress,
    /// A show from one of the six classes (rule 5).
    ShowClass,
    /// An alert whose window's parent is a toast's (rule 6).
    Toast,
    /// A menu end, switch end or desktop switch, from any window (rule 7).
    AnyWindow,
    /// An event of the desktop window (rule 8).
    DesktopWindow,
    /// A core window equal to or under the foreground thread's active
    /// window (rule 9).
    CoreWindowActive,
    /// Its window shares the foreground window's root owner (rule 10).
    SharesRootOwner,
    /// Its window, or its root owner, is the foreground window or under it
    /// (rule 11).
    InForeground,
    /// Its window, or its top-level window, is topmost (rule 12).
    Topmost,
}

/// Why an event was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyNot {
    /// A hide (rule 4).
    Hide,
    /// A show from a class not among the six (rule 5).
    ShowClass,
    /// Its window had gone when its facts were read.
    WindowGone,
    /// No rule accepted it (rule 14).
    Unrelated,
}

/// Whether background progress bars are reported, NVDA's
/// `presentation.progressBarUpdates.reportBackgroundProgressBars`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Background {
    /// They are.
    Reported,
    /// They are not.
    NotReported,
}

/// The events asked for by name from a process's windows of a class,
/// NVDA's `_acceptEvents`, which `requestEvents` fills (`eventHandler.py`
/// 452 to 470).
// TODO(port): the Windows Forms combo box's request, `UIA_elementSelected`
// from its process's `ComboLBox` windows, made as its overlay class starts
// (`NVDAObjects/UIA/__init__.py` 2734 to 2742); nothing asks for events yet
// (`docs/porting/regressions/rulings.tsv`, its three rows).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Requested(Vec<Request>);

/// One request of [`Requested`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// The event's name.
    event: Named,
    /// The process whose windows it comes from.
    process: Pid,
    /// Their class.
    class: Class,
}

impl Requested {
    /// These requests.
    #[cfg(test)]
    pub(crate) const fn of(requests: Vec<Request>) -> Self {
        Self(requests)
    }

    /// Whether `event` is asked for from `window`'s process and class. A
    /// window whose process could not be read matches none, as no request
    /// names it.
    fn has(&self, event: Named, window: &WindowFacts) -> bool {
        let facet = &window.window;
        let process = match facet.process {
            ServingProcess::Process(pid) => pid,
            ServingProcess::UnreadConsole => return false,
        };
        let asked = |request: &Request| {
            request.event == event && request.process == process && request.class == facet.raw.class
        };
        self.0.iter().any(asked)
    }
}

/// Whether an event named `event`, `None` for a kind NVDA tests at no point
/// ([`Named::tested`]), whose window has the facts `window`
/// (`None` when it has none), is accepted, with background progress bars
/// reported as `background` says and the events `requested` asked for, and the
/// rules `matched` on it.
pub(super) fn should_accept(
    event: Option<Named>,
    window: Option<&WindowFacts>,
    matched: &Matched<'_>,
    background: Background,
    requested: &Requested,
) -> Acceptance {
    use Acceptance::{Accepted, Refused};
    let Some(event) = event else {
        return Accepted(Why::Untested);
    };
    // Rule 1.
    let Some(facts) = window else {
        return Accepted(Why::NoWindow);
    };
    if requested.has(event, facts) {
        return Accepted(Why::Requested);
    }
    let from_any = OnEvent::Word(EventWord::AllowAnySource);
    if matched.does(from_any).is_some() {
        return Accepted(Why::ByRule);
    }
    let class = &facts.window.raw.class;
    match event.test() {
        Test::Progress if background == Background::Reported => {
            return Accepted(Why::BackgroundProgress);
        }
        Test::Never => return Refused(WhyNot::Hide),
        Test::ShowClass => {
            let shown = class
                .name()
                .is_some_and(|name| SHOW_CLASSES.contains(&name));
            return if shown {
                Accepted(Why::ShowClass)
            } else {
                Refused(WhyNot::ShowClass)
            };
        }
        Test::Toast
            if facts
                .parent
                .as_ref()
                .is_some_and(|parent| parent.class.is(TOAST_PARENT)) =>
        {
            return Accepted(Why::Toast);
        }
        Test::AnyWindow => return Accepted(Why::AnyWindow),
        Test::Progress | Test::Toast | Test::Window => {}
    }
    if facts.desktop {
        return Accepted(Why::DesktopWindow);
    }
    let core_window = class
        .name()
        .is_some_and(|name| name.starts_with(CORE_WINDOW_PREFIX));
    let under_active = facts
        .active
        .as_ref()
        .is_some_and(|active| active.window_is != WindowRelation::Outside);
    if core_window && under_active {
        return Accepted(Why::CoreWindowActive);
    }
    if let Some(front) = &facts.foreground {
        if front.same_root_owner {
            return Accepted(Why::SharesRootOwner);
        }
        if front.window_is != WindowRelation::Outside
            || front.root_owner_is != WindowRelation::Outside
        {
            return Accepted(Why::InForeground);
        }
    }
    match facts.topmost {
        Topmost::Window | Topmost::Root | Topmost::Both => return Accepted(Why::Topmost),
        Topmost::Neither => {}
    }
    // TODO(port): needs a design for the windowless Chromium rule, a
    // `Chrome_RenderWidgetHostHWND` while the real focus is a
    // `Chrome_WidgetWin_0` the document's UI Automation tree reaches
    // (`eventHandler.py` 571 to 598), which needs UI Automation calls.
    Refused(WhyNot::Unrelated)
}

/// [`should_accept`] for an event whose window Core's shell found gone: it is
/// refused, as NVDA makes no object for it and the event goes no further
/// (`IAccessibleHandler/__init__.py` 671 and 738), unless its kind is never
/// tested, or is rule 7's, which NVDA accepts from any window, whether or not it
/// is still there (`eventHandler.py` 524 to 529).
pub(super) fn accept_from_gone(event: Option<Named>) -> Acceptance {
    match event.map(Named::test) {
        None => Acceptance::Accepted(Why::Untested),
        Some(Test::AnyWindow) => Acceptance::Accepted(Why::AnyWindow),
        Some(Test::Progress | Test::Never | Test::ShowClass | Test::Toast | Test::Window) => {
            Acceptance::Refused(WhyNot::WindowGone)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::machinery::gate::RuleOn;
    use crate::machinery::named::ChangedProperty;
    use verbatim_extension_rules::{EventWord, OnEvent};
    use verbatim_model::class::Class;
    use verbatim_model::objects::WindowRelation;
    use verbatim_model::window::ServingProcess;
    use verbatim_model::{Pid, WindowHandle};
    use verbatim_protocol::peer::EventKind;
    use verbatim_protocol::peer::fixtures::raw_window;
    use verbatim_protocol::peer::tell::{Changed, EVENT_KINDS, StateBy};
    use verbatim_protocol::peer::window::{Active, Facet, InFront, Topmost, WindowFacts};
    use verbatim_rule_types::{
        Event, EventAction, EventRule, ModuleName, MsaaKind, OneOrMore, Rule, RuleId,
    };

    use super::{
        Acceptance, Background, CORE_WINDOW_PREFIX, Matched, Named, Request, Requested,
        SHOW_CLASSES, TOAST_PARENT, Why, WhyNot, accept_from_gone, should_accept,
    };

    const PROCESS: Pid = Pid::of::<40>();

    fn facet(handle: u64, class: &str) -> Facet {
        Facet {
            handle: WindowHandle::try_from(handle).unwrap(),
            raw: raw_window(class),
            process: ServingProcess::Process(PROCESS),
            thread: verbatim_model::ThreadId::new(41).unwrap(),
        }
    }

    /// A window of `class` behind the foreground: its own root and root
    /// owner, outside the foreground window and the active window, with
    /// another root owner, and not topmost.
    fn background(class: &str) -> WindowFacts {
        WindowFacts {
            window: facet(9, class),
            parent: None,
            root: facet(9, class),
            root_owner: facet(9, class),
            topmost: Topmost::Neither,
            foreground: Some(InFront {
                window: WindowHandle::of::<30>(),
                class: Class::of("Notepad"),
                process: ServingProcess::Process(Pid::of::<50>()),
                window_is: WindowRelation::Outside,
                root_owner_is: WindowRelation::Outside,
                same_root_owner: false,
            }),
            active: Some(Active {
                window: WindowHandle::of::<30>(),
                window_is: WindowRelation::Outside,
            }),
            desktop: false,
        }
    }

    fn front(facts: &mut WindowFacts) -> &mut InFront {
        facts
            .foreground
            .as_mut()
            .expect("the fixture has a foreground")
    }

    fn active(facts: &mut WindowFacts) -> &mut Active {
        facts
            .active
            .as_mut()
            .expect("the fixture has an active window")
    }

    fn accept(
        event: impl Into<Option<Named>>,
        facts: Option<&WindowFacts>,
        background: bool,
    ) -> Acceptance {
        let background = if background {
            Background::Reported
        } else {
            Background::NotReported
        };
        should_accept(
            event.into(),
            facts,
            &Matched::default(),
            background,
            &Requested::default(),
        )
    }

    fn refused(event: Named, facts: &WindowFacts) -> bool {
        accept(event, Some(facts), false) == Acceptance::Refused(WhyNot::Unrelated)
    }

    fn request(event: Named, process: Pid, class: &str) -> Request {
        Request {
            event,
            process,
            class: Class::of(class),
        }
    }

    fn accepts(requested: Vec<Request>, event: Named, facts: &WindowFacts) -> Acceptance {
        let requested = Requested::of(requested);
        should_accept(
            Some(event),
            Some(facts),
            &Matched::default(),
            Background::NotReported,
            &requested,
        )
    }

    #[test]
    fn an_event_with_no_window_is_accepted() {
        assert_eq!(
            accept(Named::GainFocus, None, false),
            Acceptance::Accepted(Why::NoWindow)
        );
    }

    #[test]
    fn an_event_asked_for_from_its_windows_process_and_class_is_accepted() {
        let facts = background("ComboLBox");
        let asked = request(Named::ElementSelected, PROCESS, "ComboLBox");
        assert_eq!(
            accepts(vec![asked], Named::ElementSelected, &facts),
            Acceptance::Accepted(Why::Requested)
        );
        // Each of the three parts of the request must match.
        for other in [
            request(Named::ElementSelected, Pid::of::<41>(), "ComboLBox"),
            request(Named::ElementSelected, PROCESS, "ListBox"),
            request(Named::GainFocus, PROCESS, "ComboLBox"),
        ] {
            assert_eq!(
                accepts(vec![other], Named::ElementSelected, &facts),
                Acceptance::Refused(WhyNot::Unrelated)
            );
        }
        // A request comes before the hide's refusal.
        let hide = request(Named::Hide, PROCESS, "ComboLBox");
        assert_eq!(
            accepts(vec![hide], Named::Hide, &facts),
            Acceptance::Accepted(Why::Requested)
        );
    }

    #[test]
    fn a_window_whose_process_is_unread_matches_no_request() {
        let mut facts = background("ComboLBox");
        facts.window.process = ServingProcess::UnreadConsole;
        let asked = request(Named::ElementSelected, PROCESS, "ComboLBox");
        assert_eq!(
            accepts(vec![asked], Named::ElementSelected, &facts),
            Acceptance::Refused(WhyNot::Unrelated)
        );
    }

    #[test]
    fn a_background_value_change_is_accepted_only_with_background_progress_bars_reported() {
        let facts = background("msctls_progress32");
        assert_eq!(
            accept(Named::Change(ChangedProperty::Value), Some(&facts), true),
            Acceptance::Accepted(Why::BackgroundProgress)
        );
        assert!(refused(Named::Change(ChangedProperty::Value), &facts));
        // The setting accepts no other event.
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), true),
            Acceptance::Refused(WhyNot::Unrelated)
        );
    }

    #[test]
    fn a_hide_is_refused_even_in_the_foreground() {
        let mut facts = background("Button");
        front(&mut facts).window_is = WindowRelation::Under;
        assert_eq!(
            accept(Named::Hide, Some(&facts), false),
            Acceptance::Refused(WhyNot::Hide)
        );
    }

    #[test]
    fn a_show_is_accepted_by_its_class_alone() {
        for class in SHOW_CLASSES {
            assert_eq!(
                accept(Named::Show, Some(&background(class)), false),
                Acceptance::Accepted(Why::ShowClass)
            );
        }
        let mut facts = background("Button");
        front(&mut facts).window_is = WindowRelation::Equal;
        assert_eq!(
            accept(Named::Show, Some(&facts), false),
            Acceptance::Refused(WhyNot::ShowClass)
        );
        facts.window.raw.class = Class::Unnamed;
        assert_eq!(
            accept(Named::Show, Some(&facts), false),
            Acceptance::Refused(WhyNot::ShowClass)
        );
    }

    #[test]
    fn an_alert_under_a_toast_window_is_accepted_and_another_background_alert_refused() {
        let mut facts = background("Windows.UI.Core.CoreWindow");
        facts.parent = Some(raw_window(TOAST_PARENT));
        assert_eq!(
            accept(Named::Alert, Some(&facts), false),
            Acceptance::Accepted(Why::Toast)
        );
        assert!(refused(Named::Alert, &background("#32770")));
        // The toast's parent accepts no other event.
        assert!(refused(Named::GainFocus, &facts));
    }

    #[test]
    fn a_menu_end_popup_end_switch_end_and_desktop_switch_are_accepted_from_any_window() {
        for (kind, named) in [
            (EventKind::MenuEnd, Named::MenuEnd),
            (EventKind::PopupEnd, Named::MenuEnd),
            (EventKind::SwitchEnd, Named::SwitchEnd),
            (EventKind::DesktopSwitch, Named::DesktopSwitch),
        ] {
            let event = Named::of(kind, None);
            assert_eq!(event, named);
            assert_eq!(
                accept(event, Some(&background("#32768")), false),
                Acceptance::Accepted(Why::AnyWindow)
            );
        }
    }

    #[test]
    fn a_menu_start_is_tested_like_any_other_event() {
        for kind in [EventKind::MenuStart, EventKind::PopupStart] {
            let event = Named::of(kind, None);
            assert!(refused(event, &background("#32768")), "{kind:?}");
        }
    }

    #[test]
    fn an_event_of_the_desktop_window_is_accepted() {
        let mut facts = background("#32769");
        facts.desktop = true;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::DesktopWindow)
        );
    }

    #[test]
    fn a_core_window_equal_to_or_under_the_active_window_is_accepted() {
        for class in ["Windows.UI.Core.CoreWindow", CORE_WINDOW_PREFIX] {
            for relation in [WindowRelation::Equal, WindowRelation::Under] {
                let mut facts = background(class);
                active(&mut facts).window_is = relation;
                assert_eq!(
                    accept(Named::GainFocus, Some(&facts), false),
                    Acceptance::Accepted(Why::CoreWindowActive)
                );
            }
        }
    }

    #[test]
    fn a_core_window_with_no_active_window_goes_on_to_the_later_rules() {
        let mut facts = background("Windows.UI.Core.CoreWindow");
        facts.active = None;
        assert!(refused(Named::GainFocus, &facts));
    }

    #[test]
    fn a_core_window_outside_the_active_window_goes_on_to_the_later_rules() {
        let mut facts = background("Windows.UI.Core.CoreWindow");
        assert!(refused(Named::GainFocus, &facts));
        facts.topmost = Topmost::Root;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::Topmost)
        );
    }

    #[test]
    fn the_active_window_rule_applies_only_to_core_windows() {
        let mut facts = background("Button");
        active(&mut facts).window_is = WindowRelation::Under;
        assert!(refused(Named::GainFocus, &facts));
    }

    #[test]
    fn a_window_sharing_the_foregrounds_root_owner_is_accepted() {
        let mut facts = background("#32770");
        front(&mut facts).same_root_owner = true;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::SharesRootOwner)
        );
    }

    #[test]
    fn a_window_or_its_root_owner_in_the_foreground_is_accepted() {
        for (window, root_owner) in [
            (WindowRelation::Equal, WindowRelation::Outside),
            (WindowRelation::Under, WindowRelation::Outside),
            (WindowRelation::Outside, WindowRelation::Equal),
            (WindowRelation::Outside, WindowRelation::Under),
        ] {
            let mut facts = background("Button");
            front(&mut facts).window_is = window;
            front(&mut facts).root_owner_is = root_owner;
            assert_eq!(
                accept(Named::GainFocus, Some(&facts), false),
                Acceptance::Accepted(Why::InForeground),
                "{window:?} {root_owner:?}"
            );
        }
    }

    #[test]
    fn with_no_foreground_window_the_foreground_rules_accept_nothing() {
        let mut facts = background("Button");
        facts.foreground = None;
        assert!(refused(Named::GainFocus, &facts));
    }

    #[test]
    fn a_topmost_window_or_root_is_accepted() {
        for topmost in [Topmost::Window, Topmost::Root, Topmost::Both] {
            let mut facts = background("#32768");
            facts.topmost = topmost;
            assert_eq!(
                accept(Named::Change(ChangedProperty::Name), Some(&facts), false),
                Acceptance::Accepted(Why::Topmost),
                "{topmost:?}"
            );
        }
    }

    #[test]
    fn the_rules_decide_in_order() {
        // The desktop window comes before the foreground relation.
        let mut facts = background("#32769");
        facts.desktop = true;
        front(&mut facts).window_is = WindowRelation::Equal;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::DesktopWindow)
        );
        // The active window comes before the shared root owner.
        let mut facts = background("Windows.UI.Core.CoreWindow");
        active(&mut facts).window_is = WindowRelation::Equal;
        front(&mut facts).same_root_owner = true;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::CoreWindowActive)
        );
        // The shared root owner, then the foreground, then topmost.
        let mut facts = background("Button");
        front(&mut facts).same_root_owner = true;
        front(&mut facts).window_is = WindowRelation::Under;
        facts.topmost = Topmost::Both;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::SharesRootOwner)
        );
        front(&mut facts).same_root_owner = false;
        assert_eq!(
            accept(Named::GainFocus, Some(&facts), false),
            Acceptance::Accepted(Why::InForeground)
        );
        // A hide and a show are decided before the desktop's rule.
        let mut facts = background("Button");
        facts.desktop = true;
        assert_eq!(
            accept(Named::Hide, Some(&facts), false),
            Acceptance::Refused(WhyNot::Hide)
        );
        assert_eq!(
            accept(Named::Show, Some(&facts), false),
            Acceptance::Refused(WhyNot::ShowClass)
        );
    }

    /// Each tested kind is judged by the rule `shouldAcceptEvent` has for its name (499
    /// to 529), and by its window where it has none, which here nothing accepts.
    #[test]
    fn each_tested_kind_is_judged_by_nvdas_rule_for_its_name() {
        let mut facts = background("Button");
        facts.parent = Some(raw_window(TOAST_PARENT));
        let changes = [
            Changed::Name,
            Changed::Value,
            Changed::States(StateBy::ToggleState),
            Changed::Description,
            Changed::Suggestions,
            Changed::ItemStatus,
        ];
        let changes = changes.map(|change| (EventKind::UiaPropertyChanged, Some(change)));
        let kinds = EVENT_KINDS.iter().map(|kind| (*kind, None));
        for (kind, change) in kinds.chain(changes) {
            let Some(event) = Named::tested(kind, change) else {
                continue;
            };
            let expected = match event.text() {
                "valueChange" => Acceptance::Accepted(Why::BackgroundProgress),
                "hide" => Acceptance::Refused(WhyNot::Hide),
                "show" => Acceptance::Refused(WhyNot::ShowClass),
                "alert" => Acceptance::Accepted(Why::Toast),
                "menuEnd" | "switchEnd" | "desktopSwitch" => Acceptance::Accepted(Why::AnyWindow),
                _ => Acceptance::Refused(WhyNot::Unrelated),
            };
            assert_eq!(
                accept(event, Some(&facts), true),
                expected,
                "{kind:?} {change:?}"
            );
        }
    }

    #[test]
    fn an_untested_kind_is_accepted_from_a_background_window() {
        let mut untested = EVENT_KINDS.to_vec();
        untested.retain(|kind| Named::tested(*kind, None).is_none());
        let expected = [
            EventKind::Destroy,
            EventKind::ConsoleCaret,
            EventKind::ConsoleUpdateRegion,
            EventKind::ConsoleUpdateSimple,
            EventKind::ConsoleUpdateScroll,
            EventKind::ConsoleLayout,
            EventKind::UiaNotification,
            EventKind::UiaActiveTextPosition,
            EventKind::TerminalChanged,
            EventKind::HungWindow,
        ];
        assert_eq!(untested, expected);
        for kind in expected {
            let event = Named::tested(kind, None);
            assert_eq!(
                accept(event, Some(&background("Button")), false),
                Acceptance::Accepted(Why::Untested),
                "{kind:?}"
            );
            let gone = accept_from_gone(event);
            assert_eq!(gone, Acceptance::Accepted(Why::Untested), "{kind:?}");
        }
    }

    #[test]
    fn a_window_gone_is_refused_unless_any_window_counts() {
        let gone = accept_from_gone(Some(Named::GainFocus));
        assert_eq!(gone, Acceptance::Refused(WhyNot::WindowGone));
        // Rule 7's kinds are accepted from a window already gone.
        for event in [Named::MenuEnd, Named::SwitchEnd, Named::DesktopSwitch] {
            let gone = accept_from_gone(Some(event));
            assert_eq!(gone, Acceptance::Accepted(Why::AnyWindow), "{event:?}");
        }
    }

    /// A module's `allow-any-source` lifts every test of where an event comes
    /// from; a rule matched for another action lifts none.
    #[test]
    fn a_rule_takes_an_event_from_any_window() {
        let focus = Event::Msaa(MsaaKind::Focus);
        let rule = Rule {
            id: RuleId::new("from-any".to_owned()).expect("a rule's name"),
            rule: EventRule {
                action: EventAction::AllowAnySource(OneOrMore::new([focus]).expect("one event")),
                when: None,
            },
        };
        let module = ModuleName::new("a-module").expect("a module's name");
        let on = RuleOn {
            module: &module,
            rule: &rule,
        };
        let facts = background("Button");
        let judged = |event, word| {
            let matched = Matched::only(OnEvent::Word(word), on);
            let none = Requested::default();
            should_accept(
                Some(event),
                Some(&facts),
                &matched,
                Background::NotReported,
                &none,
            )
        };
        for (event, refused) in [
            (Named::GainFocus, WhyNot::Unrelated),
            (Named::Hide, WhyNot::Hide),
            (Named::Show, WhyNot::ShowClass),
        ] {
            let taken = judged(event, EventWord::AllowAnySource);
            assert_eq!(taken, Acceptance::Accepted(Why::ByRule), "{event:?}");
            let other = judged(event, EventWord::AllowRepeat);
            assert_eq!(other, Acceptance::Refused(refused), "{event:?}");
        }
    }
}
