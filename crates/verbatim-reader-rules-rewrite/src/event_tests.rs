//! What a callback stamps on an event: a changed property's value, the
//! programs a window names and a desktop switch's input desktop.

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{
    AppFailure, AppName, NodeWindow, Payload, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy,
    ThreadId,
};
use verbatim_model::peer::{MsaaIds, Time};
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};

use super::{Programs, named_programs, property_changed};
use crate::platform::Value;
use crate::scripted::{Apis, Script, Scripted, el, most, scripted};
use verbatim_recording::ids::ObjectId;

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
        let mut script = Scripted::new();
        script
            .then("desktop()", Some(DESKTOP))
            .then("window(65552)", Some(desktop()))
            .then("ancestor(65552, Root)", None::<WindowHandle>)
            .then("desktop()", Some(DESKTOP))
            .then("ancestor(65552, RootOwner)", None::<WindowHandle>)
            .then("desktop()", Some(DESKTOP))
            .then("ancestor(65552, Parent)", None::<WindowHandle>)
            .then("foreground()", None::<WindowHandle>)
            .then(
                "foreground_thread()",
                None::<crate::platform::ThreadWindows>,
            )
            .then("window(65552)", Some(desktop()))
            .then("desktop()", Some(DESKTOP))
            .then("window(65552)", Some(desktop()))
            .then("window(65552)", Some(desktop()))
            .then("window(65552)", Some(desktop()))
            .then("foreground()", None::<WindowHandle>)
            .then(
                "foreground_thread()",
                None::<crate::platform::ThreadWindows>,
            )
            .then("input_desktop_opens()", opens)
            .then("window(65552)", Some(desktop()))
            .then("program(640)", Some(csrss.clone()))
            .then("hung(65552)", false)
            .then("now()", Time(5));
        let ids = MsaaIds {
            window: WindowHandle(0),
            object: 0,
            child: 0,
        };
        let heard = win_heard(&mut script, EventKind::DesktopSwitch, ids).expect("heard");
        assert_eq!(
            heard.about.payload,
            Payload::DesktopSwitch {
                input_desktop_open: opens
            }
        );
    }
}
