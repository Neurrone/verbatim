//! The rules on a window, whole: the class it is seen as, and the interface it
//! is read through ("Wrapped class names" in `docs/design/extension-rules.md`).

use serde::{Deserialize, Serialize};
use verbatim_model::window::RawWindow;
use verbatim_model::{Backend, ProgramVersion, class};
use verbatim_rule_types::{ClassPart, ClassStep, Origin, WindowRule, window_facts};

use crate::question::{ControlNumber, Question};
use crate::table::{Answer, Ask, Class, Table, Told};
use crate::{Judge, Outcome};

/// A window before any rule, as far as it was read.
#[derive(Clone, Copy, Debug)]
pub enum KnownWindow<'a> {
    /// All that Windows tells of it.
    Read(&'a RawWindow),
    /// Its real class alone: no test of anything else holds.
    OfClass(&'a class::Class),
}

impl<'a> KnownWindow<'a> {
    const fn class(self) -> &'a class::Class {
        match self {
            Self::Read(window) => &window.class,
            Self::OfClass(class) => class,
        }
    }
}

/// Tells each row of [`window_facts`] that [`RawWindow`] holds, and says what a
/// question that is still open asks for.
macro_rules! tells {
    (
        Window { $(
            $(#[$doc:meta])+
            $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
        )+ }
        $($others:tt)*
    ) => {
        impl KnownWindow<'_> {
            /// Each fact that Windows tells with the window itself, beside its
            /// class.
            fn further(self) -> [Told; [$(stringify!($fact)),+].len()] {
                let read = match self {
                    Self::Read(window) => Some(window),
                    Self::OfClass(_) => None,
                };
                [$(Told::$fact(read.map_or(Answer::Unreadable, |read| {
                    Answer::Is(read.$field.to_owned())
                }))),+]
            }
        }

        impl OpenWindow {
            /// Asks for what answers a question of a rule on a window, or of a
            /// refusal, which may name a text of the event's control too.
            const fn ask(&mut self, ask: Ask) {
                match ask {
                    Ask::RawWindowClass | Ask::WindowClass => self.window = true,
                    Ask::ParentWindowClass => self.parent = true,
                    Ask::TopLevelWindowClass => self.top_level = true,
                    Ask::ApplicationVersion => self.version = true,
                    // Told before any rule that may name it is judged.
                    Ask::UnwrappedWindowClass $(| Ask::$fact)+ => {}
                    // An event's texts are told before a refusal is judged.
                    Ask::Text(_) => {}
                    // Neither a rule on a window nor a refusal names these.
                    Ask::Role
                    | Ask::States
                    | Ask::Presentation
                    | Ask::IsWindowContent
                    | Ask::ControlType
                    | Ask::Attributes
                    | Ask::IsCurrentFocus
                    | Ask::InCurrentFocusWindow
                    | Ask::WindowFocused
                    | Ask::FocusInside
                    | Ask::Supports(_) => {}
                }
            }
        }
    };
}

window_facts! { tells! {} }

/// Another window that a rule may name the class of.
#[derive(Clone, Copy, Debug)]
pub enum Near<'a> {
    /// Windows has not been asked for it yet.
    NotAsked,
    /// There is none.
    None,
    /// This one.
    Is(KnownWindow<'a>),
}

/// The class of a window after the rules that give it another name, which only
/// [`WindowJudge`] makes. Of a window whose class has no name, none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenClass(Option<String>);

impl SeenClass {
    /// Its name.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.0.as_deref()
    }

    /// Whether it has this name.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.name() == Some(name)
    }
}

/// What must be known of a window before its rules decide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is asked for or not, whatever the others are"
)]
pub struct OpenWindow {
    /// The window itself, where only an event is known.
    pub window: bool,
    /// Its parent.
    pub parent: bool,
    /// The top-level window it is in.
    pub top_level: bool,
    /// The version of its program.
    pub version: bool,
}

/// What the rules say of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOutcome<T> {
    /// This, which nothing still unknown would change.
    Judged(T),
    /// These are to be told first.
    Open(OpenWindow),
}

/// Judges a program's rules on its windows.
#[derive(Clone, Copy, Debug)]
pub struct WindowJudge<'a, R> {
    /// The rules for the program, in their order. Where two make another class
    /// of one window at one step, the first is the one.
    pub rules: R,
    /// Windows' build, for which no test holds while it is unreadable.
    pub windows_build: Answer<u32>,
    /// The program's version, `Is(None)` for a program with none, and `None`
    /// until it is asked for.
    pub version: Option<&'a Answer<Option<ProgramVersion>>>,
}

