//! How long after a key a reader is heard, whichever reader it is: it presses keys
//! in one window, captures what Windows plays, and takes each key's time from just
//! before its press to the first frame that sounds. Nothing of the reader is asked,
//! so Verbatim and NVDA are measured alike (`books/dev/src/how-to/measuring.md`).
//!
//! ```text
//! key_to_sound device
//! key_to_sound known [--count 20]
//! key_to_sound overlap [--count 20]
//! key_to_sound keys --window <text of its title> --keys down[,tab...] [--count 20]
//!     [--quiet-ms 1000] [--cut-after-ms <ms>] [--each]
//! ```
//!
//! - `device` prints what Windows says of the default output device's periods and
//!   latency.
//! - `known` plays a sound of its own at times it knows and says how far from them
//!   the capture has it: the error of every figure here.
//! - `overlap` times a sound that starts while speech or another sound plays, and
//!   speech that starts while a sound does, in Verbatim's mixer, whose sources share
//!   one stream; and a sound on a stream of its own, already open, beside the mixer's
//!   or cutting the sound before it there.
//! - `keys` presses the keys in turn, `--count` times in all. A key is pressed only
//!   while the window in front has the title, once nothing has sounded for
//!   `--quiet-ms` and a random part of 20 ms more has passed, so that keys do not
//!   fall in step with the device's 10 ms period. With `--cut-after-ms` it is pressed
//!   so long after the last answer began, while that is still spoken, and Control
//!   ends the last one. It prints two figures: to the first frame that is not
//!   silence, which is when a reader gave Windows sound, and to the first loud enough
//!   to be heard, which is the one to compare.
//!
//! A time is of when the audio engine took the frame, as the capture has it. The
//! driver's and the speakers' own delay come after, and are the same for any reader.
//! A key after which nothing sounds within three seconds is told as that, and is in
//! no figure. Nor is a key that cuts speech and is answered in under 20 ms, which is
//! counted as not told apart from what it cut: the figures of a reader that is often
//! so quick are too high. The key after either has nothing to cut, so it is in no
//! figure and no count.

// It calls Windows' interfaces, and a measuring tool may panic and compute freely.
#![allow(
    missing_docs,
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::cast_ptr_alignment,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::multiple_unsafe_ops_per_block,
    clippy::panic,
    clippy::print_stdout,
    clippy::unwrap_used
)]

#[path = "../../tests/heard/capture.rs"]
mod capture;
mod judge;
mod known;
mod overlap;

use std::collections::HashMap;
use std::time::Duration;

