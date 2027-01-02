//! What a callback stamps on an event: the programs a window names, its trace,
//! and what its sender is cached with.

use crate::values::uia;
use verbatim_model::ThreadId;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::tell::event_source::FOLLOWED;
use verbatim_protocol::peer::{
    AppName, Cached, NodeWindow, ProcessKey, ProcessRun, Program, ProgramOf, ServedBy, Time,
};

use super::{About, DesktopSaid, Programs, named_programs};
use crate::node::AnswerPrograms;

fn notepad_program() -> Program {
    Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid::of::<8120>(),
            created: 1,
        }),
        name: AppName::of("notepad"),
    }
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
    let host = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: Pid::of::<600>(),
            created: 2,
        }),
        name: AppName::of("conhost"),
    };
    let reads = AnswerPrograms::seeded(Pid::of::<600>(), Some(host.clone()));
    let console = window(
        ServedBy::Process(host.key),
        ProgramOf::Owner(notepad_program()),
    );
    let mut programs = Programs::new();
    named_programs(&mut programs, &console, &reads);
    assert_eq!(programs, Programs::from([host, notepad_program()]));
    // Placed for an earlier answer: this one read no program.
    let mut programs = Programs::new();
    let read_none = AnswerPrograms::default();
    let ((), lines) = verbatim_test_log::logged(|| {
        named_programs(&mut programs, &console, &read_none);
    });
    assert_eq!(programs, Programs::from([notepad_program()]));
    assert!(lines.is_empty(), "{lines:?}");
    let mut programs = Programs::new();
    let unread = window(ServedBy::Unreadable, ProgramOf::Unreadable);
    named_programs(&mut programs, &unread, &reads);
    assert!(programs.is_empty());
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

/// Every event's cache request holds its sender's runtime id and process.
#[test]
fn every_events_cache_holds_its_senders_runtime_id() {
    use verbatim_protocol::peer::tell::EVENT_KINDS;
    for kind in EVENT_KINDS {
        let cache = super::uia_cache(*kind);
        for id in [uia::RUNTIME_ID, uia::PROCESS_ID] {
            assert!(cache.contains(&id), "{kind:?}: {id}");
        }
    }
}

/// A followed property's change is cached with its control's facts alone, as a menu's
/// opening is, and so not with the property, which Core reads as it handles the
/// change, but for the two that every control's facts hold: its name, and the toggle
/// that its role is told by.
#[test]
fn a_change_is_not_cached_with_what_changed() {
    use crate::values::uia::{NAME, TOGGLE_STATE};
    use verbatim_protocol::peer::tell::EventKind;
    let mut cache = super::uia_cache(EventKind::UiaPropertyChanged);
    assert_eq!(cache, super::uia_cache(EventKind::UiaMenuOpened));
    cache.retain(|cached| FOLLOWED.iter().any(|(each, _)| each == cached));
    cache.sort_by_key(|cached| cached.0);
    assert_eq!(cache, [NAME, TOGGLE_STATE]);
}

/// The name told with an event's program is the one read of the run that is told:
/// none for one that had ended, nor another run's of its id.
#[test]
fn an_event_is_told_of_its_program_by_that_runs_name_alone() {
    let pid = Pid::of::<40>();
    let named = |created, name| Program {
        key: ProcessKey::Run(ProcessRun { pid, created }),
        name,
    };
    let (key, read) = (named(1, AppName::NotRead).key, AppName::of("notepad"));
    for (program, name) in [
        (Some(named(1, read.clone())), read.clone()),
        (Some(named(2, read)), AppName::NotRead),
        (None, AppName::NotRead),
    ] {
        let about = About {
            said: DesktopSaid::Focus,
            process: pid,
            program,
            at: Time(0),
            hung: None,
            cached: Cached::default(),
            trace: verbatim_protocol::peer::fixtures::TRACE,
        };
        assert_eq!(about.told_program(key), named(1, name));
    }
}
