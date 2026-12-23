//! The synthesizer hosts' pipes, as speech's thread holds them: each read and
//! written through the thread's own port, so nothing here waits.
//!
//! A host let go of stays among `closing` until its read in flight and its
//! writes have completed, since Windows may still write to their memory.

use std::collections::BTreeMap;
use std::io;
use std::os::windows::io::OwnedHandle;

use serde_json::json;
use verbatim_live::core_shell::door::hosts::{Took, put_frame};
use verbatim_live::core_shell::door::link::{
    Completion, PipeWriter, PortQueue, PortReader, Reading, Unsent,
};
use verbatim_log::{self as log, Category};
use verbatim_recording::hash::fnv1a;
use verbatim_recording::line::{Json, Synth};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};
use verbatim_speech::hosting::{self, Samples, ToHost, decode_from_host, encode_to_host};
use verbatim_speech::quiet_frames;
use verbatim_speech::reducer::{Chunk, HostNumber, Input};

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

/// What a completion came to.
#[derive(Debug, Default)]
pub(super) struct Came {
    /// What the reducer is to step, in order.
    inputs: Vec<Input>,
    /// The audio of each message of the read among them, by its index.
    audio: Vec<Option<Samples>>,
}

impl Came {
    pub(super) fn of(input: Input) -> Self {
        Self {
            inputs: vec![input],
            audio: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, input: Input) {
        self.inputs.push(input);
    }

    pub(super) fn into_parts(self) -> (Vec<Input>, Vec<Option<Samples>>) {
        (self.inputs, self.audio)
    }
}

/// The pipes of every host speech has.
pub(super) struct Links {
    open: BTreeMap<HostNumber, Link>,
    closing: Vec<Closing>,
    lines: Carrier<carrier::Speech>,
}

fn lost(host: HostNumber, why: &impl ToString) -> Input {
    let why = why.to_string();
    Input::Lost { host, why }
}

impl Links {
    pub(super) fn new(recorder: &'static Recorder) -> Self {
        Self {
            open: BTreeMap::new(),
            closing: Vec::new(),
            lines: Carrier::of(recorder),
        }
    }

    /// Takes the pipe's ends of `host`, whose reads and writes then complete
    /// on `queue`.
    pub(super) fn open(
        &mut self,
        host: HostNumber,
        ends: HostEnds,
        queue: &mut PortQueue<ForSpeech>,
    ) -> io::Result<()> {
        let commands = queue.associate(ends.commands)?;
        let reader = PortReader::new(queue.associate(ends.messages)?);
        let link = Link {
            write_key: commands.key(),
            writer: PipeWriter::new(commands),
            reader,
        };
        self.open.insert(host, link);
        Ok(())
    }

    /// Writes `message` to `host`, behind what waits: its loss, where the
    /// write failed.
    pub(super) fn send(&mut self, host: HostNumber, message: &ToHost) -> Option<Input> {
        // One that failed was told as it came, and its loss is on its way.
        let link = (self.open.get_mut(&host)).filter(|link| !link.writer.state().ended())?;
        self.lines
            .observe(|| Json::of(message).map(|command| Observed::Synth(Synth::Command(command))));
        let mut frame = Vec::new();
        if let Err(error) = put_frame(&mut frame, |body| encode_to_host(message, body)) {
            return Some(lost(host, &error));
        }
        match link.writer.send(frame) {
            // Its failure was told as it came.
            Ok(()) | Err(Unsent::Ended) => None,
            Err(Unsent::Failed(error)) => Some(lost(host, &error)),
        }
    }

