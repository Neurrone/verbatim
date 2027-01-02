//! The listener's root as its shell steps it: what it does at its start,
//! taken once, each frame decoded as Core's message and stepped as the
//! listener steps it, each of the shell's inputs stepped as the listener's,
//! a failed start ending it, and a due as the shell's defect.

use std::collections::BTreeSet;

use serde::Serialize;
use verbatim_listener_logic::root::ListenerRoot;
use verbatim_listener_logic::{Input, Listener};
use verbatim_model::Pid;
use verbatim_model::WindowHandle;
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_protocol::peer::ToUnstartedListener;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::text;
use verbatim_protocol::peer::fixtures::{rules, window_rules};
use verbatim_protocol::peer::{
    AppFailure, AppName, Cached, FromListener, ListenerAsk, ProcessKey, ProcessRun, Program, Time,
    ToListener,
};
use verbatim_protocol::peer::{WinEvent, fixtures};
use verbatim_reader_process::heard::Listened;
use verbatim_reader_process::reader::Effect;
use verbatim_reader_process::rig::{Element, unopened};
use verbatim_reader_process::role::ListenerAnswer;
use verbatim_reader_process::shell::{Root, ShellInput, Stop, Unstepped};
use verbatim_reading::event::{About, DesktopSaid, Heard, Object};
use verbatim_reading::platform::CallError;
use verbatim_rule_types::{ListenerRules, WindowRules};
use verbatim_windows_calls::api::At;

const NOW: Time = Time(1_000);

fn frame<M: Serialize>(message: &M) -> Vec<u8> {
    serde_json::to_vec(message).unwrap()
}

fn ping(number: u64) -> ToListener {
    ToListener::Ask(verbatim_protocol::peer::fixtures::ask(
        number,
        ListenerAsk::Ping,
    ))
}

fn ignored() -> BTreeSet<Pid> {
    BTreeSet::from([Pid::of::<77>()])
}

/// The root and, beside it, the listener it wraps, each just made the
/// same way, so that each step of the root is compared with the
/// listener's own.
fn pair() -> (ListenerRoot<Element>, Listener<Element>) {
    let (listener, _) = Listener::new(ignored(), rules());
    (listening(), listener)
}

/// The root, given its rules.
fn listening() -> ListenerRoot<Element> {
    let mut root = ListenerRoot::new(ignored());
    root.message(&first_rules(), &mut At(NOW.0).turn())
        .expect("its rules");
    root
}

/// The frame of the first rules.
fn first_rules() -> Vec<u8> {
    serde_json::to_vec(&ToUnstartedListener::Rules(rules())).expect("a frame")
}

/// The listener ignores the processes its root was made with: Core is not told of
/// one as an event of it comes, while it is of another process.
#[test]
fn an_event_of_a_process_its_root_ignores_is_not_told() {
    let mut root = listening();
    for input in [
        ShellInput::Delivered(Listened::HooksSet(Vec::new())),
        ShellInput::Answered(ListenerAnswer::Registered(Ok(()))),
    ] {
        root.step(input, &mut At(NOW.0).turn()).expect("its start");
    }
    for (pid, told) in [(Pid::of::<77>(), false), (Pid::of::<78>(), true)] {
        let key = ProcessKey::Run(ProcessRun { pid, created: 1 });
        let about = About {
            said: DesktopSaid::Focus,
            process: pid,
            program: Some(Program {
                key,
                name: AppName::of("notepad"),
            }),
            at: NOW,
            hung: None,
            cached: Cached::default(),
            trace: fixtures::TRACE,
        };
        let object = Object {
            element: unopened("focus"),
            runtime_id: fixtures::element_key(&[42, 1]),
        };
        let heard = ShellInput::Delivered(Listened::Uia(Heard { about, object }));
        let did = root.step(heard, &mut At(NOW.0).turn()).expect("its step");
        let process = did
            .iter()
            .any(|did| matches!(did, Effect::Send(FromListener::Process(of)) if *of == key));
        assert_eq!(process, told, "{did:?}");
    }
}

/// A frame is Core's message, stepped as the listener steps it; one that is
/// no message is undecoded.
#[test]
fn a_frame_is_stepped_as_cores_message() {
    let (mut root, mut listener) = pair();
    let stepped = root
        .message(&frame(&ping(3)), &mut At(NOW.0).turn())
        .unwrap();
    let expected = listener.step(Input::Core(ping(3)), NOW).unwrap();
    assert_eq!(text(&stepped), text(&expected));
    let garbled = root.message(b"{\"Ask\":", &mut At(NOW.0).turn());
    assert!(matches!(garbled, Err(Stop::Undecoded(_))), "{garbled:?}");
}

/// A desktop registration that failed ends the listener as a failed start;
/// a made one goes on.
#[test]
fn a_failed_registration_ends_the_listener() {
    let mut root = listening();
    let failed = CallError::Failed(AppFailure::TimedOut);
    let ended = root.step(
        ShellInput::Answered(ListenerAnswer::Registered(Err(failed))),
        &mut At(NOW.0).turn(),
    );
    assert!(
        matches!(ended, Err(Unstepped::Ends(ReaderEnd::StartFailed))),
        "{ended:?}"
    );
    let (mut root, mut listener) = pair();
    let made = root.step(
        ShellInput::Answered(ListenerAnswer::Registered(Ok(()))),
        &mut At(NOW.0).turn(),
    );
    let expected = listener.step(Input::Registered(Ok(())), NOW).unwrap();
    assert_eq!(text(&made.expect("its step")), text(&expected));
}

/// The listener asks for no due, so a due its shell steps is the shell's
/// defect.
#[test]
fn a_due_is_the_shells_defect() {
    let mut root = listening();
    let due = root.step(ShellInput::Due, &mut At(NOW.0).turn());
    assert!(
        matches!(due, Err(Unstepped::Ends(ReaderEnd::Defect))),
        "{due:?}"
    );
}

/// An event is told with the generation of the rules the root holds.
#[test]
fn an_event_names_its_rules() {
    let windows = WindowRules {
        generation: serde_json::from_str("3").expect("a generation"),
        ..window_rules()
    };
    let third = ListenerRules {
        windows: windows.into(),
        ..rules()
    };
    let (mut listener, _) = Listener::<Element>::new(ignored(), third);
    let ids = MsaaIds {
        window: WindowHandle::of::<9>(),
        object: objid::CLIENT,
        child: 0,
    };
    let focus = fixtures::win(WinEvent::Focus, ids);
    let told = listener.step(Input::WinEvent(focus), NOW).unwrap();
    assert!(
        text(&told).contains("Event { rules: RulesGeneration(3)"),
        "{told:?}"
    );
}
