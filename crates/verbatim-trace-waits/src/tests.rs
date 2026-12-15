//! The selectors, the windows and the reports, over made events.

use super::*;
use crate::collect::{CSWITCH, READY_THREAD, THREAD_END, THREAD_START};
use crate::report::{adjust_reason, thread_state, wait_reason, woken_by};

/// `--wakers verbatim-outpost.exe:<name>` takes that process's threads
/// of that name, and an empty name its unnamed threads, as
/// `books/dev/src/how-to/measuring.md` ("Measuring performance") documents.
#[test]
fn a_process_waker_selector_takes_that_process_named_and_unnamed_threads() {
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
}

/// `<process.exe>:#<thread id>` takes the one thread of that id in a
/// process of that image, unnamed threads included, as
/// `books/dev/src/how-to/measuring.md` ("Measuring performance") documents.
#[test]
fn a_thread_id_selector_takes_that_thread_alone() {
    let mut waits = Waits::default();
    waits.images.insert(10, "verbatim-outpost.exe".to_owned());
    waits.images.insert(20, "verbatim.exe".to_owned());
    // Threads 1 and 2 are unnamed outpost threads, 3 a named one of
    // verbatim.exe.
    for (thread, process) in [(1, 10), (2, 10), (3, 20)] {
        waits.process_of.insert((thread, 0), process);
    }
    waits.names.insert((3, 0), "main".to_owned());
    let taken = |target: &str| -> Vec<u32> {
        [1, 2, 3]
            .into_iter()
            .filter(|&thread| waits.targets((thread, 0), target))
            .collect()
    };

    assert_eq!(taken("verbatim-outpost.exe:#2"), vec![2]);
    assert_eq!(taken("verbatim.exe:#3"), vec![3]);
    assert_eq!(taken("verbatim.exe:#2"), Vec::<u32>::new());
}

/// `--timeline` reads its times as the logs give them and keeps what
/// overlaps its window, whatever the trace's date, as
/// `books/dev/src/reference/crates/verbatim-trace-waits.md` documents.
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

    assert!(waits.in_window(at("21:37:09.400"), at("21:37:09.426")));
    assert!(waits.in_window(at("21:37:09.438"), at("21:37:09.438")));
    assert!(!waits.in_window(at("21:37:09.400"), at("21:37:09.424")));
    assert!(!waits.in_window(at("21:37:09.440"), at("21:37:09.500")));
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
    // an unwait boost of 2, and blocks on a queue at priority 15.
    let mut switch_in = [9_u32.to_le_bytes(), 0_u32.to_le_bytes()].concat();
    switch_in.extend([15, 0, 1, 0, 0, 0, 0, 0]);
    let mut ready = 8_u32.to_le_bytes().to_vec();
    ready.extend([1, 2, 0, 0]);
    let mut switch_out = [0_u32.to_le_bytes(), 9_u32.to_le_bytes()].concat();
    switch_out.extend([0, 15, 0, 0, 15, 1, 5, 0]);
    waits.thread_event(CSWITCH, &switch_in, at("10:00:00.0010"), 3);
    waits.thread_event(READY_THREAD, &ready, at("10:00:00.0012"), 3);
    waits.thread_event(CSWITCH, &switch_out, at("10:00:00.0014"), 3);
    waits.thread_event(READY_THREAD, &ready, at("10:00:00.0030"), 3);

    let kept: Vec<String> = waits
        .scheduled
        .iter()
        .map(|event| match *event {
            Scheduled::Switch {
                processor,
                new,
                old,
                new_priority,
                old_priority,
                previous_c_state,
                wait_reason: reason,
                old_state,
                ..
            } => format!(
                "{processor} {} {} {new_priority} {old_priority} C{previous_c_state} {} {}",
                old.0,
                new.0,
                wait_reason(reason),
                thread_state(old_state)
            ),
            Scheduled::Ready {
                processor,
                thread,
                waker,
                reason,
                increment,
                ..
            } => format!(
                "{processor} ready {} by {} {} {increment}",
                thread.0,
                waker.0,
                adjust_reason(reason)
            ),
        })
        .collect();
    assert_eq!(
        kept,
        [
            "3 0 9 15 0 C1 Executive Initialized",
            "3 ready 8 by 9 unwait boost 2",
            "3 9 0 0 15 C0 WrQueue Waiting",
        ]
    );
}

/// `<process.exe>:*` takes every thread of a process of that image,
/// named or not, as `--blocked notepad.exe:*` is used
/// (`books/dev/src/reference/crates/verbatim-trace-waits.md`).
#[test]
fn a_star_selector_takes_every_thread_of_that_image() {
    let mut waits = Waits::default();
    waits.images.insert(10, "notepad.exe".to_owned());
    waits.images.insert(20, "verbatim.exe".to_owned());
    // Threads 1 and 2 are Notepad's, one named; 3 is verbatim.exe's.
    for (thread, process) in [(1, 10), (2, 10), (3, 20)] {
        waits.process_of.insert((thread, 0), process);
    }
    waits
        .names
        .insert((2, 0), "DWM Compositor Thread".to_owned());
    let taken: Vec<u32> = [1, 2, 3]
        .into_iter()
        .filter(|&thread| waits.targets((thread, 0), "notepad.exe:*"))
        .collect();

    assert_eq!(taken, vec![1, 2]);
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
