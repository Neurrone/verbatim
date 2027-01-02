//! The selectors, the windows and the reports, over made events.

use super::*;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use verbatim_test_temp::TempFolder;
use windows::Win32::System::LibraryLoader::{
    DONT_RESOLVE_DLL_REFERENCES, GetModuleHandleW, GetProcAddress, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR, s};

use crate::args::SymbolSources;
use crate::collect::{
    CSWITCH, LONG_BLOCKED_MS, Lost, READY_THREAD, STATE_TERMINATED, THREAD_DC_START, THREAD_END,
    THREAD_START,
};
use crate::report::{blocked, readied_from, ready_waits, scheduled, woken_by};

/// `line`'s arguments, read.
fn asked(line: &str) -> Result<Asked, String> {
    Asked::parse(line.split_whitespace().map(str::to_owned).collect())
}

/// Each report is read with what it is about, wherever the symbols' options
/// stand, and the rest are processes.
#[test]
fn a_command_line_names_one_report() {
    let ten = 10 * 60 * 60 * 10_000_000;
    let window = (ten, ten + 15_000_000);
    let thread = || "a.exe:b".to_owned();
    for (line, report) in [
        ("", Report::Threads),
        ("--by-name", Report::ByName),
        ("--wakers a.exe:b", Report::Wakers(thread())),
        ("--stacks a.exe:b", Report::Stacks(thread())),
        ("--samples a.exe:b", Report::Samples(thread())),
        (
            "--blocked a.exe:b",
            Report::Blocked {
                thread: thread(),
                shortest_ms: LONG_BLOCKED_MS,
            },
        ),
        (
            "--blocked a.exe:b 5",
            Report::Blocked {
                thread: thread(),
                shortest_ms: 5,
            },
        ),
        (
            "--timeline a.exe:b 10:00:00 10:00:01.5",
            Report::Timeline {
                thread: thread(),
                window,
            },
        ),
        (
            "--schedule 10:00:00 10:00:01.5",
            Report::Schedule { window },
        ),
    ] {
        let line = format!("t.etl --symbols one {line} --symbol-server --symbol-cache two App.exe");
        let read = Asked {
            trace: "t.etl".to_owned(),
            report,
            symbols: SymbolSources {
                folders: vec!["one".to_owned()],
                server: true,
                cache: Some("two".into()),
            },
            processes: vec!["app.exe".to_owned()],
        };
        assert_eq!(asked(&line), Ok(read), "{line}");
    }
}

/// A report without its thread or its times, an option there is none of and a
/// second report are each refused, never read as another report.
#[test]
fn a_command_line_that_asks_nothing_known_is_refused() {
    for (line, why) in [
        ("", "no trace was named"),
        ("--by-name t.etl", "no trace was named"),
        ("t.etl --wakers", "--wakers needs a thread"),
        ("t.etl --stacks", "--stacks needs a thread"),
        ("t.etl --samples --by-name", "--samples needs a thread"),
        ("t.etl --blocked", "--blocked needs a thread"),
        ("t.etl --timeline a 10:00:00", "--timeline needs a to"),
        (
            "t.etl --schedule 10:00 10:00:01",
            "10:00 is no time of day, HH:MM:SS.ffffff",
        ),
        ("t.etl --waker a", "there is no option --waker"),
        ("t.etl --symbols", "--symbols needs a folder"),
        (
            "t.etl --by-name --wakers a",
            "--wakers is a second report: one is given at a time",
        ),
    ] {
        assert_eq!(asked(line), Err(why.to_owned()), "{line}");
    }
}

/// A thread the trace has is known by each way to name it, even one that did
/// nothing, and a misspelt one by none.
#[test]
fn a_thread_the_trace_does_not_hold_is_told_from_an_idle_one() {
    let mut waits = Waits::default();
    waits.images.insert(10, "a.exe".to_owned());
    waits.process_of.insert((1, 0), 10);
    waits.names.insert((1, 0), "worker".to_owned());
    for (target, held) in [
        ("worker", true),
        ("a.exe:worker", true),
        ("a.exe:#1", true),
        ("a.exe:*", true),
        ("wroker", false),
        ("b.exe:worker", false),
        ("a.exe:#2", false),
        ("a.exe:", false),
    ] {
        assert_eq!(waits.holds(target), held, "{target}");
    }
}

