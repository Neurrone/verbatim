//! What the trace's ends cut: the waits still open as it ended, those that began
//! before it, and the threads with no switch in it. Left out, a thread that hangs to
//! the end would read as one that never waited.

use crate::report::ms;
use crate::{ThreadKey, Waits, clock};

/// Something a thread did that an end of the trace cuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cut {
    /// It had no switch and no readying.
    Unswitched,
    /// The same, though it started in the trace.
    Unrun,
    /// It was ready as the trace began, and first ran at `ran`.
    ReadyBefore { ran: i64 },
    /// It was blocked as the trace ended.
    Blocked { from: i64, ended: i64 },
    /// It was ready as the trace ended, and had no processor.
    Ready { from: i64, ended: i64 },
}

impl Cut {
    /// When it began, none for before the trace or not known.
    fn from(self) -> Option<i64> {
        match self {
            Self::Unswitched | Self::Unrun | Self::ReadyBefore { .. } => None,
            Self::Blocked { from, .. } | Self::Ready { from, .. } => Some(from),
        }
    }

    /// It in words, with how long an open wait had lasted.
    pub(super) fn said(self) -> String {
        let open = |still: &str, from: i64, ended: i64| {
            format!(
                "{still} as the trace ended, for {} ms by then, from {}",
                ms(ended - from),
                clock(from)
            )
        };
        match self {
            Self::Unswitched => {
                "no switch in the trace: what it was doing began before it, with no known start"
                    .to_owned()
            }
            Self::Unrun => "no switch in the trace, in which it started".to_owned(),
            Self::ReadyBefore { ran } => format!(
                "ready and not run since before the trace began, with no known start, to {}",
                clock(ran)
            ),
            Self::Blocked { from, ended } => open("still blocked", from, ended),
            Self::Ready { from, ended } => open("ready and not run", from, ended),
        }
    }
}

impl Waits {
    /// Ends the reading: a thread that its processor still runs ran until now, unless
    /// it was readied since, as only one whose switch out was lost is for long. What
    /// was kept before its thread was described is dropped unless it is asked for.
    /// Nothing of a thread that started in the trace began before it.
    pub(super) fn finish(&mut self) {
        if let Some((_, ended)) = self.span {
            for (id, since) in std::mem::take(&mut self.running).into_values() {
                if id != 0 && !self.ready_since.contains_key(&id) {
                    *self.cpu.entry(self.key(id)).or_default() += ended - since;
                }
            }
        }
        let mut long_blocks = std::mem::take(&mut self.long_blocks);
        long_blocks.retain(|wait| {
            self.blocked_target
                .as_ref()
                .is_some_and(|target| self.targets(wait.thread, target))
                && (wait.from.is_some() || !self.started.contains(&wait.thread))
        });
        self.long_blocks = long_blocks;
        let started = &self.started;
        self.ready_before
            .retain(|thread, _| !started.contains(thread));
    }

    /// When the trace's switches were, for the top of a report.
    pub(super) fn spanned(&self) -> String {
        self.span.map_or_else(
            || "the trace holds no switch and no readying".to_owned(),
            |(began, ended)| {
                format!(
                    "the trace's switches are from {} to {}",
                    clock(began),
                    clock(ended)
                )
            },
        )
    }

    /// What `thread` did that the trace's ends cut.
    pub(super) fn cut(&self, thread: ThreadKey) -> Vec<Cut> {
        if !self.seen.contains(&thread) {
            return vec![if self.started.contains(&thread) {
                Cut::Unrun
            } else {
                Cut::Unswitched
            }];
        }
        let before = self.ready_before.get(&thread);
        let mut cuts: Vec<Cut> = before
            .map(|&ran| Cut::ReadyBefore { ran })
            .into_iter()
            .collect();
        // An earlier thread of the id ended.
        if let Some((_, ended)) = self.span
            && self.key(thread.0) == thread
        {
            // One readied just before its switch out was logged has both, and
            // is ready.
            if let Some(&from) = self.ready_since.get(&thread.0) {
                cuts.push(Cut::Ready { from, ended });
            } else if let Some(&from) = self.blocked_since.get(&thread.0) {
                cuts.push(Cut::Blocked { from, ended });
            }
        }
        cuts
    }

    /// The same for each thread `target` names, in words and with when it began, none
    /// for before the trace: an open wait only as long as `--blocked` asks, and only
    /// what overlaps the `--timeline` window.
    pub(super) fn cuts(&self, target: &str) -> Vec<(Option<i64>, String)> {
        let mut threads: Vec<ThreadKey> = self
            .process_of
            .keys()
            .copied()
            .filter(|&thread| self.targets(thread, target))
            .collect();
        threads.sort_unstable();
        let mut cuts = Vec::new();
        for thread in threads {
            for cut in self.cut(thread) {
                let asked = match cut {
                    Cut::Unswitched | Cut::Unrun => true,
                    Cut::ReadyBefore { ran } => self.in_window(None, ran),
                    Cut::Blocked { from, ended } | Cut::Ready { from, ended } => {
                        ended - from >= self.long_blocked && self.in_window(Some(from), ended)
                    }
                };
                if asked {
                    cuts.push((
                        cut.from(),
                        format!("{}: {}", self.label(thread), cut.said()),
                    ));
                }
            }
        }
        cuts.sort_by_key(|(from, _)| *from);
        cuts
    }

    /// `thread` as the reports name it: its process, its id and its name.
    pub(super) fn label(&self, thread: ThreadKey) -> String {
        let process = self.process_of.get(&thread).copied().unwrap_or(0);
        let image = self.images.get(&process).map_or("?", String::as_str);
        let name = self.names.get(&thread).map_or("", String::as_str);
        format!("{image} {process} thread {} {name:?}", thread.0)
    }
}
