//! The navigator object's commands: NVDA's object navigation scripts
//! (`globalCommands.py` 1488 to 1903, 3402 to 3417 and 4606 to 4676), each a
//! global command whose job reads the navigator at its first turn, asks, and
//! writes the navigator once from its answer (`docs/design/objects.md`,
//! "Commands").

mod simple;

use std::marker::PhantomData;

use verbatim_model::peer::batch::StepRefusal;
use verbatim_model::peer::batch::{Check, Condition, Point, PointOf, StepHolds, Subject};
use verbatim_model::peer::step::{
    Activate, Caret, IsOneOf, Read, ReadRange, ReadText, Related, Select, TakeFocus,
};
use verbatim_model::peer::{StepFailed, Unanswered, property_set, props};
use verbatim_model::{ActionName, Message, Phrase, Role, State, TextDetails, TextUnit};

use self::simple::{Content, Facts, Formatting, Next, Presentation, Walk, Way};
use super::CommandName;
use super::ControlRead;
use super::announcement::{self, Reason, Said};
use super::behaviours::{self, Is, Rules};
use super::editable_text::spoken;
use crate::core::Core;
use crate::machinery::commands::{self, Command, Flags, Pressed, Scope, Session};
use crate::machinery::cx::Cx;
use crate::machinery::failure::{GaveUp, WorkFailed};
use crate::machinery::focus::FocusNode;
use crate::machinery::navigator::{At, NavigatorObject, Reached, Review};
use crate::machinery::queue::{Entry, Running};
use crate::machinery::settings::{
    FollowFocus, ReportTableCellCoords, ReportTables, SimpleReviewMode,
};
use crate::machinery::speech::Span;
use crate::machinery::text::{HeldRange, TextPos};
use crate::machinery::what::On;
use crate::machinery::work::{ClickAt, Clicked, Clipboard, ScreenPoint, Shell};

property_set! {
    /// What the simple tree's classification reads of each object
    /// (`NVDAObjects/__init__.py` 910 to 980; `UIA/__init__.py` 2121 to
    /// 2128).
    // TODO(port): `ChildCount` and `SystemMenu`, with the presentation
    // classes that read them (`docs/design/objects.md`, "The simple tree").
    pub struct Classified, ClassifiedFields {
        role: props::Role,
        states: props::States,
        name: props::Name,
        value: props::Value,
        description: props::Description,
        text_pattern: props::HasTextPattern,
        is_content: props::IsContent,
    }
}

property_set! {
    /// What activate reads for the point it clicks: an object's rectangle
    /// and states, for one with no text interface (`NVDAObjects/__init__.py`
    /// 72 to 75 and 1605 to 1614).
    pub struct Placed, PlacedFields {
        rect: props::Rect,
        states: props::States,
    }
}

/// The navigator's scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// `navigatorObject_parent`.
    Parent,
    /// `navigatorObject_next`.
    Next,
    /// `navigatorObject_previous`.
    Previous,
    /// `navigatorObject_firstChild`.
    FirstChild,
    /// `navigatorObject_nextInFlow`.
    NextInFlow,
    /// `navigatorObject_previousInFlow`.
    PreviousInFlow,
    /// `navigatorObject_current`.
    Current,
    /// `navigatorObject_toFocus`.
    ToFocus,
    /// `navigatorObject_moveFocus`.
    MoveFocus,
    /// `review_activate`.
    Activate,
    /// `toggleSimpleReviewMode`.
    ToggleSimpleReview,
    /// `toggleFocusMovesNavigatorObject`.
    ToggleFollowFocus,
}

/// The scripts NVDA allows on the lock screen (`utils/security.py` 110 to
/// 123).
const SAFE: Flags = Flags::DEFAULT.safe_on_lock_screen();

/// A command of `script`, bound to `gestures`.
macro_rules! navigator {
    ($script:ident, $flags:expr, [$($gesture:literal),*]) => {
        Command::new(
            CommandName::Navigator(Script::$script),
            Scope::Global(|press| Job { script: Script::$script, press }.into()),
            &[$($gesture),*],
            $flags,
        )
    };
}

