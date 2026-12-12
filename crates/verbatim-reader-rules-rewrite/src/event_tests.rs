//! What a callback stamps on an event: a changed property's value, the
//! programs a window names and a desktop switch's input desktop.

use verbatim_model::ThreadId;
use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::{
    AppFailure, AppName, NodeWindow, Payload, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy,
};

use super::{Programs, named_programs, property_changed, win_heard};
use crate::platform::{Ancestor, Style, Value, WindowFacts};
use crate::scripted::{Scripted, el, scripted};

fn notepad_program() -> Program {
    Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid(8120),
            created: 1,
        }),
        name: AppName::of("notepad"),
    }
}

#[test]
fn a_changed_text_or_number_is_its_value_and_anything_else_none() {
    let mut script = scripted();
    let changed = |script: &mut Scripted, property, value| {
        property_changed(
            script,
            (&el("e"), crate::values::Nearest::Unread),
            (property, Ok(value)),
        )
    };
    assert_eq!(
        changed(
            &mut script,
            PropertyId::Name,
            Value::Text("Saved".to_owned())
        ),
        Ok(Payload::PropertyChanged {
            property: PropertyId::Name,
            value: Ok(Some(PropertyValue::Text("Saved".to_owned()))),
        })
    );
    assert_eq!(
        changed(&mut script, PropertyId::RangeValue, Value::R8(0.5)),
        Ok(Payload::PropertyChanged {
            property: PropertyId::RangeValue,
            value: Ok(Some(PropertyValue::Number(Number(0.5)))),
        })
    );
    for value in [Value::Text(String::new()), Value::Bool(true), Value::Absent] {
        assert_eq!(
            changed(&mut script, PropertyId::Name, value),
            Ok(Payload::PropertyChanged {
                property: PropertyId::Name,
                value: Ok(None),
            })
        );
    }
    // A new value of a type no reader reads is told as unread, never as
    // none.
    assert_eq!(
        property_changed(
            &mut script,
            (&el("e"), crate::values::Nearest::Unread),
            (PropertyId::Name, Err(AppFailure::Unreadable)),
        ),
        Ok(Payload::PropertyChanged {
            property: PropertyId::Name,
            value: Err(AppFailure::Unreadable),
        })
    );
}

#[test]
fn a_window_names_the_process_serving_it_and_its_owner() {
    let thread = ThreadId::new(8124).expect("a thread");
    let window = |process, program| NodeWindow {
        handle: WindowHandle(31),
        top_level: WindowHandle(30),
        root_owner: WindowHandle(30),
        process,
        program,
        thread,
    };
    let host = ProcessKey::Run(ProcessRun {
        pid: Pid(600),
        created: 2,
    });
    let mut programs = Programs::new();
    named_programs(
        &mut programs,
        &window(ServedBy::Process(host), ProgramOf::Owner(notepad_program())),
    );
    assert_eq!(programs, Programs::from([host, notepad_program().key]));
    let mut programs = Programs::new();
    named_programs(
        &mut programs,
        &window(ServedBy::Unreadable, ProgramOf::Unreadable),
    );
    assert!(programs.is_empty());
}

/// A desktop switch carries whether the input desktop opens, read as it
/// arrives, as NVDA's `processDesktopSwitchWinEvent` reads it: Core drops
/// one without it as malformed. It names no window, so it names the
/// desktop's (`IAccessibleHandler/internalWinEventHandler.py` 113 to 129).
#[test]
fn a_desktop_switch_carries_whether_the_input_desktop_opens() {
    const DESKTOP: WindowHandle = WindowHandle(65552);
    let thread = ThreadId::new(700).expect("a thread");
    let desktop = || WindowFacts {
        class: "#32769".to_owned(),
        process: ServingProcess::Process(Pid(640)),
        program: Pid(640),
        thread,
        visible: true,
        topmost: false,
        style: Style(0),
    };
    let csrss = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid(640),
            created: 1,
        }),
        name: AppName::of("csrss"),
    };
    for opens in [true, false] {
        let mut script = scripted();
        script
            .world()
            .desktop(Some(DESKTOP))
            .window(DESKTOP, Some(desktop()))
            .ancestor(DESKTOP, Ancestor::Root, None)
            .ancestor(DESKTOP, Ancestor::RootOwner, None)
            .ancestor(DESKTOP, Ancestor::Parent, None)
            .foreground(None)
            .foreground_thread(None)
            .input_desktop_opens(opens)
            .program(Pid(640), Some(csrss.clone()))
            .hung(DESKTOP, false)
            .now(Time(5));
        let ids = MsaaIds {
            window: WindowHandle(0),
            object: 0,
            child: 0,
        };
        let heard: crate::event::Heard<()> =
            win_heard(&mut script.reads(), EventKind::DesktopSwitch, ids).expect("heard");
        assert_eq!(
            heard.about.payload,
            Payload::DesktopSwitch {
                input_desktop_open: opens
            }
        );
    }
}

