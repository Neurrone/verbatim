//! Where the hook thread sends what each key caused ([`KeyPorts`]): each
//! key's effect on speech to speech's port, and each key Core
//! takes something from to Core's port, in the order the hook decided
//! them, with nothing between the hook and the ports to reorder them. A key
//! is on Core's port before the hook returns, so before the application gets
//! it: whatever the key causes comes to Core behind it, as NVDA's hook puts a
//! key's script in the one event queue (`inputCore.py`, `executeGesture`).
//!
//! The hook is given this one concrete type rather than callbacks, so that
//! no code that blocks can be handed to the hook thread: the lookups are
//! in tables made when the hook starts and never changed, the posts are
//! completion-port posts, and `cargo xtask ci` checks this module as it
//! checks the hook's own (`xtask/src/ownership.rs`, the hook rule).
//!
//! A post a port refuses, which only a system out of memory does, is kept on the hook thread and posted again ahead of the
//! next key's posts to the same port ([`Posts`]), with no lock and no
//! timer.

use std::collections::VecDeque;

use verbatim_input::{DecidedKey, FromHook, KeySpeechEffect, SpeechPost};
use verbatim_model::KeySeq;
use verbatim_process::port_queue::{Poster, Unposted};
use verbatim_recording::recorder::Stamped;
use verbatim_recording::recorder::carrier::HookStamp;
use verbatim_speech::reducer::ToSpeech;

use crate::KeyReport;

/// What the hook thread carries out for each key: its effect on speech,
/// then the key's decision, then its reports.
pub(crate) trait Outlet: Send {
    /// Carries out a key press's effect on speech, for key `key_seq`, and
    /// says what became of its post.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) -> SpeechPost;
    /// Takes a key the machine decided, after its effect on speech and
    /// before its reports.
    fn decided(&mut self, decided: &DecidedKey);
    /// Takes what a key caused, after its effect on speech.
    fn report(&mut self, report: KeyReport);
    /// Has Core write the hook's key records, whose ring is half full.
    fn records_half_full(&mut self);
    /// Whether it takes the text a key types and the keys passed that
    /// type none, so that the hook translates a key only for ports that
    /// read what it typed.
    fn takes_typing(&self) -> bool;
}

/// The hook's key records' ring is half full, and Core is to write them:
/// releases and swallowed repeats post Core nothing it writes them at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordsHalfFull;

/// Where the hook thread sends what each key caused: Core's port and
/// speech's. Owned by the hook thread.
pub struct KeyPorts(Box<dyn Outlet>);

impl KeyPorts {
    /// Ports for the rewrite's Core: each key's effect on speech posted to
    /// speech's port `speech`, then each key Core takes something
    /// from ([`DecidedKey::for_core`]) to Core's port `core`, which Core
    /// resolves as it takes it, and a harness's numbered stroke's end
    /// behind it. Core is told nothing else: it makes its own commands
    /// from each key.
    ///
    /// They take no lock: a post is one system call, and the memory of its
    /// item. Each is stamped by a [`HookStamp`],
    /// which holds no recorder, so the hook writes no line.
    #[must_use]
    pub fn to_core<C, S>(core: Poster<C>, speech: Poster<S>) -> Self
    where
        C: From<Stamped<FromHook>> + From<RecordsHalfFull> + Send + 'static,
        S: From<Stamped<ToSpeech>> + Send + 'static,
    {
        Self(Box::new(ToCore {
            posts: Posts::new(core, speech),
        }))
    }

    /// Ports that hand each key's effect and reports to `outlet`, for the
    /// hook's tests.
    #[cfg(test)]
    pub(crate) fn of(outlet: impl Outlet + 'static) -> Self {
        Self(Box::new(outlet))
    }