/// Either count of what the trace lost is said, with the other; a whole trace
/// says nothing.
#[test]
fn what_a_trace_lost_is_said() {
    let said = |events, buffers| Lost { events, buffers }.said();
    assert_eq!(said(0, 0), None);
    for (events, buffers) in [(7, 0), (0, 2), (7, 2)] {
        let said = said(events, buffers).expect("a loss is said");
        let counts = format!("the trace lost {events} events and {buffers} buffers: ");
        assert!(said.starts_with(&counts), "{said}");
    }
}

/// `<process.exe>:<name>` takes that process's threads of that name, an empty
/// name its unnamed threads, `#<thread id>` the one thread of that id, named or
/// not, and `*` every thread.
#[test]
fn a_selector_takes_the_threads_of_its_process_by_name_by_id_or_all() {
    let mut waits = Waits::default();
    waits.images.insert(10, "verbatim-outpost.exe".to_owned());
    waits.images.insert(20, "verbatim.exe".to_owned());
    // Thread 1 is the outpost's worker and thread 2 an unnamed outpost
    // thread; thread 3 is a worker of verbatim.exe, and thread 4 the
    // waker of them all.
    for (thread, process) in [(1, 10), (2, 10), (3, 20), (4, 20)] {
        waits.process_of.insert((thread, 0), process);
    }
    waits.names.insert((1, 0), "verbatim-worker".to_owned());
    waits.names.insert((3, 0), "verbatim-worker".to_owned());
    waits.names.insert((4, 0), "main".to_owned());
    waits.wakes = vec![
        ((1, 0), (4, 0), 10_000),
        ((2, 0), (4, 0), 20_000),
        ((3, 0), (4, 0), 30_000),
    ];
    let waker = r#"verbatim.exe 20 thread 4 "main""#.to_owned();

    assert_eq!(
        woken_by(&waits, "verbatim-outpost.exe:verbatim-worker"),
        HashMap::from([(waker.clone(), vec![10_000])])
    );
    assert_eq!(
        woken_by(&waits, "verbatim-outpost.exe:"),
        HashMap::from([(waker, vec![20_000])])
    );
    for (target, taken) in [
        ("verbatim-outpost.exe:#2", &[2][..]),
        ("verbatim.exe:#3", &[3]),
        ("verbatim.exe:#2", &[]),
        ("verbatim-outpost.exe:*", &[1, 2]),
    ] {
        let threads = (1..=4).filter(|&thread| waits.targets((thread, 0), target));
        assert_eq!(threads.collect::<Vec<u32>>(), taken, "{target}");
    }
}

/// `--timeline` reads its times as the logs give them and keeps what
/// overlaps its window, whatever the trace's date.
#[test]
fn a_timeline_keeps_what_overlaps_its_window() {
    let from = parse_clock("21:37:09.4250");
    let to = parse_clock("21:37:09.439");
    assert_eq!(
        from,
        Some(((21 * 60 + 37) * 60 + 9) * 10_000_000 + 4_250_000)
    );
    let waits = Waits {
        window: from.zip(to),
        ..Waits::default()
    };
    // 2026-10-16 in the trace's units (days since 1601), at a time of day.
    let day = 154_237 * 864_000_000_000_i64;
    let at = |clock: &str| day + parse_clock(clock).unwrap();

    assert!(waits.in_window(Some(at("21:37:09.400")), at("21:37:09.426")));
    assert!(waits.in_window(Some(at("21:37:09.438")), at("21:37:09.438")));
    assert!(!waits.in_window(Some(at("21:37:09.400")), at("21:37:09.424")));
    assert!(!waits.in_window(Some(at("21:37:09.440")), at("21:37:09.500")));
}

