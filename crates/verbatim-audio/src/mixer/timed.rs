//! The mixer's device, each call into it timed: one that takes longer than
//! [`STALLED`] is told to the delivery thread, which logs it. A driver may hold
//! any of these calls, and with it the audio thread; nothing watches for that
//! until these reports show that it is needed (ADR 0010).
//!
//! The reports go through a ring of their own, made before the audio thread
//! starts, so telling one takes no lock and allocates nothing. One that finds
//! it full, of [`REPORTS`] not yet logged, is lost, and counted: the next that
//! finds room tells how many were.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use rtrb::Producer;

use super::choice::Tried;
use super::state::DeviceReport;
use verbatim_model::OutputDevice;

use crate::{AudioDevice, AudioError, ChangedOver, ClockReading, LastTry, OpenedOn, Signal, Until};

/// How long a call into the device may take before it is told: less than the
/// device's queue lasts ([`DEVICE_QUEUE_MS`](crate::DEVICE_QUEUE_MS)), so a call
/// slow enough to be a gap in what plays is always told.
pub(crate) const STALLED: Duration = Duration::from_millis(50);

/// The reports the ring holds.
pub(crate) const REPORTS: usize = 64;

/// The device, its calls timed.
pub(crate) struct Timed {
    device: Box<dyn AudioDevice>,
    reports: Producer<DeviceReport>,
    /// To the delivery thread too: each output device chosen, once it was tried.
    tried: Sender<Tried>,
    /// The delivery thread's event.
    delivery: Arc<dyn Signal>,
    /// A call that takes longer is told: [`STALLED`], but in a test.
    limit: Duration,
    /// The reports lost since the last that said how many were.
    lost: u64,
}

impl Timed {
    pub(crate) fn new(
        device: Box<dyn AudioDevice>,
        (reports, tried): (Producer<DeviceReport>, Sender<Tried>),
        delivery: Arc<dyn Signal>,
    ) -> Self {
        Self {
            device,
            reports,
            tried,
            delivery,
            limit: STALLED,
            lost: 0,
        }
    }

    /// Tells the delivery thread `report`, and before it how many were lost.
    pub(crate) fn report(&mut self, report: DeviceReport) {
        if self.lost > 0 && self.reports.push(DeviceReport::Lost(self.lost)).is_ok() {
            self.lost = 0;
        }
        if self.reports.push(report).is_err() {
            self.lost = self.lost.saturating_add(1);
        }
        self.delivery.set();
    }

    /// Has the delivery thread answer a choice, after all that was reported before.
    pub(crate) fn answer(&mut self, tried: Tried) {
        // The delivery thread outlives this one; were it gone, the drop answers.
        let _ = self.tried.send(tried);
        self.delivery.set();
    }

    fn timed<T>(&mut self, call: &'static str, run: impl FnOnce(&mut dyn AudioDevice) -> T) -> T {
        let began = Instant::now();
        let answer = run(self.device.as_mut());
        let took = began.elapsed();
        if took > self.limit {
            self.report(DeviceReport::Stalled { call, took });
        }
        answer
    }
}