    /// Carries out a key press's effect on speech, for key `key_seq`
    /// ([`Outlet::speech`]).
    pub(crate) fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) -> SpeechPost {
        self.0.speech(effect, key_seq)
    }

    /// Takes a key's decision ([`Outlet::decided`]).
    pub(crate) fn decided(&mut self, decided: &DecidedKey) {
        self.0.decided(decided);
    }

    /// Takes what a key caused.
    pub(crate) fn report(&mut self, report: KeyReport) {
        self.0.report(report);
    }

    /// Has Core write the hook's key records ([`Outlet::records_half_full`]).
    pub(crate) fn records_half_full(&mut self) {
        self.0.records_half_full();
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
    fn stamp<T>(self, item: T) -> Stamped<T> {
        HookStamp.stamp(self.key.get(), self.number, item)
    }
}

/// What the hook's fault point is told of a post: which port it is for,
/// and the key it is of, when it has one.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PostSubject {
    speech: bool,
    key_seq: Option<KeySeq>,
}

/// [`KeyPorts`]' form for the rewrite's Core: its port and speech's.
struct ToCore<C, S> {
    posts: Posts<C, S>,
}

/// Core's port and speech's port, and the posts each refused
/// while it was still taken, in the hook's order: empty but while a system out
/// of memory refuses packets. Each port's posts are kept apart, so that a key's
/// cut never waits behind an item Core's port refused; an item for Core waits
/// while any cut is kept, so that it never overtakes its own key's cut,
/// which the hook posts first. A kept post goes with the next post the
/// hook makes, at its next key: the hook thread takes no work from
/// another thread (`xtask/src/ownership.rs`, the hook rule), so nothing
/// else can tell it that a post would be taken.
struct Posts<C, S> {
    core: Poster<C>,
    speech: Poster<S>,
    kept_speech: VecDeque<(KeySpeechEffect, Place)>,
    kept_core: VecDeque<ForCore<C>>,
    /// What Core is to be told of its port's refusals.
    refused: Refusals,
    /// The place of the last post made.
    last: Place,
}

/// A run of posts Core's port refused, which Core is told of once
/// ([`FromHook::WakeRefused`]), for its thread to log, as the hook's may not:
/// the report's own refusal makes no other, so that a system refusing every
/// post cannot make the hook report without end.
enum Refusals {
    /// None since a post last went, or the last run was told.
    None,
    /// The first of the run was refused with this error of the system's: told
    /// behind the first post that goes.
    Untold(Option<i32>),
    /// The report is the next post for Core.
    Telling,
}

/// An item Core's port refused, given back, with the system's error.
struct CoreRefused<C> {
    item: C,
    os_error: Option<i32>,
}

/// A post for Core, stamped, with the key it is of.
struct ForCore<C> {
    item: C,
    key_seq: Option<KeySeq>,
}