    /// Issues the next read of `host`: its loss, where that cannot be done.
    pub(super) fn read_on(
        &mut self,
        host: HostNumber,
        queue: &PortQueue<ForSpeech>,
    ) -> Option<Input> {
        match self.open.get_mut(&host)?.reader.read_on(queue) {
            Reading::Waiting | Reading::Yielded => None,
            Reading::Ended(Ok(())) => Some(lost(host, &"its pipe closed")),
            Reading::Ended(Err(error)) => Some(lost(host, &error)),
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
    pub(super) fn complete(&mut self, completion: &Completion) -> Came {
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
        let mut came = Came::default();
        for (host, link) in &mut self.open {
            if link.write_key == key {
                if let Err(error) = link.writer.complete(completion) {
                    came.inputs.push(lost(*host, &error));
                }
            } else if link.reader.key() == key {
                read(*host, &mut link.reader, completion, self.lines, &mut came);
            }
        }
        came
    }
}

/// Takes one completed read of `reader`: its whole frames, then its end if it
/// ended.
fn read(
    host: HostNumber,
    reader: &mut PortReader,
    completion: &Completion,
    lines: Carrier<carrier::Speech>,
    came: &mut Came,
) {
    let mut frames = Vec::new();
    let took = reader.take_one(completion, |parts| {
        let message = decode_from_host(parts.body, parts.raw)?;
        lines.observe(|| {
            Json::of(&answer(host, &message)).map(|answer| Observed::Synth(Synth::Answer(answer)))
        });
        let mut audio = None;
        frames.push(message.map_audio(|samples| {
            let chunk = Chunk::of(&samples);
            audio = Some(samples);
            chunk
        }));
        came.audio.push(audio);
        Ok(())
    });
    let ended = match took {
        Took::Open => None,
        Took::Ended(Ok(())) => Some("its pipe closed".to_owned()),
        Took::Ended(Err(error)) => Some(error.to_string()),
    };
    if ended.is_none() || !frames.is_empty() {
        came.inputs.push(Input::Read { host, frames });
    }
    if let Some(why) = ended {
        log::debug!(Category::Synthesizers, ?host, why, "a host's pipe ended");
        came.inputs.push(lost(host, &why));
    }
}

/// What the recording keeps of an answer of `host`: an audio chunk's measure
/// and a hash of its samples, never its audio, and every other answer whole.
fn answer(host: HostNumber, message: &hosting::FromHost) -> serde_json::Value {
    use hosting::FromHost;
    let answer = match message {
        FromHost::Ready(description) => json!({"ready": description}),
        FromHost::Unavailable(why) => json!({"unavailable": why}),
        FromHost::FirstAudio(part, timing) => {
            json!({"first_audio": {"timing": timing, "generation": part}})
        }
        FromHost::Pcm(part, Samples { format, samples }) => json!({"pcm": {
            "generation": part,
            "rate": format.sample_rate,
            "channels": format.channels,
            "samples": samples.len(),
            "quiet": quiet_frames(*format, samples),
            "hash": fnv1a(samples.iter().flat_map(|sample| sample.to_le_bytes())),
        }}),
        FromHost::Mark(part, mark) => json!({"mark": {"generation": part, "mark": mark}}),
        FromHost::Done(part) => json!({"done": part}),
        FromHost::Failed(part, why) => json!({"failed": {"generation": part, "why": why}}),
        FromHost::SettingApplied { refused, values } => {
            json!({"setting_applied": {"refused": refused, "values": values}})
        }
    };
    json!({"host": host, "answer": answer})
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_audio::{OutputGeneration, PcmFormat};
    use verbatim_speech::IndexMark;

    use super::*;

    /// An audio chunk is recorded by its measure and hash, never its samples; a
    /// mark and an end whole.
    #[test]
    fn an_answer_keeps_a_chunks_length_and_hash_not_its_audio() {
        let part = OutputGeneration(4);
        let kept = |message: &hosting::FromHost| answer(HostNumber(2), message);
        let audio = Samples {
            format: PcmFormat::mono(NonZeroU32::new(22_050).unwrap()),
            samples: vec![1, -100, 0],
        };
        assert_eq!(
            kept(&hosting::FromHost::Pcm(part, audio)),
            json!({"host": 2, "answer": {"pcm": {
                "generation": 4,
                "rate": 22_050,
                "channels": 1,
                "samples": 3,
                "quiet": 1,
                "hash": fnv1a([1, 0, 0x9c, 0xff, 0, 0]),
            }}})
        );
        let mark = IndexMark::Speech(verbatim_model::SpeechMark(2));
        assert_eq!(
            kept(&hosting::FromHost::Mark(part, mark)),
            json!({"host": 2, "answer": {"mark": {"generation": 4, "mark": {"Speech": 2}}}})
        );
        assert_eq!(
            kept(&hosting::FromHost::Done(part)),
            json!({"host": 2, "answer": {"done": 4}})
        );
    }
}
