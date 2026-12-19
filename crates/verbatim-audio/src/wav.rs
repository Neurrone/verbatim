//! Recording what Verbatim plays to a WAV file (decision D16).
//!
//! The recorder is an [`AudioTap`]: it receives every frame once it has
//! played, and writes it as 16-bit PCM. Between utterances the mixer plays
//! nothing, so the recorder fills the gaps with silence from the clock: a
//! block of frames that has just finished playing is placed so that it
//! ends at the time it was received. The file then runs in step with real
//! time from the moment its clock started. A recorder made with
//! [`WavRecorder::create`] starts its clock as it is made and writes the
//! start beside the file (`<file>.start`, Unix time in milliseconds), for
//! the old app's harness to line it up with a screen capture made by
//! another program. One made with [`WavRecorder::stamped`], a run
//! recording's at the `video` level (`books/dev/src/explanation/design/recording.md`, "The recording process"), starts its clock as the device first opens, reading the run's
//! clock at the same moment, and creates the file then, holding that
//! reading in a chunk of its own, `vbst`, between `fmt ` and `data`, so the
//! file names its own start.
//!
//! The header is brought up to date after every write, so the file is
//! valid even when Verbatim is ended without warning, as the end-to-end
//! harness ends it. The file is written on a thread of the recorder's own:
//! the tap runs on the audio thread, which a slow disk must never stall.
//! The tap pushes each block into a ring of samples and a ring of block
//! headers, allocated when the device first opens and holding a second of
//! its audio; a block that finds them full is dropped and counted, its time
//! becomes silence in the file as any gap does, and the writer logs the
//! count (`books/dev/src/explanation/design/ownership.md`).

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rtrb::{Consumer, Producer, RingBuffer};
use verbatim_log::{self as log, Category};

use crate::numbers::{count_u64, float_to_i16};
use crate::{AudioTap, DeviceFormat, Signal};

/// Block headers the rings hold: a block is a device period or so of
/// audio, so this is more than a second's.
const BLOCKS: usize = 256;

/// How far a block may be off its place on the clock before silence is
/// inserted: one device period and some, so ordinary scheduling jitter
/// does not add up to clicks of silence.
const SLACK_MS: u64 = 20;

/// Writes played audio to a WAV file, in step with real time.
pub struct WavRecorder {
    /// Hands the writer thread its ends of the rings, and the device's
    /// format, once the device opens.
    start: Option<Sender<Rings>>,
    /// The tap's ends of the rings, once the device has opened.
    rings: Option<(Producer<f32>, Producer<Block>)>,
    wake: Option<Arc<dyn Signal>>,
    /// Blocks dropped because the rings were full.
    dropped: Arc<AtomicU64>,
}

/// One played block's header: its samples follow in the sample ring.
struct Block {
    samples: usize,
    format: DeviceFormat,
    played_at: Instant,
}

/// The writer thread's ends of the rings, the event the tap sets, and the
/// device's format as it first opened.
struct Rings {
    samples: Consumer<f32>,
    blocks: Consumer<Block>,
    wake: Arc<dyn Signal>,
    format: DeviceFormat,
}

/// The writer before the device opens.
enum Waiting {
    /// A file made with its clock started, its start written beside it.
    Made(Writer),
    /// A file to be made as the device opens, its start read then from
    /// `clock`, in microseconds.
    Stamped { path: PathBuf, clock: fn() -> u64 },
}

/// The file's header.
#[derive(Clone, Copy)]
enum Layout {
    /// `RIFF`, `fmt ` and `data`: 44 bytes.
    Plain,
    /// With `vbst` holding the start, in microseconds on the run's clock,
    /// before `data`: 60 bytes.
    Stamped(u64),
}

impl Layout {
    /// The header's length.
    fn header(self) -> u64 {
        match self {
            Self::Plain => 44,
            Self::Stamped(_) => 60,
        }
    }
}

/// The writing thread's state.
struct Writer {
    path: PathBuf,
    file: File,
    started: Instant,
    /// The format of the file, set by the first audio.
    format: Option<DeviceFormat>,
    /// Its header.
    layout: Layout,
    /// Frames written so far, silence included.
    frames: u64,
    failed: bool,
}

impl WavRecorder {
    /// Creates `path` (and `<path>.start`, holding the creation time), and
    /// starts the recording's clock.
    ///
    /// # Errors
    ///
    /// Returns the error creating either file.
    pub fn create(path: &Path) -> io::Result<Self> {
        Self::waiting(Waiting::Made(Writer::create(path)?))
    }

