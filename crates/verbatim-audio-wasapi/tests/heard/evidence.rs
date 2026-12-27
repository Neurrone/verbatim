//! What a failure says: where what was heard differs from what was given, what
//! the mixer asked of the device and when, and how busy the machine was.

use std::fmt::Write as _;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use verbatim_audio::{
    AudioDevice, AudioError, ChangedOver, ClockReading, LastTry, OpenedOn, Until,
};
use verbatim_model::OutputDevice;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetSystemTimes;

/// How many frames in a row, as they were given, say that the sound goes on.
const GOES_ON: usize = 32;

/// How what was heard first differs from what was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Difference {
    /// From `at`, `frames` were silent, and the sound went on where it would have
    /// been: that many were lost.
    Silenced { at: usize, frames: usize },
    /// From `at`, `frames` were heard at another level or as another sound, and
    /// the sound went on where it would have been.
    Altered { at: usize, frames: usize },
    /// After `at` and `between` frames of something else, the sound went on
    /// `skipped` frames too far.
    Jumped {
        at: usize,
        between: usize,
        skipped: usize,
    },
    /// After `at` and `between` frames of something else, silent or not, the sound
    /// went on `back` frames behind where it would have been.
    HeldBack {
        at: usize,
        between: usize,
        silent: bool,
        back: usize,
    },
    /// From `at` the sound did not go on.
    Ended { at: usize, silent: bool },
}

/// The first difference of at least `least` between `heard` and `given`.
pub(crate) fn difference(heard: &[f32], given: &[f32], least: f32) -> Option<Difference> {
    let same = |heard: &[f32], given: &[f32]| {
        heard
            .iter()
            .zip(given)
            .all(|(heard, given)| (heard - given).abs() < least)
    };
    let at = (0..given.len()).find(|&frame| !same(&heard[frame..=frame], &given[frame..=frame]))?;
    let silent = |to: usize| to > at && heard[at..to].iter().all(|sample| sample.abs() < least);
    let next = heard
        .windows(GOES_ON)
        .enumerate()
        .skip(at)
        .find_map(|(from, some)| {
            let on = given.windows(GOES_ON).position(|given| same(some, given))?;
            Some((from, on))
        });
    let Some((from, on)) = next else {
        return Some(Difference::Ended {
            at,
            silent: silent(heard.len()),
        });
    };
    let between = from - at;
    Some(if on > from {
        Difference::Jumped {
            at,
            between,
            skipped: on - from,
        }
    } else if on < from {
        Difference::HeldBack {
            at,
            between,
            silent: silent(from),
            back: from - on,
        }
    } else if silent(from) {
        Difference::Silenced {
            at,
            frames: between,
        }
    } else {
        Difference::Altered {
            at,
            frames: between,
        }
    })
}

/// The performance counter, in the units a capture's packets are timed in, of
/// 100 nanoseconds.
pub(crate) fn now() -> u64 {
    let (mut counter, mut frequency) = (0, 0);
    // SAFETY: each writes one local.
    unsafe {
        QueryPerformanceCounter(&raw mut counter).unwrap();
        QueryPerformanceFrequency(&raw mut frequency).unwrap();
    }
    u64::try_from(i128::from(counter) * 10_000_000 / i128::from(frequency)).unwrap()
}

/// The time the processors have been idle, and all their time.
pub(crate) struct Load(u64, u64);

/// The processors' time by now.
pub(crate) fn busy() -> Load {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: writes three locals.
    unsafe {
        GetSystemTimes(
            Some(&raw mut idle),
            Some(&raw mut kernel),
            Some(&raw mut user),
        )
    }
    .unwrap();
    let units =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) + u64::from(time.dwLowDateTime);
    // The kernel's time holds the idle time.
    Load(units(idle), units(kernel) + units(user))
}

impl Load {
    /// How busy they were since.
    pub(crate) fn since(&self) -> String {
        let now = busy();
        let all = (now.1 - self.1).max(1);
        format!("{}% busy", 100 - (100 * (now.0 - self.0) / all).min(100))
    }
}

/// The calls the mixer made into its device, with when each began and ended.
#[derive(Clone, Default)]
pub(crate) struct Calls(Arc<Mutex<Vec<(u64, u64, String)>>>);

