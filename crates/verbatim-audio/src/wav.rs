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
//! The file runs in step with real time from the instant the recording was asked
//! for, which it names itself, on the run's clock, in a chunk of its own, `vbst`,
//! between `fmt ` and `data`. Between utterances the mixer plays nothing, so the
//! writer fills the gaps with silence: a block is placed so that it ends at the
//! time the tap was given it. A recording asked for before the audio device has
//! opened, or while none can play, has no format yet: its file is made as the
//! first sound plays, or at its stop, and runs from when it was asked for all the
//! same. A stop fills it to the stop's own instant, within
//! [`SLACK_MS`], and is answered once the file is closed, with why it lacks sound
//! if it does.
//!
//! The header is brought up to date after every write, so the file is valid even
//! when Verbatim is ended without warning.
//!
//! [`MixerBuilder::record_sound`]: crate::MixerBuilder::record_sound

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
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
use crate::{AudioTap, DeviceFormat, Published, Signal};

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
pub struct SoundRecorder {
    on: Arc<AtomicBool>,
    requests: Sender<Request>,
    wake: Arc<dyn Signal>,
    /// The device's format now.
    format: Box<dyn Fn() -> Published + Send + Sync>,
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
        format: Published,
        lost: u64,
    },
    /// Write what played by `at`, and close the file.
    Stop {
        at: Instant,
        closed: SoundClosed,
        format: Published,
        lost: u64,
    },
}

/// What the writer does with what plays.
enum Sound {
    /// Nothing: no file is asked for.
    Off,
    /// It makes this file once there is a format to make it in.
    Waiting(Asked),
    /// It writes this file.
    Writing(Writer),
    /// Nothing more, for this reason, which the stop is told.
    Ended(String),
}

/// A file asked for: its path, when it starts, by both clocks, and the blocks
/// lost before it.
struct Asked {
    path: PathBuf,
    at: (Instant, u64),
    lost: u64,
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
    format: DeviceFormat,
    played_at: Instant,
}

/// The writer's side of the rings.
struct Played {
    samples: Consumer<f32>,
    blocks: Consumer<Block>,
}

/// A file being written.
struct Writer {
    path: PathBuf,
    file: File,
    started: Instant,
    /// Its start on the run's clock, in microseconds.
    at: u64,
    format: DeviceFormat,
    /// Frames written so far, silence included.
    frames: u64,
    /// The blocks lost before it.
    lost_before: u64,
}

/// The tap, for the mixer, and what turns it on and off. `wake` is an event of the
/// device's kind, and `thread` what makes the writer's thread. Where that cannot
/// start, which is logged, no sound is recorded and every stop of a file says so
/// ([`SoundRecorder::stop`]): what plays does not depend on it.
pub(crate) fn sound(
    wake: Arc<dyn Signal>,
    format: Box<dyn Fn() -> Published + Send + Sync>,
    clock: fn(Instant) -> u64,
    thread: thread::Builder,
) -> (SoundTap, SoundRecorder) {
    let (tap, recorder, asked, played) = parts(Arc::clone(&wake), format, clock);
    // Its requests and blocks go with it where it does not start.
    let started = thread
        .name("verbatim-sound-file".to_owned())
        .spawn(move || write_sound(&asked, played, wake.as_ref()));
    if let Err(error) = started {
        log::warning!(Category::Audio, %error, "the sound file's thread cannot start; no sound is recorded");
    }
    (tap, recorder)
}

/// What [`sound`] gives, and what its thread is given.
fn parts(
    wake: Arc<dyn Signal>,
    format: Box<dyn Fn() -> Published + Send + Sync>,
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
        format,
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
            format: (self.format)(),
            lost: self.lost.load(Ordering::Acquire),
        });
        // After the request, so that the writer has it by the first block.
        self.on.store(true, Ordering::Release);
        self.wake.set();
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
            format: (self.format)(),
            lost: self.lost.load(Ordering::Acquire),
        });
        self.wake.set();
    }
}

