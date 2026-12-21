//! Where the hook thread sends what each key caused ([`KeyPorts`]): each
//! key's effect on speech to the speech queue's port, and each key Core
//! takes something from put in Core's ring, in the order the hook decided
//! them, with nothing between the hook and the ports to reorder them.
//!
//! The hook is given this one concrete type rather than callbacks, so that
//! no code that blocks can be handed to the hook thread: the lookups are
//! in tables made when the hook starts and never changed, the posts are
//! completion-port posts, and `cargo xtask ci` checks this module as it
//! checks the hook's own (`xtask/src/ownership.rs`, the hook rule).
//!
//! A post a port refuses, which only a system out of memory or Core's full
//! ring does, is kept on the hook thread and posted again ahead of the
//! next key's posts to the same port ([`Posts`]), with no lock and no
//! timer.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use verbatim_input::{Decision, FromHook, HookedKey, KeyEvent, KeySource, KeySpeechEffect};
use verbatim_model::KeySeq;
use verbatim_process::link::{RingPoster, RingRefused, RingSent};
use verbatim_process::port_queue::Poster;
use verbatim_protocol::peer::Time;
use verbatim_recording::recorder::carrier::Hook;
use verbatim_recording::recorder::{Carrier, Stamped};
use verbatim_speech::QueueItem;

use crate::KeyReport;

/// The last key the hook saw: its time in microseconds since the Unix
/// epoch shifted left one bit, the low bit set when it typed text, so the
/// hook thread stores both at once without a lock; zero before the first
/// key. The latency line times the speech queued after it from it.
#[derive(Debug, Default)]
pub struct LastKey(AtomicU64);

impl LastKey {
    /// No key seen yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that the hook saw a key at `at_us`, and whether it typed
    /// text.
    pub fn saw(&self, at_us: u64, typed: bool) {
        self.0
            .store(at_us << 1 | u64::from(typed), Ordering::Relaxed);
    }

    /// The last key seen, its time and whether it typed text; `None`
    /// before the first.
    #[must_use]
    pub fn get(&self) -> Option<(u64, bool)> {
        let word = self.0.load(Ordering::Relaxed);
        (word != 0).then_some((word >> 1, word & 1 == 1))
    }

    /// The last key seen, parsed: the word is zero only before the first
    /// key, since the run's clock reads microseconds since the Unix epoch,
    /// so no key's time is zero (ADR 0011, "Logging and latency").
    #[must_use]
    pub fn read(&self) -> SeenKey {
        match self.get() {
            None => SeenKey::NoneYet,
            Some((at, typed)) => SeenKey::Pressed {
                at: Time(at),
                typed,
            },
        }
    }
}

/// The last key the hook saw, as [`LastKey::read`] parses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeenKey {
    /// No key yet.
    NoneYet,
    /// A key pressed at `at`, which typed text when `typed`.
    Pressed {
        /// When the hook saw it, on the run's clock.
        at: Time,
        /// Whether it typed text.
        typed: bool,
    },
}

/// What the hook thread carries out for each key: its effect on speech,
/// then the key's decision, then its reports.
pub(crate) trait Outlet: Send {
    /// Carries out a key press's effect on speech, for key `key_seq`.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq);
    /// Takes the key `event`, numbered `key_seq` (a release its press's),
    /// sent by `source` and decided at `at_us` as `decision` says, after
    /// its effect on speech and before its reports.
    fn decided(
        &mut self,
        key_seq: KeySeq,
        at_us: u64,
        event: (KeyEvent, KeySource),
        decision: &Decision,
    );
    /// Takes what a key caused, after its effect on speech.
    fn report(&mut self, report: KeyReport);
    /// Whether it takes the text a key types and the keys passed that
    /// type none, so that the hook translates a key only for ports that
    /// read what it typed.
    fn takes_typing(&self) -> bool;
}

