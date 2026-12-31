//! Recording what Verbatim plays to a sound file (decision D16), on and off
//! while the audio thread runs, for a recording's video.
//!
//! The tap is made once, with the mixer ([`MixerBuilder::record_sound`]), with
//! two rings, one of samples and one of block headers, and a thread that writes.
//! [`SoundRecorder`] turns it on and off: a flag the audio thread reads, and a
//! request to the writer, which opens and closes the file. So nothing moves to or
//! from the audio thread, and while the flag is off it copies nothing, nothing
//! wakes the writer and no file is open. While it is on, the tap pushes each block
//! of frames that has played; a block that finds the rings full is lost and
//! counted, since a slow disk must never stall the audio thread.
//!
//! The sounds tied to no utterance, which play beside the mixer, come from their own
//! threads, each once, as it ends, with its frames and when it began: the writer adds
//! it to what the file holds there. So a recording stopped amid a sound, or ended
//! without warning amid one, lacks that sound.
//!
//! The file runs in step with real time from the instant the recording was asked
//! for, which it names itself, on the run's clock, in a chunk of its own, `vbst`,
//! between `fmt ` and `data`. Between utterances the mixer plays nothing, so the
//! writer fills the gaps with silence: a block is placed so that it ends at the
//! time the tap was given it. Where no device plays it is whole, and silent. A stop fills it to the stop's own instant, within
//! [`SLACK_MS`], and is answered once the file is closed, with why it lacks sound
//! if it does.
//!
//! The header is brought up to date before every write, so where Verbatim is ended
//! without warning, or a write fails, the file holds no more than its header says,
//! though it may hold less: how much is there is told by the file's length alone.
//! Sound past what the header says is read by ffmpeg as chunks, eight bytes at a
//! time: 41 MB of silence took it 47 seconds (run 51581924165).
//!
//! [`MixerBuilder::record_sound`]: crate::MixerBuilder::record_sound

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};
use verbatim_log::{self as log, Category};

use crate::numbers::{count_u64, float_to_i16};
use crate::{AudioTap, PcmFormat, Signal};

/// Block headers the ring holds: a block is a device period or so of
/// audio, so this is more than a second's.
const BLOCKS: usize = 256;

/// Samples the ring holds: over two seconds at 48 kHz in stereo. Its memory is
/// touched only once sound is recorded.
const SAMPLES: usize = 1 << 18;

/// How far a block may be off its place on the clock before silence is
/// inserted: one device period and some, so ordinary scheduling jitter
/// does not add up to clicks of silence.
const SLACK_MS: u64 = 20;

/// The header's length: `RIFF`, `fmt `, `vbst` and `data`.
const HEADER: u64 = 60;

/// Told once a file is closed: why it lacks sound that played, if it does.
pub type SoundClosed = Box<dyn FnOnce(Result<(), String>) + Send>;

/// Turns the recording of what is played on and off, from any one thread: neither
/// waits for the audio thread or the disk.
#[derive(Clone)]
pub struct SoundRecorder {
    on: Arc<AtomicBool>,
    requests: Sender<Request>,
    wake: Arc<dyn Signal>,
    /// Places an instant on the run's clock, in microseconds.
    clock: fn(Instant) -> u64,
    /// Blocks lost because the rings were full, which the tap counts.
    lost: Arc<AtomicU64>,
}

/// What the writer is asked. Each carries the blocks lost by then, since the writer
/// may look only after more are.
enum Request {
    /// Make this file, whose clock starts at `at`.
    Start {
        path: PathBuf,
        /// The start, and its reading of the run's clock.
        at: (Instant, u64),
        lost: u64,
    },
    /// Write what played by `at`, and close the file.
    Stop {
        at: Instant,
        closed: SoundClosed,
        lost: u64,
    },
    /// Add a sound that played beside the mixer: its first `heard` samples, from when it
    /// `began`.
    Heard {
        frames: Arc<[f32]>,
        heard: usize,
        began: Instant,
    },
}

/// What the writer does with what plays.
enum Sound {
    /// Nothing: no file is asked for.
    Off,
    /// It writes this file.
    Writing(Writer),
    /// Nothing more, for this reason, which the stop is told.
    Ended(String),
}

