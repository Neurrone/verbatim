//! The focused terminal's life and its reading in Core
//! (`books/dev/src/reference/crates/verbatim-core.md`, "Terminals"): the
//! focused terminal is one value ([`FocusedTerminal`]), its baseline read,
//! waiting for its window after a hang, then modelled with its reading
//! ([`Reading`]).
//!
//! The outpost tells every change signal of the terminal `Follow` names;
//! Core takes each tell at once in its inbox ([`told`]). A modelled
//! terminal with no read out and its flood policy live is read at once,
//! outside the event queue, as Core's own request awaited by its facts
//! (an output read); a change told while a read is out waits for that
//! read's answer and is read after it unless the read covered it; while
//! the policy holds, the release at a group's last line reads it. Every
//! full read's answer is taken by the terminal's model at once, in the
//! order the outpost's worker made the reads, and its speech joins the
//! event queue as a speech entry ([`SpeechEntry`]), spoken at its turn.
//! Core alone keeps "told, not yet read": the outpost keeps no flag
//! (Dickson, 2026-11-16).

use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

use verbatim_model::request::{CancelReason, FollowGroup, Followed, Question, Reply};
use verbatim_model::{Effect, NodeId, Role, TerminalScope, TextFailure, TraceId};

use crate::batch::Answers;
use crate::entries::{Entries, Entry};
use crate::event_queue::{Cx, Outcome, Ran, Reader, Request, RequestWindow};
use crate::keys::entry::Fence;
use crate::now::Now;
use crate::state::SrState;
use crate::terminal::reader::{self, WindowAsk, WindowRead, WindowReply};
use crate::terminal::{Said, SaidItem, TerminalItem};
use crate::terminal_model::{self, Taken};

/// The focused terminal, as the committed focus names it: its node, the
/// window its requests name, and whether that window is a console host's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Terminal {
    /// The terminal's node.
    pub(crate) node: NodeId,
    /// The window its requests name, for the hang check.
    pub(crate) window: RequestWindow,
    /// Whether its window is a console host's.
    pub(crate) console: bool,
}

/// A `Follow` naming the focused terminal, out: its token, and whether it
/// was already sent again once after its due time (Table 1, column C).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FollowOut {
    token: u64,
    resent: bool,
}

/// The focused terminal's life (Table 1). `told` is the newest change time
/// not yet covered, in microseconds on the shared clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum FocusedTerminal {
    /// No terminal is the committed focus.
    #[default]
    None,
    /// Its baseline read, `read` the baseline's token and what it asked
    /// while one is out.
    Baselining {
        terminal: Terminal,
        follow: Option<FollowOut>,
        read: Option<(u64, WindowAsk)>,
        told: Option<u64>,
    },
    /// Its window hung before the baseline answered; it is read again when
    /// the window answers.
    WaitingForWindow {
        terminal: Terminal,
        told: Option<u64>,
    },
    /// Read, its model taken, with its reading.
    Modelled {
        terminal: Terminal,
        follow: Option<FollowOut>,
        reading: Reading,
    },
}

impl FocusedTerminal {
    /// The terminal, when there is one.
    pub(crate) fn terminal(&self) -> Option<Terminal> {
        match self {
            Self::None => None,
            Self::Baselining { terminal, .. }
            | Self::WaitingForWindow { terminal, .. }
            | Self::Modelled { terminal, .. } => Some(*terminal),
        }
    }
}

/// What an output read's speech does (Table 2): spoken; waited for Core's
/// speech queue, the release at a group's last line or not; or silent,
/// speaking only its answers to keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Mark {
    Spoken,
    Waited { release: bool },
    Silent,
}

/// A modelled terminal's reading (Table 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Reading {
    /// Live, nothing told unread.
    Quiet,
    /// Live, a change told while an entry's full read of it is out.
    Behind { told: u64 },
    /// An output read out: its token, its mark, what it asked, and the
    /// newest change told while it is out.
    Out {
        token: u64,
        mark: Mark,
        ask: WindowAsk,
        again: Option<u64>,
    },
    /// Holding for the flood policy, with the newest change told.
    Holding { told: Option<u64> },
    /// Holding, the release read `token` answered and its speech entry not
    /// yet at its turn, with the newest change told: the look at the
    /// backlog waits for that speech.
    Releasing { token: u64, told: Option<u64> },
    /// Its window hung while a read was out; `holding` keeps whether the
    /// policy was holding.
    Stalled { holding: bool },
}

/// What Core keeps of the focused terminal's reading.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TerminalFocus {
    /// The focused terminal's life.
    pub(crate) focused: FocusedTerminal,
    /// Whether an entry's full read of the focused terminal is out (a
    /// caret key's or a review command's).
    entry_read: bool,
}

/// The modelled focused terminal, whose quiet-period timer counts.
pub(crate) fn modelled(state: &SrState) -> Option<NodeId> {
    match state.terminal_focus.focused {
        FocusedTerminal::Modelled { terminal, .. } => Some(terminal.node),
        FocusedTerminal::None
        | FocusedTerminal::Baselining { .. }
        | FocusedTerminal::WaitingForWindow { .. } => None,
    }
}

/// The focused terminal, whatever its life.
pub(crate) fn focused(state: &SrState) -> Option<Terminal> {
    state.terminal_focus.focused.terminal()
}

/// Whether a release read is pending: out, or answered with its speech
/// entry not yet at its turn. The flood policy's look at the backlog
/// waits for it, and it is only ever read here
/// (`books/dev/src/reference/crates/verbatim-core.md`, "Terminals").
pub(crate) fn release_pending(state: &SrState) -> bool {
    matches!(
        state.terminal_focus.focused,
        FocusedTerminal::Modelled {
            reading: Reading::Out {
                mark: Mark::Waited { release: true },
                ..
            } | Reading::Releasing { .. },
            ..
        }
    )
}

/// The speech entry of release read `token` reached its turn: a reading
/// waiting for it holds on; whether it was the release's pending.
fn release_spoken(state: &mut SrState, token: u64) -> bool {
    if let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading: Reading::Releasing { token: out, told },
    } = state.terminal_focus.focused
        && out == token
    {
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal,
            follow,
            reading: Reading::Holding { told },
        };
        return true;
    }
    false
}

