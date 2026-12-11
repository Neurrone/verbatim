//! The GUI's menu as Core's shell calls it: [`MenuApi`] over the GUI's
//! handle, so that each post and the wait for the GUI's end is recorded
//! through `Recorded` and answered by the replay from the log
//! (`docs/design/recording.md`, "The replay build's amendment"). The GUI's
//! own drawing is not replayed.

use std::convert::Infallible;
use std::time::{Duration, Instant};

use verbatim_gui::{Ended, Ending, MenuHandle, Placement, Posted};
use verbatim_protocol::api::{MenuApi, MenuAt, MenuEnded, MenuPosted, Objects};

/// The GUI's handle.
#[derive(Debug)]
pub struct Gui {
    menu: MenuHandle,
}

impl Gui {
    /// The GUI behind `menu`.
    #[must_use]
    pub const fn new(menu: MenuHandle) -> Self {
        Self { menu }
    }
}

/// An end asked of the GUI, with the bound of its wait.
#[derive(Debug)]
pub struct GuiEnding {
    ending: Ending,
    until: Instant,
}

impl Objects for Gui {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Process = Infallible;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = GuiEnding;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

/// The post's answer, as the recording holds it.
const fn posted(posted: Posted) -> MenuPosted {
    match posted {
        Posted::Taken => MenuPosted::Taken,
        Posted::Ended => MenuPosted::Ended,
    }
}

impl MenuApi for Gui {
    fn show(&mut self, at: &MenuAt) -> Result<MenuPosted, Infallible> {
        let at = match at {
            MenuAt::CentreOfDesktop => Placement::CentreOfDesktop,
            MenuAt::Pointer => Placement::Pointer,
        };
        Ok(posted(self.menu.show(at)))
    }

    fn end(&mut self, within: &Duration) -> Result<GuiEnding, Infallible> {
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus the exit's bound of seconds stays in the clock's range"
        )]
        let until = Instant::now() + *within;
        Ok(GuiEnding {
            ending: self.menu.end(),
            until,
        })
    }

    fn ended(&mut self, ending: &GuiEnding) -> Result<MenuEnded, Infallible> {
        Ok(match ending.ending.wait(ending.until) {
            Ended::Gone => MenuEnded::Gone,
            Ended::TimedOut => MenuEnded::TimedOut,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use verbatim_protocol::api::{MenuApi, MenuAt, MenuEnded, MenuPosted, Recorded};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;

    use super::Gui;

    /// Each of Core's posts to the GUI is written as a typed call with its
    /// answer, here over a GUI whose loop has gone: the menu's post is
    /// refused, and the end, an object of its own, is at once.
    #[test]
    fn the_guis_calls_are_written_with_their_answers() {
        let (memory, lines) = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .expect("a recorder");
        let (menu, gone) = verbatim_gui::menu();
        // The loop is dropped unrun, so the handle's posts are refused.
        drop(gone);
        let mut gui = Recorded::new(
            Gui::new(menu),
            Box::leak(Box::new(verbatim_protocol::api::InputWriter::new(lines))),
        );
        assert_eq!(gui.show(&MenuAt::Pointer), Ok(MenuPosted::Ended));
        let Ok(ending) = gui.end(&Duration::from_secs(2));
        assert_eq!(gui.ended(&ending), Ok(MenuEnded::Gone));
        drop(ending);
        let written: Vec<String> = memory
            .written(&verbatim_protocol::api::Lines)
            .expect("the lines")
            .into_iter()
            .map(|(kind, text)| format!("{kind} {text}"))
            .collect();
        assert_eq!(
            written,
            [
                r#"typed {"menu":{"show":{"at":"pointer"}}}"#,
                r#"returned {"call":3,"answer":"ended"}"#,
                r#"typed {"menu":{"end":{"within":{"secs":2,"nanos":0}}}}"#,
                r#"returned {"call":5,"answer":"o1.1"}"#,
                r#"typed {"menu":{"ended":{"ending":"o1.1"}}}"#,
                r#"returned {"call":7,"answer":"gone"}"#,
                r#"release {"object":"o1.1"}"#,
            ]
        );
    }
}
