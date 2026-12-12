//! Where the hook thread sends what each key caused ([`KeyPorts`]): each
//! key's effect on speech to the speech queue's port, and each report
//! turned, on the hook thread, into its commands for the reducer and
//! posted to the reducer's port, in the order the hook decided them, with
//! nothing between the hook and the ports to reorder them.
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

use verbatim_input::{
    Decision, EmittedGesture, FromHook, HookedKey, KeyEvent, KeySource, KeySpeechEffect,
    ScriptAction, Tables,
};
use verbatim_model::stroke::HeldStroke;
use verbatim_model::{CaretKey, CaretMotion, KeySeq, Script, TraceId};
use verbatim_model_old::request::{Press, PressAction, QueueInput};
use verbatim_model_old::{Arrival, Input};
use verbatim_process::link::{RingPoster, RingRefused, RingSent};
use verbatim_process::port_queue::Poster;
use verbatim_protocol::peer::Time;
use verbatim_recording::recorder::Stamped;
use verbatim_speech::QueueItem;

use crate::KeyReport;

/// What the hook posts to the reducer's port. The shell's own command
/// type converts from it (`From<KeyCommand>`).
#[derive(Debug)]
pub enum KeyCommand {
    /// An input for the reducer, stamped where it was made.
    Input(Box<Arrival>),
    /// An end-to-end harness's numbered key stroke has been handled by the
    /// hook (`verbatim_input::harness`): everything it caused is ahead of
    /// this in line.
    Handled(u64),
}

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
    /// so no key's time is zero (`docs/design/logging-latency.md`, section
    /// 4.4).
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

/// Where the hook thread sends what each key caused: the reducer's port,
/// the speech queue's, the fixed tables a gesture is looked up in, and
/// the last key the latency line reads. Owned by the hook thread.
pub struct KeyPorts(Box<dyn Outlet>);

impl KeyPorts {
    /// Ports that turn each key's reports into commands by `tables`, post
    /// them to the reducer's port `commands`, post each key's effect on
    /// speech to the speech queue's port `speech`, and note each key in
    /// `last_key`.
    ///
    /// The speech queue is reached only through its completion port, whose
    /// post takes no lock: a handle over any other inbox, such as a
    /// channel's, whose post takes its lock, does not type-check.
    ///
    /// ```compile_fail,E0308
    /// # use std::sync::Arc;
    /// # use verbatim_input::{KeyboardLayout, Tables};
    /// # use verbatim_input_windows::{KeyCommand, KeyPorts, LastKey};
    /// # use verbatim_model::GestureId;
    /// # use verbatim_process::port_queue::port_queue;
    /// let menu = GestureId::parse("kb:verbatim+v").expect("a gesture");
    /// let tables = Tables::for_layout(KeyboardLayout::Desktop, menu);
    /// let (commands, _taken) = port_queue::<KeyCommand>().expect("a port");
    /// let (inbox, _taker) = verbatim_speech::channel_inbox(verbatim_recording::recorder::unrecorded());
    /// let _ = KeyPorts::new(tables, commands, inbox, Arc::new(LastKey::new()));
    /// ```
    #[must_use]
    pub fn new<C>(
        tables: Tables,
        commands: Poster<C>,
        speech: Poster<QueueItem>,
        last_key: Arc<LastKey>,
    ) -> Self
    where
        C: From<KeyCommand> + Send + 'static,
    {
        Self(Box::new(Ports {
            tables,
            last_key,
            posts: Posts::new(commands, speech),
        }))
    }