/// `--schedule` keeps every switch and readying in its window, of any
/// thread, with the fields at the offsets the kernel logs them, and
/// nothing outside it.
#[test]
fn a_schedule_keeps_the_switches_and_readyings_in_its_window() {
    let mut waits = Waits {
        schedule_window: parse_clock("10:00:00.001").zip(parse_clock("10:00:00.002")),
        ..Waits::default()
    };
    let day = 154_237 * 864_000_000_000_i64;
    let at = |clock: &str| day + parse_clock(clock).unwrap();
    // Processor 3 leaves idle state C1 for thread 9, priority 15; the
    // idle thread had priority 0. Thread 9 then readies thread 8 with
    // an unwait boost of 2, and blocks on a queue at priority 15. Thread 8,
    // priority 13, leaves deferred ready.
    let mut switch_in = [9_u32.to_le_bytes(), 0_u32.to_le_bytes()].concat();
    switch_in.extend([15, 0, 1, 0, 0, 0, 0, 0]);
    let mut ready = 8_u32.to_le_bytes().to_vec();
    ready.extend([1, 2, 0, 0]);
    let mut switch_out = [0_u32.to_le_bytes(), 9_u32.to_le_bytes()].concat();
    switch_out.extend([0, 15, 0, 0, 15, 1, 5, 0]);
    let mut left_ready = [0_u32.to_le_bytes(), 8_u32.to_le_bytes()].concat();
    left_ready.extend([0, 13, 0, 0, 0, 0, 7, 0]);
    waits.thread_event(READY_THREAD, &ready, at("10:00:00.0009"), 3);
    waits.thread_event(CSWITCH, &switch_in, at("10:00:00.0010"), 3);
    waits.thread_event(READY_THREAD, &ready, at("10:00:00.0012"), 3);
    waits.thread_event(CSWITCH, &switch_out, at("10:00:00.0014"), 3);
    waits.thread_event(CSWITCH, &left_ready, at("10:00:00.0016"), 3);
    waits.thread_event(READY_THREAD, &ready, at("10:00:00.0030"), 3);

    let kept: Vec<String> = waits
        .scheduled
        .iter()
        .map(|event| scheduled(&waits, event))
        .collect();
    assert_eq!(
        kept,
        [
            r#"10:00:00.001000 cpu  3 switch from idle (priority 0) to ? 0 thread 9 "" (priority 15), processor leaving idle state C1"#,
            r#"10:00:00.001200 cpu  3 ready ? 0 thread 8 "" by ? 0 thread 9 "", unwait boost of 2"#,
            r#"10:00:00.001400 cpu  3 switch from ? 0 thread 9 "" (priority 15, waiting, WrQueue) to idle (priority 0)"#,
            r#"10:00:00.001600 cpu  3 switch from ? 0 thread 8 "" (priority 13, DeferredReady) to idle (priority 0)"#,
        ]
    );
}

/// A thread event's payload: the process and thread ids, and the name
/// at 72, as `thread` reads a start.
fn started(process: u32, thread: u32, name: &str) -> Vec<u8> {
    let mut data = [process.to_le_bytes(), thread.to_le_bytes()].concat();
    data.resize(72, 0);
    data.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    data
}

/// A context switch's payload: the new and old thread ids, and the old
/// thread's state at 14 (0, blocked).
fn switched(new: u32, old: u32) -> Vec<u8> {
    let mut data = [new.to_le_bytes(), old.to_le_bytes()].concat();
    data.resize(16, 0);
    data
}

/// Two threads with one id, the first ending before the second starts,
/// are counted as two threads, each with its own name, wake-ups and
/// time on a processor, as Windows reuses an ended thread's id.
#[test]
fn a_reused_thread_id_starts_a_new_thread() {
    let mut waits = Waits::default();
    let ready = 7_u32.to_le_bytes();
    // Thread 7 of process 10, "verbatim-retire", woken once and on a
    // processor from 100 to 300, then ended and switched out at 400.
    waits.thread_event(THREAD_START, &started(10, 7, "verbatim-retire"), 0, 0);
    waits.thread_event(READY_THREAD, &ready, 50, 0);
    waits.thread_event(CSWITCH, &switched(7, 0), 100, 0);
    waits.thread_event(CSWITCH, &switched(0, 7), 300, 0);
    waits.thread_event(READY_THREAD, &ready, 350, 0);
    waits.thread_event(CSWITCH, &switched(7, 0), 360, 0);
    waits.thread_event(THREAD_END, &started(10, 7, ""), 390, 0);
    waits.thread_event(CSWITCH, &switched(0, 7), 400, 0);
    // A new thread 7, "verbatim-worker", woken three times and on a
    // processor for 10 each time.
    waits.thread_event(THREAD_START, &started(10, 7, "verbatim-worker"), 500, 0);
    for at in [600_000, 700_000, 800_000] {
        waits.thread_event(READY_THREAD, &ready, at, 0);
        waits.thread_event(CSWITCH, &switched(7, 0), at + 5, 0);
        waits.thread_event(CSWITCH, &switched(0, 7), at + 15, 0);
    }

    assert_eq!(
        waits.names,
        HashMap::from([
            ((7, 0), "verbatim-retire".to_owned()),
            ((7, 1), "verbatim-worker".to_owned()),
        ])
    );
    assert_eq!(waits.woken, HashMap::from([((7, 0), 2), ((7, 1), 3)]));
    assert_eq!(waits.cpu, HashMap::from([((7, 0), 240), ((7, 1), 30)]));
    assert_eq!(
        waits.by_thread,
        HashMap::from([((7, 0), vec![50, 10]), ((7, 1), vec![5, 5, 5])])
    );
    // The first thread's last switch out is no blocked wait of the
    // second's: only the second's own waits, from 600,015 and 700,015,
    // are kept.
    assert_eq!(
        waits.wakes,
        vec![((7, 1), (0, 0), 99_985), ((7, 1), (0, 0), 99_985)]
    );
}

