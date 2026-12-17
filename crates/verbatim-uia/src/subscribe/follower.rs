//! One registration on the registering thread: set up, moved to another element,
//! and closed.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::time::Instant;

use verbatim_log::{self as log, Category};
use verbatim_windows_calls::failure::{Call, CallError};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationEventHandlerGroup, IUIAutomationFocusChangedEventHandler,
    TreeScope, TreeScope_Element, TreeScope_Subtree,
};
use windows::core::AgileReference;

use super::handler::Handler;
use super::subscription::{Group, Part, Scope};
use super::thread::{
    Built, BuiltGroup, Client, Registered, SharedCache, Target, failed_call, log_call, timed_out,
};
use crate::com::Called as _;

/// What the registering thread holds for one registration: the handlers
/// with their cache requests, the groups built so far, the elements the
/// groups are registered on, and the focus handlers registered on the
/// client.
pub(super) struct Follower {
    /// Which registration this is, for the log.
    pub(super) id: u64,
    built: Vec<Built>,
    /// Where each group's handlers add the failed cached reads their
    /// callbacks make.
    failed_reads: Arc<AtomicU32>,
    /// The desktop's root element, fetched before a focus handler was
    /// registered, for the group to be registered on, as NVDA registers its
    /// global group on the root it fetched first.
    desktop_root: Option<IUIAutomationElement>,
    groups: Vec<BuiltGroup>,
    registered: Vec<Registered>,
    /// The groups a move no longer wanted whose removal failed, still live
    /// on the client: [`Follower::close`] tries them again.
    unremoved: Vec<Registered>,
    /// The focus handlers registered on the client, which
    /// [`Follower::close`] removes.
    focus_handlers: Vec<IUIAutomationFocusChangedEventHandler>,
}

impl Follower {
    /// Sets registration `id` up on the registering thread: each part's
    /// handler with its cache request, and any focus handler registered on
    /// the client in NVDA's order (the desktop's root fetched first, for a
    /// desktop registration), before any group is. On an error, what it
    /// had registered is removed, and the registration is answered with
    /// the error when a removal failed, holding only what is still live,
    /// for the registering thread to keep until it ends.
    pub(super) fn set_up(
        client: &Client,
        id: u64,
        parts: Vec<Part>,
        target: &Target,
        failed_reads: &Arc<AtomicU32>,
    ) -> Result<Self, (CallError, Option<Box<Self>>)> {
        let uia = &client.uia;
        // Parts asking for the same properties share one cache request, as
        // every one of NVDA's global handlers carries its one base cache
        // request.
        let mut caches: Vec<SharedCache> = Vec::new();
        let built = parts
            .into_iter()
            .map(|part| {
                let shared = caches.iter().find(|(properties, patterns, _)| {
                    *properties == part.properties && *patterns == part.patterns
                });
                let cache = if let Some((_, _, cache)) = shared {
                    cache.clone()
                } else {
                    let cache = crate::cache::cache_request(uia.client(), &part.properties)?;
                    for &pattern in part.patterns {
                        // SAFETY: `cache` is a live cache request; a pattern id
                        // is a plain value.
                        unsafe { cache.AddPattern(pattern) }.called()?;
                    }
                    caches.push((Arc::clone(&part.properties), part.patterns, cache.clone()));
                    cache
                };
                Ok(Built {
                    cache,
                    handler: Handler::of(part.subscription.clone(), id, failed_reads),
                    subscription: part.subscription,
                    holders: part.holders,
                })
            })
            .collect::<Call<Vec<_>>>()
            .map_err(|error| (error, None))?;
        // NVDA's order (`UIAHandler/__init__.py` 547 to 593): the desktop's
        // root element is fetched first, then the focus handler goes on the
        // client, and only then is the group registered, on that root. A
        // focus handler registered after the group receives the second
        // identity Windows Terminal raises focus from (NVDA itself does,
        // its handler registered again after its group: 55 times in 40
        // openings; `books/dev/src/reference/crates/verbatim-uia.md`, "Event registrations").
        let has_focus = built
            .iter()
            .any(|built| matches!(built.handler, Handler::Focus(_)));
        let desktop_root = match (&target.scope, built.first()) {
            (Scope::Desktop, Some(first)) if has_focus => {
                // SAFETY: the cache request is live and owned by this
                // thread's client.
                Some(
                    unsafe { uia.client().GetRootElementBuildCache(&first.cache) }
                        .called()
                        .map_err(|error| (error, None))?,
                )
            }
            _ => None,
        };
        let mut follower = Self {
            id,
            built,
            failed_reads: Arc::clone(failed_reads),
            desktop_root,
            groups: Vec::new(),
            registered: Vec::new(),
            unremoved: Vec::new(),
            focus_handlers: Vec::new(),
        };
        let focus: Vec<_> = follower
            .built
            .iter()
            .filter_map(|built| match &built.handler {
                Handler::Focus(handler) => Some((handler.clone(), built.cache.clone())),
                Handler::Properties(..)
                | Handler::Structure(_)
                | Handler::Event(..)
                | Handler::Events(..)
                | Handler::Notifications(_)
                | Handler::ActiveTextPosition(_) => None,
            })
            .collect();
        for (index, (handler, cache)) in focus.into_iter().enumerate() {
            let started = Instant::now();
            #[cfg(any(test, feature = "faults"))]
            let refused =
                verbatim_faults::hit(verbatim_faults::Fault::AddFocusHandler, &(id, index));
            #[cfg(not(any(test, feature = "faults")))]
            let refused = {
                let _ = index;
                false
            };
            let added = if refused {
                Err(failed_call())
            } else {
                // SAFETY: the cache and handler are live and owned by this
                // thread's client, which keeps its own references to both.
                unsafe { uia.client().AddFocusChangedEventHandler(&cache, &handler) }.called()
            };
            let elapsed_ms = started.elapsed().as_millis();
            if timed_out(id, started.elapsed()) {
                log::handled!(
                    Category::Uia,
                    registration = id,
                    result = ?added,
                    elapsed_ms,
                    "AddFocusChangedEventHandler took longer than UIA's connection timeout"
                );
            } else if added.is_err() {
                log::handled!(
                    Category::Uia,
                    registration = id,
                    result = ?added,
                    elapsed_ms,
                    "AddFocusChangedEventHandler failed"
                );
            } else {
                log::debug!(
                    Category::Uia,
                    registration = id,
                    elapsed_ms,
                    "AddFocusChangedEventHandler"
                );
            }
            if let Err(error) = added {
                // What this registration added before is removed; it has
                // no groups yet. A focus handler whose removal failed is
                // kept, as a closed registration's is.
                return Err((error, follower.close(client).map(Box::new)));
            }
            follower.focus_handlers.push(handler);
        }
        Ok(follower)
    }