/// The navigator's commands, with NVDA's gestures as `GestureId` spells
/// them, the laptop layout's under `kb(laptop)`.
// TODO(port): the in-flow commands' local layouts (`locale/*/gestures.ini`),
// with the configurability phase's layouts; touch gestures.
pub const COMMANDS: &[Command] = &[
    navigator!(
        Parent,
        SAFE,
        ["kb:numpad8+verbatim", "kb(laptop):shift+uparrow+verbatim"]
    ),
    navigator!(
        Next,
        SAFE,
        [
            "kb:numpad6+verbatim",
            "kb(laptop):rightarrow+shift+verbatim"
        ]
    ),
    navigator!(
        Previous,
        SAFE,
        ["kb:numpad4+verbatim", "kb(laptop):leftarrow+shift+verbatim"]
    ),
    navigator!(
        FirstChild,
        SAFE,
        ["kb:numpad2+verbatim", "kb(laptop):downarrow+shift+verbatim"]
    ),
    navigator!(
        NextInFlow,
        SAFE,
        ["kb:numpad3+verbatim", "kb(laptop):]+shift+verbatim"]
    ),
    navigator!(
        PreviousInFlow,
        SAFE,
        ["kb:numpad9+verbatim", "kb(laptop):[+shift+verbatim"]
    ),
    navigator!(
        Current,
        SAFE,
        ["kb:numpad5+verbatim", "kb(laptop):o+shift+verbatim"]
    ),
    navigator!(
        ToFocus,
        SAFE,
        ["kb:numpadminus+verbatim", "kb(laptop):backspace+verbatim"]
    ),
    navigator!(
        MoveFocus,
        SAFE,
        [
            "kb:numpadminus+shift+verbatim",
            "kb(laptop):backspace+shift+verbatim"
        ]
    ),
    navigator!(
        Activate,
        SAFE,
        ["kb:numpadenter+verbatim", "kb(laptop):enter+verbatim"]
    ),
    navigator!(ToggleSimpleReview, Flags::DEFAULT, []),
    navigator!(ToggleFollowFocus, Flags::DEFAULT, ["kb:7+verbatim"]),
];

/// A navigator command's job.
#[derive(Debug)]
pub struct Job {
    script: Script,
    press: Pressed,
}

impl Job {
    /// The job of `press` running `script`, for a test that stamps the press
    /// itself.
    #[cfg(test)]
    pub(crate) const fn of(script: Script, press: Pressed) -> Self {
        Self { script, press }
    }

    /// The press it was bound to.
    pub(crate) const fn pressed(&self) -> &Pressed {
        &self.press
    }
}

impl From<Job> for super::Job {
    fn from(job: Job) -> Self {
        Self::Navigator(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "navigator"
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(run(cx, self))
    }
}

/// A tree move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Move {
    Parent,
    Next,
    Previous,
    FirstChild,
    NextInFlow,
    PreviousInFlow,
}

impl Move {
    /// What is said when there is none.
    const fn edge(self) -> Message {
        match self {
            Self::Parent => Message::NoContainingObject,
            Self::Next | Self::NextInFlow => Message::NoNextObject,
            Self::Previous | Self::PreviousInFlow => Message::NoPreviousObject,
            Self::FirstChild => Message::NoObjectsInside,
        }
    }
}

/// What a command found when it read the navigator.
#[derive(Debug)]
struct Navigator {
    /// The object.
    object: NavigatorObject,
    /// Its review position.
    review: Review,
    /// The committed focus, when it is the navigator.
    on_focus: Option<FocusNode>,
}

async fn run(mut cx: Cx, job: Job) -> Result<(), GaveUp> {
    let Job { script, press } = job;
    let (at, focus) = cx.decide(|core, &()| (core.navigator(), core.focus().node()), &());
    let count = cx.read(Core::press_count);
    let navigator = match at {
        At::Unheld => None,
        At::Focus { focus, review } => Some(Navigator {
            object: focus.navigator_object(),
            review,
            on_focus: Some(focus),
        }),
        At::Object { object, review } => Some(Navigator {
            object,
            review,
            on_focus: None,
        }),
    };
    match script {
        Script::ToggleSimpleReview => {
            let on = !cx.read(Core::setting::<SimpleReviewMode>);
            cx.set_setting::<SimpleReviewMode>(on, &press);
            let said = if on {
                Message::SimpleReviewModeOn
            } else {
                Message::SimpleReviewModeOff
            };
            cx.say([Span::message(said)]);
            Ok(())
        }
        Script::ToggleFollowFocus => {
            let on = !cx.read(Core::setting::<FollowFocus>);
            cx.set_setting::<FollowFocus>(on, &press);
            let said = if on {
                Message::FocusMovesNavigatorOn
            } else {
                Message::FocusMovesNavigatorOff
            };
            cx.say([Span::message(said)]);
            Ok(())
        }
        Script::ToFocus => to_focus(&mut cx, focus).await,
        Script::MoveFocus => {
            if let Some(navigator) = navigator {
                return move_focus(&mut cx, navigator, count).await;
            }
            cx.say([Span::message(Message::NoFocus)]);
            Ok(())
        }
        Script::Current => {
            if let Some(navigator) = navigator {
                return current(&mut cx, &navigator, count).await;
            }
            unheld(&mut cx);
            Ok(())
        }
        Script::Activate => {
            if let Some(navigator) = navigator {
                return activate(&mut cx, navigator).await;
            }
            unheld(&mut cx);
            Ok(())
        }
        Script::Parent => moves(&mut cx, navigator, focus, Move::Parent).await,
        Script::Next => moves(&mut cx, navigator, focus, Move::Next).await,
        Script::Previous => moves(&mut cx, navigator, focus, Move::Previous).await,
        Script::FirstChild => moves(&mut cx, navigator, focus, Move::FirstChild).await,
        Script::NextInFlow => moves(&mut cx, navigator, focus, Move::NextInFlow).await,
        Script::PreviousInFlow => moves(&mut cx, navigator, focus, Move::PreviousInFlow).await,
    }
}

