//! The reports: who woke a thread, its samples, its waits, its timeline and its
//! schedule.

use std::collections::{HashMap, HashSet};

use crate::collect::{FRAMES, LongWait, Scheduled};
use crate::cut::Cut;
use crate::stacks::{Sampled, Stack};
use crate::{ThreadKey, Waits, clock, symbols};

/// A `KWAIT_REASON`'s name, as the kernel's headers give it.
pub(super) fn wait_reason(reason: i8) -> String {
    const NAMES: [&str; 39] = [
        "Executive",
        "FreePage",
        "PageIn",
        "PoolAllocation",
        "DelayExecution",
        "Suspended",
        "UserRequest",
        "WrExecutive",
        "WrFreePage",
        "WrPageIn",
        "WrPoolAllocation",
        "WrDelayExecution",
        "WrSuspended",
        "WrUserRequest",
        "WrEventPair",
        "WrQueue",
        "WrLpcReceive",
        "WrLpcReply",
        "WrVirtualMemory",
        "WrPageOut",
        "WrRendezvous",
        "WrKeyedEvent",
        "WrTerminated",
        "WrProcessInSwap",
        "WrCpuRateControl",
        "WrCalloutStack",
        "WrKernel",
        "WrResource",
        "WrPushLock",
        "WrMutex",
        "WrQuantumEnd",
        "WrDispatchInt",
        "WrPreempted",
        "WrYieldExecution",
        "WrFastMutex",
        "WrGuardedMutex",
        "WrRundown",
        "WrAlertByThreadId",
        "WrDeferredPreempt",
    ];
    usize::try_from(reason)
        .ok()
        .and_then(|at| NAMES.get(at))
        .map_or_else(
            || format!("wait reason {reason}"),
            |name| (*name).to_owned(),
        )
}

/// A `KTHREAD_STATE`'s name, as the kernel's headers give it.
pub(super) fn thread_state(state: i8) -> String {
    const NAMES: [&str; 8] = [
        "Initialized",
        "Ready",
        "Running",
        "Standby",
        "Terminated",
        "Waiting",
        "Transition",
        "DeferredReady",
    ];
    usize::try_from(state)
        .ok()
        .and_then(|at| NAMES.get(at))
        .map_or_else(|| format!("state {state}"), |name| (*name).to_owned())
}

/// A readying's `AdjustReason`: whether the thread's priority was left
/// alone, given the boost of a thread ending a wait, or boosted otherwise.
pub(super) fn adjust_reason(reason: i8) -> String {
    match reason {
        0 => "no priority change".to_owned(),
        1 => "unwait boost".to_owned(),
        2 => "boost".to_owned(),
        other => format!("adjust reason {other}"),
    }
}

/// A length in milliseconds to the microsecond, from 100-nanosecond units.
pub(super) fn ms(units: i64) -> String {
    format!("{}.{:03}", units / 10_000, units % 10_000 / 10)
}

pub(super) fn report(waits: &Waits, processes: &[String]) {
    println!("{}", waits.spanned());
    let mut rows: Vec<(String, &str, ThreadKey)> = waits
        .process_of
        .iter()
        .filter_map(|(&thread, process)| {
            let image = waits.images.get(process)?;
            let name = waits.names.get(&thread).map_or("", String::as_str);
            processes
                .contains(image)
                .then(|| (format!("{image} {process}"), name, thread))
        })
        .collect();
    rows.sort_unstable();
    for (_, _, thread) in rows {
        println!("{}", ready_waits(waits, thread));
    }
}

/// `thread`'s line of [`report`].
pub(super) fn ready_waits(waits: &Waits, thread: ThreadKey) -> String {
    let mut sorted = waits.by_thread.get(&thread).cloned().unwrap_or_default();
    sorted.sort_unstable();
    let mut parts = vec![format!(
        "{}: woken {}, on a processor {} ms; {} waits",
        waits.label(thread),
        waits.woken.get(&thread).copied().unwrap_or(0),
        ms(waits.cpu.get(&thread).copied().unwrap_or(0)),
        sorted.len(),
    )];
    if let Some(&longest) = sorted.last() {
        let at = |permille: usize| sorted[(sorted.len() - 1) * permille / 1_000];
        let over = |limit_ms: i64| {
            sorted
                .iter()
                .filter(|&&wait| wait > limit_ms * 10_000)
                .count()
        };
        parts.push(format!(
            "median {} ms, 99.9th {} ms, maximum {} ms; over 1 ms {}, over 10 ms {}, over 100 ms {}",
            ms(at(500)),
            ms(at(999)),
            ms(longest),
            over(1),
            over(10),
            over(100),
        ));
    }
    parts.extend(waits.cut(thread).into_iter().map(Cut::said));
    parts.join("; ")
}

