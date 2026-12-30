//! A window of Windows' own, or of another program, that a scenario's keys open.

use std::fmt;

use super::head;
use crate::text;

/// The window an `await-front` step waits for, by its program and its title,
/// neither of them empty, so that no window in front fits by chance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwaitedWindow {
    program: String,
    title: String,
}

impl AwaitedWindow {
    pub(super) fn parse(written: &str) -> Result<Self, String> {
        let (program, title) = head(written);
        let named = program
            .strip_suffix(".exe")
            .is_some_and(|name| !name.is_empty() && !name.contains(['*', '\\', '/']));
        let title = text::read(title)?;
        if !named || title.trim().is_empty() {
            return Err(format!(
                "{written:?} is not <program>.exe and what the window's title holds"
            ));
        }
        Ok(Self {
            program: program.to_owned(),
            title,
        })
    }

    /// What its title holds.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether it is a window of the program whose file is `image`, titled `title`.
    #[must_use]
    pub fn is(&self, image: &str, title: &str) -> bool {
        self.program.eq_ignore_ascii_case(image) && title.contains(&self.title)
    }
}

impl fmt::Display for AwaitedWindow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.program, text::write(&self.title))
    }
}
