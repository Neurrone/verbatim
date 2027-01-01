//! The return to a list item, with no key since, after something else was tried
//! as the focus: said where the user may have been elsewhere, and once where
//! what was tried says nothing of it (ADR 0004, "MSAA candidates").

use verbatim_model::objects::objid;
use verbatim_model::property::PropertyId;
use verbatim_model::{HANDLING_DEADLINE, WindowHandle};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, EventKind, FromListener, ListenerTell, Outcome, ProcessKey, ReaderTold,
    ReaderUiaFocusTell, fixtures,
};

use super::items::{SAID, focused_as, item};
use super::{UNDECIDED, WINDOW, answers, candidate, client, provider, uia_focus, unread};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::jobs::work::FocusWindowRead;
use crate::tests::drain::{SWITCHED, TOP, accepts, front_is, ids, reads, switch, win};
use crate::tests::inputs::{checked, focus_of, says, walk};
use crate::tests::keys::press;
use crate::tests::rig::{Did, Rig};
use crate::tests::startup::{FAKE, READS, RETURN, answered, back, menu_ends, program};
use crate::tests::{APP, OTHER, rules};
use crate::{Defect, Input, Peer, WindowRead, WorkDone};
use verbatim_rule_types::{Applications, Origin};

/// The refusal of a focus that a child window of an SDM window reports.
const SDM: &str = "backend = \"msaa\"\n[event-rules.match]\nkind = \"focus\"\nchild-id = 0\n\
                   parent-window-class.prefix = \"bosa_sdm\"\n\
                   not.raw-window-class.prefix = \"bosa_sdm\"";

/// What is tried between the item's two focuses.
type Tried = fn(&mut Rig);

/// What a return to the item after a try says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Return {
    /// The item again, since the try ended the check.
    Said,
    /// Nothing, since the try left the check open.
    Unsaid,
}

/// [`WINDOW`], of `class`, as `program`'s.
fn found(class: &str, program: crate::AppOutpost) -> WindowRead {
    crate::tests::rig::found(
        fixtures::window_of_class(WINDOW, class),
        crate::tests::rig::named(ProcessKey::Run(program.run())),
    )
}

/// The listener tells of `kind` on another object of [`WINDOW`], whose
/// acceptance facts the shell answers with `read`, or not at all: what Core did.
#[track_caller]
fn told(rig: &mut Rig, kind: EventKind, read: Option<WindowRead>) -> Did {
    told_on(rig, win(kind, client(4)), read)
}

/// The same, of the event `tell`.
#[track_caller]
fn told_on(rig: &mut Rig, tell: ListenerTell, read: Option<WindowRead>) -> Did {
    let heard = rig.heard(tell);
    read_as(rig, heard, read)
}

/// The same, once the telling did `heard`.
#[track_caller]
fn read_as(rig: &mut Rig, heard: Did, read: Option<WindowRead>) -> Did {
    let asked = rig.pumped(heard);
    assert_eq!(asked, [reads(&[WINDOW])]);
    let work = rig.work.expect("the window's acceptance was asked");
    let window = WindowHandle::of::<WINDOW>();
    if read.is_none() {
        rig.defects.push(Defect::AcceptanceFailed);
    }
    let done = read
        .map(|read| WorkDone::Acceptance(vec![(window, read)]))
        .ok_or(crate::WorkFailed::Failed);
    rig.step(Input::worked(work, done))
}

/// The same, which asks the application of the object or of its window.
#[track_caller]
fn asks(rig: &mut Rig, kind: EventKind, class: &str) {
    let did = told(rig, kind, Some(found(class, APP)));
    assert_eq!(did, ["ask 40 Read"]);
}

/// The application finds the object asked for not focused, nor any above it.
#[track_caller]
fn unfocused(rig: &mut Rig) {
    let read = vec![Done::Read(candidate(21, client(4), false))];
    assert_eq!(answers(rig, read), ["ask 40 Ancestors"]);
    let above = walk(vec![unread(5)], ReaderCrossingWalkEnd::Exhausted);
    answers(rig, vec![above]).nothing();
}

/// The read after a menu's end asks the application for its focus.
#[track_caller]
fn reads_after_a_menu(rig: &mut Rig) {
    menu_ends(rig);
    assert_eq!(rig.pass(FAKE), [READS]);
    assert_eq!(answered(rig, program("Edit")), ["ask 40 Read"]);
}

/// The user goes to a secure desktop and returns from it.
#[track_caller]
fn returns_from_a_secure_desktop(rig: &mut Rig) {
    for (desktop, did) in [(switch(), &SWITCHED[..]), (back(), &[])] {
        assert_eq!(rig.heard_pumped(desktop), [reads(&[WINDOW])]);
        assert_eq!(accepts(rig, &[WINDOW]), did);
    }
    assert_eq!(rig.pass(RETURN), [READS]);
}