/// A trace from 1,000 ms to 1,500 ms of the unnamed threads of `a.exe`, `events`
/// being each a time in milliseconds, a processor, an opcode and a payload, in which
/// the threads 1 to 9 ran before it began. It is read for the blocked waits of `a.exe:*`, as
/// long as `--blocked` lists by default.
fn cut_trace(events: &[(i64, u16, u8, Vec<u8>)]) -> Waits {
    let mut waits = Waits {
        blocked_target: Some("a.exe:*".to_owned()),
        long_blocked: LONG_BLOCKED_MS * 10_000,
        ..Waits::default()
    };
    waits.images.insert(10, "a.exe".to_owned());
    for thread in 1..10 {
        waits.thread_event(THREAD_DC_START, &started(10, thread, ""), 10_000_000, 0);
    }
    // Another process's threads switch to the trace's ends.
    waits.thread_event(CSWITCH, &switched(99, 98), 10_000_000, 99);
    for (at, processor, opcode, data) in events {
        waits.thread_event(*opcode, data, at * 10_000, *processor);
    }
    waits.thread_event(CSWITCH, &switched(98, 99), 15_000_000, 99);
    waits.finish();
    waits
}

/// A context switch's payload whose old thread leaves in `state`.
fn left(new: u32, old: u32, state: i8) -> Vec<u8> {
    let mut data = switched(new, old);
    data[14] = state.cast_unsigned();
    data
}

/// A readying's payload.
fn readied(thread: u32) -> Vec<u8> {
    thread.to_le_bytes().to_vec()
}

/// What `thread` did that `waits` says an end of the trace cut.
fn cut(waits: &Waits, thread: u32) -> Vec<String> {
    waits
        .cut((thread, 0))
        .into_iter()
        .map(cut::Cut::said)
        .collect()
}

/// A wait that the trace ends inside is told with how long it had lasted: blocked,
/// or ready and not run, whether it was readied, pre-empted, or readied just before
/// its switch out was logged. A thread that ran to the end, or ended, has none.
#[test]
fn a_wait_open_as_the_trace_ends_is_told_by_its_kind() {
    let mut events = Vec::new();
    for (processor, thread) in (1..8).enumerate() {
        let processor = u16::try_from(processor).unwrap() + 1;
        events.push((1_000, processor, CSWITCH, switched(thread, 0)));
    }
    events.extend([
        (1_100, 1, CSWITCH, switched(0, 1)),
        (1_100, 2, CSWITCH, switched(0, 2)),
        (1_200, 0, READY_THREAD, readied(2)),
        (1_300, 3, CSWITCH, left(0, 3, 1)),
        (1_300, 4, CSWITCH, left(0, 4, 7)),
        (1_290, 0, READY_THREAD, readied(5)),
        (1_300, 5, CSWITCH, switched(0, 5)),
        (1_300, 6, CSWITCH, left(0, 6, STATE_TERMINATED)),
    ]);
    let waits = cut_trace(&events);
    let blocked = "still blocked as the trace ended, for 400.000 ms by then, from 00:00:01.100000";
    let ready = |ms: i64| {
        format!(
            "ready and not run as the trace ended, for {ms}.000 ms by then, from 00:00:01.{:03}000",
            500 - ms
        )
    };
    for (thread, last) in [
        (1, Some(blocked.to_owned())),
        (2, Some(ready(300))),
        (3, Some(ready(200))),
        (4, Some(ready(200))),
        (5, Some(ready(210))),
        (6, None),
        (7, None),
    ] {
        let said = cut(&waits, thread);
        let open = said.iter().find(|said| said.contains("ended"));
        assert_eq!(open, last.as_ref(), "{thread}");
    }
    // The thread that ran to the end has its time on the processor.
    assert_eq!(waits.cpu[&(7, 0)], 5_000_000);
    // The report of ready waits says it of a thread, beside the waits that ended.
    assert!(
        ready_waits(&waits, (2, 0)).ends_with(&format!("to 00:00:01.000000; {}", ready(300))),
        "{}",
        ready_waits(&waits, (2, 0))
    );
}

