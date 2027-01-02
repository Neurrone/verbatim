//! A window as the rules of the job a platform runs have it seen, and the
//! interface they say it is read through. The class is worked out where the
//! window is read and handed on, so that no caller judges it again.

use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::class::Class;
use verbatim_model::window::RawWindow;
use verbatim_model::{Backend, WindowHandle};
use verbatim_rule_matcher::{
    Answer, EarlyEvent, EarlyWindow, KnownWindow, Near, OpenWindow, SeenClass, WindowJudge,
    WindowOutcome, is_of,
};
use verbatim_rule_matcher::{Answer as FactAnswer, Happened};
use verbatim_rule_types::{
    Applications, EarlyRefusal, ForPrograms, FurtherName, Matcher, ProgramName, WindowFact,
    WindowRule, WindowRules,
};
use verbatim_rule_types::{EarlyText, Named};

use super::composed::{Apis, Platform};
use super::{Ancestor, Call, CallError};
use crate::event::{About, DesktopSaid, RefusedBy};
use verbatim_window_facts::{Read, WindowNow, Windows as _, top};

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

/// The judge of `rules` on a window of the program `name`.
fn judge<'r>(
    rules: &'r WindowRules,
    name: Option<&'r ProgramName>,
) -> WindowJudge<'r, impl Iterator<Item = &'r WindowRule> + Clone> {
    WindowJudge {
        rules: rules.of(name),
        windows_build: rules.windows_build.map_or(Answer::Unreadable, Answer::Is),
        version: None,
    }
}

/// Whether `rule` says how a window is read, and names its program's version.
fn reads_by_version(rule: &WindowRule) -> bool {
    fn names(when: &Matcher<WindowFact>) -> bool {
        match when {
            Matcher::Fact(fact) => {
                matches!(fact, WindowFact::Further(fact)
                    if fact.name() == FurtherName::ApplicationVersion)
            }
            Matcher::All(all) | Matcher::Any(all) => all.iter().any(names),
            Matcher::Not(one) => names(one),
        }
    }
    match rule {
        WindowRule::ReadWith { when, .. } => names(when),
        WindowRule::TakePart { .. } | WindowRule::Rename { .. } => false,
    }
}

