//! The ring's costs that need no desktop (`docs/design/trace.md`, "6.
//! Cost"): a line's append on the writing thread, a section's copy, and the
//! memory a wrapped ring keeps resident, over a product-sized section.
//! Run in a release build, alone:
//!
//! `cargo test --release -p verbatim-process --lib measure_a_rings_costs -- --ignored --nocapture`

use std::num::{NonZeroU32, NonZeroU64};
use std::time::Instant;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::ring::{SLOT_BYTES, copy, ring};
use verbatim_recording::start::Start;
use verbatim_recording::utf16::Utf16;
use verbatim_win32::section::Section;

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
    #[expect(
        clashing_extern_declarations,
        reason = "the segments' test reads the same counters into its own record of one layout"
    )]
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

/// The percentile `p` of sorted `times`, in nanoseconds.
fn percentile(times: &[u64], p: usize) -> u64 {
    times[(times.len() - 1) * p / 100]
}

/// Prints the percentiles of `times`, unsorted, as microseconds, and where
/// the slowest came.
fn report(what: &str, times: &mut [u64]) {
    let slowest = (0..times.len()).max_by_key(|&k| times[k]).unwrap();
    println!("{what}: the slowest is line {slowest}");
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

#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn measure_a_rings_costs() {
    let before = working_set();
    let section = Section::new(RING_BYTES).unwrap();
    let view = section.map().unwrap();
    let (sink, store) = ring(section.map().unwrap(), SLOT_BYTES).unwrap();
    let clock = std::sync::atomic::AtomicU64::new(1);
    let recorder = Recorder::start(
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
        Box::new(move || clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
    )
    .unwrap();
    let message = Message {
        name: "Untitled - Notepad",
        role: 50_032,
        states: [1_048_576, 0, 7, 3],
        value: "the quick brown fox jumps over the lazy dog",
    };
    let lines = 1_500_000_usize;
    let mut first_lap = Vec::new();
    let mut lapped = Vec::with_capacity(lines);
    let mut wrapped = false;
    for step in 0..lines {
        let started = Instant::now();
        if step % 2 == 0 {
            recorder.clock(u64::try_from(step).unwrap());
        } else {
            let _stamped = recorder.send(&message);
        }
        let took = u64::try_from(started.elapsed().as_nanos()).unwrap();
        if !wrapped {
            // The ring's `reserved` word passes the ring's capacity at its
            // first wrap; the section's size bounds it.
            let reserved = view.words()[2].load(std::sync::atomic::Ordering::Relaxed);
            wrapped = reserved > u64::try_from(RING_BYTES).unwrap();
        }
        if wrapped {
            lapped.push(took);
        } else {
            first_lap.push(took);
        }
    }
    assert!(wrapped, "the ring wrapped");
    let resident = working_set();
    report("append, first lap (pages first touched)", &mut first_lap);
    report("append, after the first wrap", &mut lapped);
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
        "working set: {} MiB before the section, {} MiB once wrapped",
        before >> 20,
        resident >> 20
    );
}
