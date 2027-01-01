//! The events a commit of the focus runs, each ancestor's and then its own, as
//! NVDA's `doPreGainFocus` and `executeEvent` do (`eventHandler.py` 312 to 429),
//! with the texts of dialogs and the headers of cells they say.

use super::cells::Cells;
use super::commit::{Lent, Level};
use super::foreground_reading::foreground_steps;
use super::proposal::{Redirected, Settled};
use super::rule_rounds::Left;
use crate::control_behaviours::behaviours::{Behaviours, Judged};
use crate::features::announcement::Presented;
use crate::features::announcement::presentation::whatever_it_says;
use crate::machinery::commands_and_events::event_data::{Announce, Carried, Gained, On, reported};
use crate::machinery::commands_and_events::events::{self, Ended, Start};
use crate::machinery::cx::Cx;
use crate::machinery::object::{self, Described};
use crate::machinery::reducer::{Decision, Ruled};

/// Commits the focus where the rules had it go, stops all speech when the walk met nothing (NVDA's default
/// `event_foreground`, at a difference level of 1 or less) or else drops the
/// stale focus speech, no longer current (`eventHandler.py` 388 to 400), then runs
/// the `FocusEntered` list for each ancestor entered, outermost first, and
/// the `GainFocus` list. A failure, logged by its entry, ends only its list; a
/// focus executed inside them ends the rest.
///
/// A dialog's text is read just before its own list runs, as NVDA reads it
/// inside the event, once its focus is set (`eventHandler.py` 386 to 419): so
/// while it is read a key is judged by the new focus. That of an ancestor that is not
/// announced, whatever its text, is not read.
///
/// A rule may leave out the announcement of the focus itself, judged before the commit
/// on each try: then nothing is read for it. The logs name
/// that rule, and one that gives the focus away, once, as the focus is committed. Where the user leaves the program while that is
/// asked, nothing is committed or said.
///
/// `None`, with nothing committed, when the ancestry its walk was given was replaced, so
/// that the walk starts again.
pub(super) async fn commit_and_run<R>(
    cx: &mut Cx,
    focused: Redirected,
) -> Result<Option<Settled<R>>, Left> {
    let (commit, redirected, from) = focused.corrected(cx);
    let cells = Cells::of(&commit);
    let (commit, silenced) = commit.ruled(cx).await?;
    let is_silent = silenced.is_some();
    let cells = if is_silent {
        cells.above_focus()
    } else {
        cells
    };
    let committed = cx.with_turn(true, |shared, turn| {
        shared.commit_focus(turn, (commit, from))
    });
    let Some((committed, lent, expired)) = committed else {
        return Ok(None);
    };
    if let Some((by, came)) = redirected {
        cx.note(Decision::ByRule(by, Ruled::Redirected(came)));
    }
    if let Some((by, silence)) = silenced {
        cx.note(Decision::ByRule(by, Ruled::LeftOut(silence)));
    }
    let Lent {
        gained,
        entered,
        level,
        outermost,
    } = lent;
    if !expired.is_empty() {
        cx.with(true, |shared| shared.drop_stale_speech(expired));
    }
    if level == Level::One {
        foreground_steps(cx, outermost).await;
    }
    // What Core says of its start, owed to the first focus, after its cancel
    // and before its speech.
    for said in cx.with(false, |shared| {
        std::mem::take(&mut shared.core.reducer.owed)
    }) {
        cx.say([crate::machinery::commands_and_events::speech::Span::of(
            said,
        )]);
    }
    let counted = !is_silent && gained.1.presented().says_selected_unless_alone();
    let (mut texts, alone) = cells.read(cx, counted).await;
    for (ancestor, data, behaviours) in entered {
        let on = On::Ancestor(ancestor);
        let text = match whatever_it_says(data.presented(), data.shape()) {
            Some(false) => None,
            Some(true) | None => texts.presented(cx, &on).await,
        };
        let data = match text {
            Some(presented) => data.presented_as(presented),
            None => data,
        };
        if run_gaining(cx, &on, data, behaviours).await == Gaining::Ended {
            return Ok(Some(Settled::Committed(committed)));
        }
    }
    let (focus, data, behaviours) = gained;
    let on = On::Focus(focus);
    let data = if is_silent {
        data.saying(Announce::LeftOut)
    } else {
        let data = match texts.presented(cx, &on).await {
            Some(presented) => Gained::new(presented),
            None => data,
        };
        data.saying(if alone {
            Announce::SelectedAlone
        } else {
            Announce::Whole
        })
    };
    texts.focus_has_its_own_time(cx);
    let ran = run_gaining(cx, &on, data, behaviours).await;
    // A failure after the announcement leaves the focus said.
    let failed = ran == Gaining::GaveUp && !is_silent;
    Ok(Some(
        if failed && reported(cx, &on).is_some_and(|said| said.is_empty()) {
            Settled::Unsaid(committed)
        } else {
            Settled::Committed(committed)
        },
    ))
}

/// Whether a commit's events go on after one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gaining {
    Ran,
    /// It failed, which ends only it.
    GaveUp,
    /// A focus executed inside it replaced the commit.
    Ended,
}

/// Runs one of a commit's events, `data` about `on`, whose failure ends only
/// it.
async fn run_gaining<E: Carried>(cx: &mut Cx, on: &On, data: E, behaviours: Behaviours) -> Gaining {
    let number = cx.nesting.number();
    let behaviours = Judged::chosen(behaviours);
    match events::run(cx, on, data, behaviours, Start::Top, number).await {
        Ok(()) => Gaining::Ran,
        Err(Ended::GaveUp(_)) => Gaining::GaveUp,
        Err(Ended::Refocused(_)) => Gaining::Ended,
    }
}

/// How far the texts of a commit's dialogs are read, and its cells' headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DialogTexts {
    /// No dialog has had a text to read, and no cell a header.
    NoneRead,
    /// Those met so far were read, all in the job's time.
    Read,
    /// One could not be read in time, so no later one is read, however many
    /// dialogs were entered.
    Skipped,
}

impl DialogTexts {
    /// What the ancestry entry `on` is presented as with its text as its
    /// description, when it is a dialog with none of its own; `None` when it
    /// stays as the commit presented it.
    async fn presented(&mut self, cx: &mut Cx, on: &On) -> Option<Presented> {
        if *self == Self::Skipped {
            return None;
        }
        match object::described(cx, on).await {
            Described::NothingToRead => None,
            Described::Read(presented) => {
                *self = Self::Read;
                presented
            }
            Described::TimeUsedUp => {
                *self = Self::Skipped;
                None
            }
        }
    }

    /// Begins the job's chain of requests again, once a dialog's text or a
    /// cell's headers were asked for, however it was answered: the focus's own event has 11
    /// seconds, however little of the job's time the texts left. So the texts
    /// share the job's first chain and the focus has the second, and there is
    /// no third.
    fn focus_has_its_own_time(self, cx: &mut Cx) {
        match self {
            Self::NoneRead => {}
            Self::Read | Self::Skipped => cx.chain_from(cx.now()),
        }
    }
}