/// A UI Automation focus in another control of the item's top-level window, told
/// as `told` makes it, and nothing is asked.
#[track_caller]
fn uia_told(rig: &mut Rig, told: impl FnOnce(&mut ReaderUiaFocusTell)) {
    let mut tell = focus_of(4, WINDOW, Some(checked(None)));
    tell.window = fixtures::window_of_class(WINDOW, "RAIL_WINDOW");
    told(&mut tell);
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
}

/// The facts of `window` once another top-level window is in front and active.
fn put_behind(window: &mut WindowFacts) {
    use verbatim_model::objects::WindowRelation::Outside;
    let front = window.foreground.as_mut().expect("a window in front");
    (front.window_is, front.root_owner_is) = (Outside, Outside);
    front.same_root_owner = false;
    window.active.as_mut().expect("an active window").window_is = Outside;
}

/// Each try of each kind, with how it is logged. The rows are those of the
/// ruling of 2026-11-18, "a read tried and found gone or not focused, or whose
/// reader ended, ends it", and the refusals made before the object is asked for that a
/// user can most easily meet.
const TRIES: [(&str, Tried, &str, Return); 33] = [
    (
        "a key",
        |rig| assert_eq!(press(rig, 1, says("key")).said(), ["say key"]),
        "",
        Return::Said,
    ),
    (
        "a focus on another control, committed",
        |rig| {
            assert_eq!(
                super::repeats::takes(rig, client(4), 21).said(),
                ["say c21"]
            );
        },
        "",
        Return::Said,
    ),
    (
        "the end of the item's own reader, whose next does not find it focused",
        |rig| {
            let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
            assert_eq!(ended, ["close gone"]);
            let runs = rig.pass(std::time::Duration::ZERO);
            assert_eq!(runs, ["open 40", "launch Outpost"]);
            assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
            rig.answer(APP, Outcome::NotThere).nothing();
            assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
        },
        "exited 40.1 Deliberate(PipeClosed)",
        Return::Said,
    ),
    (
        "a focus on an object gone",
        |rig| {
            asks(rig, EventKind::MsaaFocus, "Edit");
            rig.answer(APP, Outcome::NotThere).nothing();
        },
        "refused Unread(Unanswered(NotThere))",
        Return::Said,
    ),
    (
        "a focus whose reader ended",
        |rig| {
            let did = told(rig, EventKind::MsaaFocus, Some(found("Edit", OTHER)));
            assert_eq!(did, ["ask 50 Read"]);
            let ended = rig.step(Input::PipeEnded(rig.generation(OTHER)));
            assert_eq!(ended, ["close gone"]);
            assert_eq!(rig.ended(), ["50 Deliberate(PipeClosed)"]);
            let again = rig.pass(std::time::Duration::ZERO);
            assert_eq!(again, ["open 50", "launch Outpost"]);
        },
        "refused Unread(Unanswered(ReaderEnded))",
        Return::Said,
    ),
    (
        "a focus on an object not focused",
        |rig| {
            asks(rig, EventKind::MsaaFocus, "Edit");
            unfocused(rig);
        },
        "refused NotFocused",
        Return::Said,
    ),
    (
        "a focus whose program did not answer",
        |rig| {
            asks(rig, EventKind::MsaaFocus, "Edit");
            assert_eq!(rig.pass(HANDLING_DEADLINE), ["cancel 40 Withdrawn"]);
        },
        "refused Unread(Unanswered(NotResponding))",
        Return::Said,
    ),
    (
        "a focus whose window's probe found it gone",
        |rig| {
            asks(rig, EventKind::MsaaFocus, UNDECIDED);
            rig.answer(APP, Outcome::NotThere).nothing();
        },
        "refused Unread(Unanswered(NotThere))",
        Return::Said,
    ),
    (
        "a focus in a window gone",
        |rig| {
            told(rig, EventKind::MsaaFocus, Some(WindowRead::Gone)).nothing();
        },
        "dropped WindowGone",
        Return::Said,
    ),
    (
        "a focus whose window's facts had no answer",
        |rig| {
            told(rig, EventKind::MsaaFocus, None).nothing();
        },
        "dropped Unread",
        Return::Said,
    ),
    (
        "a focus in a UI Automation window",
        |rig| {
            asks(rig, EventKind::MsaaFocus, UNDECIDED);
            let began = rig.now.0;
            provider(rig, true, began).nothing();
        },
        "refused UiaWindow",
        Return::Unsaid,
    ),
    (
        "a focus in a hung window",
        |rig| {
            let facts = fixtures::window_of_class(WINDOW, "Edit");
            let program = crate::tests::rig::named(ProcessKey::Run(APP.run()));
            let hung = WindowRead::Hung { facts, program };
            told(rig, EventKind::MsaaFocus, Some(hung)).nothing();
        },
        "refused Hung",
        Return::Unsaid,
    ),
    (
        "a focus not accepted",
        |rig| {
            let mut facts = fixtures::window_of_class(WINDOW, "Edit");
            put_behind(&mut facts);
            let program = crate::tests::rig::named(ProcessKey::Run(APP.run()));
            let behind = crate::tests::rig::found(facts, program);
            told(rig, EventKind::MsaaFocus, Some(behind)).nothing();
        },
        "refused Acceptance(Unrelated)",
        Return::Unsaid,
    ),
    (
        "a focus in a window no reader reads",
        |rig| {
            told(rig, EventKind::MsaaFocus, Some(WindowRead::Unserved)).nothing();
        },
        "refused Unserved",
        Return::Unsaid,
    ),
    (
        "a focus in a window of an ignored process",
        |rig| {
            told(rig, EventKind::MsaaFocus, Some(WindowRead::Ignored)).nothing();
        },
        "refused Ignored",
        Return::Unsaid,
    ),
    (
        // No file that loads could match it: one for every program names a class,
        // which such a window's event does not bring. So the rule is widened here.
        "a foreground of an ignored process's window, which a rule by its ids names",
        |rig| {
            let by_ids = "backend = \"msaa\"\n[event-rules.match]\nkind = \"foreground\"\n\
                          object-id.at-least = -4";
            let mut module = rules::refusal("[\"app40\"]", by_ids, Origin::Installed);
            module.applications = Applications::Any;
            let rules = rules::begin_module(rig, module);
            let tell = Box::new(win(EventKind::Foreground, ids(TOP, objid::CLIENT, 0)));
            rig.tells(FromListener::Event { rules, tell }).nothing();
            assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
            assert_eq!(front_is(rig, TOP), [reads(&[TOP])]);
            let work = rig.work.expect("the window's acceptance was asked");
            let read = vec![(WindowHandle::of::<TOP>(), WindowRead::Ignored)];
            rig.step(Input::worked(work, Ok(WorkDone::Acceptance(read))))
                .nothing();
        },
        "refused Ignored",
        Return::Said,
    ),
    (
        "a focus in a child window of an SDM window",
        |rig| {
            let mut facts = fixtures::window_of_class(WINDOW, "Edit");
            facts.parent = Some(fixtures::raw_window("bosa_sdm_msword"));
            let program = crate::tests::rig::named(ProcessKey::Run(APP.run()));
            let inside = crate::tests::rig::found(facts, program);
            let rules = rules::begin_with(rig, SDM);
            let tell = Box::new(win(EventKind::MsaaFocus, client(0)));
            let heard = rig.tells(FromListener::Event { rules, tell });
            read_as(rig, heard, Some(inside)).nothing();
        },
        "by test refused: refused by its event",
        Return::Unsaid,
    ),
    (
        "a foreground of the item's window, which is not in front",
        |rig| {
            let window = ids(WINDOW, objid::CLIENT, 0);
            rig.heard(win(EventKind::Foreground, window)).nothing();
            // Twice the window in front is asked for again, as NVDA waits for it.
            for _ in 0..2 {
                assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
                front_is(rig, TOP).nothing();
            }
            assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
            assert_eq!(front_is(rig, TOP), [reads(&[WINDOW])]);
            accepts(rig, &[WINDOW]).nothing();
        },
        "refused NotInFront",
        Return::Said,
    ),
    (
        "a menu start on no menu",
        |rig| {
            asks(rig, EventKind::MenuStart, "Edit");
            let read = vec![Done::Read(candidate(21, client(4), true))];
            answers(rig, read).nothing();
        },
        "refused NotMenu",
        Return::Said,
    ),
    (
        "a menu start whose menu is gone",
        |rig| {
            asks(rig, EventKind::PopupStart, "Edit");
            rig.answer(APP, Outcome::NotThere).nothing();
        },
        "refused Unread(Unanswered(NotThere))",
        Return::Said,
    ),
    (
        "a menu start whose window's probe found it gone",
        |rig| {
            asks(rig, EventKind::MenuStart, UNDECIDED);
            rig.answer(APP, Outcome::NotThere).nothing();
        },
        "refused Unread(Unanswered(NotThere))",
        Return::Said,
    ),
    (
        "a menu start in a window gone",
        |rig| {
            told(rig, EventKind::MenuStart, Some(WindowRead::Gone)).nothing();
        },
        "dropped WindowGone",
        Return::Said,
    ),
    (
        "a state change on an object gone",
        |rig| {
            told(rig, EventKind::StateChange, Some(WindowRead::Gone)).nothing();
        },
        "dropped WindowGone",
        Return::Unsaid,
    ),
    (
        "the read after a menu, of nothing",
        |rig| {
            reads_after_a_menu(rig);
            rig.answer(APP, Outcome::NotThere).nothing();
        },
        "no object Unread(Unanswered(NotThere))",
        Return::Said,
    ),
    (
        "the read after a menu, of an object not focused",
        |rig| {
            reads_after_a_menu(rig);
            unfocused(rig);
        },
        "refused NotFocused",
        Return::Said,
    ),
    (
        "the read after a secure desktop, of nothing",
        |rig| {
            returns_from_a_secure_desktop(rig);
            assert_eq!(answered(rig, program("Edit")), ["ask 40 Read"]);
            rig.answer(APP, Outcome::NotThere).nothing();
        },
        "no object Unread(Unanswered(NotThere))",
        Return::Said,
    ),
    (
        "the read after a secure desktop, of a window gone",
        |rig| {
            returns_from_a_secure_desktop(rig);
            answered(rig, FocusWindowRead::Gone).nothing();
        },
        "no object Gone",
        Return::Said,
    ),
    (
        "a UI Automation focus on an element not focused",
        |rig| {
            uia_told(rig, |tell| tell.checked.keyboard_focus = Some(Ok(false)));
        },
        "refused NoKeyboardFocus",
        Return::Said,
    ),
    // NVDA makes no object of it (`UIAHandler/__init__.py` 931 to 945).
    (
        "a UI Automation focus whose type was not read",
        |rig| {
            uia_told(rig, |tell| {
                let unread = Err(AppFailure::TimedOut);
                tell.cached = fixtures::recached(&tell.cached, PropertyId::Role, unread);
            });
        },
        "refused Unclassed",
        Return::Said,
    ),
    (
        "a UI Automation focus told without what it caches",
        |rig| {
            rig.defects.push(Defect::Uncached);
            uia_told(rig, |tell| {
                tell.cached = verbatim_protocol::peer::Cached::default();
            });
        },
        "",
        Return::Said,
    ),
    (
        "a UI Automation focus on an element not native",
        |rig| {
            let undecided = fixtures::window_of_class(WINDOW, UNDECIDED);
            uia_focus(rig, 4, undecided, Some(false));
        },
        "refused NotNative",
        Return::Unsaid,
    ),
    (
        "a UI Automation focus of a watch's",
        |rig| {
            uia_told(rig, |tell| {
                let ReaderTold::Element { runtime_id, .. } = &tell.element else {
                    panic!("an element the listener keeps");
                };
                let runtime_id = runtime_id.clone();
                tell.element = ReaderTold::Followed { runtime_id };
            });
        },
        "refused Followed",
        Return::Unsaid,
    ),
    (
        "a UI Automation focus not accepted",
        |rig| {
            uia_told(rig, |tell| put_behind(&mut tell.window));
        },
        "refused Acceptance(Unrelated)",
        Return::Unsaid,
    ),
];