    /// A recorder that creates `path` as the device first opens, holding
    /// `clock`'s reading then, in microseconds, as its start in a `vbst`
    /// chunk; its clock starts at that reading. A file that cannot be
    /// created is logged by the writer, and no audio is recorded.
    ///
    /// # Errors
    ///
    /// Returns the error starting the writer thread.
    pub fn stamped(path: &Path, clock: fn() -> u64) -> io::Result<Self> {
        Self::waiting(Waiting::Stamped {
            path: path.to_owned(),
            clock,
        })
    }

    fn waiting(waiting: Waiting) -> io::Result<Self> {
        let (start, started) = mpsc::channel::<Rings>();
        let dropped = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&dropped);
        thread::Builder::new()
            .name("verbatim-wav-recorder".to_owned())
            .spawn(move || write_blocks(waiting, &started, &counted))?;
        Ok(Self {
            start: Some(start),
            rings: None,
            wake: None,
            dropped,
        })
    }
}

/// The writer thread: once the device has opened, writes each block the
/// tap pushes, woken by the tap, until the tap has gone and every block is
/// written; logs the count of blocks dropped whenever it grows.
fn write_blocks(waiting: Waiting, started: &Receiver<Rings>, dropped: &AtomicU64) {
    let Ok(Rings {
        mut samples,
        mut blocks,
        wake,
        format,
    }) = started.recv()
    else {
        return;
    };
    let mut writer = match waiting {
        Waiting::Made(writer) => writer,
        Waiting::Stamped { path, clock } => match Writer::stamped(&path, clock, format) {
            Ok(writer) => writer,
            Err(error) => {
                log::warning!(
                    Category::Audio,
                    path = %path.display(), %error, "the sound file cannot be made; no audio is recorded"
                );
                return;
            }
        },
    };
    let writer = &mut writer;
    let mut logged = 0;
    loop {
        while let Ok(block) = blocks.pop() {
            let Ok(chunk) = samples.read_chunk(block.samples) else {
                break;
            };
            let (first, second) = chunk.as_slices();
            let mut played = Vec::with_capacity(block.samples);
            played.extend_from_slice(first);
            played.extend_from_slice(second);
            chunk.commit_all();
            writer.played(&played, block.format, block.played_at);
        }
        let count = dropped.load(Ordering::Acquire);
        if count > logged {
            logged = count;
            log::warning!(
                Category::Audio,
                path = %writer.path.display(), dropped = count, "the recording fell behind; blocks were dropped and their time is silence in the file"
            );
        }
        if blocks.is_abandoned() && blocks.is_empty() {
            return;
        }
        if let Err(error) = wake.wait() {
            log::defect!(Category::Audio, %error,
                path = %writer.path.display(), "the recording's wait failed; it stops");
            return;
        }
    }
}

