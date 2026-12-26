//! `verbatim-trace-waits`: how long threads waited to run, from a WPR trace
//! of the CPU's scheduling (`cargo xtask trace start|stop`), run by `cargo
//! xtask trace waits <trace.etl> [process.exe ...]`.
//!
//! A change's measurement asks, for
//! each slow hand-off, whether the thread that should have taken it was ready
//! and not run, and checks that raised thread priorities never keep
//! Verbatim's own GUI thread, or the foreground application's, waiting.
//! This reads the kernel's thread events from the trace with Windows' event
//! consumer, which needs no elevation for a trace file:
//!
//! - a thread becomes ready when a `ReadyThread` event names it, or when a
//!   context switch takes the processor from it while it is still ready
//!   (pre-empted);
//! - it runs when a context switch gives it the processor; the time between
//!   is one ready wait.
//!
//! It prints, for every thread of the processes named (by default
//! `verbatim-guardian.exe`, `verbatim-core-rewrite.exe`,
//! `verbatim-outpost-rewrite.exe`, `verbatim-listener-rewrite.exe` and
//! `verbatim-synth-host.exe`),
//! its process, id and name, how many times it was woken (readied from a
//! wait), its time on a processor (from a context switch giving it one to
//! the next taking it away, so a thread already running when the trace
//! began is counted from its first switch), how many ready waits it had, their median,
//! 99.9th percentile and maximum in milliseconds, and how many were over 1,
//! 10 and 100 ms. With `--wakers <thread name>` (or
//! `<process.exe>:<thread name>`, as for `--stacks` below) it reports
//! instead, for the threads it names, which threads woke them after they had waited
//! blocked, not ready, for half a millisecond or more, and how long they
//! had waited: the waking thread is the one running on the processor that
//! logged the ready event, known from the context switches.
//! With `--stacks <thread name>` (or `<process.exe>:<thread name>` for
//! that process's threads of that name, an empty name for those without one,
//! or `<process.exe>:#<thread id>` for one thread by its id)
//! it reports the stacks the trace recorded
//! where those threads were readied, each frame named as its function (as
//! `symbols.rs` reads it; `module near symbol` when the function may be
//! another one) or else as a module and offset, the most frequent first: the code that woke them,
//! which names the cause even when the readying thread is an interrupt's.
//! `--symbol-server` fetches system images' PDBs from Microsoft's public
//! symbol server for both reports (`server.rs`).
//! With `--samples <thread name>` (named the same way) it reports the CPU
//! samples the trace took of those threads (the CPU profile samples every
//! processor each millisecond): how many, and for each module how many
//! were running in it and how many had it anywhere on their stack, which
//! says where their processor time went.
//! With `--blocked <thread name>` (named the same way, or
//! `<process.exe>:*` for every thread of that image) it reports each
//! blocked wait of those threads of 100 ms or more (or of the milliseconds
//! given after the thread), in order: when it
//! began and ended (UTC), the thread that woke it, the stack the thread
//! waited on (recorded when it was switched back in) and the stack that
//! readied it, which says what a stalled thread, such as an application's
//! UI thread, was waiting for.
//! With `--timeline <thread> <from> <to>` (named the same way, the times
//! UTC times of day as the logs give them) it reports, in time order, what
//! those threads did between the two times: each blocked wait that
//! overlaps the window, however short, as `--blocked` reports one, and each
//! CPU sample of them in it with its stack, which together say whether a
//! thread was waiting, and on what, or running, and in what.
//! With `--schedule <from> <to>` (UTC times of day, as for `--timeline`)
//! it reports every context switch and readying in that window, of any
//! thread on any processor, in time order: for a switch, the thread leaving
//! and the one taking the processor, their priorities, why the one leaving
//! left, and the idle state the processor came out of; for a readying, the
//! thread readied, the thread that readied it, and the priority boost it
//! was given. Together they say why a thread that was readied did not run
//! at once: what held its processor, or which processor had to wake.
//! Names come from the thread events (`SetThreadDescription`,
//! which Rust's named threads set); a process is named by the `.exe` image
//! the trace saw loaded in it.
//!
//! Tier: tool, a binary with no library API, run by `cargo xtask trace waits <trace.etl> [process.exe ...]`. It reads a Windows Performance Recorder trace of the CPU's scheduling through Windows' event consumer (`OpenTraceW` and `ProcessTrace`), which needs no elevation for a trace file, and attributes a slow hand-off to a thread that was ready and not run. Its reports are those its argument parsing declares.
//!
//! - Windows reuses an ended thread's id, so the next start with that id is counted as a new thread, with its own name and figures.
//! - A wait's stacks are joined from two walks of the same thread with the same event time, the kernel's logged with the event and the user frames later.
//! - Symbols come through `DbgHelp` from the images' own folders; `--symbol-server`, off by default, fetches PDBs from Microsoft's public symbol server into a cache (`server.rs`).
//! - The event layouts it reads are the kernel's documented ones on 64-bit Windows, written as offsets in the code.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// A developer's tool, never shipped or run by Verbatim, held to the
// test code's rules.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used,
    unsafe_code
)]