/// The blocked waits of the threads `target` names (as [`Waits::targets`]
/// reads it), grouped by the thread that woke them, each labelled by its
/// process image, process, thread id and name.
pub(super) fn woken_by(waits: &Waits, target: &str) -> HashMap<String, Vec<i64>> {
    let mut by_waker: HashMap<String, Vec<i64>> = HashMap::new();
    for &(thread, waker, blocked) in &waits.wakes {
        if waits.targets(thread, target) {
            by_waker
                .entry(waits.label(waker))
                .or_default()
                .push(blocked);
        }
    }
    by_waker
}

/// Which threads woke the threads `target` names after a blocked wait,
/// grouped by the waking thread, with how many waits fell in each range.
pub(super) fn report_wakers(waits: &Waits, target: &str) {
    let mut rows: Vec<_> = woken_by(waits, target).into_iter().collect();
    rows.sort_by_key(|(_, list)| std::cmp::Reverse(list.len()));
    for (waker, list) in rows {
        let within = |from_ms: i64, to_ms: i64| {
            list.iter()
                .filter(|&&wait| wait >= from_ms * 10_000 && wait < to_ms * 10_000)
                .count()
        };
        println!(
            "{target:?} woken by {waker}: {} waits; under 1 ms {}, 1 to 2 ms {}, 2 to 5 ms {}, 5 to 20 ms {}, 20 ms or more {}",
            list.len(),
            list.iter().filter(|&&wait| wait < 10_000).count(),
            within(1, 2),
            within(2, 5),
            within(5, 20),
            list.iter().filter(|&&wait| wait >= 200_000).count(),
        );
    }
}

/// The CPU samples collected: how many, then each module by how many were
/// running in it, and by how many had it anywhere on their stack.
pub(super) fn report_samples(waits: &Waits, target: &str, mut symbols: symbols::Symbols) {
    println!("{target:?}: {} samples", waits.samples);
    // Each module anywhere on a sample's stack, counted once a sample.
    let mut sampled_under: HashMap<String, usize> = HashMap::new();
    for sample in &waits.sampled {
        let stack = &waits.walks[sample.stack];
        let modules: HashSet<String> = stack
            .addresses
            .iter()
            .map(|&address| waits.module(stack.process, address))
            .collect();
        for module in modules {
            *sampled_under.entry(module).or_default() += 1;
        }
    }
    for (title, counts) in [
        ("running in", &waits.sampled_in),
        ("on the stack", &sampled_under),
    ] {
        let mut rows: Vec<_> = counts.iter().collect();
        rows.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        for (module, count) in rows.into_iter().take(15) {
            println!("{title} {module}: {count}");
        }
    }
    // Where the time went by function: the function each sample was in,
    // then each function anywhere on its stack, counted once a sample,
    // Verbatim's own first.
    let mut running_in: HashMap<String, usize> = HashMap::new();
    let mut under: HashMap<String, usize> = HashMap::new();
    let mut calling_out: HashMap<String, usize> = HashMap::new();
    for sample in &waits.sampled {
        let Stack { process, addresses } = &waits.walks[sample.stack];
        let functions: Vec<String> = addresses
            .iter()
            .map(|&address| waits.function(&mut symbols, *process, address))
            .collect();
        if let Some(innermost) = functions.first() {
            *running_in.entry(innermost.clone()).or_default() += 1;
        }
        if let Some(ours) = functions.iter().find(|name| name.starts_with("verbatim")) {
            *calling_out.entry(ours.clone()).or_default() += 1;
        }
        let distinct: HashSet<&String> = functions.iter().collect();
        for function in distinct {
            *under.entry(function.clone()).or_default() += 1;
        }
    }
    let ranked = |counts: &HashMap<String, usize>, keep: &dyn Fn(&str) -> bool, title: &str| {
        let mut rows: Vec<_> = counts.iter().filter(|(name, _)| keep(name)).collect();
        rows.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        for (function, count) in rows.into_iter().take(30) {
            println!("{title} {function}: {count}");
        }
    };
    ranked(&running_in, &|_| true, "running in function");
    ranked(&calling_out, &|_| true, "Verbatim's innermost");
    ranked(
        &under,
        &|name| name.starts_with("verbatim"),
        "Verbatim's on the stack",
    );
    ranked(
        &under,
        &|name| {
            !name.starts_with("verbatim") && !name.contains(".sys") && !name.starts_with("ntoskrnl")
        },
        "others' on the stack",
    );
}