/// Where the hook thread sends what each key caused: Core's ring, the
/// speech queue's port, and the last key the latency line reads. Owned by
/// the hook thread.
pub struct KeyPorts(Box<dyn Outlet>);

impl KeyPorts {
    /// Ports for the rewrite's Core: each key's effect on speech posted to
    /// the speech queue's port `speech`, then each key Core takes something
    /// from ([`HookedKey::for_core`]) put in Core's ring `core`, which Core
    /// resolves as it takes it, and a harness's numbered stroke's end
    /// behind it. Core is told nothing else: it makes its own commands
    /// from each key.
    ///
    /// They take no lock: the ring's push is wait-free, and a channel's
    /// inbox does not type-check. Each post is stamped by `hook`, which
    /// writes no line.
    ///
    /// ```compile_fail,E0308
    /// # use verbatim_input::FromHook;
    /// # use std::sync::Arc;
    /// # use verbatim_input_windows::{KeyPorts, LastKey};
    /// # use verbatim_process::link::RootPort;
    /// # use verbatim_process::port_queue::port_queue;
    /// # use verbatim_recording::recorder::{Carrier, unrecorded};
    /// let port = RootPort::<FromHook>::new().expect("a port");
    /// let (speech, _taken) = port_queue().expect("a port");
    /// let _ = KeyPorts::to_core(port.inbox(), speech, Arc::new(LastKey::new()), Carrier::of(unrecorded()));
    /// ```
    #[must_use]
    pub fn to_core(
        core: RingPoster<Stamped<FromHook>>,
        speech: Poster<QueueItem>,
        last_key: Arc<LastKey>,
        hook: Carrier<Hook>,
    ) -> Self {
        Self(Box::new(ToCore {
            posts: Posts::new(core, speech, hook),
            last_key,
        }))
    }

    /// Ports that hand each key's effect and reports to `outlet`, for the
    /// hook's tests.
    #[cfg(test)]
    pub(crate) fn of(outlet: impl Outlet + 'static) -> Self {
        Self(Box::new(outlet))
    }

    /// Carries out a key press's effect on speech, for key `key_seq`.
    pub(crate) fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) {
        self.0.speech(effect, key_seq);
    }

    /// Takes a key's decision ([`Outlet::decided`]).
    pub(crate) fn decided(
        &mut self,
        key_seq: KeySeq,
        at_us: u64,
        event: (KeyEvent, KeySource),
        decision: &Decision,
    ) {
        self.0.decided(key_seq, at_us, event, decision);
    }

    /// Takes what a key caused.
    pub(crate) fn report(&mut self, report: KeyReport) {
        self.0.report(report);
    }

    /// Whether they take what a key typed ([`Outlet::takes_typing`]).
    pub(crate) fn takes_typing(&self) -> bool {
        self.0.takes_typing()
    }
}

impl std::fmt::Debug for KeyPorts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("KeyPorts")
    }
}

/// The port to Core a hook's posts take: Core's ring, which neither
/// waits nor takes a lock.
pub(crate) trait CorePort: Send {
    /// What it carries.
    type Item: Send;
    /// Sends `item`, the hook's post at `place`, stamped by `hook`, or gives
    /// it back. A send whose item went but whose wake Windows refused
    /// gives the report Core is to be told of it, to post behind the item:
    /// Core's thread logs it, as the hook thread may not
    /// ([`FromHook::WakeRefused`]).
    fn send(
        &mut self,
        item: Self::Item,
        place: Place,
        hook: Carrier<Hook>,
    ) -> Result<Option<Self::Item>, Self::Item>;
    /// Whether its taker is still there: after a send that gave its item
    /// back, true means it was refused for now, and a later send may
    /// succeed.
    fn is_open(&self) -> bool;
}

/// A ring item whose wake Windows refused waits in the ring for the next
/// item's wake ([`RingPoster::send`]); the refusal is reported behind it,
/// once: the report's own refused wake is not reported again, so a system
/// refusing every wake cannot make the hook report without end.
impl CorePort for RingPoster<Stamped<FromHook>> {
    type Item = FromHook;

