//! The ring's costs that need no desktop
//! (`books/dev/src/reference/performance/core.md`, "A line of a process's log"
//! and "Dumps"): a line's append on the writing thread, a section's copy, and
//! the memory a wrapped ring keeps resident, over a product-sized section; and a
//! line's while the ring is copied to a file. Run in a release build, alone:
//!
//! `cargo test --release -p verbatim-process --lib measure_a_rings_costs -- --ignored --nocapture`

use std::num::{NonZeroU32, NonZeroU64};
use std::time::{Duration, Instant};
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::ring::{RingReader, SLOT_BYTES, SLOTS, copy, ring};
use verbatim_recording::start::Start;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;
use verbatim_win32::section::Section;

use super::copier::Copier;
use super::trace::RING_BYTES;

/// A hand-off's content of about the size of a reader's message.
#[derive(serde::Serialize)]
struct Message {
    name: &'static str,
    role: u32,
    states: [u64; 4],
    value: &'static str,
}

/// This process's working set, in bytes.
fn working_set() -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryCounters {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        rest: [usize; 6],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut MemoryCounters, size: u32)
        -> i32;
    }
    let mut counters = MemoryCounters {
        size: u32::try_from(size_of::<MemoryCounters>()).unwrap(),
        ..MemoryCounters::default()
    };
    // SAFETY: the pseudo handle of the current process needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the counters are a writable struct of the size given.
    let ok = unsafe { K32GetProcessMemoryInfo(process, &raw mut counters, counters.size) };
    assert_ne!(ok, 0);
    counters.working_set
}

/// The calling thread's processor cycles so far, which stop while the
/// thread is descheduled.
fn thread_cycles() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    // SAFETY: the pseudo handle of the current thread needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: `cycles` is writable.
    let ok = unsafe { QueryThreadCycleTime(thread, &raw mut cycles) };
    assert_ne!(ok, 0);
    cycles
}

/// The calling thread's processor cycles per microsecond, from a spin of
/// 100 ms.
fn cycles_per_us() -> u64 {
    let cycles = thread_cycles();
    let started = Instant::now();
    while started.elapsed().as_millis() < 100 {}
    let us = u64::try_from(started.elapsed().as_micros()).unwrap();
    (thread_cycles() - cycles) / us
}

/// The percentile `p` of sorted `times`, in nanoseconds.
fn percentile(times: &[u64], p: usize) -> u64 {
    times[(times.len() - 1) * p / 100]
}

/// Prints the percentiles of `times`, unsorted, as microseconds, and where
/// the slowest came with its time on the processor, from `cycles`, the
/// thread's cycles over each time's window, at `per_us`: far less than
/// its time when the thread was descheduled.
fn report(what: &str, times: &mut [u64], cycles: &[u64], per_us: u64) {
    let slowest = (0..times.len()).max_by_key(|&k| times[k]).unwrap();
    println!(
        "{what}: the slowest is line {slowest}, {} us of it on the processor",
        cycles[slowest] / per_us
    );
    times.sort_unstable();
    #[expect(clippy::cast_precision_loss, reason = "a figure a person reads")]
    let ms = |ns: u64| ns as f64 / 1000.0;
    println!(
        "{what}: {} lines, p50 {:.2} us, p99 {:.2} us, max {:.2} us",
        times.len(),
        ms(percentile(times, 50)),
        ms(percentile(times, 99)),
        ms(times[times.len() - 1]),
    );
}

/// The message each measured hand-off holds.
const MESSAGE: Message = Message {
    name: "Untitled - Notepad",
    role: 50_032,
    states: [1_048_576, 0, 7, 3],
    value: "the quick brown fox jumps over the lazy dog",
};

/// A recorder over the ring in `section`.
fn recorder_over(section: &Section) -> Recorder {
    let (sink, store) = ring(section.map().unwrap(), SLOT_BYTES).unwrap();
    let clock = std::sync::atomic::AtomicU64::new(1);
    Recorder::start(
        Box::new(sink),
        Box::new(store),
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        &Header {
            version: VERSION,
            commit: "measure".to_owned(),
            profile: Profile::Release,
            windows: Windows {
                build: 1,
                revision: 0,
                display_version: Utf16::from("measure"),
                uia_core: Utf16::from("measure"),
            },
            frequency: NonZeroU64::MIN,
            offset: 0,
            video: VideoStart::None,
        },
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("measure.exe"),
            created: 1,
            start: Start::Unreplayed,
        },
        ThreadStart {
            name: Some("measure".to_owned()),
            role: ThreadRole::Named("measure".to_owned()),
            apartment: Apartment::None,
        },
        (
            Box::new(move || clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            || Apartment::None,
        ),
    )
    .unwrap()
}