/// The threads of the processes named, totalled by process image and
/// thread name (threads of one name, such as each outpost's worker, summed
/// across processes): how many times they were woken and their time on a
/// processor, the most woken first, after the totals for each image and
/// for all of them.
pub(super) fn report_by_name(waits: &Waits, processes: &[String]) {
    let mut by_name: HashMap<(String, String), (usize, i64)> = HashMap::new();
    let threads: HashSet<ThreadKey> = waits
        .woken
        .keys()
        .chain(waits.cpu.keys())
        .copied()
        .collect();
    for thread in threads {
        let Some(image) = waits
            .process_of
            .get(&thread)
            .and_then(|process| waits.images.get(process))
        else {
            continue;
        };
        if !processes.contains(image) {
            continue;
        }
        let name = waits
            .names
            .get(&thread)
            .cloned()
            .unwrap_or_else(|| "(unnamed)".to_owned());
        let entry = by_name.entry((image.clone(), name)).or_default();
        entry.0 += waits.woken.get(&thread).copied().unwrap_or(0);
        entry.1 += waits.cpu.get(&thread).copied().unwrap_or(0);
    }
    let ms = |units: i64| format!("{}.{}", units / 10_000, units % 10_000 / 1_000);
    let mut by_image: HashMap<&str, (usize, i64)> = HashMap::new();
    for ((image, _), (woken, cpu)) in &by_name {
        let entry = by_image.entry(image).or_default();
        entry.0 += woken;
        entry.1 += cpu;
    }
    let all = by_image.values().fold((0, 0), |(woken, cpu), entry| {
        (woken + entry.0, cpu + entry.1)
    });
    println!("all: woken {}, on a processor {} ms", all.0, ms(all.1));
    let mut images: Vec<_> = by_image.into_iter().collect();
    images.sort_unstable();
    for (image, (woken, cpu)) in images {
        println!("{image}: woken {woken}, on a processor {} ms", ms(cpu));
    }
    let mut rows: Vec<_> = by_name.into_iter().collect();
    rows.sort_by_key(|(_, (woken, _))| std::cmp::Reverse(*woken));
    for ((image, name), (woken, cpu)) in rows {
        println!(
            "{image} {name:?}: woken {woken}, on a processor {} ms",
            ms(cpu)
        );
    }
}

/// A blocked wait's line of [`report_blocked`] and [`report_timeline`].
pub(super) fn blocked(waits: &Waits, wait: &LongWait) -> String {
    let lasted = wait.from.map_or_else(
        || "since before the trace began, with no known start,".to_owned(),
        |from| format!("{} ms, from {}", ms(wait.to - from), clock(from)),
    );
    format!(
        "{} blocked {lasted} to {}, woken by {}",
        waits.label(wait.thread),
        clock(wait.to),
        waits.label(wait.waker),
    )
}

/// The long blocked waits collected, in the order they began, each with
/// its times (UTC), its waker, and the stacks it waited on and was
/// readied from, after what the trace's ends cut of the threads `target` names.
pub(super) fn report_blocked(waits: &Waits, target: &str, mut symbols: symbols::Symbols) {
    println!("{}", waits.spanned());
    for (_, line) in waits.cuts(target) {
        println!("{line}");
    }
    let mut order: Vec<&LongWait> = waits.long_blocks.iter().collect();
    order.sort_by_key(|wait| wait.from);
    for wait in order {
        println!("{}", blocked(waits, wait));
        for (title, stack) in [
            ("where it waited", wait.wait_stack),
            ("where it was readied", wait.ready_stack),
        ] {
            match stack.map(|stack| &waits.walks[stack]) {
                Some(Stack { process, addresses }) => {
                    let image = waits.images.get(process).map_or("?", String::as_str);
                    println!("  {title}, in {image} {process}:");
                    for &address in addresses {
                        println!("    {}", waits.function(&mut symbols, *process, address));
                    }
                }
                None => println!("  {title}: no stack recorded"),
            }
        }
    }
}

