//! What Core's acceptance test judges a window by: its place among the
//! windows, and what is in front.

use std::collections::BTreeMap;

use verbatim_model::class::Class;
use verbatim_model::objects::WindowRelation;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::window::{Active, InFront, Topmost, WindowFacts};
use verbatim_windows_calls::api::Ancestor;

use crate::window::{WindowNow, Windows};

/// What Windows says is in front, each `None` where Windows names none.
#[derive(Debug)]
struct Front {
    /// The foreground window, with its facts; `None` when Windows names
    /// none, or it has gone by the time its facts are read.
    foreground: Option<Foreground>,
    /// The active window of the foreground thread.
    active: Option<WindowHandle>,
}

/// The foreground window, with the facts a window is judged against.
#[derive(Debug)]
struct Foreground {
    /// The window.
    handle: WindowHandle,
    /// Its class.
    class: Class,
    /// The process that serves it.
    process: ServingProcess,
    /// Its root owner.
    root_owner: Option<WindowHandle>,
}

impl Front {
    /// What is in front now, each window it is of read as `windows` holds it.
    fn read_with<P: Windows>(platform: &mut P, windows: &mut ReadOnce) -> Result<Self, P::Miss> {
        let foreground = match platform.foreground()? {
            Some(handle) => {
                windows
                    .window(platform, handle)?
                    .map(|facts| -> Result<Foreground, P::Miss> {
                        Ok(Foreground {
                            handle,
                            class: facts.raw.class,
                            process: facts.process,
                            root_owner: platform.ancestor(handle, Ancestor::RootOwner)?,
                        })
                    })
            }
            None => None,
        };
        let thread = platform.foreground_thread()?;
        Ok(Self {
            foreground: foreground.transpose()?,
            active: thread.and_then(|thread| thread.active),
        })
    }

    /// Has a window's facts say how it stands to what is in front. No window
    /// stands to a missing one, as none does to NVDA's 0 for it
    /// (`eventHandler.py` 537 and 544 to 553).
    fn judge(&self, facts: &mut WindowFacts) {
        // What is in front is top-level, so it is over what has it as root.
        let relation = |window, root, to: WindowHandle| {
            if to == window {
                WindowRelation::Equal
            } else if to == root {
                WindowRelation::Under
            } else {
                WindowRelation::Outside
            }
        };
        let (window, root) = (facts.window.handle, facts.root.handle);
        let root_owner = facts.root_owner.handle;
        facts.foreground = self.foreground.as_ref().map(|front| InFront {
            window: front.handle,
            class: front.class.clone(),
            process: front.process,
            window_is: relation(window, root, front.handle),
            root_owner_is: relation(root_owner, root_owner, front.handle),
            same_root_owner: front.root_owner == Some(root_owner),
        });
        facts.active = self.active.map(|active| Active {
            window: active,
            window_is: relation(window, root, active),
        });
    }
}

/// The window at the top above another. The desktop has none above it, and is
/// its own top.
///
/// # Errors
///
/// `P`'s miss, a replay's alone.
pub fn top<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
    which: Ancestor,
) -> Result<Option<WindowHandle>, P::Miss> {
    if let Some(above) = platform.ancestor(window, which)? {
        return Ok(Some(above));
    }
    Ok(platform.desktop()?.filter(|desktop| *desktop == window))
}

/// The windows one [`WindowFacts`] is made from, each read once however many
/// of its places the window has, so that the facts hold one moment of each. It
/// is made for one such answer and dropped with it. What else a message holds of
/// a window, such as its element's place, is read apart.
#[derive(Default)]
struct ReadOnce(BTreeMap<WindowHandle, Option<WindowNow>>);

impl ReadOnce {
    /// `window` as it was when this first read it, `None` if it did not exist.
    fn window<P: Windows>(
        &mut self,
        platform: &mut P,
        window: WindowHandle,
    ) -> Result<Option<WindowNow>, P::Miss> {
        if let Some(read) = self.0.get(&window) {
            return Ok(read.clone());
        }
        let read = platform.window(window)?;
        self.0.insert(window, read.clone());
        Ok(read)
    }
}

/// The facts Core's acceptance test judges a window by, from calls to
/// Windows alone, each window read once. A window that does not exist is
/// none.
///
/// # Errors
///
/// `P`'s miss, a replay's alone.
pub fn acceptance<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
) -> Result<Option<Box<WindowFacts>>, P::Miss> {
    Ok(owned_acceptance(platform, window)?.map(|(facts, _)| facts))
}

/// The same, with the process Windows names as the window's owner, which for a
/// console window is its client and not the console host that serves it.
///
/// # Errors
///
/// `P`'s miss, a replay's alone.
pub fn owned_acceptance<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
) -> Result<Option<(Box<WindowFacts>, Pid)>, P::Miss> {
    accepted(platform, window, ReadOnce::default())
}

/// The same of `window`, which its caller read as `own` the moment before, with no call
/// into an application since, so that it is not read again.
///
/// # Errors
///
/// `P`'s miss, a replay's alone.
pub fn owned_acceptance_of<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
    own: WindowNow,
) -> Result<Option<(Box<WindowFacts>, Pid)>, P::Miss> {
    accepted(
        platform,
        window,
        ReadOnce(BTreeMap::from([(window, Some(own))])),
    )
}

/// The facts of `window` and its owner, each window read once, those in `windows`
/// already.
fn accepted<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
    mut windows: ReadOnce,
) -> Result<Option<(Box<WindowFacts>, Pid)>, P::Miss> {
    let Some(own) = windows.window(platform, window)? else {
        return Ok(None);
    };
    let Some(root) = top(platform, window, Ancestor::Root)? else {
        return Ok(None);
    };
    let Some(root_owner) = top(platform, window, Ancestor::RootOwner)? else {
        return Ok(None);
    };
    let parent = platform.ancestor(window, Ancestor::Parent)?;
    let front = Front::read_with(platform, &mut windows)?;
    let parent = match parent {
        Some(parent) => windows.window(platform, parent)?,
        None => None,
    };
    let Some(root_now) = windows.window(platform, root)? else {
        return Ok(None);
    };
    let desktop = platform.desktop()? == Some(window);
    let Some(root_owner_now) = windows.window(platform, root_owner)? else {
        return Ok(None);
    };
    let owner = own.program;
    let mut facts = WindowFacts {
        parent: parent.map(|parent| parent.raw),
        topmost: Topmost::of(own.topmost, root_now.topmost),
        foreground: None,
        active: None,
        desktop,
        window: own.facet(window),
        root: root_now.facet(root),
        root_owner: root_owner_now.facet(root_owner),
    };
    front.judge(&mut facts);
    Ok(Some((Box::new(facts), owner)))
}

#[cfg(test)]
mod tests;
