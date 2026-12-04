//! An event as a reader hears it: what the callback stamps on it, and the
//! calls NVDA's handler for it makes as it is delivered, which the
//! listener's check worker makes (ADR 0003, "Terms"). Core judges what they
//! find.

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{Id, MergeKey, Merged, Tell, Time, Told};
use verbatim_model::property::{
    PropertyAnswer, PropertyId, PropertyValue, PropertyValues, RuntimeId,
};
use verbatim_model::request::{MsaaIds, NodeWindow, Probe, probe_stands};
use verbatim_model::tell::{AcceptanceFacts, Payload, Read, Relation, TellWindow, WindowFacet};
use verbatim_model::{Pid, Role, WindowHandle};

use crate::arena::Lent;
use crate::node::{backend_by_class, has_usable_provider, nearest_window, place, top};
use crate::platform::{Access, Ancestor, Condition, Platform, Transit, Value, Walk};
use crate::values::{self, uia};

/// An event, as the callback that heard it posts it. The callback reads
/// Windows' own state and the event's cache, and decides nothing.
#[derive(Debug)]
pub struct Heard<E> {
    /// What it says.
    pub about: About,
    /// The object it names.
    pub object: Object<E>,
}

/// What an event says beside its object.
#[derive(Clone, Debug)]
pub struct About {
    /// What happened.
    pub kind: EventKind,
    /// The process that serves the object.
    pub process: Pid,
    /// What Windows says of that process, `None` once it has ended.
    // PERF(port): read again for each event, as the callback keeps nothing.
    pub running: Option<Running>,
    /// The thread that raised it, 0 when none is known.
    pub thread: u32,
    /// When it arrived.
    pub at: Time,
    /// Its window, if that was hung then.
    pub hung: Option<Box<AcceptanceFacts>>,
    /// The properties its kind caches.
    pub cached: PropertyValues,
    /// What its kind brings beyond them.
    pub payload: Payload,
}

/// A process that had not ended as an event arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// When it was created ([`verbatim_model::peer::ProcessKey`]).
    pub created: Option<u64>,
    /// Its executable's name, empty for one that Windows lets no one open.
    pub identity: String,
}

impl About {
    /// The event as Core is told it, with no id and nothing found.
    #[must_use]
    pub fn tell(self, object: Told, window: TellWindow) -> Tell {
        Tell {
            ids: Vec::new(),
            kind: self.kind,
            process: self.process,
            thread: self.thread,
            at: self.at,
            object,
            cached: self.cached,
            payload: self.payload,
            window,
            owners: Vec::new(),
            checked: None,
        }
    }

    /// The report that its window is hung, if it is. No reader keeps a mark
    /// of one: Core alone judges when a stall begins and ends.
    #[must_use]
    pub fn hang(&self) -> Option<Tell> {
        let facts = self.hung.clone()?;
        let about = Self {
            kind: EventKind::HungWindow,
            cached: PropertyValues::default(),
            payload: Payload::None,
            ..self.clone()
        };
        let window = Told::Msaa(MsaaIds {
            window: facts.window.handle,
            object: 0,
            child: 0,
        });
        Some(about.tell(window, TellWindow::Found(facts)))
    }
}

/// The object an event names.
#[derive(Debug)]
pub enum Object<E> {
    /// A UI Automation element.
    Uia {
        /// It.
        element: Transit<E>,
        /// Its runtime id, from the event's cache.
        runtime_id: RuntimeId,
    },
    /// An MSAA object.
    Msaa(Box<Msaa>),
}

/// An MSAA object an event names, with what Windows says as it arrives.
#[derive(Clone, Debug)]
pub struct Msaa {
    /// Its ids.
    pub ids: MsaaIds,
    /// Its window, with its facts ([`acceptance`]).
    pub window: TellWindow,
    /// For a foreground event, its window's owners, nearest first.
    pub owners: Vec<WindowHandle>,
    /// The foreground window.
    pub front: Option<WindowHandle>,
}

/// The calls to make as an event is delivered.
#[derive(Debug)]
pub struct EventCheck<E> {
    /// The event.
    pub about: About,
    /// The element it names.
    pub element: Transit<E>,
    /// Its runtime id.
    pub runtime_id: RuntimeId,
    /// The kept elements with its runtime id, whose focus is read.
    pub kept: Vec<(Id, Lent<E>)>,
    /// The application's probes of the last half second.
    pub probes: Vec<Probe>,
}

