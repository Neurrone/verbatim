//! The reading rules of a terminal, on top of the row memory and its alignment
//! ([`crate::terminal_rows`]): what each row is, new output with growing
//! lines, redrawn and volatile rows, spinners, keys and their window, typed
//! characters, the review cursor following the caret, rows away from the
//! caret that keys change, colours, the alternate screen, resizing, focus,
//! padding and floods.
//!
//! [`TerminalReader`] is a state machine with no clock and no thread of its
//! own: every input carries its time, and every input answers with a
//! [`Step`], the speech it gives, the lines it withholds and why, and when
//! the quiet-period timer should next fire. The caller reads the terminal,
//! passes keys as they reach the program, and calls [`TerminalReader::timer`]
//! when the timer it asked for comes due.
//!
//! A name in quotation marks in this module's files, such as ("Rows the keys
//! own"), is a heading of the old product's terminal model,
//! `legacy:books/dev/src/explanation/design/terminal-model.md`.

mod caret;
mod difference;
mod keys;
mod line_state;
mod read;
mod step;

pub use crate::terminal_rows::LINGERING_MS;
use crate::terminal_rows::{LingerId, TerminalMemory};
use crate::{Segmenter, WordRules};
use difference::{below_cut, changed_from};
use keys::{KeyWindow, Keys, NewestKey, Owner};
use line_state::{LineState, Released, RowState, Wait};
pub use step::{ColourRun, Key, KeyKind, KeyTag, ReadKey, Reason, Speech, Step, Unit, Withheld};

/// A key's window ("Keys and their window"): the reads that begin within this many
/// milliseconds after a key reached the program can carry its effects;
/// a change found later is output.
pub const KEY_WINDOW_MS: u64 = 300;

/// The end of the window of a key that reached the program at `key_ms`:
/// the one place the window's length is judged.
fn window_end(key_ms: u64) -> u64 {
    key_ms.saturating_add(KEY_WINDOW_MS)
}

/// A typed character not shown within this many milliseconds of reaching
/// the program is dropped unspoken ("Keys and their window"), judged at the next read.
pub const TYPED_LIMIT_MS: u64 = 300;

/// A redrawn row that changed twice within this many milliseconds, other
/// than as a key's answer, is volatile ("Volatile rows"), judged at each read.
pub const VOLATILE_MS: u64 = 2000;

/// A row that changed with no key within this many milliseconds before
/// the first of the keys is the program's, not theirs ("Keys and their
/// window").
pub const UNPROMPTED_MS: u64 = 2000;

/// The shortest quiet period ("Every time limit").
const QUIET_MS: u64 = 1000;

/// The quiet period after changes `interval_ms` apart ("Every time limit"): 1
/// second, or 1.5 times the interval between the last two changes when that
/// is longer.
#[must_use]
pub fn quiet_period(interval_ms: Option<u64>) -> u64 {
    interval_ms.map_or(QUIET_MS, |interval| {
        QUIET_MS.max(interval.saturating_mul(3) / 2)
    })
}

/// When the keys' pause ends after a key reaching the program at `at_ms`,
/// `interval_ms` after the key before it: the quiet period after that key
/// ("Rows the keys own").
fn pause_end(at_ms: u64, interval_ms: Option<u64>) -> u64 {
    at_ms.saturating_add(quiet_period(interval_ms))
}

/// The reader's settings. Floods are Core's to split ("Core's flood
/// policy"), so the lines a flood speaks are not among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Settings {
    /// "Report new output": with it off, no output is spoken, and the whole
    /// document is never asked for ("The read"); keys are still answered.
    pub report_new_output: bool,
    /// "Review follows caret" ("The review anchor and following").
    pub review_follows_caret: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            report_new_output: true,
            review_follows_caret: true,
        }
    }
}

