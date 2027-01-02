//! The events read from a trace file: each thread's switches, waits and images.

use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, EVENT_RECORD, EVENT_TRACE_LOGFILEW, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESSTRACE_HANDLE, ProcessTrace,
};
use windows::core::{GUID, PWSTR};

use crate::args::Report;
use crate::{ThreadKey, Waits, of_day, u64_at};

/// The kernel's thread events (`Thread` in the kernel logger's MOF).
const THREAD: GUID = GUID::from_u128(0x3d6fa8d1_fe05_11d0_9dda_00c04fd7ba7c);

/// The kernel's stack walk events, each the stack of the event logged just
/// before it on the same processor.
const STACK_WALK: GUID = GUID::from_u128(0xdef2fe46_7bd6_4b80_bd94_f57fe20d0ce3);

/// The stack walk event's opcode.
const STACK: u8 = 32;

/// How many frames of a stack are reported.
pub(super) const FRAMES: usize = 32;

/// The kernel's profiling events (`PerfInfo`), and the opcode of a CPU
/// sample: the instruction pointer at offset 0 and the thread at 8.
const PERF_INFO: GUID = GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc);
const SAMPLED_PROFILE: u8 = 46;

/// The kernel's image load events (`Image`).
const IMAGE: GUID = GUID::from_u128(0x2cb15d1d_5fc1_11d2_abe1_00a0c911f518);

/// Opcodes of the thread events used.
pub(super) const THREAD_START: u8 = 1;
pub(super) const THREAD_END: u8 = 2;
pub(super) const THREAD_DC_START: u8 = 3;
pub(super) const CSWITCH: u8 = 36;
pub(super) const READY_THREAD: u8 = 50;
const THREAD_SET_NAME: u8 = 72;

/// Opcodes of the image events used: a load, and one of the images
/// already loaded when the trace began.
const IMAGE_LOAD: u8 = 10;
const IMAGE_DC_START: u8 = 3;

/// A context switch's `OldThreadState` for a thread still ready, for one that
/// ended, and for one ready that no processor was chosen for yet.
const STATE_READY: i8 = 1;
pub(super) const STATE_TERMINATED: i8 = 4;
const STATE_DEFERRED_READY: i8 = 7;

/// One scheduling event `--schedule` reports, at its time (the trace's
/// 100-nanosecond units since 1601, UTC) on its processor.
pub(super) enum Scheduled {
    /// A context switch (the kernel's `CSwitch`): the processor passes
    /// from `old` to `new`, thread 0 being the idle thread.
    Switch {
        time: i64,
        processor: u16,
        new: ThreadKey,
        old: ThreadKey,
        new_priority: i8,
        old_priority: i8,
        /// The idle state the processor was in before the switch, 0 when
        /// it was not idle.
        previous_c_state: u8,
        /// Why `old` left: its wait reason (`KWAIT_REASON`) and state
        /// (`KTHREAD_STATE`).
        wait_reason: i8,
        old_state: i8,
    },
    /// A readying (the kernel's `ReadyThread`): `thread` becomes ready,
    /// readied by `waker`, the thread running on the processor that logged
    /// it, with the priority change applied (`AdjustReason`, and
    /// `AdjustIncrement` for a boost) and the event's flags.
    Ready {
        time: i64,
        processor: u16,
        thread: ThreadKey,
        waker: ThreadKey,
        reason: i8,
        increment: i8,
        flag: i8,
    },
}

impl Scheduled {
    pub(super) fn time(&self) -> i64 {
        match self {
            Self::Switch { time, .. } | Self::Ready { time, .. } => *time,
        }
    }
}

/// One blocked wait, as long as `--blocked` asks or longer, of a thread it
/// names.
pub(super) struct LongWait {
    pub(super) thread: ThreadKey,
    /// When it was switched out, none when that was before the trace began, and
    /// when it was readied, in the trace's 100-nanosecond units since 1601 (UTC).
    pub(super) from: Option<i64>,
    pub(super) to: i64,
    pub(super) waker: ThreadKey,
    /// The stack it waited on, and the stack that readied it, each as a
    /// process and return addresses, innermost first.
    pub(super) wait_stack: Option<(u32, Vec<u64>)>,
    pub(super) ready_stack: Option<(u32, Vec<u64>)>,
}

