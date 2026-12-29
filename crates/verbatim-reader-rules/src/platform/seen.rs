//! A window as the rules of the job a platform runs have it seen, and the
//! interface they say it is read through. The class is worked out where the
//! window is read and handed on, so that no caller judges it again.

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category};
use verbatim_model::class::Class;
use verbatim_model::{Backend, WindowHandle};
use verbatim_rule_matcher::{
    Answer, EarlyEvent, EarlyWindow, Near, OpenWindow, RawWindow, SeenClass, WindowJudge,
    WindowOutcome, is_of,
};
use verbatim_rule_types::{Applications, ProgramName, WindowRule};

use super::composed::{Apis, Platform};
use super::{Ancestor, Call, CallError, Read, WindowNow, Windows as _};
use crate::event::About;
use crate::node::{AnswerPrograms, top};
use crate::run::HeldRules;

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
    rules: &'r HeldRules,
    name: Option<&'r ProgramName>,
) -> WindowJudge<'r, impl Iterator<Item = &'r WindowRule> + Clone> {
    WindowJudge {
        rules: rules.windows(name),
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
    fn job_rules(&self) -> Call<HeldRules> {
        let Some(rules) = self.rules() else {
            log::defect!(
                Category::Events,
                "a window was judged by a job that brought no rules"
            );
            return Err(CallError::Defect);
        };
        Ok(rules.clone())
    }

    /// The name of the program `window` is of, by which the listener's rules
    /// are narrowed: `None`, with nothing read, where no rule asks for one,
    /// and for a program with none, which the rules for every program judge.
    fn judged_program(
        &mut self,
        programs: &mut AnswerPrograms,
        rules: &HeldRules,
        window: &WindowNow,
    ) -> Read<Option<ProgramName>> {
        if !rules.names_programs() {
            return Ok(None);
        }
        self.program_of(programs, window)
    }

    /// The name of the program `window` is of, `None` for one with none.
    fn program_of(
        &mut self,
        programs: &mut AnswerPrograms,
        window: &WindowNow,
    ) -> Read<Option<ProgramName>> {
        let program = programs.program(self, window.program)?;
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
        match judge(&self.job_rules()?, name).seen(real.raw()) {
            WindowOutcome::Judged(class) => Ok(class),
            WindowOutcome::Open(open) => Err(unanswerable(open)),
        }
    }

    /// `window` with the class it is seen as, `None` for one that does not
    /// exist. Its program is read by `programs`, the answer's own.
    ///
    /// # Errors
    ///
    /// A replay's miss, and [`CallError::Defect`].
    pub(crate) fn seen_window(
        &mut self,
        programs: &mut AnswerPrograms,
        window: WindowHandle,
    ) -> Call<Option<SeenWindow>> {
        let Some(now) = self.window(window)? else {
            return Ok(None);
        };
        let rules = self.job_rules()?;
        let name = self.judged_program(programs, &rules, &now)?;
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
    pub(crate) fn backend_by_rules(
        &mut self,
        programs: &mut AnswerPrograms,
        window: &SeenWindow,
    ) -> Call<Option<Backend>> {
        let rules = self.job_rules()?;
        let name = self.judged_program(programs, &rules, &window.now)?;
        let judge = judge(&rules, name.as_ref());
        let raw = window.now.raw();
        self.beside(window, |parent, top_level| {
            judge.backend(raw, window.class(), parent, top_level)
        })
    }

    /// Whether one of the job's refusals refuses the event `about`, whose window
    /// `walked` found. Of the window, and of its program, only what a refusal
    /// still possible asks for is read.
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn refuses(
        &mut self,
        programs: &mut AnswerPrograms,
        about: &About,
        walked: Walked,
    ) -> Call<bool> {
        let held = self.job_rules()?;
        let HeldRules::Listener(rules) = &held else {
            return Ok(false);
        };
        let Some(happened) = about.happened() else {
            return Ok(false);
        };
        let refusals = rules.refusals.iter();
        let mut possible: Vec<_> = refusals
            .filter(|refusal| is_of(&refusal.rule.rule, &happened))
            .collect();
        if possible.is_empty() {
            return Ok(false);
        }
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
            match judge(&held, None).refusal(event, rule) {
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
            Walked::To(window) => self.seen_window(programs, window)?,
            Walked::ToNone | Walked::Failed => None,
        };
        let names_programs = possible
            .iter()
            .any(|refusal| refusal.programs != Applications::Any);
        let name = match &seen {
            Some(seen) if names_programs => self.program_of(programs, &seen.now)?,
            Some(_) => None,
            None => {
                let program = about.program.as_ref();
                program.and_then(|program| program.name.read().cloned())
            }
        };
        let judge = judge(&held, name.as_ref());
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
    use verbatim_model::{Backend, Pid, WindowHandle};
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};

    use super::{Ancestor, AnswerPrograms, HeldRules, WindowNow};
    use crate::scripted::rules::listener_rules_of;
    use crate::scripted::{Scripted, scripted_listener, window_now};

    const WINDOW: WindowHandle = WindowHandle::of::<31>();
    const PARENT: WindowHandle = WindowHandle::of::<30>();

    fn of(class: &str) -> WindowNow {
        WindowNow {
            class: Class::of(class),
            ..window_now()
        }
    }

    fn chosen(platform: &mut Scripted, programs: &mut AnswerPrograms) -> Option<Backend> {
        let judged = crate::node::judged(platform, programs, WINDOW);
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
            platform.judge_by(HeldRules::Listener(listener_rules_of(&[EVERY, WORD])));
            platform.world().window(WINDOW, Some(of(class)));
            let mut programs = AnswerPrograms::seeded(pid, Some(run(name)));
            let read = chosen(&mut platform, &mut programs);
            assert_eq!(read, backend, "{class} of {name}");
        }
    }

    /// With no rule for one program, no program is read; and a window's parent
    /// is read only while a rule that names it can still apply.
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
            platform.judge_by(HeldRules::Listener(listener_rules_of(&[IN_BASKET])));
            platform.world().window(WINDOW, Some(of(class)));
            if let Some(parent) = parent {
                let world = platform.world();
                world.ancestor(WINDOW, Ancestor::Parent, Some(PARENT));
                world.window(PARENT, Some(of(parent)));
            }
            let read = chosen(&mut platform, &mut AnswerPrograms::default());
            assert_eq!(read, backend, "{class} in {parent:?}");
            assert!(platform.world().done(), "{platform:?}");
        }
    }
}