/// The writer thread: carries out each request and writes each block, woken by
/// either, until the tap has gone and every block is written.
fn write_sound(requests: &Receiver<Request>, mut played: Played, wake: &dyn Signal) {
    let mut sound = Sound::Off;
    loop {
        let over = played.blocks.is_abandoned();
        // Counted before the requests are read: a file's first block follows its
        // request.
        let mut ready = played.blocks.slots();
        while let Ok(request) = requests.try_recv() {
            match request {
                Request::Start {
                    path,
                    at,
                    format,
                    lost,
                } => {
                    let asked = Asked { path, at, lost };
                    sound = match format {
                        Published::Open { format, .. } => asked.made(format),
                        Published::Opening | Published::Absent => Sound::Waiting(asked),
                    };
                }
                Request::Stop {
                    at,
                    closed,
                    format,
                    lost,
                } => {
                    // A later block may be the next file's.
                    while played.next_by(at) && played.write_next(&mut sound) {
                        ready = ready.saturating_sub(1);
                    }
                    let written = match std::mem::replace(&mut sound, Sound::Off) {
                        // It is all silence, in the format there is by now.
                        Sound::Waiting(asked) => match format {
                            Published::Open { format, .. } => asked.made(format),
                            Published::Opening | Published::Absent => {
                                Sound::Ended("no audio device has opened".to_owned())
                            }
                        },
                        written @ (Sound::Off | Sound::Writing(_) | Sound::Ended(_)) => written,
                    };
                    closed(match written {
                        Sound::Off | Sound::Waiting(_) => Ok(()),
                        Sound::Writing(writer) => writer.close(at, lost),
                        Sound::Ended(why) => Err(why),
                    });
                }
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

impl Asked {
    /// The file made, for sound in `format`, or why it cannot be, which is
    /// logged.
    fn made(self, format: DeviceFormat) -> Sound {
        match Writer::create(&self.path, self.at, format, self.lost) {
            Ok(writer) => Sound::Writing(writer),
            Err(why) => {
                log::warning!(
                    Category::Audio,
                    path = %self.path.display(), why, "the sound file cannot be made; no sound is recorded"
                );
                Sound::Ended(why)
            }
        }
    }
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
        if let Sound::Waiting(asked) = sound
            && block.played_at >= asked.at.0
            && let Sound::Waiting(asked) = std::mem::replace(sound, Sound::Off)
        {
            *sound = asked.made(block.format);
        }
        if let Sound::Writing(writer) = sound
            && block.played_at >= writer.started
        {
            let (first, second) = chunk.as_slices();
            let written = writer.played([first, second], block.format, block.played_at);
            if let Err(why) = written {
                log::warning!(
                    Category::Audio,
                    path = %writer.path.display(), why, "no more sound is recorded"
                );
                *sound = Sound::Ended(why);
            }
        }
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
        format: DeviceFormat,
        lost: u64,
    ) -> Result<Self, String> {
        let failed = |error: io::Error| format!("the sound file cannot be made: {error}");
        let mut writer = Self {
            path: path.to_path_buf(),
            file: File::create_new(path).map_err(failed)?,
            started,
            at,
            format,
            frames: 0,
            lost_before: lost,
        };
        writer.write_header().map_err(failed)?;
        Ok(writer)
    }

    /// Writes `samples`, in `format`, which had just played at `played_at`, or why
    /// nothing more can be written.
    fn played(
        &mut self,
        samples: [&[f32]; 2],
        format: DeviceFormat,
        played_at: Instant,
    ) -> Result<(), String> {
        if (self.format.sample_rate, self.format.channels) != (format.sample_rate, format.channels)
        {
            // A device reopened in another format; the file keeps its own.
            return Err("the audio device changed its format, where the sound ends".to_owned());
        }
        self.write(samples, played_at)
            .map_err(|error| format!("the sound could not be written, and ends early: {error}"))
    }

    /// Fills the file with silence to `at`, and closes it; why it lacks sound, where
    /// it does, `lost` blocks having been lost by now.
    fn close(mut self, at: Instant, lost: u64) -> Result<(), String> {
        self.played([&[], &[]], self.format, at)?;
        match lost.saturating_sub(self.lost_before) {
            0 => Ok(()),
            lost => Err(format!(
                "the disk fell behind, and {lost} short pieces of the sound are silence"
            )),
        }
    }

    fn write(&mut self, samples: [&[f32]; 2], played_at: Instant) -> io::Result<()> {
        let channels = NonZeroU64::from(self.format.channels);
        let rate = u64::from(self.format.sample_rate.get());
        let [first, second] = samples;
        let block = count_u64(first.len().saturating_add(second.len())) / channels;
        // Where this block belongs: it had just finished playing when the
        // tap received it.
        let now = played_at.saturating_duration_since(self.started);
        let now = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
        let ends_at = now.saturating_mul(rate) / 1_000;
        let starts_at = ends_at.saturating_sub(block);
        let slack = SLACK_MS.saturating_mul(rate) / 1_000;
        if starts_at > self.frames.saturating_add(slack) {
            // A file is lengthened with zeros, which are silence.
            let frame = channels.get().saturating_mul(2);
            self.file
                .set_len(HEADER.saturating_add(starts_at.saturating_mul(frame)))?;
            self.frames = starts_at;
        }
        let mut bytes =
            Vec::with_capacity(first.len().saturating_add(second.len()).saturating_mul(2));
        for sample in first.iter().chain(second) {
            let value = float_to_i16(f64::from(sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)));
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.frames = self.frames.saturating_add(block);
        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&bytes)?;
        self.write_header()
    }

    /// Writes the header for the data written so far.
    fn write_header(&mut self) -> io::Result<()> {
        let end = self.file.seek(SeekFrom::End(0))?.max(HEADER);
        let data_bytes = u32::try_from(end.saturating_sub(HEADER)).unwrap_or(u32::MAX);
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

    fn played(&mut self, samples: &[f32], format: DeviceFormat) {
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
            format,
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
    use std::num::{NonZeroU16, NonZeroU32};
    use std::time::Duration;

    use super::*;
    use crate::CondvarSignal;

    /// One frame a millisecond, mono.
    const FORMAT: DeviceFormat = DeviceFormat {
        sample_rate: NonZeroU32::new(1_000).unwrap(),
        channels: NonZeroU16::MIN,
        buffer_frames: NonZeroU32::new(10).unwrap(),
    };

    const OPEN: Published = Published::Open {
        generation: 1,
        format: FORMAT,
    };

    /// Longer than any answer takes.
    const WAIT: Duration = Duration::from_secs(5);

    /// The start of every file here, on the run's clock.
    const AT: u64 = 0x0102_0304_0506_0708;

    /// A tap whose writer runs, and what turns it on and off.
    fn started() -> (SoundTap, SoundRecorder) {
        sound(
            Arc::new(CondvarSignal::default()),
            Box::new(|| OPEN),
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
        writer.played([&block, &[]], FORMAT, from).unwrap();
        writer
            .played([&block[..30], &block[30..]], FORMAT, after(300))
            .unwrap();
        let mut expected = [[HALF; 100], [0; 100], [HALF; 100]].concat();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));
        writer.close(after(320), 0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));

        let path = dir.join("longer.wav");
        let mut writer = Writer::create(&path, (from, AT), FORMAT, 0).unwrap();
        writer.played([&block, &[]], FORMAT, after(100)).unwrap();
        writer.close(after(450), 0).unwrap();
        expected = [vec![HALF; 100], vec![0; 350]].concat();
        assert_eq!(std::fs::read(&path).unwrap(), file(&expected));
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
            tap.played(&[1.0; 5], FORMAT);
            let from = Instant::now();
            recorder.start(path.clone());
            assert!(tap.on());
            for _ in 0..3 {
                tap.played(&[value; 5], FORMAT);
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

    /// Why a file lacks sound is its stop's answer: one that cannot be made, a
    /// device that changed its format, a device that never opened and blocks lost;
    /// and the next file is whole.
    #[test]
    fn a_stop_says_why_its_file_lacks_sound() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-faults");
        let (mut tap, recorder) = started();
        let there = dir.join("there.wav");
        std::fs::write(&there, b"another's").unwrap();
        recorder.start(there.clone());
        tap.played(&[0.5; 5], FORMAT);
        let why = stopped(&recorder).unwrap_err();
        assert!(why.contains("cannot be made"), "{why}");
        assert_eq!(std::fs::read(&there).unwrap(), b"another's");

        recorder.start(dir.join("changed.wav"));
        tap.played(&[0.5; 5], FORMAT);
        let stereo = DeviceFormat {
            channels: NonZeroU16::new(2).unwrap(),
            ..FORMAT
        };
        tap.played(&[0.5; 4], stereo);
        tap.played(&[0.5; 5], FORMAT);
        let why = stopped(&recorder).unwrap_err();
        assert!(why.contains("changed its format"), "{why}");
        assert_eq!(samples(&dir.join("changed.wav")), [HALF; 5]);

        recorder.start(dir.join("lost.wav"));
        tap.played(&vec![0.5; SAMPLES + 1], FORMAT);
        let why = stopped(&recorder).unwrap_err();
        assert!(why.contains("1 short pieces"), "{why}");

        recorder.start(dir.join("whole.wav"));
        assert_eq!(stopped(&recorder), Ok(()));

        for none in [Published::Opening, Published::Absent] {
            let wake = Arc::new(CondvarSignal::default());
            let (_tap, recorder) =
                sound(wake, Box::new(move || none), |_| AT, thread::Builder::new());
            recorder.start(dir.join("no-device.wav"));
            let why = stopped(&recorder).unwrap_err();
            assert!(why.contains("no audio device"), "{why}");
        }
    }

    /// A file asked for before the device has opened is made as the first sound
    /// plays, or at its stop once a device has opened, and starts when it was
    /// asked for.
    #[test]
    fn a_file_asked_for_before_the_device_opens_is_made_once_it_has() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-early");
        let open = Arc::new(AtomicBool::new(false));
        let is_open = Arc::clone(&open);
        let (mut tap, recorder) = sound(
            Arc::new(CondvarSignal::default()),
            Box::new(move || {
                if is_open.load(Ordering::SeqCst) {
                    OPEN
                } else {
                    Published::Opening
                }
            }),
            |_| AT,
            thread::Builder::new(),
        );
        recorder.start(dir.join("played.wav"));
        tap.played(&[0.5; 5], FORMAT);
        assert_eq!(stopped(&recorder), Ok(()));
        let mut held = samples(&dir.join("played.wav"));
        held.retain(|sample| *sample != 0);
        assert_eq!(held, [HALF; 5]);
        let bytes = std::fs::read(dir.join("played.wav")).unwrap();
        assert_eq!(bytes[44..52], AT.to_le_bytes(), "its start");

        recorder.start(dir.join("silent.wav"));
        open.store(true, Ordering::SeqCst);
        assert_eq!(stopped(&recorder), Ok(()));
        assert!(samples(&dir.join("silent.wav")).iter().all(|s| *s == 0));
    }

    /// A file stopped and the next started before the writer looks at either: each
    /// holds its own blocks, though all wait in the ring by then.
    #[test]
    fn a_start_just_after_a_stop_keeps_its_own_sound() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-quick-start");
        let wake: Arc<dyn Signal> = Arc::new(CondvarSignal::default());
        let (mut tap, recorder, asked, played) =
            parts(Arc::clone(&wake), Box::new(|| OPEN), |_| AT);
        let (closed, told) = mpsc::channel();
        for (name, value) in [("first.wav", 0.5), ("second.wav", 0.25)] {
            recorder.start(dir.join(name));
            for _ in 0..3 {
                tap.played(&[value; 5], FORMAT);
            }
            let closed = closed.clone();
            recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
            let stopped = Instant::now();
            while Instant::now() == stopped {}
        }
        drop(tap);
        write_sound(&asked, played, wake.as_ref());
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
        let (mut tap, recorder, asked, played) =
            parts(Arc::clone(&wake), Box::new(|| OPEN), |_| AT);
        let (closed, told) = mpsc::channel();
        for name in ["lost.wav", "whole.wav"] {
            recorder.start(dir.join(name));
            if name == "lost.wav" {
                tap.played(&vec![0.5; SAMPLES + 1], FORMAT);
            }
            let closed = closed.clone();
            recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
        }
        tap.played(&vec![0.5; SAMPLES + 1], FORMAT);
        drop(tap);
        write_sound(&asked, played, wake.as_ref());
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
        let (mut tap, recorder) = sound(wake, Box::new(|| OPEN), |_| AT, thread);
        assert_eq!(stopped(&recorder), Ok(()));
        recorder.start(dir.join("speech.wav"));
        for _ in 0..=BLOCKS {
            tap.played(&[0.5; 5], FORMAT);
        }
        let (closed, told) = mpsc::channel();
        recorder.stop(Box::new(move |why| closed.send(why).unwrap()));
        assert_eq!(told.recv(), Err(mpsc::RecvError));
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
        tap.played(&[0.5; 5], FORMAT);
        drop(tap);
        let until = Instant::now() + WAIT;
        // The writer's end closes the channel.
        while recorder
            .requests
            .send(Request::Stop {
                at: Instant::now(),
                closed: Box::new(|_| {}),
                format: OPEN,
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
        assert_eq!(told.recv(), Err(mpsc::RecvError));
    }
}