impl Writer {
    /// Creates `path` and `<path>.start`, and starts the recording's clock.
    fn create(path: &Path) -> io::Result<Self> {
        let mut file = File::create(path)?;
        // The header's place; it is filled in once there is audio.
        file.write_all(&[0; 44])?;
        // The two clocks are read together, so the start time written for
        // other programs is the one the file keeps step with.
        let started = Instant::now();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_before| io::Error::other("the system's clock reads before 1970"))?
            .as_millis();
        let mut start = path.as_os_str().to_owned();
        start.push(".start");
        std::fs::write(PathBuf::from(start), now_ms.to_string())?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
            started,
            format: None,
            layout: Layout::Plain,
            frames: 0,
            failed: false,
        })
    }

    /// Reads `clock` and starts the recording's clock together, then
    /// creates `path` with a valid header holding that reading, for
    /// audio in `format`.
    fn stamped(path: &Path, clock: fn() -> u64, format: DeviceFormat) -> io::Result<Self> {
        let at = clock();
        let started = Instant::now();
        let mut writer = Self {
            path: path.to_path_buf(),
            file: File::create_new(path)?,
            started,
            format: Some(format),
            layout: Layout::Stamped(at),
            frames: 0,
            failed: false,
        };
        writer.write_header(format)?;
        Ok(writer)
    }

    fn write(
        &mut self,
        samples: &[f32],
        format: DeviceFormat,
        played_at: Instant,
    ) -> io::Result<()> {
        let format = *self.format.get_or_insert(format);
        let channels = NonZeroU64::from(format.channels);
        let block = count_u64(samples.len()) / channels;
        // Where this block belongs: it had just finished playing when the
        // tap received it.
        let now = u64::try_from(
            played_at
                .saturating_duration_since(self.started)
                .as_millis(),
        )
        .unwrap_or(u64::MAX);
        let ends_at = now.saturating_mul(u64::from(format.sample_rate.get())) / 1_000;
        let starts_at = ends_at.saturating_sub(block);
        let slack = SLACK_MS.saturating_mul(u64::from(format.sample_rate.get())) / 1_000;
        let mut bytes = Vec::with_capacity(samples.len().saturating_mul(2));
        if starts_at > self.frames.saturating_add(slack) {
            let silence = starts_at
                .saturating_sub(self.frames)
                .saturating_mul(channels.get());
            bytes.resize(usize::try_from(silence).unwrap_or(0).saturating_mul(2), 0);
            self.frames = starts_at;
        }
        for sample in samples {
            let value = float_to_i16(f64::from(sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)));
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.frames = self.frames.saturating_add(block);
        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&bytes)?;
        self.write_header(format)
    }

    /// Writes the header for the data written so far.
    fn write_header(&mut self, format: DeviceFormat) -> io::Result<()> {
        let length = self.layout.header();
        let end = self.file.seek(SeekFrom::End(0))?.max(length);
        let data_bytes = u32::try_from(end.saturating_sub(length)).unwrap_or(u32::MAX);
        let riff = u32::try_from(length.saturating_sub(8)).unwrap_or(u32::MAX);
        let channels = format.channels.get();
        let block_align = channels.saturating_mul(2);
        let mut header = Vec::with_capacity(60);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&(data_bytes.saturating_add(riff)).to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&channels.to_le_bytes());
        header.extend_from_slice(&format.sample_rate.get().to_le_bytes());
        header.extend_from_slice(
            &format
                .sample_rate
                .get()
                .saturating_mul(u32::from(block_align))
                .to_le_bytes(),
        );
        header.extend_from_slice(&block_align.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        match self.layout {
            Layout::Plain => {}
            Layout::Stamped(at) => {
                header.extend_from_slice(b"vbst");
                header.extend_from_slice(&8u32.to_le_bytes());
                header.extend_from_slice(&at.to_le_bytes());
            }
        }
        header.extend_from_slice(b"data");
        header.extend_from_slice(&data_bytes.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.flush()
    }
}

impl AudioTap for WavRecorder {
    /// Makes the rings the first time the device opens, a second of its
    /// audio, and hands the writer thread its ends.
    fn opened(&mut self, format: DeviceFormat, wake: &Arc<dyn Signal>) {
        let Some(start) = self.start.take() else {
            return;
        };
        let second = usize::try_from(format.sample_rate.get())
            .unwrap_or(usize::MAX)
            .saturating_mul(usize::from(format.channels.get()));
        let (sample_tap, samples) = RingBuffer::new(second);
        let (block_tap, blocks) = RingBuffer::new(BLOCKS);
        if start
            .send(Rings {
                samples,
                blocks,
                wake: Arc::clone(wake),
                format,
            })
            .is_ok()
        {
            self.rings = Some((sample_tap, block_tap));
            self.wake = Some(Arc::clone(wake));
        }
    }

    fn played(&mut self, samples: &[f32], format: DeviceFormat) {
        let (Some((sample_tap, block_tap)), Some(wake)) = (self.rings.as_mut(), &self.wake) else {
            return;
        };
        if samples.is_empty() {
            return;
        }
        if block_tap.is_full() || sample_tap.push_entire_slice(samples).is_err() {
            self.dropped.fetch_add(1, Ordering::AcqRel);
            return;
        }
        let _ = block_tap.push(Block {
            samples: samples.len(),
            format,
            played_at: Instant::now(),
        });
        wake.set();
    }
}

impl Drop for WavRecorder {
    /// Lets go of the rings, then wakes the writer, which finds them
    /// abandoned once it has written what they hold.
    fn drop(&mut self) {
        self.rings = None;
        if let Some(wake) = &self.wake {
            wake.set();
        }
    }
}