/// The audio thread's side: the rings' producers.
pub(crate) struct SoundTap {
    on: Arc<AtomicBool>,
    samples: Producer<f32>,
    /// Let go of first, by [`Drop`], so that the writer it wakes finds it gone.
    blocks: Option<Producer<Block>>,
    wake: Arc<dyn Signal>,
    /// Blocks lost because the rings were full.
    lost: Arc<AtomicU64>,
}

/// One played block's header: its samples follow in the sample ring.
struct Block {
    samples: usize,
    played_at: Instant,
}

/// The writer's side of the rings.
struct Played {
    samples: Consumer<f32>,
    blocks: Consumer<Block>,
}

/// What a [`Writer`] writes to: a file, which a test watches between its writes.
trait Output: Read + Write + Seek {
    /// Lengthens it to `length` bytes with zeros.
    fn lengthen(&mut self, length: u64) -> io::Result<()>;
}

impl Output for File {
    fn lengthen(&mut self, length: u64) -> io::Result<()> {
        self.set_len(length)
    }
}

/// A file being written.
struct Writer<O = File> {
    path: PathBuf,
    file: O,
    started: Instant,
    /// Its start on the run's clock, in microseconds.
    at: u64,
    format: PcmFormat,
    /// Where the next block goes: the frames up to the end of the last, silence
    /// included. A sound may go on past it, so it is not where the file ends.
    next: u64,
    /// Frames the file holds, those being written among them.
    held: u64,
    /// The blocks lost before it.
    lost_before: u64,
}

/// The tap, for the mixer that renders `format`, and what turns it on and off. `wake` is an event of the
/// device's kind, and `thread` what makes the writer's thread. Where that cannot
/// start, which is logged, no sound is recorded and every stop of a file says so
/// ([`SoundRecorder::stop`]): what plays does not depend on it.
pub(crate) fn sound(
    wake: Arc<dyn Signal>,
    format: PcmFormat,
    clock: fn(Instant) -> u64,
    thread: thread::Builder,
) -> (SoundTap, SoundRecorder) {
    let (tap, recorder, asked, played) = parts(Arc::clone(&wake), clock);
    // Its requests and blocks go with it where it does not start.
    let started = thread
        .name("verbatim-sound-file".to_owned())
        .spawn(move || write_sound(&asked, played, wake.as_ref(), format));
    if let Err(error) = started {
        log::warning!(Category::Audio, %error, "the sound file's thread cannot start; no sound is recorded");
    }
    (tap, recorder)
}

/// What [`sound`] gives, and what its thread is given.
fn parts(
    wake: Arc<dyn Signal>,
    clock: fn(Instant) -> u64,
) -> (SoundTap, SoundRecorder, Receiver<Request>, Played) {
    let (sample_tap, samples) = RingBuffer::new(SAMPLES);
    let (block_tap, blocks) = RingBuffer::new(BLOCKS);
    let (requests, asked) = mpsc::channel();
    let on = Arc::new(AtomicBool::new(false));
    let lost = Arc::new(AtomicU64::new(0));
    let played = Played { samples, blocks };
    let tap = SoundTap {
        on: Arc::clone(&on),
        samples: sample_tap,
        blocks: Some(block_tap),
        wake: Arc::clone(&wake),
        lost: Arc::clone(&lost),
    };
    let recorder = SoundRecorder {
        on,
        requests,
        wake,
        clock,
        lost,
    };
    (tap, recorder, asked, played)
}

impl SoundRecorder {
    /// Records what plays from now on into `path`, a new file. One that cannot be
    /// made is logged, and [`Self::stop`]'s answer says so.
    pub fn start(&self, path: PathBuf) {
        let at = Instant::now();
        // Refused only where the writer has ended, which the stop is told.
        let _ = self.requests.send(Request::Start {
            path,
            at: (at, (self.clock)(at)),
            lost: self.lost.load(Ordering::Acquire),
        });
        // After the request, so that the writer has it by the first block.
        self.on.store(true, Ordering::Release);
        self.wake.set();
    }

    /// Adds the first `heard` samples of a sound that played beside the mixer, from when
    /// it `began`, to the file, if one is written.
    pub(crate) fn heard(&self, frames: Arc<[f32]>, heard: usize, began: Instant) {
        if self.on.load(Ordering::Acquire) {
            let _ = self.requests.send(Request::Heard {
                frames,
                heard,
                began,
            });
            self.wake.set();
        }
    }