/// The focused terminal's reading was replaced other than by its release
/// read's answer, `pending` whether a release read was pending before: a
/// release it dropped ends, and the look at the backlog waiting for it
/// runs, as when the release read finds the terminal gone.
fn release_dropped(state: &mut SrState, pending: bool, now: Now) -> Vec<Effect> {
    if pending && !release_pending(state) {
        return crate::terminal::release_settled(state, now);
    }
    Vec::new()
}

/// A new token, from the facts' one counter.
fn token(state: &mut SrState) -> u64 {
    state.wants.token()
}

/// Wants `request` of the outpost of `window`'s application, naming
/// `window`, awaited under `token` or by nothing.
fn want(state: &mut SrState, token: Option<u64>, window: RequestWindow, request: Question) {
    state
        .wants
        .want(token, (Reader::Outpost(window.process), window), request);
}

/// Wants the full read `ask` names of `terminal`, the reader's window read
/// as a batch, awaited under `token`.
fn want_read(state: &mut SrState, token: u64, terminal: &Terminal, ask: &WindowAsk) {
    let (sent, _) = reader::window_batch(terminal.node, ask);
    want(state, Some(token), terminal.window, sent.question());
}

/// The node a `Follow` naming `terminal` follows.
fn followed(terminal: &Terminal) -> Followed {
    Followed {
        node: terminal.node,
        group: FollowGroup::Terminal {
            console: terminal.console,
        },
        extra: None,
    }
}

/// Wants the `Follow` of `node`, or of nothing, of the outpost of
/// `window`'s application, awaited under `token` or by nothing.
fn want_followed(
    state: &mut SrState,
    token: Option<u64>,
    window: RequestWindow,
    node: Option<&Followed>,
) {
    state.wants.want(
        token,
        (Reader::Outpost(window.process), window),
        crate::focus::follow::batch(node).question(),
    );
}

/// Wants a `Follow` naming `terminal`, sent once more after its due time
/// when `resent`.
fn want_follow(state: &mut SrState, terminal: &Terminal, resent: bool) -> FollowOut {
    let token = token(state);
    want_followed(
        state,
        Some(token),
        terminal.window,
        Some(&followed(terminal)),
    );
    FollowOut { token, resent }
}

/// The full read of `terminal` Core sends now, at `now`, with the facts
/// of its model: the start it names, the scope the rules owe, the screen's
/// height and whether it takes the colours; a first read with none of
/// them before the terminal is modelled. The model counts it sent, and
/// its owed scope is the read's.
fn full_read(
    state: &mut SrState,
    terminal: &Terminal,
    (starting, output): (bool, bool),
    now: Now,
) -> WindowAsk {
    // A read that names no start and knows the screen's height takes its
    // history block, a screen above the next read's start; with no height
    // known it is a first read, the screen alone.
    let unnamed = |height: u32| {
        NonZeroU32::new(height).map_or(WindowRead::First, |height| WindowRead::HistoryBlock {
            height,
        })
    };
    let Some(model) = terminal_model::model_mut(state, terminal.node) else {
        return WindowAsk {
            read: WindowRead::First,
            colours: false,
            starting,
            output,
        };
    };
    let colours = model.takes_colours(now.ms());
    let scope = model.owed.take().unwrap_or(TerminalScope::Fresh);
    model.sends = model.sends.saturating_add(1);
    let read = match (scope, model.start) {
        // A first read again with its history block names no start.
        (TerminalScope::HistoryBlock { height }, _) => unnamed(height),
        (TerminalScope::Count { start }, _) => WindowRead::From {
            start,
            height: model.height(),
            count: true,
        },
        (TerminalScope::Fresh, Some(start)) => WindowRead::From {
            start,
            height: model.height(),
            count: false,
        },
        (TerminalScope::Fresh, None) => unnamed(model.height()),
    };
    WindowAsk {
        read,
        colours,
        starting,
        output,
    }
}

/// Wants an output read of `terminal` with `mark`, `again` the change told
/// that it carries over, and returns the reading it leaves.
fn want_output(
    state: &mut SrState,
    terminal: &Terminal,
    (mark, again): (Mark, Option<u64>),
    now: Now,
) -> Reading {
    let ask = full_read(state, terminal, (false, true), now);
    let token = token(state);
    want_read(state, token, terminal, &ask);
    Reading::Out {
        token,
        mark,
        ask,
        again,
    }
}

/// Wants the baseline of `terminal`, a full read in `Follow`'s order
/// class, and returns its token with what it asked.
fn want_baseline(state: &mut SrState, terminal: &Terminal, now: Now) -> (u64, WindowAsk) {
    let ask = full_read(state, terminal, (false, false), now);
    let token = token(state);
    want_read(state, token, terminal, &ask);
    (token, ask)
}

/// The committed focus changed (Table 1, columns A and H): `to` is the
/// terminal now committed, if the new focus is one, at `now`. A
/// terminal committed, new or taken again, is baselining: its `Follow` and
/// baseline are wanted, the `Follow` among `follows`, the commit's, which
/// are all wanted in order first; a terminal left is told so. A release
/// read the commit drops ends, its look at the backlog run, unless the
/// commit's speech `cut` speech off, which drops the output waiting.
pub(crate) fn committed(
    state: &mut SrState,
    to: Option<Terminal>,
    follows: Vec<(RequestWindow, Option<Followed>)>,
    (now, cut): (Now, bool),
) -> Vec<Effect> {
    let pending = release_pending(state);
    let from = focused(state);
    if let Some(from) = from
        && to.is_none_or(|to| to.node != from.node)
        && let Some(model) = terminal_model::model_mut(state, from.node)
    {
        model.blurred();
    }
    let Some(terminal) = to else {
        for (window, node) in follows {
            want_followed(state, None, window, node.as_ref());
        }
        state.terminal_focus.focused = FocusedTerminal::None;
        return release_dropped(state, pending && !cut, now);
    };
    let mut follow = None;
    for (window, node) in follows {
        let names_it = node
            .as_ref()
            .is_some_and(|followed| followed.node == terminal.node);
        let token = names_it.then(|| token(state));
        if let Some(token) = token {
            follow = Some(FollowOut {
                token,
                resent: false,
            });
        }
        want_followed(state, token, window, node.as_ref());
    }
    if let Some(model) = terminal_model::model_mut(state, terminal.node) {
        model.focused();
    }
    let read = want_baseline(state, &terminal, now);
    state.terminal_focus.focused = FocusedTerminal::Baselining {
        terminal,
        follow,
        read: Some(read),
        told: None,
    };
    release_dropped(state, pending && !cut, now)
}

