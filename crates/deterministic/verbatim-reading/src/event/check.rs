//! The check of an event's element: its window, its probe and its reads, and the
//! kept elements that have the keyboard focus.

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{ElementKey, Probe, probe_stands};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, TraceId, WindowHandle};
#[cfg(any(test, feature = "rig"))]
use verbatim_protocol::peer::Program;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, AppName, DesktopEvent, EventKind, Id, MergeKey, Merged, NoAnswer, NoWindow,
};
use verbatim_rule_types::{
    EarlyRefusal, ListenerRules, ModuleName, Named, RuleId, RulesGeneration,
};
use verbatim_windows_calls::api::uia::TreeStep;

use super::{About, DesktopSaid, Programs};
use crate::arena::{Lent, Names, ReadIn};
use crate::node::{AnswerPrograms, WindowPrograms, judged, nearest_window, probe};
use crate::platform::{
    Access, Apis, Call, CallError, CallErrorExt as _, Condition, Opens, Platform, UnopenedElement,
    Value, Walked,
};
use crate::values::uia;
use verbatim_window_facts::{WindowNow, owned_acceptance, owned_acceptance_of};

/// The calls to make as an event is delivered.
#[derive(serde::Serialize, Debug)]
pub struct EventCheck<E> {
    /// The rules the event is judged by, the root's as it took the event, so
    /// that a check waiting behind a stuck one keeps them. Written as their
    /// generation, which the root was sent whole.
    #[serde(serialize_with = "generation")]
    pub rules: Arc<ListenerRules>,
    /// The event.
    pub about: About<DesktopSaid>,
    /// The element it names.
    pub element: UnopenedElement<E>,
    /// Its runtime id.
    pub runtime_id: ElementKey,
    /// The application's probes of the last half second, by window.
    pub probes: BTreeMap<WindowHandle, Probe>,
}

/// What a check's calls found of its event.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: crate::saved::Element"
))]
pub enum CheckedEvent<E> {
    /// A rule refused it, so nothing more was read and Core is not told of it.
    Refused {
        /// The trace it began.
        trace: TraceId,
        /// The rule.
        by: RefusedBy,
        /// The element it names.
        #[serde(with = "crate::saved::unopened")]
        element: UnopenedElement<E>,
    },
    /// Its element is in no window that the check found, which so read nothing more
    /// of it.
    InNoWindow(UnplacedEvent<E>),
    /// Its element was found in its nearest window.
    Found(FoundEvent<E>),
}

/// The rule that refused an event.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RefusedBy {
    /// Its module.
    pub module: ModuleName,
    /// Its name there.
    pub rule: RuleId,
}

impl RefusedBy {
    /// What names `refusal`.
    pub(crate) fn of(refusal: &Named<EarlyRefusal>) -> Self {
        Self {
            module: refusal.module.clone(),
            rule: refusal.id.clone(),
        }
    }
}

/// An event whose element is in no window that its check found.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: crate::saved::Element"
))]
pub struct UnplacedEvent<E> {
    /// The generation of the rules it was judged by.
    pub rules: RulesGeneration,
    /// The event.
    pub about: About<DesktopSaid>,
    /// The runtime id of the element it names.
    pub runtime_id: ElementKey,
    /// The element.
    #[serde(with = "crate::saved::unopened")]
    pub element: UnopenedElement<E>,
    /// Why there is no window.
    pub why: NoWindow,
}

/// An event whose element was found in its nearest window, with what else the check
/// read.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: crate::saved::Element"
))]
pub struct FoundEvent<E> {
    /// The generation of the rules it was judged by.
    pub rules: RulesGeneration,
    /// The event.
    pub about: About<DesktopSaid>,
    /// The runtime id of the element it names.
    pub runtime_id: ElementKey,
    /// The element, with its window.
    pub element: PlacedElement<E>,
    /// The probe of its window that stands, when no rule says how it is read.
    pub probe: Option<Probe>,
    /// Whether it has the keyboard focus, when read.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Whether each kept element still has it.
    pub kept: Vec<(Id, Result<bool, NoAnswer>)>,
}

impl<E> CheckedEvent<E> {
    /// The trace its event began.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        match self {
            Self::Refused { trace, .. } => *trace,
            Self::InNoWindow(event) => event.about.trace,
            Self::Found(event) => event.about.trace,
        }
    }

    /// Its element, let go of its window.
    #[must_use]
    pub fn into_element(self) -> UnopenedElement<E> {
        match self {
            Self::Refused { element, .. } => element,
            Self::InNoWindow(event) => event.element,
            Self::Found(event) => event.element.into_element(),
        }
    }
}

impl<E> From<FoundEvent<E>> for CheckedEvent<E> {
    fn from(found: FoundEvent<E>) -> Self {
        Self::Found(found)
    }
}

