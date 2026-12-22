//! The devices Core's effects reach: the keyboard hook, speech, the menu and
//! the control plane, attached or left out.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use verbatim_audio::SoundClosed;
use verbatim_control::plane::PlaneInbox;
use verbatim_core_rewrite::IdleAnswer;
use verbatim_gui::MenuHandle;
use verbatim_input::FromHook;
use verbatim_input_windows::{ForegroundView, InputHook, KeyRecords, LastKey, ViewPublisher};
use verbatim_live::core_shell::door::guardian::StampReader;
use verbatim_live::core_shell::door::link::{Completion, RingTaker, RootPort, port_queue};
use verbatim_log::{self as log, Category};
use verbatim_model::{Earcon, HookForeground, TraceId};
use verbatim_recording::recorder::{Carrier, Hands, Recorder, Stamped, carrier};
use verbatim_speech::EarconHeard;
use verbatim_windows_calls::api::{Held, MenuApi, MenuAt, MenuEnded, MenuPosted, Recorded};

use super::to_core::{CoreInbox, Item, ToCore};
use crate::harness::Keyboard;
use crate::keys::{KeysStart, RING_KEYS};
use crate::latency::Ledger;
use crate::menu::{Gui, GuiEnding};
use crate::speech::{Speech, SpeechEffect, SpeechStart};

/// Whether the exit sound was heard to its end by the exit's deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Heard {
    /// It was.
    Heard,
    /// The deadline came first: a stalled device, or a lane that refused it.
    NotHeard,
}

/// The keyboard hook and speech, as Core's shell holds them: [`Attached`]
/// in Verbatim, and none in a test of the shell's other work.
pub trait Devices {
    /// An end asked of the GUI, which its wait takes.
    type MenuEnding;

    /// The exit sound played, which its wait takes.
    type Farewell;

    /// Carries out one of Core's speech effects, in a turn, by which, as
    /// `by`, it writes the line of what it hands to speech.
    fn speak(&self, effect: SpeechEffect, by: &impl Hands);

    /// What the hook told, when `completion` is its ring's wake; `None`
    /// for any other completion.
    fn keys(&mut self, completion: &Completion) -> Option<Vec<Stamped<FromHook>>>;

    /// Writes the key records the keyboard hook has pushed, before a dump,
    /// so that Core's ring holds every key decided so far.
    fn drain_keys(&mut self);

    /// Gives `answer` once speech has taken everything said before it, asked
    /// as [`Devices::speak`] asks.
    fn after_speech(&self, answer: IdleAnswer, by: &impl Hands);

    /// The view the keyboard hook has, as [`Devices::publish`] gave it.
    fn published(&self) -> Option<HookForeground>;

    /// Publishes the keyboard hook's view of the window in front, as a step
    /// changed it, before the step's effects.
    fn publish(&self, view: Option<HookForeground>);

    /// Stops the keyboard hook, at a quit, so that no key joins Core's
    /// unsent keys after it; the keys already in Core's ring are still taken.
    fn stop_keys(&mut self);

    /// Plays `earcon` outside any utterance, on `trace`, as the theme gives
    /// it: the start sound as Core starts, the error sound for an error
    /// logged; its words, if the theme speaks it, as [`Devices::speak`]
    /// says.
    fn play(&mut self, earcon: Earcon, trace: TraceId, by: &impl Hands);

    /// Plays the exit sound on `trace`, asked as [`Devices::play`] asks, to
    /// be waited for by [`Devices::heard`], which takes what this gives.
    fn farewell(&mut self, trace: TraceId, by: &impl Hands) -> Self::Farewell;

    /// Waits until the exit sound `farewell` has been heard, or `until`.
    fn heard(&mut self, farewell: Self::Farewell, until: Instant) -> Heard;

    /// Records what is played from now on to `path`, a new sound file.
    fn record_sound(&self, path: PathBuf);

    /// Closes that file, if one is written, and tells `closed` then.
    fn close_sound(&self, closed: SoundClosed);

    /// Asks the GUI to pop Verbatim's menu, as `at` says.
    fn show_menu(&mut self, at: MenuAt) -> MenuPosted;

    /// Asks the GUI to end, its end to be waited for up to `within` by
    /// [`Devices::menu_ended`], which takes the end this gives.
    fn end_menu(&mut self, within: Duration) -> Self::MenuEnding;

    /// Waits for the GUI's end `ending`, until its bound.
    fn menu_ended(&mut self, ending: Self::MenuEnding) -> MenuEnded;
}

/// The GUI's menu calls, each recorded: a shell's devices hold one.
#[derive(Debug)]
struct Menu(Recorded<Gui>);

impl Menu {
    /// The GUI behind `menu`, its calls recorded to `recorder`.
    fn new(menu: MenuHandle, recorder: &'static Recorder) -> Self {
        Self(Recorded::new(Gui::new(menu), recorder))
    }