    /// Moves the registration to `target`: adds the target's group to each
    /// of its elements that does not already have it, then removes from
    /// every element that is no longer in the target the group added there
    /// (module doc).
    ///
    /// # Errors
    ///
    /// The first failure, to resolve an element or to add the group to
    /// one, when something was wanted and no wanted element holds the
    /// group after the move. A move that holds some of what it wanted
    /// answers `Ok`, each failure logged, as NVDA logs and goes on.
    pub(super) fn move_to(&mut self, client: &Client, target: &Target) -> Call<()> {
        let mut failures = Vec::new();
        let (elements, tree_scope) = self.resolve(client, &target.scope, &mut failures);
        let also: Vec<_> = target
            .also
            .iter()
            .filter_map(|(agile, group)| match agile.resolve().called() {
                Ok(element) => Some((element, *group, TreeScope_Element)),
                Err(error) => {
                    failures.push(error);
                    None
                }
            })
            .collect();
        let wanted: Vec<(IUIAutomationElement, Group, TreeScope)> = elements
            .into_iter()
            .map(|element| (element, target.group, tree_scope))
            .chain(also)
            .collect();
        log::debug!(
            Category::Uia,
            registration = self.id,
            from = ?self
                .registered
                .iter()
                .map(|registered| (crate::com::runtime_id_or_none(&registered.element), registered.group))
                .collect::<Vec<_>>(),
            to = describe(&target.scope),
            elements = ?wanted
                .iter()
                .map(|(element, group, _)| (crate::com::runtime_id_or_none(element), *group))
                .collect::<Vec<_>>(),
            group = ?target.group,
            "a UIA subscription moves"
        );
        let mut built = Vec::new();
        for (element, group, tree_scope) in wanted {
            match self.group(client, group, tree_scope) {
                Ok(handlers) => built.push((element, group, tree_scope, handlers)),
                Err(error) => {
                    log::warning!(
                        Category::Uia,
                        %error, "a UIA event handler group could not be built"
                    );
                    failures.push(error);
                }
            }
        }
        let previous = std::mem::take(&mut self.registered);
        let (each, previous) = plan_move(previous, built, |registered, wanted| {
            let (element, group, tree_scope, _) = wanted;
            registered.group == *group
                && registered.tree_scope == *tree_scope
                && same(client, &registered.element, element)
        });
        let mut now = Vec::new();
        for ((element, group, tree_scope, handlers), kept) in each {
            if let Some(kept) = kept {
                log::debug!(
                    Category::Uia,
                    runtime_id = ?crate::com::runtime_id(&element),
                    "the element already has the group; no call is made"
                );
                now.push(kept);
                continue;
            }
            let started = Instant::now();
            // SAFETY: the element and group are live and owned by this
            // thread's client.
            let added = unsafe { client.client.AddEventHandlerGroup(&element, &handlers) }.called();
            log_call(
                ("AddEventHandlerGroup", false),
                self.id,
                &element,
                added,
                started.elapsed(),
            );
            // On an error, as NVDA logs it and goes on: the element has
            // most likely gone, and nothing is registered on it.
            match added {
                Ok(()) => now.push(Registered {
                    element,
                    group,
                    tree_scope,
                    handlers,
                }),
                Err(error) => failures.push(error),
            }
        }
        let unremoved = self.remove(client, previous);
        self.unremoved.extend(unremoved);
        self.registered = now;
        match (self.registered.is_empty(), failures.into_iter().next()) {
            (true, Some(first)) => Err(first),
            (false, Some(_) | None) | (true, None) => Ok(()),
        }
    }