/// "No navigator object" (1520, 1743, 1774, 1803, 1833).
fn unheld(cx: &mut Cx) {
    cx.say([Span::message(Message::NoNavigatorObject)]);
}

/// Whether the object is below the lock screen while Windows is locked,
/// NVDA's `objectBelowLockScreenAndWindowsIsLocked` (`utils/security.py`
/// 155 to 199): never while no session is locked, and, until the lock's
/// port judges each object, every object while one is (Claude, 2026-12-09).
// TODO(port): `_isObjectBelowLockScreen` (`utils/security.py` 211 to 298),
// which judges the object's window by z-order, with the lock state's port
// (`docs/porting/state.md`, "The lock"). No session is locked until then.
fn below_lock_screen() -> bool {
    match commands::session_now() {
        Session::Unlocked => false,
        Session::Locked => true,
    }
}

/// Says that the action is refused below the lock screen.
fn say_locked(cx: &mut Cx) {
    cx.say([Span::message(Message::WindowsLocked)]);
}

/// A failure the moves say as an edge, as NVDA's relations answer `None`
/// on a failure (`UIA/__init__.py` 2162 to 2164; `IAccessibleHandler`
/// 494 to 499): every one but the user's leaving and a defect.
fn edge_of(why: Unanswered) -> Result<(), GaveUp> {
    match why {
        Unanswered::NotThere | Unanswered::NotResponding | Unanswered::ReaderEnded => Ok(()),
        Unanswered::Left | Unanswered::Malformed => Err(why.into()),
    }
}

/// The object reached, read with the announcement's set.
struct Arrived {
    object: NavigatorObject,
    read: ControlRead,
    identity: Option<verbatim_model::peer::Identity>,
    reached: Reached,
}

/// A move: the full tree's one relation, or the simple tree's walk, by
/// `SimpleReviewMode`; the in-flow moves walk the simple tree always.
async fn moves(
    cx: &mut Cx,
    navigator: Option<Navigator>,
    focus: Option<FocusNode>,
    by: Move,
) -> Result<(), GaveUp> {
    let Some(navigator) = navigator else {
        unheld(cx);
        return Ok(());
    };
    let simple = cx.read(Core::setting::<SimpleReviewMode>)
        || matches!(by, Move::NextInFlow | Move::PreviousInFlow);
    let candidates = match &navigator.on_focus {
        Some(_) => None,
        None => focus
            .as_ref()
            .and_then(|focus| navigator.object.candidates_beside(focus)),
    };
    let arrived = if simple {
        let found = match by {
            Move::Parent => simple_parent(cx, &navigator.object).await?,
            Move::Next => walk(cx, Walk::next(navigator.object.clone(), Way::Forward)).await?,
            Move::Previous => walk(cx, Walk::next(navigator.object.clone(), Way::Back)).await?,
            Move::FirstChild => {
                walk(cx, Walk::child(navigator.object.clone(), Way::Forward)).await?
            }
            Move::NextInFlow => next_in_flow(cx, &navigator.object).await?,
            Move::PreviousInFlow => previous_in_flow(cx, &navigator.object).await?,
        };
        match found {
            Some(object) => arrive(cx, object, candidates).await?,
            None => None,
        }
    } else {
        full(cx, &navigator.object, by, candidates).await?
    };
    let Some(arrived) = arrived else {
        cx.say([Span::message(by.edge())]);
        return Ok(());
    };
    if below_lock_screen() {
        say_locked(cx);
        return Ok(());
    }
    let Arrived {
        object,
        read,
        identity,
        reached,
    } = arrived;
    let handle = match (&reached, &focus) {
        (Reached::TheFocus, Some(focus)) => cx.focus_handle(focus),
        (Reached::TheFocus | Reached::Other, _) => None,
    };
    cx.change(move |core| core.navigation.moved(object, reached));
    let presented = presented(&read, identity.as_ref());
    announcement::speak_object(cx, handle.as_ref(), &presented, Reason::Focus);
    Ok(())
}

