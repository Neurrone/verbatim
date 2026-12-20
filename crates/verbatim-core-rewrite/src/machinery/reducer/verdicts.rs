//! Each window's API verdict, NVDA's `UIAWindowHandleCache`
//! (`UIAHandler/__init__.py` 1368 to 1381): the reducer's own record, keyed
//! by window handle alone as NVDA's is, and written only by the reducer as
//! each tell and answer carrying a probe arrives
//! (`docs/parity/backends.md`, "When a focus's window is judged").

use std::collections::BTreeMap;

use verbatim_model::objects::{Probe, probe_stands};
use verbatim_model::{Backend, WindowHandle};
use verbatim_protocol::peer::Time;
use verbatim_protocol::peer::batch::Verdict as Standing;

use crate::core::NotSend;

/// Each window's verdict from its last probe written; an entry no longer
/// standing stays until the next write drops it.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Verdicts {
    by_window: BTreeMap<WindowHandle, Verdict>,
    _not_send: NotSend,
}

/// A window's API verdict, from a probe begun at `at`: it stands for half a
/// second from then ([`probe_stands`]); each answer's API is
/// [`ProviderAnswer::backend`](verbatim_model::objects::ProviderAnswer::backend)'s.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Verdict {
    by: Backend,
    at: Time,
}

impl Verdict {
    fn stands(self, now: Time) -> bool {
        probe_stands(self.at.0, now.0)
    }
}

impl Verdicts {
    /// The verdict on `window` that stands at `now`.
    pub(crate) fn standing(&self, window: WindowHandle, now: Time) -> Option<Backend> {
        let verdict = self.by_window.get(&window)?;
        verdict.stands(now).then_some(verdict.by)
    }

    /// Every verdict that stands at `now`, as a walk is sent them.
    pub(crate) fn all_standing(&self, now: Time) -> Vec<Standing> {
        let standing = self.by_window.iter();
        let standing = standing.filter(|(_, verdict)| verdict.stands(now));
        let standing = standing.map(|(window, verdict)| Standing {
            window: *window,
            backend: verdict.by,
        });
        standing.collect()
    }

    /// Writes each of `probes` as its window's verdict, standing from the
    /// probe's start, unless a verdict on it stands at `now`, as NVDA's
    /// cache keeps the first answer of its half second, or it no longer
    /// stands itself; and drops every
    /// verdict no longer standing, so the record holds only the windows
    /// probed in the last half second.
    pub(super) fn write(&mut self, probes: impl IntoIterator<Item = Probe>, now: Time) {
        self.by_window.retain(|_, verdict| verdict.stands(now));
        for probe in probes {
            let verdict = Verdict {
                by: probe.answer.backend(),
                at: Time(probe.began_us),
            };
            // A probe that took longer than the half second leaves nothing
            // standing, as its verdict is past its time as it arrives.
            if verdict.stands(now) {
                self.by_window.entry(probe.window).or_insert(verdict);
            }
        }
    }

    /// How many windows it holds a verdict on, standing or not.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.by_window.len()
    }
}
