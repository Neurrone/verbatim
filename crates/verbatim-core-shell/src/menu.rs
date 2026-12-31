//! The GUI's end as Core's shell asks for it and waits for it: [`MenuApi`] over the
//! GUI's handle, recorded through `Recorded` and answered by the replay from the log.
//! And what the log says of what the GUI was told too late.

use std::convert::Infallible;
use std::time::{Duration, Instant};

use verbatim_config::gui::{MenuEnded, ToGui};
use verbatim_gui::{Ending, MenuHandle};
use verbatim_windows_calls::api::{MenuApi, MenuObjects, Misses};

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

impl MenuApi for Gui {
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
        Ok(ending.ending.wait(ending.until))
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use verbatim_config::gui::MenuEnded;
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;
    use verbatim_windows_calls::api::{MenuApi, Recorded};

    use super::Gui;

    /// The GUI's end and the wait for it are each written as a typed call with its
    /// answer, here over a GUI whose loop has gone: the end, an object of its own, is
    /// at once.
    #[test]
    fn the_guis_end_is_written_with_its_answers() {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .expect("a recorder");
        let (menu, gone) = verbatim_gui::menu();
        // The loop is dropped unrun, so the GUI is gone at once.
        drop(gone);
        let mut gui = Recorded::new(Gui::new(menu), memory.recorder);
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
                r#"typed ["menu end",{"secs":2,"nanos":0}]"#,
                r#"returned [3,"o1.1"]"#,
                r#"typed ["menu ended","o1.1"]"#,
                r#"returned [5,"gone"]"#,
                r#"release {"reference":"r1.1","object":"o1.1"}"#,
                "released 7",
            ]
        );
    }
}