mod collect;
mod report;
mod server;
mod stacks;
mod symbols;

use std::collections::{HashMap, HashSet};
use std::process::ExitCode;

use collect::{LONG_BLOCKED_MS, LongWait, Scheduled, read};
use report::{
    report, report_blocked, report_by_name, report_samples, report_schedule, report_stacks,
    report_timeline, report_wakers,
};
use stacks::symbol_options;

/// A thread as the reports count it: its id, and how many threads with
/// that id ended before it started, since Windows reuses an ended thread's
/// id and the new thread must not inherit the old one's figures or name.
type ThreadKey = (u32, u32);

/// Everything read from the trace.
#[derive(Default)]
struct Waits {
    /// How many threads of each id have started after an earlier one with
    /// that id ended: the second half of the id's current [`ThreadKey`].
    generation: HashMap<u32, u32>,
    /// The ids whose thread ended: their next start is a new thread.
    ended: HashSet<u32>,
    /// When each ready thread became ready, in 100-nanosecond units.
    ready_since: HashMap<u32, i64>,
    /// Each thread's ready waits, in 100-nanosecond units.
    by_thread: HashMap<ThreadKey, Vec<i64>>,
    /// How many times each thread was readied from a wait: its wake-ups.
    woken: HashMap<ThreadKey, usize>,
    /// When each running thread was given its processor, and each thread's
    /// time on a processor, in 100-nanosecond units.
    on_cpu_since: HashMap<u32, i64>,
    cpu: HashMap<ThreadKey, i64>,
    /// Each thread's process.
    process_of: HashMap<ThreadKey, u32>,
    /// Each thread's name, when it has one.
    names: HashMap<ThreadKey, String>,
    /// Each process's executable's file name, lowercased.
    images: HashMap<u32, String>,
    /// When each blocked thread was switched out, in 100-nanosecond units.
    blocked_since: HashMap<u32, i64>,
    /// Each blocked wait of half a millisecond or more: the thread, the
    /// thread that readied it, and how long it was blocked.
    wakes: Vec<(ThreadKey, ThreadKey, i64)>,
    /// The thread running on each processor, by its index, from the
    /// context switches: the thread that readies another, since a ready
    /// event does not name it.
    running: HashMap<u16, u32>,
    /// The thread name whose readying stacks are collected, if any.
    stack_target: Option<String>,
    /// Processors whose next stack walk is a collected readying's.
    stack_pending: HashSet<u16>,
    /// The readying stacks collected, each as its process and return
    /// addresses, innermost first, and how many times each.
    stacks: HashMap<(u32, Vec<u64>), usize>,
    /// Each process's loaded images: base, size and file name; the
    /// kernel's under process 0.
    modules: HashMap<u32, Vec<(u64, u64, String)>>,
    /// The thread name whose CPU samples are collected, if any.
    sample_target: Option<String>,
    /// Sampled threads whose next stack walk is their sample's.
    sample_pending: HashSet<u32>,
    /// How many samples were taken, and in which module each was running.
    samples: usize,
    sampled_in: HashMap<String, usize>,
    /// How many samples had each module anywhere on their stack.
    sampled_under: HashMap<String, usize>,
    /// Each collected sample's stack: its process and return addresses,
    /// innermost first.
    sample_stacks: Vec<(u32, Vec<u64>)>,
    /// Each image's path on its device, by its process (0 for the
    /// kernel's) and base.
    paths: HashMap<(u32, u64), String>,
    /// The thread name whose long blocked waits are collected, if any.
    blocked_target: Option<String>,
    /// The long blocked waits collected.
    long_blocks: Vec<LongWait>,
    /// Threads woken from a long wait whose next switch in records the
    /// stack they waited on, with the wait's index.
    awaiting_switch_in: HashMap<u32, usize>,
    /// Processors whose next stack walk belongs to a long wait: its index,
    /// and whether it is the waiting stack (else the readying one).
    long_wait_pending: HashMap<u16, (usize, bool)>,
    /// The user parts still to come of those walks, by the thread walked
    /// and the event's time as the walk gives it.
    long_wait_user_part: HashMap<(u32, u64), (usize, bool)>,
    /// The shortest blocked wait `--blocked` reports, in 100-nanosecond
    /// units.
    long_blocked: i64,
    /// The window `--timeline` reports, as times of day (UTC) in
    /// 100-nanosecond units: blocked waits and samples outside it are not
    /// kept.
    window: Option<(i64, i64)>,
    /// When each sampled thread's pending sample was taken.
    sample_time: HashMap<u32, i64>,
    /// When each collected sample was taken, and its thread, in the order
    /// of `sample_stacks`.
    sample_taken: Vec<(i64, ThreadKey)>,
    /// The user parts still to come of collected samples' walks, by the
    /// thread walked and the event's time as the walk gives it: the
    /// sample's index in `sample_stacks`.
    sample_user_part: HashMap<(u32, u64), usize>,
    /// The window `--schedule` reports, as times of day (UTC) in
    /// 100-nanosecond units, and every context switch and readying in it,
    /// of any thread on any processor.
    schedule_window: Option<(i64, i64)>,
    scheduled: Vec<Scheduled>,
}