/// What the threads `--timeline` names did in its window, in time order:
/// each blocked wait overlapping it, with its waker and the stacks it
/// waited on and was readied from, and each CPU sample in it with its
/// stack, kernel frames left out, and what the trace's ends cut.
pub(super) fn report_timeline(waits: &Waits, target: &str, mut symbols: symbols::Symbols) {
    let mut named = |process: u32, addresses: &[u64]| -> Vec<String> {
        addresses
            .iter()
            .map(|&address| waits.function(&mut symbols, process, address))
            .filter(|frame| !frame.starts_with("ntoskrnl") && !frame.contains(".sys"))
            .map(|frame| format!("    {frame}"))
            .collect()
    };
    println!("{}", waits.spanned());
    // By when each began, what began before the trace first.
    let mut entries: Vec<(Option<i64>, Vec<String>)> = waits
        .cuts(target)
        .into_iter()
        .map(|(from, line)| (from, vec![line]))
        .collect();
    for wait in &waits.long_blocks {
        let mut text = vec![blocked(waits, wait)];
        for (title, stack) in [
            ("where it waited", wait.wait_stack),
            ("where it was readied", wait.ready_stack),
        ] {
            match stack.map(|stack| &waits.walks[stack]) {
                Some(Stack { process, addresses }) => {
                    text.push(format!("  {title}:"));
                    text.extend(named(*process, addresses));
                }
                None => text.push(format!("  {title}: no stack recorded")),
            }
        }
        entries.push((wait.from, text));
    }
    for &Sampled {
        taken,
        thread,
        stack,
    } in &waits.sampled
    {
        let Stack { process, addresses } = &waits.walks[stack];
        let mut text = vec![format!(
            "{} sampled at {}",
            waits.label(thread),
            clock(taken)
        )];
        text.extend(named(*process, addresses));
        entries.push((Some(taken), text));
    }
    entries.sort_by_key(|(time, _)| *time);
    for (_, text) in entries {
        for line in text {
            println!("{line}");
        }
    }
}

/// Every context switch and readying in the `--schedule` window, in time
/// order, each with its processor and the fields that say why a thread
/// waited to run: the priorities on both sides of a switch, the idle state
/// the processor left, why the old thread left, and the priority change a
/// readying applied.
pub(super) fn report_schedule(waits: &Waits) {
    let mut order: Vec<&Scheduled> = waits.scheduled.iter().collect();
    order.sort_by_key(|event| event.time());
    for event in order {
        println!("{}", scheduled(waits, event));
    }
}

/// `event`'s line of [`report_schedule`].
pub(super) fn scheduled(waits: &Waits, event: &Scheduled) -> String {
    let label = |thread: ThreadKey| {
        if thread.0 == 0 {
            "idle".to_owned()
        } else {
            waits.label(thread)
        }
    };
    match *event {
        Scheduled::Switch {
            time,
            processor,
            new,
            old,
            new_priority,
            old_priority,
            previous_c_state,
            wait_reason: reason,
            old_state,
        } => {
            let left = if old.0 == 0 {
                String::new()
            } else if old_state == 5 {
                format!(", waiting, {}", wait_reason(reason))
            } else {
                format!(", {}", thread_state(old_state))
            };
            let idle = if previous_c_state == 0 {
                String::new()
            } else {
                format!(", processor leaving idle state C{previous_c_state}")
            };
            format!(
                "{} cpu {processor:>2} switch from {} (priority {old_priority}{left}) to {} (priority {new_priority}){idle}",
                clock(time),
                label(old),
                label(new),
            )
        }
        Scheduled::Ready {
            time,
            processor,
            thread,
            waker,
            reason,
            increment,
            flag,
        } => {
            let boost = if increment == 0 {
                String::new()
            } else {
                format!(" of {increment}")
            };
            let flags = if flag == 0 {
                String::new()
            } else {
                format!(", flags {flag:#x}")
            };
            format!(
                "{} cpu {processor:>2} ready {} by {}, {}{boost}{flags}",
                clock(time),
                label(thread),
                label(waker),
                adjust_reason(reason),
            )
        }
    }
}

/// The readying stacks collected, each frame named by [`Waits::function`], and how
/// many times each.
pub(super) fn readied_from(
    waits: &Waits,
    symbols: &mut symbols::Symbols,
) -> HashMap<Vec<String>, usize> {
    let mut named: HashMap<Vec<String>, usize> = HashMap::new();
    for &stack in &waits.readyings {
        let Stack { process, addresses } = &waits.walks[stack];
        let image = waits.images.get(process).map_or("?", String::as_str);
        let frames: Vec<String> = std::iter::once(format!("in {image} {process}"))
            .chain(
                addresses
                    .iter()
                    .take(FRAMES)
                    .map(|&address| waits.function(symbols, *process, address)),
            )
            .collect();
        *named.entry(frames).or_default() += 1;
    }
    named
}

/// The most frequent ten of [`readied_from`].
pub(super) fn report_stacks(waits: &Waits, mut symbols: symbols::Symbols) {
    let named = readied_from(waits, &mut symbols);
    let mut rows: Vec<_> = named.iter().collect();
    rows.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
    for (frames, count) in rows.into_iter().take(10) {
        println!("{count} times:");
        for frame in frames {
            println!("    {frame}");
        }
    }
}