/// What the calls found.
#[derive(Debug)]
pub struct CheckedEvent<E> {
    /// The event, with the properties found beside those that came with it.
    pub about: About,
    /// The runtime id of the element it names.
    pub runtime_id: RuntimeId,
    /// The element.
    pub element: Transit<E>,
    /// Its nearest window, in which its root can keep it.
    pub place: Option<NodeWindow>,
    /// That window's facts.
    pub window: TellWindow,
    /// The probe of its window that stands, when its class does not say.
    pub probe: Option<Probe>,
    /// Whether it has the keyboard focus, when read.
    pub keyboard_focus: Option<Read<bool>>,
    /// Whether each kept element still has it.
    pub kept: Vec<(Id, Read<bool>)>,
    /// Whether it has a previous sibling, when read.
    pub previous_sibling: Option<Read<bool>>,
}

impl<E> EventCheck<E> {
    /// What a newer event replaces it by.
    pub(crate) fn merge_key(&self) -> Option<MergeKey> {
        let element = Merged::Element(self.runtime_id.clone());
        self.about.kind.merge_key(&self.about.payload, element)
    }

    /// The elements it holds, to release when its calls are not made.
    pub(crate) fn leavings(self) -> Vec<Transit<E>> {
        let kept = self.kept.into_iter().map(|(_, kept)| kept.element);
        kept.chain([self.element]).collect()
    }
}

impl<E: Clone> EventCheck<E> {
    /// Makes the calls, in the order of NVDA's handler for the event
    /// (`UIAHandler/__init__.py` 874 to 960 for a focus, 819 to 832 for the
    /// others, and 1114 to 1119 for a notification).
    pub(crate) fn run<P: Platform<Element = E>>(self, platform: &mut P) -> CheckedEvent<E> {
        let element = self.element.clone().arrive();
        let notification = self.about.kind == EventKind::UiaNotification;
        let focus = matches!(
            self.about.kind,
            EventKind::UiaFocus | EventKind::UiaMenuOpened
        );
        let mut found = CheckedEvent {
            element: self.element.clone(),
            place: None,
            window: TellWindow::NoWindow,
            about: self.about.clone(),
            runtime_id: self.runtime_id.clone(),
            probe: None,
            keyboard_focus: None,
            kept: Vec::new(),
            previous_sibling: None,
        };
        let window = match nearest_window(platform, &element) {
            Ok(Some(window)) => window,
            Ok(None) => return found,
            // NVDA's notification handler takes a failed walk as no window.
            Err(_) if notification => return found,
            Err(_) => {
                found.window = TellWindow::Failed;
                return found;
            }
        };
        if !notification {
            found.probe = self.probe(platform, window);
        }
        if focus {
            let kept = self.kept.iter();
            let kept =
                kept.map(|(id, kept)| (*id, has_focus(platform, &kept.element.clone().arrive())));
            found.kept = kept.collect();
        }
        found.window = acceptance(platform, window);
        found.place = place(platform, window).ok().map(|(window, _)| window);
        if focus {
            self.focus_reads(platform, &element, &mut found);
        }
        found
    }

    /// The reads NVDA's focus handler makes once it has accepted the window:
    /// what chooses the element's class, then its own keyboard focus.
    fn focus_reads<P: Platform<Element = E>>(
        &self,
        platform: &mut P,
        element: &E,
        found: &mut CheckedEvent<E>,
    ) {
        let cached = |id| {
            self.about
                .cached
                .answer(id)
                .and_then(|answer| answer.value.as_ref())
        };
        let is = |role| cached(PropertyId::Role) == Some(&PropertyValue::Role(role));
        let class = |name: &str| {
            cached(PropertyId::ClassName) == Some(&PropertyValue::Text(name.to_owned()))
        };
        let unnamed = cached(PropertyId::Name).is_none();
        if is(Role::MenuItem) && class("NetUITWMenuItem") && unnamed {
            let sibling = platform.walk(element, Walk::Previous, &Condition::Raw, &[]);
            let sibling = match sibling {
                Ok(sibling) => Read::Answered(sibling.is_some()),
                Err(_) => Read::Failed,
            };
            found.previous_sibling = Some(sibling);
            // NVDA's placeholder, whose focus is allowed with no read.
            if sibling != Read::Answered(true) {
                return;
            }
        }
        // The task switcher's item is told by its parent.
        if is(Role::ListItem) && class("ListViewItem") {
            let parent = values::parent_automation_id(platform, element);
            let answers = &mut found.about.cached.0;
            answers.retain(|answer| answer.id != PropertyId::ParentAutomationId);
            answers.push(PropertyAnswer {
                id: PropertyId::ParentAutomationId,
                // As NVDA's, a parent that cannot be read is no switcher.
                value: parent.ok().flatten().map(PropertyValue::Text),
            });
        }
        found.keyboard_focus = Some(has_focus(platform, element));
    }

