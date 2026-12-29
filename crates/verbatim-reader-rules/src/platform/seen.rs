//! A window as the rules of the job a platform runs have it seen, and the
//! interface they say it is read through. The class is worked out where the
//! window is read and handed on, so that no caller judges it again.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category};
use verbatim_model::class::Class;
use verbatim_model::{Backend, WindowHandle};
use verbatim_rule_matcher::{
    Answer, EarlyEvent, EarlyWindow, Near, OpenWindow, RawWindow, SeenClass, WindowJudge,
    WindowOutcome, is_of,
};
use verbatim_rule_types::{
    Applications, EarlyRefusal, ForPrograms, ProgramName, WindowRule, WindowRules,
};

use super::composed::{Apis, Platform};
use super::{Ancestor, Call, CallError, Read, WindowNow, Windows as _};
use crate::event::About;
use crate::node::top;

/// A window as read now, with the class the rules have it seen as, which only
/// [`Platform`] makes.
#[derive(Clone, Debug)]
pub struct SeenWindow {
    /// Its handle.
    pub handle: WindowHandle,
    /// What Windows says of it.
    pub now: WindowNow,
    class: SeenClass,
}

impl SeenWindow {
    /// The class it is seen as.
    #[must_use]
    pub const fn class(&self) -> &SeenClass {
        &self.class
    }
}

/// What the class of a window kept from an earlier step is worked out from,
/// with no call, by the rules of the step that asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealClass {
    /// Its real class.
    pub class: Class,
    /// Its control id, 0 for a window with none.
    pub control_id: i32,
}

impl RealClass {
    const fn raw(&self) -> RawWindow<'_> {
        RawWindow {
            class: &self.class,
            control_id: Some(self.control_id),
        }
    }
}

impl WindowNow {
    const fn raw(&self) -> RawWindow<'_> {
        RawWindow {
            class: &self.class,
            control_id: Some(self.control_id),
        }
    }
}

/// The judge of `rules` on a window of the program `name`.
fn judge<'r>(
    rules: &'r WindowRules,
    name: Option<&'r ProgramName>,
) -> WindowJudge<'r, impl Iterator<Item = &'r WindowRule> + Clone> {
    WindowJudge {
        rules: rules.of(name),
        // Neither is read yet, and a rule that names one is refused as its
        // file is loaded (`Core::supported`).
        windows_build: Answer::Unreadable,
        version: None,
    }
}

/// How far the walk to an event's window has come.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Walked {
    /// It is not begun.
    NotYet,
    /// It found this window.
    To(WindowHandle),
    /// There is none.
    ToNone,
    /// It failed.
    Failed,
}

/// A window beside the judged one, `None` before it is read.
const fn near(read: Option<&Option<WindowNow>>) -> Near<'_> {
    match read {
        None => Near::NotAsked,
        Some(None) => Near::None,
        Some(Some(window)) => Near::Is(window.raw()),
    }
}

/// A question no reader can answer, which `Core::supported` lets no rule ask.
fn unanswerable(open: OpenWindow) -> CallError {
    log::defect!(
        Category::Events,
        ?open,
        "a rule on a window asks what no reader reads"
    );
    CallError::Defect
}

impl<A: Apis> Platform<A> {
    /// The rules of the job it runs.
    fn job_rules(&self) -> Call<Arc<WindowRules>> {
        let Some(rules) = self.rules() else {
            log::defect!(
                Category::Events,
                "a window was judged by a job that brought no rules"
            );
            return Err(CallError::Defect);
        };
        Ok(Arc::clone(rules))
    }

    /// The name of the program `window` is of, whose rules judge it, as NVDA
    /// asks the module of the window's own process (`UIAHandler/__init__.py`
    /// `_isUIAWindowHelper`): `None` for one with none, which the rules for
    /// every program judge.
    fn owner_of(&mut self, window: &WindowNow) -> Read<Option<ProgramName>> {
        let program = self.program(window.program)?;
        Ok(program.and_then(|program| program.name.read().cloned()))
    }

    /// The class that a window of the program `name`, whose real class was read
    /// before, is seen as.
    ///
    /// # Errors
    ///
    /// [`CallError::Defect`] alone.
    pub(crate) fn seen_class(
        &self,
        real: &RealClass,
        name: Option<&ProgramName>,
    ) -> Call<SeenClass> {
        match judge(self.job_rules()?.as_ref(), name).seen(real.raw()) {
            WindowOutcome::Judged(class) => Ok(class),
            WindowOutcome::Open(open) => Err(unanswerable(open)),
        }
    }

    /// `window` with the class it is seen as, `None` for one that does not
    /// exist.
    ///
    /// # Errors
    ///
    /// A replay's miss, and [`CallError::Defect`].
    pub(crate) fn seen_window(&mut self, window: WindowHandle) -> Call<Option<SeenWindow>> {
        let Some(now) = self.window(window)? else {
            return Ok(None);
        };
        let rules = self.job_rules()?;
        let name = self.owner_of(&now)?;
        match judge(&rules, name.as_ref()).seen(now.raw()) {
            WindowOutcome::Judged(class) => Ok(Some(SeenWindow {
                handle: window,
                now,
                class,
            })),
            WindowOutcome::Open(open) => Err(unanswerable(open)),
        }
    }