    /// Ends the file that is written: `closed` is told once it is closed, on the
    /// writer's thread, or dropped where there is no writer. With none started
    /// since the last stop, it is told at once, here.
    pub fn stop(&self, closed: SoundClosed) {
        if !self.on.swap(false, Ordering::AcqRel) {
            return closed(Ok(()));
        }
        let _ = self.requests.send(Request::Stop {
            at: Instant::now(),
            closed,
            lost: self.lost.load(Ordering::Acquire),
        });
        self.wake.set();
    }
}

/// The writer thread: carries out each request and writes each block, woken by
/// either, until the tap has gone and every block is written.
fn write_sound(
    requests: &Receiver<Request>,
    mut played: Played,
    wake: &dyn Signal,
    format: PcmFormat,
) {
    let mut sound = Sound::Off;
    loop {
        let over = played.blocks.is_abandoned();
        // Counted before the requests are read: a file's first block follows its
        // request.
        let mut ready = played.blocks.slots();
        while let Ok(request) = requests.try_recv() {
            match request {
                Request::Start { path, at, lost } => {
                    sound = Sound::made(&path, at, format, lost);
                }
                Request::Stop { at, closed, lost } => {
                    // A later block may be the next file's.
                    while played.next_by(at) && played.write_next(&mut sound) {
                        ready = ready.saturating_sub(1);
                    }
                    closed(match std::mem::replace(&mut sound, Sound::Off) {
                        Sound::Off => Ok(()),
                        Sound::Writing(writer) => writer.close(at, lost),
                        Sound::Ended(why) => Err(why),
                    });
                }
                Request::Heard {
                    frames,
                    heard,
                    began,
                } => sound.write(|writer| {
                    let heard = frames.get(..heard).unwrap_or(&frames);
                    writer.heard(heard, began)
                }),
            }
        }
        for _ in 0..ready {
            played.write_next(&mut sound);
        }
        if over {
            return;
        }
        if let Err(error) = wake.wait() {
            log::defect!(Category::Audio, %error, "the sound file's wait failed; no more sound is recorded");
            return;
        }
    }
}

impl Sound {
    /// The file at `path` made ([`Writer::create`]), or why it cannot be, which is
    /// logged.
    fn made(path: &Path, at: (Instant, u64), format: PcmFormat, lost: u64) -> Self {
        match Writer::create(path, at, format, lost) {
            Ok(writer) => Self::Writing(writer),
            Err(why) => {
                log::warning!(
                    Category::Audio,
                    path = %path.display(), why, "the sound file cannot be made; no sound is recorded"
                );
                Self::Ended(why)
            }
        }
    }

    /// Has the file written by `write`, if there is one, which ends where that fails.
    fn write(&mut self, write: impl FnOnce(&mut Writer) -> io::Result<()>) {
        if let Self::Writing(writer) = self
            && let Err(error) = write(writer)
        {
            let why = unwritten(&error);
            log::warning!(
                Category::Audio,
                path = %writer.path.display(), why, "no more sound is recorded"
            );
            *self = Self::Ended(why);
        }
    }
}

/// Why nothing more is written, after `error`.
fn unwritten(error: &io::Error) -> String {
    format!("the sound could not be written, and ends early: {error}")
}

impl Played {
    /// Whether there is a next block, which had played by `at`.
    fn next_by(&self, at: Instant) -> bool {
        self.blocks.peek().is_ok_and(|block| block.played_at <= at)
    }

    /// Takes the next block, if there is one, and writes it to `sound`: whether
    /// there was. One that ended before the file's start is no part of it.
    fn write_next(&mut self, sound: &mut Sound) -> bool {
        let Ok(block) = self.blocks.pop() else {
            return false;
        };
        // Pushed before the block's header.
        let Ok(chunk) = self.samples.read_chunk(block.samples) else {
            return false;
        };
        sound.write(|writer| {
            if block.played_at < writer.started {
                return Ok(());
            }
            let (first, second) = chunk.as_slices();
            writer.played([first, second], block.played_at)
        });
        chunk.commit_all();
        true
    }
}

