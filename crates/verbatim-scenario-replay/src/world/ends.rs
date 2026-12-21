//! The checks at a replay's end over one process's world: each recorded
//! deed, failed write and callback of a turn the replay runs that it never
//! made.

use verbatim_recording::line::{Kind, Typed, Unwritten};

use super::World;

impl World {
    /// Lists as a miss each recorded deed (`Call::deed`) the replay never
    /// made, by its line's number and its call: a deed done at another
    /// turn, or not at all, changed what the recording's later inputs
    /// reacted to. Asked once the
    /// replay has run every turn.
    pub fn unmade_deeds(&self) {
        for (place, line) in self.process.lines.iter().enumerate() {
            let Kind::Typed(Typed(call)) = &line.kind else {
                continue;
            };
            if call.deed() && !self.turn_before_start(place) && !self.used.contains(&place) {
                // Every place has its line's number (`Process::of`).
                let line = match self.process.numbers.get(place) {
                    Some(number) => format!("line {number}"),
                    None => format!("place {place}"),
                };
                self.wrong(format_args!(
                    "a recorded deed the replay never made, {line}: {} {call:?}",
                    call.kind()
                ));
            }
        }
    }

    /// Lists as a miss each recorded write that failed as it was made
    /// (`Unwritten::Sending`) whose write the replay never made at its
    /// turn, so never failed: the live reader stopped there, and a replay
    /// that does not has left the recording. Asked once the replay has run every turn.
    pub fn unreached_failures(&self) {
        for (place, line) in self.process.lines.iter().enumerate() {
            if let Kind::Unwritten(Unwritten::Sending { at, error }) = &line.kind
                && !self.turn_before_start(place)
                && !self.used.contains(&place)
            {
                let line = match self.process.numbers.get(place) {
                    Some(number) => format!("line {number}"),
                    None => format!("place {place}"),
                };
                self.wrong(format_args!(
                    "a recorded failed write the replay never made, {line}: place {} on its pipe, {}",
                    at.place, error.kind
                ));
            }
        }
    }

    /// Lists as a miss each recorded callback the replay never delivered,
    /// by its line's number and its event's: a skipped event. Asked once
    /// the replay has run every turn.
    pub fn undelivered(&self) {
        for (place, line) in self.process.lines.iter().enumerate() {
            if let Kind::Delivered(delivered) = &line.kind
                && !self.turn_before_start(place)
                && !self.numbered.contains(&delivered.trace)
            {
                let line = match self.process.numbers.get(place) {
                    Some(number) => format!("line {number}"),
                    None => format!("place {place}"),
                };
                self.wrong(format_args!(
                    "a recorded callback the replay never delivered, {line}: event {}",
                    delivered.trace
                ));
            }
        }
    }
}
