//! Core's machinery against scripted peers. [`Rig`](rig::Rig) stands in for Core's
//! shell and for every peer, each with its [`Side`](verbatim_protocol::peer::fixtures::Side) of the protocol, so a
//! request or a cancel that breaks it fails whichever test sent it.

mod behaviours;
mod caret;
mod caret_selection;
mod classic;
mod commands;
mod control;
mod cx;
mod descriptions;
mod dialogs;
mod drain;
mod dump;
mod effects;
mod events;
mod focus;
mod focus_text;
mod foreground;
mod front;
mod gives_up;
mod hook_view;
mod inputs;
mod key_rules;
mod keys;
mod kinds;
mod latency;
mod msaa;
mod names;
mod navigator;
mod nvda;
mod own_program;
mod peers;
mod pool;
mod programs;
mod pump;
mod queue;
mod requests;
mod results;
mod review;
mod rig;
mod rig_checks;
mod rules;
mod saved;
mod say_all;
mod settings;
mod settings_dialog;
mod simple_review;
mod sleep;
mod speech_settings;
mod speech_tries;
mod stale_speech;
mod started;
mod startup;
mod status;
mod suggestions;
mod switching;
mod synth_settings_ring;
mod things;
mod traces;
mod voice_volume;
mod work;

use verbatim_model::Pid;
use verbatim_protocol::peer::{ProcessRun, fixtures};

use crate::{AppOutpost, Peer};

pub(super) use inputs::entered;
use rig::run;

/// The process of the child that Core's shell launches for `peer`: 1000 for the
/// listener's and the pool's, and more by its program's for an outpost with one.
fn child_of(peer: impl Into<Peer>) -> Pid {
    let program = match peer.into() {
        Peer::Outpost(run) => run.pid.get(),
        Peer::Listener | Peer::UnassignedOutpost => 0,
    };
    Pid::known(1000 + program).expect("a process")
}

/// The integrity level Core's shell reads of every program.
const INTEGRITY: u32 = 0x2000;

/// Core's own process, whose outpost runs from its start.
pub(crate) const OWN: ProcessRun = run(7);

/// Core's shell watches Core's own process, the one program Core knows
/// from its start.
const WATCHES_OWN: &str = "watch 7 created 1";

/// The application the tests read, and another, each by its outpost.
const APP: AppOutpost = AppOutpost::of(fixtures::RUN);
const OTHER: AppOutpost = AppOutpost::of(run(50));

/// A program that Windows gave [`APP`]'s process number once it exited.
const NEXT_APP: AppOutpost = AppOutpost::of(ProcessRun {
    created: 2,
    ..fixtures::RUN
});
