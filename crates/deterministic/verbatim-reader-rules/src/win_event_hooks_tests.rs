//! The listener's hooks set and their reads, over a scripted source.

use std::num::NonZeroU32;

use verbatim_protocol::peer::fixtures::{TRACE, rules};
use verbatim_test_log::logged;
use verbatim_windows_calls::api::{Asked, Call, Registration, Replayed, Source, WindowsCall};
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::object::ThreadNo;

use super::*;

/// Answers scripted by call, each used once in order; the calls made,
/// and the hooks given sinks.
#[derive(Debug, Default)]
struct Script {
    answers: Vec<(Call, Json)>,
    made: Vec<Call>,
    hooked: Vec<ObjectId>,
    /// The clock's one reading, for a test that reads it.
    clock: Option<u64>,
}

impl Script {
    fn answers(mut self, call: Call, answer: &impl serde::Serialize) -> Self {
        self.answers.push((call, Json::of(answer).unwrap()));
        self
    }
}

impl Source for Script {
    fn answer(&mut self, call: &Call) -> Option<Json> {
        self.made.push(call.clone());
        let at = self.answers.iter().position(|(each, _)| each == call)?;
        Some(self.answers.remove(at).1)
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}: {error}");
    }

    fn now(&mut self) -> Option<u64> {
        let read = self.clock.take();
        Some(read.expect("the clock is read once, by a test that sets it"))
    }

    fn began(&mut self) -> Option<u64> {
        panic!("a hook's filter opens no turn");
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("no timer, due at {due}");
    }

    fn due(&mut self, _: Option<u64>) -> bool {
        false
    }

    fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
        None
    }

    fn hooked(&mut self, hook: ObjectId, _: WinEventSink) {
        self.hooked.push(hook);
    }

    fn handled(&mut self, _: ObjectId, _: verbatim_windows_calls::api::ReplayedSink) {
        panic!("the hooks add no UI Automation handler");
    }

    fn registering(&mut self, asked: &Asked) -> Option<ObjectId> {
        self.answers.iter().find_map(|(call, _)| {
            let Call::Registration(Registration::Sink { asked: of, id }) = call else {
                return None;
            };
            (of == asked).then_some(*id)
        })
    }

    fn handed(
        &self,
        _: verbatim_windows_calls::api::route::Route,
        _: &str,
    ) -> Option<std::num::NonZeroU64> {
        None
    }

    fn refused(&mut self) -> bool {
        panic!("a hook's filter makes no counted call; the gate is never asked");
    }

    fn unwritten(&mut self, _: std::num::NonZeroU32) -> Option<std::io::Error> {
        panic!("a hook's filter writes nothing to Core");
    }

    fn blob(
        &mut self,
        call: &Call,
        hash: verbatim_windows_calls::blob::Hash,
    ) -> Option<std::sync::Arc<[u8]>> {
        panic!("{call:?}: a hook's filter reads no blob, yet named {hash}");
    }
}

fn id(n: u32) -> ObjectId {
    ObjectId {
        thread: ThreadNo(NonZeroU32::MIN),
        n: NonZeroU32::new(n).unwrap(),
    }
}

/// The setting of the hook that the recording names [`id`] `n`.
fn hook(event: u32, n: u32) -> Call {
    let process = HookScope::AllProcesses;
    let asked = Asked::WinEvent { event, process };
    Call::Registration(Registration::Sink { asked, id: id(n) })
}

/// Every event the listener hooks, over every process, each answered
/// as set, under a new id.
fn every_event(mut script: Script) -> Script {
    for (n, (event, _)) in (1..).zip(LISTENER_EVENTS) {
        script = script.answers(hook(event, n), &true);
    }
    script
}

/// The listener sets one hook for each event of its list, over every process, in the
/// list's order. That the list is NVDA's is `win_event_filter_tests.rs`'s.
#[test]
fn the_listener_sets_a_hook_for_each_event_of_its_list() {
    let mut api = Replayed::new(every_event(Script::default()));
    let (hooks, desktop) = set_hooks(&mut api, || {
        WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(()))
    })
    .unwrap();
    assert_eq!(hooks.len(), LISTENER_EVENTS.len());
    let calls: Vec<Call> = (1..)
        .zip(LISTENER_EVENTS)
        .map(|(n, (event, _))| hook(event, n))
        .collect();
    assert_eq!(api.source().made, calls);
    let held: Vec<_> = (LISTENER_EVENTS.iter().zip(&hooks))
        .map(|((event, _), hook)| DesktopHook {
            event: *event,
            hook: Some(*hook),
        })
        .collect();
    assert_eq!(desktop, held, "what the root's part holds of them");
    assert_eq!(api.source().hooked, hooks);
}

