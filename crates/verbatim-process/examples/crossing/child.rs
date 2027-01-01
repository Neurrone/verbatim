//! The child: a reader.

use std::os::windows::io::OwnedHandle;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use std::{io, thread};

use verbatim_pipes::link::{PipeWriter, RootPort, Woke};
use verbatim_pipes::overlapped::{Completions, Port, Wakes as _};
use verbatim_pipes::transport::{PortReader, Reading};
use verbatim_win32::scheduling::{ThreadPriority, prioritize_current_thread};

use crate::floor::{FloorReader, FloorWriter, READ_KEY, WRITE_KEY};
use crate::{Kind, Message, Settings, Shape, end_writer, fail, joined, send, ticks};

pub(super) fn child(settings: &Settings) {
    let Some((pipe_in, pipe_out)) = settings.child_pipes else {
        fail("a child needs its pipes");
    };
    // SAFETY: the two values are the handles the parent's launch made this
    // process inherit, and nothing else in it uses them.
    let (commands, messages) =
        unsafe { verbatim_process::links::inherited::inherited_pipe_handles(pipe_in, pipe_out) }
            .unwrap_or_else(|error| fail(&format!("the inherited pipes: {error}")));
    set_priority(ThreadPriority::Highest);
    let total = settings.warmup + settings.rounds;
    match settings.shape {
        Shape::Floor => floor_child(settings, commands, messages, total),
        Shape::Direct | Shape::Relay => transport_child(settings, commands, messages, total),
    }
}

/// Starts `work` on a thread named `name`, so a trace names it.
pub(super) fn named(name: &str, work: impl FnOnce() + Send + 'static) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .unwrap_or_else(|error| fail(&format!("starting {name}: {error}")))
}

pub(super) fn set_priority(priority: ThreadPriority) {
    prioritize_current_thread(priority)
        .unwrap_or_else(|error| fail(&format!("setting a thread's priority: {error}")));
}

/// The gaps between rounds: `interval_us` plus up to half of it again, so
/// rounds fall at no fixed phase of the system's timers.
struct Gaps {
    state: u64,
    interval_us: u64,
}

impl Gaps {
    fn new(interval_us: u64) -> Self {
        Self {
            state: ticks().cast_unsigned() | 1,
            interval_us,
        }
    }

    fn sleep(&mut self) {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        let jitter = self.state % (self.interval_us / 2).max(1);
        thread::sleep(Duration::from_micros(self.interval_us + jitter));
    }
}

/// The producer's rounds: a tell after each gap, then a wait for the
/// round's answer, so each round starts with every thread idle.
fn produce(
    interval_us: u64,
    total: usize,
    answered: &mpsc::Receiver<u64>,
    mut tell: impl FnMut(Message),
) {
    set_priority(ThreadPriority::Highest);
    let mut gaps = Gaps::new(interval_us);
    for round in 0..total as u64 {
        gaps.sleep();
        let made = ticks();
        tell(Message {
            kind: Kind::Tell,
            round,
            stamps: [made, made],
        });
        let done = answered
            .recv()
            .unwrap_or_else(|_| fail("the I/O thread ended inside a round"));
        assert_eq!(done, round, "the answer of the round told");
    }
}

/// A reader's main thread: it reads Core's requests, and writes the answers
/// and what the producer posts it.
fn transport_child(
    settings: &Settings,
    commands: OwnedHandle,
    messages: OwnedHandle,
    total: usize,
) {
    let bytes = settings.bytes;
    let mut port =
        RootPort::<Message>::new().unwrap_or_else(|error| fail(&format!("a port: {error}")));
    let mut reader = PortReader::new(joined(&mut port, commands));
    let mut writer = PipeWriter::new(joined(&mut port, messages));
    port.queue()
        .wake(reader.file())
        .unwrap_or_else(|error| fail(&format!("starting the read: {error}")));
    let (answered, rounds) = mpsc::channel();
    let producer = {
        let inbox = port.inbox();
        let interval_us = settings.interval_us;
        named("crossing-producer", move || {
            produce(interval_us, total, &rounds, |tell| {
                inbox
                    .post(tell)
                    .unwrap_or_else(|_gone| fail("the I/O thread ended before a tell"));
            });
        })
    };
    loop {
        let completion = match port
            .wait(None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")))
        {
            Woke::Item(mut tell) => {
                tell.stamps[1] = ticks();
                send(&mut writer, &tell, bytes);
                continue;
            }
            Woke::Io(completion) => completion,
            Woke::Due => fail("a wait with no timeout ran out"),
        };
        if writer.owns(&completion) {
            writer
                .complete(&completion)
                .unwrap_or_else(|error| fail(&format!("a write: {error}")));
            continue;
        }
        let reading = reader.take(&completion, port.queue(), |parts| {
            let read = ticks();
            let request = Message::parse(parts.without_raw()?, bytes);
            assert_eq!(request.kind, Kind::Request, "Core sends only requests");
            let answer = Message {
                kind: Kind::Answer,
                round: request.round,
                stamps: [read, ticks()],
            };
            send(&mut writer, &answer, bytes);
            answered
                .send(request.round)
                .map_err(|error| io::Error::other(format!("the producer ended: {error}")))
        });
        if let Reading::Ended(ended) = reading {
            ended.unwrap_or_else(|error| fail(&format!("reading Core: {error}")));
            break;
        }
    }
    producer
        .join()
        .unwrap_or_else(|_| fail("the producer panicked"));
    end_writer(&mut port, writer);
}

fn floor_child(settings: &Settings, commands: OwnedHandle, messages: OwnedHandle, total: usize) {
    let bytes = settings.bytes;
    let port = Port::new().unwrap_or_else(|error| fail(&format!("a port: {error}")));
    let mut reader = FloorReader::new(
        port.associate(commands, READ_KEY)
            .unwrap_or_else(|error| fail(&format!("associating: {error}"))),
        bytes,
    );
    let writer = Arc::new(FloorWriter::new(
        port.associate(messages, WRITE_KEY)
            .unwrap_or_else(|error| fail(&format!("associating: {error}"))),
    ));
    let (answered, rounds) = mpsc::channel();
    let producer = {
        let writer = Arc::clone(&writer);
        let interval_us = settings.interval_us;
        named("crossing-producer", move || {
            produce(interval_us, total, &rounds, |tell| {
                writer.write(&tell, bytes);
            });
        })
    };
    let mut answer = |request: Message| {
        let read = ticks();
        assert_eq!(request.kind, Kind::Request, "Core sends only requests");
        writer.write(
            &Message {
                kind: Kind::Answer,
                round: request.round,
                stamps: [read, ticks()],
            },
            bytes,
        );
        answered
            .send(request.round)
            .unwrap_or_else(|_| fail("the producer ended"));
    };
    let mut completions = Completions::with_capacity(8);
    let mut open = reader.take(None, bytes, &mut answer);
    while open {
        port.wait(&mut completions, None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")));
        for completion in completions.iter() {
            match completion.key {
                READ_KEY => open = reader.take(Some(&completion), bytes, &mut answer),
                WRITE_KEY => writer.complete(&completion),
                other => fail(&format!("a completion with key {other}")),
            }
        }
    }
    producer
        .join()
        .unwrap_or_else(|_| fail("the producer panicked"));
}
