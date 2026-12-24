//! The check of an event's element: its window, its probe and its reads, and the
//! kept elements that have the keyboard focus.

use std::collections::BTreeMap;

use verbatim_log::{self as log, Category};
use verbatim_model::class::Class;
use verbatim_model::objects::{ElementKey, Probe, probe_stands};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::window::{Facet, TellWindow};
use verbatim_protocol::peer::{
    AppFailure, Cached, EventKind, Id, MergeKey, Merged, NoAnswer, PropertyChange, Reading,
};
use verbatim_windows_calls::api::uia::TreeStep;

use super::{About, Programs, Said, acceptance, named_programs, uia_property};
use crate::arena::{Lent, Names};
use crate::node::{AnswerPrograms, backend_by_class, nearest_window, place, probe};
use crate::platform::{
    Access, Apis, Call, CallError, CallErrorExt as _, Condition, Opens, Platform, Read,
    UnopenedElement, Value, Windows,
};
use crate::values::{self, uia};

/// The calls to make as an event is delivered.
#[derive(serde::Serialize, Debug)]
pub struct EventCheck<E> {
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
    /// The probe of its window that stands, when its class does not say.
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
}

impl<E> CheckedElement<E> {
    /// The element, let go of its window.
    #[must_use]
    pub fn into_element(self) -> UnopenedElement<E> {
        match self {
            Self::Placed(lent) => lent.into_element(),
            Self::Unplaced(element) => element,
        }
    }
}

impl<E> EventCheck<E> {
    /// What a newer event replaces it by.
    pub(crate) fn merge_key(&self) -> Option<MergeKey> {
        let element = Merged::element(self.runtime_id.clone());
        let property = match &self.about.said {
            Said::Uia(event) => event.property(),
            Said::Focus | Said::Terminal => None,
        };
        MergeKey::of(self.about.kind(), property, element)
    }
}

impl<E: Clone> EventCheck<E> {
    /// Makes the calls, on it and on the kept elements with its runtime id, in
    /// the order of NVDA's handler for the event
    /// (`UIAHandler/__init__.py` 874 to 960 for a focus, 819 to 832 for the
    /// others, and 1114 to 1119 for a notification).
    pub(crate) fn run<P: Apis<Element = E>>(
        self,
        platform: &mut Platform<P>,
        kept: &Names<E>,
        may_block: &impl Opens<E>,
    ) -> CheckedEvent<E> {
        let Self {
            about,
            element,
            runtime_id,
            probes,
        } = self;
        // It is opened on the worker, which hands a copy back to its root.
        let element = element.open(may_block);
        let notification = about.kind() == EventKind::UiaNotification;
        let focus = matches!(about.kind(), EventKind::UiaFocus | EventKind::UiaMenuOpened);
        let mut found = CheckedEvent {
            element: CheckedElement::Unplaced(UnopenedElement::of::<P>(element.clone())),
            programs: Programs::new(),
            window: Ok(None),
            about: about.clone(),
            runtime_id,
            probe: None,
            keyboard_focus: None,
            kept: Vec::new(),
        };
        let window = match nearest_window(platform, &element) {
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
        if !notification {
            match standing_probe(&probes, platform, window) {
                Ok(probe) => found.probe = probe,
                Err(miss) => {
                    found.window = Err(CallError::from(miss).into_message("the event's probe"));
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
        found.window = acceptance(platform, window)
            .map_err(|miss| CallError::from(miss).into_message("an event's window facts"));
        // The event's process was read as it was stamped.
        let mut reads = AnswerPrograms::seeded(about.process, about.program.clone());
        let placed = place(platform, &mut reads, window).ok();
        if let Some((place, _)) = placed {
            named_programs(&mut found.programs, &place);
            let element = found.element.into_element();
            found.element = CheckedElement::Placed(Lent::new(element, place));
        }
        if focus {
            focus_reads(&about, platform, &element, &mut found);
        }
        found
    }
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
    // The task switcher's item is told by its parent.
    if is(Role::ListItem) && class("ListViewItem") {
        let parent = values::parent_automation_id(platform, element);
        // Core takes a parent whose read failed as none, as NVDA's is no
        // switcher.
        found.about.cached = with_parent(&found.about.cached, parent_reading(parent));
    }
    found.keyboard_focus = Some(has_focus(platform, element));
}

/// `cached`, with `parent` as the parent's automation id.
fn with_parent(cached: &Cached, parent: Reading) -> Cached {
    let change = uia_property(PropertyId::ParentAutomationId)
        .map(|property| PropertyChange::new(property, parent));
    match change {
        Some(Ok(change)) => cached.with(&change),
        Some(Err(wrong)) => {
            log::defect!(
                Category::Events,
                ?wrong,
                "a parent's automation id was read as another kind than text"
            );
            cached.clone()
        }
        // Logged as a defect where it was looked for.
        None => cached.clone(),
    }
}

/// The probe of a window its class does not decide: one of `probes` begun
/// in the last half second stands, as NVDA's `isUIAWindow` keeps its
/// answers.
fn standing_probe<P: Apis>(
    probes: &BTreeMap<WindowHandle, Probe>,
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Read<Option<Probe>> {
    if backend_by_class(platform, window)?.is_some() {
        return Ok(None);
    }
    let began_us = platform.now().map_err(Into::into)?.0;
    let standing = probes.get(&window);
    let standing = standing.filter(|probe| probe_stands(probe.began_us, began_us));
    if let Some(standing) = standing {
        return Ok(Some(*standing));
    }
    match probe(platform, window) {
        Ok(probe) => Ok(Some(probe)),
        // A window gone has no probe: its facts, read next, say it is gone.
        Err(CallError::Gone(_)) => Ok(None),
        Err(CallError::Missed(miss)) => Err(miss),
        Err(error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect)) => {
            let _ = error.into_message("a checked event's probe");
            Ok(None)
        }
    }
}

/// The parent's automation id as the tell carries it: a failed read keeps
/// its kind. A parent gone has no id, so the item is no task switcher's, as
/// an element whose parent cannot be made has none. A refusal, which an
/// event's check never meets, and a defect are logged as a defect
/// and sent as none: a checked event is always told, since its check runs
/// once its event was heard, so it has no way to be dropped.
fn parent_reading(parent: Call<Option<String>>) -> Reading {
    match parent {
        Ok(id) => Ok(id.map(PropertyValue::Text)),
        Err(error) => match error.into_message("a parent's automation id read") {
            NoAnswer::Failed(why) => Err(why),
            NoAnswer::Gone | NoAnswer::Defect => Ok(None),
        },
    }
}

pub(super) fn has_focus<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Result<bool, NoAnswer> {
    match platform.current(element, uia::HAS_KEYBOARD_FOCUS, Access::Plain) {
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

pub(super) fn facet<P: Windows>(
    platform: &mut P,
    handle: WindowHandle,
) -> Result<Option<Facet>, P::Miss> {
    Ok(platform.window(handle)?.map(|facts| Facet {
        handle,
        class: Class::of(facts.class),
        process: facts.process,
        thread: facts.thread,
        control_id: facts.control_id,
    }))
}