/// The terminal a focus of `role` read on `window`, `node`, is, when it is
/// one.
pub(crate) fn terminal_of(
    role: Role,
    node: NodeId,
    window: RequestWindow,
    console: bool,
) -> Option<Terminal> {
    (role == Role::Terminal).then_some(Terminal {
        node,
        window,
        console,
    })
}

/// A change of terminal `node` observed at `at_us`, told at once in the
/// inbox at `now` (Table 1, column D; Table 2, column A); a tell for
/// any other node is dropped.
pub(crate) fn told(state: &mut SrState, node: NodeId, at_us: u64, now: Now) {
    let focused = state.terminal_focus.focused;
    let changed = match focused {
        FocusedTerminal::Baselining {
            terminal,
            follow,
            read,
            ..
        } if terminal.node == node => {
            let read = read.or_else(|| Some(want_baseline(state, &terminal, now)));
            FocusedTerminal::Baselining {
                terminal,
                follow,
                read,
                told: Some(at_us),
            }
        }
        FocusedTerminal::WaitingForWindow { terminal, .. } if terminal.node == node => {
            FocusedTerminal::WaitingForWindow {
                terminal,
                told: Some(at_us),
            }
        }
        FocusedTerminal::Modelled {
            terminal,
            follow,
            reading,
        } if terminal.node == node => FocusedTerminal::Modelled {
            terminal,
            follow,
            reading: reading_told(state, &terminal, reading, (at_us, now)),
        },
        FocusedTerminal::None
        | FocusedTerminal::Baselining { .. }
        | FocusedTerminal::WaitingForWindow { .. }
        | FocusedTerminal::Modelled { .. } => return,
    };
    state.terminal_focus.focused = changed;
}

/// Table 2, column A: a change told at `at_us`.
fn reading_told(
    state: &mut SrState,
    terminal: &Terminal,
    reading: Reading,
    (at_us, now): (u64, Now),
) -> Reading {
    match reading {
        Reading::Quiet => {
            let covered = terminal_model::model_of(state, terminal.node)
                .is_some_and(|model| at_us < model.started_us);
            if covered {
                Reading::Quiet
            } else if state.terminal_focus.entry_read {
                Reading::Behind { told: at_us }
            } else {
                want_output(state, terminal, (Mark::Spoken, None), now)
            }
        }
        Reading::Behind { told } => Reading::Behind {
            told: told.max(at_us),
        },
        Reading::Out {
            token,
            mark,
            ask,
            again,
        } => Reading::Out {
            token,
            mark,
            ask,
            again: Some(again.map_or(at_us, |again| again.max(at_us))),
        },
        Reading::Holding { told } => Reading::Holding {
            told: Some(told.map_or(at_us, |told| told.max(at_us))),
        },
        Reading::Releasing { token, told } => Reading::Releasing {
            token,
            told: Some(told.map_or(at_us, |told| told.max(at_us))),
        },
        Reading::Stalled { holding } => Reading::Stalled { holding },
    }
}

/// `told` unless the read begun at `started_us` covered it.
fn uncovered(told: Option<u64>, started_us: u64) -> Option<u64> {
    told.filter(|told| *told >= started_us)
}

/// After a read is taken, with nothing out: the reading the scope the
/// rules owe, or the colours owed, asks (Table 2, column L).
fn owed_read(state: &mut SrState, terminal: &Terminal, reading: Reading, now: Now) -> Reading {
    if reading != Reading::Quiet {
        return reading;
    }
    let owed = terminal_model::model_of(state, terminal.node)
        .is_some_and(|model| model.owed.is_some() || model.colours_owed());
    if owed {
        want_output(state, terminal, (Mark::Spoken, None), now)
    } else {
        reading
    }
}

/// A key Core took in for the focused terminal: its colours may be owed
/// now (Table 2, column L).
pub(crate) fn key_taken(state: &mut SrState, now: Now) {
    if let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading,
    } = state.terminal_focus.focused
    {
        let reading = owed_read(state, &terminal, reading, now);
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal,
            follow,
            reading,
        };
    }
}

/// A speech entry: a full read's speech, joining the event queue to be
/// spoken at its turn (Table 3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SpeechEntry {
    /// The terminal read.
    pub(crate) node: NodeId,
    /// Its model's generation when the read was taken.
    generation: u64,
    /// What the rules said, in order.
    items: Vec<TerminalItem>,
    /// When the read began, in milliseconds on the shared clock.
    started_ms: u64,
    /// Whether it speaks only its answers to keys.
    silent: bool,
    /// What it is the speech of.
    of: Of,
    /// The read's speech key.
    key: terminal_model::SpeechKey,
    /// The trace it is spoken under without one.
    trace: TraceId,
    /// Its speech fence, set when it joins the queue.
    pub(crate) fence: Fence,
}

/// What a speech entry is the speech of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Of {
    /// A baseline's or an entry's full read.
    Read,
    /// The output read asked under `token`.
    Output { token: u64 },
}

/// The speech entry of `taken`, a read of `node` begun at `started_ms`
/// with `mark`, `of` what it is the speech of, under `trace`: `None` when
/// it says nothing and is no release, whose turn the look at the backlog
/// waits for.
fn speech_entry(
    node: NodeId,
    taken: Taken,
    (started_ms, mark, of): (u64, Mark, Of),
    trace: TraceId,
) -> Option<SpeechEntry> {
    if taken.speech.is_none() && mark != (Mark::Waited { release: true }) {
        return None;
    }
    let speech = taken.speech.unwrap_or_default();
    Some(SpeechEntry {
        node,
        generation: taken.generation,
        items: speech
            .items
            .into_iter()
            .map(|item| match item {
                SaidItem::Item(item) => item,
                SaidItem::Line(text) => TerminalItem::Output(text.to_string()),
            })
            .collect(),
        started_ms,
        silent: mark == Mark::Silent,
        of,
        key: taken.key,
        trace,
        fence: Fence::default(),
    })
}

