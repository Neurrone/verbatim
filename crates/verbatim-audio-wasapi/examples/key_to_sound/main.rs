//! How long after a key a reader is heard, whichever reader it is: it presses keys
//! in one window, captures what Windows plays, and takes each key's time from just
//! before its press to the first frame loud enough to be heard. Nothing of the reader is asked,
//! so Verbatim and NVDA are measured alike (`books/dev/src/how-to/measuring.md`).
//!
//! ```text
//! key_to_sound known [--count 20]
//! key_to_sound overlap [--count 20]
//! key_to_sound keys --window <text of its title> --keys down[,tab...] [--count 20]
//!     [--quiet-ms 1000] [--cut-after-ms <ms>] [--limit-ms 3000] [--each] [--stretches]
//! ```
//!
//! - `known` plays a sound of its own at times it knows and says how far from them
//!   the capture has it: the error of every figure here. It does so with the audio
//!   engine running and stopped, and fails if a frame of the sound is missing.
//! - `overlap` times a sound that starts while speech or another sound plays, and
//!   speech that starts while a sound does, by Verbatim's mixer and its lane of sounds;
//!   and a sound on a stream that the tool opened before and drives itself, over speech
//!   or cutting the sound before it there.
//! - `keys` presses the keys in turn, `--count` times in all. A key is pressed only
//!   while the window in front has the title, once nothing has sounded for
//!   `--quiet-ms` and a random part of 20 ms more has passed, so that keys do not
//!   fall in step with the device's 10 ms period. With `--cut-after-ms` it is pressed
//!   so long after the last answer began, while that is still spoken, and Control
//!   ends the last one. It prints the time to the first frame loud enough to be heard,
//!   which no reader leaves out as silence, and says how loud that is (`judge.rs`).
//!
//! A time is of when the audio engine took the frame, as the capture has it. The
//! driver's and the speakers' own delay come after, and are the same for any reader.
//! A key is left out of the figures, and told by its reason, when nothing is heard
//! within `--limit-ms`, three seconds unless it is given; when what it cuts is not told
//! apart from the answer, such as one heard in under 20 ms, so the figures of a reader
//! that is often so quick are too high; and when the capture has a hole before the
//! answer: a packet that sounds and whose time Windows says is wrong, or frames that
//! Windows lost. A stop of the engine between two packets is no hole. With
//! `--cut-after-ms`, the first key and one after a key whose answer was not found have
//! nothing to cut, so they are left out too, whatever came of them. `--each` prints every
//! key. `--stretches` prints, at the end, when each key was pressed by the counter, in
//! 100 ns, and each stretch that sounded from it to the next, so that how long a cut
//! took and the silences inside an answer can be read.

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
use judge::{Captured, Heard, Levels, SPEECH, Stretch, percentile};
use verbatim_audio::MIX;
use windows::Win32::Media::Audio::{
    IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_DOWN,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

/// A millisecond, in the 100 ns that Windows times packets in.
const MS: u64 = 10_000;

/// How long an answer is waited for, unless `--limit-ms` says.
const LIMIT: u64 = 3_000;

/// What Windows plays, as it is captured.
struct Listener {
    capture: Capture,
    captured: Captured,
}

impl Listener {
    fn start(levels: Levels) -> Self {
        Self {
            capture: Capture::of_all_on(&output()),
            captured: Captured::new(levels),
        }
    }

    /// Takes what has been captured by `end` as it comes, until `done`.
    fn until(&mut self, end: u64, done: impl Fn(&Captured) -> bool) {
        loop {
            self.capture.drain();
            for packet in &self.capture.told {
                let frames = usize::try_from(packet.frames).unwrap();
                let samples = &self.capture.left[packet.begins..packet.begins + frames];
                self.captured.packet(packet, samples);
            }
            self.capture.clear();
            let now = now();
            if now >= end || done(&self.captured) {
                return;
            }
            let left = u32::try_from((end - now).div_ceil(MS)).unwrap();
            // SAFETY: an event that is never closed.
            unsafe { WaitForSingleObject(self.capture.arrived, left) };
        }
    }

    /// Waits until no packet has come for 200 ms, since the engine has stopped, at most
    /// 20 seconds.
    fn stopped(&mut self) {
        let limit = now() + 20_000 * MS;
        loop {
            let came = self.captured.packets;
            self.until(now() + 200 * MS, |_| false);
            if self.captured.packets == came {
                return;
            }
            assert!(now() < limit, "the audio engine ran on for 20 seconds");
        }
    }

    /// Waits until nothing has sounded for `quiet`, at most 60 seconds.
    fn quiet(&mut self, quiet: u64) {
        let limit = now() + 60_000 * MS;
        let mut end = now() + quiet;
        loop {
            self.until(end, |_| false);
            let last = self.captured.stretches.last().map_or(0, |last| last.to);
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

/// When `each` sounded, from the key pressed at `pressed`.
fn told(each: &Stretch, pressed: u64) -> String {
    let (from, to) = (between(pressed, each.from), between(pressed, each.to));
    let heard = each.heard.map_or_else(String::new, |at| {
        format!(", heard from {:.1}", between(pressed, at))
    });
    format!("{from:.1} to {to:.1}{heard}")
}

fn keys(options: &HashMap<String, String>, count: usize) {
    let number = |name: &str| options.get(name).map(|text| text.parse::<u64>().unwrap());
    let title = &options["window"];
    let names: Vec<&str> = options["keys"].split(',').collect();
    let quiet = number("quiet-ms").unwrap_or(1_000) * MS;
    let cut_after = number("cut-after-ms").map(|ms| ms * MS);
    let limit = number("limit-ms").unwrap_or(LIMIT) * MS;
    let mut presses = Vec::new();
    let mut listener = Listener::start(SPEECH);
    let mut answered = Vec::new();
    let (mut first, mut silent, mut not_apart, mut not_timed) = (0, 0, 0, 0);
    // When the last answer began, where the next key is to cut it.
    let mut playing: Option<u64> = None;
    for (index, name) in names.iter().cycle().take(count).enumerate() {
        if let (Some(after), Some(began)) = (cut_after, playing) {
            // Taken as it comes, since Windows keeps only so much of it.
            listener.until(began + after, |_| false);
            wait_until(now() + part_of(20 * MS));
        } else {
            listener.quiet(quiet);
            wait_until(now() + part_of(20 * MS));
        }
        let cuts = playing.take().is_some();
        let pressed = press(name, title);
        presses.push((*name, pressed));
        listener.until(pressed + limit, |captured| {
            matches!(captured.answer(pressed, cuts), Heard::At(_))
        });
        let heard = listener.captured.heard(pressed, cuts);
        // Past a hole it is not timed, and still plays.
        if let Heard::At(at) = listener.captured.answer(pressed, cuts) {
            playing = cut_after.map(|_| at);
        }
        let line = if cut_after.is_some() && !cuts {
            first += 1;
            "left out, it had nothing to cut".to_owned()
        } else {
            match heard {
                Heard::At(at) => {
                    answered.push(between(pressed, at));
                    format!("{:.1} ms", between(pressed, at))
                }
                Heard::Nothing => {
                    silent += 1;
                    "left out, nothing was heard".to_owned()
                }
                Heard::NotApart => {
                    not_apart += 1;
                    "left out, what played was not told apart from it".to_owned()
                }
                Heard::NotTimed => {
                    not_timed += 1;
                    "left out, the capture has a hole before it".to_owned()
                }
            }
        };
        if options.contains_key("each") {
            let sounds: Vec<String> = listener
                .captured
                .since(pressed, u64::MAX)
                .map(|each| told(each, pressed))
                .collect();
            println!(
                "{} {name}: {line}; it sounded {}",
                index + 1,
                sounds.join("; ")
            );
        }
    }
    if cut_after.is_some() {
        presses.push(("control", press("control", title)));
        listener.until(now() + 500 * MS, |_| false);
    }
    if options.contains_key("stretches") {
        for (index, (name, pressed)) in presses.iter().enumerate() {
            let next = presses.get(index + 1).map_or(u64::MAX, |next| next.1);
            let sounds: Vec<String> = listener
                .captured
                .since(*pressed, next)
                .map(|each| told(each, *pressed))
                .collect();
            println!(
                "stretches {} {name} at {pressed}: {}",
                index + 1,
                sounds.join("; ")
            );
        }
    }
    figures("from the key to its sound", answered);
    println!(
        "timed from {} of the loudest there is; what a key cuts sounds down to {}",
        SPEECH.heard, SPEECH.sounds
    );
    println!(
        "left out: {first} with nothing to cut, {silent} with nothing heard, {not_apart} not told apart, {not_timed} after a hole; packets with no time {}, frames lost {}, starts of a stopped engine {}",
        listener.captured.untimed, listener.captured.lost, listener.captured.starts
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
        "known" => known::known(count),
        "overlap" => overlap::overlap(count),
        "keys" => keys(&options, count),
        _ => panic!("known, overlap or keys; the top of examples/key_to_sound/main.rs says more"),
    }
}
