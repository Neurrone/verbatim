//! The devices Core's effects reach: the keyboard hook, speech, the menu and
//! the control plane, attached or left out.

use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use verbatim_audio::{PassRecorder, SoundClosed};
use verbatim_core::commands::hook_rules;
use verbatim_core_live::guardian::StampReader;
use verbatim_gui::MenuHandle;
use verbatim_input::{HookTable, TableGeneration, ToHook};
use verbatim_input_windows::{
    ForegroundView, InputHook, KeyRecords, TableInForce, TablePublisher, ViewPublisher,
};
use verbatim_log::{self as log, Category};
use verbatim_model::{HookForeground, UtteranceId};
use verbatim_recording::line::PartName;
use verbatim_recording::recorder::{Carrier, Hands, Recorder, carrier};
use verbatim_settings::gui::{MenuEnded, MenuPosted, ToGui};
use verbatim_speech::EventSound;
use verbatim_speech::reducer::FromCore;
use verbatim_speech_shell::children::HostItem;
use verbatim_speech_shell::{Speech, SpeechStart};
use verbatim_windows_calls::api::{Held, MenuApi, Recorded};

use super::to_core::{Inboxes, Item};
use crate::harness::Keyboard;
use crate::keys::KeysStart;
use crate::menu::{Gui, GuiEnding};
use crate::speech::{self, ToOthers};
use verbatim_core::{Posted, ToAudio};

/// The keyboard hook and speech, as Core's shell holds them: [`Attached`]
/// in Verbatim, and none in a test of the shell's other work.
pub trait Devices {
    /// An end asked of the GUI, which its wait takes.
    type MenuEnding;

    /// Carries out one of Core's speech effects, in a turn, by which, as
    /// `by`, it writes the line of what it hands to speech.
    fn speak(&mut self, item: FromCore, by: &impl Hands);

    /// Takes what is asked of a synthesizer host's process, or came of it.
    fn host(&mut self, item: HostItem);

    /// Writes the key records the keyboard hook has pushed: before what the
    /// hook posted is taken, so that a key's `key` line comes before its
    /// `take`; before a dump or a recording's stop, so that Core's ring holds
    /// every key decided so far; and when the hook says half its ring is full.
    fn drain_keys(&mut self);

    /// The view the keyboard hook has, as [`Devices::hook`] gave it.
    fn published(&self) -> Option<HookForeground>;

    /// The generation of the table the keyboard hook decides keys with.
    fn table_generation(&self) -> TableGeneration;

    /// Tells the keyboard hook `told`: the view of the window in front, as a step
    /// changed it, before the step's effects; a table; or its stop, at a quit,
    /// behind which the keys on Core's port are dropped.
    fn hook(&mut self, told: ToHook);

    /// Plays an event's sound outside any utterance.
    fn play(&mut self, sound: EventSound);

    /// Has the audio thread do `told`.
    fn audio(&mut self, told: ToAudio);

    /// The parts of Core's checkpoint that other threads than Core's write.
    fn parts(&self) -> Vec<PartName>;

    /// Has each of [`Devices::parts`] written, of the root part numbered `root`.
    fn checkpoint(&self, root: NonZeroU64);

    /// Has every event reported from now on be one that Core's exit waits for,
    /// while [`Devices::awaits_events`].
    fn await_events(&mut self);

    /// Whether the sound or words of one of those events have not ended.
    fn awaits_events(&self) -> bool;

    /// Takes the end of an event's sound or words, as Core's inbox brought it.
    fn event_ended(&mut self, ended: UtteranceId);

    /// Ends speech, once none of those events is awaited, waiting for that until
    /// `until`.
    fn end_speech(&mut self, until: Instant);

    /// Records what is played from now on to `path`, a new sound file.
    fn record_sound(&self, path: PathBuf);

    /// Closes that file, if one is written, and tells `closed` then.
    fn close_sound(&self, closed: SoundClosed);

    /// What has the audio passes so far written, where Core is recorded and
    /// plays.
    fn passes(&self) -> Option<PassRecorder>;

    /// Tells the GUI's thread `told`, and says whether it took it.
    fn tell_gui(&mut self, told: ToGui) -> MenuPosted;

    /// Asks the GUI to end, its end to be waited for up to `within` by
    /// [`Devices::menu_ended`], which takes the end this gives.
    fn end_menu(&mut self, within: Duration) -> Self::MenuEnding;

    /// Waits for the GUI's end `ending`, until its bound.
    fn menu_ended(&mut self, ending: Self::MenuEnding) -> MenuEnded;
}

/// The GUI as a shell's devices hold it.
#[derive(Debug)]
struct Menu {
    /// What tells it, each time by an act whose line is written.
    tells: MenuHandle,
    /// Its end and the wait for it, each a recorded call.
    ends: Recorded<Gui>,
}