/// A speech entry at its turn (Table 3, column A or B): while its
/// terminal is still the focused terminal and its model the same, the
/// answers to keys are spoken and the output goes through the flood
/// policy, unless silent or read before the last cut; otherwise it ends
/// silent.
pub(crate) fn speak(state: &mut SrState, entry: SpeechEntry, now: Now) -> Vec<Effect> {
    let release = |state: &mut SrState| match entry.of {
        Of::Output { token } if release_spoken(state, token) => {
            crate::terminal::release_settled(state, now)
        }
        Of::Read | Of::Output { .. } => Vec::new(),
    };
    let current = modelled(state) == Some(entry.node)
        && terminal_model::model_of(state, entry.node)
            .is_some_and(|model| model.generation == entry.generation);
    if !current {
        return release(state);
    }
    let said = Said {
        items: entry.items.into_iter().map(SaidItem::Item).collect(),
    };
    let mut effects = crate::terminal::read_spoken(
        state,
        (
            entry.key.trace.unwrap_or(entry.trace),
            stamp_of(entry.fence, entry.key).key(),
        ),
        entry.started_ms,
        (said, entry.silent),
        now,
    );
    effects.extend(release(state));
    terminal_model::under(entry.key.trace, effects)
}

/// The fence a read's speech carries, said at the turn of an entry whose
/// fence is `turn`: the newer of it and the newest key the read was given,
/// so that no cut by a key the read was given fences it off (rule 18).
fn stamp_of(turn: Fence, key: terminal_model::SpeechKey) -> Fence {
    key.after.map_or(turn, |after| turn.max(Fence::of(after)))
}

/// Emits what `entry`'s speech said at the turn of an entry whose fence is
/// `turn`, every utterance stamped as [`stamp_of`] says: its answers to
/// keys, the lines the flood policy hands on, and those a release hands on.
fn emit_speech(cx: &mut Cx<Entries>, turn: Fence, entry: SpeechEntry) {
    let fence = stamp_of(turn, entry.key);
    let now = cx.now();
    let effects = speak(&mut cx.facts_mut(), entry, now);
    for mut effect in effects {
        crate::keys::entry::stamp(fence, &mut effect);
        cx.emit_stamped(effect);
    }
}

/// A speech entry's function at its turn, which asks nothing.
pub(crate) fn speech_turn(cx: &mut Cx<Entries>, entry: SpeechEntry) {
    emit_speech(cx, entry.fence, entry);
}

/// A read of `terminal` Core took, `reply`, as the control plane's event
/// stream carries it, as the outpost reported each read it sent before
/// Core asked its reads itself.
pub(crate) fn observed(terminal: &Terminal, reply: &WindowReply, trace: TraceId) -> Effect {
    verbatim_model::Observed::effect(
        trace,
        (terminal.window.process, verbatim_model::Backend::Uia),
        None,
        verbatim_model::NormalizedEvent::TerminalSnapshot {
            node_id: terminal.node,
            snapshot: Box::new(reply.snapshot.clone()),
        },
    )
}

/// The full read `ask` named of terminal `node`, as its answer `reply`, run
/// at `ran`, gives it: `None` for an answer that is not the batch's.
fn read_of(
    node: NodeId,
    ask: &WindowAsk,
    (reply, ran): (Reply, Ran),
) -> Option<Result<WindowReply, TextFailure>> {
    // A terminal's read is always its outpost's worker's: Core's plain
    // reader answers none, so a result with no run does not decode.
    let Ran::Worker(ran) = ran else {
        return None;
    };
    let (sent, steps) = reader::window_batch(node, ask);
    let answers = Answers::parse(&sent, reply)?;
    Some(reader::window_of(
        &answers,
        &steps,
        ask,
        (ran.began_us, ran.ended_us),
    ))
}

/// The outcome of a full read of `terminal` that `ask` named, its result
/// decoded: the read; "not there" for a read that found the terminal gone,
/// its node or the start named, as its reader answers a request whose
/// object is gone; and `None` for a read that brought nothing else, or an
/// answer that is not the batch's.
fn decoded(
    terminal: &Terminal,
    ask: &WindowAsk,
    outcome: Outcome<(Reply, Ran)>,
) -> Outcome<Option<WindowReply>> {
    match outcome.split() {
        Ok(answer) => match read_of(terminal.node, ask, answer) {
            Some(Ok(reply)) => Outcome::Result(Some(reply)),
            Some(Err(TextFailure::Gone)) => Outcome::NotThere,
            Some(Err(TextFailure::NoText | TextFailure::Unanswered)) | None => {
                Outcome::Result(None)
            }
        },
        Err(other) => other,
    }
}

/// A request Core's terminal reading asked under `token` ended with
/// `outcome`, a result with when its reader's worker ran it, at `now`:
/// the `Follow`, the baseline or the output read it is (Tables 1 and 2);
/// one the focused terminal no longer awaits is dropped. The speech
/// entries returned join the back; what the flood policy says goes into
/// `said`. `pressing` while the queue's front is a review press, which none
/// of these reads answers, its own being entry reads: a read that follows
/// the caret then leaves the review cursor to that press
/// ([`terminal_model::take`]).
pub(crate) fn answered(
    state: &mut SrState,
    token: u64,
    outcome: Outcome<(Reply, Ran)>,
    (now, trace, pressing): (Now, TraceId, bool),
    said: &mut Vec<Effect>,
) -> Vec<Entry> {
    let focused = state.terminal_focus.focused;
    let (terminal, follow) = match focused {
        FocusedTerminal::Baselining {
            terminal, follow, ..
        }
        | FocusedTerminal::Modelled {
            terminal, follow, ..
        } => (terminal, follow),
        FocusedTerminal::None | FocusedTerminal::WaitingForWindow { .. } => return Vec::new(),
    };
    if follow.is_some_and(|follow| follow.token == token) {
        let outcome = outcome.map(|(reply, _)| reply);
        said.extend(follow_ended(state, &terminal, follow, &outcome, now));
        return Vec::new();
    }
    let ask = match focused {
        FocusedTerminal::Baselining {
            read: Some((read, ask)),
            ..
        } if read == token => ask,
        FocusedTerminal::Modelled {
            reading: Reading::Out {
                token: out, ask, ..
            },
            ..
        } if out == token => ask,
        FocusedTerminal::None
        | FocusedTerminal::Baselining { .. }
        | FocusedTerminal::WaitingForWindow { .. }
        | FocusedTerminal::Modelled { .. } => return Vec::new(),
    };
    let outcome = decoded(&terminal, &ask, outcome);
    if let Outcome::Result(Some(reply)) = &outcome {
        said.push(observed(&terminal, reply, trace));
    }
    match focused {
        FocusedTerminal::Baselining { told, .. } => baseline_ended(
            state,
            (&terminal, &ask.read),
            (follow, told),
            outcome,
            (now, trace, pressing),
        ),
        FocusedTerminal::Modelled {
            reading: Reading::Out { mark, again, .. },
            ..
        } => output_ended(
            state,
            (&terminal, follow),
            (token, mark, &ask.read, again),
            outcome,
            (now, trace, pressing),
            said,
        ),
        FocusedTerminal::None
        | FocusedTerminal::WaitingForWindow { .. }
        | FocusedTerminal::Modelled { .. } => Vec::new(),
    }
}

