//! The rules on the controls that a walk of a dialog's text reads. All of them are judged in
//! one table, so that what is near several is asked once, and what the rules ask of them
//! goes together.

use std::collections::BTreeMap;

use verbatim_model::Backend;
use verbatim_model::class::Class;
use verbatim_protocol::peer::NodeApi;
use verbatim_protocol::peer::step::Found;
use verbatim_rule_matcher::{
    Answer, Ask, ControlNumber, Happened, KnownWindow, Question, Questions, Told,
};
use verbatim_rule_types::{ControlFlag, MsaaKind, Text};

use super::super::{
    Asking, Brought, Left, Rounds, control_type, element_texts, kind_told, supports_text,
};
use super::{MadeOf, backend_of, both};
use crate::control_behaviours::behaviours::Behaviours;
use crate::features::announcement::dialog::{AskedName, ChildRead, Judged};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::OrEmpty as _;
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// The rules of one generation on the controls of a dialog's text, part after part of it.
pub(in crate::machinery) struct OnWalk<'a> {
    by: &'a Generation,
    /// Those of each program that a window of them is of, begun by its first control that a
    /// rule may be on.
    programs: Vec<Rounds<'a>>,
}

/// A control of a part, before the rules are judged of it.
pub(in crate::machinery) enum Walked {
    /// One that Core holds, which keeps what it was made as it was committed.
    Held(MadeOf),
    /// Any other, with the behaviours chosen of it.
    New(Behaviours),
}

/// A control that rules may still ask of, or were not judged on yet.
struct Open<'f> {
    /// Its place among those of its part.
    place: usize,
    /// The place of its program's rules.
    program: usize,
    number: ControlNumber,
    backend: Backend,
    found: &'f Found<ChildRead>,
}

impl<'a> OnWalk<'a> {
    pub(in crate::machinery) const fn new(by: &'a Generation) -> Self {
        Self {
            by,
            programs: Vec::new(),
        }
    }

    /// What each of `controls` is, in their order. None asks for anything unless a rule
    /// needs what the walk did not read to be judged of it. Rules left open as a request
    /// has no answer do nothing.
    pub(in crate::machinery) async fn judged(
        &mut self,
        cx: &mut Cx,
        controls: Vec<(&Found<ChildRead>, Walked)>,
    ) -> Result<Vec<Judged>, Left> {
        let mut made = Vec::with_capacity(controls.len());
        let mut open = Vec::new();
        let mut numbers = Vec::new();
        for (place, (found, walked)) in controls.into_iter().enumerate() {
            let (is, begun) = match walked {
                Walked::Held(made) => (made, None),
                Walked::New(chosen) => (MadeOf::chosen(chosen), self.begin(cx, place, found)),
            };
            made.push(is);
            numbers.push(begun.as_ref().map(|one| (one.program, one.number)));
            open.extend(begun);
        }
        while !open.is_empty() {
            let mut asked = BTreeMap::new();
            open.retain(|one| {
                let rounds = self.programs.get(one.program);
                let (Some(rounds), Some(made)) = (rounds, made.get_mut(one.place)) else {
                    return false;
                };
                let (corrections, given, asks) = rounds.made(one.number, one.backend, |_| true);
                made.kind.give(given);
                made.corrections = corrections;
                let Some(asks) = asks else {
                    return false;
                };
                let of_program = asked.remove(&one.program);
                asked.insert(one.program, both(of_program, asks));
                true
            });
            if self.tell_windows(&open, &asked) {
                continue;
            }
            let rounds = self.programs.iter_mut().enumerate();
            let asked = rounds.filter_map(|(place, rounds)| Some((rounds, asked.remove(&place)?)));
            Rounds::ask_all(cx, asked.collect()).await?;
            open.retain(|one| {
                let rounds = self.programs.get(one.program);
                rounds.is_some_and(|rounds| matches!(rounds.asking, Asking::Of { .. }))
            });
        }
        let made = made.into_iter().zip(numbers);
        let judged = made.map(|(made, number)| Judged::new(made, self.asked_name(number)));
        Ok(judged.collect())
    }