impl Writer {
    /// Creates `path`, with a valid header, for sound in `format` from `started`,
    /// which the run's clock read as `at`, `lost` blocks having been lost before.
    fn create(
        path: &Path,
        (started, at): (Instant, u64),
        format: PcmFormat,
        lost: u64,
    ) -> Result<Self, String> {
        File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|file| Self::over(file, path, (started, at), format, lost))
            .map_err(|error| format!("the sound file cannot be made: {error}"))
    }
}

impl<O: Output> Writer<O> {
    /// [`Writer::create`] over `file`, just made at `path` and empty.
    fn over(
        file: O,
        path: &Path,
        (started, at): (Instant, u64),
        format: PcmFormat,
        lost: u64,
    ) -> io::Result<Self> {
        let mut writer = Self {
            path: path.to_path_buf(),
            file,
            started,
            at,
            format,
            next: 0,
            held: 0,
            lost_before: lost,
        };
        writer.write_header()?;
        Ok(writer)
    }

    /// Fills the file with silence to `at`, and closes it; why it lacks sound, where
    /// it does, `lost` blocks having been lost by now.
    fn close(mut self, at: Instant, lost: u64) -> Result<(), String> {
        self.played([&[], &[]], at)
            .map_err(|error| unwritten(&error))?;
        match lost.saturating_sub(self.lost_before) {
            0 => Ok(()),
            lost => Err(format!(
                "the disk fell behind, and {lost} short pieces of the sound are silence"
            )),
        }
    }

    /// Writes a block, `samples`, which had just played at `played_at`: after the last,
    /// or, where that ended longer before than the slack, where the clock has it.
    fn played(&mut self, samples: [&[f32]; 2], played_at: Instant) -> io::Result<()> {
        let count = samples[0].len().saturating_add(samples[1].len());
        let block = count_u64(count) / NonZeroU64::from(self.format.channels);
        let rate = u64::from(self.format.sample_rate.get());
        let starts_at = self.frames(self.started, played_at).saturating_sub(block);
        let slack = SLACK_MS.saturating_mul(rate) / 1_000;
        if starts_at > self.next.saturating_add(slack) {
            self.next = starts_at;
        }
        let from = self.next;
        self.next = from.saturating_add(block);
        self.mix(from, samples)
    }

    /// Adds `samples`, heard beside the mixer from when they `began`, but for what was
    /// heard before the file's start.
    fn heard(&mut self, samples: &[f32], began: Instant) -> io::Result<()> {
        let before = self.frames(began, self.started);
        let before = before.saturating_mul(u64::from(self.format.channels.get()));
        let before = usize::try_from(before).unwrap_or(usize::MAX);
        match samples.get(before..) {
            Some(samples) => self.mix(self.frames(self.started, began), [samples, &[]]),
            None => Ok(()),
        }
    }

    /// The frames that play between two times; none where `to` is the earlier.
    fn frames(&self, from: Instant, to: Instant) -> u64 {
        let between = to.saturating_duration_since(from).as_micros();
        let rate = u64::from(self.format.sample_rate.get());
        u64::try_from(between)
            .unwrap_or(u64::MAX)
            .saturating_mul(rate)
            / 1_000_000
    }

    /// Adds `samples` to what the file holds from frame `from` on, lengthened first
    /// with silence to where they end.
    fn mix(&mut self, from: u64, samples: [&[f32]; 2]) -> io::Result<()> {
        let channels = u64::from(self.format.channels.get());
        let place =
            |frame: u64| HEADER.saturating_add(frame.saturating_mul(channels).saturating_mul(2));
        let count = samples[0].len().saturating_add(samples[1].len());
        let end = from.saturating_add(count_u64(count) / NonZeroU64::from(self.format.channels));
        if end > self.held {
            self.held = end;
            self.write_header()?;
            // A file is lengthened with zeros, which are silence.
            self.file.lengthen(place(end))?;
        }
        let mut bytes = vec![0; count.saturating_mul(2)];
        self.file.seek(SeekFrom::Start(place(from)))?;
        self.file.read_exact(&mut bytes)?;
        let held = bytes.as_chunks_mut::<2>().0.iter_mut();
        for (held, sample) in held.zip(samples.into_iter().flatten()) {
            let value = float_to_i16(f64::from(sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)));
            *held = i16::from_le_bytes(*held)
                .saturating_add(value)
                .to_le_bytes();
        }
        self.file.seek(SeekFrom::Start(place(from)))?;
        self.file.write_all(&bytes)
    }

    /// Writes the header for the frames that the file holds or is about to.
    fn write_header(&mut self) -> io::Result<()> {
        let frame = u64::from(self.format.channels.get()).saturating_mul(2);
        let data_bytes = u32::try_from(self.held.saturating_mul(frame)).unwrap_or(u32::MAX);
        let channels = self.format.channels.get();
        let rate = self.format.sample_rate.get();
        let block_align = channels.saturating_mul(2);
        let mut header = Vec::with_capacity(60);
        header.extend_from_slice(b"RIFF");
        // All that follows this word.
        header.extend_from_slice(&data_bytes.saturating_add(52).to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&channels.to_le_bytes());
        header.extend_from_slice(&rate.to_le_bytes());
        header.extend_from_slice(&rate.saturating_mul(u32::from(block_align)).to_le_bytes());
        header.extend_from_slice(&block_align.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(b"vbst");
        header.extend_from_slice(&8u32.to_le_bytes());
        header.extend_from_slice(&self.at.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&data_bytes.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)
    }
}