/// The focused terminal's `Follow` ended (Table 1, columns B, C and K).
fn follow_ended(
    state: &mut SrState,
    terminal: &Terminal,
    follow: Option<FollowOut>,
    outcome: &Outcome<Reply>,
    now: Now,
) -> Vec<Effect> {
    let pending = release_pending(state);
    let focused = state.terminal_focus.focused;
    let resent = follow.is_some_and(|follow| follow.resent);
    // The terminal's node gone is not there, as the whole `Follow` would
    // be: it ends Core's model of the terminal.
    let gone = match outcome {
        Outcome::Result(reply) => {
            crate::focus::follow::not_there(Some(&followed(terminal)), reply.clone())
                .unwrap_or(false)
        }
        Outcome::Refused(_)
        | Outcome::NotThere
        | Outcome::NotResponding
        | Outcome::ReaderEnded
        | Outcome::NoLongerAwaited(_) => false,
    };
    let next = match outcome {
        Outcome::Refused(_) | Outcome::NotThere => FocusedTerminal::None,
        Outcome::Result(_) if gone => FocusedTerminal::None,
        Outcome::NoLongerAwaited(CancelReason::DueTime) if !resent => {
            let follow = Some(want_follow(state, terminal, true));
            match focused {
                FocusedTerminal::Baselining { read, told, .. } => {
                    let read = read.or_else(|| Some(want_baseline(state, terminal, now)));
                    FocusedTerminal::Baselining {
                        terminal: *terminal,
                        follow,
                        read,
                        told,
                    }
                }
                FocusedTerminal::Modelled { reading, .. } => FocusedTerminal::Modelled {
                    terminal: *terminal,
                    follow,
                    reading,
                },
                other @ (FocusedTerminal::None | FocusedTerminal::WaitingForWindow { .. }) => other,
            }
        }
        Outcome::NotResponding | Outcome::NoLongerAwaited(CancelReason::Hung) => match focused {
            FocusedTerminal::Baselining { told, .. } => FocusedTerminal::WaitingForWindow {
                terminal: *terminal,
                told,
            },
            other @ (FocusedTerminal::None
            | FocusedTerminal::WaitingForWindow { .. }
            | FocusedTerminal::Modelled { .. }) => without_follow(other),
        },
        Outcome::Result(_) | Outcome::ReaderEnded | Outcome::NoLongerAwaited(_) => {
            without_follow(focused)
        }
    };
    state.terminal_focus.focused = next;
    release_dropped(state, pending, now)
}

/// `focused` with no `Follow` out.
fn without_follow(focused: FocusedTerminal) -> FocusedTerminal {
    match focused {
        FocusedTerminal::Baselining {
            terminal,
            read,
            told,
            ..
        } => FocusedTerminal::Baselining {
            terminal,
            follow: None,
            read,
            told,
        },
        FocusedTerminal::Modelled {
            terminal, reading, ..
        } => FocusedTerminal::Modelled {
            terminal,
            follow: None,
            reading,
        },
        other @ (FocusedTerminal::None | FocusedTerminal::WaitingForWindow { .. }) => other,
    }
}

/// The baseline, asked as `asked`, ended (Table 1, columns E, F and K).
fn baseline_ended(
    state: &mut SrState,
    (terminal, asked): (&Terminal, &WindowRead),
    (follow, told): (Option<FollowOut>, Option<u64>),
    outcome: Outcome<Option<WindowReply>>,
    (now, trace, pressing): (Now, TraceId, bool),
) -> Vec<Entry> {
    let reply = match outcome {
        Outcome::Result(reply) => reply,
        Outcome::NotThere => {
            state.terminal_focus.focused = FocusedTerminal::None;
            return Vec::new();
        }
        Outcome::NotResponding | Outcome::NoLongerAwaited(CancelReason::Hung) => {
            state.terminal_focus.focused = FocusedTerminal::WaitingForWindow {
                terminal: *terminal,
                told,
            };
            return Vec::new();
        }
        Outcome::ReaderEnded => return Vec::new(),
        Outcome::Refused(_) | Outcome::NoLongerAwaited(_) => None,
    };
    let Some(reply) = reply else {
        state.terminal_focus.focused = FocusedTerminal::Baselining {
            terminal: *terminal,
            follow,
            read: None,
            told,
        };
        return Vec::new();
    };
    modelled_by(
        state,
        terminal,
        (follow, told),
        (asked, &reply),
        (now, trace, pressing),
    )
    .into_iter()
    .map(|entry| Entry::TerminalSpeech(Box::new(entry)))
    .collect()
}

/// `reply`, the answer to the read asked as `asked`, taken as the
/// terminal's baseline: the terminal is modelled, and read again at once
/// if a change was told after the read began, or the rules owe a read
/// (Table 1, column E).
fn modelled_by(
    state: &mut SrState,
    terminal: &Terminal,
    (follow, told): (Option<FollowOut>, Option<u64>),
    (asked, reply): (&WindowRead, &WindowReply),
    (now, trace, pressing): (Now, TraceId, bool),
) -> Option<SpeechEntry> {
    let taken = terminal_model::take(state, terminal.node, (asked, reply), (false, pressing));
    let entry = speech_entry(
        terminal.node,
        taken,
        (reply.snapshot.started_ms, Mark::Spoken, Of::Read),
        trace,
    );
    let reading = match uncovered(told, reply.started_us) {
        Some(_) => want_output(state, terminal, (Mark::Spoken, None), now),
        None => owed_read(state, terminal, Reading::Quiet, now),
    };
    state.terminal_focus.focused = FocusedTerminal::Modelled {
        terminal: *terminal,
        follow,
        reading,
    };
    entry
}