/// A switch in ends a blocked wait whose readying the trace has not, so a thread
/// running as the trace ends is not said to be blocked.
#[test]
fn a_running_thread_is_not_blocked() {
    let waits = cut_trace(&[
        (1_000, 0, CSWITCH, switched(0, 1)),
        (1_100, 0, CSWITCH, switched(1, 0)),
    ]);
    assert_eq!(cut(&waits, 1), [""; 0]);
}

/// A switch that the trace lost leaves no time on a processor that runs to the trace's
/// end, or to a later switch on another processor, and no readying unanswered: each
/// of these threads lacks one, and has only the time whose both ends the trace has.
#[test]
fn a_lost_switch_gives_no_time_and_no_ready_wait() {
    let waits = cut_trace(&[
        // The switch out of thread 1, before thread 8 left its processor.
        (1_000, 1, CSWITCH, switched(1, 0)),
        (1_100, 1, CSWITCH, switched(0, 8)),
        // The switch in of thread 2, after its readying.
        (1_000, 2, CSWITCH, switched(2, 0)),
        (1_100, 2, CSWITCH, switched(0, 2)),
        (1_200, 0, READY_THREAD, readied(2)),
        (1_300, 2, CSWITCH, switched(0, 2)),
        // The switches out of thread 3, from two processors, the first quiet since.
        (1_000, 3, CSWITCH, switched(3, 0)),
        (1_200, 4, CSWITCH, switched(3, 0)),
        (1_300, 4, CSWITCH, switched(0, 9)),
        // The switch in of thread 4, between two pre-emptions.
        (1_000, 5, CSWITCH, switched(4, 0)),
        (1_100, 5, CSWITCH, left(0, 4, 1)),
        (1_300, 5, CSWITCH, left(0, 4, 1)),
        // The switch out of thread 5, before its readying.
        (1_000, 6, CSWITCH, switched(5, 0)),
        (1_200, 0, READY_THREAD, readied(5)),
    ]);
    let open = |thread| {
        let said = cut(&waits, thread);
        said.into_iter().find(|said| said.contains("ended"))
    };
    let ready = "ready and not run as the trace ended, for";
    for (thread, cpu, last) in [
        (1, None, None),
        (
            2,
            Some(1_000_000),
            Some(
                "still blocked as the trace ended, for 200.000 ms by then, from 00:00:01.300000"
                    .to_owned(),
            ),
        ),
        (3, None, None),
        (
            4,
            Some(1_000_000),
            Some(format!("{ready} 200.000 ms by then, from 00:00:01.300000")),
        ),
        (
            5,
            None,
            Some(format!("{ready} 300.000 ms by then, from 00:00:01.200000")),
        ),
    ] {
        assert_eq!(waits.cpu.get(&(thread, 0)).copied(), cpu, "{thread}");
        assert_eq!(open(thread), last, "{thread}");
        assert!(!waits.by_thread.contains_key(&(thread, 0)), "{thread}");
    }
}