    fn show(&mut self, at: MenuAt) -> MenuPosted {
        let result = self.0.show(&at);
        match result {
            Ok(answer) => answer,
            Err(never) => match never {},
        }
    }

    fn end(&mut self, within: Duration) -> MenuEnding {
        let result = self.0.end(&within);
        match result {
            Ok(ending) => MenuEnding(ending),
            Err(never) => match never {},
        }
    }

    /// Waits for `ending`, which is let go once waited for.
    fn ended(&mut self, ending: MenuEnding) -> MenuEnded {
        let MenuEnding(held) = ending;
        let result = self.0.ended(&held);
        // Its `release` line follows the wait's answer.
        drop(held);
        match result {
            Ok(answer) => answer,
            Err(never) => match never {},
        }
    }
}

/// An end asked of the GUI through a shell's [`Menu`], recorded as an
/// object of its own, which the wait takes.
#[derive(Debug)]
pub struct MenuEnding(Held<GuiEnding>);

/// The keyboard hook and today's speech pipeline, started with Core's
/// shell and held for the process's life.
pub struct Attached {
    /// Where the keyboard hook's keys wait for Core's thread, each stamped
    /// by its key and its place among that key's posts.
    keys: RingTaker<Stamped<FromHook>>,
    hook: Hook,
    /// The one writer of the hook's view, which stays on Core's thread.
    view: ViewPublisher,
    speech: Speech,
    /// The GUI, which the main thread runs.
    menu: Menu,
}

/// The keyboard hook, installed until a quit stops it, or never installed
/// in a test's Core.
enum Hook {
    /// Held for its drop, which unhooks it and joins its thread, with the
    /// ring of its key records while the run is recorded.
    Installed {
        held: InputHook,
        records: Option<KeyRecords>,
    },
    Stopped,
    /// Never installed: a test's Core under `VERBATIM_TEST_HOOK=none`.
    Unhooked,
}

impl Hook {
    /// Writes the key records the hook has pushed.
    fn drain(&mut self) {
        if let Self::Installed {
            records: Some(records),
            ..
        } = self
        {
            records.drain();
        }
    }

    /// Unhooks, joining the hook's thread, then writes the key records it
    /// pushed before it ended.
    fn stop(&mut self) {
        if let Self::Installed { held, records } = std::mem::replace(self, Self::Stopped) {
            match records {
                Some(mut records) => held.stop_recorded(&mut records),
                None => drop(held),
            }
        }
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        self.hook.stop();
    }
}

impl std::fmt::Debug for Attached {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Attached")
    }
}

impl Attached {
    /// Starts speech, telling Core's inbox `core` what it reaches and
    /// reporting it to the control plane's `plane`, then installs the
    /// keyboard hook, whose ring wakes `port`, unless `keyboard` is
    /// unhooked: speech first, so that the hook's first cut has a queue.
    /// It holds `menu`, the GUI's handle, and the hook's view's publisher,
    /// made here on Core's thread, which it cannot leave. `before` writes
    /// the line of what it hands Core, before Core's first turn.
    ///
    /// # Errors
    ///
    /// The error of a port that could not be made, of speech that could
    /// not start or of a hook that could not be installed.
    pub fn start(
        ((keys, keyboard, stamp), speech, menu): (
            (KeysStart, Keyboard, StampReader),
            SpeechStart,
            MenuHandle,
        ),
        port: &mut RootPort<ToCore>,
        (core, plane): (&CoreInbox, &PlaneInbox),
        before: &Carrier<carrier::Start>,
    ) -> std::io::Result<Self> {
        let (cuts, queue) = port_queue()?;
        let last_key = Arc::new(LastKey::new());
        let ledger = Arc::new(Ledger::new(Arc::clone(&last_key)));
        let speech = Speech::start(
            speech,
            (cuts.clone(), queue),
            (core.outside(), plane.clone()),
            ledger,
        )?;
        let (ring, taker) = port.ring(RING_KEYS)?;
        let (view, reader) = ForegroundView::new();
        let hook = match keyboard {
            Keyboard::Hooked => {
                let (held, records) = crate::keys::start(
                    keys,
                    (ring, cuts),
                    (last_key, reader, stamp),
                    core.recorder(),
                )?;
                Hook::Installed { held, records }
            }
            Keyboard::Unhooked => {
                log::info!(
                    Category::Keyboard,
                    "a test's Core installs no keyboard hook, as VERBATIM_TEST_HOOK says"
                );
                Hook::Unhooked
            }
        };
        // Taken at Core's first wait, after its first `Time`: with no hook,
        // the keyboard is as ready as it will be.
        core.send(Item::Hooked, before).map_err(|unposted| {
            std::io::Error::other(format!(
                "Core could not be told its hook is installed: {unposted:?}"
            ))
        })?;
        Ok(Self {
            keys: taker,
            hook,
            view,
            speech,
            menu: Menu::new(menu, core.recorder()),
        })
    }
}

