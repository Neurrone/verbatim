//! The synthesizer hosts' pipes, as speech's thread holds them: each read and
//! written through the thread's own port, so nothing here waits.
//!
//! A host let go of stays among `closing` until its read in flight and its
//! writes have completed, since Windows may still write to their memory.

use std::collections::BTreeMap;
use std::io;
use std::os::windows::io::OwnedHandle;

use serde::Serialize;
use verbatim_live::core_shell::door::hosts::{Took, put_frame};
use verbatim_live::core_shell::door::link::{
    Completion, PipeWriter, PortQueue, PortReader, Reading, Unsent,
};
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::{Carrier, HandOff, Hands as _, Recorder, Stamped, carrier};
use verbatim_speech::hosting::{self, Samples, ToHost, decode_from_host, encode_to_host};
use verbatim_speech::reducer::{Chunk, HostNumber, ToSpeech};

use super::reducing::ForSpeech;

/// Core's ends of a host's two pipes.
#[derive(Debug)]
pub struct HostEnds {
    /// The host reads its commands from it.
    commands: OwnedHandle,
    /// The host writes its messages to it.
    messages: OwnedHandle,
}

impl HostEnds {
    /// Core's ends: `commands`, which the host reads, and `messages`, which it
    /// writes.
    #[must_use]
    pub const fn new(commands: OwnedHandle, messages: OwnedHandle) -> Self {
        Self { commands, messages }
    }
}

struct Link {
    writer: PipeWriter,
    /// The writer's port key, which it no longer tells once it has ended.
    write_key: usize,
    reader: PortReader,
}

/// A link let go of, by what has not completed.
struct Closing {
    link: Link,
    /// Its read, cancelled, is still in flight.
    reading: bool,
}

/// An item speech's own thread hands itself, with the audio of each message of
/// the read it is, by its index.
pub(super) type Found = (Stamped<ToSpeech>, Vec<Option<Samples>>);

/// A completed read as its `send` line holds it, which is read back as a
/// [`ToSpeech::Read`].
#[derive(Serialize)]
enum HostRead {
    Read {
        host: HostNumber,
        frames: Vec<hosting::FromHost>,
    },
}

impl HandOff for HostRead {
    fn route(&self) -> Route {
        Route::SpeechInbox
    }
}

/// The pipes of every host speech has.
pub(super) struct Links {
    open: BTreeMap<HostNumber, Link>,
    closing: Vec<Closing>,
    by: Carrier<carrier::Inbox>,
}

impl Links {
    pub(super) fn new(recorder: &'static Recorder) -> Self {
        Self {
            open: BTreeMap::new(),
            closing: Vec::new(),
            by: Carrier::of(recorder),
        }
    }

    /// The pipe of `host` is lost, for `why`.
    fn lost(&self, host: HostNumber, why: &impl ToString) -> Found {
        let why = why.to_string();
        (self.by.send(ToSpeech::Lost { host, why }), Vec::new())
    }

    /// Takes the pipe's ends of `host`, whose reads and writes then complete
    /// on `queue`: its loss, where they cannot.
    pub(super) fn open(
        &mut self,
        host: HostNumber,
        ends: HostEnds,
        queue: &mut PortQueue<ForSpeech>,
    ) -> Option<Found> {
        let linked = || {
            let commands = queue.associate(ends.commands)?;
            let reader = PortReader::new(queue.associate(ends.messages)?);
            io::Result::Ok(Link {
                write_key: commands.key(),
                writer: PipeWriter::new(commands),
                reader,
            })
        };
        match linked() {
            Ok(link) => {
                self.open.insert(host, link);
                None
            }
            Err(error) => {
                let why = format!("its pipe could not join speech's port: {error}");
                Some(self.lost(host, &why))
            }
        }
    }

    /// Writes `message` to `host`, behind what waits: its loss, where the
    /// write failed.
    pub(super) fn send(&mut self, host: HostNumber, message: &ToHost) -> Option<Found> {
        // One that failed was told as it came, and its loss is on its way.
        let link = (self.open.get_mut(&host)).filter(|link| !link.writer.state().ended())?;
        let mut frame = Vec::new();
        if let Err(error) = put_frame(&mut frame, |body| encode_to_host(message, body)) {
            return Some(self.lost(host, &error));
        }
        match link.writer.send(frame) {
            // Its failure was told as it came.
            Ok(()) | Err(Unsent::Ended) => None,
            Err(Unsent::Failed(error)) => Some(self.lost(host, &error)),
        }
    }