/// A wait that began before the trace has no known start, and a thread that started
/// in the trace has no such wait, in whichever order its start and its readying are.
#[test]
fn a_wait_begun_before_the_trace_has_no_known_start() {
    let waits = cut_trace(&[
        (1_010, 0, READY_THREAD, readied(1)),
        (1_020, 0, CSWITCH, switched(2, 0)),
        (1_030, 0, THREAD_START, started(10, 20, "")),
        (1_030, 0, READY_THREAD, readied(20)),
        (1_030, 0, READY_THREAD, readied(21)),
        (1_030, 0, THREAD_START, started(10, 21, "")),
        (1_030, 0, THREAD_START, started(10, 22, "")),
        (1_030, 0, CSWITCH, switched(23, 0)),
        (1_030, 0, THREAD_START, started(10, 23, "")),
        // Threads that ran before the trace, described only after they were
        // readied, the second of another process.
        (1_040, 0, READY_THREAD, readied(24)),
        (1_040, 0, THREAD_DC_START, started(10, 24, "")),
        (1_050, 0, READY_THREAD, readied(25)),
        (1_050, 0, THREAD_DC_START, started(11, 25, "")),
    ]);
    let said: Vec<String> = waits
        .long_blocks
        .iter()
        .map(|wait| blocked(&waits, wait))
        .collect();
    assert_eq!(
        said,
        [
            r#"a.exe 10 thread 1 "" blocked since before the trace began, with no known start, to 00:00:01.010000, woken by ? 0 thread 0 """#,
            r#"a.exe 10 thread 24 "" blocked since before the trace began, with no known start, to 00:00:01.040000, woken by a.exe 10 thread 23 """#,
        ]
    );
    assert_eq!(
        cut(&waits, 2),
        ["ready and not run since before the trace began, with no known start, to 00:00:01.020000"]
    );
    assert_eq!(
        cut(&waits, 22),
        ["no switch in the trace, in which it started"]
    );
    assert_eq!(cut(&waits, 23), [""; 0]);
}

/// A report about a thread names each that had no switch at all, and lists an open wait
/// that is as long as it asks and overlaps its window.
#[test]
fn a_report_lists_the_cut_waits_it_asks_for() {
    let mut waits = cut_trace(&[
        (1_000, 0, CSWITCH, switched(1, 0)),
        (1_000, 0, CSWITCH, switched(2, 0)),
        (1_400, 0, CSWITCH, switched(0, 1)),
        (1_401, 0, CSWITCH, switched(0, 2)),
    ]);
    let about = |waits: &Waits, thread: u32| -> Vec<Option<i64>> {
        let cuts = waits.cuts(&format!("a.exe:#{thread}"));
        cuts.into_iter().map(|(from, _)| from).collect()
    };
    assert_eq!(about(&waits, 1), [None, Some(14_000_000)]);
    assert_eq!(about(&waits, 2), [None]);
    assert_eq!(
        waits.cuts("a.exe:#3"),
        [(
            None,
            r#"a.exe 10 thread 3 "": no switch in the trace: what it was doing began before it, with no known start"#.to_owned()
        )]
    );
    waits.long_blocked = 0;
    waits.window = parse_clock("00:00:01.3").zip(parse_clock("00:00:01.4005"));
    assert_eq!(about(&waits, 1), [Some(14_000_000)]);
    assert_eq!(about(&waits, 2), [None; 0]);
}

/// A stack walk's payload: the event's time, the process and thread walked, and
/// the addresses.
fn walked(at: u64, thread: u32, addresses: &[u64]) -> Vec<u8> {
    let mut data = at.to_le_bytes().to_vec();
    data.extend(10_u32.to_le_bytes());
    data.extend(thread.to_le_bytes());
    data.extend(addresses.iter().flat_map(|address| address.to_le_bytes()));
    data
}

/// The address of a kernel frame.
const KERNEL: u64 = collect::KERNEL_SPACE + 0x10;