/// A hook Windows refuses fails the setting, naming it; a registration
/// the recording lacks is a miss.
#[test]
fn a_refused_or_missed_hook_fails_the_hooks() {
    let (first, _) = LISTENER_EVENTS[0];
    let script = Script::default().answers(hook(first, 1), &false);
    let made = set_hooks(&mut Replayed::new(script), || {
        WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(()))
    });
    assert_eq!(made.unwrap_err(), HooksFailed::Refused { event: first });
    let made = set_hooks(&mut Replayed::new(Script::default()), || {
        WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(()))
    });
    assert!(matches!(made.unwrap_err(), HooksFailed::Missed(_)));
}

/// The hook's reads go through the API: a foreground of a window that
/// is there reads its class; a read the recording lacks is passed
/// on as a miss.
#[test]
fn the_hooks_reads_go_through_the_api_and_pass_a_miss_on() {
    let window = WindowHandle::of::<0x20>();
    let raw = RawWinEvent {
        event: event::SYSTEM_FOREGROUND,
        hwnd: 0x20,
        id_object: objid::WINDOW,
        id_child: CHILDID_SELF,
    };
    let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
        Ok(verbatim_windows_calls::utf16::Utf16::from("Notepad"));
    let script =
        Script::default().answers(Call::Windows(WindowsCall::ClassName { window }), &class);
    let mut api = Replayed::new(script);
    let kept = listened(raw, &mut ApiReads::new(&mut api)).unwrap();
    let ids = MsaaIds {
        window,
        object: objid::CLIENT,
        child: CHILDID_SELF,
    };
    assert_eq!(
        kept,
        Some((Told::Foreground, ids, Some(Class::of("Notepad"))))
    );
    let mut api = Replayed::new(Script::default());
    let missed = listened(raw, &mut ApiReads::new(&mut api));
    assert!(missed.is_err());
}

/// A desktop switch of no window is the desktop's, told with whether
/// the input desktop opens, the thread that raised it and the time the
/// hook received it; an event over a read the recording lacks is not
/// told.
#[test]
fn a_hooked_event_is_told_with_its_thread_and_time_unless_a_read_missed() {
    let desktop = WindowHandle::of::<0x10>();
    let callback = MsaaCallback::WinEvent {
        event: event::SYSTEM_DESKTOPSWITCH,
        window: 0,
        object: objid::CLIENT,
        child: CHILDID_SELF,
        thread: 7,
        time: 0,
    };
    let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
        Ok(verbatim_windows_calls::utf16::Utf16::from("#32769"));
    let mut script = Script::default()
        .answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop))
        .answers(
            Call::Windows(WindowsCall::ClassName { window: desktop }),
            &class,
        )
        .answers(Call::Windows(WindowsCall::InputDesktopOpens {}), &false);
    script.clock = Some(1234);
    let mut api = Replayed::new(script);
    let told = hooked_tell(&mut api, callback, TRACE, &none());
    assert_eq!(
        told,
        Some(WinEventTell {
            event: Told::DesktopSwitch {
                input_desktop_open: false
            },
            ids: MsaaIds {
                window: desktop,
                object: objid::CLIENT,
                child: CHILDID_SELF,
            },
            thread: EventThread::of(7),
            stamp: EventStamp {
                at: Time(1234),
                trace: TRACE,
            },
        })
    );
    let script = Script::default().answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop));
    assert_eq!(
        hooked_tell(&mut Replayed::new(script), callback, TRACE, &none()),
        None
    );
}

/// A replayed event whose first read the recording lacks stops the
/// filter there: the switch's end over a window it cannot read reads no
/// desktop and no class after it, and is not told.
#[test]
fn a_first_read_missed_stops_the_filter() {
    let window = WindowHandle::of::<0x20>();
    let desktop = WindowHandle::of::<0x10>();
    let callback = MsaaCallback::WinEvent {
        event: event::SYSTEM_SWITCHEND,
        window: 0x20,
        object: objid::WINDOW,
        child: CHILDID_SELF,
        thread: 7,
        time: 0,
    };
    let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
        Ok(verbatim_windows_calls::utf16::Utf16::from("#32769"));
    let script = Script::default()
        .answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop))
        .answers(
            Call::Windows(WindowsCall::ClassName { window: desktop }),
            &class,
        );
    let mut api = Replayed::new(script);
    let told = hooked_tell(&mut api, callback, TRACE, &none());
    assert_eq!(told, None);
    let made = vec![Call::Windows(WindowsCall::ClassName { window })];
    assert_eq!(api.source().made, made);
}

/// The refusals of rules with none.
fn none() -> HookRefusals {
    HookRefusals::of(&rules())
}

/// The refusals of a listener's rules with `refusals`.
fn refusals(refusals: serde_json::Value) -> HookRefusals {
    HookRefusals::of(&ListenerRules {
        refusals: serde_json::from_value(refusals).expect("refusals"),
        ..rules()
    })
}