    /// Ports for the rewrite's Core: each key's effect on speech posted to
    /// the speech queue's port `speech`, then each key Core takes something
    /// from ([`HookedKey::for_core`]) put in Core's ring `core`, which Core
    /// resolves as it takes it, and a harness's numbered stroke's end
    /// behind it. Core is told nothing else: it makes its own commands
    /// from each key.
    ///
    /// Like [`KeyPorts::new`], they take no lock: the ring's push is
    /// wait-free, and a channel's inbox does not type-check.
    ///
    /// ```compile_fail,E0308
    /// # use verbatim_input::FromHook;
    /// # use std::sync::Arc;
    /// # use verbatim_input_windows::{KeyPorts, LastKey};
    /// # use verbatim_process::link::RootPort;
    /// # use verbatim_process::port_queue::port_queue;
    /// let port = RootPort::<FromHook>::new().expect("a port");
    /// let (speech, _taken) = port_queue().expect("a port");
    /// let _ = KeyPorts::to_core(port.inbox(), speech, Arc::new(LastKey::new()));
    /// ```
    #[must_use]
    pub fn to_core(
        core: RingPoster<Stamped<FromHook>>,
        speech: Poster<QueueItem>,
        last_key: Arc<LastKey>,
    ) -> Self {
        Self(Box::new(ToCore {
            posts: Posts::new(core, speech),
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

/// The line to Core a hook's posts take: the old reducer's completion
/// port, or the rewrite's Core's ring. Neither waits or takes a lock.
pub(crate) trait CoreLine: Send {
    /// What it carries.
    type Item: Send;
    /// Sends `item`, the hook's post number `place` of key `key`, or gives
    /// it back. A send whose item went but whose wake Windows refused
    /// gives the report Core is to be told of it, to post behind the item:
    /// Core's thread logs it, as the hook thread may not
    /// ([`FromHook::WakeRefused`]).
    fn send(&mut self, item: Self::Item, place: Place) -> Result<Option<Self::Item>, Self::Item>;
    /// Whether its taker is still there: after a send that gave its item
    /// back, true means it was refused for now, and a later send may
    /// succeed.
    fn is_open(&self) -> bool;
}

/// A completion-port post carries its item in its packet, so one whose
/// wake is refused gives its item back: none goes unwoken.
impl<C: Send + 'static> CoreLine for Poster<C> {
    type Item = C;

    /// The old reducer's line records nothing.
    fn send(&mut self, item: C, _: Place) -> Result<Option<C>, C> {
        Poster::send(self, item).map(|()| None)
    }

    fn is_open(&self) -> bool {
        Poster::is_open(self)
    }
}

/// A ring item whose wake Windows refused waits in the ring for the next
/// item's wake ([`RingPoster::send`]); the refusal is reported behind it,
/// once: the report's own refused wake is not reported again, so a system
/// refusing every wake cannot make the hook report without end.
impl CoreLine for RingPoster<Stamped<FromHook>> {
    type Item = FromHook;

    /// The item crosses stamped by its key's number and its place.
    fn send(&mut self, item: FromHook, place: Place) -> Result<Option<FromHook>, FromHook> {
        let reports = !matches!(item, FromHook::WakeRefused { .. });
        match RingPoster::send(self, place.stamp(item)) {
            Ok(RingSent::Woken) => Ok(None),
            Ok(RingSent::Unwoken(error)) => Ok(reports.then(|| FromHook::WakeRefused {
                os_error: error.raw_os_error(),
            })),
            Err(RingRefused::Full(item) | RingRefused::Gone(item)) => Err(item.refused()),
        }
    }

    fn is_open(&self) -> bool {
        RingPoster::is_open(self)
    }
}

/// A post's place in the recording: the key it is of, or, for a report
/// of no key, the last key the hook posted for, and its number among that
/// key's posts. The hook writes no line, so its posts are named by these
/// (`docs/design/recording.md`, section 3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    key: KeySeq,
    number: u32,
}

impl Place {
    /// `item`, stamped by this place.
    fn stamp<T>(self, item: T) -> Stamped<T> {
        Stamped::key(self.key.get(), self.number, item)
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

/// [`KeyPorts`]' form for the old reducer: the tables a report is turned
/// into commands by, the last key, and the ports.
struct Ports<C: Send + 'static> {
    tables: Tables,
    last_key: Arc<LastKey>,
    posts: Posts<Poster<C>>,
}

/// [`KeyPorts`]' form for the rewrite's Core: its ring, the speech
/// queue's port, and the last key, which the latency line counts from.
struct ToCore {
    posts: Posts<RingPoster<Stamped<FromHook>>>,
    last_key: Arc<LastKey>,
}

/// Core's line and the speech queue's port, and the posts each refused
/// while it was still taken, in the hook's order, with the key each is
/// of: empty but while a system out of memory refuses packets, or Core's
/// ring is full. Each port's posts are kept apart, so that a key's cut
/// never waits behind an item Core's line refused; an item for Core waits
/// while any cut is kept, so that it never overtakes its own key's cut,
/// which the hook posts first. A kept post goes with the next post the
/// hook makes, at its next key: the hook thread takes no work from
/// another thread (`xtask/src/ownership.rs`, the hook rule), so nothing
/// else can tell it that Core has drained its ring.
struct Posts<L: CoreLine> {
    core: L,
    speech: Poster<QueueItem>,
    kept_speech: VecDeque<(SpeechPost, KeySeq, Place)>,
    kept_core: VecDeque<(L::Item, Option<KeySeq>, Place)>,
    /// The place of the last post made.
    last: Place,
}

impl<L: CoreLine> Posts<L> {
    /// Posts over `core` and `speech`, nothing kept.
    fn new(core: L, speech: Poster<QueueItem>) -> Self {
        Self {
            core,
            speech,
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
                SpeechPost::Cancel(key) => QueueItem::cancel_through(key, place.number),
                SpeechPost::TogglePause => QueueItem::toggle_pause(place.key, place.number),
            };
            if self.speech.send(item).is_ok() {
                return false;
            }
        }
        self.speech.is_open()
    }

    /// Posts `item` for Core: `Ok` once it has gone or its line has
    /// closed, with a report to post behind it when its line gives one;
    /// the item given back when its line refused it and is still taken.
    fn try_core(
        &mut self,
        item: L::Item,
        key_seq: Option<KeySeq>,
        place: Place,
    ) -> Result<Option<L::Item>, L::Item> {
        let sent = if refused(false, key_seq) {
            Err(item)
        } else {
            self.core.send(item, place)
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

impl<C: From<KeyCommand> + Send + 'static> Posts<Poster<C>> {
    /// Posts `command` for the reducer, of key `key_seq` if any.
    fn command(&mut self, command: KeyCommand, key_seq: Option<KeySeq>) {
        self.core(C::from(command), key_seq);
    }
}

impl<C: From<KeyCommand> + Send + 'static> Outlet for Ports<C> {
    /// A cancel names the key's number to the speech queue, which fences
    /// off speech earlier keys caused, and tells the reducer, whose
    /// say-all stops; Shift's pause toggles.
    fn speech(&mut self, effect: KeySpeechEffect, key_seq: KeySeq) {
        self.posts.speech(effect, key_seq);
        if effect == KeySpeechEffect::Cancel {
            self.posts.command(
                KeyCommand::Input(Box::new(Arrival {
                    at_us: verbatim_process::clock::now_us(),
                    input: Input::Queue {
                        trace_id: TraceId::mint(),
                        input: QueueInput::SpeechCut { key: key_seq },
                    },
                })),
                Some(key_seq),
            );
        }
    }

    /// The old reducer takes reports, not decisions.
    fn decided(&mut self, _: KeySeq, _: u64, _: (KeyEvent, KeySource), _: &Decision) {}

    /// Notes each key the latency line counts from, then posts the
    /// report's commands to the reducer.
    fn report(&mut self, report: KeyReport) {
        match &report {
            KeyReport::Typed { pressed_at_us, .. } => self.last_key.saw(*pressed_at_us, true),
            KeyReport::Observed { pressed_at_us, .. }
            | KeyReport::Held { pressed_at_us, .. }
            | KeyReport::Passed { pressed_at_us, .. } => self.last_key.saw(*pressed_at_us, false),
            KeyReport::Control { .. }
            | KeyReport::Gesture { .. }
            | KeyReport::Deferred { .. }
            | KeyReport::Handled(_)
            | KeyReport::Alt { .. } => {}
        }
        let key_seq = key_of(&report);
        commands_for(report, &self.tables, |command| {
            self.posts.command(command, key_seq);
        });
    }

    /// The old reducer reads typed text from the reports.
    fn takes_typing(&self) -> bool {
        true
    }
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

    /// Core makes its own commands from each key, so the only report it is
    /// told is a harness's numbered stroke's end, behind everything the
    /// stroke caused; each key the latency line counts from is noted.
    /// Typed text, which the old reducer reads from the reports, comes to
    /// Core with typing echo in the product phase.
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

/// The key a report is of, when it names one.
fn key_of(report: &KeyReport) -> Option<KeySeq> {
    match report {
        KeyReport::Observed { key_seq, .. }
        | KeyReport::Held { key_seq, .. }
        | KeyReport::Passed { key_seq, .. }
        | KeyReport::Typed { key_seq, .. }
        | KeyReport::Control { key_seq, .. }
        | KeyReport::Gesture { key_seq, .. } => Some(*key_seq),
        KeyReport::Deferred { .. } | KeyReport::Handled(_) | KeyReport::Alt { .. } => None,
    }
}

/// Any other key passed to the application that types no text.
const OTHER_KEY: CaretKey = CaretKey {
    motion: CaretMotion::Other,
    select: false,
};

/// A press as Core's queue input, traced `trace_id`: the action the hook
/// chose, whose caret key the reducer thread binds to the committed focus
/// as Core takes it, in the order of the inputs before it.
fn press(
    trace_id: TraceId,
    key_seq: KeySeq,
    pressed_at_us: u64,
    action: PressAction,
) -> KeyCommand {
    queued(
        trace_id,
        pressed_at_us,
        QueueInput::Press(Box::new(Press {
            key_seq,
            pressed_at_us,
            action,
        })),
    )
}

/// `input` for Core's event queue, traced `trace_id`, at `at_us`.
fn queued(trace_id: TraceId, at_us: u64, input: QueueInput) -> KeyCommand {
    KeyCommand::Input(Box::new(Arrival {
        at_us,
        input: Input::Queue { trace_id, input },
    }))
}

/// A caret key's action, not yet bound.
fn caret_key(key: CaretKey, held: Option<HeldStroke>) -> PressAction {
    PressAction::CaretKey {
        key,
        held,
        bound: None,
    }
}

/// The commands an observed gesture is to the reducer, in order: a caret
/// key's, a clearing key's or an editing chord's.
fn observed_commands(
    gesture: &EmittedGesture,
    key_seq: KeySeq,
    pressed_at_us: u64,
    tables: &Tables,
    post: &mut impl FnMut(KeyCommand),
) {
    let trace_id = gesture.trace_id;
    let action = |action| press(trace_id, key_seq, pressed_at_us, action);
    let chord = tables.editing_chords.contains(&gesture.gesture);
    if let Some(&caret) = tables.caret_keys.get(&gesture.gesture) {
        post(action(caret_key(caret, None)));
    } else if tables.clearing_keys.contains(&gesture.gesture) {
        // The typing held is forgotten first; then the key is judged as
        // what else it is (Escape clearing a terminal's line speaks what it
        // removed).
        post(action(PressAction::Clearing));
        post(action(if chord {
            PressAction::EditingChord
        } else {
            caret_key(OTHER_KEY, None)
        }));
    } else if chord {
        post(action(PressAction::EditingChord));
    }
}

/// The commands `report` is to the reducer, in order, each given to
/// `post`: none for a gesture nothing is bound to.
fn commands_for(report: KeyReport, tables: &Tables, mut post: impl FnMut(KeyCommand)) {
    match report {
        KeyReport::Observed {
            gesture,
            key_seq,
            pressed_at_us,
        } => observed_commands(&gesture, key_seq, pressed_at_us, tables, &mut post),
        // A held key joins Core's stroke line, which sends it on, with the
        // caret key the gesture map gave it.
        KeyReport::Held {
            gesture,
            key,
            key_seq,
            pressed_at_us,
            stroke,
        } => {
            let held = HeldStroke::of(&gesture.gesture, stroke);
            post(press(
                gesture.trace_id,
                key_seq,
                pressed_at_us,
                caret_key(key, Some(held)),
            ));
        }
        KeyReport::Deferred { stroke, pressed } => post(queued(
            TraceId::mint(),
            verbatim_process::clock::now_us(),
            QueueInput::Deferred { stroke, pressed },
        )),
        KeyReport::Passed {
            trace_id,
            key_seq,
            pressed_at_us,
        } => post(press(
            trace_id,
            key_seq,
            pressed_at_us,
            caret_key(OTHER_KEY, None),
        )),
        KeyReport::Typed {
            trace_id,
            key_seq,
            text,
            pressed_at_us,
        } => post(press(
            trace_id,
            key_seq,
            pressed_at_us,
            PressAction::Typed { text },
        )),
        KeyReport::Control {
            trace_id,
            key_seq,
            pressed_at_us,
        } => post(press(
            trace_id,
            key_seq,
            pressed_at_us,
            PressAction::Control,
        )),
        KeyReport::Gesture {
            gesture,
            key_seq,
            pressed_at_us,
        } => {
            if let Some(command) = gesture_command(&gesture, key_seq, pressed_at_us, tables) {
                post(command);
            }
        }
        KeyReport::Handled(number) => post(KeyCommand::Handled(number)),
        // Alt joins Core's key state at once, in the order of the inputs
        // the reducer takes, so a tell reads it at its arrival.
        KeyReport::Alt { down } => post(queued(
            TraceId::mint(),
            verbatim_process::clock::now_us(),
            QueueInput::Alt { down },
        )),
    }
}

/// The command a gesture is to the reducer: the menu's, the time's or the
/// shell list's script or a review command, as a press; a lock key's
/// press; `None` for a gesture nothing is bound to.
fn gesture_command(
    gesture: &EmittedGesture,
    key_seq: KeySeq,
    pressed_at_us: u64,
    tables: &Tables,
) -> Option<KeyCommand> {
    let trace_id = gesture.trace_id;
    let repeat = gesture.repeat;
    let script = |script| {
        press(
            trace_id,
            key_seq,
            pressed_at_us,
            PressAction::Script { script, repeat },
        )
    };
    if gesture.gesture == tables.show_menu {
        return Some(script(Script::ShowMenu));
    }
    if let Some(&toggle) = tables.toggles.get(&gesture.gesture) {
        return Some(KeyCommand::Input(Box::new(Arrival {
            at_us: pressed_at_us,
            input: Input::ToggleKeyPressed { trace_id, toggle },
        })));
    }
    match tables.scripts.get(&gesture.gesture)? {
        ScriptAction::SpeakTime => Some(script(Script::ReportTime)),
        ScriptAction::ShowTrayList => Some(script(Script::ShellList)),
        action @ (ScriptAction::ReportCurrentObject
        | ScriptAction::MoveToParent
        | ScriptAction::MoveToNextSibling
        | ScriptAction::MoveToPreviousSibling
        | ScriptAction::MoveToFirstChild
        | ScriptAction::MoveReviewCursorToFocus
        | ScriptAction::ActivateCurrentObject
        | ScriptAction::ReviewTop
        | ScriptAction::ReviewPreviousLine
        | ScriptAction::ReviewCurrentLine
        | ScriptAction::ReviewNextLine
        | ScriptAction::ReviewPreviousWord
        | ScriptAction::ReviewCurrentWord
        | ScriptAction::ReviewNextWord
        | ScriptAction::ReviewStartOfLine
        | ScriptAction::ReviewPreviousCharacter
        | ScriptAction::ReviewCurrentCharacter
        | ScriptAction::ReviewNextCharacter
        | ScriptAction::ReviewEndOfLine
        | ScriptAction::ReviewBottom
        | ScriptAction::ReviewPreviousPage
        | ScriptAction::ReviewNextPage
        | ScriptAction::ReviewSelectionStart
        | ScriptAction::ReviewSelectionEnd
        | ScriptAction::SayAllFromReview
        | ScriptAction::SayAllFromCaret
        | ScriptAction::SetStartMarker
        | ScriptAction::MoveToStartMarker
        | ScriptAction::SelectThenCopy
        | ScriptAction::ToggleFollowCaret
        | ScriptAction::ToggleTypedCharacters
        | ScriptAction::ToggleTypedWords
        | ScriptAction::ToggleReportNewOutput
        | ScriptAction::ReportCaretLocation
        | ScriptAction::ReportReviewLocation
        | ScriptAction::ReportFocus
        | ScriptAction::ReportStatusBar
        | ScriptAction::PreviousCommand
        | ScriptAction::NextCommand) => action.review_command().map(|command| {
            press(
                trace_id,
                key_seq,
                pressed_at_us,
                PressAction::Command { command, repeat },
            )
        }),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_input::KeyboardLayout;
    use verbatim_model::stroke::Stroke;
    use verbatim_model::{GestureId, LockKey, ReviewCommand, TraceId};
    use verbatim_process::link::{RingTaker, RootPort};
    use verbatim_process::port_queue::{PortQueue, port_queue};
    use verbatim_recording::recorder::Stamp;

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

    /// What each command `report` is to the reducer says, in order, with
    /// the desktop layout's tables.
    fn mapped(report: KeyReport) -> Vec<String> {
        mapped_in(KeyboardLayout::Desktop, report)
    }

    /// What each command `report` is to the reducer says, in order, with
    /// `layout`'s tables.
    fn mapped_in(layout: KeyboardLayout, report: KeyReport) -> Vec<String> {
        let mut commands = Vec::new();
        commands_for(report, &tables(layout), |command| {
            commands.push(command);
        });
        commands
            .into_iter()
            .map(|command| match command {
                KeyCommand::Input(arrival) => match arrival.input {
                    Input::Queue { input, .. } => format!("{input:?}"),
                    input @ (Input::ToggleKeyPressed { .. }
                    | Input::Tick
                    | Input::Settings(_)
                    | Input::Reported(_)
                    | Input::UtteranceCancelled { .. }
                    | Input::UtteranceFailed { .. }
                    | Input::Started
                    | Input::Exiting { .. }
                    | Input::ErrorLogged
                    | Input::LockKeyToggled { .. }
                    | Input::ClockRead { .. }
                    | Input::ClipboardCopied { .. }
                    | Input::ShellItemGone { .. }
                    | Input::ShellItemUnclickable { .. }
                    | Input::ShellItemClickFailed { .. }
                    | Input::BlockedByMessageBox { .. }
                    | Input::PreviewSpeech { .. }
                    | Input::PreviewEarcon(_)
                    | Input::TerminalTimer { .. }) => format!("{input:?}"),
                },
                KeyCommand::Handled(number) => format!("handled {number}"),
            })
            .collect()
    }

    /// Alt's report is Core's queue input, Alt down or up, and nothing
    /// else.
    #[test]
    fn alt_is_one_queue_input_to_core() {
        for down in [true, false] {
            let mut commands = Vec::new();
            commands_for(
                KeyReport::Alt { down },
                &tables(KeyboardLayout::Desktop),
                |command| commands.push(command),
            );
            let [KeyCommand::Input(input)] = commands.as_slice() else {
                panic!("one input: {} commands", commands.len());
            };
            let Input::Queue { input, .. } = &input.input else {
                panic!("a queue input: {input:?}");
            };
            assert_eq!(
                *input,
                verbatim_model_old::request::QueueInput::Alt { down }
            );
        }
    }

    fn emitted(trace_id: TraceId, gesture: &str, repeat: u8) -> EmittedGesture {
        EmittedGesture {
            trace_id,
            gesture: GestureId::parse(gesture).expect("valid id"),
            repeat,
        }
    }

    const PRESSED_AT_US: u64 = 1_700_000_000_123_000;

    /// What a press of key 4 with `action` is to Core, as [`mapped`] names
    /// it.
    fn pressed(action: PressAction) -> String {
        format!(
            "{:?}",
            QueueInput::Press(Box::new(Press {
                key_seq: KeySeq::new(4),
                pressed_at_us: PRESSED_AT_US,
                action,
            }))
        )
    }

    fn gesture(trace_id: TraceId, name: &str, repeat: u8) -> KeyReport {
        KeyReport::Gesture {
            gesture: emitted(trace_id, name, repeat),
            key_seq: KeySeq::new(4),
            pressed_at_us: PRESSED_AT_US,
        }
    }

    #[test]
    fn each_report_maps_to_its_commands() {
        let trace_id = TraceId::mint();
        let key_seq = KeySeq::new(4);
        let caret = |motion| {
            pressed(caret_key(
                CaretKey {
                    motion,
                    select: false,
                },
                None,
            ))
        };
        let observed = |name| KeyReport::Observed {
            gesture: emitted(trace_id, name, 0),
            key_seq,
            pressed_at_us: PRESSED_AT_US,
        };
        assert_eq!(
            mapped(observed("kb:downarrow")),
            [caret(CaretMotion::NextLine)]
        );
        assert_eq!(
            mapped(observed("kb:escape")),
            [
                pressed(PressAction::Clearing),
                pressed(PressAction::EditingChord)
            ]
        );
        assert_eq!(
            mapped(observed("kb:control+z")),
            [pressed(PressAction::EditingChord)]
        );
        assert_eq!(
            mapped(KeyReport::Passed {
                trace_id,
                key_seq,
                pressed_at_us: PRESSED_AT_US
            }),
            [caret(CaretMotion::Other)]
        );
        assert_eq!(mapped(KeyReport::Handled(3)), ["handled 3"]);
        assert_eq!(
            mapped(KeyReport::Control {
                trace_id,
                key_seq,
                pressed_at_us: PRESSED_AT_US
            }),
            [pressed(PressAction::Control)]
        );
        assert_eq!(
            mapped(KeyReport::Typed {
                trace_id,
                key_seq,
                text: "a".to_owned(),
                pressed_at_us: PRESSED_AT_US
            }),
            [pressed(PressAction::Typed {
                text: "a".to_owned()
            })]
        );
    }

    #[test]
    fn each_gesture_maps_to_its_script_command_or_lock_key() {
        let trace_id = TraceId::mint();
        let script = |script, repeat| pressed(PressAction::Script { script, repeat });
        assert_eq!(
            mapped(gesture(trace_id, "kb:verbatim+v", 0)),
            [script(Script::ShowMenu, 0)]
        );
        assert_eq!(
            mapped(gesture(trace_id, "kb:verbatim+f12", 1)),
            [script(Script::ReportTime, 1)]
        );
        assert_eq!(
            mapped(gesture(trace_id, "kb:verbatim+f11", 0)),
            [script(Script::ShellList, 0)]
        );
        assert_eq!(
            mapped(gesture(trace_id, "kb:numpad8", 2)),
            [pressed(PressAction::Command {
                command: ReviewCommand::ReviewCurrentLine,
                repeat: 2
            })]
        );
        assert_eq!(
            mapped(gesture(trace_id, "kb:scrolllock", 0)),
            [format!(
                "{:?}",
                Input::ToggleKeyPressed {
                    trace_id,
                    toggle: LockKey::ScrollLock,
                }
            )]
        );
        assert_eq!(
            mapped(gesture(trace_id, "kb:verbatim+q", 0)),
            Vec::<String>::new()
        );
    }

    /// A laptop gesture maps through the laptop layout's table, and the
    /// desktop layout, which does not bind it, maps it to nothing.
    #[test]
    fn a_laptop_gesture_maps_to_its_command_only_in_the_laptop_layout() {
        let trace_id = TraceId::mint();
        let report = || gesture(trace_id, "kb:verbatim+shift+period", 1);
        assert_eq!(
            mapped_in(KeyboardLayout::Laptop, report()),
            [pressed(PressAction::Command {
                command: ReviewCommand::ReviewCurrentLine,
                repeat: 1
            })]
        );
        assert_eq!(
            mapped_in(KeyboardLayout::Desktop, report()),
            Vec::<String>::new()
        );
    }

    /// The hook's ports over the reducer's port and the speech queue's,
    /// real completion-port queues, with their taking ends.
    fn ports() -> (KeyPorts, PortQueue<KeyCommand>, PortQueue<QueueItem>) {
        let (commands, commands_taken) = port_queue().expect("the reducer's port");
        let (speech, speech_taken) = port_queue().expect("the speech queue's port");
        let ports = KeyPorts::new(
            tables(KeyboardLayout::Desktop),
            commands,
            speech,
            Arc::new(LastKey::new()),
        );
        (ports, commands_taken, speech_taken)
    }

    /// A command the hook posted to the reducer's port, by its key.
    #[derive(Debug, PartialEq, Eq)]
    enum Posted {
        /// The key's typed text.
        Typed(KeySeq),
        /// The key's speech cut.
        Cut(KeySeq),
    }

    /// Each command waiting on `port`, typed text and speech cuts being the
    /// only commands these tests post.
    fn typed_keys(port: &mut PortQueue<KeyCommand>) -> Vec<Posted> {
        std::iter::from_fn(|| port.try_recv())
            .map(|command| match command {
                KeyCommand::Input(arrival) => match arrival.input {
                    Input::Queue {
                        input: QueueInput::Press(press),
                        ..
                    } if matches!(press.action, PressAction::Typed { .. }) => {
                        Posted::Typed(press.key_seq)
                    }
                    Input::Queue {
                        input: QueueInput::SpeechCut { key },
                        ..
                    } => Posted::Cut(key),
                    other @ (Input::ToggleKeyPressed { .. }
                    | Input::Queue { .. }
                    | Input::Tick
                    | Input::Settings(_)
                    | Input::Reported(_)
                    | Input::UtteranceCancelled { .. }
                    | Input::UtteranceFailed { .. }
                    | Input::Started
                    | Input::Exiting { .. }
                    | Input::ErrorLogged
                    | Input::LockKeyToggled { .. }
                    | Input::ClockRead { .. }
                    | Input::ClipboardCopied { .. }
                    | Input::ShellItemGone { .. }
                    | Input::ShellItemUnclickable { .. }
                    | Input::ShellItemClickFailed { .. }
                    | Input::BlockedByMessageBox { .. }
                    | Input::PreviewSpeech { .. }
                    | Input::PreviewEarcon(_)
                    | Input::TerminalTimer { .. }) => panic!("the hook posted {other:?}"),
                },
                KeyCommand::Handled(number) => panic!("the hook posted handled {number}"),
            })
            .collect()
    }

    /// The key each cancel waiting on `port` names, `None` for any other
    /// item, a pause toggle being the only other these tests post.
    fn cancelled_keys(port: &mut PortQueue<QueueItem>) -> Vec<Option<KeySeq>> {
        std::iter::from_fn(|| port.try_recv())
            .map(|item| item.cancels_through())
            .collect()
    }

    fn typed(key_seq: KeySeq) -> KeyReport {
        KeyReport::Typed {
            trace_id: TraceId::mint(),
            key_seq,
            text: "a".to_owned(),
            pressed_at_us: PRESSED_AT_US,
        }
    }

    /// A key's command the reducer's port refuses is kept on the hook
    /// thread and posted ahead of the next key's: each is taken once, in
    /// the hook's order.
    #[test]
    fn a_refused_key_command_is_posted_before_the_next_keys_commands() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second) = (KeySeq::new(91_001), KeySeq::new(91_002));
        let refusal = verbatim_faults::arm(
            verbatim_faults::Fault::KeyPostRefused,
            move |post: &PostSubject| {
                *post
                    == PostSubject {
                        speech: false,
                        key_seq: Some(first),
                    }
            },
            1,
        );
        let (mut ports, mut commands, _speech) = ports();

        ports.report(typed(first));
        assert_eq!(typed_keys(&mut commands), [], "the refused command is kept");
        ports.report(typed(second));
        assert_eq!(
            typed_keys(&mut commands),
            [Posted::Typed(first), Posted::Typed(second)],
            "the kept command first, then the next key's"
        );
        drop(refusal);
    }

    /// A key's cancel the speech queue's port refuses is kept, and the
    /// `SpeechCut` the key posts after it waits behind it; both are
    /// posted ahead of the next key's posts, each taken once.
    #[test]
    fn a_refused_speech_cancel_is_posted_before_the_next_keys_posts() {
        // Keys no other test posts, so the selector names this test's post.
        let (first, second) = (KeySeq::new(92_001), KeySeq::new(92_002));
        // Refused as the key posts it, and again as the key's own
        // `SpeechCut` is posted behind it.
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
        let (mut ports, mut commands, mut speech) = ports();

        ports.speech(KeySpeechEffect::Cancel, first);
        assert_eq!(
            cancelled_keys(&mut speech),
            [],
            "the refused cancel is kept"
        );
        assert_eq!(
            typed_keys(&mut commands),
            [],
            "the key's SpeechCut waits behind its cancel"
        );
        ports.speech(KeySpeechEffect::Cancel, second);
        assert_eq!(
            cancelled_keys(&mut speech),
            [Some(first), Some(second)],
            "the kept cancel first, then the next key's"
        );
        assert_eq!(
            typed_keys(&mut commands),
            [Posted::Cut(first), Posted::Cut(second)],
            "each key's SpeechCut, once"
        );
        drop(refusal);
    }

    /// Shift's pause toggle waits behind a key's kept cancel rather than
    /// overtaking it.
    #[test]
    fn a_pause_toggle_is_posted_behind_a_kept_speech_cancel() {
        // A key no other test posts, so the selector names this test's post.
        let key = KeySeq::new(93_001);
        // Refused as the key posts it, and again as the key's own
        // `SpeechCut` is posted behind it.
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
        let (mut ports, _commands, mut speech) = ports();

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

    /// Enter, held in a text field, is the new-line caret key, as the
    /// numpad's Enter is.
    #[test]
    fn a_held_enter_maps_to_the_new_line_key() {
        for (name, extended) in [("kb:enter", false), ("kb:numpadenter", true)] {
            let stroke = Stroke {
                vk: 0x0D,
                scan_code: 0x1C,
                extended,
                sequence: 1,
            };
            assert_eq!(
                mapped(KeyReport::Held {
                    gesture: emitted(TraceId::mint(), name, 0),
                    key: held_key(name),
                    key_seq: KeySeq::new(4),
                    pressed_at_us: PRESSED_AT_US,
                    stroke,
                }),
                [pressed(caret_key(
                    CaretKey {
                        motion: CaretMotion::NewLine,
                        select: false
                    },
                    Some(HeldStroke::of(
                        &GestureId::parse(name).expect("valid id"),
                        stroke
                    ))
                ))],
                "{name}"
            );
        }
    }

    #[test]
    fn a_held_caret_key_maps_to_its_held_key() {
        let trace_id = TraceId::mint();
        let key_seq = KeySeq::new(4);
        assert_eq!(
            mapped(KeyReport::Held {
                gesture: emitted(trace_id, "kb:downarrow", 0),
                key: held_key("kb:downarrow"),
                key_seq,
                pressed_at_us: PRESSED_AT_US,
                stroke: Stroke {
                    vk: 0x28,
                    scan_code: 0x50,
                    extended: true,
                    sequence: 1
                },
            }),
            [pressed(caret_key(
                CaretKey {
                    motion: CaretMotion::NextLine,
                    select: false
                },
                Some(HeldStroke {
                    stroke: Stroke {
                        vk: 0x28,
                        scan_code: 0x50,
                        extended: true,
                        sequence: 1
                    },
                    modifiers: Vec::new(),
                })
            ))]
        );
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
            KeyPorts::to_core(ring, speech, last_key),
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
            .map(|told| match told.refused() {
                FromHook::Key(key) => format!("key {}", key.key().get()),
                FromHook::Handled(number) => format!("handled {number}"),
                FromHook::WakeRefused { .. } => "wake refused".to_owned(),
            })
            .collect()
    }

    /// Every report the old reducer reads but `Handled`, of key `key`.
    fn reports_but_handled(key: KeySeq) -> Vec<KeyReport> {
        let gesture = |name| emitted(TraceId::mint(), name, 0);
        vec![
            KeyReport::Alt { down: true },
            typed(key),
            KeyReport::Passed {
                trace_id: TraceId::mint(),
                key_seq: key,
                pressed_at_us: PRESSED_AT_US,
            },
            KeyReport::Control {
                trace_id: TraceId::mint(),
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

    /// A line that takes every item but whose wake Windows refuses: it
    /// gives the report of the refusal for every item but a report.
    struct Unwoken(Vec<FromHook>);

    impl CoreLine for Unwoken {
        type Item = FromHook;

        fn send(&mut self, item: FromHook, _: Place) -> Result<Option<FromHook>, FromHook> {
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
        let mut posts = Posts::new(Unwoken(Vec::new()), speech);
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