    /// Issues the next read of `host`: its loss, where that cannot be done.
    pub(super) fn read_on(
        &mut self,
        host: HostNumber,
        queue: &PortQueue<ForSpeech>,
    ) -> Option<Found> {
        match self.open.get_mut(&host)?.reader.read_on(queue) {
            Reading::Waiting | Reading::Yielded => None,
            Reading::Ended(Ok(())) => Some(self.lost(host, &"its pipe closed")),
            Reading::Ended(Err(error)) => Some(self.lost(host, &error)),
        }
    }

    /// Lets go of the pipe of `host`, which exits by it.
    pub(super) fn close(&mut self, host: HostNumber) {
        let Some(mut link) = self.open.remove(&host) else {
            return;
        };
        link.writer.close();
        let reading = link.reader.cancel();
        self.closing.push(Closing { link, reading });
        self.sweep();
    }

    fn sweep(&mut self) {
        self.closing
            .retain(|closing| closing.reading || !closing.link.writer.state().ended());
    }

    /// Takes `completion`. One whose key has no pipe is the wake of a reader
    /// let go of with a read kept, and is nothing.
    pub(super) fn complete(&mut self, completion: &Completion) -> Vec<Found> {
        let key = completion.key;
        for closing in &mut self.closing {
            if closing.link.write_key == key && closing.link.writer.owns(completion) {
                // Its host has gone or is going: how the write went is nothing.
                let _ = closing.link.writer.complete(completion);
            } else if closing.link.reader.key() == key && closing.link.reader.settle(completion) {
                closing.reading = false;
            }
        }
        self.sweep();
        let mut found = Vec::new();
        let mut open = std::mem::take(&mut self.open);
        for (host, link) in &mut open {
            if link.write_key == key {
                if let Err(error) = link.writer.complete(completion) {
                    found.push(self.lost(*host, &error));
                }
            } else if link.reader.key() == key {
                self.read(*host, &mut link.reader, completion, &mut found);
            }
        }
        self.open = open;
        found
    }

    /// Takes one completed read of `reader`: its whole frames, then its end if
    /// it ended.
    fn read(
        &self,
        host: HostNumber,
        reader: &mut PortReader,
        completion: &Completion,
        found: &mut Vec<Found>,
    ) {
        let mut frames = Vec::new();
        let took = reader.take_one(completion, |parts| {
            frames.push(decode_from_host(parts.body, parts.raw)?);
            Ok(())
        });
        let ended = match took {
            Took::Open => None,
            Took::Ended(Ok(())) => Some("its pipe closed".to_owned()),
            Took::Ended(Err(error)) => Some(error.to_string()),
        };
        if ended.is_none() || !frames.is_empty() {
            let mut audio = Vec::new();
            let read = self.by.send(HostRead::Read { host, frames });
            let read = read.map(|HostRead::Read { host, frames }| {
                let measured = frames.into_iter().map(|frame| {
                    let mut held = None;
                    let frame = frame.map_audio(|samples| {
                        let chunk = Chunk::of(&samples);
                        held = Some(samples);
                        chunk
                    });
                    audio.push(held);
                    frame
                });
                let frames = measured.collect();
                ToSpeech::Read { host, frames }
            });
            found.push((read, audio));
        }
        if let Some(why) = ended {
            log::debug!(Category::Synthesizers, ?host, why, "a host's pipe ended");
            found.push(self.lost(host, &why));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use serde_json::json;
    use verbatim_audio::{OutputGeneration, PcmFormat};
    use verbatim_recording::hash::fnv1a;

    use super::*;

    /// A read's line holds each chunk by its measure and hash, never its
    /// samples, and reads back as the item the reducer takes.
    #[test]
    fn a_reads_line_keeps_a_chunks_measure_and_hash_and_reads_back() {
        let part = OutputGeneration(4);
        let audio = Samples {
            format: PcmFormat::mono(NonZeroU32::new(22_050).unwrap()),
            samples: vec![1, -100, 0],
        };
        let chunk = Chunk::of(&audio);
        let line = serde_json::to_value(HostRead::Read {
            host: HostNumber(2),
            frames: vec![
                hosting::FromHost::Pcm(part, audio),
                hosting::FromHost::Done(part),
            ],
        })
        .unwrap();
        assert_eq!(
            line,
            json!({"Read": {"host": 2, "frames": [
                {"Pcm": [4, {
                    "sample_rate": 22_050,
                    "channels": 1,
                    "frames": 3,
                    "quiet": 1,
                    "hash": fnv1a([1, 0, 0x9c, 0xff, 0, 0]),
                }]},
                {"Done": 4},
            ]}})
        );
        let read = serde_json::from_value(line).unwrap();
        let ToSpeech::Read { host, frames } = read else {
            panic!("{read:?}");
        };
        assert_eq!(host, HostNumber(2));
        assert_eq!(
            frames,
            [
                hosting::FromHost::Pcm(part, chunk),
                hosting::FromHost::Done(part)
            ]
        );
    }
}
