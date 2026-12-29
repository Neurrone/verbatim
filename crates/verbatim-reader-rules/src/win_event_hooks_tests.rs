//! The listener's hooks set and their reads, over a scripted source.

use std::num::NonZeroU32;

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

/// The listener's hooks are one per raw event NVDA hooks, over every
/// process, in the list's order.
#[test]
fn the_listener_hooks_each_event_nvda_hooks() {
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
/// exists reads it and its class; a read the recording lacks is passed
/// on as a miss.
#[test]
fn the_hooks_reads_go_through_the_api_and_pass_a_miss_on() {
    let window = WindowHandle::of::<0x20>();
    let raw = RawWinEvent {
        event: EVENT_SYSTEM_FOREGROUND,
        hwnd: 0x20,
        id_object: objid::WINDOW,
        id_child: CHILDID_SELF,
    };
    let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
        Ok(verbatim_windows_calls::utf16::Utf16::from("Notepad"));
    let script = Script::default()
        .answers(Call::Windows(WindowsCall::IsWindow { window }), &true)
        .answers(Call::Windows(WindowsCall::ClassName { window }), &class);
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
        event: EVENT_SYSTEM_DESKTOPSWITCH,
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
    let told = hooked_tell(&mut api, callback, verbatim_protocol::peer::fixtures::TRACE);
    assert_eq!(
        told,
        Some(Hooked {
            tell: WinEventTell {
                event: Told::DesktopSwitch {
                    input_desktop_open: false
                },
                ids: MsaaIds {
                    window: desktop,
                    object: objid::CLIENT,
                    child: CHILDID_SELF,
                },
                thread: EventThread::of(7),
                at: Time(1234),
                trace: verbatim_protocol::peer::fixtures::TRACE,
            },
            class: Some(Class::of("#32769")),
        })
    );
    let script = Script::default().answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop));
    assert_eq!(
        hooked_tell(
            &mut Replayed::new(script),
            callback,
            verbatim_protocol::peer::fixtures::TRACE
        ),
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
        event: EVENT_SYSTEM_SWITCHEND,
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
    let told = hooked_tell(&mut api, callback, verbatim_protocol::peer::fixtures::TRACE);
    assert_eq!(told, None);
    let made = vec![Call::Windows(WindowsCall::IsWindow { window })];
    assert_eq!(api.source().made, made);
}
