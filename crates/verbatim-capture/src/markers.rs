//! What drives a recorded run tells the recorder, a line of JSON each: the
//! recording's markers (`docs/design/rewrite/scenarios.md`, "The recording's
//! markers"), as the world's own `step`, `end`, `reader`, `key`, `act`,
//! `say` and `speech` lines with their times on the recording's clock, and `{"helper": pid}`
//! when the reader's in-process helper registered in a process.

use serde::Deserialize;
use verbatim_world::format::{Act, Action, Event, EventKind, Line, Subject};

/// A line told.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Told {
    /// The reader's in-process helper registered in this process.
    Helper {
        /// The process.
        helper: u32,
    },
    /// A marker.
    Marker(Box<Line>),
}

/// The markers so far.
#[derive(Debug, Default)]
pub struct Markers {
    /// Whether a step runs.
    pub open: bool,
    /// The running step's actions, each written once the step shows when its
    /// target answered it.
    acts: Vec<Act>,
    /// The events written while a step runs or an action waits. The reader
    /// tells of its own action as it does it, so the target's answer can be
    /// written before the action is told.
    seen: Vec<Event>,
}

impl Markers {
    /// Takes a marker, which the driver writes before it does what the
    /// marker says. Answers the lines to write.
    ///
    /// # Errors
    ///
    /// When the driver may not write such a line.
    pub fn told(&mut self, line: Line) -> Result<Vec<Line>, String> {
        match line {
            Line::Step(_) => {
                self.open = true;
                let mut lines = self.settle();
                lines.push(line);
                Ok(lines)
            }
            Line::End(_) => {
                self.open = false;
                let mut lines = self.settle();
                lines.push(line);
                Ok(lines)
            }
            Line::Act(Act {
                action: Action::Click { .. },
                ..
            }) => Err("a click's target is not recorded".to_owned()),
            Line::Act(act) => {
                self.acts.push(act);
                Ok(Vec::new())
            }
            Line::Key(_) | Line::Reader(_) | Line::Say(_) | Line::Speech(_) => Ok(vec![line]),
            Line::Header(_)
            | Line::Process(_)
            | Line::Window(_)
            | Line::Foreground(_)
            | Line::Thread(_)
            | Line::Desktop(_)
            | Line::Element(_)
            | Line::Focus(_)
            | Line::Gone(_)
            | Line::Msaa(_)
            | Line::Text(_)
            | Line::Message(_)
            | Line::Event(_)
            | Line::Resumed(_)
            | Line::Clipboard(_) => Err("the line is the recorder's own".to_owned()),
        }
    }

    /// Sees a line that the capture wrote.
    pub fn saw(&mut self, line: &Line) {
        if let Line::Event(event) = line
            && (self.open || !self.acts.is_empty())
        {
            self.seen.push(event.clone());
        }
    }

    /// The actions that the step's end settles, each with its target's first
    /// event after it.
    pub fn settle(&mut self) -> Vec<Line> {
        let seen = std::mem::take(&mut self.seen);
        let acts = self.acts.drain(..).map(|mut act| {
            let answers = seen.iter().filter(|event| event.t >= act.t);
            let first = answers
                .filter(|event| is_from(event, &act.action))
                .map(|event| event.t)
                .min();
            act.event = first;
            Line::Act(act)
        });
        acts.collect()
    }
}

/// Whether an event is from an action's target.
fn is_from(event: &Event, action: &Action) -> bool {
    let subject = match action {
        Action::SetFocus(subject) | Action::Invoke(subject) => subject.clone(),
        Action::SelectText { element, .. } => Subject::Element(element.clone()),
        Action::SetForeground(hwnd) => Subject::Window(*hwnd),
        Action::Click { .. } => return false,
    };
    match (&event.kind, subject) {
        (EventKind::Uia { sender, .. }, Subject::Element(element)) => *sender == element,
        (EventKind::Win { object, .. }, Subject::Object(target)) => *object == target,
        (EventKind::Win { object, .. }, Subject::Window(hwnd)) => object.hwnd == hwnd,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_world::format::WorldTime;

    use super::*;

    fn told(markers: &mut Markers, line: &str) -> Result<Vec<Line>, String> {
        match serde_json::from_str(line).expect("a line") {
            Told::Marker(line) => markers.told(*line),
            Told::Helper { .. } => panic!("{line}"),
        }
    }

    fn event(t: u64, sender: &str) -> Line {
        let event = serde_json::json!({"event": {"t": t, "kind": {"uia": {
            "signal": {"event": "AutomationFocusChanged"}, "sender": sender,
            "cached": {}, "patterns": {}}}}});
        serde_json::from_value(event).expect("a line")
    }

    #[test]
    fn an_action_is_written_with_its_targets_first_event() {
        let mut markers = Markers::default();
        let step =
            r#"{"step":{"t":10,"n":1,"part":"body","action":"key","target":"tab","until":null}}"#;
        assert_eq!(told(&mut markers, step).map(|lines| lines.len()), Ok(1));
        let act = r#"{"act":{"t":20,"action":{"set_focus":{"element":"42.1"}},"event":null}}"#;
        assert_eq!(told(&mut markers, act).map(|lines| lines.len()), Ok(0));
        // One from before it, one from another element, then its own two.
        for (t, sender) in [(15, "42.1"), (25, "42.2"), (30, "42.1"), (40, "42.1")] {
            markers.saw(&event(t, sender));
        }
        let end = r#"{"end":{"t":50,"n":1,"evidence_t":30,"handled_t":45}}"#;
        let lines = told(&mut markers, end).expect("lines");
        let [Line::Act(act), Line::End(_)] = lines.as_slice() else {
            panic!("{lines:?}");
        };
        assert_eq!(act.event, Some(WorldTime(30)));
        assert!(!markers.open);
    }

    /// The reader tells of its own action as it does it, so the target can
    /// answer before the recorder is told.
    #[test]
    fn an_action_told_after_its_targets_answer_has_that_answer() {
        let mut markers = Markers::default();
        let step =
            r#"{"step":{"t":10,"n":1,"part":"body","action":"key","target":"tab","until":null}}"#;
        told(&mut markers, step).expect("a step");
        markers.saw(&event(25, "42.1"));
        let act = r#"{"act":{"t":20,"action":{"select_text":{"element":"42.1","span":[0,0]}},"event":null}}"#;
        assert_eq!(told(&mut markers, act).map(|lines| lines.len()), Ok(0));
        markers.saw(&event(30, "42.1"));
        let end = r#"{"end":{"t":50,"n":1,"evidence_t":30,"handled_t":45}}"#;
        let lines = told(&mut markers, end).expect("lines");
        let [Line::Act(act), Line::End(_)] = lines.as_slice() else {
            panic!("{lines:?}");
        };
        assert_eq!(act.event, Some(WorldTime(25)));
    }

    #[test]
    fn a_line_that_is_not_the_drivers_is_refused() {
        let mut markers = Markers::default();
        let click = r#"{"act":{"t":20,"action":{"click":{"x":1,"y":2}},"event":null}}"#;
        assert!(told(&mut markers, click).is_err());
        assert!(told(&mut markers, r#"{"focus":{"t":1,"id":"42.1"}}"#).is_err());
        let helper = serde_json::from_str(r#"{"helper":812}"#).expect("a line");
        assert!(matches!(helper, Told::Helper { helper: 812 }));
    }
}