use capture::Capture;
use judge::{Heard, Stretch, heard, percentile};
use verbatim_audio::MIX;
use windows::Win32::Media::Audio::{
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient3, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_DOWN,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

/// A millisecond, in the 100 ns that Windows times packets in.
const MS: u64 = 10_000;

/// A frame at least this loud sounds: 60 dB below the loudest there is. Speech that
/// begins more quietly is taken to begin as it passes this.
const SOUNDS: f32 = 0.001;

/// A frame at least this loud is not silence, though it is not heard: 100 dB below
/// the loudest there is. The engine adds nothing of its own to a silent stream.
const FAINT: f32 = 0.000_01;

/// `AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR`: the packet's time is not to be trusted.
const TIME_WRONG: u32 = 4;

/// How long an answer is waited for.
const LIMIT: u64 = 3_000 * MS;

/// What Windows plays, as the stretches of it that sound.
struct Listener {
    capture: Capture,
    /// How loud a frame of `stretches` is.
    sounds: f32,
    stretches: Vec<Stretch>,
    /// The same, of all that is not silence.
    faint: Vec<Stretch>,
    /// Packets whose time Windows said was wrong, left out.
    untimed: usize,
    /// Frames Windows says it did not give, by the packets' positions.
    lost: u64,
    /// Where the next packet begins, by those.
    next: Option<u64>,
}

impl Listener {
    fn start() -> Self {
        Self {
            capture: Capture::of_all_on(&output()),
            sounds: SOUNDS,
            stretches: Vec::new(),
            faint: Vec::new(),
            untimed: 0,
            lost: 0,
            next: None,
        }
    }

    /// Takes what has been captured by `end` as it comes, until `done`.
    fn until(&mut self, end: u64, done: impl Fn(&[Stretch]) -> bool) {
        loop {
            self.capture.drain();
            for packet in &self.capture.told {
                let begins = self.next.unwrap_or(packet.position);
                self.lost += packet.position.saturating_sub(begins);
                self.next = Some(packet.position + u64::from(packet.frames));
                if packet.flags & TIME_WRONG != 0 {
                    self.untimed += 1;
                    continue;
                }
                let frames = usize::try_from(packet.frames).unwrap();
                let samples = &self.capture.left[packet.begins..packet.begins + frames];
                for (frame, sample) in samples.iter().enumerate() {
                    if sample.abs() < FAINT {
                        continue;
                    }
                    let into = u64::try_from(frame).unwrap() * 1_000 * MS;
                    let at = packet.at + into / u64::from(MIX.sample_rate.get());
                    judge::add(&mut self.faint, at);
                    if sample.abs() >= self.sounds {
                        judge::add(&mut self.stretches, at);
                    }
                }
            }
            self.capture.clear();
            let now = now();
            if now >= end || done(&self.stretches) {
                return;
            }
            let left = u32::try_from((end - now).div_ceil(MS)).unwrap();
            // SAFETY: an event that is never closed.
            unsafe { WaitForSingleObject(self.capture.arrived, left) };
        }
    }

    /// Waits until nothing has sounded for `quiet`, at most 60 seconds.
    fn quiet(&mut self, quiet: u64) {
        let limit = now() + 60_000 * MS;
        let mut end = now() + quiet;
        loop {
            self.until(end, |_| false);
            let last = self.stretches.last().map_or(0, |last| last.to);
            if last + quiet <= now() {
                return;
            }
            assert!(now() < limit, "it went on sounding for 60 seconds");
            end = last + quiet;
        }
    }
}

/// The performance counter, in 100 ns.
fn now() -> u64 {
    let (mut counter, mut frequency) = (0, 0);
    // SAFETY: each writes one local.
    unsafe {
        QueryPerformanceCounter(&raw mut counter).unwrap();
        QueryPerformanceFrequency(&raw mut frequency).unwrap();
    }
    u64::try_from(i128::from(counter) * 10_000_000 / i128::from(frequency)).unwrap()
}

/// Waits until the performance counter is at `at`: asleep, and awake for the last
/// 20 ms, which a sleep may overrun by.
fn wait_until(at: u64) {
    let asleep = at.saturating_sub(now()).saturating_sub(20 * MS);
    #[expect(
        clippy::disallowed_methods,
        reason = "a key is pressed at a time of its own, not after an event"
    )]
    std::thread::sleep(Duration::from_nanos(asleep * 100));
    while now() < at {
        std::hint::spin_loop();
    }
}

/// A random part of `most`: the counter's low bits, mixed.
fn part_of(most: u64) -> u64 {
    let mut bits = now();
    bits ^= bits << 13;
    bits ^= bits >> 7;
    bits ^= bits << 17;
    bits % most
}

/// The default output device, once this thread has joined COM.
fn output() -> IMMDevice {
    // SAFETY: plain COM calls on this thread, which joins COM first.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        let all: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
        all.GetDefaultAudioEndpoint(eRender, eConsole).unwrap()
    }
}