impl AudioTap for SoundTap {
    fn on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    fn played(&mut self, samples: &[f32]) {
        let Some(blocks) = &mut self.blocks else {
            return;
        };
        if samples.is_empty() {
            return;
        }
        if blocks.is_full() || self.samples.push_entire_slice(samples).is_err() {
            self.lost.fetch_add(1, Ordering::AcqRel);
            return;
        }
        let _ = blocks.push(Block {
            samples: samples.len(),
            played_at: Instant::now(),
        });
        self.wake.set();
    }
}

impl Drop for SoundTap {
    /// Lets go of the blocks, then wakes the writer, which finds them
    /// abandoned once it has written what they hold.
    fn drop(&mut self) {
        self.blocks = None;
        self.wake.set();
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use super::*;
    use crate::CondvarSignal;

    /// One frame a millisecond, mono.
    const FORMAT: PcmFormat = PcmFormat::mono(NonZeroU32::new(1_000).unwrap());

    /// Longer than any answer takes.
    const WAIT: Duration = Duration::from_secs(5);

    /// The start of every file here, on the run's clock.
    const AT: u64 = 0x0102_0304_0506_0708;

    /// A tap whose writer runs, and what turns it on and off.
    fn started() -> (SoundTap, SoundRecorder) {
        sound(
            Arc::new(CondvarSignal::default()),
            FORMAT,
            |_| AT,
            thread::Builder::new(),
        )
    }

    /// Stops the file, answered once it is closed.
    fn stopped(recorder: &SoundRecorder) -> Result<(), String> {
        let (closed, told) = mpsc::channel();
        recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
        told.recv_timeout(WAIT).expect("the stop is answered")
    }

    /// A file's bytes: `data` samples of 16-bit mono at 1,000 a second.
    fn file(data: &[i16]) -> Vec<u8> {
        let bytes = u32::try_from(data.len() * 2).unwrap();
        let mut file = Vec::new();
        file.extend_from_slice(b"RIFF");
        file.extend_from_slice(&(52 + bytes).to_le_bytes());
        file.extend_from_slice(b"WAVEfmt ");
        file.extend_from_slice(&16u32.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&1_000u32.to_le_bytes());
        file.extend_from_slice(&2_000u32.to_le_bytes());
        file.extend_from_slice(&2u16.to_le_bytes());
        file.extend_from_slice(&16u16.to_le_bytes());
        file.extend_from_slice(b"vbst");
        file.extend_from_slice(&8u32.to_le_bytes());
        file.extend_from_slice(&AT.to_le_bytes());
        file.extend_from_slice(b"data");
        file.extend_from_slice(&bytes.to_le_bytes());
        for sample in data {
            file.extend_from_slice(&sample.to_le_bytes());
        }
        file
    }

    /// The samples of the file at `path`, which is whole.
    fn samples(path: &Path) -> Vec<i16> {
        let read = std::fs::read(path).unwrap();
        let samples: Vec<i16> = read[60..]
            .as_chunks()
            .0
            .iter()
            .map(|two| i16::from_le_bytes(*two))
            .collect();
        assert_eq!(read, file(&samples), "its header holds its length");
        samples
    }

    /// 0.5 as a 16-bit sample.
    const HALF: i16 = 16_383;

    /// A file is valid from its making, its start in `vbst` before `data`. The
    /// first block, 100 frames of silence filling the pause, and the second block,
    /// which was received 300 ms in and so ends there, follow; then silence to the
    /// stop's instant, but for a gap within the slack.
    #[test]
    fn a_file_holds_its_start_and_silence_where_nothing_played() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-silence");
        let path = dir.join("speech.wav");
        let from = Instant::now();
        let after = |ms| from + Duration::from_millis(ms);
        let mut writer = Writer::create(&path, (from, AT), FORMAT, 0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), file(&[]));
        let block = [0.5; 100];
        writer.played([&block, &[]], from).unwrap();
        writer
            .played([&block[..30], &block[30..]], after(300))
            .unwrap();
        let mut expected = [[HALF; 100], [0; 100], [HALF; 100]].concat();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));
        writer.close(after(320), 0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));

        let path = dir.join("longer.wav");
        let mut writer = Writer::create(&path, (from, AT), FORMAT, 0).unwrap();
        writer.played([&block, &[]], after(100)).unwrap();
        writer.close(after(450), 0).unwrap();
        expected = [vec![HALF; 100], vec![0; 350]].concat();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));
    }

    /// A file that is read after each change made to it, as a kill there would
    /// leave it.
    struct Watched {
        file: File,
        path: PathBuf,
        /// How many of the changes left it short of what its header counts.
        short: usize,
    }

    impl Watched {
        /// Checks that the header counts all the sound the file holds.
        fn changed(&mut self) {
            let read = std::fs::read(&self.path).unwrap();
            let counted = u32::from_le_bytes(read[56..60].try_into().unwrap());
            let held = u32::try_from(read.len() - 60).unwrap();
            assert!(held <= counted, "{held} bytes held, {counted} counted");
            if held < counted {
                self.short += 1;
            }
        }
    }

    impl Write for Watched {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let written = self.file.write(bytes)?;
            self.changed();
            Ok(written)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }

    impl Read for Watched {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            self.file.read(bytes)
        }
    }

    impl Seek for Watched {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.file.seek(to)
        }
    }

    impl Output for Watched {
        fn lengthen(&mut self, length: u64) -> io::Result<()> {
            self.file.lengthen(length)?;
            self.changed();
            Ok(())
        }
    }

    /// Wherever Verbatim is ended, the file holds no sound its header does not
    /// count: after each write of a block, of a silence before one, of a sound past
    /// them, and of the silence to the stop.
    #[test]
    fn a_file_never_holds_more_than_its_header_counts() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-order");
        let path = dir.join("speech.wav");
        let from = Instant::now();
        let after = |ms| from + Duration::from_millis(ms);
        let watched = Watched {
            file: File::options()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap(),
            path: path.clone(),
            short: 0,
        };
        let mut writer = Writer::over(watched, &path, (from, AT), FORMAT, 0).unwrap();
        let block = [0.5; 100];
        writer.played([&block, &[]], after(100)).unwrap();
        writer.played([&block, &[]], after(300)).unwrap();
        // The header of each block.
        assert_eq!(writer.file.short, 2);
        writer.heard(&[0.5; 20], after(330)).unwrap();
        assert_eq!(writer.file.short, 3);
        writer.close(after(450), 0).unwrap();
        let expected = [
            vec![HALF; 100],
            vec![0; 100],
            vec![HALF; 100],
            vec![0; 30],
            vec![HALF; 20],
            vec![0; 100],
        ]
        .concat();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));
    }

    /// A sound that ends amid a block of speech, or past the last, is added where it was
    /// heard, and the speech goes on unbroken: the next block follows the last, though the
    /// file holds more. Of one that began before the file, the rest is there.
    #[test]
    fn a_sound_is_added_where_it_was_heard_and_leaves_speech_unbroken() {
        const EIGHTH: i16 = 4_095;
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-sounds");
        let path = dir.join("speech.wav");
        let from = Instant::now();
        let after = |ms| from + Duration::from_millis(ms);
        let mut writer = Writer::create(&path, (after(0), AT), FORMAT, 0).unwrap();
        writer.played([&[0.5; 10], &[]], after(10)).unwrap();
        // Told before the block of speech it ended in.
        writer.heard(&[0.125; 10], after(5)).unwrap();
        writer.played([&[0.5; 10], &[]], after(20)).unwrap();
        writer.played([&[0.5; 10], &[]], after(30)).unwrap();
        writer.heard(&[0.125; 10], after(40)).unwrap();
        writer.heard(&[0.125; 10], after(25)).unwrap();
        writer.close(after(50), 0).unwrap();
        let both = HALF + EIGHTH;
        let expected = [
            vec![HALF; 5],
            vec![both; 10],
            vec![HALF; 10],
            vec![both; 5],
            vec![EIGHTH; 5],
            vec![0; 5],
            vec![EIGHTH; 10],
        ]
        .concat();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));

        let path = dir.join("amid.wav");
        let mut writer = Writer::create(&path, (after(100), AT), FORMAT, 0).unwrap();
        writer.heard(&[0.25; 5], after(90)).unwrap();
        writer.heard(&[0.125; 10], after(94)).unwrap();
        writer.close(after(100), 0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), file(&[EIGHTH; 4]));
    }

    /// Two files, one after the other: each holds the blocks given while it was on
    /// and no other, is closed when its stop is answered, and is as long as the time
    /// between. A block given late, as by an audio thread that read the flag before
    /// the stop, is no part of the next file. A stop with no file is answered.
    #[test]
    fn a_tap_turns_on_and_off_and_on_again() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-on-and-off");
        let (mut tap, recorder) = started();
        assert!(!tap.on());
        assert_eq!(stopped(&recorder), Ok(()));
        for (name, value) in [("first.wav", 0.5), ("second.wav", 0.25)] {
            let path = dir.join(name);
            tap.played(&[1.0; 5]);
            let from = Instant::now();
            recorder.start(path.clone());
            assert!(tap.on());
            for _ in 0..3 {
                tap.played(&[value; 5]);
            }
            assert_eq!(stopped(&recorder), Ok(()));
            let took = from.elapsed().as_millis();
            assert!(!tap.on());
            // Nobody has it open.
            std::fs::rename(&path, dir.join("closed.wav")).unwrap();
            let held = samples(&dir.join("closed.wav"));
            let level = if name == "first.wav" { HALF } else { 8_191 };
            let played: Vec<i16> = held.iter().copied().filter(|sample| *sample != 0).collect();
            assert_eq!(played, [level; 15]);
            let longest = took.max(15) + 5;
            assert!(
                u128::try_from(held.len()).unwrap() <= longest,
                "{} in {took}",
                held.len()
            );
        }
    }

    /// Why a file lacks sound is its stop's answer: one that cannot be made
    /// and blocks lost; and the next file is whole.
    #[test]
    fn a_stop_says_why_its_file_lacks_sound() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-faults");
        let (mut tap, recorder) = started();
        let there = dir.join("there.wav");
        std::fs::write(&there, b"another's").unwrap();
        recorder.start(there.clone());
        tap.played(&[0.5; 5]);
        let why = stopped(&recorder).unwrap_err();
        assert!(why.contains("cannot be made"), "{why}");
        assert_eq!(std::fs::read(&there).unwrap(), b"another's");

        recorder.start(dir.join("lost.wav"));
        tap.played(&vec![0.5; SAMPLES + 1]);
        let why = stopped(&recorder).unwrap_err();
        assert!(why.contains("1 short pieces"), "{why}");

        recorder.start(dir.join("whole.wav"));
        assert_eq!(stopped(&recorder), Ok(()));
    }

    /// A file asked for while no device plays, so that the tap is given nothing, is
    /// whole and silent, from when it was asked for to its stop.
    #[test]
    fn a_file_with_no_device_is_whole_and_silent() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-no-device");
        let (_tap, recorder) = started();
        let from = Instant::now();
        recorder.start(dir.join("silent.wav"));
        // Longer than the slack, so that its end is filled.
        let least = Duration::from_millis(SLACK_MS * 2);
        while from.elapsed() < least {
            thread::yield_now();
        }
        assert_eq!(stopped(&recorder), Ok(()));
        let held = samples(&dir.join("silent.wav"));
        assert_ne!(held, Vec::<i16>::new());
        assert!(held.iter().all(|sample| *sample == 0));
        let bytes = std::fs::read(dir.join("silent.wav")).unwrap();
        assert_eq!(bytes[44..52], AT.to_le_bytes(), "its start");
    }

    /// A file stopped and the next started before the writer looks at either: each
    /// holds its own blocks, though all wait in the ring by then.
    #[test]
    fn a_start_just_after_a_stop_keeps_its_own_sound() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-quick-start");
        let wake: Arc<dyn Signal> = Arc::new(CondvarSignal::default());
        let (mut tap, recorder, asked, played) = parts(Arc::clone(&wake), |_| AT);
        let (closed, told) = mpsc::channel();
        for (name, value) in [("first.wav", 0.5), ("second.wav", 0.25)] {
            recorder.start(dir.join(name));
            for _ in 0..3 {
                tap.played(&[value; 5]);
            }
            let closed = closed.clone();
            recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
            let stopped = Instant::now();
            while Instant::now() == stopped {}
        }
        drop(tap);
        write_sound(&asked, played, wake.as_ref(), FORMAT);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [Ok(()), Ok(())]);
        for (name, level) in [("first.wav", HALF), ("second.wav", 8_191)] {
            let mut held = samples(&dir.join(name));
            held.retain(|sample| *sample != 0);
            assert_eq!(held, [level; 15], "{name}");
        }
    }

    /// A block lost before the writer looks at the file's start is told as the file
    /// closes, and none lost after its stop is.
    #[test]
    fn a_block_lost_before_the_writer_looks_is_told() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-lost-early");
        let wake: Arc<dyn Signal> = Arc::new(CondvarSignal::default());
        let (mut tap, recorder, asked, played) = parts(Arc::clone(&wake), |_| AT);
        let (closed, told) = mpsc::channel();
        for name in ["lost.wav", "whole.wav"] {
            recorder.start(dir.join(name));
            if name == "lost.wav" {
                tap.played(&vec![0.5; SAMPLES + 1]);
            }
            let closed = closed.clone();
            recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
        }
        tap.played(&vec![0.5; SAMPLES + 1]);
        drop(tap);
        write_sound(&asked, played, wake.as_ref(), FORMAT);
        let [Err(why), Ok(())] = &told.try_iter().collect::<Vec<_>>()[..] else {
            panic!("the first lost a block, and the second none");
        };
        assert!(why.contains("1 short pieces"), "{why}");
    }

    /// Without its thread, the tap is there and what plays is not kept back: a
    /// start fails nothing, its stop's answer is dropped, which its asker sees, and
    /// a stop with nothing started is answered, since it lacks no sound.
    #[test]
    fn a_writer_that_cannot_start_leaves_the_rest() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-no-thread");
        // More than any process's address space.
        let thread = thread::Builder::new().stack_size(1 << 60);
        let wake = Arc::new(CondvarSignal::default());
        let (mut tap, recorder) = sound(wake, FORMAT, |_| AT, thread);
        assert_eq!(stopped(&recorder), Ok(()));
        recorder.start(dir.join("speech.wav"));
        for _ in 0..=BLOCKS {
            tap.played(&[0.5; 5]);
        }
        let (closed, told) = mpsc::channel();
        recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
        let told = told.recv_timeout(WAIT);
        assert_eq!(told, Err(mpsc::RecvTimeoutError::Disconnected));
        assert_eq!(stopped(&recorder), Ok(()));
    }

    /// Once the tap has gone with its mixer, the writer ends, what the tap gave
    /// before written; a stop asked for later has its answer dropped, which its
    /// asker sees.
    #[test]
    fn a_stop_after_the_mixer_is_dropped() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-mixer-gone");
        let path = dir.join("speech.wav");
        let (mut tap, recorder) = started();
        recorder.start(path.clone());
        tap.played(&[0.5; 5]);
        drop(tap);
        let until = Instant::now() + WAIT;
        // The writer's end closes the channel.
        while recorder
            .requests
            .send(Request::Stop {
                at: Instant::now(),
                closed: Box::new(|_| {}),
                lost: 0,
            })
            .is_ok()
        {
            assert!(Instant::now() < until, "the writer stays");
            thread::yield_now();
        }
        assert!(samples(&path).starts_with(&[HALF; 5]));
        let (closed, told) = mpsc::channel();
        recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
        let told = told.recv_timeout(WAIT);
        assert_eq!(told, Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