/// The caret as a read left it, its rows counted from the read's first.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Caret {
    /// Its row.
    row: usize,
    /// The first row of its line, or the first row kept of it.
    line: usize,
    /// Its line's text.
    text: String,
    /// Its place in the line, in characters.
    column: usize,
    /// Its line's text as the typing shows it: a suggestion after the
    /// caret blanked ("Suggestions").
    shown: String,
    /// Where the next character typed goes, in characters: the caret, but
    /// for a caret held on the last cell of a row the typing filled, its
    /// wrap pending, which the next character follows ("Typing echo").
    typing: usize,
}

/// The reader's view of one read: its rows from `skipped` on, the rows
/// the memory keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Screen {
    rows: Vec<RowState>,
    caret: Option<Caret>,
    /// The screen's first row, an index of `rows`: rows above it are in
    /// the history, where no program redraws them.
    top: usize,
    /// How many of the read's rows lie above `rows`, trimmed with the
    /// memory's.
    skipped: usize,
}

impl Screen {
    /// The read's row `row`, when it is kept.
    fn row(&self, row: usize) -> Option<&RowState> {
        self.rows.get(row.checked_sub(self.skipped)?)
    }

    /// The first row of the line holding the read's row `row`, counted from
    /// the read's first row, when it is kept.
    fn start(&self, row: usize) -> Option<usize> {
        Some(self.row(row)?.start.saturating_add(self.skipped))
    }

    /// Drops the first `dropped` rows, as the memory trimmed them: a line
    /// that starts above the first row kept keeps its history on that row,
    /// the text above it as its cut.
    fn trim(&mut self, dropped: usize) {
        if dropped == 0 || dropped >= self.rows.len() {
            return;
        }
        let kept = self.rows.split_off(dropped);
        let gone = std::mem::replace(&mut self.rows, kept);
        if let Some(first) = self.rows.first_mut() {
            // The rows gone of the first kept row's line, from its start:
            // none when it starts at that row.
            let mut line_rows = gone.into_iter().skip(first.start);
            if let Some(head) = line_rows.next() {
                let above = line_rows
                    .map(|row| row.text.len())
                    .fold(head.text.len(), usize::saturating_add);
                if let Some(mut line) = head.line {
                    line.cut = line.cut.saturating_add(above).min(line.text.len());
                    first.line = Some(line);
                }
            }
        }
        for row in &mut self.rows {
            row.start = row.start.saturating_sub(dropped);
        }
        self.top = self.top.saturating_sub(dropped);
        self.skipped = self.skipped.saturating_add(dropped);
        if let Some(caret) = &mut self.caret {
            caret.line = caret.line.max(self.skipped);
        }
    }
}

/// The reading rules for one terminal ("Reading rules").
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TerminalReader {
    memory: TerminalMemory,
    settings: Settings,
    /// Stateless, so made afresh when a reader is restored.
    #[cfg_attr(feature = "serde", serde(skip))]
    segmenter: Segmenter,
    screen: Screen,
    /// The line state of each row the memory keeps lingering, by the
    /// number it gave the row ([`LingerId`]): which rows linger, for how
    /// long and which came back are the memory's alone.
    lingering: Vec<(LingerId, Box<LineState>)>,
    keys: KeyWindow,
    focused: bool,
    /// The next read speaks nothing: the first, or the first after the
    /// focus arrived.
    fresh: bool,
    reads: u64,
    suggestion: Option<String>,
}