    /// The item crosses stamped by its key's number and its place.
    fn send(
        &mut self,
        item: FromHook,
        place: Place,
        hook: Carrier<Hook>,
    ) -> Result<Option<FromHook>, FromHook> {
        let reports = !matches!(item, FromHook::WakeRefused { .. });
        match RingPoster::send(self, place.stamp(hook, item)) {
            Ok(RingSent::Woken) => Ok(None),
            Ok(RingSent::Unwoken(error)) => Ok(reports.then(|| FromHook::WakeRefused {
                os_error: error.raw_os_error(),
            })),
            Err(RingRefused::Full(item) | RingRefused::Gone(item)) => Err(hook.refused(item)),
        }
    }

    fn is_open(&self) -> bool {
        RingPoster::is_open(self)
    }
}

/// A post's place in the recording: the key it is of, or, for a report
/// of no key, the last key the hook posted for, and its number among that
/// key's posts. The hook writes no line, so its posts are named by these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    key: KeySeq,
    number: u32,
}

impl Place {
    /// `item`, stamped by this place.
    fn stamp<T>(self, hook: Carrier<Hook>, item: T) -> Stamped<T> {
        hook.stamp(self.key.get(), self.number, item)
    }
}

/// A key's effect on speech, for the speech queue's port: its cancel, or
/// Shift's pause toggle.
#[derive(Clone, Copy)]
enum SpeechPost {
    Cancel(KeySeq),
    TogglePause,
}

/// What the hook's fault point is told of a post: which port it is for,
/// and the key it is of, when it has one.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PostSubject {
    speech: bool,
    key_seq: Option<KeySeq>,
}

/// [`KeyPorts`]' form for the rewrite's Core: its ring, the speech
/// queue's port, and the last key, which the latency line counts from.
struct ToCore {
    posts: Posts<RingPoster<Stamped<FromHook>>>,
    last_key: Arc<LastKey>,
}

/// Core's port and the speech queue's port, and the posts each refused
/// while it was still taken, in the hook's order, with the key each is
/// of: empty but while a system out of memory refuses packets, or Core's
/// ring is full. Each port's posts are kept apart, so that a key's cut
/// never waits behind an item Core's port refused; an item for Core waits
/// while any cut is kept, so that it never overtakes its own key's cut,
/// which the hook posts first. A kept post goes with the next post the
/// hook makes, at its next key: the hook thread takes no work from
/// another thread (`xtask/src/ownership.rs`, the hook rule), so nothing
/// else can tell it that Core has drained its ring.
struct Posts<L: CorePort> {
    core: L,
    speech: Poster<QueueItem>,
    hook: Carrier<Hook>,
    kept_speech: VecDeque<(SpeechPost, KeySeq, Place)>,
    kept_core: VecDeque<(L::Item, Option<KeySeq>, Place)>,
    /// The place of the last post made.
    last: Place,
}

impl<L: CorePort> Posts<L> {
    /// Posts over `core` and `speech`, stamped by `hook`, nothing kept.
    fn new(core: L, speech: Poster<QueueItem>, hook: Carrier<Hook>) -> Self {
        Self {
            core,
            speech,
            hook,
            kept_speech: VecDeque::new(),
            kept_core: VecDeque::new(),
            last: Place {
                key: KeySeq::NONE_YET,
                number: 0,
            },
        }
    }

    /// The next post's place, of key `key`, or of the last key's when it
    /// is of none.
    fn place(&mut self, key: Option<KeySeq>) -> Place {
        let key = key.unwrap_or(self.last.key);
        self.last = Place {
            key,
            number: if key == self.last.key {
                // A key makes a handful of posts, never 2^32.
                self.last.number.saturating_add(1)
            } else {
                0
            },
        };
        self.last
    }