impl Writer {
    fn played(&mut self, samples: &[f32], format: DeviceFormat, played_at: Instant) {
        if self.failed {
            return;
        }
        if self.format.is_some_and(|recorded| {
            (recorded.sample_rate, recorded.channels) != (format.sample_rate, format.channels)
        }) {
            // A device reopened in another format; the file keeps its first.
            log::warning!(
                Category::Audio,
                path = %self.path.display(), "the audio device changed format; recording stops"
            );
            self.failed = true;
            return;
        }
        if let Err(error) = self.write(samples, format, played_at) {
            log::warning!(
                Category::Audio,
                path = %self.path.display(), %error, "recording audio failed; recording stops"
            );
            self.failed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_valid_wav_with_silence_where_nothing_played() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-silence-where-nothing-played");
        let path = dir.join("audio.wav");
        let format = DeviceFormat {
            sample_rate: std::num::NonZeroU32::new(1_000).unwrap(),
            channels: std::num::NonZeroU16::new(1).unwrap(),
            buffer_frames: std::num::NonZeroU32::new(10).unwrap(),
        };
        let unix_ms = || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis()
        };
        // The writer, as the recorder's thread runs it, given the times the
        // blocks finished playing: one at the start, one 300 ms in.
        let before = unix_ms();
        let mut writer = Writer::create(&path).unwrap();
        let after = unix_ms();
        let started = writer.started;
        writer.played(&[0.5; 100], format, started);
        writer.played(
            &[0.5; 100],
            format,
            started + std::time::Duration::from_millis(300),
        );
        drop(writer);

        // A 44-byte header for 600 bytes of 16-bit mono audio at 1,000
        // frames a second; then the first block, 100 frames of silence
        // filling the pause, and the second block, which was received
        // 300 ms in and so ends there. 0.5 is 16,383 as a 16-bit sample.
        let mut expected = Vec::new();
        expected.extend_from_slice(b"RIFF");
        expected.extend_from_slice(&636u32.to_le_bytes());
        expected.extend_from_slice(b"WAVEfmt ");
        expected.extend_from_slice(&16u32.to_le_bytes());
        expected.extend_from_slice(&1u16.to_le_bytes());
        expected.extend_from_slice(&1u16.to_le_bytes());
        expected.extend_from_slice(&1_000u32.to_le_bytes());
        expected.extend_from_slice(&2_000u32.to_le_bytes());
        expected.extend_from_slice(&2u16.to_le_bytes());
        expected.extend_from_slice(&16u16.to_le_bytes());
        expected.extend_from_slice(b"data");
        expected.extend_from_slice(&600u32.to_le_bytes());
        for value in [16_383i16, 0, 16_383] {
            for _ in 0..100 {
                expected.extend_from_slice(&value.to_le_bytes());
            }
        }
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        // The start time is the Unix time, in milliseconds, at which the
        // recording's clock started.
        let start: u128 = std::fs::read_to_string(dir.join("audio.wav.start"))
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (before..=after).contains(&start),
            "{start} was written, not a time between {before} and {after}"
        );
    }

    /// A stamped file is valid from its creation, with its start in `vbst`
    /// before `data`, and its sizes grow with the audio; nothing is
    /// written beside it.
    #[test]
    fn a_stamped_file_holds_its_start_before_its_audio() {
        let dir = verbatim_test_temp::TempFolder::new("audio-wav-stamped");
        let path = dir.join("speech.wav");
        let format = DeviceFormat {
            sample_rate: std::num::NonZeroU32::new(1_000).unwrap(),
            channels: std::num::NonZeroU16::new(1).unwrap(),
            buffer_frames: std::num::NonZeroU32::new(10).unwrap(),
        };
        let mut writer = Writer::stamped(&path, || 0x0102_0304_0506_0708, format).unwrap();
        let header = |data: u32| {
            let mut expected = Vec::new();
            expected.extend_from_slice(b"RIFF");
            expected.extend_from_slice(&(52 + data).to_le_bytes());
            expected.extend_from_slice(b"WAVEfmt ");
            expected.extend_from_slice(&16u32.to_le_bytes());
            expected.extend_from_slice(&1u16.to_le_bytes());
            expected.extend_from_slice(&1u16.to_le_bytes());
            expected.extend_from_slice(&1_000u32.to_le_bytes());
            expected.extend_from_slice(&2_000u32.to_le_bytes());
            expected.extend_from_slice(&2u16.to_le_bytes());
            expected.extend_from_slice(&16u16.to_le_bytes());
            expected.extend_from_slice(b"vbst");
            expected.extend_from_slice(&8u32.to_le_bytes());
            expected.extend_from_slice(&0x0102_0304_0506_0708_u64.to_le_bytes());
            expected.extend_from_slice(b"data");
            expected.extend_from_slice(&data.to_le_bytes());
            expected
        };
        assert_eq!(std::fs::read(&path).unwrap(), header(0));
        let started = writer.started;
        writer.played(
            &[0.5; 10],
            format,
            started + std::time::Duration::from_millis(10),
        );
        drop(writer);
        let mut expected = header(20);
        for _ in 0..10 {
            expected.extend_from_slice(&16_383i16.to_le_bytes());
        }
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        assert!(!dir.join("speech.wav.start").exists());
    }
}