    /// The interface the rules say `window` is read through, `None` where none
    /// says it and its provider is to be asked. Its parent and its top-level
    /// window are read only for a rule that is still possible and names one.
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn backend_by_rules(&mut self, window: &SeenWindow) -> Call<Option<Backend>> {
        let rules = self.job_rules()?;
        let name = self.owner_of(&window.now)?;
        let judge = judge(&rules, name.as_ref());
        let raw = window.now.raw();
        self.beside(window, |parent, top_level| {
            judge.backend(raw, window.class(), parent, top_level)
        })
    }

    /// Whether one of `refusals` refuses the event `about`, whose window
    /// `walked` found. The refusals for one program judge the windows it owns,
    /// as its rules on windows do, and an event in no window by the event's own
    /// program. Nothing is read of the window unless a refusal is still possible.
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn refuses(
        &mut self,
        refusals: &[ForPrograms<EarlyRefusal>],
        about: &About,
        walked: Walked,
    ) -> Call<bool> {
        let Some(happened) = about.happened() else {
            return Ok(false);
        };
        let mut possible: Vec<_> = refusals
            .iter()
            .filter(|refusal| is_of(&refusal.rule.rule, &happened))
            .collect();
        if possible.is_empty() {
            return Ok(false);
        }
        let rules = self.job_rules()?;
        let texts = about.early_texts();
        let event = EarlyEvent {
            happened: &happened,
            window: EarlyWindow::NotAsked,
            texts: &texts,
        };
        // By what the event brought alone, whose program is not known before
        // its window is.
        let mut is_refused = false;
        possible.retain(|refusal| {
            let rule = std::iter::once(&refusal.rule);
            match judge(&rules, None).refusal(event, rule) {
                WindowOutcome::Judged(None) => false,
                WindowOutcome::Judged(Some(_)) => {
                    is_refused |= refusal.programs == Applications::Any;
                    true
                }
                WindowOutcome::Open(_) => true,
            }
        });
        if is_refused || possible.is_empty() {
            return Ok(is_refused);
        }
        let seen = match walked {
            Walked::NotYet => return Ok(false),
            Walked::To(window) => self.seen_window(window)?,
            Walked::ToNone | Walked::Failed => None,
        };
        let name = if let Some(seen) = &seen {
            self.owner_of(&seen.now)?
        } else {
            let program = about.program.as_ref();
            program.and_then(|program| program.name.read().cloned())
        };
        let judge = judge(&rules, name.as_ref());
        let of_program = || {
            let possible = possible.iter();
            let possible = possible.filter(|refusal| refusal.programs.include(name.as_ref()));
            possible.map(|refusal| &refusal.rule)
        };
        let Some(seen) = &seen else {
            let window = match walked {
                Walked::ToNone => EarlyWindow::None,
                Walked::NotYet | Walked::To(_) | Walked::Failed => EarlyWindow::Unreadable,
            };
            return match judge.refusal(EarlyEvent { window, ..event }, of_program()) {
                WindowOutcome::Judged(refusal) => Ok(refusal.is_some()),
                WindowOutcome::Open(open) => Err(unanswerable(open)),
            };
        };
        self.beside(seen, |parent, top_level| {
            let window = EarlyWindow::Seen {
                window: seen.now.raw(),
                class: seen.class(),
                parent,
                top_level,
            };
            match judge.refusal(EarlyEvent { window, ..event }, of_program()) {
                WindowOutcome::Judged(refusal) => WindowOutcome::Judged(refusal.is_some()),
                WindowOutcome::Open(open) => WindowOutcome::Open(open),
            }
        })
    }

    /// What `judged` says of `window`, given the windows beside it, each read
    /// only once it asks for it.
    fn beside<T>(
        &mut self,
        window: &SeenWindow,
        judged: impl Fn(Near<'_>, Near<'_>) -> WindowOutcome<T>,
    ) -> Call<T> {
        let (mut parent, mut top_level) = (None, None);
        loop {
            match judged(near(parent.as_ref()), near(top_level.as_ref())) {
                WindowOutcome::Judged(judged) => return Ok(judged),
                WindowOutcome::Open(open) if open.parent && parent.is_none() => {
                    let above = self.ancestor(window.handle, Ancestor::Parent)?;
                    parent = Some(self.if_there(above)?);
                }
                WindowOutcome::Open(open) if open.top_level && top_level.is_none() => {
                    let above = top(self, window.handle, Ancestor::Root)?;
                    top_level = Some(self.if_there(above)?);
                }
                WindowOutcome::Open(open) => return Err(unanswerable(open)),
            }
        }
    }