impl Menu {
    /// The GUI behind `menu`, its end recorded to `recorder`.
    fn new(menu: MenuHandle, recorder: &'static Recorder) -> Self {
        Self {
            tells: menu.clone(),
            ends: Recorded::new(Gui::new(menu), recorder),
        }
    }

    fn end(&mut self, within: Duration) -> MenuEnding {
        let result = self.ends.end(&within);
        match result {
            Ok(ending) => MenuEnding(ending),
            Err(never) => match never {},
        }
    }

    /// Waits for `ending`, which is let go once waited for.
    fn ended(&mut self, ending: MenuEnding) -> MenuEnded {
        let MenuEnding(held) = ending;
        let result = self.ends.ended(&held);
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

/// The keyboard hook and speech, started with Core's
/// shell and held for the process's life.
pub struct Attached {
    hook: Hook,
    /// The one writer of the hook's view, which stays on Core's thread.
    view: ViewPublisher,
    /// The one writer of the hook's table, which stays there too.
    table: TablePublisher,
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

/// What [`Attached`] starts from, taken apart as it does.
#[derive(Debug)]
pub struct AttachedStart {
    /// The keyboard hook's settings.
    pub(super) keys: KeysStart,
    /// Whether the hook is installed.
    pub(super) keyboard: Keyboard,
    /// What the hook reads Core's thread's busy stamp by.
    pub(super) core_thread: StampReader,
    /// Speech's settings.
    pub(super) speech: SpeechStart,
    /// The handle on the GUI.
    pub(super) menu: MenuHandle,
}

impl std::fmt::Debug for Attached {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Attached")
    }
}

impl Attached {
    /// Starts speech, telling Core's inbox what it reaches and
    /// reporting it to the control plane's, then writes the line of the
    /// table of keys by `before` and installs the keyboard hook with it, which posts to Core's port, unless `start` says it is
    /// unhooked: speech first, so that the hook's first cut has a port.
    /// It holds the GUI's handle, and the hook's view's publisher,
    /// made here on Core's thread, which it cannot leave. `before` writes
    /// the line of what it hands Core, before Core's first turn.
    ///
    /// # Errors
    ///
    /// The error of speech that could
    /// not start or of a hook that could not be installed.
    pub fn start(
        start: AttachedStart,
        inboxes: Inboxes<'_>,
        before: &Carrier<carrier::Start>,
    ) -> std::io::Result<Self> {
        let AttachedStart {
            keys,
            keyboard,
            core_thread,
            speech,
            menu,
        } = start;
        let core = inboxes.core;
        let speech = Speech::start(speech, Arc::new(ToOthers::new(inboxes)), core.recorder())?;
        let (view, reader) = ForegroundView::new();
        // The table's line first, then the hook, which is given it.
        let first = keys.tell(before);
        let (table, table_reader) = TableInForce::new(first);
        let hook = match keyboard {
            Keyboard::Hooked => {
                let (held, records) = crate::keys::start(
                    (core.outside().inbox().clone(), speech.posts()),
                    (table_reader, reader, core_thread),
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
        core.try_send(Item::Posted(Posted::Hooked), before)
            .map_err(|unposted| {
                std::io::Error::other(format!(
                    "Core could not be told its hook is installed: {unposted:?}"
                ))
            })?;
        Ok(Self {
            hook,
            view,
            table,
            speech,
            menu: Menu::new(menu, core.recorder()),
        })
    }
}

/// Whether `sound` is to have no end, as a test armed it; panics where one armed
/// that.
#[cfg(test)]
fn never_ends(sound: &EventSound) -> bool {
    use verbatim_faults::{Fault, hit};
    let indication = sound.cue().indication.clone();
    let sound = (std::thread::current().id(), indication);
    let panics = hit(Fault::SoundPanics, &sound);
    assert!(!panics, "the sound's panic point, {}", sound.1);
    hit(Fault::SoundNeverEnds, &sound)
}

impl Devices for Attached {
    type MenuEnding = MenuEnding;

    fn speak(&mut self, item: FromCore, by: &impl Hands) {
        self.speech.hand(item, by);
    }

    fn host(&mut self, item: HostItem) {
        self.speech.host(item);
    }

    fn drain_keys(&mut self) {
        self.hook.drain();
    }

    fn published(&self) -> Option<HookForeground> {
        self.view.published()
    }

    fn table_generation(&self) -> TableGeneration {
        self.table.generation()
    }

    fn hook(&mut self, told: ToHook) {
        match told {
            ToHook::HookView(view) => self.view.set(view),
            ToHook::HookTable(table) => self.table.set(table),
            ToHook::StopKeys => self.hook.stop(),
        }
    }

    fn play(&mut self, sound: EventSound) {
        #[cfg(test)]
        if never_ends(&sound) {
            self.speech.play_endless(&sound);
            return;
        }
        self.speech.play(&sound);
    }

    fn audio(&mut self, told: ToAudio) {
        speech::audio(&mut self.speech, &told);
    }

    fn parts(&self) -> Vec<PartName> {
        vec![PartName::Speech]
    }

    fn checkpoint(&self, root: NonZeroU64) {
        self.speech.checkpoint(root);
    }

    fn await_events(&mut self) {
        self.speech.await_events();
    }

    fn awaits_events(&self) -> bool {
        self.speech.awaits_events()
    }

    fn event_ended(&mut self, ended: UtteranceId) {
        self.speech.event_ended(ended);
    }

    fn end_speech(&mut self, until: Instant) {
        self.speech.end(until);
    }

    fn record_sound(&self, path: PathBuf) {
        self.speech.sound().start(path);
    }

    fn close_sound(&self, closed: SoundClosed) {
        self.speech.sound().stop(closed);
    }

    fn passes(&self) -> Option<PassRecorder> {
        self.speech.passes()
    }

    fn tell_gui(&mut self, told: ToGui) -> MenuPosted {
        self.menu.tells.tell(told)
    }

    fn end_menu(&mut self, within: Duration) -> MenuEnding {
        self.menu.end(within)
    }

    fn menu_ended(&mut self, ending: MenuEnding) -> MenuEnded {
        self.menu.ended(ending)
    }
}

/// No keyboard hook, no speech and no GUI, for a shell tested on its other
/// work: it takes no key, drops each speech effect and earcon, hears every
/// event at once, and holds a GUI whose loop has gone, so it answers
/// every menu post `Ended`.
pub struct Detached {
    menu: Menu,
    /// What a test's own mixer has its passes written by, where it has one.
    pub(super) passes: Option<PassRecorder>,
    /// The hook's view, which with no hook nothing reads but the next step.
    view: ViewPublisher,
    /// The hook's table, whose generation the next one follows.
    table: TablePublisher,
}

impl Detached {
    /// Attaches nothing, in the shape [`CoreShell::start`](super::CoreShell::start) takes.
    ///
    /// # Errors
    ///
    /// None: the shape's.
    pub fn attach(inboxes: Inboxes<'_>) -> std::io::Result<Self> {
        // The loop is dropped unrun, so the handle's posts are refused.
        let (menu, _gone) = verbatim_gui::menu();
        Ok(Self {
            menu: Menu::new(menu, inboxes.core.recorder()),
            passes: None,
            view: ForegroundView::new().0,
            table: TableInForce::new(HookTable::first(hook_rules(
                &verbatim_settings::Settings::default(),
            )))
            .0,
        })
    }
}

impl Devices for Detached {
    type MenuEnding = MenuEnding;

    fn speak(&mut self, item: FromCore, _: &impl Hands) {
        log::debug!(
            Category::Speech,
            ?item,
            "a shell with no speech drops a speech effect"
        );
    }

    fn host(&mut self, _: HostItem) {}

    fn drain_keys(&mut self) {}

    fn published(&self) -> Option<HookForeground> {
        self.view.published()
    }

    fn table_generation(&self) -> TableGeneration {
        self.table.generation()
    }

    fn hook(&mut self, told: ToHook) {
        match told {
            ToHook::HookView(view) => self.view.set(view),
            ToHook::HookTable(table) => self.table.set(table),
            ToHook::StopKeys => {}
        }
    }

    fn play(&mut self, sound: EventSound) {
        log::debug!(
            Category::Speech,
            ?sound,
            "a shell with no speech drops an event's sound"
        );
    }

    fn audio(&mut self, told: ToAudio) {
        log::debug!(
            Category::Speech,
            ?told,
            "a shell with no speech has no audio thread"
        );
    }

    fn parts(&self) -> Vec<PartName> {
        Vec::new()
    }

    fn checkpoint(&self, _: NonZeroU64) {}

    fn await_events(&mut self) {}

    fn awaits_events(&self) -> bool {
        false
    }

    fn event_ended(&mut self, _: UtteranceId) {}

    fn end_speech(&mut self, _: Instant) {}

    /// With no speech, nothing is played.
    fn record_sound(&self, _: PathBuf) {}

    fn close_sound(&self, closed: SoundClosed) {
        closed(Ok(()));
    }

    fn passes(&self) -> Option<PassRecorder> {
        self.passes.clone()
    }

    fn tell_gui(&mut self, told: ToGui) -> MenuPosted {
        self.menu.tells.tell(told)
    }

    fn end_menu(&mut self, within: Duration) -> MenuEnding {
        self.menu.end(within)
    }

    fn menu_ended(&mut self, ending: MenuEnding) -> MenuEnded {
        self.menu.ended(ending)
    }
}