/// The shortest blocked wait `--blocked` reports unless it is given
/// another, in milliseconds.
pub(super) const LONG_BLOCKED_MS: i64 = 100;

/// The lowest kernel-mode address on 64-bit Windows: a walk whose frames
/// are all at or above it is a kernel part, its user part to come.
pub(super) const KERNEL_SPACE: u64 = 0xffff_8000_0000_0000;

/// The shortest blocked wait recorded, in 100-nanosecond units.
const SHORTEST_BLOCKED: i64 = 5_000;

impl Waits {
    fn event(&mut self, record: &EVENT_RECORD) {
        let header = &record.EventHeader;
        let opcode = header.EventDescriptor.Opcode;
        let time = header.TimeStamp;
        let data = user_data(record);
        // SAFETY: both fields of the union are plain integers; the index is
        // the whole of it.
        let processor = unsafe { record.BufferContext.Anonymous.ProcessorIndex };
        if header.ProviderId == THREAD {
            self.thread_event(opcode, data, time, processor);
        } else if header.ProviderId == IMAGE && matches!(opcode, IMAGE_LOAD | IMAGE_DC_START) {
            self.image(data);
        } else if header.ProviderId == PERF_INFO && opcode == SAMPLED_PROFILE {
            self.sample(data, time);
        } else if header.ProviderId == STACK_WALK && opcode == STACK {
            if self.long_block_stack(processor, data) {
                return;
            }
            let walked = (u32_at(data, 12).unwrap_or(0), u64_at(data, 0).unwrap_or(0));
            if let Some(index) = self.sample_user_part.remove(&walked) {
                self.sample_user_stack(index, data);
            } else if self.sample_pending.remove(&walked.0) {
                self.sample_stack(data);
            } else if self.stack_pending.remove(&processor) {
                self.stack(data);
            }
        }
    }

    /// A kernel thread event, with its opcode, payload, time and the
    /// processor that logged it.
    pub(super) fn thread_event(&mut self, opcode: u8, data: &[u8], time: i64, processor: u16) {
        if self
            .schedule_window
            .is_some_and(|(start, end)| (start..=end).contains(&of_day(time)))
        {
            self.schedule(opcode, data, time, processor);
        }
        if matches!(opcode, CSWITCH | READY_THREAD) {
            let (began, ended) = self.span.unwrap_or((time, time));
            self.span = Some((began.min(time), ended.max(time)));
        }
        match opcode {
            CSWITCH => {
                if let Some(new) = u32_at(data, 0) {
                    self.running.insert(processor, new);
                    if let Some(index) = self.awaiting_switch_in.remove(&new) {
                        self.long_wait_pending.insert(processor, (index, true));
                    }
                }
                self.cswitch(data, time);
            }
            READY_THREAD => {
                if let Some(id) = u32_at(data, 0) {
                    let thread = self.key(id);
                    if self
                        .stack_target
                        .as_ref()
                        .is_some_and(|target| self.targets(thread, target))
                    {
                        self.stack_pending.insert(processor);
                    }
                    self.ready_since.entry(id).or_insert(time);
                    *self.woken.entry(thread).or_default() += 1;
                    let first = self.seen.insert(thread);
                    let waker = self.key(self.running.get(&processor).copied().unwrap_or(0));
                    if let Some(since) = self.blocked_since.remove(&id) {
                        if time - since >= SHORTEST_BLOCKED {
                            self.wakes.push((thread, waker, time - since));
                        }
                        self.long_block(thread, Some(since), time, waker, processor);
                    } else if first {
                        self.long_block(thread, None, time, waker, processor);
                    }
                }
            }
            THREAD_START | THREAD_DC_START => {
                self.thread(data);
                if let (THREAD_START, Some(id)) = (opcode, u32_at(data, 4)) {
                    self.started.insert(self.key(id));
                }
            }
            // The id is retired at its next start rather than here, since
            // the ended thread's last switch out comes after this event.
            THREAD_END => {
                if let Some(id) = u32_at(data, 4) {
                    self.ended.insert(id);
                }
            }
            THREAD_SET_NAME => {
                if let (Some(process), Some(id)) = (u32_at(data, 0), u32_at(data, 4)) {
                    let thread = self.key(id);
                    self.process_of.insert(thread, process);
                    if let Some(name) = wide_at(data, 8) {
                        self.names.insert(thread, name);
                    }
                }
            }
            _ => {}
        }
    }