/// An output read ended (Table 2, columns B to E).
fn output_ended(
    state: &mut SrState,
    (terminal, follow): (&Terminal, Option<FollowOut>),
    (read, mark, asked, again): (u64, Mark, &WindowRead, Option<u64>),
    outcome: Outcome<Option<WindowReply>>,
    (now, trace, pressing): (Now, TraceId, bool),
    said: &mut Vec<Effect>,
) -> Vec<Entry> {
    let release = mark == (Mark::Waited { release: true });
    let set = |state: &mut SrState, reading: Reading| {
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal: *terminal,
            follow,
            reading,
        };
    };
    let reply = match outcome {
        Outcome::Result(reply) => reply,
        Outcome::NotThere => {
            state.terminal_focus.focused = FocusedTerminal::None;
            state.drop_models(|model| model.node == terminal.node);
            if release {
                said.extend(crate::terminal::release_settled(state, now));
            }
            return Vec::new();
        }
        Outcome::NoLongerAwaited(CancelReason::DueTime) => {
            // One read sent again with the same mark (column D).
            let reading = want_output(state, terminal, (mark, again), now);
            set(state, reading);
            return Vec::new();
        }
        Outcome::NotResponding | Outcome::NoLongerAwaited(CancelReason::Hung) => {
            set(state, Reading::Stalled { holding: release });
            if release {
                said.extend(crate::terminal::release_settled(state, now));
            }
            return Vec::new();
        }
        Outcome::ReaderEnded => return Vec::new(),
        Outcome::Refused(_) | Outcome::NoLongerAwaited(_) => None,
    };
    let Some(reply) = reply else {
        // Refused or failed (column C): the change told stays unread
        // until the next one; one more read only for a change told while
        // it was out.
        if release {
            set(state, Reading::Holding { told: again });
            said.extend(crate::terminal::release_settled(state, now));
        } else {
            let reading = match again {
                Some(_) => want_output(state, terminal, (Mark::Spoken, None), now),
                None => Reading::Quiet,
            };
            set(state, reading);
        }
        return Vec::new();
    };
    let waited = matches!(mark, Mark::Waited { .. });
    let taken = terminal_model::take(state, terminal.node, (asked, &reply), (waited, pressing));
    output_taken(
        state,
        (terminal, follow),
        (read, mark, again),
        (taken, (reply.snapshot.started_ms, reply.started_us)),
        (now, trace),
    )
}

/// An output read `taken`, begun at `began` (milliseconds, and
/// microseconds): its speech entry joins, and the reading goes on by
/// Table 2, column B.
fn output_taken(
    state: &mut SrState,
    (terminal, follow): (&Terminal, Option<FollowOut>),
    (read, mark, again): (u64, Mark, Option<u64>),
    (taken, began): (Taken, (u64, u64)),
    (now, trace): (Now, TraceId),
) -> Vec<Entry> {
    let release = mark == (Mark::Waited { release: true });
    let set = |state: &mut SrState, reading: Reading| {
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal: *terminal,
            follow,
            reading,
        };
    };
    let entry = speech_entry(
        terminal.node,
        taken,
        (began.0, mark, Of::Output { token: read }),
        trace,
    );
    let owed_scope =
        terminal_model::model_of(state, terminal.node).is_some_and(|model| model.owed.is_some());
    let again = uncovered(again, began.1);
    let reading = if owed_scope {
        want_output(state, terminal, (mark, again), now)
    } else if release {
        // The backlog look runs at the speech entry's turn.
        Reading::Releasing {
            token: read,
            told: again,
        }
    } else if crate::terminal::lines_hold(state) {
        Reading::Holding { told: again }
    } else if again.is_some() {
        want_output(state, terminal, (Mark::Spoken, None), now)
    } else {
        owed_read(state, terminal, Reading::Quiet, now)
    };
    set(state, reading);
    entry
        .map(|entry| Entry::TerminalSpeech(Box::new(entry)))
        .into_iter()
        .collect()
}

/// The lines waiting or handed to speech reached "Lines spoken in full"
/// (Table 2, column G): a live terminal holds.
pub(crate) fn lines_full(state: &mut SrState) {
    if let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading,
    } = state.terminal_focus.focused
    {
        let reading = match reading {
            Reading::Quiet => Reading::Holding { told: None },
            Reading::Behind { told } => Reading::Holding { told: Some(told) },
            other @ (Reading::Out { .. }
            | Reading::Holding { .. }
            | Reading::Releasing { .. }
            | Reading::Stalled { .. }) => other,
        };
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal,
            follow,
            reading,
        };
    }
}

/// A group's last line was handed to speech (Table 2, column H): a
/// holding terminal with a change told is read, the release.
pub(crate) fn group_last_line(state: &mut SrState, now: Now) {
    if let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading: Reading::Holding { told: Some(_) },
    } = state.terminal_focus.focused
    {
        let reading = want_output(
            state,
            &terminal,
            (Mark::Waited { release: true }, None),
            now,
        );
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal,
            follow,
            reading,
        };
    }
}

/// The backlog was looked at (Table 2, column I), `nothing_waits` when no
/// line waits after it: a holding terminal goes live, a change told read
/// at once as a waited read.
pub(crate) fn looked(state: &mut SrState, nothing_waits: bool, now: Now) {
    if !nothing_waits {
        return;
    }
    if let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading: Reading::Holding { told },
    } = state.terminal_focus.focused
    {
        let reading = match told {
            Some(_) => want_output(
                state,
                &terminal,
                (Mark::Waited { release: false }, None),
                now,
            ),
            None => owed_read(state, &terminal, Reading::Quiet, now),
        };
        state.terminal_focus.focused = FocusedTerminal::Modelled {
            terminal,
            follow,
            reading,
        };
    }
}

/// A cut (Table 2, column J): changes held unread are read at once by a
/// silent read, and the policy goes live; a release read out becomes
/// silent.
pub(crate) fn cut(state: &mut SrState, now: Now) {
    let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading,
    } = state.terminal_focus.focused
    else {
        return;
    };
    let reading = match reading {
        Reading::Out {
            token,
            mark: Mark::Waited { release: true },
            ask,
            again,
        } => Reading::Out {
            token,
            mark: Mark::Silent,
            ask,
            again,
        },
        Reading::Holding { told: Some(_) } | Reading::Releasing { told: Some(_), .. } => {
            want_output(state, &terminal, (Mark::Silent, None), now)
        }
        Reading::Holding { told: None } | Reading::Releasing { told: None, .. } => Reading::Quiet,
        Reading::Stalled { .. } => Reading::Stalled { holding: false },
        other @ (Reading::Quiet | Reading::Behind { .. } | Reading::Out { .. }) => other,
    };
    state.terminal_focus.focused = FocusedTerminal::Modelled {
        terminal,
        follow,
        reading,
    };
}