/// What Windows says of the default output device, and how often its engine runs
/// for a started stream of the least period it offers.
fn device() {
    let device = output();
    // SAFETY: plain COM calls on this thread; the format is freed once, after its
    // last use.
    unsafe {
        let client: IAudioClient3 = device.Activate(CLSCTX_ALL, None).unwrap();
        let format = client.GetMixFormat().unwrap();
        let (rate, channels, bits) = (
            (*format).nSamplesPerSec,
            (*format).nChannels,
            (*format).wBitsPerSample,
        );
        println!("format: {rate} Hz, {channels} channels, {bits} bits");
        let (mut usual, mut least) = (0, 0);
        client
            .GetDevicePeriod(Some(&raw mut usual), Some(&raw mut least))
            .unwrap();
        println!(
            "GetDevicePeriod: {} ms shared, {} ms at least, exclusive",
            usual as f64 / MS as f64,
            least as f64 / MS as f64
        );
        let (mut usual, mut step, mut least, mut most) = (0, 0, 0, 0);
        client
            .GetSharedModeEnginePeriod(
                format,
                &raw mut usual,
                &raw mut step,
                &raw mut least,
                &raw mut most,
            )
            .unwrap();
        let ms = |frames: u32| f64::from(frames) * 1_000.0 / f64::from(rate);
        println!(
            "GetSharedModeEnginePeriod: {} ms by default, {} at least, {} at most, in steps of {}",
            ms(usual),
            ms(least),
            ms(most),
            ms(step)
        );
        client
            .InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, least, format, None)
            .unwrap();
        println!(
            "a stream of the least period: GetStreamLatency {} ms, buffer {} ms",
            client.GetStreamLatency().unwrap() as f64 / MS as f64,
            ms(client.GetBufferSize().unwrap())
        );
        let passed = CreateEventW(None, false, false, None).unwrap();
        client.SetEventHandle(passed).unwrap();
        client.Start().unwrap();
        let (count, mut times) = (200, Vec::new());
        for _ in 0..count {
            WaitForSingleObject(passed, 1_000);
            times.push(now());
        }
        let apart = times
            .windows(2)
            .map(|two| between(two[0], two[1]))
            .collect();
        figures("it asked for more after", apart);
        let (mut now_used, mut frames) = (std::ptr::null_mut(), 0);
        client
            .GetCurrentSharedModeEnginePeriod(&raw mut now_used, &raw mut frames)
            .unwrap();
        println!("the engine's period with it started: {} ms", ms(frames));
        CoTaskMemFree(Some(now_used.cast()));
        CoTaskMemFree(Some(format.cast()));
    }
}