    /// Begins the judging of the control `found`, the one at `place` of its part: tells what
    /// the walk read of it. `None` where no rule can be on it.
    fn begin<'f>(
        &mut self,
        cx: &Cx,
        place: usize,
        found: &'f Found<ChildRead>,
    ) -> Option<Open<'f>> {
        let api = NodeApi::of_held(&found.node);
        let backend = backend_of(api)?;
        let name = found.window.program.name();
        self.by.control_rules(name).next()?;
        let mut programs = self.programs.iter();
        let program = programs.position(|rounds| rounds.program.as_ref() == name);
        let program = program.unwrap_or_else(|| {
            let brought = Brought::Read {
                facts: None,
                raw: None,
            };
            // No event is about any of them, and no rule on a control names one.
            let judged = (Happened::MsaaUnnamed(MsaaKind::Focus), name, brought);
            let about = (
                found.identity.clone(),
                &found.window,
                Some(found.node.clone()),
            );
            self.programs.push(Rounds::on(cx, self.by, judged, about));
            self.programs.len().saturating_sub(1)
        });
        let rounds = self.programs.get_mut(program)?;
        let number = rounds.table.control(found.identity.clone());
        rounds.meet(number, found.node.clone());
        for told in told(found, api) {
            rounds.table.tell(number, told);
        }
        Some(Open {
            place,
            program,
            number,
            backend,
            found,
        })
    }

    /// Answers what is `asked` of the windows of these controls, by their programs, from the
    /// walk's read, and says whether that was anything.
    fn tell_windows(&mut self, controls: &[Open<'_>], asked: &BTreeMap<usize, Questions>) -> bool {
        let controls = controls.iter();
        let controls: BTreeMap<_, _> = controls
            .map(|one| ((one.program, one.number), one.found))
            .collect();
        let mut is_told = false;
        for (program, asked) in asked {
            let Some(rounds) = self.programs.get_mut(*program) else {
                continue;
            };
            for question in asked.iter() {
                if let Question::Fact(of, ask) = question
                    && let Some(found) = controls.get(&(*program, of))
                    && let Some(told) = rounds.of_window(&found.read, ask)
                {
                    rounds.table.tell(of, told);
                    is_told = true;
                }
            }
        }
        is_told
    }

    /// The name that a rule read of the control `of`, of the program at the first place.
    /// One that did not answer is asked again for its text, which says why.
    fn asked_name(&self, of: Option<(usize, ControlNumber)>) -> AskedName {
        let rounds = of.and_then(|(program, of)| Some((self.programs.get(program)?, of)));
        match rounds.and_then(|(rounds, of)| rounds.table.text(of, Text::Name)) {
            Some(Answer::Is(name)) => AskedName::Is(name.clone()),
            Some(Answer::Unreadable) | None => AskedName::NotAsked,
        }
    }
}

/// What the walk read of a control of `api`, its window aside, as a rule's own request would
/// tell it.
fn told(found: &Found<ChildRead>, api: NodeApi) -> Vec<Told> {
    let read = &found.read;
    let (role, states) = (read.role().or_empty(), read.states().or_empty());
    let mut told: Vec<_> = kind_told(role.copied(), states.copied()).into();
    if api == NodeApi::Uia {
        told.extend(element_texts([
            (Text::UiaClassName, read.class_name()),
            (Text::AutomationId, read.automation_id()),
            (Text::Framework, read.framework_id()),
        ]));
        told.push(supports_text(read.text_pattern().or_empty().copied()));
        told.push(control_type(read.control_type().or_empty()));
        let has_window = read.native_window().or_empty().is_some();
        told.push(Told::Flag(
            ControlFlag::IsWindowContent,
            Answer::Is(has_window),
        ));
    }
    told
}

impl Rounds<'_> {
    /// What the walk's read of a control tells of its window for `ask`, `None` for what is
    /// not of a window, or was not read.
    fn of_window(&self, read: &ChildRead, ask: Ask) -> Option<Told> {
        let class = |name: &String| {
            let class = Class::of(name);
            self.by
                .class(self.program.as_ref(), KnownWindow::OfClass(&class))
        };
        if ask == Ask::ParentWindowClass {
            let parent = match read.parent_window_class().ok()? {
                Some(name) => Some(class(name)?),
                None => None,
            };
            return Some(Told::ParentWindowClass(Answer::Is(parent)));
        }
        if ask == Ask::TopLevelWindowClass {
            let top = class(read.top_level_window_class().ok()??)?;
            return Some(Told::TopLevelWindowClass(Answer::Is(top)));
        }
        self.of_raw(read.raw_window().or_empty()?, ask)
    }
}