/// An event's element with the nearest window the same check found it in, which its
/// root can keep it in. The window's facts are the one record of it, from which the
/// element's place is made.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "E: serde::Serialize",
    deserialize = "E: crate::saved::Element"
))]
pub struct PlacedElement<E> {
    #[serde(with = "crate::saved::unopened")]
    element: UnopenedElement<E>,
    window: Box<WindowFacts>,
    programs: WindowPrograms,
}

impl<E> PlacedElement<E> {
    /// `element` in the window `window`, which the program `server` serves and `owner`
    /// owns, for a test, which reads nothing.
    #[cfg(any(test, feature = "rig"))]
    #[must_use]
    pub fn of_test(
        element: UnopenedElement<E>,
        window: Box<WindowFacts>,
        (server, owner): (Option<Program>, Option<Program>),
    ) -> Self {
        Self {
            element,
            window,
            programs: WindowPrograms::of_test(server, owner),
        }
    }

    /// Its window's facts.
    #[must_use]
    pub const fn window(&self) -> &WindowFacts {
        &self.window
    }

    /// It, let go of its window.
    #[must_use]
    pub fn into_element(self) -> UnopenedElement<E> {
        self.element
    }

    /// It let go of its window, with the window's facts, the name of the program that
    /// owns it, as a reference to the element would give it, and the programs that
    /// [`into_kept`](Self::into_kept) gives.
    #[must_use]
    pub fn into_unkept(self) -> (UnopenedElement<E>, Box<WindowFacts>, AppName, Programs) {
        let Self {
            element,
            window,
            programs,
        } = self;
        let owner = programs.place(&window).program.into_name();
        (element, window, owner, programs.named())
    }

    /// It in its window, for its root to keep, with the window's facts and the programs
    /// that serve and own it, which its root knows before Core is told what names them
    /// ([`Programs`]).
    #[must_use]
    pub fn into_kept(self) -> (Lent<E>, Box<WindowFacts>, Programs) {
        let Self {
            element,
            window,
            programs,
        } = self;
        let place = ReadIn::found(programs.place(&window));
        (Lent::new(element, place), window, programs.named())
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
        MergeKey::of(self.about.kind(), None, element)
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
        let unopened = || UnopenedElement::of::<P>(element.clone());
        // Judged first by what the event brought, so that one refused by that
        // alone, as each notification of Windows Terminal is, has no call made by
        // its check.
        let refused = |platform: &mut Platform<P>, walked| {
            let refused = platform.refuses(&rules.refusals, &about, walked);
            let by = refused.unwrap_or_else(|error| {
                let _ = error.into_message("a refusal's reads, so that no rule refuses the event");
                None
            });
            by.map(|by| CheckedEvent::Refused {
                trace: about.trace,
                by,
                element: unopened(),
            })
        };
        if let Some(refused) = refused(platform, Walked::NotYet) {
            return refused;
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
        if let Some(refused) = refused(platform, to) {
            if let Err(error) = walked {
                let _ = error.into_message("the walk to a refused event's window");
            }
            return refused;
        }
        let window = match walked {
            Ok(Some(window)) => Ok(window),
            Ok(None) => Err(NoWindow::InNone),
            // NVDA's notification handler takes a failed walk as no window.
            Err(error) if about.kind() == EventKind::UiaNotification => {
                let _ = error.into_message("a notification's walk to its window is no window");
                Err(NoWindow::InNone)
            }
            Err(error) => Err(NoWindow::Unread(
                error.into_message("the walk to the event's window"),
            )),
        };
        let reads = window.and_then(|window| {
            let kept = kept.iter();
            let kept = kept.map(|(id, kept)| (*id, kept.element.clone().open(may_block)));
            in_window(platform, window, (&about, &element), &probes, kept)
        });
        let rules = rules.windows.generation;
        match reads {
            Ok(Reads {
                window,
                programs,
                probe,
                keyboard_focus,
                kept,
            }) => CheckedEvent::Found(FoundEvent {
                rules,
                element: PlacedElement {
                    element: unopened(),
                    window,
                    programs,
                },
                about,
                runtime_id,
                probe,
                keyboard_focus,
                kept,
            }),
            Err(why) => CheckedEvent::InNoWindow(UnplacedEvent {
                rules,
                element: unopened(),
                about,
                runtime_id,
                why,
            }),
        }
    }
}

/// What a check reads of an element in a window, as [`FoundEvent`] holds it.
struct Reads {
    window: Box<WindowFacts>,
    programs: WindowPrograms,
    probe: Option<Probe>,
    keyboard_focus: Option<Result<bool, NoAnswer>>,
    kept: Vec<(Id, Result<bool, NoAnswer>)>,
}

/// The reads of `element`, which the event `about` names, once it is found in
/// `window`, by NVDA's order for the event's kind.
///
/// # Errors
///
/// Why the window could not be read.
fn in_window<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    (about, element): (&About<DesktopSaid>, &P::Element),
    probes: &BTreeMap<WindowHandle, Probe>,
    kept: impl Iterator<Item = (Id, P::Element)>,
) -> Result<Reads, NoWindow> {
    let (focus, tests_native) = match &about.said {
        DesktopSaid::Focus | DesktopSaid::Uia(DesktopEvent::MenuOpened) => (true, true),
        // NVDA tests whether neither of these two is of a native element
        // (`UIAHandler/__init__.py` 1063 to 1204).
        DesktopSaid::Uia(DesktopEvent::Notification { .. } | DesktopEvent::ActiveTextPosition) => {
            (false, false)
        }
        DesktopSaid::Uia(
            DesktopEvent::ElementSelected
            | DesktopEvent::WindowOpened
            | DesktopEvent::Progress { .. }
            | DesktopEvent::SelectionAdded
            | DesktopEvent::SelectionRemoved
            | DesktopEvent::LiveRegionChanged
            | DesktopEvent::ToolTipOpened
            | DesktopEvent::SystemAlert
            | DesktopEvent::LayoutInvalidated
            | DesktopEvent::DragStarted
            | DesktopEvent::DragCancelled
            | DesktopEvent::DragCompleted
            | DesktopEvent::DragEffect { .. }
            | DesktopEvent::DropTargetEffect { .. },
        ) => (false, true),
    };
    let (probe, read) = if tests_native {
        standing_probe(probes, platform, window)
            .map_err(|error| NoWindow::Unread(error.into_message("the event's probe")))?
    } else {
        (None, None)
    };
    let kept = if focus {
        let kept = kept.map(|(id, kept)| (id, has_focus(platform, &kept)));
        kept.collect()
    } else {
        Vec::new()
    };
    // What the probe's step read of the window is its facts' too, unless an application
    // was asked since, which lets the window go.
    let read = read.filter(|_| kept.is_empty());
    let (window, programs) = window_found(platform, window, read)
        .map_err(|error| NoWindow::Unread(error.into_message("an event's window facts")))?
        .ok_or(NoWindow::InNone)?;
    let keyboard_focus = if focus {
        focus_read(about, platform, element)
    } else {
        None
    };
    Ok(Reads {
        window,
        programs,
        probe,
        keyboard_focus,
        kept,
    })
}