/// `--stacks` joins the user part of each readying's walk to its kernel part, though
/// another comes between them, it is logged on another processor or two readyings
/// have one time, so that two callers of one kernel function are two rows.
#[test]
fn a_readyings_stack_has_its_user_part() {
    let _dbghelp = symbols::DBGHELP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut waits = Waits {
        stack_target: Some("a.exe:*".to_owned()),
        ..Waits::default()
    };
    waits.images.insert(10, "a.exe".to_owned());
    waits.process_of.insert((1, 0), 10);
    for (at, processor, waker) in [(100_u32, 0, 7), (100, 1, 8), (200, 0, 7), (200, 0, 7)] {
        waits.thread_event(READY_THREAD, &readied(1), i64::from(at), processor);
        waits.stack_walk(processor, &walked(u64::from(at), waker, &[KERNEL]));
    }
    waits.stack_walk(2, &walked(200, 7, &[0x70]));
    waits.stack_walk(2, &walked(100, 8, &[0x80]));
    waits.stack_walk(2, &walked(100, 7, &[0x70]));
    // A walk of no event asked for.
    waits.stack_walk(2, &walked(300, 7, &[0x90]));
    let row = |user: &str| {
        let frames = ["in a.exe 10", "0xffff800000000010", user];
        frames.map(str::to_owned).to_vec()
    };
    assert_eq!(
        readied_from(&waits, &mut symbols::Symbols::new(Vec::new(), None)),
        HashMap::from([(row("0x70"), 3), (row("0x80"), 1)])
    );
}

/// A timeline's waits and samples have both parts of their stacks too, each its own,
/// and a wait's stack is only its own thread's.
#[test]
fn the_stacks_of_waits_and_samples_have_their_user_parts() {
    let mut waits = Waits {
        blocked_target: Some("a.exe:*".to_owned()),
        sample_target: Some("a.exe:*".to_owned()),
        ..Waits::default()
    };
    waits.images.insert(10, "a.exe".to_owned());
    waits.process_of.insert((1, 0), 10);
    let mut sample = 0_u64.to_le_bytes().to_vec();
    sample.extend(1_u32.to_le_bytes());
    waits.thread_event(CSWITCH, &switched(0, 1), 100, 0);
    waits.thread_event(READY_THREAD, &readied(1), 200, 0);
    waits.stack_walk(0, &walked(200, 7, &[KERNEL]));
    waits.thread_event(CSWITCH, &switched(1, 0), 300, 0);
    waits.stack_walk(0, &walked(300, 1, &[KERNEL + 1]));
    waits.sample(&sample, 400);
    waits.stack_walk(0, &walked(400, 1, &[KERNEL + 2]));
    for (at, thread, user) in [(400, 1, 0x40), (200, 7, 0x20), (300, 1, 0x30)] {
        waits.stack_walk(1, &walked(at, thread, &[user]));
    }
    waits.thread_event(CSWITCH, &switched(0, 1), 500, 0);
    waits.thread_event(READY_THREAD, &readied(1), 600, 0);
    waits.thread_event(CSWITCH, &switched(1, 0), 700, 0);
    waits.stack_walk(0, &walked(700, 9, &[KERNEL]));

    let addresses = |stack: usize| waits.walks[stack].addresses.clone();
    let of_waits: Vec<_> = waits
        .long_blocks
        .iter()
        .map(|wait| [wait.wait_stack, wait.ready_stack].map(|stack| stack.map(addresses)))
        .collect();
    assert_eq!(
        of_waits,
        [
            [Some(vec![KERNEL + 1, 0x30]), Some(vec![KERNEL, 0x20])],
            [None, None]
        ]
    );
    let of_samples: Vec<_> = waits
        .sampled
        .iter()
        .map(|sample| (sample.taken, addresses(sample.stack)))
        .collect();
    assert_eq!(of_samples, [(400, vec![KERNEL + 2, 0x40])]);
}

/// The address of a function `program` exports, a little past its start as
/// a return address is, with the base it is mapped at, unrun, for the test's
/// life.
fn inside_export(program: &Path, export: PCSTR) -> (u64, u64) {
    let wide: Vec<u16> = program
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: a NUL-terminated path alive across the call, which maps the
    // program without running any of it.
    let module =
        unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, DONT_RESOLVE_DLL_REFERENCES) }
            .expect("the program is mapped");
    // SAFETY: a mapped module and a NUL-terminated name.
    let function = unsafe { GetProcAddress(module, export) }.expect("it is exported");
    (function as usize as u64 + 8, module.0 as usize as u64)
}

/// The frame `address` reads as in a report, in an image loaded at `base`.
fn frame(address: u64, base: u64, path: &str) -> String {
    const PROCESS: u32 = 10;
    let mut waits = Waits::default();
    waits
        .modules
        .insert(PROCESS, vec![(base, 0x1000_0000, "image".to_owned())]);
    waits.paths.insert((PROCESS, base), format!(r"\??\{path}"));
    waits.function(
        &mut symbols::Symbols::new(Vec::new(), None),
        PROCESS,
        address,
    )
}