/// Whether nothing but the version is still to be told.
const fn waits_for_version(open: OpenWindow) -> bool {
    open.version && !open.parent && !open.top_level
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
        Some(Some(window)) => Near::Is(KnownWindow::Read(&window.raw)),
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
        real: &RawWindow,
        name: Option<&ProgramName>,
    ) -> Call<SeenClass> {
        match judge(self.job_rules()?.as_ref(), name).seen(KnownWindow::Read(real)) {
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
        self.seen_as(window, now).map(Some)
    }

    /// `window`, read before as `now`, with the class it is seen as.
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn seen_as(&mut self, window: WindowHandle, now: WindowNow) -> Call<SeenWindow> {
        let rules = self.job_rules()?;
        let name = self.owner_of(&now)?;
        match judge(&rules, name.as_ref()).seen(KnownWindow::Read(&now.raw)) {
            WindowOutcome::Judged(class) => Ok(SeenWindow {
                handle: window,
                now,
                class,
            }),
            WindowOutcome::Open(open) => Err(unanswerable(open)),
        }
    }

    /// The interface the rules say `window` is read through, `None` where none
    /// says it and its provider is to be probed. Its parent and its top-level
    /// window are read only for a rule that is still possible and names one. One
    /// that waits for the version of the window's program says nothing here: the
    /// probe judges it ([`Self::backend_by_version`]).
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn backend_by_rules(&mut self, window: &SeenWindow) -> Call<Option<Backend>> {
        let rules = self.job_rules()?;
        let name = self.owner_of(&window.now)?;
        let judge = judge(&rules, name.as_ref());
        let raw = KnownWindow::Read(&window.now.raw);
        self.beside(window, |parent, top_level| {
            match judge.backend(raw, window.class(), parent, top_level) {
                WindowOutcome::Open(open) if waits_for_version(open) => WindowOutcome::Judged(None),
                outcome @ (WindowOutcome::Judged(_) | WindowOutcome::Open(_)) => outcome,
            }
        })
    }

    /// The interface the rules say `window` is read through, given the version of
    /// its program, `None` where no rule that names one is still possible without
    /// it, or none says it even so. Nothing is read for a rule that names no
    /// version, since [`Self::backend_by_rules`] judged those.
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn backend_by_version(&mut self, window: &SeenWindow) -> Call<Option<Backend>> {
        let rules = self.job_rules()?;
        let program = self.program(window.now.program)?;
        let name = program.as_ref().and_then(|program| program.name.read());
        let judge = judge(&rules, name);
        let by_version = judge.rules.clone().filter(|rule| reads_by_version(rule));
        if by_version.clone().next().is_none() {
            return Ok(None);
        }
        let raw = KnownWindow::Read(&window.now.raw);
        let waiting = WindowJudge {
            rules: by_version,
            windows_build: judge.windows_build,
            version: None,
        };
        let waits = self.beside(window, |parent, top_level| {
            match waiting.backend(raw, window.class(), parent, top_level) {
                WindowOutcome::Judged(_) => WindowOutcome::Judged(false),
                WindowOutcome::Open(open) if waits_for_version(open) => WindowOutcome::Judged(true),
                WindowOutcome::Open(open) => WindowOutcome::Open(open),
            }
        })?;
        if !waits {
            return Ok(None);
        }
        let version = match program.as_ref().and_then(|program| program.key.run()) {
            Some(run) => self.version(run)?,
            None => Answer::Unreadable,
        };
        let judge = WindowJudge {
            version: Some(&version),
            ..judge
        };
        self.beside(window, |parent, top_level| {
            judge.backend(raw, window.class(), parent, top_level)
        })
    }

    /// The one of `refusals` that refuses the event `about`, whose window
    /// `walked` found, `None` where none does; the log then says which. The refusals for one program judge
    /// the windows it owns, as its rules on windows do, and an event in no window by
    /// the event's own program. Nothing is read of the window unless a refusal is
    /// still possible.
    ///
    /// # Errors
    ///
    /// As [`Self::seen_window`]'s.
    pub(crate) fn refuses(
        &mut self,
        refusals: &[ForPrograms<EarlyRefusal>],
        about: &About<DesktopSaid>,
        walked: Walked,
    ) -> Call<Option<RefusedBy>> {
        let Some(happened) = about.happened() else {
            return Ok(None);
        };
        let mut possible: Vec<_> = refusals
            .iter()
            .filter(|refusal| is_of(&refusal.rule.rule, &happened))
            .collect();
        if possible.is_empty() {
            return Ok(None);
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
        let mut refused_by = None;
        possible.retain(|refusal| {
            let rule = std::iter::once(&refusal.rule);
            match judge(&rules, None).refusal(event, rule) {
                WindowOutcome::Judged(None) => false,
                WindowOutcome::Judged(Some(by)) => {
                    if refusal.programs == Applications::Any {
                        refused_by.get_or_insert(by);
                    }
                    true
                }
                WindowOutcome::Open(_) => true,
            }
        });
        if let Some(by) = refused_by {
            log_refusal(by, &happened, None, &texts);
            return Ok(Some(RefusedBy::of(by)));
        }
        if possible.is_empty() {
            return Ok(None);
        }
        let seen = match walked {
            Walked::NotYet => return Ok(None),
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
                WindowOutcome::Judged(refusal) => {
                    if let Some(by) = refusal {
                        log_refusal(by, &happened, None, &texts);
                    }
                    Ok(refusal.map(RefusedBy::of))
                }
                WindowOutcome::Open(open) => Err(unanswerable(open)),
            };
        };
        let refusal = self.beside(seen, |parent, top_level| {
            let window = EarlyWindow::Seen {
                window: KnownWindow::Read(&seen.now.raw),
                class: seen.class(),
                parent,
                top_level,
            };
            judge.refusal(EarlyEvent { window, ..event }, of_program())
        })?;
        if let Some(by) = refusal {
            let class = &seen.now.raw.class;
            log_refusal(by, &happened, Some((seen.handle, class)), &texts);
        }
        Ok(refusal.map(RefusedBy::of))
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

/// Logs that `refusal` refuses the event that `happened` in `window`, given with its
/// class, by which and the element's texts it was judged, as far as read: Core is never
/// told of such an event, so this alone names the rule. It makes no call, and formats
/// and copies nothing unless the routine detail of [`Category::Events`] is switched on,
/// which the level `debug` alone does not do, since the hook's thread writes it too, once
/// for each event of a flood; as every line, it is then queued and never waited for.
pub fn log_refusal(
    refusal: &Named<EarlyRefusal>,
    happened: &Happened,
    window: Option<(WindowHandle, &Class)>,
    texts: &[(EarlyText, FactAnswer<Option<String>>)],
) {
    let (window, class) = window.unzip();
    log::debug!(
        Category::Events,
        module = refusal.module.as_str(),
        rule = refusal.id.as_str(),
        ?happened,
        ?window,
        ?class,
        ?texts,
        "a rule refuses the event before Core is told of it"
    );
}

#[cfg(test)]
mod tests {
    use verbatim_model::objects::ProviderAnswer;
    use verbatim_model::window::ServingProcess;
    use verbatim_model::{Backend, Pid, ProgramVersion, WindowHandle};
    use verbatim_protocol::peer::fixtures::raw_window;
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program, Time};
    use verbatim_window_facts::answers::AskedProvider;

    use super::Ancestor;
    use crate::node::AnswerPrograms;
    use crate::scripted::rules::rules_of;
    use crate::scripted::{Scripted, scripted, scripted_listener, window_now};
    use verbatim_window_facts::WindowNow;

    const WINDOW: WindowHandle = WindowHandle::of::<31>();
    const PARENT: WindowHandle = WindowHandle::of::<30>();

    fn of(class: &str) -> WindowNow {
        WindowNow {
            raw: raw_window(class),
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

    /// A rule that names the version is judged as the window is probed, once all
    /// else it names holds, and by the version of the window's owner, as a
    /// console's client is. The window is asked nothing that a rule decides.
    #[test]
    fn a_rule_by_version_is_judged_in_the_probe() {
        const EVERY: &str = r#"
applications = "any"
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Fruit"
[window-rules.action]
read-with = "msaa"
"#;
        const NEWER: &str = r#"
applications = ["excel"]
[[window-rules]]
id = "b"
[window-rules.match]
window-class = ["Fruit", "Pear"]
parent-window-class = "Basket"
application-version.at-least = "16"
[window-rules.action]
read-with = "uia"
"#;
        let host = Pid::of::<70>();
        let run = ProcessRun {
            pid: Pid::of::<71>(),
            created: 1,
        };
        let version = |text| Some(Ok(ProgramVersion::written(text)));
        let by_rule = ProviderAnswer::ByRule;
        // What the version read says, none where it is not read, and the probe.
        for (class, parent, version, answer) in [
            ("Fruit", "Basket", version("16.0.1"), by_rule(Backend::Uia)),
            ("Fruit", "Basket", version("15.9"), by_rule(Backend::Msaa)),
            ("Fruit", "Basket", Some(Ok(None)), by_rule(Backend::Msaa)),
            ("Fruit", "Basket", Some(Err(-1)), by_rule(Backend::Msaa)),
            ("Pear", "Basket", version("16"), by_rule(Backend::Uia)),
            ("Pear", "Basket", version("15"), ProviderAnswer::NoProvider),
            ("Pear", "Box", None, ProviderAnswer::NoProvider),
            ("Stone", "", None, ProviderAnswer::NoProvider),
        ] {
            let mut platform = scripted_listener();
            let excel = Program {
                key: ProcessKey::Run(run),
                name: AppName::of("excel"),
            };
            let known = AnswerPrograms::seeded(run.pid, Some(excel));
            platform.judge_by(rules_of(&[EVERY, NEWER]), known);
            let world = platform.world();
            world.now(Time(0));
            let window = WindowNow {
                process: ServingProcess::Process(host),
                program: run.pid,
                ..of(class)
            };
            world.window(WINDOW, Some(window));
            if !parent.is_empty() {
                world.ancestor(WINDOW, Ancestor::Parent, Some(PARENT));
                world.window(PARENT, Some(of(parent)));
            }
            if let Some(version) = &version {
                world.version(run, version);
            }
            if answer == ProviderAnswer::NoProvider {
                world.provider(WINDOW, Ok(AskedProvider::NoProvider));
            }
            let case = format!("{class} in {parent:?}, {version:?}");
            assert_eq!(chosen(&mut platform), None, "{case}");
            let seen = platform.seen_window(WINDOW).expect("seen").expect("there");
            let probe = crate::node::probe(&mut platform, &seen).expect("a probe");
            assert_eq!(probe.0.answer, answer, "{case}");
            assert!(platform.world().done(), "{case}: {platform:?}");
        }
    }

    /// A test of Windows' build holds by the one sent with the rules, and by none
    /// where Core could not read it. Core judges the same cases alike
    /// (`machinery/settings_apps_and_rules/rules/tests.rs` of `verbatim-core`).
    #[test]
    fn a_test_of_windows_build_holds_by_the_one_sent_with_the_rules() {
        const RULES: &str = r#"
applications = "any"
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Fruit"
windows-build.at-least = 22000
[window-rules.action]
read-with = "uia"
[[window-rules]]
id = "b"
[window-rules.match]
window-class = "Plum"
not.windows-build.at-least = 22000
[window-rules.action]
read-with = "msaa"
"#;
        let denied = Some(Backend::Msaa);
        for (class, build, backend) in [
            ("Fruit", Some(21_999), None),
            ("Fruit", Some(22_000), Some(Backend::Uia)),
            ("Fruit", Some(22_001), Some(Backend::Uia)),
            ("Fruit", None, None),
            ("Plum", Some(21_999), denied),
            ("Plum", Some(22_000), None),
            ("Plum", None, denied),
        ] {
            for mut platform in [scripted(), scripted_listener()] {
                let mut rules = rules_of(&[RULES]);
                std::sync::Arc::make_mut(&mut rules).windows_build = build;
                platform.judge_by(rules, AnswerPrograms::seeded(Pid::of::<8120>(), None));
                platform.world().window(WINDOW, Some(of(class)));
                assert_eq!(
                    chosen(&mut platform),
                    backend,
                    "{class} {build:?} in {platform:?}"
                );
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