    /// Keeps a context switch or readying in the `--schedule` window, with
    /// the fields the kernel logs for it: a switch's at fixed offsets
    /// (`CSwitch` version 4: the new and old thread ids, their priorities,
    /// the previous idle state, then the old thread's wait reason, wait mode
    /// and state), a readying's (`ReadyThread` version 2: the thread, then
    /// the adjust reason, increment and flags).
    fn schedule(&mut self, opcode: u8, data: &[u8], time: i64, processor: u16) {
        let byte = |offset: usize| data.get(offset).copied().unwrap_or(0);
        match opcode {
            CSWITCH => {
                if let (Some(new), Some(old)) = (u32_at(data, 0), u32_at(data, 4)) {
                    self.scheduled.push(Scheduled::Switch {
                        time,
                        processor,
                        new: self.key(new),
                        old: self.key(old),
                        new_priority: byte(8).cast_signed(),
                        old_priority: byte(9).cast_signed(),
                        previous_c_state: byte(10),
                        wait_reason: byte(12).cast_signed(),
                        old_state: byte(14).cast_signed(),
                    });
                }
            }
            READY_THREAD => {
                if let Some(id) = u32_at(data, 0) {
                    self.scheduled.push(Scheduled::Ready {
                        time,
                        processor,
                        thread: self.key(id),
                        waker: self.key(self.running.get(&processor).copied().unwrap_or(0)),
                        reason: byte(4).cast_signed(),
                        increment: byte(5).cast_signed(),
                        flag: byte(6).cast_signed(),
                    });
                }
            }
            _ => {}
        }
    }

    /// The thread that now has the id `id`.
    pub(super) fn key(&self, id: u32) -> ThreadKey {
        (id, self.generation.get(&id).copied().unwrap_or(0))
    }

    /// Whether the span from `from`, none when that was before the trace, to
    /// `to` overlaps the `--timeline` window, if there is one.
    pub(super) fn in_window(&self, from: Option<i64>, to: i64) -> bool {
        self.window.is_none_or(|(start, end)| {
            from.is_none_or(|from| of_day(from) <= end) && of_day(to) >= start
        })
    }

    /// A blocked wait of a thread `--blocked` names, from `since` until
    /// `time`, when `waker` readied it on `processor`: kept when it is long
    /// enough, or may be since its start is not known, with its readying stack
    /// to come on that processor and its waiting stack at its next switch in.
    /// One of a thread that the trace has not described yet is kept until
    /// [`Waits::finish`] can tell.
    fn long_block(
        &mut self,
        thread: ThreadKey,
        since: Option<i64>,
        time: i64,
        waker: ThreadKey,
        processor: u16,
    ) {
        if since.is_some_and(|since| time - since < self.long_blocked)
            || !self.in_window(since, time)
            || !self.blocked_target.as_ref().is_some_and(|target| {
                self.targets(thread, target) || !self.process_of.contains_key(&thread)
            })
        {
            return;
        }
        let index = self.long_blocks.len();
        self.long_blocks.push(LongWait {
            thread,
            from: since,
            to: time,
            waker,
            wait_stack: None,
            ready_stack: None,
        });
        self.long_wait_pending.insert(processor, (index, false));
        self.awaiting_switch_in.insert(thread.0, index);
    }