/// A frame reads as `module!function` when debug information says the
/// function holds the address, and as `module near symbol` when only an
/// export is known, which may be another function's name. The export is of a
/// program of ours copied without its PDB, because a system DLL on Windows
/// on Arm is an ARM64X image, which `DbgHelp` does not load without its PDB.
/// Run `cargo verbatim-build` first.
#[test]
fn a_frame_named_only_from_an_export_says_so() {
    let _dbghelp = symbols::DBGHELP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let program = std::env::current_exe().expect("this program's path");
    let built = program
        .ancestors()
        .map(|folder| folder.join("verbatim-synth-host.exe"))
        .find(|host| host.exists())
        .unwrap_or_else(|| {
            panic!(
                "no verbatim-synth-host.exe above {}: run `cargo verbatim-build` first",
                program.display()
            )
        });
    let folder = TempFolder::new("export-without-a-pdb");
    let copy = folder.join("host.exe");
    std::fs::copy(&built, &copy).expect("the host is copied");
    let (address, base) = inside_export(&built, s!("espeak_Initialize"));
    assert_eq!(
        frame(address, base, &copy.display().to_string()),
        "image near espeak_Initialize"
    );

    // SAFETY: no name is this program's own module.
    let own = unsafe { GetModuleHandleW(PCWSTR::null()) }.expect("this program's module");
    let here: fn(u64, u64, &str) -> String = frame;
    let named = frame(
        here as usize as u64 + 8,
        own.0 as usize as u64,
        &program.display().to_string(),
    );
    assert!(
        named.starts_with("image!") && named.ends_with("::tests::frame"),
        "{named}"
    );
}

/// A third-party function, known only from its public symbol, reads as a
/// Rust path without its hash. The one here is of a crate that the
/// development build gives no debug information.
#[test]
fn a_third_party_frame_reads_as_a_rust_path() {
    let _dbghelp = symbols::DBGHELP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: no name is this program's own module.
    let own = unsafe { GetModuleHandleW(PCWSTR::null()) }.expect("this program's module");
    let program = std::env::current_exe().expect("this program's path");
    let there: fn(&'static str) -> rustc_demangle::Demangle<'static> = rustc_demangle::demangle;
    assert_eq!(
        frame(
            there as usize as u64 + 8,
            own.0 as usize as u64,
            &program.display().to_string(),
        ),
        "image near rustc_demangle::demangle"
    );
}

/// Only a Rust symbol is decoded, with the underscore `DbgHelp` strips or
/// without it; any other name stays as it is.
#[test]
fn a_name_that_is_not_rusts_stays_as_it_is() {
    for (given, read) in [
        ("RNvCs4N0uRT1ASwB_5third5enter", "third::enter"),
        ("_RNvCs4N0uRT1ASwB_5third5enter", "third::enter"),
        (
            "RNvNtCs4N0uRT1ASwB_5third5inner6nested",
            "third::inner::nested",
        ),
        ("RtlUserThreadStart", "RtlUserThreadStart"),
        ("ReadFile", "ReadFile"),
        ("main", "main"),
        ("app::show", "app::show"),
        (
            "wxSafeCall<void,<lambda_3adaf8645b6f24e7>>",
            "wxSafeCall<void,<lambda_3adaf8645b6f24e7>>",
        ),
    ] {
        assert_eq!(
            symbols::Name::new(given, 10, 0, 8),
            symbols::Name::Near(read.to_owned())
        );
        assert_eq!(
            symbols::Name::new(given, 5, 16, 8),
            symbols::Name::Function(read.to_owned())
        );
    }
}

/// A public symbol has no size, so it never names a function for certain,
/// and neither does a function that ends before the address, whose place an
/// undescribed one took.
#[test]
fn a_name_is_sure_only_inside_a_described_function() {
    let name = |tag, size, displacement| symbols::Name::new("f", tag, size, displacement);
    let function = symbols::Name::Function("f".to_owned());
    let near = symbols::Name::Near("f".to_owned());
    assert_eq!(name(5, 16, 15), function);
    assert_eq!(name(5, 16, 16), near);
    assert_eq!(name(10, 0, 15), near);
    assert_eq!(name(10, 1776, 23), near);
}