impl AudioDevice for Timed {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        self.timed("open", |device| device.open())
    }

    fn change_to(&mut self, output: OutputDevice) -> Result<ChangedOver, AudioError> {
        self.timed("change over", |device| device.change_to(output))
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        self.timed("read the queue", |device| device.queued_frames())
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.timed("write", |device| device.write(samples))
    }

    fn start(&mut self) -> Result<(), AudioError> {
        self.timed("start", |device| device.start())
    }

    fn stop(&mut self) {
        self.timed("stop", |device| device.stop());
    }

    fn noise(&mut self, on: bool) -> Option<Duration> {
        self.timed("play noise", |device| device.noise(on))
    }

    /// Not timed: it is where the audio thread rests.
    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
        self.device.wait(until, timeout)
    }

    fn needs_reopen(&self, went: LastTry) -> bool {
        self.device.needs_reopen(went)
    }

    fn opened_on(&self) -> OpenedOn {
        self.device.opened_on()
    }

    fn clock_position(&mut self) -> Option<ClockReading> {
        self.timed("read the clock", |device| device.clock_position())
    }

    fn has_clock(&self) -> bool {
        self.device.has_clock()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use rtrb::RingBuffer;

    use super::*;
    use crate::mixer::state::Change;
    use crate::{CondvarSignal, SilentDevice};

    /// How long each of [`Slow`]'s calls holds its caller, and longer.
    const HELD: Duration = Duration::from_micros(100);

    /// A device whose every call holds its caller for longer than [`HELD`].
    struct Slow;

    /// Returns once the clock has moved on by more than [`HELD`].
    fn hold() {
        let began = Instant::now();
        while began.elapsed() <= HELD {
            std::hint::spin_loop();
        }
    }

    impl AudioDevice for Slow {
        fn open(&mut self) -> Result<NonZeroU32, AudioError> {
            hold();
            SilentDevice::new().open()
        }
        fn change_to(&mut self, output: OutputDevice) -> Result<ChangedOver, AudioError> {
            hold();
            SilentDevice::new().change_to(output)
        }
        fn queued_frames(&mut self) -> Result<u32, AudioError> {
            hold();
            Ok(0)
        }
        fn write(&mut self, _: &[f32]) -> Result<(), AudioError> {
            hold();
            Ok(())
        }
        fn start(&mut self) -> Result<(), AudioError> {
            hold();
            Ok(())
        }
        fn stop(&mut self) {
            hold();
        }
        fn noise(&mut self, _: bool) -> Option<Duration> {
            hold();
            None
        }
        fn wait(&mut self, _: Until, _: Duration) -> Result<(), AudioError> {
            hold();
            Ok(())
        }
        fn clock_position(&mut self) -> Option<ClockReading> {
            hold();
            None
        }
    }

    /// Reports that find the ring full are counted, and the count is told with
    /// the next that finds room, once.
    #[test]
    fn reports_lost_to_a_full_ring_are_counted_and_told_with_the_next() {
        let (reports, mut told) = RingBuffer::new(2);
        let delivery = Arc::new(CondvarSignal::default());
        let mut device = Timed::new(
            Box::new(SilentDevice::new()),
            (reports, channel().0),
            delivery,
        );
        let failed = |number: u32| DeviceReport::Changed(Change::NotOpened(number.to_string()));
        for number in 1..=5 {
            device.report(failed(number));
        }
        assert_eq!(told.pop(), Ok(failed(1)));
        assert_eq!(told.pop(), Ok(failed(2)));
        device.report(failed(6));
        assert_eq!(told.pop(), Ok(DeviceReport::Lost(3)));
        // The count took the room of one, which is counted in its turn.
        device.report(failed(7));
        device.report(failed(8));
        assert_eq!(told.pop(), Ok(failed(6)));
        assert_eq!(told.pop(), Ok(failed(7)));
        device.report(failed(9));
        assert_eq!(told.pop(), Ok(DeviceReport::Lost(1)));
        assert_eq!(told.pop(), Ok(failed(9)));
        assert!(told.pop().is_err());
    }

    /// Each call that takes longer than the limit is told, by its name, and
    /// none that does not, the wait never.
    #[test]
    fn a_call_longer_than_the_limit_is_told_and_no_other() {
        let calls = |limit| {
            let (reports, mut told) = RingBuffer::new(REPORTS);
            let delivery = Arc::new(CondvarSignal::default());
            let mut device = Timed::new(Box::new(Slow), (reports, channel().0), delivery);
            device.limit = limit;
            device.open().unwrap();
            device.change_to(OutputDevice::Default).unwrap();
            device.queued_frames().unwrap();
            device.write(&[]).unwrap();
            device.start().unwrap();
            assert_eq!(device.clock_position(), None);
            device.stop();
            assert_eq!(device.noise(true), None);
            device.wait(Until::Woken, Duration::ZERO).unwrap();
            let mut calls = Vec::new();
            while let Ok(report) = told.pop() {
                let DeviceReport::Stalled { call, .. } = report else {
                    panic!("only stalls are told: {report:?}");
                };
                calls.push(call);
            }
            calls
        };
        assert_eq!(calls(Duration::MAX), [""; 0]);
        assert_eq!(
            calls(HELD),
            [
                "open",
                "change over",
                "read the queue",
                "write",
                "start",
                "read the clock",
                "stop",
                "play noise"
            ]
        );
    }
}