/// How the announcement presents what was read.
fn presented(
    read: &ControlRead,
    identity: Option<&verbatim_model::peer::Identity>,
) -> announcement::Presented {
    let (read, class) = read.split(identity);
    let rules = Rules::loaded();
    let behaviours = behaviours::of(&class, &rules);
    announcement::Presented::of(&read, behaviours::Judged::chosen(behaviours), &rules)
}

/// One relation of the full tree, and whether the object reached is the
/// committed focus, in one batch (`docs/design/objects.md`, "The full
/// tree").
async fn full(
    cx: &mut Cx,
    object: &NavigatorObject,
    by: Move,
    candidates: Option<verbatim_model::peer::batch::Candidates>,
) -> Result<Option<Arrived>, GaveUp> {
    let relation = match by {
        Move::Parent => verbatim_model::peer::batch::Relation::Parent,
        Move::Next => verbatim_model::peer::batch::Relation::NextSibling,
        Move::Previous => verbatim_model::peer::batch::Relation::PreviousSibling,
        Move::FirstChild | Move::NextInFlow | Move::PreviousInFlow => {
            verbatim_model::peer::batch::Relation::FirstChild
        }
    };
    let mut plan = object.plan();
    let related = plan.about(|subject| Related::<ControlRead> {
        subject,
        relation,
        set: PhantomData,
    });
    let place = plan.place(&related)?;
    let same = candidates.map(|candidates| {
        let condition = Condition {
            test: StepHolds {
                on: place,
                check: Check::Found,
            },
            negated: false,
        };
        let subject = Subject::Item {
            of: place,
            index: 0,
        };
        plan.add_if(
            IsOneOf {
                subject,
                candidates,
            },
            condition,
        )
    });
    let (about, plan) = plan.asked();
    let mut got = match cx.ask(about, plan).await {
        Ok(got) => got,
        Err(why) => return edge_of(why).map(|()| None),
    };
    let Ok(found) = got.get(related) else {
        return Ok(None);
    };
    let Some(found) = found.into_iter().next() else {
        return Ok(None);
    };
    let reached = match same.map(|same| got.get(same)) {
        Some(Ok(Some(Some(_)))) => Reached::TheFocus,
        Some(Ok(Some(None) | None)) | None => Reached::Other,
        // A comparison that could not be made is not the focus, as NVDA's
        // `objectsEqual` that raised is false.
        Some(Err(StepFailed::NotThere | StepFailed::Failed | StepFailed::Refused(_))) => {
            Reached::Other
        }
    };
    Ok(Some(Arrived {
        object: NavigatorObject::reached(found.node),
        read: found.read,
        identity: found.identity,
        reached,
    }))
}

/// Reads the object a simple move found, and whether it is the committed
/// focus.
async fn arrive(
    cx: &mut Cx,
    object: NavigatorObject,
    candidates: Option<verbatim_model::peer::batch::Candidates>,
) -> Result<Option<Arrived>, GaveUp> {
    let mut plan = object.plan();
    let read = plan.about(|subject| Read::<ControlRead>::of(subject).with_node());
    let same = candidates.map(|candidates| {
        plan.about(|subject| IsOneOf {
            subject,
            candidates,
        })
    });
    let (about, plan) = plan.asked();
    let mut got = match cx.ask(about, plan).await {
        Ok(got) => got,
        Err(why) => return edge_of(why).map(|()| None),
    };
    let Ok(found) = got.get(read) else {
        return Ok(None);
    };
    let reached = match same.map(|same| got.get(same)) {
        Some(Ok(Some(_))) => Reached::TheFocus,
        Some(Ok(None)) | None => Reached::Other,
        Some(Err(StepFailed::NotThere | StepFailed::Failed | StepFailed::Refused(_))) => {
            Reached::Other
        }
    };
    Ok(Some(Arrived {
        object,
        read: found.read,
        identity: found.identity,
        reached,
    }))
}

/// The document formatting settings the classification reads.
fn formatting(core: &Core) -> Formatting {
    Formatting::new(
        core.setting::<ReportTables>(),
        core.setting::<ReportTableCellCoords>(),
    )
}