/// A refusal of the rules', for `programs`.
fn refusal(programs: &serde_json::Value, rule: &serde_json::Value) -> serde_json::Value {
    let rule = serde_json::json!({"module": "Test", "id": "a", "rule": rule});
    serde_json::json!({"programs": programs, "rule": rule})
}

/// A test that the class of `window` is `name`.
fn is_class(window: &str, name: &str) -> serde_json::Value {
    serde_json::json!({"Fact": {"Class": {"Is": [window, [{"Is": [name]}]]}}})
}

/// The refusal of a focus and a menu's start of a numbered object of a grid.
fn of_a_grid() -> serde_json::Value {
    let numbered = serde_json::json!({"All": [
        is_class("Raw", "Grid"),
        {"Fact": {"ObjectId": [{"AtLeast": 1}]}},
    ]});
    let kinds = ["Focus", "MenuStart"];
    refusal(
        &"Any".into(),
        &serde_json::json!({"ByMsaa": {"kinds": kinds, "when": numbered}}),
    )
}

/// The hook refuses a `WinEvent` by its window's real class and its ids, for every
/// program: it hands nothing on, reads no clock, and logs the rule. One a rule cannot decide so, by
/// another window's class, is told, as is every destroy, which Core drops itself.
#[test]
fn a_hook_refuses_an_event_by_its_class_and_ids() {
    let parent = serde_json::json!({"ByMsaa": {
        "kinds": ["Focus"], "when": is_class("Parent", "Basket"),
    }});
    let destroys = serde_json::json!({"ByWindow": {"events": [{"Msaa": "Destroy"}], "when": null}});
    let held = refusals(serde_json::json!([
        of_a_grid(),
        refusal(&"Any".into(), &parent),
        refusal(&"Any".into(), &destroys),
    ]));
    let window = WindowHandle::of::<0x20>();
    let is_told = |event, class: &str, object| {
        let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
            Ok(verbatim_windows_calls::utf16::Utf16::from(class));
        let mut script =
            Script::default().answers(Call::Windows(WindowsCall::ClassName { window }), &class);
        script.clock = Some(1234);
        let callback = MsaaCallback::WinEvent {
            event,
            window: 0x20,
            object,
            child: CHILDID_SELF,
            thread: 7,
            time: 0,
        };
        let mut api = Replayed::new(script);
        let (told, log) = logged(|| hooked_tell(&mut api, callback, TRACE, &held).is_some());
        if told {
            assert_eq!(log, []);
        } else {
            let [line] = log.as_slice() else {
                panic!("the refusal alone: {log:?}");
            };
            assert_eq!(line.kind, verbatim_log::LineKind::Debug);
            let line = format!("{line:?}");
            for part in ["Test", "Msaa", "object_id: ", "WindowHandle(32)", "Grid"] {
                assert!(line.contains(part), "{part} in {line}");
            }
        }
        assert_eq!(
            api.source().clock.is_none(),
            told,
            "the clock read for one told alone"
        );
        told
    };
    assert!(!is_told(event::OBJECT_FOCUS, "Grid", 1));
    // A popup's start is a menu's.
    assert!(!is_told(event::SYSTEM_MENUPOPUPSTART, "Grid", 3));
    for (event, class, object) in [
        (event::OBJECT_FOCUS, "Grid", objid::CLIENT),
        (event::OBJECT_NAMECHANGE, "Grid", 1),
        (event::OBJECT_FOCUS, "Pear", 1),
        (event::OBJECT_DESTROY, "Grid", objid::WINDOW),
    ] {
        assert!(is_told(event, class, object), "{event:#x} {class} {object}");
    }
}

/// The hook's thread is given the refusals it can judge by alone: none for some
/// programs, whose program it does not know, and none that names no kind of MSAA's.
#[test]
fn the_hooks_refusals_are_those_for_any_program_of_msaas_kinds() {
    let some = serde_json::json!({"Programs": {"names": ["word"], "sleep_mode": false}});
    let every = |events: serde_json::Value| serde_json::json!({"ByWindow": {"events": events, "when": null}});
    let kept = serde_json::json!([
        of_a_grid(),
        refusal(
            &"Any".into(),
            &every(serde_json::json!([{"Uia": "Focus"}, {"Msaa": "Focus"}]))
        ),
    ]);
    let by_uia = serde_json::json!({"ByUia": {
        "kinds": ["Notification"], "when": is_class("Raw", "Grid"),
    }});
    let mut all = kept.clone();
    all.as_array_mut().expect("a list").extend([
        refusal(&"Any".into(), &by_uia),
        refusal(&some, &every(serde_json::json!([{"Msaa": "Focus"}]))),
        refusal(&"Any".into(), &every(serde_json::json!([{"Uia": "Focus"}]))),
    ]);
    assert_eq!(refusals(all), refusals(kept));
}