/// A window in the recovery set, `window`, answers again at `now`
/// (Table 1, column J; Table 2, column K): the focused terminal in it is
/// followed and read again.
pub(crate) fn recovered(state: &mut SrState, window: &RequestWindow, now: Now) {
    let focused = state.terminal_focus.focused;
    let Some(terminal) = focused
        .terminal()
        .filter(|terminal| terminal.window.handle == window.handle)
    else {
        return;
    };
    let follow = Some(want_follow(state, &terminal, false));
    let next = match focused {
        FocusedTerminal::None => return,
        FocusedTerminal::Baselining { read, told, .. } => FocusedTerminal::Baselining {
            terminal,
            follow,
            read: read.or_else(|| Some(want_baseline(state, &terminal, now))),
            told,
        },
        FocusedTerminal::WaitingForWindow { told, .. } => {
            let read = Some(want_baseline(state, &terminal, now));
            FocusedTerminal::Baselining {
                terminal,
                follow,
                read,
                told,
            }
        }
        FocusedTerminal::Modelled { reading, .. } => {
            let reading = match reading {
                // An output read is sent only when no full read of the
                // terminal is out, an entry's included ("Core's inbox: the
                // change tell"): behind an entry's read, the change waits.
                Reading::Quiet | Reading::Stalled { holding: false }
                    if state.terminal_focus.entry_read =>
                {
                    Reading::Behind { told: now.us() }
                }
                Reading::Quiet | Reading::Stalled { holding: false } => {
                    want_output(state, &terminal, (Mark::Spoken, None), now)
                }
                Reading::Behind { .. } => Reading::Behind { told: now.us() },
                Reading::Out {
                    token, mark, ask, ..
                } => Reading::Out {
                    token,
                    mark,
                    ask,
                    again: Some(now.us()),
                },
                Reading::Holding { .. } | Reading::Stalled { holding: true } => Reading::Holding {
                    told: Some(now.us()),
                },
                Reading::Releasing { token, .. } => Reading::Releasing {
                    token,
                    told: Some(now.us()),
                },
            };
            FocusedTerminal::Modelled {
                terminal,
                follow,
                reading,
            }
        }
    };
    state.terminal_focus.focused = next;
}

/// The outpost generation that holds the focused terminal's node ended
/// (Table 1, column I): its state goes, with every model of its terminals.
pub(crate) fn outpost_ended(
    state: &mut SrState,
    outpost: verbatim_model::OutpostId,
    now: Now,
) -> Vec<Effect> {
    let pending = release_pending(state);
    if focused(state).is_some_and(|terminal| terminal.node.outpost() == Some(outpost)) {
        state.terminal_focus.focused = FocusedTerminal::None;
        state.terminal_focus.entry_read = false;
    }
    terminal_model::outpost_ended(state, outpost);
    release_dropped(state, pending, now)
}

/// A full read of the focused terminal an entry asks inside the queue: a
/// caret key's starting or final read, or a review command's fresh read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntryRead {
    /// The terminal.
    pub(crate) terminal: Terminal,
    /// What it asks.
    pub(crate) ask: WindowAsk,
}

impl Request for EntryRead {
    type Reply = Result<Box<WindowReply>, TextFailure>;

    fn reader(&self) -> Reader {
        Reader::Outpost(self.terminal.window.process)
    }

    fn window(&self) -> RequestWindow {
        self.terminal.window
    }

    fn wire(&self) -> verbatim_model::request::Question {
        reader::window_batch(self.terminal.node, &self.ask)
            .0
            .question()
    }

    fn decode(&self, reply: Reply, ran: Ran) -> Option<Self::Reply> {
        read_of(self.terminal.node, &self.ask, (reply, ran)).map(|read| read.map(Box::new))
    }
}

/// The full read of terminal `node` an entry asks now, at `now`,
/// `starting` for a caret key's starting read: `None` when `node` is not
/// the focused terminal, baselining or modelled.
pub(crate) fn entry_read(
    state: &mut SrState,
    node: NodeId,
    starting: bool,
    now: Now,
) -> Option<EntryRead> {
    let terminal = match state.terminal_focus.focused {
        FocusedTerminal::Baselining { terminal, .. }
        | FocusedTerminal::Modelled { terminal, .. }
            if terminal.node == node =>
        {
            terminal
        }
        FocusedTerminal::None
        | FocusedTerminal::Baselining { .. }
        | FocusedTerminal::WaitingForWindow { .. }
        | FocusedTerminal::Modelled { .. } => return None,
    };
    let ask = full_read(state, &terminal, (starting, false), now);
    state.terminal_focus.entry_read = true;
    Some(EntryRead { terminal, ask })
}