    /// Removes from each of `registered` the group added there, once each,
    /// and answers those whose removal failed, which stay live on the
    /// client (a removal made in the gap after a registration that timed
    /// out fails and leaves the group live; `books/dev/src/reference/uia-bugs.md`, "A
    /// registration that times out reports success").
    fn remove(&self, client: &Client, registered: Vec<Registered>) -> Vec<Registered> {
        let mut failed = Vec::new();
        for registered in registered {
            let started = Instant::now();
            #[cfg(any(test, feature = "faults"))]
            // The runtime id is a call into the application, made only
            // while the point is armed.
            let refused = verbatim_faults::hit_with(verbatim_faults::Fault::RemoveGroup, || {
                (self.id, crate::com::runtime_id_or_none(&registered.element))
            });
            #[cfg(not(any(test, feature = "faults")))]
            let refused = false;
            let removed = if refused {
                Err(failed_call())
            } else {
                // SAFETY: the element and the group added there are live
                // and owned by this thread's client.
                unsafe {
                    client
                        .client
                        .RemoveEventHandlerGroup(&registered.element, &registered.handlers)
                }
                .called()
            };
            log_call(
                ("RemoveEventHandlerGroup", true),
                self.id,
                &registered.element,
                removed,
                started.elapsed(),
            );
            if removed.is_err() {
                failed.push(registered);
            }
        }
        failed
    }

    /// Ends the registration: removes every group it registered, those a
    /// move failed to remove included, and its focus handlers, each removal
    /// tried once and waiting for that handler's callbacks in progress,
    /// then releases its objects. Answers the registration again, holding
    /// only what is still live, when a removal failed, so that the
    /// registering thread keeps it until it ends.
    pub(super) fn close(mut self, client: &Client) -> Option<Self> {
        let mut registered = std::mem::take(&mut self.registered);
        registered.append(&mut self.unremoved);
        self.unremoved = self.remove(client, registered);
        for (index, handler) in std::mem::take(&mut self.focus_handlers)
            .into_iter()
            .enumerate()
        {
            let started = Instant::now();
            #[cfg(any(test, feature = "faults"))]
            let refused = verbatim_faults::hit(
                verbatim_faults::Fault::RemoveFocusHandler,
                &(self.id, index),
            );
            #[cfg(not(any(test, feature = "faults")))]
            let refused = {
                let _ = index;
                false
            };
            let removed = if refused {
                Err(failed_call())
            } else {
                // SAFETY: the handler is live and was registered on this
                // client.
                unsafe { client.uia.client().RemoveFocusChangedEventHandler(&handler) }.called()
            };
            let elapsed = started.elapsed();
            let elapsed_ms = elapsed.as_millis();
            if timed_out(self.id, elapsed) {
                log::handled!(
                    Category::Uia,
                    registration = self.id,
                    result = ?removed,
                    elapsed_ms,
                    "RemoveFocusChangedEventHandler took longer than UIA's connection timeout"
                );
            } else if removed.is_err() {
                log::handled!(
                    Category::Uia,
                    registration = self.id,
                    result = ?removed,
                    elapsed_ms,
                    "RemoveFocusChangedEventHandler failed; the handler stays live"
                );
            } else {
                log::debug!(
                    Category::Uia,
                    registration = self.id,
                    result = ?removed,
                    elapsed_ms,
                    "RemoveFocusChangedEventHandler"
                );
            }
            if removed.is_err() {
                self.focus_handlers.push(handler);
            }
        }
        if self.unremoved.is_empty() && self.focus_handlers.is_empty() {
            return None;
        }
        log::handled!(
            Category::Uia,
            registration = self.id,
            groups = self.unremoved.len(),
            focus_handlers = self.focus_handlers.len(),
            "a closed UIA subscription keeps handlers whose removal failed until the registering thread ends"
        );
        Some(self)
    }