/// The time of day (UTC) of a trace time, both in 100-nanosecond units.
fn of_day(units: i64) -> i64 {
    units.rem_euclid(864_000_000_000)
}

/// A time of day as the logs give it, `HH:MM:SS.ffffff` (UTC), in
/// 100-nanosecond units.
fn parse_clock(text: &str) -> Option<i64> {
    let (hms, fraction) = text.split_once('.').unwrap_or((text, "0"));
    let mut parts = hms.split(':').map(str::parse::<i64>);
    let (hours, minutes, seconds) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    let digits: String = fraction
        .chars()
        .chain(std::iter::repeat('0'))
        .take(7)
        .collect();
    Some(((hours * 60 + minutes) * 60 + seconds) * 10_000_000 + digits.parse::<i64>().ok()?)
}

/// The window of the two times of day at `at` and the one after it in
/// `args`, as the logs give them.
fn clock_window(args: &[String], at: usize) -> Option<(i64, i64)> {
    Some((parse_clock(args.get(at)?)?, parse_clock(args.get(at + 1)?)?))
}

/// The time of day (UTC) of a trace time to the microsecond, as the logs
/// give it.
fn clock(units: i64) -> String {
    let of_day = of_day(units);
    format!(
        "{:02}:{:02}:{:02}.{:06}",
        of_day / 36_000_000_000,
        of_day / 600_000_000 % 60,
        of_day / 10_000_000 % 60,
        of_day % 10_000_000 / 10
    )
}