    /// Posts a key press's effect on speech, for key `key_seq`, behind
    /// the speech posts kept, then whatever kept for Core may go.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) {
        let post = match effect {
            KeySpeechEffect::Cancel => SpeechPost::Cancel(key_seq),
            KeySpeechEffect::TogglePause => SpeechPost::TogglePause,
        };
        let place = self.place(Some(key_seq));
        self.kept_speech.push_back((post, key_seq, place));
        self.flush();
    }

    /// Posts `item` for Core, of key `key_seq` if any, behind the items
    /// for Core kept and every kept cut.
    fn core(&mut self, item: L::Item, key_seq: Option<KeySeq>) {
        let place = self.place(key_seq);
        self.kept_core.push_back((item, key_seq, place));
        self.flush();
    }

    /// Posts what is kept from each list's front until a port refuses:
    /// the speech posts first, then, once none is kept, the items for
    /// Core. One whose port has closed is dropped, its taker having gone.
    fn flush(&mut self) {
        while let Some((post, key_seq, place)) = self.kept_speech.pop_front() {
            if self.try_speech(post, key_seq, place) {
                self.kept_speech.push_front((post, key_seq, place));
                return;
            }
        }
        while let Some((item, key_seq, place)) = self.kept_core.pop_front() {
            match self.try_core(item, key_seq, place) {
                Ok(None) => {}
                // The report goes next, behind its item.
                Ok(Some(report)) => {
                    let place = self.place(None);
                    self.kept_core.push_front((report, None, place));
                }
                Err(item) => {
                    self.kept_core.push_front((item, key_seq, place));
                    return;
                }
            }
        }
    }

    /// Posts `post`, and whether it is to be kept: refused while the
    /// speech queue's port is still taken.
    fn try_speech(&mut self, post: SpeechPost, key_seq: KeySeq, place: Place) -> bool {
        if !refused(true, Some(key_seq)) {
            let item = match post {
                SpeechPost::Cancel(key) => QueueItem::cancel_through(self.hook, key, place.number),
                SpeechPost::TogglePause => {
                    QueueItem::toggle_pause(self.hook, place.key, place.number)
                }
            };
            if self.speech.send(item).is_ok() {
                return false;
            }
        }
        self.speech.is_open()
    }

    /// Posts `item` for Core: `Ok` once it has gone or its port has
    /// closed, with a report to post behind it when its port gives one;
    /// the item given back when its port refused it and is still taken.
    fn try_core(
        &mut self,
        item: L::Item,
        key_seq: Option<KeySeq>,
        place: Place,
    ) -> Result<Option<L::Item>, L::Item> {
        let sent = if refused(false, key_seq) {
            Err(item)
        } else {
            self.core.send(item, place, self.hook)
        };
        match sent {
            Ok(report) => Ok(report),
            Err(item) if self.core.is_open() => Err(item),
            // Core's thread has gone: the process is ending.
            Err(closed) => {
                drop(closed);
                Ok(None)
            }
        }
    }
}

/// Whether the hook's fault point refuses a post, for the speech queue's
/// port when `speech`, of key `key_seq`; never outside tests.
#[cfg(test)]
fn refused(speech: bool, key_seq: Option<KeySeq>) -> bool {
    verbatim_faults::hit(
        verbatim_faults::Fault::KeyPostRefused,
        &PostSubject { speech, key_seq },
    )
}

/// Never outside tests.
#[cfg(not(test))]
const fn refused(_: bool, _: Option<KeySeq>) -> bool {
    false
}

