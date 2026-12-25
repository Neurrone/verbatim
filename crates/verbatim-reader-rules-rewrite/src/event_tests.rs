//! What a callback stamps on an event: a changed property's value and the
//! programs a window names.

use super::Followed;
use verbatim_model::ThreadId;
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::StateBy;
use verbatim_protocol::peer::{
    AppFailure, AppName, NodeWindow, ProcessKey, ProcessRun, Program, ProgramOf, Reading, ServedBy,
};

use super::{Programs, named_programs, property_changed};
use crate::platform::Value;
use crate::scripted::{Scripted, el, scripted};
use crate::values::uia::{self, UiaPropertyId};

fn notepad_program() -> Program {
    Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid::of::<8120>(),
            created: 1,
        }),
        name: AppName::of("notepad"),
    }
}

/// A followed toggle state.
const TOGGLED: Followed = Followed::States(StateBy::ToggleState);

/// A change as the property and the value it carries.
fn changed_to(
    change: Result<verbatim_protocol::peer::PropertyChange, super::NotHeard>,
) -> Result<(PropertyId, Reading), super::NotHeard> {
    change.map(|change| (change.changed().id(), change.value().clone()))
}

#[test]
fn a_changed_text_or_number_is_its_value_and_anything_else_none() {
    let mut script = scripted();
    let changed = |script: &mut Scripted, property, value| {
        changed_to(property_changed(
            script.api(),
            (&el("e"), crate::values::Nearest::Unread),
            (Followed::Property(property), Ok(value)),
        ))
    };
    assert_eq!(
        changed(
            &mut script,
            PropertyId::Name,
            Value::Text("Saved".to_owned())
        ),
        Ok((
            PropertyId::Name,
            Ok(Some(PropertyValue::Text("Saved".to_owned())))
        ))
    );
    assert_eq!(
        changed(&mut script, PropertyId::RangeValue, Value::R8(0.5)),
        Ok((
            PropertyId::RangeValue,
            Ok(Some(PropertyValue::Number(Number::finite(0.5).unwrap())))
        ))
    );
    // Only the value can be missing; an empty text is one, and any other
    // text an element does not give is empty.
    let empty = || Some(PropertyValue::Text(String::new()));
    for (property, value, told) in [
        (PropertyId::Name, Value::Text(String::new()), empty()),
        (PropertyId::Name, Value::Absent, empty()),
        (PropertyId::Name, Value::R8(0.5), empty()),
        (PropertyId::Value, Value::Text(String::new()), empty()),
        (PropertyId::Value, Value::Bool(true), None),
        (PropertyId::Value, Value::Absent, None),
        // A number for a value is of another kind than the value's: none.
        (PropertyId::Value, Value::R8(0.5), None),
    ] {
        assert_eq!(
            changed(&mut script, property, value),
            Ok((property, Ok(told)))
        );
    }
    // A new value of a type no reader reads is told as unread, never as
    // none.
    assert_eq!(
        changed_to(property_changed(
            script.api(),
            (&el("e"), crate::values::Nearest::Unread),
            (
                Followed::Property(PropertyId::Name),
                Err(AppFailure::Unreadable)
            ),
        )),
        Ok((PropertyId::Name, Err(AppFailure::Unreadable)))
    );
    // So is a number that is not finite, which no message carries.
    assert_eq!(
        changed(&mut script, PropertyId::RangeValue, Value::R8(f64::NAN)),
        Ok((PropertyId::RangeValue, Err(AppFailure::Unreadable)))
    );
}