fn u64_at(data: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        data.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

/// The processes reported when none is named: Verbatim's.
const DEFAULT_PROCESSES: [&str; 5] = [
    "verbatim-guardian.exe",
    "verbatim-core-rewrite.exe",
    "verbatim-outpost-rewrite.exe",
    "verbatim-listener-rewrite.exe",
    "verbatim-synth-host.exe",
];

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let (symbol_folders, server) = symbol_options(&mut args);
    let Some(path) = args.first() else {
        eprintln!(
            "usage: verbatim-trace-waits <trace.etl> [--by-name | --wakers <thread> | --stacks <thread> | --samples <thread> | --blocked <thread> [<shortest ms>] | --timeline <thread> <from> <to> | --schedule <from> <to>] [--symbols <folder>] [--symbol-server [--symbol-cache <folder>]] [process.exe ...], a <thread> being a thread name, <process.exe>:<thread name> or <process.exe>:#<thread id>"
        );
        return ExitCode::from(2);
    };
    let mut rest = &args[1..];
    let mut wakers = None;
    let mut stacks = None;
    let mut samples = None;
    let mut by_name = false;
    let mut blocked = None;
    let mut window = None;
    let mut schedule_window = None;
    match rest.first().map(String::as_str) {
        Some("--schedule") => {
            let Some(span) = clock_window(rest, 1) else {
                eprintln!("usage: --schedule <from HH:MM:SS.ffffff> <to HH:MM:SS.ffffff>");
                return ExitCode::from(2);
            };
            schedule_window = Some(span);
            rest = rest.get(3..).unwrap_or(&[]);
        }
        Some("--timeline") => {
            let (Some(target), Some((from, to))) = (rest.get(1), clock_window(rest, 2)) else {
                eprintln!("usage: --timeline <thread> <from HH:MM:SS.ffffff> <to HH:MM:SS.ffffff>");
                return ExitCode::from(2);
            };
            blocked = Some((target.clone(), 0));
            samples = Some(target.clone());
            window = Some((from, to));
            rest = rest.get(4..).unwrap_or(&[]);
        }
        Some("--wakers") => {
            wakers = rest.get(1).cloned();
            rest = rest.get(2..).unwrap_or(&[]);
        }
        Some("--stacks") => {
            stacks = rest.get(1).cloned();
            rest = rest.get(2..).unwrap_or(&[]);
        }
        Some("--samples") => {
            samples = rest.get(1).cloned();
            rest = rest.get(2..).unwrap_or(&[]);
        }
        Some("--blocked") => {
            let shortest = rest.get(2).and_then(|ms| ms.parse::<i64>().ok());
            blocked = rest
                .get(1)
                .cloned()
                .zip(Some(shortest.unwrap_or(LONG_BLOCKED_MS)));
            rest = rest
                .get(2 + usize::from(shortest.is_some())..)
                .unwrap_or(&[]);
        }
        Some("--by-name") => {
            by_name = true;
            rest = rest.get(1..).unwrap_or(&[]);
        }
        _ => {}
    }
    let mut processes: Vec<String> = rest.iter().map(|name| name.to_lowercase()).collect();
    if processes.is_empty() {
        processes = DEFAULT_PROCESSES.map(str::to_owned).to_vec();
    }
    let symbols = || symbols::Symbols::new(symbol_folders.clone(), server);
    match read(
        path,
        stacks.clone(),
        samples.clone(),
        blocked.clone(),
        window,
        schedule_window,
    ) {
        Ok(waits) => {
            match (&wakers, &stacks, &samples) {
                _ if schedule_window.is_some() => report_schedule(&waits),
                _ if window.is_some() => report_timeline(&waits, symbols()),
                _ if blocked.is_some() => report_blocked(&waits, symbols()),
                (Some(target), _, _) => report_wakers(&waits, target),
                (None, Some(_), _) => report_stacks(&waits, symbols()),
                (None, None, Some(target)) => report_samples(&waits, target, symbols()),
                (None, None, None) if by_name => report_by_name(&waits, &processes),
                (None, None, None) => report(&waits, &processes),
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("verbatim-trace-waits: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