/// An entry's full read `asked` ended with `outcome` at `now` (Table 1,
/// column G; Table 2, column F): a result is taken by the model and its
/// speech returned, for the entry to speak after the terminal's speech
/// entries waiting ahead of it; a read ended otherwise reads a change told
/// meanwhile at once, since nothing else will.
pub(crate) fn entry_read_ended(
    state: &mut SrState,
    asked: &EntryRead,
    outcome: Option<&WindowReply>,
    (now, trace): (Now, TraceId),
) -> Option<SpeechEntry> {
    state.terminal_focus.entry_read = false;
    let node = asked.terminal.node;
    let Some(reply) = outcome else {
        if let FocusedTerminal::Modelled {
            terminal,
            follow,
            reading: Reading::Behind { .. },
        } = state.terminal_focus.focused
            && terminal.node == node
        {
            let reading = want_output(state, &terminal, (Mark::Spoken, None), now);
            state.terminal_focus.focused = FocusedTerminal::Modelled {
                terminal,
                follow,
                reading,
            };
        }
        return None;
    };
    let read = &asked.ask.read;
    match state.terminal_focus.focused {
        FocusedTerminal::Baselining {
            terminal,
            follow,
            read: None,
            told,
        } if terminal.node == node => modelled_by(
            state,
            &terminal,
            (follow, told),
            (read, reply),
            (now, trace, false),
        ),
        FocusedTerminal::Baselining { terminal, .. } if terminal.node == node => {
            // The baseline answers first, in the worker's order; a read
            // answered before it is taken all the same.
            let taken = terminal_model::take(state, node, (read, reply), (false, false));
            speech_entry(
                node,
                taken,
                (reply.snapshot.started_ms, Mark::Spoken, Of::Read),
                trace,
            )
        }
        FocusedTerminal::WaitingForWindow { terminal, told } if terminal.node == node => {
            // The window answered before its half-second check found it:
            // the read is the baseline, and `Follow` is sent again at once,
            // since the hung one may not have registered.
            let follow = Some(want_follow(state, &terminal, false));
            modelled_by(
                state,
                &terminal,
                (follow, told),
                (read, reply),
                (now, trace, false),
            )
        }
        FocusedTerminal::Modelled {
            terminal,
            follow,
            reading,
        } if terminal.node == node => {
            let taken = terminal_model::take(state, node, (read, reply), (false, false));
            let entry = speech_entry(
                node,
                taken,
                (reply.snapshot.started_ms, Mark::Spoken, Of::Read),
                trace,
            );
            let started_us = reply.started_us;
            let reading = match reading {
                Reading::Behind { told } => match uncovered(Some(told), started_us) {
                    Some(_) => want_output(state, &terminal, (Mark::Spoken, None), now),
                    None => owed_read(state, &terminal, Reading::Quiet, now),
                },
                Reading::Out {
                    token,
                    mark,
                    ask,
                    again,
                } => Reading::Out {
                    token,
                    mark,
                    ask,
                    again: uncovered(again, started_us),
                },
                Reading::Holding { told } => Reading::Holding {
                    told: uncovered(told, started_us),
                },
                Reading::Releasing { token, told } => Reading::Releasing {
                    token,
                    told: uncovered(told, started_us),
                },
                Reading::Quiet => owed_read(state, &terminal, Reading::Quiet, now),
                Reading::Stalled { holding } => Reading::Stalled { holding },
            };
            state.terminal_focus.focused = FocusedTerminal::Modelled {
                terminal,
                follow,
                reading,
            };
            entry
        }
        FocusedTerminal::None
        | FocusedTerminal::Baselining { .. }
        | FocusedTerminal::WaitingForWindow { .. }
        | FocusedTerminal::Modelled { .. } => None,
    }
}

/// Speaks, for an entry whose read of the focused terminal answered, the
/// terminal's speech entries waiting ahead of the first focus-kind entry,
/// in order, then `own`, the read's own speech (Table 3, column F).
pub(crate) fn speak_read(cx: &mut Cx<Entries>, own: Option<SpeechEntry>) {
    let node = own.as_ref().map(|entry| entry.node);
    let waiting = cx.take_waiting_before(|entry| {
        matches!(entry, Entry::TerminalSpeech(speech) if node.is_none_or(|node| speech.node == node))
    });
    let entries = waiting
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::TerminalSpeech(speech) => Some(*speech),
            Entry::UiaFocus(_)
            | Entry::Candidate(_)
            | Entry::Run(_)
            | Entry::Menu(_)
            | Entry::MenuCheck(_)
            | Entry::CurrentFocus(_)
            | Entry::MsaaChange(_)
            | Entry::UiaChange(_)
            | Entry::Progress(_)
            | Entry::Caret(_)
            | Entry::ForegroundMarker { .. }
            | Entry::Press(_)
            | Entry::Mark(..)
            | Entry::SayAllRead(..)
            | Entry::Announcement(_) => None,
        })
        .chain(own);
    let turn = cx.front().map(|front| front.fence()).unwrap_or_default();
    for entry in entries {
        emit_speech(cx, turn, entry);
    }
}

/// Makes `node` the modelled focused terminal, its window `window`, with
/// its model, for the flood policy's tests, which give it what its reads
/// say ([`answered_with`]).
#[cfg(test)]
pub(crate) fn modelled_for_tests(state: &mut SrState, node: NodeId, window: RequestWindow) {
    if terminal_model::model_of(state, node).is_none() {
        state
            .terminals
            .add(node, verbatim_text::terminal_reading::Settings::default());
    }
    state.terminal_focus.focused = FocusedTerminal::Modelled {
        terminal: Terminal {
            node,
            window,
            console: false,
        },
        follow: None,
        reading: Reading::Quiet,
    };
}

/// Makes `node` the focused terminal, its window `window`, baselining with
/// no read out, as a commit or a silent re-take leaves it, with its model.
#[cfg(test)]
pub(crate) fn baselining_for_tests(state: &mut SrState, node: NodeId, window: RequestWindow) {
    if terminal_model::model_of(state, node).is_none() {
        state
            .terminals
            .add(node, verbatim_text::terminal_reading::Settings::default());
    }
    state.terminal_focus.focused = FocusedTerminal::Baselining {
        terminal: Terminal {
            node,
            window,
            console: false,
        },
        follow: None,
        read: None,
        told: None,
    };
}

/// The output read asked under `token` answered with a read that said
/// `speech`, begun at `started_us`, as the model takes it, for the flood
/// policy's tests: the reading goes on as for a read the model took, and
/// the read's speech entry is returned; `None` for a token not out.
#[cfg(test)]
pub(crate) fn answered_with(
    state: &mut SrState,
    token: u64,
    speech: Said,
    (started_us, now): (u64, Now),
) -> Option<SpeechEntry> {
    let FocusedTerminal::Modelled {
        terminal,
        follow,
        reading:
            Reading::Out {
                token: out,
                mark,
                again,
                ..
            },
    } = state.terminal_focus.focused
    else {
        return None;
    };
    if out != token {
        return None;
    }
    let generation = terminal_model::model_of(state, terminal.node)?.generation;
    let read = Taken {
        speech: Some(speech),
        key: terminal_model::SpeechKey::default(),
        generation,
    };
    output_taken(
        state,
        (&terminal, follow),
        (token, mark, again),
        (read, (started_us / 1_000, started_us)),
        (now, TraceId::from_raw(5)),
    )
    .into_iter()
    .find_map(|entry| match entry {
        Entry::TerminalSpeech(entry) => Some(*entry),
        Entry::UiaFocus(_)
        | Entry::Candidate(_)
        | Entry::Run(_)
        | Entry::Menu(_)
        | Entry::MenuCheck(_)
        | Entry::CurrentFocus(_)
        | Entry::MsaaChange(_)
        | Entry::UiaChange(_)
        | Entry::Progress(_)
        | Entry::Caret(_)
        | Entry::ForegroundMarker { .. }
        | Entry::Press(_)
        | Entry::Mark(..)
        | Entry::SayAllRead(..)
        | Entry::Announcement(_) => None,
    })
}

#[cfg(test)]
#[path = "reading_tests.rs"]
mod tests;
