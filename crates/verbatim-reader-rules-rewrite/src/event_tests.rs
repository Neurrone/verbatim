//! What a callback stamps on an event: a changed property's value and the
//! programs a window names.

use verbatim_model::peer::{
    AppFailure, AppName, NodeWindow, Payload, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy,
    ThreadId,
};
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};

use super::{Programs, named_programs, property_changed};
use crate::platform::Value;
use crate::scripted::{Named, Scripted};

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
    let mut script = Scripted::new();
    let changed = |script: &mut Scripted, property, value| {
        property_changed(
            script,
            (&Named("e"), crate::values::Nearest::Unread),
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
            (&Named("e"), crate::values::Nearest::Unread),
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