impl Calls {
    /// Forgets the calls so far.
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// The calls, a line each, their times from `start`.
    pub(crate) fn told(&self, start: u64) -> String {
        let mut told = String::new();
        for (began, ended, call) in self.0.lock().unwrap().iter() {
            let from = (i128::from(*began) - i128::from(start)) / 10;
            let _ = write!(
                told,
                "\n  {from} us, {} us long: {call}",
                (ended - began) / 10
            );
        }
        told
    }
}

/// A device whose calls are kept.
pub(crate) struct Logged<D> {
    device: D,
    calls: Calls,
}

impl<D: AudioDevice> Logged<D> {
    pub(crate) fn new(device: D, calls: Calls) -> Self {
        Self { device, calls }
    }

    fn logged<T>(&mut self, call: impl FnOnce(&mut D) -> T, name: impl Fn(&T) -> String) -> T {
        let began = now();
        let answer = call(&mut self.device);
        let line = (began, now(), name(&answer));
        self.calls.0.lock().unwrap().push(line);
        answer
    }
}

impl<D: AudioDevice> AudioDevice for Logged<D> {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        self.logged(D::open, |buffer| format!("open: {buffer:?}"))
    }

    fn change_to(&mut self, output: OutputDevice) -> Result<ChangedOver, AudioError> {
        self.logged(
            |device| device.change_to(output),
            |changed| format!("change over: {changed:?}"),
        )
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        self.logged(D::queued_frames, |queued| format!("queued: {queued:?}"))
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        let frames = samples.len() / 2;
        self.logged(
            |device| device.write(samples),
            |done| format!("write {frames}: {done:?}"),
        )
    }

    fn start(&mut self) -> Result<(), AudioError> {
        self.logged(D::start, |done| format!("start: {done:?}"))
    }

    fn stop(&mut self) {
        self.logged(D::stop, |()| "stop".to_owned());
    }

    fn noise(&mut self, on: bool) -> Option<Duration> {
        self.device.noise(on)
    }

    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
        self.logged(
            |device| device.wait(until, timeout),
            |done| format!("wait: {done:?}"),
        )
    }

    fn needs_reopen(&self, went: LastTry) -> bool {
        self.device.needs_reopen(went)
    }

    fn opened_on(&self) -> OpenedOn {
        self.device.opened_on()
    }

    fn clock_position(&mut self) -> Option<ClockReading> {
        self.device.clock_position()
    }

    fn has_clock(&self) -> bool {
        self.device.has_clock()
    }
}

/// Each kind of difference, in a sound of no pattern.
#[test]
fn a_difference_is_named_by_its_place_length_and_kind() {
    let given: Vec<f32> = crate::sound(1).iter().map(|s| f32::from(*s)).collect();
    let of = |heard: Vec<f32>| difference(&heard, &given, 1.0);
    let with = |parts: &[&[f32]]| {
        let mut heard = parts.concat();
        heard.resize(given.len(), 0.0);
        heard
    };
    let quiet = [0.0; 480];
    assert_eq!(of(given.clone()), None);
    assert_eq!(
        of(with(&[&given[..960], &quiet, &given[1_440..]])),
        Some(Difference::Silenced {
            at: 960,
            frames: 480
        })
    );
    let half: Vec<f32> = given[..480].iter().map(|sample| sample / 2.0).collect();
    assert_eq!(
        of(with(&[&half, &given[480..]])),
        Some(Difference::Altered { at: 0, frames: 480 })
    );
    assert!(matches!(
        of(with(&[&given[..480], &given[960..]])),
        Some(Difference::Jumped {
            at: 480..,
            skipped: 480,
            ..
        })
    ));
    assert!(matches!(
        of(with(&[&given[..960], &given[480..]])),
        Some(Difference::HeldBack {
            at: 960..,
            silent: false,
            back: 480,
            ..
        })
    ));
    assert_eq!(
        of(with(&[&given[..960], &quiet, &given[960..]])),
        Some(Difference::HeldBack {
            at: 960,
            between: 480,
            silent: true,
            back: 480
        })
    );
    assert_eq!(
        of(with(&[&given[..1_440]])),
        Some(Difference::Ended {
            at: 1_440,
            silent: true
        })
    );
}