#[test]
fn a_return_to_an_item_is_said_unless_what_was_tried_since_was_refused_unasked() {
    let mut wrong = Vec::new();
    for (tried, script, logged, expected) in TRIES {
        let mut rig = Rig::listening_with(&[APP, OTHER]);
        assert_eq!(focused_as(&mut rig, 20, item(20)), SAID, "{tried}");
        rig.decided();
        script(&mut rig);
        let decided = rig.decided();
        assert!(
            logged.is_empty() || decided.iter().any(|it| it == logged),
            "{tried}: {decided:?}"
        );
        let said = focused_as(&mut rig, 29, item(29));
        let returned = if said == SAID {
            Return::Said
        } else {
            assert_eq!(said, [""; 0], "{tried}");
            assert_eq!(rig.decided(), ["repeat"], "{tried}");
            Return::Unsaid
        };
        if returned != expected {
            wrong.push((tried, returned));
        }
    }
    assert_eq!(wrong, []);
}

/// A UI Automation focus that joined is the last queued focus, whatever its read
/// then finds, so the item after it repeats nothing.
#[test]
fn a_return_to_an_item_after_a_ui_automation_focus_that_gave_up_is_said() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focused_as(&mut rig, 20, item(20)), SAID);
    let window = fixtures::window_of_class(WINDOW, "RAIL_WINDOW");
    let did = super::uia_tell(&mut rig, 4, window, None);
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    rig.answer(Peer::Listener, Outcome::NotThere).nothing();
    rig.decided();
    assert_eq!(focused_as(&mut rig, 29, item(29)), SAID);
}