    /// `window` as read now, `None` for none, or one gone since.
    fn if_there(&mut self, window: Option<WindowHandle>) -> Read<Option<WindowNow>> {
        window.map_or(Ok(None), |window| self.window(window))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::class::Class;
    use verbatim_model::window::ServingProcess;
    use verbatim_model::{Backend, Pid, WindowHandle};
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};

    use super::{Ancestor, WindowNow};
    use crate::node::AnswerPrograms;
    use crate::scripted::rules::rules_of;
    use crate::scripted::{Scripted, scripted, scripted_listener, window_now};

    const WINDOW: WindowHandle = WindowHandle::of::<31>();
    const PARENT: WindowHandle = WindowHandle::of::<30>();

    fn of(class: &str) -> WindowNow {
        WindowNow {
            class: Class::of(class),
            ..window_now()
        }
    }

    fn chosen(platform: &mut Scripted) -> Option<Backend> {
        let judged = crate::node::judged(platform, WINDOW);
        judged.expect("judged").expect("a window").1
    }

    /// The listener judges a window by the rules for its program; one whose
    /// program has no name, by those for every program alone.
    #[test]
    fn the_listener_judges_a_window_by_its_programs_rules() {
        const EVERY: &str = r#"
applications = "any"
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Pear"
[window-rules.action]
read-with = "msaa"
"#;
        const WORD: &str = r#"
applications = ["winword"]
[[window-rules]]
id = "b"
[window-rules.match]
window-class = ["Fruit", "Pear"]
[window-rules.action]
read-with = "uia"
"#;
        let pid = Pid::of::<8120>();
        let run = |name| Program {
            key: ProcessKey::Run(ProcessRun { pid, created: 1 }),
            name: AppName::of(name),
        };
        for (name, class, backend) in [
            ("WinWord", "Fruit", Some(Backend::Uia)),
            ("WinWord", "Pear", Some(Backend::Uia)),
            ("notepad", "Fruit", None),
            ("notepad", "Pear", Some(Backend::Msaa)),
            ("", "Fruit", None),
            ("", "Pear", Some(Backend::Msaa)),
        ] {
            let mut platform = scripted_listener();
            let known = AnswerPrograms::seeded(pid, Some(run(name)));
            platform.judge_by(rules_of(&[EVERY, WORD]), known);
            platform.world().window(WINDOW, Some(of(class)));
            let read = chosen(&mut platform);
            assert_eq!(read, backend, "{class} of {name}");
        }
    }

    /// Every reader judges a console's window by the rules for the program that
    /// owns it, its client, whose name is read once. A rule for the host that
    /// serves it, which an outpost knows from its start, judges no such window.
    #[test]
    fn every_reader_judges_a_console_by_its_clients_rules() {
        let (host, client) = (Pid::of::<70>(), Pid::of::<71>());
        let run = |pid, name| Program {
            key: ProcessKey::Run(ProcessRun { pid, created: 1 }),
            name: AppName::of(name),
        };
        let rules = |program: &str| {
            let text = format!(
                r#"
applications = ["{program}"]
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "ConsoleWindowClass"
[window-rules.action]
read-with = "msaa"
"#
            );
            rules_of(&[&text])
        };
        for (named, backend) in [("cmd", Some(Backend::Msaa)), ("conhost", None)] {
            for mut platform in [scripted(), scripted_listener()] {
                let known = AnswerPrograms::seeded(host, Some(run(host, "conhost")));
                platform.judge_by(rules(named), known);
                let console = WindowNow {
                    process: ServingProcess::Process(host),
                    program: client,
                    ..of("ConsoleWindowClass")
                };
                let world = platform.world();
                world.window(WINDOW, Some(console));
                world.program(client, Some(run(client, "cmd")));
                assert_eq!(chosen(&mut platform), backend, "{named} in {platform:?}");
                assert!(platform.world().done(), "{platform:?}");
            }
        }
    }

    /// A window's parent is read only while a rule that names it can still apply.
    #[test]
    fn only_a_rule_still_possible_has_anything_read_for_it() {
        const IN_BASKET: &str = r#"
applications = "any"
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Fruit"
parent-window-class = "Basket"
[window-rules.action]
read-with = "uia"
"#;
        for (class, parent, backend) in [
            ("Pear", None, None),
            ("Fruit", Some("Basket"), Some(Backend::Uia)),
            ("Fruit", Some("Box"), None),
        ] {
            let mut platform = scripted_listener();
            let known = AnswerPrograms::seeded(Pid::of::<8120>(), None);
            platform.judge_by(rules_of(&[IN_BASKET]), known);
            platform.world().window(WINDOW, Some(of(class)));
            if let Some(parent) = parent {
                let world = platform.world();
                world.ancestor(WINDOW, Ancestor::Parent, Some(PARENT));
                world.window(PARENT, Some(of(parent)));
            }
            let read = chosen(&mut platform);
            assert_eq!(read, backend, "{class} in {parent:?}");
            assert!(platform.world().done(), "{platform:?}");
        }
    }
}