/// The object one `relation` from `of`, with its presentation: none when
/// there is none or the call failed, as NVDA's relation answers `None`.
///
/// # Errors
///
/// The user's leaving, a defect, and a classification whose read failed,
/// which NVDA's raised read ends saying nothing.
async fn related(
    cx: &mut Cx,
    of: &NavigatorObject,
    relation: verbatim_model::peer::batch::Relation,
) -> Result<Option<(NavigatorObject, Presentation)>, GaveUp> {
    let mut plan = of.plan();
    let related = plan.about(|subject| Related::<Classified> {
        subject,
        relation,
        set: PhantomData,
    });
    let (about, plan) = plan.asked();
    let mut got = match cx.ask(about, plan).await {
        Ok(got) => got,
        Err(why) => return edge_of(why).map(|()| None),
    };
    let Some(found) = got
        .get(related)
        .ok()
        .and_then(|nodes| nodes.into_iter().next())
    else {
        return Ok(None);
    };
    let object = NavigatorObject::reached(found.node);
    let read = found.read;
    let role = read.role().copied();
    // A static text with a text pattern is judged by its document's text
    // (`UIA/__init__.py` 1802 to 1814), one more question.
    let text = match (role, read.text_pattern()) {
        (Some(Role::StaticText), Some(true)) => document_text(cx, &object).await?,
        (Some(Role::StaticText), Some(false) | None) => basic_text(&read),
        (_, _) => String::new(),
    };
    // A UI Automation element is one with an identity and no MSAA ids.
    let uia = found
        .identity
        .as_ref()
        .is_some_and(|identity| identity.msaa_ids().is_none());
    let content = Content::of(read.is_content().copied(), uia);
    let facts = Facts::new(
        role,
        read.states().copied().unwrap_or_default(),
        (
            read.name().map(String::as_str),
            read.description().map(String::as_str),
        ),
        &text,
        content,
    );
    let presentation = simple::classify(&facts, cx.read(formatting));
    match presentation {
        Ok(presentation) => Ok(Some((object, presentation))),
        Err(simple::Unclassified) => Err(GaveUp::UNCLASSIFIED),
    }
}

/// NVDA's `basicText` (`NVDAObjects/__init__.py` 1450 to 1463): the name,
/// value and description that are not blank, joined by spaces.
fn basic_text(read: &Classified) -> String {
    let parts = [read.name(), read.value(), read.description()];
    let parts = parts
        .into_iter()
        .flatten()
        .filter(|part| !part.trim().is_empty());
    parts.map(String::as_str).collect::<Vec<_>>().join(" ")
}

/// The whole text of `object`'s document; empty when it cannot be read.
async fn document_text(cx: &mut Cx, object: &NavigatorObject) -> Result<String, GaveUp> {
    let mut plan = object.plan();
    let range = plan.about(|subject| ReadRange {
        subject,
        start: Point::Start,
        end: Point::End,
        through: None,
        trim: false,
    });
    let (about, plan) = plan.asked();
    match cx.ask(about, plan).await {
        Ok(mut got) => Ok(got
            .get(range)
            .map_or_else(|_| String::new(), |range| range.text)),
        Err(why) => edge_of(why).map(|()| String::new()),
    }
}

/// Runs a simple walk to its end: the object found, or none.
///
/// # Errors
///
/// As [`related`], and a walk cut at its bound, logged with nothing said.
async fn walk(
    cx: &mut Cx,
    mut walk: Walk<NavigatorObject>,
) -> Result<Option<NavigatorObject>, GaveUp> {
    let mut next = walk.question();
    loop {
        next = match next {
            Next::Ask { of, relation } => {
                let found = related(cx, &of, relation).await?;
                walk.answer(found)
            }
            Next::Found(object) => return Ok(Some(object)),
            Next::Edge => return Ok(None),
            Next::Cut => return Err(GaveUp::CUT),
        };
    }
}

/// NVDA's `simpleParent` (982 to 986): the nearest parent that is content.
async fn simple_parent(
    cx: &mut Cx,
    of: &NavigatorObject,
) -> Result<Option<NavigatorObject>, GaveUp> {
    let parent = verbatim_model::peer::batch::Relation::Parent;
    let mut at = of.clone();
    for _ in 0..simple::MAX_VISITS {
        match related(cx, &at, parent).await? {
            None => return Ok(None),
            Some((object, Presentation::Content)) => return Ok(Some(object)),
            Some((object, Presentation::Layout | Presentation::Unavailable)) => at = object,
        }
    }
    Err(GaveUp::CUT)
}

