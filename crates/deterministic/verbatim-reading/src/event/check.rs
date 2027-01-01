//! The check of an event's element: its window, its probe and its reads, and the
//! kept elements that have the keyboard focus.

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{ElementKey, Probe, probe_stands};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::window::{TellWindow, WindowFacts};
use verbatim_protocol::peer::{AppFailure, EventKind, Id, MergeKey, Merged, NoAnswer};
use verbatim_rule_types::{ListenerRules, RulesGeneration};
use verbatim_windows_calls::api::uia::TreeStep;

use super::{About, Programs, Said, named_programs};
use crate::arena::{Lent, Names, ReadIn};
use crate::node::{AnswerPrograms, WindowPrograms, judged, nearest_window, probe};
use crate::platform::{
    Access, Apis, Call, CallError, CallErrorExt as _, Condition, Opens, Platform, UnopenedElement,
    Value, Walked,
};
use crate::values::uia;
use verbatim_window_facts::owned_acceptance;

/// The calls to make as an event is delivered.
#[derive(serde::Serialize, Debug)]
pub struct EventCheck<E> {
    /// The rules the event is judged by, the root's as it took the event, so
    /// that a check waiting behind a stuck one keeps them. Written as their
    /// generation, which the root was sent whole.
    #[serde(serialize_with = "generation")]
    pub rules: Arc<ListenerRules>,
    /// The event.
    pub about: About,
    /// The element it names.
    pub element: UnopenedElement<E>,
    /// Its runtime id.
    pub runtime_id: ElementKey,
    /// The application's probes of the last half second, by window.
    pub probes: BTreeMap<WindowHandle, Probe>,
}

/// What the calls found.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(deserialize = "E: crate::saved::Element"))]
pub struct CheckedEvent<E> {
    /// The generation of the rules it was judged by.
    pub rules: RulesGeneration,
    /// The event, with the properties found beside those that came with it.
    pub about: About,
    /// The runtime id of the element it names.
    pub runtime_id: ElementKey,
    /// The element, in its nearest window when the check placed it there.
    pub element: CheckedElement<E>,
    /// That window's owner ([`Programs`]).
    pub programs: Programs,
    /// That window's facts.
    pub window: TellWindow,
    /// The probe of its window that stands, when no rule says how it is read.
    pub probe: Option<Probe>,
    /// Whether it has the keyboard focus, when read.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Whether each kept element still has it.
    pub kept: Vec<(Id, Result<bool, NoAnswer>)>,
}