/// A hook's `WinEvent` heard by the listener: the filter keeps a foreground
/// change of Notepad's window, heard as its kind at its window's ids; an
/// event of a kind the listener hooks nothing for is dropped unread.
#[test]
fn a_hooks_win_event_is_heard_when_the_filter_keeps_it() {
    use crate::win_event::{Hooked, LISTENER_KINDS};
    use verbatim_windows_calls::api::MsaaCallback;
    let callback = |event: u32| MsaaCallback::WinEvent {
        event,
        window: 30,
        object: 0,
        child: 0,
        thread: 8124,
        time: 0,
    };
    let mut script = scripted();
    script
        .world()
        .window(
            WindowHandle(30),
            Some(WindowFacts {
                class: "Notepad".to_owned(),
                process: ServingProcess::Process(Pid(8120)),
                program: Pid(8120),
                thread: ThreadId::new(8124).expect("a thread"),
                visible: true,
                topmost: false,
                style: Style(0),
            }),
        )
        .ancestor(WindowHandle(30), Ancestor::Root, Some(WindowHandle(30)))
        .ancestor(
            WindowHandle(30),
            Ancestor::RootOwner,
            Some(WindowHandle(30)),
        )
        .ancestor(WindowHandle(30), Ancestor::Parent, None)
        .desktop(Some(WindowHandle(10)))
        .foreground(Some(WindowHandle(30)))
        .foreground_thread(None)
        .program(Pid(8120), Some(notepad_program()))
        .hung(WindowHandle(30), false)
        .now(Time(5));
    // `EVENT_SYSTEM_FOREGROUND`.
    let heard: Option<crate::event::Heard<()>> = super::hooked_heard(
        script.api(),
        Hooked::Event,
        LISTENER_KINDS,
        callback(0x0003),
    );
    let heard = heard.expect("heard");
    assert_eq!(heard.about.kind, EventKind::Foreground);
    assert!(script.world().done(), "{script:?}");
    // `EVENT_OBJECT_CREATE`, which the listener does not hook.
    let dropped: Option<crate::event::Heard<()>> = super::hooked_heard(
        script.api(),
        Hooked::Event,
        LISTENER_KINDS,
        callback(0x8000),
    );
    assert!(dropped.is_none());
}

/// A change of a property among the states is told with the states read
/// from the sender's cache, as Core's states are made of several
/// properties: a disabled element's are told disabled, whatever value the
/// change itself carried.
#[test]
fn a_states_change_is_told_with_the_states_read_from_the_cache() {
    let mut script = scripted();
    let states =
        verbatim_protocol::peer::UiaProperty::of(PropertyId::States).expect("a common property");
    for id in crate::values::cache_for(&[states]) {
        // `UIA_IsEnabledPropertyId`.
        let value = if id.0 == 30010 {
            Value::Bool(false)
        } else {
            Value::Absent
        };
        script.world().caches("e", id, &value);
    }
    let changed = property_changed(
        &mut script,
        (&el("e"), crate::values::Nearest::Unread),
        (PropertyId::States, Ok(Value::Bool(true))),
    );
    let Ok(Payload::PropertyChanged {
        property: PropertyId::States,
        value: Ok(Some(PropertyValue::States(states))),
    }) = changed
    else {
        panic!("{changed:?}");
    };
    assert!(
        states.contains(verbatim_model::State::Disabled),
        "{states:?}"
    );
    assert!(script.world().done(), "{script:?}");
}

/// The event table names, for a UI Automation event, only properties UI
/// Automation reads, so no event's cache logs the table's defect; a
/// property it has no read of is logged as one, and not read.
#[test]
fn a_ui_automation_events_cache_names_only_what_it_reads() {
    use verbatim_model::event_kind::{EVENT_KINDS, Source};
    let uia = EVENT_KINDS
        .iter()
        .filter(|entry| matches!(entry.source, Source::Uia(_)));
    let ((), lines) = crate::scripted::logged(|| {
        for entry in uia {
            drop(super::uia_cache(entry.kind, Some(PropertyId::Name)));
        }
    });
    assert_eq!(lines, []);
    let (read, lines) = crate::scripted::logged(|| super::uia_property(PropertyId::ChildCount));
    assert_eq!(read, None);
    assert_eq!(lines, [(true, tracing::Level::ERROR)]);
}
