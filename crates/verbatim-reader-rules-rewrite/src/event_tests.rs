//! What a callback stamps on an event: a changed property's value, the
//! programs a window names, and, over the Notepad world, a window's facts
//! for Core's acceptance test and an MSAA event as it is heard.

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{
    AppFailure, AppName, NodeWindow, Payload, ProcessKey, ProcessRun, Program, ProgramOf,
    PropertyReads, ServedBy, ThreadId, Time,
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

#[cfg(feature = "world")]
mod over_the_world {
    use std::cell::RefCell;
    use std::rc::Rc;

    use verbatim_model::peer::MsaaIds;
    use verbatim_model::peer::Relation;
    use verbatim_model::peer::window::{Active, Class, Facet, InFront, Topmost, WindowFacts};
    use verbatim_world::{Server, World};

    use super::super::{Foreground, Front, Object, acceptance, named_window, win_heard};
    use super::{EventKind, Payload, Pid, PropertyReads, Time, WindowHandle, notepad_program};
    use crate::world::WorldPlatform;

    const NOTEPAD: &str = include_str!("../../verbatim-world/tests/worlds/notepad.jsonl");

    fn notepad() -> WorldPlatform {
        let world = World::load(NOTEPAD).expect("the world loads");
        WorldPlatform::new(Rc::new(RefCell::new(Server::new(world))))
    }

    fn facet(handle: u64, class: &str, pid: u32, thread: u32) -> Facet {
        Facet {
            handle: WindowHandle(handle),
            class: Class::of(class),
            process: verbatim_model::peer::window::ServingProcess::Process(Pid(pid)),
            thread: verbatim_model::peer::ThreadId::new(thread).unwrap(),
        }
    }

    /// Notepad's document window's facts: under the foreground window, its
    /// top-level and root owner, which is also the active window.
    fn document_window() -> WindowFacts {
        WindowFacts {
            window: facet(31, "RichEditD2DPT", 8120, 8124),
            parent_class: Some(Class::of("Notepad")),
            root: facet(30, "Notepad", 8120, 8124),
            root_owner: facet(30, "Notepad", 8120, 8124),
            topmost: Topmost::Neither,
            foreground: Some(InFront {
                window: WindowHandle(30),
                class: Class::of("Notepad"),
                process: verbatim_model::peer::window::ServingProcess::Process(Pid(8120)),
                window_is: Relation::Under,
                root_owner_is: Relation::Equal,
                same_root_owner: true,
            }),
            active: Some(Active {
                window: WindowHandle(30),
                window_is: Relation::Under,
            }),
            desktop: false,
        }
    }

    #[test]
    fn a_windows_facts_say_how_it_stands_to_what_is_in_front() {
        let mut platform = notepad();
        assert_eq!(
            format!(
                "{:?}",
                acceptance(&mut platform, WindowHandle(31)).map(|facts| *facts)
            ),
            format!("{:?}", Some(document_window()))
        );
        assert_eq!(
            format!("{:?}", acceptance(&mut platform, WindowHandle(99))),
            "None"
        );
        assert_eq!(
            format!("{:?}", Front::read(&mut platform)),
            format!(
                "{:?}",
                Front {
                    foreground: Some(Foreground {
                        handle: WindowHandle(30),
                        class: Class::of("Notepad"),
                        process: verbatim_model::peer::window::ServingProcess::Process(Pid(8120)),
                        root_owner: Some(WindowHandle(30)),
                    }),
                    active: Some(WindowHandle(30)),
                }
            )
        );
    }

    #[test]
    fn an_ending_event_of_a_window_gone_and_an_event_of_no_window_name_the_desktop() {
        let mut platform = notepad();
        for (kind, window) in [
            (EventKind::MenuEnd, Some(WindowHandle(99))),
            (EventKind::MsaaFocus, None),
        ] {
            let (named, facts) = named_window(&mut platform, kind, window).expect("the desktop");
            assert_eq!(named, WindowHandle(10), "{kind:?}");
            let facts = facts.expect("read").expect("the desktop's facts");
            assert!(facts.desktop, "{kind:?}");
            assert_eq!(
                format!("{:?}", facts.window),
                format!("{:?}", facet(10, "#32769", 600, 604))
            );
        }
        let (named, _) = named_window(&mut platform, EventKind::MsaaFocus, Some(WindowHandle(31)))
            .expect("its window");
        assert_eq!(named, WindowHandle(31));
    }

    #[test]
    fn an_msaa_event_is_stamped_with_its_windows_process_and_what_is_in_front() {
        let mut platform = notepad();
        let ids = MsaaIds {
            window: WindowHandle(31),
            object: -4,
            child: 0,
        };
        let heard = win_heard(&mut platform, EventKind::MsaaFocus, ids).expect("heard");
        assert_eq!(heard.about.kind, EventKind::MsaaFocus);
        assert_eq!(heard.about.process, Pid(8120));
        assert_eq!(heard.about.program, Some(notepad_program()));
        assert_eq!(heard.about.at, Time(0));
        assert!(heard.about.hung.is_none());
        assert_eq!(heard.about.cached, PropertyReads::default());
        assert_eq!(heard.about.payload, Payload::None);
        let Object::Msaa(msaa) = heard.object else {
            panic!("an MSAA object");
        };
        assert_eq!(msaa.ids, ids);
        assert_eq!(
            format!("{:?}", msaa.window),
            format!(
                "{:?}",
                Ok::<_, verbatim_model::peer::NoAnswer>(Some(Box::new(document_window())))
            )
        );
        assert_eq!(msaa.front.active, Some(WindowHandle(30)));
    }
}