    /// A stack walk on `processor` taken for a long blocked wait, its
    /// kernel part or its user part: kept with the wait. Answers whether
    /// it was one.
    fn long_block_stack(&mut self, processor: u16, data: &[u8]) -> bool {
        let walked = (u32_at(data, 12).unwrap_or(0), u64_at(data, 0).unwrap_or(0));
        let part = self
            .long_wait_pending
            .remove(&processor)
            .or_else(|| self.long_wait_user_part.remove(&walked));
        let Some((index, waiting)) = part else {
            return false;
        };
        let process = u32_at(data, 8).unwrap_or(0);
        let addresses = (16..data.len())
            .step_by(8)
            .filter_map(|offset| u64_at(data, offset));
        let wait = &mut self.long_blocks[index];
        if waiting && walked.0 != wait.thread.0 {
            return true;
        }
        let stack = if waiting {
            &mut wait.wait_stack
        } else {
            &mut wait.ready_stack
        };
        // A walk's kernel part comes with its event, and its user part,
        // when there is one, later, as a walk of the same thread and event
        // time.
        let had_kernel_part = stack.is_some();
        stack
            .get_or_insert((process, Vec::new()))
            .1
            .extend(addresses);
        if !had_kernel_part {
            self.long_wait_user_part.insert(walked, (index, waiting));
        }
        true
    }

    fn cswitch(&mut self, data: &[u8], time: i64) {
        let (Some(new), Some(old)) = (u32_at(data, 0), u32_at(data, 4)) else {
            return;
        };
        let first = self.seen.insert(self.key(new));
        self.seen.insert(self.key(old));
        if let Some(since) = self.ready_since.remove(&new) {
            self.by_thread
                .entry(self.key(new))
                .or_default()
                .push(time - since);
        } else if first && new != 0 {
            self.ready_before.insert(self.key(new), time);
        }
        // One readied just before its switch out was logged has both.
        self.blocked_since.remove(&new);
        if new != 0 {
            self.on_cpu_since.insert(new, time);
        }
        if let Some(since) = self.on_cpu_since.remove(&old) {
            *self.cpu.entry(self.key(old)).or_default() += time - since;
        }
        // Taken off the processor while still ready: pre-empted, so it
        // waits from now; otherwise it blocks until something readies it,
        // unless it ended.
        if old != 0 {
            match data.get(14).map(|&state| state.cast_signed()) {
                Some(STATE_READY | STATE_DEFERRED_READY) => {
                    self.ready_since.entry(old).or_insert(time);
                }
                Some(STATE_TERMINATED) => {}
                _ => {
                    self.blocked_since.insert(old, time);
                }
            }
        }
    }

    /// A thread's start, or a thread running when the trace began: its
    /// process, and its name at offset 72 (after the process and thread
    /// ids, seven pointers, the sub-process tag and four priority bytes).
    ///
    /// A start with the id of a thread that ended is a new thread: it
    /// takes the id's next [`ThreadKey`], and the ended thread's waits in
    /// progress are dropped.
    fn thread(&mut self, data: &[u8]) {
        let (Some(process), Some(id)) = (u32_at(data, 0), u32_at(data, 4)) else {
            return;
        };
        if self.ended.remove(&id) {
            *self.generation.entry(id).or_default() += 1;
            self.ready_since.remove(&id);
            self.on_cpu_since.remove(&id);
            self.blocked_since.remove(&id);
            self.awaiting_switch_in.remove(&id);
        }
        let thread = self.key(id);
        self.process_of.insert(thread, process);
        if let Some(name) = wide_at(data, 72).filter(|name| !name.is_empty()) {
            self.names.insert(thread, name);
        }
    }

    /// An image loaded in a process: the process is named by its `.exe`
    /// (the process id at offset 16, the file name at 56).
    fn image(&mut self, data: &[u8]) {
        let (Some(process), Some(path)) = (u32_at(data, 16), wide_at(data, 56)) else {
            return;
        };
        let file = path.rsplit('\\').next().unwrap_or(&path).to_lowercase();
        if let (Some(base), Some(size)) = (u64_at(data, 0), u64_at(data, 8)) {
            self.paths.insert((process, base), path.clone());
            self.modules
                .entry(process)
                .or_default()
                .push((base, size, file.clone()));
        }
        if std::path::Path::new(&file)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        {
            self.images.entry(process).or_insert(file);
        }
    }
}