/// The facts of `window` and its programs, by which an element in it is judged and
/// placed: one read of each window, so that the two say the same of it, `window`'s being
/// `read` where that was read the moment before. `None` for a window that does not exist.
fn window_found<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    read: Option<WindowNow>,
) -> Call<Option<(Box<WindowFacts>, WindowPrograms)>> {
    let found = match read {
        Some(own) => owned_acceptance_of(platform, window, own)?,
        None => owned_acceptance(platform, window)?,
    };
    let Some((facts, owner)) = found else {
        return Ok(None);
    };
    let programs = WindowPrograms::read(platform, facts.window.process, owner)?;
    Ok(Some((facts, programs)))
}

/// The reads NVDA's focus handler makes once it has accepted the window:
/// what chooses the element's class, then its own keyboard focus, `None` for one
/// whose focus is allowed with no read.
fn focus_read<P: Apis>(
    about: &About<DesktopSaid>,
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Option<Result<bool, NoAnswer>> {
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
            return None;
        }
    }
    Some(has_focus(platform, element))
}

/// The probe of a window no rule decides: one of `probes` begun
/// in the last half second stands, as NVDA's `isUIAWindow` keeps its
/// answers. With it comes the window as it was last read for it, unless an application
/// was asked since.
fn standing_probe<P: Apis>(
    probes: &BTreeMap<WindowHandle, Probe>,
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<(Option<Probe>, Option<WindowNow>)> {
    // A window gone has no probe: its facts, read next, say it is gone.
    let Some((seen, by_rules)) = judged(platform, window)? else {
        return Ok((None, None));
    };
    if by_rules.is_some() {
        return Ok((None, Some(seen.now)));
    }
    let began_us = platform.now().map_err(Into::into)?.0;
    let standing = probes.get(&window);
    let standing = standing.filter(|probe| probe_stands(probe.began_us, began_us));
    if let Some(standing) = standing {
        return Ok((Some(*standing), Some(seen.now)));
    }
    match probe(platform, &seen) {
        Ok((probe, now)) => Ok((Some(probe), Some(now))),
        Err(CallError::Gone(_)) => Ok((None, None)),
        Err(error @ CallError::Missed(_)) => Err(error),
        Err(error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect)) => {
            let _ = error.into_message("a checked event's probe");
            Ok((None, None))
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