/// `navigatorObject_nextInFlow` (4618 to 4631): the simple first child, else
/// the simple next, else the nearest simple ancestor's simple next.
async fn next_in_flow(
    cx: &mut Cx,
    of: &NavigatorObject,
) -> Result<Option<NavigatorObject>, GaveUp> {
    if let Some(child) = walk(cx, Walk::child(of.clone(), Way::Forward)).await? {
        return Ok(Some(child));
    }
    if let Some(next) = walk(cx, Walk::next(of.clone(), Way::Forward)).await? {
        return Ok(Some(next));
    }
    let mut parent = simple_parent(cx, of).await?;
    while let Some(at) = parent {
        if let Some(next) = walk(cx, Walk::next(at.clone(), Way::Forward)).await? {
            return Ok(Some(next));
        }
        parent = simple_parent(cx, &at).await?;
    }
    Ok(None)
}

/// `navigatorObject_previousInFlow` (4656 to 4665): the simple previous, then
/// its simple last child repeatedly, else the simple parent.
async fn previous_in_flow(
    cx: &mut Cx,
    of: &NavigatorObject,
) -> Result<Option<NavigatorObject>, GaveUp> {
    let Some(mut found) = walk(cx, Walk::next(of.clone(), Way::Back)).await? else {
        return simple_parent(cx, of).await;
    };
    while let Some(last) = walk(cx, Walk::child(found.clone(), Way::Back)).await? {
        found = last;
    }
    Ok(Some(found))
}

/// `navigatorObject_current` (1515 to 1560): press 1 speaks the object for
/// `QUERY`; press 2 spells its text and press 3 copies it.
async fn current(cx: &mut Cx, navigator: &Navigator, count: u32) -> Result<(), GaveUp> {
    if below_lock_screen() {
        say_locked(cx);
        return Ok(());
    }
    let mut plan = navigator.object.plan();
    let read = plan.about(|subject| Read::<ControlRead>::of(subject).with_node());
    let (about, plan) = plan.asked();
    let found = cx.ask(about, plan).await?.get(read)?;
    if count == 0 {
        let presented = presented(&found.read, found.identity.as_ref());
        match &navigator.on_focus {
            Some(focus) => {
                if let Some(handle) = cx.focus_handle(focus) {
                    let on = On::Focus(handle);
                    announcement::speak(cx, &on, &presented, Reason::Query, Said::Object);
                }
            }
            None => announcement::speak_object(cx, None, &presented, Reason::Query),
        }
        return Ok(());
    }
    let text = object_text(cx, navigator, &found.read, found.identity.as_ref()).await?;
    if text.trim().is_empty() {
        return Ok(());
    }
    if count == 1 {
        cx.say(text.chars().map(Span::character).collect::<Vec<_>>());
        return Ok(());
    }
    copy(cx, text).await
}

/// The current object's text for presses 2 and 3 (1529 to 1554): for an
/// object with a text interface its name, then its selection or else its
/// line; for one without, its name and value.
async fn object_text(
    cx: &mut Cx,
    navigator: &Navigator,
    read: &ControlRead,
    identity: Option<&verbatim_model::peer::Identity>,
) -> Result<String, GaveUp> {
    let not_blank = |text: Option<&String>| text.filter(|text| !text.trim().is_empty()).cloned();
    let mut parts: Vec<String> = not_blank(read.name()).into_iter().collect();
    if !has_text(read, identity) {
        parts.extend(not_blank(read.value()));
        return Ok(parts.join(" "));
    }
    let mut plan = navigator.object.plan();
    let caret = plan.about(caret_of);
    let at = plan.point(&caret, PointOf::Caret)?;
    let line = plan.about(|subject| line_at(subject, at));
    let (about, plan) = plan.asked();
    let mut got = cx.ask(about, plan).await?;
    // No caret or selection: NVDA passes (1547 to 1549).
    let selected = got.get(caret).ok().and_then(|caret| caret.selection);
    let selection = match selected {
        Some(selection) => {
            let mut plan = navigator.object.plan();
            let range = plan.about(|subject| ReadRange {
                subject,
                start: Point::Held {
                    anchor: selection.start,
                    offset: 0,
                },
                end: Point::Held {
                    anchor: selection.end,
                    offset: 0,
                },
                through: None,
                trim: false,
            });
            let (about, plan) = plan.asked();
            cx.ask(about, plan)
                .await?
                .get(range)
                .ok()
                .map(|range| range.text)
        }
        None => None,
    };
    let text = selection.or_else(|| got.get(line).ok().map(|line| line.chunks.into_last().text));
    parts.extend(text.filter(|text| !text.is_empty()));
    Ok(parts.join(" "))
}

/// Whether an object has a text interface: a text pattern or the edit
/// field's behaviour, NVDA's `TextInfo != NVDAObjectTextInfo` (1529).
fn has_text(read: &ControlRead, identity: Option<&verbatim_model::peer::Identity>) -> bool {
    let (_, class) = read.split(identity);
    let rules = Rules::loaded();
    read.text_pattern().copied().unwrap_or(false)
        || behaviours::of(&class, &rules).has(Is::EditableText)
}