impl Outlet for ToCore {
    /// A cancel names the key's number to the speech queue, which fences
    /// off speech earlier keys caused; Core's say-all stops at the key's
    /// press, which carries its cut. Shift's pause toggles.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) {
        self.posts.speech(effect, key_seq);
    }

    /// Puts the key in Core's ring when Core takes something from it,
    /// behind its effect on speech.
    fn decided(
        &mut self,
        key_seq: KeySeq,
        at_us: u64,
        (event, source): (KeyEvent, KeySource),
        decision: &Decision,
    ) {
        if let Some(hooked) = HookedKey::for_core(key_seq, at_us, event, source, decision.clone()) {
            self.posts.core(FromHook::Key(hooked), Some(key_seq));
        }
    }

    /// Core makes its own commands from each key, so the only reports it
    /// is told is a harness's numbered stroke's end, behind everything the
    /// stroke caused; each key the latency line counts from is noted.
    /// Typed text comes to Core with typing echo in the product phase.
    fn report(&mut self, report: KeyReport) {
        match report {
            KeyReport::Handled(number) => {
                self.posts.core(FromHook::Handled(number), None);
            }
            KeyReport::Typed { pressed_at_us, .. } => self.last_key.saw(pressed_at_us, true),
            KeyReport::Observed { pressed_at_us, .. }
            | KeyReport::Held { pressed_at_us, .. }
            | KeyReport::Passed { pressed_at_us, .. } => self.last_key.saw(pressed_at_us, false),
            KeyReport::Control { .. }
            | KeyReport::Gesture { .. }
            | KeyReport::Deferred { .. }
            | KeyReport::Alt { .. } => {}
        }
    }

    /// Core is told no typed text, so the hook translates no key for it.
    fn takes_typing(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use verbatim_input::{KeyboardLayout, RaisedGesture, Tables};
    use verbatim_model::stroke::Stroke;
    use verbatim_model::{CaretKey, GestureId};
    use verbatim_process::link::{RingTaker, RootPort};
    use verbatim_process::port_queue::{PortQueue, port_queue};
    use verbatim_recording::recorder::{Stamp, unrecorded};

    use super::*;

    /// The gesture that shows the menu in these tests, the app's.
    const SHOW_MENU: &str = "kb:verbatim+v";

    /// The empty word is no key yet; a key's time and its typing are read
    /// back as stored.
    #[test]
    fn the_last_key_reads_no_key_before_the_first() {
        let last = LastKey::new();
        assert_eq!(last.read(), SeenKey::NoneYet);
        last.saw(1_733_560_000_123_456, true);
        let at = Time(1_733_560_000_123_456);
        assert_eq!(last.read(), SeenKey::Pressed { at, typed: true });
        last.saw(1_733_560_000_200_000, false);
        let at = Time(1_733_560_000_200_000);
        assert_eq!(last.read(), SeenKey::Pressed { at, typed: false });
    }

    /// The app's gesture table for `layout`.
    fn tables(layout: KeyboardLayout) -> Tables {
        Tables::for_layout(layout, GestureId::parse(SHOW_MENU).expect("valid binding"))
    }

    /// The caret key the desktop layout's gesture map holds `name` with,
    /// which the hook reports with a held key.
    fn held_key(name: &str) -> CaretKey {
        tables(KeyboardLayout::Desktop)
            .gesture_map()
            .holds(&GestureId::parse(name).expect("valid id"))
            .expect("a held gesture")
    }

    fn emitted(gesture: &str, repeat: u8) -> RaisedGesture {
        RaisedGesture {
            gesture: GestureId::parse(gesture).expect("valid id"),
            repeat,
        }
    }

    const PRESSED_AT_US: u64 = 1_700_000_000_123_000;

    /// The key each cancel waiting on `port` names, `None` for any other
    /// item, a pause toggle being the only other these tests post.
    fn cancelled_keys(port: &mut PortQueue<QueueItem>) -> Vec<Option<KeySeq>> {
        std::iter::from_fn(|| port.try_recv())
            .map(|item| item.cancels_through())
            .collect()
    }

    fn typed(key_seq: KeySeq) -> KeyReport {
        KeyReport::Typed {
            key_seq,
            text: "a".to_owned(),
            pressed_at_us: PRESSED_AT_US,
        }
    }

    /// A key's cancel the speech queue's port refuses is kept and posted
    /// ahead of the next key's posts, once.
    #[test]
    fn a_refused_speech_cancel_is_posted_before_the_next_keys_posts() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second) = (KeySeq::new(92_001), KeySeq::new(92_002));
        // Refused as the key posts it.
        let refusal = verbatim_faults::arm(
            verbatim_faults::Fault::KeyPostRefused,
            move |post: &PostSubject| {
                *post
                    == PostSubject {
                        speech: true,
                        key_seq: Some(first),
                    }
            },
            1,
        );
        let (mut ports, _ring, _port, mut speech) = to_core(16);

        ports.speech(KeySpeechEffect::Cancel, first);
        assert_eq!(
            cancelled_keys(&mut speech),
            [],
            "the refused cancel is kept"
        );
        ports.speech(KeySpeechEffect::Cancel, second);
        assert_eq!(
            cancelled_keys(&mut speech),
            [Some(first), Some(second)],
            "the kept cancel first, then the next key's"
        );
        drop(refusal);
    }

    /// Shift's pause toggle waits behind a key's kept cancel rather than
    /// overtaking it.
    #[test]
    fn a_pause_toggle_is_posted_behind_a_kept_speech_cancel() {
        // A key no other test posts, so the selector names this test's post.
        let key = KeySeq::new(93_001);
        // Refused as the key posts it.
        let refusal = verbatim_faults::arm(
            verbatim_faults::Fault::KeyPostRefused,
            move |post: &PostSubject| {
                *post
                    == PostSubject {
                        speech: true,
                        key_seq: Some(key),
                    }
            },
            1,
        );
        let (mut ports, _ring, _port, mut speech) = to_core(16);

        ports.speech(KeySpeechEffect::Cancel, key);
        assert_eq!(
            cancelled_keys(&mut speech),
            [],
            "the refused cancel is kept"
        );
        ports.speech(KeySpeechEffect::TogglePause, key);
        assert_eq!(
            cancelled_keys(&mut speech),
            [Some(key), None],
            "the kept cancel first, then the toggle"
        );
        drop(refusal);
    }

    /// The hook's ports for the rewrite's Core over a ring of `capacity`
    /// items and the speech queue's port, with the ring's taking end, its
    /// port, and the speech queue's taking end.
    fn to_core(
        capacity: usize,
    ) -> (
        KeyPorts,
        RingTaker<Stamped<FromHook>>,
        RootPort<()>,
        PortQueue<QueueItem>,
    ) {
        let mut port = RootPort::<()>::new().expect("Core's port");
        let (ring, taker) = port.ring(capacity).expect("Core's ring");
        let (speech, speech_taken) = port_queue().expect("the speech queue's port");
        let last_key = Arc::new(LastKey::new());
        (
            KeyPorts::to_core(ring, speech, last_key, Carrier::of(unrecorded())),
            taker,
            port,
            speech_taken,
        )
    }

    /// Down Arrow, which cuts speech and reaches Core, pressed, numbered
    /// `key` and decided by a fresh machine as the hook decides it with
    /// no hook view: its cut, then the key.
    fn down_arrow(ports: &mut KeyPorts, key: KeySeq) {
        let mut machine = verbatim_input::DecisionMachine::new(
            verbatim_input::state::DecisionConfig::default(),
            tables(KeyboardLayout::Desktop).gesture_map(),
        );
        let event = KeyEvent::new(0x28, true, true).scanned(0x50);
        let decision = machine.on_key(verbatim_input::KeyInput::user(event, PRESSED_AT_US));
        let effect = decision.speech.expect("Down Arrow cuts speech");
        ports.speech(effect, key);
        ports.decided(key, PRESSED_AT_US, (event, KeySource::User), &decision);
    }

    /// What Core's ring holds: each key's number, or a stroke's end.
    fn told(ring: &mut RingTaker<Stamped<FromHook>>) -> Vec<String> {
        ring.take()
            .into_iter()
            .map(|told| match told.parts().1 {
                FromHook::Key(key) => format!("key {}", key.key().get()),
                FromHook::Handled(number) => format!("handled {number}"),
                FromHook::WakeRefused { .. } => "wake refused".to_owned(),
            })
            .collect()
    }

    /// Every report but `Handled`, of key `key`.
    fn reports_but_handled(key: KeySeq) -> Vec<KeyReport> {
        let gesture = |name| emitted(name, 0);
        vec![
            KeyReport::Alt { down: true },
            typed(key),
            KeyReport::Passed {
                key_seq: key,
                pressed_at_us: PRESSED_AT_US,
            },
            KeyReport::Control {
                key_seq: key,
                pressed_at_us: PRESSED_AT_US,
            },
            KeyReport::Observed {
                gesture: gesture("kb:escape"),
                key_seq: key,
                pressed_at_us: PRESSED_AT_US,
            },
            KeyReport::Gesture {
                gesture: gesture("kb:verbatim+t"),
                key_seq: key,
                pressed_at_us: PRESSED_AT_US,
            },
            KeyReport::Held {
                gesture: gesture("kb:rightarrow"),
                key: held_key("kb:rightarrow"),
                key_seq: key,
                pressed_at_us: PRESSED_AT_US,
                stroke: Stroke {
                    vk: 0x27,
                    scan_code: 0x4D,
                    extended: true,
                    sequence: 1,
                },
            },
            KeyReport::Deferred {
                stroke: Stroke {
                    vk: 0x41,
                    scan_code: 0x1E,
                    extended: false,
                    sequence: 2,
                },
                pressed: true,
            },
        ]
    }

    /// Core is told a key behind its cut, and a harness's stroke's end
    /// behind everything the stroke caused.
    #[test]
    fn core_is_told_a_key_behind_its_cut_and_the_strokes_end_last() {
        let (mut ports, mut ring, _port, mut speech) = to_core(8);
        let key = KeySeq::new(1);
        down_arrow(&mut ports, key);
        ports.report(KeyReport::Handled(7));
        assert_eq!(cancelled_keys(&mut speech), [Some(key)]);
        assert_eq!(told(&mut ring), ["key 1", "handled 7"]);
    }

    /// The reports the old reducer reads tell Core nothing: it makes its
    /// own from each key.
    #[test]
    fn core_is_told_no_report_but_a_strokes_end() {
        let (mut ports, mut ring, _port, mut speech) = to_core(8);
        for report in reports_but_handled(KeySeq::new(1)) {
            ports.report(report);
        }
        assert_eq!(told(&mut ring), Vec::<String>::new());
        assert_eq!(cancelled_keys(&mut speech), []);
    }

    /// A key's cut the speech queue's port refuses holds the key back from
    /// Core, so that Core never hears of a key before its cut; both go,
    /// cut first, with the next key's.
    #[test]
    fn a_key_waits_for_core_behind_its_refused_cut() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second) = (KeySeq::new(94_001), KeySeq::new(94_002));
        // Refused as the key posts it, and again as the key is posted
        // behind it.
        let refusal = verbatim_faults::arm(
            verbatim_faults::Fault::KeyPostRefused,
            move |post: &PostSubject| {
                *post
                    == PostSubject {
                        speech: true,
                        key_seq: Some(first),
                    }
            },
            2,
        );
        let (mut ports, mut ring, _port, mut speech) = to_core(8);

        down_arrow(&mut ports, first);
        assert_eq!(cancelled_keys(&mut speech), [], "the refused cut is kept");
        assert_eq!(
            told(&mut ring),
            Vec::<String>::new(),
            "the key waits behind it"
        );
        down_arrow(&mut ports, second);
        assert_eq!(cancelled_keys(&mut speech), [Some(first), Some(second)]);
        assert_eq!(told(&mut ring), ["key 94001", "key 94002"]);
        drop(refusal);
    }

    /// Each post to Core is stamped by its key and its place among that
    /// key's posts, the cut first; a report of no key by the last key's.
    #[test]
    fn each_post_is_placed_among_its_keys_posts() {
        let (mut ports, mut ring, _port, _speech) = to_core(8);
        down_arrow(&mut ports, KeySeq::new(3));
        ports.report(KeyReport::Handled(9));
        down_arrow(&mut ports, KeySeq::new(4));
        let stamps: Vec<_> = ring.take().iter().map(Stamped::stamp).collect();
        assert_eq!(
            stamps,
            [
                Stamp::Key { seq: 3, place: 1 },
                Stamp::Key { seq: 3, place: 2 },
                Stamp::Key { seq: 4, place: 1 },
            ]
        );
    }

    /// A key Core's full ring refuses is kept and goes with the hook's
    /// next post, once the ring has room; a later key's cut is never held
    /// behind it.
    #[test]
    fn a_full_ring_keeps_the_key_and_no_cut_waits_behind_it() {
        let (mut ports, mut ring, _port, mut speech) = to_core(2);
        for key in 1..=4 {
            down_arrow(&mut ports, KeySeq::new(key));
        }
        let cuts: Vec<_> = (1..=4).map(|key| Some(KeySeq::new(key))).collect();
        assert_eq!(
            cancelled_keys(&mut speech),
            cuts,
            "every cut goes at once, the full ring's keys kept"
        );
        assert_eq!(told(&mut ring), ["key 1", "key 2"]);
        ports.report(KeyReport::Handled(9));
        assert_eq!(
            told(&mut ring),
            ["key 3", "key 4"],
            "the kept keys first, the stroke's end kept behind them"
        );
        down_arrow(&mut ports, KeySeq::new(5));
        assert_eq!(told(&mut ring), ["handled 9", "key 5"]);
    }

    /// A port that takes every item but whose wake Windows refuses: it
    /// gives the report of the refusal for every item but a report.
    struct Unwoken(Vec<FromHook>);

    impl CorePort for Unwoken {
        type Item = FromHook;

        fn send(
            &mut self,
            item: FromHook,
            _: Place,
            _: Carrier<Hook>,
        ) -> Result<Option<FromHook>, FromHook> {
            let reports = !matches!(item, FromHook::WakeRefused { .. });
            self.0.push(item);
            Ok(reports.then_some(FromHook::WakeRefused { os_error: Some(8) }))
        }

        fn is_open(&self) -> bool {
            true
        }
    }

    /// A refused wake's report is posted right behind its item, before
    /// the items kept behind it.
    #[test]
    fn a_refused_wakes_report_goes_behind_its_item() {
        // A key no other test posts, so the selector names this test's post.
        let key = KeySeq::new(95_001);
        // Refused as it is posted, and again as the first item is posted,
        // so that both items are kept behind it.
        let refusal = verbatim_faults::arm(
            verbatim_faults::Fault::KeyPostRefused,
            move |post: &PostSubject| {
                *post
                    == PostSubject {
                        speech: true,
                        key_seq: Some(key),
                    }
            },
            2,
        );
        let (speech, _speech_taken) = port_queue().expect("the speech queue's port");
        let mut posts = Posts::new(Unwoken(Vec::new()), speech, Carrier::of(unrecorded()));
        posts.speech(KeySpeechEffect::Cancel, key);
        posts.core(FromHook::Handled(1), None);
        assert_eq!(posts.core.0, [], "kept behind the refused cut");
        posts.core(FromHook::Handled(2), None);
        drop(refusal);
        let refused = FromHook::WakeRefused { os_error: Some(8) };
        assert_eq!(
            posts.core.0,
            [
                FromHook::Handled(1),
                refused.clone(),
                FromHook::Handled(2),
                refused
            ]
        );
    }
}