fn user_data(record: &EVENT_RECORD) -> &[u8] {
    if record.UserData.is_null() {
        return &[];
    }
    // SAFETY: the consumer gives the event's payload, UserDataLength bytes
    // at UserData, valid for the callback's duration, which this borrow of
    // the record does not outlive.
    unsafe {
        std::slice::from_raw_parts(
            record.UserData.cast::<u8>(),
            usize::from(record.UserDataLength),
        )
    }
}

pub(super) fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

/// The NUL-terminated UTF-16 string at `offset`, or to the end of the data.
fn wide_at(data: &[u8], offset: usize) -> Option<String> {
    let units: Vec<u16> = data
        .get(offset..)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: the consumer passes a valid record for the callback's
    // duration, whose UserContext is the `Waits` given to OpenTraceW, which
    // lives until ProcessTrace returns and is used on this thread only.
    let record = unsafe { &*record };
    // SAFETY: as above.
    let waits = unsafe { &mut *record.UserContext.cast::<Waits>() };
    waits.event(record);
}

/// What the trace's header says was lost while it was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Lost {
    pub(super) events: u32,
    pub(super) buffers: u32,
}

impl Lost {
    /// What a report says of it first, nothing when nothing was lost.
    pub(super) fn said(self) -> Option<String> {
        let Self { events, buffers } = self;
        (events != 0 || buffers != 0).then(|| {
            format!(
                "the trace lost {events} events and {buffers} buffers: a wait, a wake or a sample below can be wrong or missing"
            )
        })
    }
}

/// Reads the trace at `path`, collecting what `report` needs, and what the
/// trace lost.
pub(super) fn read(path: &str, report: &Report) -> Result<(Waits, Lost), String> {
    let mut waits = Waits::default();
    match report {
        Report::Threads | Report::ByName | Report::Wakers(_) => {}
        Report::Stacks(thread) => waits.stack_target = Some(thread.clone()),
        Report::Samples(thread) => waits.sample_target = Some(thread.clone()),
        Report::Blocked {
            thread,
            shortest_ms,
        } => {
            waits.blocked_target = Some(thread.clone());
            waits.long_blocked = shortest_ms * 10_000;
        }
        Report::Timeline { thread, window } => {
            waits.blocked_target = Some(thread.clone());
            waits.sample_target = Some(thread.clone());
            waits.window = Some(*window);
        }
        Report::Schedule { window } => waits.schedule_window = Some(*window),
    }
    let mut name: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut logfile = EVENT_TRACE_LOGFILEW {
        LogFileName: PWSTR(name.as_mut_ptr()),
        Context: (&raw mut waits).cast(),
        ..EVENT_TRACE_LOGFILEW::default()
    };
    logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_EVENT_RECORD;
    logfile.Anonymous2.EventRecordCallback = Some(on_event);
    // SAFETY: `logfile` and the name it points to outlive the trace's
    // processing below; the handle is closed once.
    let handle: PROCESSTRACE_HANDLE = unsafe { OpenTraceW(&raw mut logfile) };
    if handle.Value == u64::MAX {
        return Err(format!(
            "could not open {path}: {}",
            std::io::Error::last_os_error()
        ));
    }
    let lost = Lost {
        // SAFETY: OpenTraceW fills in the header, and a trace file's holds these
        // counts here, never the instance's GUID of the union's other half.
        events: unsafe { logfile.LogfileHeader.Anonymous2.Anonymous.EventsLost },
        buffers: logfile.LogfileHeader.BuffersLost,
    };
    // SAFETY: a handle OpenTraceW just returned; the callback runs on this
    // thread, before ProcessTrace returns.
    let processed = unsafe { ProcessTrace(&[handle], None, None) };
    // SAFETY: as above, closed once.
    let _ = unsafe { CloseTrace(handle) };
    if processed.is_err() {
        return Err(format!("could not read {path}: error {}", processed.0));
    }
    waits.finish();
    Ok((waits, lost))
}
