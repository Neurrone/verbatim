//! The clipboard. NVDA sets the text it copies, closes the clipboard and
//! opens it again at once to check, so opening it at a change can make that
//! check fail. It is opened only at the start and at a step's end, when its
//! sequence number, which opens nothing, has changed (Claude, 2026-12-04).

use verbatim_world::format::{Clipboard, Line, Link, WorldTime};

use crate::facts::Windows;
use crate::said::Said;

/// The clipboard's changes.
#[derive(Default)]
pub struct Clip {
    /// When each was notified, since the last read.
    changed: Vec<WorldTime>,
    /// The sequence number of the text last read.
    read: Option<u32>,
    said: Said<(), Link<String>>,
}

impl Clip {
    /// It changed.
    pub fn changed(&mut self, t: WorldTime) {
        self.changed.push(t);
    }

    /// Whether a change is still to be read.
    pub fn unread(&self, api: &mut impl Windows) -> bool {
        self.read != Some(api.clipboard_number())
    }

    /// Reads the changes, dated by their notifications. Only the last one's
    /// text is known: those before it are written as unrecorded. What
    /// another program holds stays for the next time.
    pub fn read(&mut self, api: &mut impl Windows) -> Vec<Line> {
        // One that was notified only after its text was read is dated now.
        let last = self.changed.last().copied();
        let last = last.unwrap_or_else(|| api.now());
        let mut found = Vec::new();
        if self.unread(api) {
            let Ok((text, number)) = api.clipboard() else {
                return Vec::new();
            };
            self.read = Some(number);
            let before = self.changed.iter().filter(|t| **t != last);
            found.extend(before.map(|t| (*t, Link::Unrecorded)));
            found.push((last, text.map_or(Link::None, Link::Is)));
        } else if let Some(text) = self.said.last(&()) {
            found.push((last, text.clone()));
        }
        self.changed.clear();
        found.retain(|(t, text)| self.said.news((), *t, text.clone()));
        let lines = found.into_iter();
        lines
            .map(|(t, text)| Line::Clipboard(Clipboard { t, text }))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desktop;

    fn read(clip: &mut Clip, api: &mut Desktop) -> Vec<(u64, Link<String>)> {
        let lines = clip.read(api).into_iter().map(|line| match line {
            Line::Clipboard(line) => (line.t.0, line.text),
            other @ (Line::Header(_)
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
            | Line::Key(_)
            | Line::Act(_)
            | Line::Step(_)
            | Line::End(_)
            | Line::Resumed(_)
            | Line::Reader(_)
            | Line::Say(_)
            | Line::Speech(_)) => panic!("{other:?}"),
        });
        lines.collect()
    }

    fn text(text: &str) -> Link<String> {
        Link::Is(text.to_owned())
    }

    #[test]
    fn only_the_last_of_a_steps_changes_has_its_text() {
        let mut api = Desktop::new(100);
        let mut clip = Clip::default();
        assert_eq!(read(&mut clip, &mut api), [(100, Link::None)]);
        for t in [110, 120] {
            clip.changed(WorldTime(t));
        }
        api.clipboard = (2, Some("two"));
        api.time.0.set(130);
        let both = [(110, Link::Unrecorded), (120, text("two"))];
        assert_eq!(read(&mut clip, &mut api), both);
        assert_eq!(read(&mut clip, &mut api), []);
        assert_eq!(api.opened, 2);
    }

    #[test]
    fn a_clipboard_that_is_held_is_read_at_the_next_step() {
        let mut api = Desktop::new(100);
        let mut clip = Clip::default();
        clip.read(&mut api);
        clip.changed(WorldTime(110));
        api.clipboard = (2, Some("one"));
        api.held = true;
        assert_eq!(read(&mut clip, &mut api), []);
        assert!(clip.unread(&mut api));
        api.held = false;
        assert_eq!(read(&mut clip, &mut api), [(110, text("one"))]);
        assert!(!clip.unread(&mut api));
    }

    #[test]
    fn a_change_notified_late_is_dated_by_its_notification() {
        let mut api = Desktop::new(100);
        let mut clip = Clip::default();
        clip.read(&mut api);
        api.clipboard = (2, Some("one"));
        api.time.0.set(130);
        assert_eq!(read(&mut clip, &mut api), [(130, text("one"))]);
        clip.changed(WorldTime(125));
        assert_eq!(read(&mut clip, &mut api), [(125, text("one"))]);
        assert_eq!(api.opened, 2);
    }
}
