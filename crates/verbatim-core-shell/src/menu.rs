//! The GUI's menu as Core's shell calls it: [`MenuApi`] over the GUI's
//! handle, so that each post and the wait for the GUI's end is recorded
//! through `Recorded` and answered by the replay from the log
//! (`docs/design/recording.md`, "The replay build's amendment"). The GUI's
//! own drawing is not replayed.

use std::convert::Infallible;
use std::time::{Duration, Instant};

use verbatim_gui::{Ended, Ending, MenuHandle, Placement, Posted};
use verbatim_recording::api::{MenuApi, MenuAt, MenuEnded, MenuPosted, Objects};

/// The GUI's handle, with the end it was asked for.
#[derive(Debug)]
pub struct Gui {
    menu: MenuHandle,
    shutdown: Shutdown,
}

/// Where the GUI's end stands.
#[derive(Debug)]
enum Shutdown {
    /// No end has been asked for, or its wait has been made.
    Unasked,
    /// An end was asked for, to be waited for until `until`.
    Asked { ending: Ending, until: Instant },
}

impl Gui {
    /// The GUI behind `menu`, asked for no end.
    #[must_use]
    pub const fn new(menu: MenuHandle) -> Self {
        Self {
            menu,
            shutdown: Shutdown::Unasked,
        }
    }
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

    fn end(&mut self, within: &Duration) -> Result<(), Infallible> {
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "a clock reading plus the exit's bound of seconds stays in the clock's range"
        )]
        let until = Instant::now() + *within;
        self.shutdown = Shutdown::Asked {
            ending: self.menu.end(),
            until,
        };
        Ok(())
    }

    fn ended(&mut self) -> Result<MenuEnded, Infallible> {
        Ok(
            match std::mem::replace(&mut self.shutdown, Shutdown::Unasked) {
                Shutdown::Unasked => MenuEnded::Unasked,
                Shutdown::Asked { ending, until } => match ending.wait(until) {
                    Ended::Gone => MenuEnded::Gone,
                    Ended::TimedOut => MenuEnded::TimedOut,
                },
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use verbatim_recording::api::{MenuApi, MenuAt, MenuEnded, MenuPosted, Recorded};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;

    use super::Gui;

    /// Each of Core's posts to the GUI is written as a typed call with its
    /// answer, here over a GUI whose loop has gone: the menu's post is
    /// refused, the end is at once, and a second wait has no end asked.
    #[test]
    fn the_guis_calls_are_written_with_their_answers() {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .expect("a recorder");
        let (menu, gone) = verbatim_gui::menu();
        // The loop is dropped unrun, so the handle's posts are refused.
        drop(gone);
        let mut gui = Recorded::new(Gui::new(menu), memory.recorder);
        assert_eq!(gui.show(&MenuAt::Pointer), Ok(MenuPosted::Ended));
        assert_eq!(gui.end(&Duration::from_secs(2)), Ok(()));
        assert_eq!(gui.ended(), Ok(MenuEnded::Gone));
        assert_eq!(gui.ended(), Ok(MenuEnded::Unasked));
        let written: Vec<String> = memory
            .written()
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
                r#"returned {"call":5,"answer":null}"#,
                r#"typed {"menu":{"ended":{}}}"#,
                r#"returned {"call":7,"answer":"gone"}"#,
                r#"typed {"menu":{"ended":{}}}"#,
                r#"returned {"call":9,"answer":"unasked"}"#,
            ]
        );
    }
}
