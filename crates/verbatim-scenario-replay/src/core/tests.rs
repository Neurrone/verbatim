//! A replayed Core's stop at a miss.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_config::Settings;
use verbatim_model::Pid;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Apartment, Kind};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Registered;

use super::{Core, Started, State};
use crate::judge::Judge;
use crate::recording::Process;
use crate::world::World;

/// A Core whose ignored processes the recording does not hold stops at
/// that miss, which its replay listed: it never starts, and the take that
/// would have started it steps nothing and lists nothing more.
#[test]
fn a_core_whose_ignored_processes_the_recording_lacks_never_starts() {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    // Core's main thread, which holds the ignored processes at its start.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let registered = memory.recorder.thread("main", "main", Apartment::None);
            assert!(matches!(registered, Registered::Now), "{registered:?}");
            let sent = memory.recorder.send("not Core's start");
            memory.recorder.take(sent);
        });
    });
    let process = Process::of(memory.log().unwrap());
    let thread = *process
        .threads
        .iter()
        .find(|(_, thread)| thread.name.as_deref() == Some("main"))
        .unwrap()
        .0;
    let take = process
        .lines
        .iter()
        .position(|line| matches!(line.kind, Kind::Take(_)))
        .unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    let started = Started {
        settings: Settings::default(),
        ignored: vec![Pid::of::<7>()],
        ready: None,
        frequency: std::num::NonZeroU64::MIN,
    };
    let mut core = Core::new(
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        thread,
        world,
        started,
    )
    .unwrap();
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    let misses = judge.borrow().misses.clone();
    assert!(
        matches!(misses.as_slice(), [open] if open.contains("Open")),
        "{misses:?}"
    );
    core.woken(&[take], &mut std::collections::BTreeMap::new());
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    assert!(core.reducer().is_none());
    let judge = judge.borrow();
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// Every report the hook tells Core but a key's reads back as the replay's
/// `Told`, as Core's `take` line writes it, so a new kind of report cannot
/// leave the replay unable to read a recording: the match names each
/// kind, and a kind added to `FromHook` fails to compile here until its
/// report is listed.
#[test]
fn every_hook_report_reads_back() {
    use verbatim_input::{FromHook, FrontWindow};

    let told = [
        FromHook::Handled(3),
        FromHook::WakeRefused { os_error: Some(8) },
        FromHook::WakeRefused { os_error: None },
        FromHook::HookAppearsRemoved {
            transitions: 11,
            front: Some(FrontWindow {
                window: 0x1234,
                process: Some(42),
            }),
        },
        FromHook::HookAppearsRemoved {
            transitions: 11,
            front: Some(FrontWindow {
                window: 0x1234,
                process: None,
            }),
        },
        FromHook::HookAppearsRemoved {
            transitions: 11,
            front: None,
        },
        FromHook::RawInputUnread {
            os_error: -2_147_024_809,
        },
    ];
    for report in &told {
        let line = serde_json::to_string(report).expect("a report serializes");
        let read = serde_json::from_str::<super::Told>(&line);
        let matches = match (report, &read) {
            (FromHook::Handled(number), Ok(super::Told::Handled(read))) => number == read,
            (FromHook::WakeRefused { .. }, Ok(super::Told::WakeRefused(_)))
            | (FromHook::HookAppearsRemoved { .. }, Ok(super::Told::HookAppearsRemoved(_)))
            | (FromHook::RawInputUnread { .. }, Ok(super::Told::RawInputUnread(_))) => true,
            (
                FromHook::Key(_)
                | FromHook::Handled(_)
                | FromHook::WakeRefused { .. }
                | FromHook::HookAppearsRemoved { .. }
                | FromHook::RawInputUnread { .. },
                _,
            ) => false,
        };
        assert!(matches, "{line} reads back as {read:?}");
    }
}