impl<C, S> Posts<C, S>
where
    C: From<Stamped<FromHook>> + From<RecordsHalfFull> + Send + 'static,
    S: From<Stamped<ToSpeech>> + Send + 'static,
{
    /// Posts over `core` and `speech`, nothing kept.
    fn new(core: Poster<C>, speech: Poster<S>) -> Self {
        Self {
            core,
            speech,
            kept_speech: VecDeque::new(),
            kept_core: VecDeque::new(),
            refused: Refusals::None,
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
    /// the speech posts kept, then whatever kept for Core may go: what became
    /// of the key's own.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) -> SpeechPost {
        let place = self.place(Some(key_seq));
        let post = if self.flush_speech() {
            self.post_speech(effect, place)
        } else {
            SpeechPost::KeptBack
        };
        match post {
            SpeechPost::Made | SpeechPost::Gone => self.flush_core(),
            SpeechPost::Refused { .. } | SpeechPost::KeptBack => {
                self.kept_speech.push_back((effect, place));
            }
        }
        post
    }

    /// Posts `item` for Core, of key `key_seq` if any, behind the items
    /// for Core kept and every kept cut.
    fn core(&mut self, item: FromHook, key_seq: Option<KeySeq>) {
        let item = C::from(self.place(key_seq).stamp(item));
        self.kept_core.push_back(ForCore { item, key_seq });
        if self.flush_speech() {
            self.flush_core();
        }
    }

    /// Posts the speech posts kept, from the front until the port refuses:
    /// whether none is kept now. One whose port has closed is dropped, its
    /// taker having gone: the process is ending.
    fn flush_speech(&mut self) -> bool {
        while let Some((effect, place)) = self.kept_speech.pop_front() {
            match self.post_speech(effect, place) {
                SpeechPost::Made | SpeechPost::Gone => {}
                SpeechPost::Refused { .. } | SpeechPost::KeptBack => {
                    self.kept_speech.push_front((effect, place));
                    return false;
                }
            }
        }
        true
    }

    /// Posts the items for Core kept, as [`flush_speech`](Self::flush_speech)
    /// does speech's, once no speech post is kept.
    fn flush_core(&mut self) {
        while let Some(ForCore { item, key_seq }) = self.kept_core.pop_front() {
            match self.try_core(item, key_seq) {
                Ok(()) => {
                    // The report goes next, behind the first item to go.
                    if let Refusals::Untold(os_error) = self.refused {
                        self.refused = Refusals::Telling;
                        let report = FromHook::WakeRefused { os_error };
                        let item = C::from(self.place(None).stamp(report));
                        self.kept_core.push_front(ForCore {
                            item,
                            key_seq: None,
                        });
                    } else {
                        self.refused = Refusals::None;
                    }
                }
                Err(CoreRefused { item, os_error }) => {
                    self.kept_core.push_front(ForCore { item, key_seq });
                    if matches!(self.refused, Refusals::None) {
                        self.refused = Refusals::Untold(os_error);
                    }
                    return;
                }
            }
        }
    }

    /// Posts `effect`, of the key of its `place`: what became of it.
    fn post_speech(&self, effect: KeySpeechEffect, place: Place) -> SpeechPost {
        if refused(true, Some(place.key)) {
            return SpeechPost::Refused {
                os_error: Some(NO_MEMORY),
            };
        }
        let item = match effect {
            KeySpeechEffect::Cancel => ToSpeech::KeyPressed(place.key),
            KeySpeechEffect::TogglePause => ToSpeech::TogglePause,
        };
        match self.speech.send(place.stamp(item).into()) {
            Ok(()) => SpeechPost::Made,
            Err(Unposted::Gone(_)) => SpeechPost::Gone,
            Err(Unposted::Refused(_, error)) => SpeechPost::Refused {
                os_error: error.raw_os_error(),
            },
        }
    }

    /// Posts `item`, of key `key_seq`, for Core; one whose port has closed is
    /// dropped.
    fn try_core(&self, item: C, key_seq: Option<KeySeq>) -> Result<(), CoreRefused<C>> {
        if refused(false, key_seq) {
            let os_error = Some(NO_MEMORY);
            return Err(CoreRefused { item, os_error });
        }
        match self.core.send(item) {
            Ok(()) | Err(Unposted::Gone(_)) => Ok(()),
            Err(Unposted::Refused(item, error)) => Err(CoreRefused {
                item,
                os_error: error.raw_os_error(),
            }),
        }
    }
}

/// The system's code for no memory left, which the fault point refuses with.
const NO_MEMORY: i32 = 8;

/// Whether the hook's fault point refuses a post, for speech's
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

impl<C, S> Outlet for ToCore<C, S>
where
    C: From<Stamped<FromHook>> + From<RecordsHalfFull> + Send + 'static,
    S: From<Stamped<ToSpeech>> + Send + 'static,
{
    /// A cancel names the key's number to speech's thread, which fences
    /// off speech earlier keys caused; Core's say-all stops at the key's
    /// press, which carries its cut. Shift's pause toggles.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) -> SpeechPost {
        self.posts.speech(effect, key_seq)
    }

    /// Posts the key to Core when Core takes something from it,
    /// behind its effect on speech.
    fn decided(&mut self, decided: &DecidedKey) {
        if let Some(hooked) = decided.for_core() {
            self.posts.core(FromHook::Key(hooked), Some(decided.key));
        }
    }

    /// Core makes its own commands from each key, so the only reports it
    /// is told is a harness's numbered stroke's end, behind everything the
    /// stroke caused.
    /// Typed text comes to Core with typing echo in the product phase.
    fn report(&mut self, report: KeyReport) {
        match report {
            KeyReport::Handled(number) => {
                self.posts.core(FromHook::Handled(number), None);
            }
            KeyReport::Typed { .. }
            | KeyReport::Observed { .. }
            | KeyReport::Held { .. }
            | KeyReport::Passed { .. }
            | KeyReport::Control { .. }
            | KeyReport::Gesture { .. }
            | KeyReport::Deferred { .. }
            | KeyReport::Alt { .. } => {}
        }
    }

    /// Refused, it leaves the records for Core's next wake.
    fn records_half_full(&mut self) {
        let _ = self.posts.core.send(RecordsHalfFull.into());
    }

    /// Core is told no typed text, so the hook translates no key for it.
    fn takes_typing(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use verbatim_input::{
        GestureMap, KeyEvent, KeyRead, KeySource, KeyUse, RaisedGesture, TableGeneration,
        TestMachine,
    };
    use verbatim_model::stroke::Stroke;
    use verbatim_model::{CoreReading, GestureId};
    use verbatim_process::port_queue::{PortQueue, Received, port_queue};
    use verbatim_recording::recorder::Stamp;

    use super::*;

    fn emitted(gesture: &str) -> RaisedGesture {
        RaisedGesture {
            gesture: GestureId::parse(gesture).expect("valid id"),
        }
    }

    const PRESSED_AT_US: u64 = 1_700_000_000_123_000;

    /// The key each cancel waiting on `port` names, `None` for a pause toggle.
    fn cancelled_keys(port: &mut PortQueue<Stamped<ToSpeech>>) -> Vec<Option<KeySeq>> {
        std::iter::from_fn(|| match port.recv_timeout(Duration::ZERO) {
            Received::Item(item) => {
                let item = item.item();
                if let ToSpeech::KeyPressed(key) = item {
                    return Some(Some(*key));
                }
                assert!(matches!(item, ToSpeech::TogglePause), "{item:?}");
                Some(None)
            }
            Received::Io(_) | Received::TimedOut | Received::Closed => None,
        })
        .collect()
    }

    fn typed(key_seq: KeySeq) -> KeyReport {
        KeyReport::Typed {
            key_seq,
            text: "a".to_owned(),
            pressed_at_us: PRESSED_AT_US,
        }
    }

    /// A key's cancel speech's port refuses is kept and posted
    /// ahead of the next key's posts, once.
    #[test]
    fn a_refused_speech_cancel_is_posted_before_the_next_keys_posts() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second) = (KeySeq::new(92_001), KeySeq::new(92_002));
        // Refused as the key posts it.
        let refusal = refuse(true, first, 1);
        let (mut ports, _core, mut speech) = to_core();

        let post = ports.speech(KeySpeechEffect::Cancel, first);
        assert_eq!(post, SpeechPost::Refused { os_error: Some(8) });
        assert_eq!(
            cancelled_keys(&mut speech),
            [],
            "the refused cancel is kept"
        );
        let post = ports.speech(KeySpeechEffect::Cancel, second);
        assert_eq!(post, SpeechPost::Made);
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
        // Refused as the key posts it, and again ahead of the toggle.
        let refusal = refuse(true, key, 2);
        let (mut ports, _core, mut speech) = to_core();

        ports.speech(KeySpeechEffect::Cancel, key);
        assert_eq!(
            cancelled_keys(&mut speech),
            [],
            "the refused cancel is kept"
        );
        let post = ports.speech(KeySpeechEffect::TogglePause, key);
        assert_eq!(post, SpeechPost::KeptBack);
        // A key with nothing to tell speech has the hook try again.
        ports.report(KeyReport::Handled(1));
        assert_eq!(
            cancelled_keys(&mut speech),
            [Some(key), None],
            "the kept cancel first, then the toggle"
        );
        drop(refusal);
    }

    /// A post to a port that has closed, as the process ends, is dropped, and
    /// said to be.
    #[test]
    fn a_post_to_a_closed_port_is_gone() {
        let (mut ports, _core, speech) = to_core();
        drop(speech);
        let post = ports.speech(KeySpeechEffect::Cancel, KeySeq::new(1));
        assert_eq!(post, SpeechPost::Gone);
    }

    /// Speech's port's taking end.
    type SpeechTaken = PortQueue<Stamped<ToSpeech>>;

    /// What Core's port takes of the hook's, as Core's shell does.
    #[derive(Debug)]
    enum Took {
        Hooked(Stamped<FromHook>),
        HalfFull,
    }

    impl From<Stamped<FromHook>> for Took {
        fn from(told: Stamped<FromHook>) -> Self {
            Self::Hooked(told)
        }
    }

    impl From<RecordsHalfFull> for Took {
        fn from(RecordsHalfFull: RecordsHalfFull) -> Self {
            Self::HalfFull
        }
    }

    /// The hook's ports for the rewrite's Core, with the taking ends of
    /// Core's port and speech's.
    fn to_core() -> (KeyPorts, PortQueue<Took>, SpeechTaken) {
        let (core, core_taken) = port_queue::<Took>().expect("Core's port");
        let (speech, speech_taken) = port_queue::<Stamped<ToSpeech>>().expect("speech's port");
        (KeyPorts::to_core(core, speech), core_taken, speech_taken)
    }

    /// What waits on Core's port.
    fn waiting(core: &mut PortQueue<Took>) -> Vec<Took> {
        std::iter::from_fn(|| match core.recv_timeout(Duration::ZERO) {
            Received::Item(told) => Some(told),
            Received::Io(_) | Received::TimedOut | Received::Closed => None,
        })
        .collect()
    }

    /// Refuses `times` posts, for speech's port when `speech`, of `key`.
    fn refuse(speech: bool, key: KeySeq, times: usize) -> verbatim_faults::Guard {
        verbatim_faults::arm(
            verbatim_faults::Fault::KeyPostRefused,
            move |post: &PostSubject| {
                *post
                    == PostSubject {
                        speech,
                        key_seq: Some(key),
                    }
            },
            times,
        )
    }

    /// Down Arrow, which cuts speech and reaches Core, pressed, numbered
    /// `key` and decided by a fresh machine as the hook decides it with
    /// no hook view: its cut, then the key.
    fn down_arrow(ports: &mut KeyPorts, key: KeySeq) {
        let mut machine = TestMachine::new(
            verbatim_input::state::DecisionConfig::default(),
            GestureMap::of(&[("kb:downarrow", KeyUse::Held)]),
        );
        let event = KeyEvent::new(0x28, true, true).scanned(0x50);
        let decision = machine.on_key(verbatim_input::KeyInput::user(event, PRESSED_AT_US));
        let effect = decision.speech.expect("Down Arrow cuts speech");
        ports.speech(effect, key);
        ports.decided(&DecidedKey {
            key,
            at_us: PRESSED_AT_US,
            event,
            source: KeySource::User,
            decision,
            read: KeyRead {
                alts_down: None,
                composes: None,
                core: CoreReading::Waiting,
                num_lock: false,
                table: TableGeneration::FIRST,
                view: None,
                window: None,
            },
        });
    }

    /// What waits on Core's port: each key's number, a stroke's end, or a
    /// post that is no key's.
    fn told(core: &mut PortQueue<Took>) -> Vec<String> {
        waiting(core)
            .into_iter()
            .map(|told| match told {
                Took::Hooked(told) => match told.parts().1 {
                    FromHook::Key(key) => format!("key {}", key.key().get()),
                    FromHook::Handled(number) => format!("handled {number}"),
                    FromHook::WakeRefused { os_error } => format!("refused {os_error:?}"),
                },
                Took::HalfFull => "half full".to_owned(),
            })
            .collect()
    }

    /// Every report but `Handled`, of key `key`.
    fn reports_but_handled(key: KeySeq) -> Vec<KeyReport> {
        let gesture = |name| emitted(name);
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
        let (mut ports, mut core, mut speech) = to_core();
        let key = KeySeq::new(1);
        down_arrow(&mut ports, key);
        ports.report(KeyReport::Handled(7));
        assert_eq!(cancelled_keys(&mut speech), [Some(key)]);
        assert_eq!(told(&mut core), ["key 1", "handled 7"]);
    }

    /// The reports the old reducer reads tell Core nothing: it makes its
    /// own from each key.
    #[test]
    fn core_is_told_no_report_but_a_strokes_end() {
        let (mut ports, mut core, mut speech) = to_core();
        for report in reports_but_handled(KeySeq::new(1)) {
            ports.report(report);
        }
        assert_eq!(told(&mut core), Vec::<String>::new());
        assert_eq!(cancelled_keys(&mut speech), []);
    }

    /// A key's cut speech's port refuses holds the key back from
    /// Core, so that Core never hears of a key before its cut; both go,
    /// cut first, with the next key's.
    #[test]
    fn a_key_waits_for_core_behind_its_refused_cut() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second) = (KeySeq::new(94_001), KeySeq::new(94_002));
        // Refused as the key posts it, and again as the key is posted
        // behind it.
        let refusal = refuse(true, first, 2);
        let (mut ports, mut core, mut speech) = to_core();

        down_arrow(&mut ports, first);
        assert_eq!(cancelled_keys(&mut speech), [], "the refused cut is kept");
        assert_eq!(
            told(&mut core),
            Vec::<String>::new(),
            "the key waits behind it"
        );
        down_arrow(&mut ports, second);
        assert_eq!(cancelled_keys(&mut speech), [Some(first), Some(second)]);
        assert_eq!(told(&mut core), ["key 94001", "key 94002"]);
        drop(refusal);
    }

    /// Each post to Core is stamped by its key and its place among that
    /// key's posts, the cut first; a report of no key by the last key's.
    #[test]
    fn each_post_is_placed_among_its_keys_posts() {
        let (mut ports, mut core, mut speech) = to_core();
        down_arrow(&mut ports, KeySeq::new(3));
        let Received::Item(cut) = speech.recv_timeout(Duration::ZERO) else {
            panic!("the key's cut was posted");
        };
        assert_eq!(cut.stamp(), Stamp::Key { seq: 3, place: 0 });
        ports.report(KeyReport::Handled(9));
        down_arrow(&mut ports, KeySeq::new(4));
        let stamps: Vec<_> = waiting(&mut core)
            .iter()
            .map(|took| match took {
                Took::Hooked(told) => told.stamp(),
                Took::HalfFull => panic!("no records were pushed"),
            })
            .collect();
        assert_eq!(
            stamps,
            [
                Stamp::Key { seq: 3, place: 1 },
                Stamp::Key { seq: 3, place: 2 },
                Stamp::Key { seq: 4, place: 1 },
            ]
        );
    }

    /// A key Core's port refuses is kept and goes ahead of the next key, its
    /// refusals told once behind it, however many there were; and a later
    /// key's cut is never held behind it.
    #[test]
    fn a_key_cores_port_refuses_goes_first_and_is_reported_once() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second, third) = (
            KeySeq::new(95_001),
            KeySeq::new(95_002),
            KeySeq::new(95_003),
        );
        // Refused as the key posts it, and again ahead of the second key.
        let refusal = refuse(false, first, 2);
        let (mut ports, mut core, mut speech) = to_core();
        down_arrow(&mut ports, first);
        // Its cut's post, then its own.
        assert_eq!(cancelled_keys(&mut speech), [Some(first)]);
        // The second key's cut has the hook try again what it keeps.
        ports.speech(KeySpeechEffect::Cancel, second);
        assert_eq!(cancelled_keys(&mut speech), [Some(second)], "no cut waits");
        assert_eq!(told(&mut core), Vec::<String>::new(), "the key is kept");
        down_arrow(&mut ports, third);
        assert_eq!(
            told(&mut core),
            ["key 95001", "refused Some(8)", "key 95003"]
        );
        drop(refusal);
    }

    /// The hook's word that its records are to be written is posted to Core,
    /// at once.
    #[test]
    fn half_full_records_are_told_to_core() {
        let (mut ports, mut core, _speech) = to_core();
        ports.records_half_full();
        assert_eq!(told(&mut core), ["half full"]);
    }
}