/// NVDA's `copyToClip(text, notify=True)` (`api.py` 399 to 425; `ui.py` 219
/// to 243): the text is written, read back and confirmed.
async fn copy(cx: &mut Cx, text: String) -> Result<(), GaveUp> {
    // A clipboard that could not be written or read back is "Unable to
    // copy", as NVDA's raised `OSError` is; work the user left, or answered
    // with another work's answer, gives up.
    let unworked = |why| match why {
        WorkFailed::Failed | WorkFailed::NotStarted => Ok(None),
        WorkFailed::Left | WorkFailed::Malformed => Err(GaveUp::from(why)),
    };
    let back = match cx.blocking(Clipboard::write(text.clone())).await {
        Ok(()) => match cx.blocking(Clipboard::read()).await {
            Ok(back) => back,
            Err(why) => unworked(why)?,
        },
        Err(why) => unworked(why)?,
    };
    let said = if back.as_deref() == Some(text.as_str()) {
        Span::phrase(Phrase::CopiedToClipboard(text))
    } else {
        Span::message(Message::UnableToCopy)
    };
    cx.say([said]);
    Ok(())
}

/// The caret of `subject`.
const fn caret_of(subject: Subject) -> Caret {
    Caret {
        subject,
        adopt: None,
        char_offset: false,
    }
}

/// The line of `subject`'s text at `at`.
const fn line_at(subject: Subject, at: Point) -> ReadText {
    ReadText {
        subject,
        at,
        unit: TextUnit::Line,
        movement: None,
        count: 1,
        details: TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }
}

/// `navigatorObject_toFocus` (1667 to 1683): the navigator becomes the
/// focus, its review position the caret when it has one, then "Move to
/// focus" and the focus's speech.
async fn to_focus(cx: &mut Cx, focus: Option<FocusNode>) -> Result<(), GaveUp> {
    let Some(focus) = focus else {
        cx.say([Span::message(Message::NoFocus)]);
        return Ok(());
    };
    if below_lock_screen() {
        say_locked(cx);
        return Ok(());
    }
    let mut plan = focus.navigator_object().plan();
    let caret = plan.about(caret_of);
    let read = plan.about(|subject| Read::<ControlRead>::of(subject).with_node());
    let (about, plan) = plan.asked();
    let mut got = cx.ask(about, plan).await?;
    // `_getTIAtCaret(True)` (2743 to 2761): the caret, collapsed.
    let review = match got.get(caret) {
        Ok(caret) => Review::Text {
            range: Box::new(HeldRange::collapsed(TextPos::new(caret.caret, 0))),
        },
        // No caret, or a caret call that failed: NVDA's `_getTIAtCaret`
        // catches both and falls back to the object's start, which the
        // unset review position stands for (`docs/design/objects.md`).
        Err(StepFailed::NotThere | StepFailed::Failed | StepFailed::Refused(_)) => Review::Unset,
    };
    cx.change(move |core| core.navigation.back_to_focus(review));
    cx.say([Span::message(Message::MoveToFocus)]);
    let found = got.get(read)?;
    if let Some(handle) = cx.focus_handle(&focus) {
        let presented = presented(&found.read, found.identity.as_ref());
        announcement::speak(
            cx,
            &On::Focus(handle),
            &presented,
            Reason::Focus,
            Said::Object,
        );
    }
    Ok(())
}

/// `navigatorObject_moveFocus` (1694 to 1730): press 1 says "Move focus" and
/// gives the navigator the focus; press 2 moves the caret to the review
/// position and speaks its line.
async fn move_focus(cx: &mut Cx, navigator: Navigator, count: u32) -> Result<(), GaveUp> {
    if count == 0 {
        cx.say([Span::message(Message::MoveFocus)]);
        if below_lock_screen() {
            say_locked(cx);
            return Ok(());
        }
        let mut plan = navigator.object.plan();
        let take = plan.about(|subject| TakeFocus { subject });
        let (about, plan) = plan.asked();
        // A failure says nothing more: "Move focus" was said (1704, 1712).
        let mut got = cx.ask(about, plan).await?;
        got.get(take)?;
        return Ok(());
    }
    if below_lock_screen() {
        say_locked(cx);
        return Ok(());
    }
    let mut plan = navigator.object.plan();
    let start = match navigator.review {
        Review::Text { range } => {
            let start = range.start();
            Point::Held {
                anchor: start.anchor().clone(),
                offset: start.offset(),
            }
        }
        Review::Unset => {
            let caret = plan.about(caret_of);
            plan.point(&caret, PointOf::Caret)?
        }
    };
    let select = plan.about(|subject| Select {
        subject,
        start: start.clone(),
        end: start,
        through: None,
    });
    let caret = plan.about(caret_of);
    let at = plan.point(&caret, PointOf::Caret)?;
    let line = plan.about(|subject| line_at(subject, at));
    let (about, plan) = plan.asked();
    let mut got = cx.ask(about, plan).await?;
    match got.get(select) {
        Ok(_) => {}
        Err(StepFailed::Refused(_) | StepFailed::NotThere) => {
            cx.say([Span::message(Message::NoCaret)]);
            return Ok(());
        }
        Err(why @ StepFailed::Failed) => return Err(why.into()),
    }
    let line = got.get(line)?.chunks.into_last();
    cx.say([spoken(&line.text, TextUnit::Line)]);
    Ok(())
}

