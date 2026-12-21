//! What each `take` line of Core's thread names, read back from the
//! recording into the one type its shell takes ([`inbox::Waking`]), and what
//! is held against the replay as it is: a key against the hook's stand-in, a
//! message against its reader's replay, and an end of a child against Core's
//! launches. What does not read back is listed, and stops Core.

use verbatim_core_shell_logic::child::{FromChild, kind_of, undecoded};
use verbatim_core_shell_logic::inbox::{self, Control, LaunchedChild, Parts};
use verbatim_core_shell_logic::serve::Lost;
use verbatim_input::FromHook;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Receive, Sent, Take};

use super::number;
use super::replaying::Replaying;
use crate::delivery::Delivery;
use crate::delivery::table::At;

/// What a line holds of an inbox item's live parts: the form Core's shell
/// writes them in ([`inbox::Item`]).
#[derive(Debug)]
pub(super) enum Line {}

impl Parts for Line {
    type Ticket = PeerGeneration;
    type Launched = LaunchedChild;
    type Exit = PeerGeneration;
    type Lost = Lost;
    type Reply = ();
}

/// An item of Core's inbox as its hand-off writes it.
type Item = inbox::Item<Line>;

/// The peer generation of the child whose pipe Core had closed, where the
/// hand-off holding `text` is that child's exit, or Core's word that it could
/// not wait for it.
pub(crate) fn closes(text: &str) -> Option<u64> {
    match serde_json::from_str(text) {
        Ok(Item::Exited(generation) | Item::Unwaited(generation)) => Some(generation.0.0.get()),
        _ => None,
    }
}

/// Whether the hand-off holding `text` is an `AwaitIdle`.
pub(crate) fn awaits_idle(text: &str) -> bool {
    matches!(
        serde_json::from_str(text),
        Ok(Item::Control(Control::AwaitIdle { .. }))
    )
}

/// Whether the hand-off holding `text` is one that Core's own thread may post
/// from outside its turns.
pub(crate) fn posted_from_outside(text: &str) -> bool {
    matches!(
        serde_json::from_str(text),
        Ok(Item::ErrorLogged { .. } | Item::ReleaseHeldKeys(_) | Item::Strayed(_))
    )
}

/// Whether Core's turn of the item `text` holds may write the keyboard hook's
/// records itself, in the turn: each caller of its shell's `drain_keys` and
/// `stop_keys` that an item leads to. A child's exit is dumped by its code, or
/// by a crash its watch saw, which the log does not hold, so every one may.
pub(crate) fn may_drain_keys(text: &str) -> bool {
    let Ok(item) = serde_json::from_str::<Item>(text) else {
        return false;
    };
    match item {
        Item::Exited(_) | Item::Stop(_) | Item::Quit => true,
        Item::Control(control) => match control {
            Control::Quit | Control::DumpRecorder(()) => true,
            Control::Read(_)
            | Control::AwaitIdle { .. }
            | Control::DumpTree { .. }
            | Control::OpenMenu(())
            | Control::InjectFault(_) => false,
        },
        Item::Launched(..)
        | Item::LaunchFailed(_)
        | Item::Ended(_)
        | Item::ProgramExited(_)
        | Item::Unwaited(_)
        | Item::Unjoined(_)
        | Item::Strayed(_)
        | Item::Spoke(_)
        | Item::Hooked
        | Item::ReleaseHeldKeys(_)
        | Item::ErrorLogged { .. } => false,
    }
}

/// The child whose launch the hand-off holding `text` tells Core of, by its
/// launch's generation, if it is such a hand-off.
pub(crate) fn launched(text: &str) -> Option<(PeerGeneration, LaunchedChild)> {
    match serde_json::from_str(text) {
        Ok(Item::Launched(launch, child)) => Some((launch, child)),
        _ => None,
    }
}

/// Whether the hand-off holding `text` is Core's own word of a child whose
/// exit it could not wait for, which it posts once it has dumped it.
pub(crate) fn ends_unwaited(text: &str) -> bool {
    matches!(serde_json::from_str(text), Ok(Item::Unwaited(_)))
}

/// What a `take` of Core's thread names, read back.
pub(super) type Waking = inbox::Waking<Line>;