    /// The elements of `scope`, and the tree scope a group registered on
    /// them listens over. The elements of a scope of elements or of their
    /// subtrees are the caller's, resolved here, a local call. The
    /// desktop's root is fetched with the first part's cache request, and
    /// UIA serves it in this process.
    fn resolve(
        &self,
        client: &Client,
        scope: &Scope,
        failures: &mut Vec<CallError>,
    ) -> (Vec<IUIAutomationElement>, TreeScope) {
        let mut resolved =
            |agile: &AgileReference<IUIAutomationElement>| match agile.resolve().called() {
                Ok(element) => Some(element),
                Err(error) => {
                    failures.push(error);
                    None
                }
            };
        let Some(cache) = self.built.first().map(|built| &built.cache) else {
            return (Vec::new(), TreeScope_Element);
        };
        match scope {
            Scope::Nothing => (Vec::new(), TreeScope_Element),
            Scope::Subtrees(elements) => (
                elements.iter().filter_map(&mut resolved).collect(),
                TreeScope_Subtree,
            ),
            Scope::Desktop => (
                match &self.desktop_root {
                    Some(root) => vec![root.clone()],
                    // SAFETY: `cache` is a live cache request owned by this
                    // thread.
                    None => match unsafe { client.uia.client().GetRootElementBuildCache(cache) }
                        .called()
                    {
                        Ok(root) => vec![root],
                        Err(error) => {
                            failures.push(error);
                            Vec::new()
                        }
                    },
                },
                TreeScope_Subtree,
            ),
            Scope::Elements(elements) => (
                elements.iter().filter_map(&mut resolved).collect(),
                TreeScope_Element,
            ),
        }
    }

    /// The event handler group for `group` over `tree_scope`, built on its
    /// first use and kept: each part the group holds, with the part's own
    /// cache request and a handler made for this group alone ([`Built`]).
    /// Local: nothing is registered until the group is.
    fn group(
        &mut self,
        client: &Client,
        group: Group,
        tree_scope: TreeScope,
    ) -> Call<IUIAutomationEventHandlerGroup> {
        if let Some(built) = self
            .groups
            .iter()
            .find(|built| built.group == group && built.tree_scope == tree_scope)
        {
            return Ok(built.handlers.clone());
        }
        // SAFETY: a local call on this thread's live client.
        let handlers = unsafe { client.client.CreateEventHandlerGroup() }.called()?;
        for built in &self.built {
            if group.holds(built.holders) {
                Handler::of(built.subscription.clone(), self.id, &self.failed_reads).add_to(
                    &handlers,
                    tree_scope,
                    &built.cache,
                )?;
            }
        }
        self.groups.push(BuiltGroup {
            group,
            tree_scope,
            handlers: handlers.clone(),
        });
        Ok(handlers)
    }
}

/// Whether `a` and `b` are the same element, by UIA's own comparison,
/// which compares their runtime ids, kept with each element
/// (`books/dev/src/reference/performance.md`, "What counts as a call"). NVDA tests whether
/// an element has its group by membership of a set of the element
/// pointers it added the group to, not by `CompareElements`, so it
/// removes and adds the group again for a new pointer to the same
/// element, where Verbatim keeps it; what is registered is the same.
fn same(client: &Client, a: &IUIAutomationElement, b: &IUIAutomationElement) -> bool {
    // SAFETY: both elements are live, owned by this thread.
    unsafe { client.uia.client().CompareElements(a, b) }.is_ok_and(windows_core::BOOL::as_bool)
}

/// A move's plan (module doc): each of `wanted`, in order, with the first
/// of `previous` not kept for an element before it that `same` says is that
/// element with the group wanted, which the move keeps, making no call for
/// the element, or with none, so that the group is added there; and the
/// rest of `previous`, whose groups the move removes.
pub(super) fn plan_move<P, E>(
    mut previous: Vec<P>,
    wanted: Vec<E>,
    same: impl Fn(&P, &E) -> bool,
) -> (Vec<(E, Option<P>)>, Vec<P>) {
    let each: Vec<(E, Option<P>)> = wanted
        .into_iter()
        .map(|element| {
            let at = previous
                .iter()
                .position(|registered| same(registered, &element));
            (element, at.map(|at| previous.swap_remove(at)))
        })
        .collect();
    (each, previous)
}

/// A scope, for the debug log of a move.
pub(super) fn describe(scope: &Scope) -> String {
    match scope {
        Scope::Nothing => "nothing".to_owned(),
        Scope::Subtrees(elements) => format!("the subtrees of {} elements", elements.len()),
        Scope::Desktop => "the desktop".to_owned(),
        Scope::Elements(elements) => format!("{} elements", elements.len()),
    }
}