/// `review_activate` (1862 to 1903): a click at the review position's start
/// for an object in the foreground, else the default action of the navigator
/// or its nearest parent that has one.
async fn activate(cx: &mut Cx, navigator: Navigator) -> Result<(), GaveUp> {
    if below_lock_screen() {
        say_locked(cx);
        return Ok(());
    }
    let click = click_at(cx, &navigator).await?;
    match cx.blocking(Shell::click(click)).await? {
        Clicked::Clicked => {
            cx.say([Span::message(Message::Activate)]);
            return Ok(());
        }
        // `pointAtStart`'s `LookupError`, which the script does not catch
        // (1878 to 1879): nothing.
        Clicked::NoPoint => return Ok(()),
        Clicked::NotInForeground => {}
    }
    let mut object = navigator.object;
    loop {
        let mut plan = object.plan();
        let action = plan.about(|subject| Activate { subject });
        let (about, plan) = plan.asked();
        match cx.ask(about, plan).await?.get(action) {
            Ok(name) => {
                let said = match name {
                    Some(ActionName::Invoke) => Span::message(Message::Invoke),
                    Some(ActionName::Named(name)) => Span::text(name),
                    // The name could not be read (1889 to 1892).
                    None => Span::message(Message::Activate),
                };
                cx.say([said]);
                return Ok(());
            }
            Err(StepFailed::Refused(StepRefusal::Unsupported)) => {}
            Err(why) => return Err(why.into()),
        }
        let parent = verbatim_model::peer::batch::Relation::Parent;
        let mut plan = object.plan();
        let related = plan.about(|subject| Related::<()> {
            subject,
            relation: parent,
            set: PhantomData,
        });
        let (about, plan) = plan.asked();
        let found = cx.ask(about, plan).await?.get(related)?;
        let Some(found) = found.into_iter().next() else {
            cx.say([Span::message(Message::NoAction)]);
            return Ok(());
        };
        object = NavigatorObject::reached(found.node);
    }
}

/// The click activate asks for: the review position's start for an object
/// with a text interface, else the object's top left unless its location is
/// irrelevant (`textInfos/__init__.py` 611 to 625; `NVDAObjects/__init__.py`
/// 72 to 75 and 1605 to 1614).
async fn click_at(cx: &mut Cx, navigator: &Navigator) -> Result<ClickAt, GaveUp> {
    let mut plan = navigator.object.plan();
    let read = plan.about(|subject| Read::<ControlRead>::of(subject).with_node());
    let placed = plan.about(Read::<Placed>::of);
    let start = match &navigator.review {
        Review::Text { range } => Point::Held {
            anchor: range.start().anchor().clone(),
            offset: range.start().offset(),
        },
        Review::Unset => {
            let caret = plan.about(caret_of);
            plan.point(&caret, PointOf::Caret)?
        }
    };
    let located = plan.about(|subject| verbatim_model::peer::step::Locate { subject, at: start });
    let (about, plan) = plan.asked();
    let mut got = cx.ask(about, plan).await?;
    let found = got.get(read)?;
    let window = found.window.handle;
    let at = if has_text(&found.read, found.identity.as_ref()) {
        let located = got.get(located).ok().and_then(|located| located.screen);
        located.map(|(x, y)| ScreenPoint::new(x, y))
    } else {
        let placed = got.get(placed)?;
        let states = placed.states().copied().unwrap_or_default();
        let irrelevant = states.contains(State::Invisible) || states.contains(State::Offscreen);
        let rect = placed
            .rect()
            .filter(|rect| rect.width > 0 && rect.height > 0);
        rect.filter(|_| !irrelevant)
            .map(|rect| ScreenPoint::new(rect.left, rect.top))
    };
    Ok(ClickAt::new(window, at))
}

// So a waiting job holds no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
};