impl Replaying {
    /// What `take` names, read back from the line that holds it, with the
    /// message a replayed reader wrote for it, if one did; none, listed,
    /// for what does not read back.
    pub(super) fn read_back(&mut self, take: &Take, message: Option<FromChild>) -> Option<Waking> {
        match take {
            Take::Line(number) => {
                let place = self.world.borrow().process().place(number.get());
                let Some(place) = place else {
                    self.wrong(format_args!("a take of line {number}, which the log lacks"));
                    return None;
                };
                match self.line(place) {
                    Some(Kind::Receive(receive)) => self.received(&receive, message),
                    Some(Kind::Send(Sent::Hand { item: json, .. })) => {
                        let item = self.parsed("an item", json.text())?;
                        self.known(item).map(Waking::Item)
                    }
                    Some(_) | None => {
                        self.wrong(format_args!(
                            "a take of line {number}, which is no hand-off"
                        ));
                        None
                    }
                }
            }
            Take::Key { item, .. } => match self.parsed("a hook's post", item.text())? {
                FromHook::Key(told) => match self.hook.reached(told) {
                    Ok(key) => Some(Waking::Hooked(FromHook::Key(key))),
                    Err(differs) => {
                        self.wrong(differs);
                        None
                    }
                },
                told @ (FromHook::Handled(_) | FromHook::WakeRefused { .. }) => {
                    Some(Waking::Hooked(told))
                }
            },
            Take::Pass { .. } | Take::Off { .. } | Take::Timer => {
                self.wrong(format_args!("a take Core's thread never makes: {take:?}"));
                None
            }
        }
    }

    /// `item`, unless it tells of a child Core never launched, which is
    /// listed. A child that Core's shell ended, since its exit could not be
    /// waited for, has its exit taken here, and is listed too unless Core
    /// closed its pipe.
    fn known(&mut self, item: Item) -> Option<Item> {
        if let Item::Exited(generation) | Item::Unwaited(generation) | Item::Unjoined(generation) =
            &item
            && !self.children.holds(*generation)
        {
            self.wrong(format_args!(
                "an end of generation {}, which Core never launched",
                number(*generation)
            ));
            return None;
        }
        if let Item::Unwaited(generation) = &item
            && self.children.exited(*generation, |_| ()).is_none()
        {
            self.wrong(format_args!(
                "an end of generation {}, whose pipe Core never closed",
                number(*generation)
            ));
            return None;
        }
        // A defect of Core's, which fails the replay as it does Core.
        if let Item::Strayed(generation) = &item {
            self.wrong(format_args!(
                "Core's shell was told of a stray open pipe, of generation {}",
                number(*generation)
            ));
        }
        Some(item)
    }

    /// `text`, a line's content, as `what` says it is; none, listed, where
    /// it does not read back.
    fn parsed<T: serde::de::DeserializeOwned>(&self, what: &str, text: &str) -> Option<T> {
        serde_json::from_str(text)
            .inspect_err(|error| {
                self.wrong(format_args!(
                    "{what} that does not read back: {error}: {text}"
                ));
            })
            .ok()
    }

    /// A reader's frame: the failure to decode it that Core read, else
    /// `replayed`, what its replayed reader wrote, else the recorded message,
    /// read back. One no replayed reader wrote is listed only where its
    /// delivery is from what the replayed sender makes again; one sent before
    /// the reader's root part, or by a reader the replay does not run, is
    /// delivered from its recorded content.
    fn received(&self, receive: &Receive, replayed: Option<FromChild>) -> Option<Waking> {
        let child = receive.at.pipe.child;
        let delivery = self.world.borrow().delivery(At::Pipe(receive.at));
        if replayed.is_none() && delivery == Some(Delivery::Remade) {
            self.differs(format_args!(
                "Core took {:?}, which no replayed reader wrote",
                receive.at
            ));
        }
        let text = receive.item.text();
        if let Some(frame) = undecoded(text) {
            return Some(Waking::Undecoded(frame));
        }
        let Some(generation) = self.generation_of(child) else {
            self.wrong(format_args!(
                "a message of {child:?}, which Core never launched"
            ));
            return None;
        };
        let message = match (replayed, child) {
            (Some(message), _) => message,
            (None, LogId::Reader { role, .. }) => FromChild::read(kind_of(role), text)
                .inspect_err(|error| {
                    self.wrong(format_args!(
                        "a reader's message that does not read back: {error}: {text}"
                    ));
                })
                .ok()?,
            (None, LogId::Guardian | LogId::Core { .. }) => {
                self.wrong(format_args!("a message of {child:?}, which is no reader"));
                return None;
            }
        };
        Some(Waking::Message(generation, message))
    }

    /// The generation of the child whose log is `child`.
    fn generation_of(&self, child: LogId) -> Option<PeerGeneration> {
        self.children
            .writers()
            .find(|(_, pipe, _)| pipe.log() == child)
            .map(|(generation, _, _)| generation)
    }
}
