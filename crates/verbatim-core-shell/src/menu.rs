//! The GUI's menu as Core's shell calls it: [`MenuApi`] over the GUI's
//! handle, so that each post and the wait for the GUI's end is recorded
//! through `Recorded` and answered by the replay from the log. The GUI's
//! own drawing is not replayed.

use std::convert::Infallible;
use std::time::{Duration, Instant};

use verbatim_config::dialog::{MenuAt, ToDialog, ToGui};
use verbatim_gui::{Ended, Ending, MenuHandle, Posted};
use verbatim_windows_calls::api::{MenuApi, MenuEnded, MenuObjects, MenuPosted, Misses};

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

impl Misses for Gui {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for Gui {}

impl MenuObjects for Gui {
    type Ending = GuiEnding;
}

/// What the log says of `told` where the GUI had ended.
#[must_use]
pub const fn told_too_late(told: &ToGui) -> &'static str {
    match told {
        ToGui::Menu(_) => "Verbatim's menu was asked for after the GUI ended",
        ToGui::Dialog(_) => "the settings dialog was told something after the GUI ended",
    }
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
        Ok(posted(self.menu.tell(ToGui::Menu(*at))))
    }

    fn tell(&mut self, told: &Box<ToDialog>) -> Result<MenuPosted, Infallible> {
        Ok(posted(self.menu.tell(ToGui::Dialog(told.clone()))))
    }

    fn end(&mut self, within: &Duration) -> Result<GuiEnding, Infallible> {
        #[expect(
            clippy::arithmetic_side_effects,
            clippy::disallowed_methods,
            reason = "it bounds a wait at Core's exit, after the last step; a clock reading plus the exit's bound of seconds stays in the clock's range"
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

    use verbatim_config::dialog::{ChangeNumber, MenuAt, Shown, ToDialog};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;
    use verbatim_windows_calls::api::{MenuApi, MenuEnded, MenuPosted, Recorded};

    use super::Gui;

    /// Each of Core's posts to the GUI is written as a typed call with its
    /// answer, here over a GUI whose loop has gone: the menu's post is
    /// refused, and the end, an object of its own, is at once.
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
        let told = Box::new(ToDialog::Answer {
            number: ChangeNumber(std::num::NonZeroU64::MIN),
            shown: Shown {
                values: Vec::new(),
                choices: Vec::new(),
                synthesizer: None,
            },
            problems: Vec::new(),
        });
        assert_eq!(gui.tell(&told), Ok(MenuPosted::Ended));
        let Ok(ending) = gui.end(&Duration::from_secs(2));
        assert_eq!(gui.ended(&ending), Ok(MenuEnded::Gone));
        drop(ending);
        let written: Vec<String> = memory
            .written()
            .expect("the lines")
            .into_iter()
            .map(|(kind, text)| format!("{kind} {text}"))
            .collect();
        assert_eq!(
            written,
            [
                r#"typed ["menu show","pointer"]"#,
                r#"returned [3,"ended"]"#,
                r#"typed ["menu tell",{"Answer":{"number":1,"shown":{"values":[],"choices":[],"synthesizer":null},"problems":[]}}]"#,
                r#"returned [5,"ended"]"#,
                r#"typed ["menu end",{"secs":2,"nanos":0}]"#,
                r#"returned [7,"o1.1"]"#,
                r#"typed ["menu ended","o1.1"]"#,
                r#"returned [9,"gone"]"#,
                r#"release {"reference":"r1.1","object":"o1.1"}"#,
            ]
        );
    }
}