    /// The probe of a window its class does not decide: one begun in the
    /// last half second stands, as NVDA's `isUIAWindow` keeps its answers.
    fn probe<P: Platform>(&self, platform: &mut P, window: WindowHandle) -> Option<Probe> {
        if backend_by_class(platform, window).is_some() {
            return None;
        }
        let began_us = platform.now().0;
        let standing = self
            .probes
            .iter()
            .find(|probe| probe.window == window && probe_stands(probe.began_us, began_us));
        if let Some(standing) = standing {
            return Some(*standing);
        }
        Some(Probe {
            window,
            thread: platform.window(window)?.thread,
            provider: has_usable_provider(platform, window),
            began_us,
        })
    }
}

fn has_focus<P: Platform>(platform: &mut P, element: &P::Element) -> Read<bool> {
    match platform.current(element, uia::HAS_KEYBOARD_FOCUS, Access::Plain) {
        Ok(Value::Bool(focused)) => Read::Answered(focused),
        _ => Read::Failed,
    }
}

fn facet<P: Platform>(platform: &mut P, handle: WindowHandle) -> Option<WindowFacet> {
    let facts = platform.window(handle)?;
    Some(WindowFacet {
        handle,
        class: facts.class,
        process: facts.process,
        thread: facts.thread,
    })
}

/// The window an MSAA event is taken to name, with its facts: the desktop for
/// none, and for one that has gone with the menu, the popup or the switcher
/// that ended (`IAccessibleHandler/internalWinEventHandler.py` 112 to 136).
pub fn named_window<P: Platform>(
    platform: &mut P,
    kind: EventKind,
    window: Option<WindowHandle>,
) -> Option<(WindowHandle, TellWindow)> {
    let ends = matches!(
        kind,
        EventKind::SwitchEnd | EventKind::MenuEnd | EventKind::PopupEnd
    );
    let window = match window {
        Some(window) if !ends || platform.window(window).is_some() => window,
        _ => platform.desktop()?,
    };
    Some((window, acceptance(platform, window)))
}

/// The facts Core's acceptance test judges a window by, from calls to
/// Windows alone. A window that does not exist is none.
pub fn acceptance<P: Platform>(platform: &mut P, window: WindowHandle) -> TellWindow {
    let facts = facts(platform, window);
    facts.map_or(TellWindow::NoWindow, |facts| {
        TellWindow::Found(Box::new(facts))
    })
}

fn facts<P: Platform>(platform: &mut P, window: WindowHandle) -> Option<AcceptanceFacts> {
    /// Windows' own null handle, as the facts name no window.
    const NONE: WindowHandle = WindowHandle(0);
    let own = platform.window(window)?;
    let root = top(platform, window, Ancestor::Root)?;
    let root_owner = top(platform, window, Ancestor::RootOwner)?;
    let parent = platform.ancestor(window, Ancestor::Parent);
    let foreground = platform.foreground().unwrap_or(NONE);
    let foregrounds = platform.ancestor(foreground, Ancestor::RootOwner);
    let foreground_root_owner = foregrounds.unwrap_or(NONE);
    let active = platform.foreground_thread();
    let active_window = active.and_then(|thread| thread.active).unwrap_or(NONE);
    let mut relation = |window, to| {
        if window == to {
            Relation::Equal
        } else if platform.is_child(to, window) {
            Relation::Under
        } else {
            Relation::Outside
        }
    };
    let window_to_foreground = relation(window, foreground);
    let root_owner_to_foreground = relation(root_owner, foreground);
    let window_to_active = relation(window, active_window);
    let owner_hidden = platform.window(root_owner)?.hidden_frame;
    Some(AcceptanceFacts {
        parent_class: parent
            .and_then(|parent| platform.window(parent))
            .map_or_else(String::new, |parent| parent.class),
        window_topmost: own.topmost,
        root_topmost: platform.window(root)?.topmost,
        foreground,
        foreground_root_owner,
        window_to_foreground,
        root_owner_to_foreground,
        root_owner_is_foregrounds: root_owner == foreground_root_owner,
        active_window,
        window_to_active,
        desktop: platform.desktop() == Some(window),
        hidden_frame: own.hidden_frame,
        hidden_frame_owned: owner_hidden && !own.hidden_frame,
        window: facet(platform, window)?,
        root: facet(platform, root)?,
        root_owner: facet(platform, root_owner)?,
    })
}