/// A window by itself, which is no control that another is told from.
pub(crate) type OneWindow = Table<(), ()>;

pub(crate) fn text(class: &class::Class) -> Answer<String> {
    match class.name() {
        Some(name) => Answer::Is(name.to_owned()),
        None => Answer::Unreadable,
    }
}

/// The part of a real class that a rule takes: nothing where a mark is absent
/// or nothing is left.
fn part<'a>(class: &'a str, part: &ClassPart) -> Option<&'a str> {
    let after = |mark: &str| class.split_once(mark).map(|(_, rest)| rest);
    let before = |rest: &'a str, mark: &str| rest.rsplit_once(mark).map(|(part, _)| part);
    let part = match part {
        ClassPart::After(mark) => after(mark.as_str()),
        ClassPart::Before(mark) => before(class, mark.as_str()),
        ClassPart::Between {
            after: first,
            before: last,
        } => after(first.as_str()).and_then(|rest| before(rest, last.as_str())),
    };
    part.filter(|part| !part.is_empty())
}

impl<'a, R: Iterator<Item = &'a WindowRule> + Clone> WindowJudge<'_, R> {
    /// A table with no window yet.
    pub(crate) fn empty(&self) -> OneWindow {
        Table::new(self.windows_build, |()| Vec::new(), |(), ()| false, None)
    }

    fn table(&self, window: KnownWindow<'_>) -> (OneWindow, ControlNumber) {
        let mut table = self.empty();
        let own = table.control(());
        table.tell(own, Told::RawWindowClass(text(window.class())));
        for told in window.further() {
            table.tell(own, told);
        }
        if let Some(version) = self.version {
            table.tell(own, Told::ApplicationVersion(version.clone()));
        }
        (table, own)
    }

    /// The first of the rules `made` picks that applies, with what it makes. A
    /// rule before it that is still open leaves the whole open.
    fn first<T>(
        &self,
        (table, own): (&OneWindow, ControlNumber),
        made: impl Fn(&'a WindowRule) -> Option<T>,
    ) -> WindowOutcome<Option<T>> {
        let judge = Judge::new(table, Origin::BuiltIn);
        for rule in self.rules.clone() {
            let Some(made) = made(rule) else { continue };
            match judge.window(own, rule) {
                Outcome::Matched(()) => return WindowOutcome::Judged(Some(made)),
                // A rule on a window looks at no other control.
                Outcome::Not | Outcome::OverLimit => {}
                Outcome::Open(questions) => return WindowOutcome::Open(open(questions.iter())),
            }
        }
        WindowOutcome::Judged(None)
    }

    /// The class the window is seen as, in the design's three steps.
    pub fn seen(&self, window: KnownWindow<'_>) -> WindowOutcome<SeenClass> {
        let seen = |name: &str| WindowOutcome::Judged(SeenClass(Some(name.to_owned())));
        let Some(raw) = window.class().name() else {
            return WindowOutcome::Judged(SeenClass(None));
        };
        let (mut table, own) = self.table(window);
        let renamed_at = |at: ClassStep| {
            move |rule: &'a WindowRule| match rule {
                WindowRule::Rename { class, step, .. } if *step == at => Some(class.as_str()),
                WindowRule::Rename { .. }
                | WindowRule::TakePart { .. }
                | WindowRule::ReadWith { .. } => None,
            }
        };
        match self.first((&table, own), renamed_at(ClassStep::Raw)) {
            WindowOutcome::Judged(Some(class)) => return seen(class),
            WindowOutcome::Judged(None) => {}
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        }
        let taken = self.first((&table, own), |rule| match rule {
            WindowRule::TakePart { part, .. } => Some(part),
            WindowRule::Rename { .. } | WindowRule::ReadWith { .. } => None,
        });
        let unwrapped = match taken {
            WindowOutcome::Judged(taken) => taken.and_then(|taken| part(raw, taken)),
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        };
        let unwrapped = unwrapped.unwrap_or(raw);
        let told = Answer::Is(unwrapped.to_owned());
        table.tell(own, Told::UnwrappedWindowClass(told));
        match self.first((&table, own), renamed_at(ClassStep::Unwrapped)) {
            WindowOutcome::Judged(class) => seen(class.unwrap_or(unwrapped)),
            WindowOutcome::Open(open) => WindowOutcome::Open(open),
        }
    }

    /// The interface the window, seen as `seen` by the same rules, is read
    /// through, `None` where no rule says it and the window is to be asked: any
    /// rule's UI Automation, or else any rule's MSAA.
    pub fn backend(
        &self,
        window: KnownWindow<'_>,
        seen: &SeenClass,
        parent: Near<'_>,
        top_level: Near<'_>,
    ) -> WindowOutcome<Option<Backend>> {
        let (table, own) = match self.seen_table(window, seen, parent, top_level) {
            WindowOutcome::Judged(told) => told,
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        };
        for wanted in [Backend::Uia, Backend::Msaa] {
            let reads = |rule: &'a WindowRule| match rule {
                WindowRule::ReadWith { backend, .. } => (*backend == wanted).then_some(()),
                WindowRule::TakePart { .. } | WindowRule::Rename { .. } => None,
            };
            match self.any((&table, own), reads) {
                WindowOutcome::Judged(false) => {}
                WindowOutcome::Judged(true) => return WindowOutcome::Judged(Some(wanted)),
                WindowOutcome::Open(open) => return WindowOutcome::Open(open),
            }
        }
        WindowOutcome::Judged(None)
    }

    /// A table with the window, seen as `seen`, and those beside it that were
    /// asked for.
    pub(crate) fn seen_table(
        &self,
        window: KnownWindow<'_>,
        seen: &SeenClass,
        parent: Near<'_>,
        top_level: Near<'_>,
    ) -> WindowOutcome<(OneWindow, ControlNumber)> {
        let (mut table, own) = self.table(window);
        let class = match seen.name() {
            Some(class) => Answer::Is(class.to_owned()),
            None => Answer::Unreadable,
        };
        table.tell(own, Told::WindowClass(class));
        match self.near(parent) {
            WindowOutcome::Judged(parent) => {
                if let Some(parent) = parent {
                    table.tell(own, Told::ParentWindowClass(parent));
                }
            }
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        }
        match self.near(top_level) {
            WindowOutcome::Judged(top) => {
                if let Some(top) = top {
                    let top = match top {
                        Answer::Is(Some(class)) => Answer::Is(class),
                        Answer::Is(None) | Answer::Unreadable => Answer::Unreadable,
                    };
                    table.tell(own, Told::TopLevelWindowClass(top));
                }
            }
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        }
        WindowOutcome::Judged((table, own))
    }

    /// Whether one of the rules `is_one` picks applies.
    fn any(
        &self,
        (table, own): (&OneWindow, ControlNumber),
        is_one: impl Fn(&'a WindowRule) -> Option<()>,
    ) -> WindowOutcome<bool> {
        let judge = Judge::new(table, Origin::BuiltIn);
        let mut asked = OpenWindow::default();
        for rule in self.rules.clone() {
            if is_one(rule).is_none() {
                continue;
            }
            match judge.window(own, rule) {
                Outcome::Matched(()) => return WindowOutcome::Judged(true),
                Outcome::Not | Outcome::OverLimit => {}
                Outcome::Open(questions) => asked = asked.and(open(questions.iter())),
            }
        }
        if asked == OpenWindow::default() {
            WindowOutcome::Judged(false)
        } else {
            WindowOutcome::Open(asked)
        }
    }

    /// The classes of a window beside the judged one, `Is(None)` where there is
    /// no such window, and `None` before it is asked for.
    fn near(&self, near: Near<'_>) -> WindowOutcome<Option<Answer<Option<Class>>>> {
        let window = match near {
            Near::NotAsked => return WindowOutcome::Judged(None),
            Near::None => return WindowOutcome::Judged(Some(Answer::Is(None))),
            Near::Is(window) => window,
        };
        let seen = match self.seen(window) {
            WindowOutcome::Judged(SeenClass(seen)) => seen,
            WindowOutcome::Open(open) => return WindowOutcome::Open(open),
        };
        let raw = window.class().name().map(str::to_owned);
        let class = raw.zip(seen).map(|(raw, seen)| Class { raw, seen });
        let told = class.map_or(Answer::Unreadable, |class| Answer::Is(Some(class)));
        WindowOutcome::Judged(Some(told))
    }
}

impl OpenWindow {
    pub(crate) const fn and(self, other: Self) -> Self {
        Self {
            window: self.window || other.window,
            parent: self.parent || other.parent,
            top_level: self.top_level || other.top_level,
            version: self.version || other.version,
        }
    }
}

/// What a rule on a window, or a refusal by one, left open.
pub(crate) fn open(questions: impl Iterator<Item = Question>) -> OpenWindow {
    let mut open = OpenWindow::default();
    for question in questions {
        match question {
            Question::Fact(_, ask) => open.ask(ask),
            // Neither looks at another control.
            Question::Way(..) | Question::There(..) => {}
        }
    }
    open
}