/// A checked event's element, with the nearest window the same check found
/// it in, in which its root can keep it.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: crate::saved::Element"
))]
pub enum CheckedElement<E> {
    /// Found in its nearest window.
    Placed(#[serde(with = "crate::saved::lent")] Lent<E>),
    /// In no window the check found.
    Unplaced(#[serde(with = "crate::saved::unopened")] UnopenedElement<E>),
    /// A rule refused the event, so nothing more was read and Core is not told
    /// of it.
    Refused(#[serde(with = "crate::saved::unopened")] UnopenedElement<E>),
}

impl<E> CheckedElement<E> {
    /// The element, let go of its window.
    #[must_use]
    pub fn into_element(self) -> UnopenedElement<E> {
        match self {
            Self::Placed(lent) => lent.into_element(),
            Self::Unplaced(element) | Self::Refused(element) => element,
        }
    }
}

/// Writes a check's rules as their generation.
fn generation<S: serde::Serializer>(
    rules: &Arc<ListenerRules>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&rules.windows.generation, serializer)
}

impl<E> EventCheck<E> {
    /// What a newer event replaces it by.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey<'_>> {
        let element = Merged::element(&self.runtime_id);
        let changed = match &self.about.said {
            Said::Uia(event) => event.changed(),
            Said::Focus | Said::Terminal => None,
        };
        MergeKey::of(self.about.kind(), changed, element)
    }
}

impl<E: Clone> EventCheck<E> {
    /// Makes the calls, on it and on the kept elements with its runtime id, in
    /// the order of NVDA's handler for the event, but none for one that a rule
    /// refuses ("When each rule is judged" in `docs/design/extension-rules.md`)
    /// (`UIAHandler/__init__.py` 874 to 960 for a focus, 819 to 832 for the
    /// others, and 1114 to 1119 for a notification).
    pub(crate) fn run<P: Apis<Element = E>>(
        self,
        platform: &mut Platform<P>,
        kept: &Names<E>,
        may_block: &impl Opens<E>,
    ) -> CheckedEvent<E> {
        let Self {
            rules,
            about,
            element,
            runtime_id,
            probes,
        } = self;
        // It is opened on the worker, which hands a copy back to its root.
        let element = element.open(may_block);
        // The event's own program was read as it was stamped.
        let known = AnswerPrograms::seeded(about.process, about.program.clone());
        platform.judge_by(Arc::clone(&rules.windows), known);
        let notification = about.kind() == EventKind::UiaNotification;
        let focus = matches!(about.kind(), EventKind::UiaFocus | EventKind::UiaMenuOpened);
        let mut found = CheckedEvent {
            rules: rules.windows.generation,
            element: CheckedElement::Unplaced(UnopenedElement::of::<P>(element.clone())),
            programs: Programs::new(),
            window: Ok(None),
            about: about.clone(),
            runtime_id,
            probe: None,
            keyboard_focus: None,
            kept: Vec::new(),
        };
        // Judged first by what the event brought, so that one refused by that
        // alone, as each notification of Windows Terminal is, has no call made by
        // its check.
        let refused = |platform: &mut Platform<P>, walked| {
            let refused = platform.refuses(&rules.refusals, &about, walked);
            refused.unwrap_or_else(|error| {
                let _ = error.into_message("a refusal's reads, so that no rule refuses the event");
                false
            })
        };
        if refused(platform, Walked::NotYet) {
            return found.refused();
        }
        let walked = nearest_window(platform, &element);
        let to = match &walked {
            Ok(Some(window)) => Walked::To(*window),
            Ok(None) => Walked::ToNone,
            Err(
                CallError::Gone(_)
                | CallError::Failed(_)
                | CallError::Refused
                | CallError::Defect
                | CallError::Missed(_),
            ) => Walked::Failed,
        };
        if refused(platform, to) {
            if let Err(error) = walked {
                let _ = error.into_message("the walk to a refused event's window");
            }
            return found.refused();
        }
        let window = match walked {
            Ok(Some(window)) => window,
            Ok(None) => return found,
            // NVDA's notification handler takes a failed walk as no window.
            Err(error) if notification => {
                let _ = error.into_message("a notification's walk to its window is no window");
                return found;
            }
            Err(error) => {
                found.window = Err(error.into_message("the walk to the event's window"));
                return found;
            }
        };
        // NVDA tests whether neither of these two is of a native element
        // (`UIAHandler/__init__.py` 1063 to 1204).
        if !notification && about.kind() != EventKind::UiaActiveTextPosition {
            match standing_probe(&probes, platform, window) {
                Ok(probe) => found.probe = probe,
                Err(error) => {
                    found.window = Err(error.into_message("the event's probe"));
                    return found;
                }
            }
        }
        if focus {
            let kept = kept.iter();
            let kept = kept.map(|(id, kept)| {
                let element = kept.element.clone().open(may_block);
                (*id, has_focus(platform, &element))
            });
            found.kept = kept.collect();
        }
        match window_found(platform, window) {
            Ok(Some((facts, programs))) => {
                let place = programs.place(&facts);
                named_programs(&mut found.programs, &place, platform.programs());
                let element = found.element.into_element();
                found.element = CheckedElement::Placed(Lent::new(element, ReadIn::found(place)));
                found.window = Ok(Some(facts));
            }
            Ok(None) => {}
            Err(error) => found.window = Err(error.into_message("an event's window facts")),
        }
        if focus {
            focus_reads(&about, platform, &element, &mut found);
        }
        found
    }
}

impl<E> CheckedEvent<E> {
    /// The same, refused by a rule.
    fn refused(self) -> Self {
        let element = CheckedElement::Refused(self.element.into_element());
        Self { element, ..self }
    }
}

/// The facts of `window` and its programs, by which an element in it is judged and
/// placed: one read of each window, so that the two say the same of it. `None` for a
/// window that does not exist.
fn window_found<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<Option<(Box<WindowFacts>, WindowPrograms)>> {
    let Some((facts, owner)) = owned_acceptance(platform, window)? else {
        return Ok(None);
    };
    let programs = WindowPrograms::read(platform, facts.window.process, owner)?;
    Ok(Some((facts, programs)))
}

/// The reads NVDA's focus handler makes once it has accepted the window:
/// what chooses the element's class, then its own keyboard focus.
fn focus_reads<P: Apis>(
    about: &About,
    platform: &mut Platform<P>,
    element: &P::Element,
    found: &mut CheckedEvent<P::Element>,
) {
    // A cached value whose read failed is none, as NVDA's getters empty a
    // failed read; the failure was logged as it was read.
    let cached = |id| match &about.cached.answer(id)?.value {
        Ok(value) => value.as_ref(),
        Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
    };
    let is = |role| cached(PropertyId::Role) == Some(&PropertyValue::Role(role));
    let class =
        |name: &str| cached(PropertyId::ClassName) == Some(&PropertyValue::Text(name.to_owned()));
    // A name read empty names it no more than none does.
    let unnamed =
        !matches!(cached(PropertyId::Name), Some(PropertyValue::Text(name)) if !name.is_empty());
    if is(Role::MenuItem) && class("NetUITWMenuItem") && unnamed {
        let sibling = platform.walk(element, TreeStep::Previous, &Condition::Raw, &[]);
        let sibling = sibling
            .map(|sibling| sibling.is_some())
            .map_err(|error| error.into_message("a placeholder's sibling read"));
        // NVDA's placeholder, whose focus is allowed with no read.
        if sibling != Ok(true) {
            return;
        }
    }
    found.keyboard_focus = Some(has_focus(platform, element));
}

/// The probe of a window no rule decides: one of `probes` begun
/// in the last half second stands, as NVDA's `isUIAWindow` keeps its
/// answers.
fn standing_probe<P: Apis>(
    probes: &BTreeMap<WindowHandle, Probe>,
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<Option<Probe>> {
    let judged = judged(platform, window)?;
    if let Some((_, Some(_))) = judged {
        return Ok(None);
    }
    let began_us = platform.now().map_err(Into::into)?.0;
    let standing = probes.get(&window);
    let standing = standing.filter(|probe| probe_stands(probe.began_us, began_us));
    if let Some(standing) = standing {
        return Ok(Some(*standing));
    }
    // A window gone has no probe: its facts, read next, say it is gone.
    let Some((seen, None)) = judged else {
        return Ok(None);
    };
    match probe(platform, &seen) {
        Ok(probe) => Ok(Some(probe)),
        Err(CallError::Gone(_)) => Ok(None),
        Err(error @ CallError::Missed(_)) => Err(error),
        Err(error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect)) => {
            let _ = error.into_message("a checked event's probe");
            Ok(None)
        }
    }
}

pub(super) fn has_focus<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Result<bool, NoAnswer> {
    match platform.current(element, uia::HAS_KEYBOARD_FOCUS, Access::DefaultIfLacking) {
        Ok(Value::Bool(focused)) => Ok(focused),
        Ok(other) => {
            let why = AppFailure::Unreadable;
            log::handled!(
                Category::Events,
                ?other,
                ?why,
                "a keyboard focus read answered no Boolean"
            );
            Err(NoAnswer::Failed(why))
        }
        Err(error) => Err(error.into_message("a keyboard focus read")),
    }
}