/// The median time of a line, short, of a [`Message`] and a take, in batches of 32
/// about as far apart as a flood's, without a copier and with the product's.
#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn measure_a_line_while_it_is_copied() {
    const BOUND: Duration = Duration::from_secs(10);
    let folder = TempFolder::new("measure-copied");
    for copied in [false, true] {
        let section = Section::new(RING_BYTES).unwrap();
        let recorder = recorder_over(&section);
        let copier = copied.then(|| {
            let view = RingReader::of(section.map().unwrap()).unwrap();
            Copier::start(view, folder.path(), LogId::Guardian).unwrap()
        });
        // The ring is written before any time is taken, in steps its copier
        // keeps up with.
        for step in 0..900_000 {
            recorder.clock(step);
            if step % 90_000 == 0 {
                assert!(copier.as_ref().is_none_or(|copier| copier.finish(BOUND)));
            }
        }
        let mut times = [Vec::new(), Vec::new(), Vec::new()];
        for batch in 0..9_000 {
            let paced = Instant::now();
            while paced.elapsed() < Duration::from_micros(640) {}
            let taken = if batch % 3 == 2 { 32 } else { 0 };
            let sent: Vec<_> = (0..taken)
                .map(|step| recorder.send(Route::CoreInbox, step))
                .collect();
            let started = Instant::now();
            match batch % 3 {
                0 => (0..32).for_each(|step| recorder.clock(step)),
                1 => (0..32).for_each(|_| {
                    let _stamped = recorder.send(Route::CoreInbox, &MESSAGE);
                }),
                _ => sent.into_iter().for_each(|sent| {
                    let _taken = recorder.take(sent);
                }),
            }
            times[batch % 3].push(u64::try_from(started.elapsed().as_nanos()).unwrap() / 32);
        }
        for (what, times) in ["short", "message", "take"].into_iter().zip(&mut times) {
            times.sort_unstable();
            println!("copied {copied}, {what}: {} ns", percentile(times, 50));
        }
        assert!(copier.is_none_or(|copier| copier.ended().is_none()));
    }
}

#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn measure_a_rings_costs() {
    let lines = 1_500_000_usize;
    // The times, every page written before the first reading of the working
    // set, so that the figure counts the ring's pages alone.
    let mut times = vec![u64::MAX; lines];
    let before = working_set();
    let section = Section::new(RING_BYTES).unwrap();
    let view = section.map().unwrap();
    let recorder = recorder_over(&section);
    // The ring's capacity: the section less its start region, which ends
    // at the byte `start_end`, the header's second word, names, and its
    // panic slots.
    let start_end = view.words()[1].load(std::sync::atomic::Ordering::Relaxed);
    let capacity = u64::try_from(RING_BYTES - SLOTS * SLOT_BYTES).unwrap() - start_end;
    let per_us = cycles_per_us();
    // Each window's thread cycles, read outside the timed window but
    // around it, so they overcount it by two reads.
    let mut cycles = vec![u64::MAX; lines];
    let mut wrapped_at = None;
    for (step, time) in times.iter_mut().enumerate() {
        let cycles_before = thread_cycles();
        let started = Instant::now();
        if step % 2 == 0 {
            recorder.clock(u64::try_from(step).unwrap());
        } else {
            let _stamped = recorder.send(Route::CoreInbox, &MESSAGE);
        }
        *time = u64::try_from(started.elapsed().as_nanos()).unwrap();
        cycles[step] = thread_cycles() - cycles_before;
        // The ring's `reserved` word, an absolute offset into the ring,
        // passes its capacity at its first wrap.
        if wrapped_at.is_none()
            && view.words()[2].load(std::sync::atomic::Ordering::Relaxed) > capacity
        {
            wrapped_at = Some(step);
        }
    }
    let resident = working_set();
    let wrapped_at = wrapped_at.expect("the ring wrapped");
    let (first_lap, lapped) = times.split_at_mut(wrapped_at);
    let (first_cycles, lapped_cycles) = cycles.split_at(wrapped_at);
    report(
        "append, first lap (pages first touched)",
        first_lap,
        first_cycles,
        per_us,
    );
    report(
        "append, after the first wrap",
        lapped,
        lapped_cycles,
        per_us,
    );
    let mut copies = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let image = copy(view.words());
        copies.push(u64::try_from(started.elapsed().as_nanos()).unwrap());
        drop(image);
    }
    copies.sort_unstable();
    println!(
        "copy of a {} MiB section: 20 runs, median {} us, max {} us",
        RING_BYTES >> 20,
        percentile(&copies, 50) / 1000,
        copies[copies.len() - 1] / 1000
    );
    println!(
        "working set: {} MiB before the section, {} MiB once wrapped, {} MiB the ring's",
        before >> 20,
        resident >> 20,
        resident.saturating_sub(before) >> 20
    );
}