impl TerminalReader {
    /// A reader with `settings`, before the terminal's first read. It
    /// starts with the focus.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            memory: TerminalMemory::new(),
            settings,
            segmenter: Segmenter::new(),
            screen: Screen::default(),
            lingering: Vec::new(),
            keys: KeyWindow::Closed { newest: None },
            focused: true,
            fresh: true,
            reads: 0,
            suggestion: None,
        }
    }

    /// The row memory, for the review commands.
    #[must_use]
    pub fn memory(&self) -> &TerminalMemory {
        &self.memory
    }

    /// The row memory, for the review commands to move the review
    /// position and set marks.
    pub fn memory_mut(&mut self) -> &mut TerminalMemory {
        &mut self.memory
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Changes the settings. Turning "report new output" off drops what
    /// output held.
    pub fn set_settings(&mut self, settings: Settings) -> Step {
        self.settings = settings;
        if !settings.report_new_output {
            self.drop_holds();
        }
        self.idle()
    }

    /// The focus arrived at the terminal ("The focus"): the next read
    /// speaks nothing and puts the review cursor at the caret.
    pub fn focus(&mut self) -> Step {
        self.focused = true;
        self.fresh = true;
        self.keys.close();
        self.drop_holds();
        self.idle()
    }

    /// The focus left the terminal: output written meanwhile is not heard
    /// on return ("The focus").
    pub fn blur(&mut self) -> Step {
        self.focused = false;
        // The keys go with the focus, the newest too.
        self.keys = KeyWindow::Closed { newest: None };
        self.drop_holds();
        self.idle()
    }

    /// A key reached the program.
    pub fn key(&mut self, key: Key) -> Step {
        let newest = NewestKey {
            at_ms: key.at_ms,
            interval_ms: self.interval_before(key.at_ms),
            tag: key.tag,
        };
        let keys = match std::mem::replace(&mut self.keys, KeyWindow::Closed { newest: None }) {
            KeyWindow::Open {
                newest: last,
                mut keys,
            } if key.at_ms <= window_end(last.at_ms) => {
                // A caret key starts from the caret the last read left, as
                // NVDA reads after each caret key on its own ("Keys and
                // their window"); any other key joining the window starts
                // where the first did, so a program's cursor parked back
                // after its redraw stays silent.
                if matches!(key.kind, KeyKind::Caret(_)) {
                    keys.origin.clone_from(&self.screen.caret);
                }
                keys
            }
            KeyWindow::Open { .. } | KeyWindow::Closed { .. } => Keys {
                first_ms: key.at_ms,
                kinds: Vec::new(),
                origin: self.screen.caret.clone(),
                typed: Vec::new(),
            },
        };
        self.keys = KeyWindow::Open { newest, keys };
        if let Some(keys) = self.keys.open_mut() {
            match &key.kind {
                KeyKind::Typed(text) => keys.typed.push((text.clone(), key.at_ms)),
                KeyKind::Enter | KeyKind::Forget => keys.typed.clear(),
                KeyKind::Caret(_) | KeyKind::Delete | KeyKind::Other => {}
            }
            keys.kinds.push(key.kind);
        }
        self.idle()
    }

    /// The interval before a key reaching the program at `at_ms`, from the
    /// newest key given before it.
    fn interval_before(&self, at_ms: u64) -> Option<u64> {
        self.keys
            .newest()
            .map(|newest| at_ms.saturating_sub(newest.at_ms))
    }

    /// The timer came due at `now_ms`: what waited for the quiet period
    /// and has had it is spoken.
    pub fn timer(&mut self, now_ms: u64) -> Step {
        let mut step = Step::default();
        self.release(now_ms, &mut step.speech);
        step.timer = self.due();
        step
    }

    /// A step with nothing to say, and the timer as it now stands.
    fn idle(&self) -> Step {
        Step {
            timer: self.due(),
            ..Step::default()
        }
    }

    fn drop_holds(&mut self) {
        for row in &mut self.screen.rows {
            if let Some(line) = &mut row.line {
                line.settle();
            }
        }
    }

    /// Who owns a change a read taken at `now` found in a line with
    /// `state` ("Keys and their window"): the keys, when the read lies
    /// within 300 milliseconds after the latest of them and the line did
    /// not change with no key in the 2 seconds before the first of them;
    /// the program otherwise. With no line, whose the read's time makes it.
    fn owner(&self, now: u64, state: Option<&LineState>) -> Owner {
        let Some(keys) = self.keys.open() else {
            return Owner::Program;
        };
        let window = self.keys.holds(now);
        let unprompted = state
            .and_then(|state| state.unprompted_ms)
            .is_some_and(|at| at >= keys.first_ms.saturating_sub(UNPROMPTED_MS));
        if window && !unprompted {
            Owner::Keys
        } else {
            Owner::Program
        }
    }

    /// When the earliest hold is due: when to call [`TerminalReader::timer`],
    /// as each [`Step`] says, for a caller that asks rather than keeps it.
    /// It looks at every row's line.
    #[must_use]
    pub fn due(&self) -> Option<u64> {
        self.screen
            .rows
            .iter()
            .filter_map(|row| row.line.as_ref()?.due(self.keys.times()))
            .min()
    }

    /// Speaks every hold due at `now`, and every hold on a line that has
    /// scrolled above the screen, where no program redraws it and the next
    /// read does not reach: a volatile row or a row the keys changed by the
    /// changed-word rule against what it last said, a growing line's held
    /// word as growth.
    fn release(&mut self, now: u64, speech: &mut Vec<Speech>) {
        let keys = self.keys.times();
        let (top, skipped) = (self.screen.top, self.screen.skipped);
        for index in 0..self.screen.rows.len() {
            let Some(line) = self
                .screen
                .rows
                .get(index)
                .and_then(|row| row.line.as_ref())
            else {
                continue;
            };
            let Some(due) = line.due(keys) else {
                continue;
            };
            let end = (index.saturating_add(1)..self.screen.rows.len())
                .find(|&row| self.screen.rows.get(row).map(|row| row.start) != Some(index))
                .unwrap_or(self.screen.rows.len());
            if due > now && end > top {
                continue;
            }
            if let Some(released) = self.held(line) {
                speech.push(released.at(index.saturating_add(skipped)));
            }
            if let Some(line) = self
                .screen
                .rows
                .get_mut(index)
                .and_then(|row| row.line.as_mut())
            {
                line.settle();
            }
        }
    }

    /// What `line`'s hold says when it is released, at the timer, above
    /// the screen, as the caret leaves its word, or carried above the read:
    /// a growing line's unfinished word as growth; a settling row or a row
    /// the keys changed by the changed-word rule against what it last said;
    /// text held for colours as gained. `None` when it holds nothing or
    /// there is nothing to say.
    fn held(&self, line: &LineState) -> Option<Released> {
        let text = &line.text;
        // The text from a part of it, never from above the cut.
        let below = text.after(line.cut);
        let from = |part: &str| below_cut(part, &below).to_owned();
        match line.hold.wait() {
            Some(Wait::Nothing) => None,
            Some(Wait::Word { .. }) => {
                let rest = text
                    .strip_prefix(&*line.said)
                    .filter(|rest| !rest.is_empty())?;
                Some(Released::Growth(from(rest)))
            }
            None | Some(Wait::Keys) => Some(Released::Changed(from(
                self.changed_start(&line.said, text)?,
            ))),
            Some(Wait::Colours(after)) => Some(Released::Gained(after.clone())),
        }
    }

    /// Where the changed-word rule speaks `new` from ("Changed rows"): the
    /// rest of `new` from the start of the word where it first differs
    /// from `before`, by whole graphemes; `None` when they are the same
    /// or it only lost text at its end.
    fn changed_start<'a>(&self, before: &str, new: &'a str) -> Option<&'a str> {
        if before == new {
            return None;
        }
        self.word_start(new, changed_from(before, new))
    }

    /// The rest of `new` from the start of the word holding the first
    /// character of `first`, the rest of `new` where it first differs from
    /// what it is compared with ("Changed rows"); `None` when that is its
    /// end.
    fn word_start<'a>(&self, new: &'a str, first: &'a str) -> Option<&'a str> {
        if first.is_empty() {
            return None;
        }
        // The words follow one another from the text's start and cover it
        // whole, so each is the next of its length of the rest of the text.
        let mut rest = new;
        for word in self.segmenter.words(new, WordRules::for_text(new, None)) {
            let (_, after) = rest.split_at(rest.floor_char_boundary(word.len()));
            if after.len() < first.len() {
                return Some(rest);
            }
            rest = after;
        }
        Some(first)
    }
}

#[cfg(test)]
mod tests;