#[test]
fn a_window_names_the_process_serving_it_and_its_owner() {
    let thread = ThreadId::new(8124).expect("a thread");
    let window = |process, program| NodeWindow {
        handle: WindowHandle::of::<31>(),
        top_level: WindowHandle::of::<30>(),
        root_owner: WindowHandle::of::<30>(),
        process,
        program,
        thread,
    };
    let host = ProcessKey::Run(ProcessRun {
        pid: Pid::of::<600>(),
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

/// Where the control's type cannot be read, a toggle's states are told as of a
/// control of no known role, whose role the event says is unread, since only
/// Core has the focus's.
#[test]
fn a_states_change_with_the_role_unread_is_told_as_of_no_known_role() {
    use verbatim_model::State::{Checkable, Checked, Pressed};
    let told = |failing: Option<UiaPropertyId>| {
        let mut script = scripted();
        let states = verbatim_protocol::peer::UiaProperty::of(PropertyId::States).unwrap();
        for id in crate::values::cache_for(&[states]) {
            let value = match id {
                uia::CONTROL_TYPE => Value::I4(50_000),
                uia::TOGGLE_STATE => Value::I4(1),
                _ => Value::Absent,
            };
            script.world().caches("e", id, &value);
        }
        if let Some(failing) = failing {
            script.world().cached_gone("e", failing);
        }
        let changed = property_changed(
            script.api(),
            (&el("e"), crate::values::Nearest::Unread),
            (TOGGLED, Ok(Value::Bool(true))),
        );
        changed_to(changed).unwrap().1
    };
    let states = |states: &[verbatim_model::State]| {
        let states = states.iter().copied().collect();
        Ok(Some(PropertyValue::States(states)))
    };
    assert_eq!(told(None), states(&[Pressed]));
    for failing in [uia::CONTROL_TYPE, uia::CLASS_NAME] {
        assert_eq!(told(Some(failing)), states(&[Checkable, Checked]));
    }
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
        script.api(),
        (&el("e"), crate::values::Nearest::Unread),
        (TOGGLED, Ok(Value::Bool(true))),
    );
    let changed = changed_to(changed);
    let Ok((PropertyId::States, Ok(Some(PropertyValue::States(states))))) = changed else {
        panic!("{changed:?}");
    };
    assert!(
        states.contains(verbatim_model::State::Disabled),
        "{states:?}"
    );
    assert!(script.world().done(), "{script:?}");
}

/// A followed property UI Automation has no read of is a defect of the
/// followed list, logged as one, and not read; each of the list has one.
#[test]
fn a_followed_property_is_one_ui_automation_reads() {
    let ((), lines) = verbatim_test_log::logged(|| {
        for (_, followed) in super::FOLLOWED.iter().copied() {
            assert!(super::changed(followed).is_some(), "{followed:?}");
        }
    });
    assert_eq!(lines, []);
    let (read, lines) =
        verbatim_test_log::logged(|| super::changed(Followed::Property(PropertyId::ChildCount)));
    assert_eq!(read, None);
    assert_eq!(
        verbatim_test_log::kinds(&lines),
        [verbatim_log::LineKind::Defect]
    );
}

/// A cached value of another kind than its property's is a defect of the
/// reads: logged, and its event dropped, as Core would not decode it.
#[test]
fn a_cached_value_of_another_kind_drops_its_event_as_a_defect() {
    use verbatim_protocol::peer::{PropertyRead, PropertyReads};
    let cached = |value| {
        let id = PropertyId::Name;
        super::told_cached(PropertyReads(vec![PropertyRead { id, value }]))
    };
    let (dropped, lines) =
        verbatim_test_log::logged(|| cached(Ok(Some(PropertyValue::Flag(true)))));
    assert_eq!(dropped, Err(super::NotHeard::Defect));
    assert_eq!(
        verbatim_test_log::kinds(&lines),
        [verbatim_log::LineKind::Defect]
    );
    assert!(cached(Ok(None)).is_ok());
}

/// Each event of a reader's begins a trace of its own, numbered from 1.
#[test]
fn each_event_begins_a_trace_of_its_readers() {
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    let traces = super::EventTraces::new(trace.origin());
    let numbers = traces.numbers();
    assert_eq!(traces.of(numbers.next()), trace);
    assert_eq!(traces.of(numbers.next()).to_string(), "listener-1.1:2");
}

/// Every event's cache request holds its sender's runtime id and process.
#[test]
fn every_events_cache_holds_its_senders_runtime_id() {
    use verbatim_protocol::peer::tell::EVENT_KINDS;
    for kind in EVENT_KINDS {
        let cache = super::uia_cache(*kind, None);
        for id in [30000, 30002] {
            assert!(cache.iter().any(|cached| cached.0 == id), "{kind:?}: {id}");
        }
    }
}

/// How urgent a live region is comes with its change's cache, and with no
/// other kind's.
#[test]
fn a_live_regions_change_alone_asks_how_urgent_it_is() {
    use verbatim_protocol::peer::tell::{EVENT_KINDS, EventKind};
    let asks = |kind: &&EventKind| {
        super::uia_cache(**kind, None).contains(&crate::values::uia::LIVE_SETTING)
    };
    let asking: Vec<_> = EVENT_KINDS.iter().filter(asks).collect();
    assert_eq!(asking, [&EventKind::UiaLiveRegionChanged]);
}