/// The key named `name`, and whether it is an extended one: without that, an arrow
/// is the numeric keypad's, which a reader has commands on.
fn key(name: &str) -> (VIRTUAL_KEY, KEYBD_EVENT_FLAGS) {
    match (name, name.as_bytes()) {
        ("down", _) => (VK_DOWN, KEYEVENTF_EXTENDEDKEY),
        ("up", _) => (VK_UP, KEYEVENTF_EXTENDEDKEY),
        ("tab", _) => (VK_TAB, KEYBD_EVENT_FLAGS(0)),
        ("control", _) => (VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
        (_, [letter]) if letter.is_ascii_alphanumeric() => (
            VIRTUAL_KEY(u16::from(letter.to_ascii_uppercase())),
            KEYBD_EVENT_FLAGS(0),
        ),
        _ => panic!("no key is named {name}: down, up, tab, control, a letter or a digit"),
    }
}

/// Presses and releases the key named `name` if the window in front has `title` in
/// its own, and says when, by the counter just before.
fn press(name: &str, title: &str) -> u64 {
    let (code, extended) = key(name);
    let event = |up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                // SAFETY: a plain call.
                wScan: u16::try_from(unsafe { MapVirtualKeyW(u32::from(code.0), MAPVK_VK_TO_VSC) })
                    .unwrap(),
                dwFlags: extended | up,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let events = [event(KEYBD_EVENT_FLAGS(0)), event(KEYEVENTF_KEYUP)];
    let mut text = [0; 512];
    // SAFETY: plain calls; the text's length is the array's.
    let length = unsafe { GetWindowTextW(GetForegroundWindow(), &mut text) };
    let front = String::from_utf16_lossy(&text[..usize::try_from(length).unwrap()]);
    assert!(
        front.contains(title),
        "{name} was not pressed: the window in front is {front:?}"
    );
    let at = now();
    // SAFETY: the events are well-formed and live through the call.
    let sent = unsafe { SendInput(&events, i32::try_from(size_of::<INPUT>()).unwrap()) };
    assert_eq!(sent, 2, "Windows refused the key {name}");
    at
}

/// Prints the figures of `all`, in milliseconds, under `name`.
fn figures(name: &str, mut all: Vec<f64>) {
    if all.is_empty() {
        println!("{name}: none");
        return;
    }
    all.sort_by(f64::total_cmp);
    println!(
        "{name}: {} of them, least {:.1}, P50 {:.1}, P95 {:.1}, most {:.1} ms",
        all.len(),
        all[0],
        percentile(&all, 50),
        percentile(&all, 95),
        all[all.len() - 1]
    );
}

/// The time from `from` to `to`, in milliseconds.
fn between(from: u64, to: u64) -> f64 {
    (i128::from(to) - i128::from(from)) as f64 / MS as f64
}

fn keys(options: &HashMap<String, String>, count: usize) {
    let number = |name: &str| options.get(name).map(|text| text.parse::<u64>().unwrap());
    let title = &options["window"];
    let names: Vec<&str> = options["keys"].split(',').collect();
    let quiet = number("quiet-ms").unwrap_or(1_000) * MS;
    let cut_after = number("cut-after-ms").map(|ms| ms * MS);
    let mut listener = Listener::start();
    let (mut answered, mut faint, mut silent, mut not_apart) = (Vec::new(), Vec::new(), 0, 0);
    // When the last answer began, where the next key is to cut it.
    let mut playing: Option<u64> = None;
    for (index, name) in names.iter().cycle().take(count).enumerate() {
        if let (Some(after), Some(began)) = (cut_after, playing) {
            wait_until(began + after + part_of(20 * MS));
        } else {
            listener.quiet(quiet);
            wait_until(now() + part_of(20 * MS));
        }
        let cuts = playing.take().is_some();
        let pressed = press(name, title);
        listener.until(pressed + LIMIT, |stretches| {
            matches!(heard(stretches, pressed, cuts), Heard::At(_))
        });
        let line = match heard(&listener.stretches, pressed, cuts) {
            Heard::At(at) => {
                // The first key of a run that cuts has nothing to cut.
                if cuts || cut_after.is_none() {
                    answered.push(between(pressed, at));
                    if let Heard::At(at) = heard(&listener.faint, pressed, cuts) {
                        faint.push(between(pressed, at));
                    }
                }
                playing = cut_after.map(|_| at);
                format!("{:.1} ms", between(pressed, at))
            }
            Heard::Nothing => {
                silent += 1;
                "nothing was heard".to_owned()
            }
            Heard::NotApart => {
                not_apart += 1;
                "what played was not told apart from it".to_owned()
            }
        };
        if options.contains_key("each") {
            let sounds: Vec<String> = listener
                .stretches
                .iter()
                .filter(|each| each.to >= pressed)
                .map(|each| {
                    let (from, to) = (between(pressed, each.from), between(pressed, each.to));
                    format!("{from:.1} to {to:.1}")
                })
                .collect();
            println!(
                "{} {name}: {line}; it sounded {}",
                index + 1,
                sounds.join(", ")
            );
        }
    }
    if cut_after.is_some() {
        press("control", title);
    }
    figures("from the key to the first frame that is not silence", faint);
    figures("from the key to its sound", answered);
    println!(
        "nothing heard after {silent}, not told apart after {not_apart}, packets with no time {}, frames not captured {}",
        listener.untimed, listener.lost
    );
}

fn main() {
    let mut arguments = std::env::args().skip(1).peekable();
    let command = arguments.next().unwrap_or_default();
    let mut options = HashMap::new();
    while let Some(name) = arguments.next() {
        let name = name.strip_prefix("--").expect("an option").to_owned();
        let value = arguments.next_if(|value| !value.starts_with("--"));
        options.insert(name, value.unwrap_or_default());
    }
    let count = options
        .get("count")
        .map_or(20, |text| text.parse().unwrap());
    match command.as_str() {
        "device" => device(),
        "known" => known::known(count),
        "overlap" => overlap::overlap(count),
        "keys" => keys(&options, count),
        _ => panic!(
            "device, known, overlap or keys; the top of examples/key_to_sound/main.rs says more"
        ),
    }
}