impl Devices for Attached {
    type MenuEnding = MenuEnding;
    type Farewell = EarconHeard;

    fn speak(&self, effect: SpeechEffect, by: &impl Hands) {
        self.speech.apply(effect, by);
    }

    fn keys(&mut self, completion: &Completion) -> Option<Vec<Stamped<FromHook>>> {
        if !self.keys.woke(completion) {
            return None;
        }
        // The ring is taken before the hook's records are written: the hook
        // pushes a key's record before it posts anything of the key, so
        // every post taken here has its record in by now, and its `key`
        // line comes before the post's `take`.
        let taken = self.keys.take();
        self.hook.drain();
        Some(taken)
    }

    fn drain_keys(&mut self) {
        self.hook.drain();
    }

    fn after_speech(&self, answer: IdleAnswer, by: &impl Hands) {
        self.speech.after_queued(answer, by);
    }

    fn published(&self) -> Option<HookForeground> {
        self.view.published()
    }

    fn publish(&self, view: Option<HookForeground>) {
        self.view.set(view);
    }

    fn stop_keys(&mut self) {
        self.hook.stop();
    }

    fn play(&mut self, earcon: Earcon, trace: TraceId, by: &impl Hands) {
        self.speech.play(earcon, trace, by);
    }

    fn farewell(&mut self, trace: TraceId, by: &impl Hands) -> EarconHeard {
        self.speech.farewell(trace, by)
    }

    fn heard(&mut self, farewell: EarconHeard, until: Instant) -> Heard {
        if farewell.wait_until(until) {
            Heard::Heard
        } else {
            Heard::NotHeard
        }
    }

    fn record_sound(&self, path: PathBuf) {
        self.speech.sound().start(path);
    }

    fn close_sound(&self, closed: SoundClosed) {
        self.speech.sound().stop(closed);
    }

    fn show_menu(&mut self, at: MenuAt) -> MenuPosted {
        self.menu.show(at)
    }

    fn end_menu(&mut self, within: Duration) -> MenuEnding {
        self.menu.end(within)
    }

    fn menu_ended(&mut self, ending: MenuEnding) -> MenuEnded {
        self.menu.ended(ending)
    }
}

/// No keyboard hook, no speech and no GUI, for a shell tested on its other
/// work: it takes no key, drops each speech effect and earcon, hears the
/// exit sound at once, and holds a GUI whose loop has gone, so it answers
/// every menu post `Ended`.
#[derive(Debug)]
pub struct Detached {
    menu: Menu,
    /// The hook's view, which with no hook nothing reads but the next step.
    view: ViewPublisher,
}

impl Detached {
    /// Attaches nothing, in the shape [`CoreShell::start`](super::CoreShell::start) takes.
    ///
    /// # Errors
    ///
    /// None: the shape's.
    pub fn attach(
        _: &mut RootPort<ToCore>,
        (core, _): (&CoreInbox, &PlaneInbox),
    ) -> std::io::Result<Self> {
        // The loop is dropped unrun, so the handle's posts are refused.
        let (menu, _gone) = verbatim_gui::menu();
        Ok(Self {
            menu: Menu::new(menu, core.recorder()),
            view: ForegroundView::new().0,
        })
    }
}

impl Devices for Detached {
    type MenuEnding = MenuEnding;
    type Farewell = ();

    fn speak(&self, effect: SpeechEffect, _: &impl Hands) {
        log::debug!(
            Category::Speech,
            ?effect,
            "a shell with no speech drops a speech effect"
        );
    }

    fn keys(&mut self, _: &Completion) -> Option<Vec<Stamped<FromHook>>> {
        None
    }

    fn drain_keys(&mut self) {}

    /// With no speech, nothing was said before it.
    fn after_speech(&self, answer: IdleAnswer, _: &impl Hands) {
        answer.give();
    }

    fn published(&self) -> Option<HookForeground> {
        self.view.published()
    }

    fn publish(&self, view: Option<HookForeground>) {
        self.view.set(view);
    }

    fn stop_keys(&mut self) {}

    fn play(&mut self, earcon: Earcon, _: TraceId, _: &impl Hands) {
        log::debug!(
            Category::Speech,
            ?earcon,
            "a shell with no speech drops an earcon"
        );
    }

    fn farewell(&mut self, _: TraceId, _: &impl Hands) {}

    fn heard(&mut self, (): (), _: Instant) -> Heard {
        Heard::Heard
    }

    /// With no speech, nothing is played.
    fn record_sound(&self, _: PathBuf) {}

    fn close_sound(&self, closed: SoundClosed) {
        closed(Ok(()));
    }

    fn show_menu(&mut self, at: MenuAt) -> MenuPosted {
        self.menu.show(at)
    }

    fn end_menu(&mut self, within: Duration) -> MenuEnding {
        self.menu.end(within)
    }

    fn menu_ended(&mut self, ending: MenuEnding) -> MenuEnded {
        self.menu.ended(ending)
    }
}
