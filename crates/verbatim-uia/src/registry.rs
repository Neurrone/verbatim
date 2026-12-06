//! Stable [`NodeId`]s for UIA elements, and a live-element cache.
//!
//! UIA runtime IDs are arrays of integers, stable for the lifetime of an
//! element but opaque and backend-specific. The outpost maps each runtime ID
//! to a stable [`NodeId`] so nothing above the outpost sees backend identity
//! (`books/dev/src/reference/crates/verbatim-model.md`). The mint counter is shared with the MSAA
//! registry through an injected [`Arc<AtomicU64>`] so the two backends never
//! hand out the same [`NodeId`] for different nodes within one outpost.
//!
//! The registry also caches the live `IUIAutomationElement` behind each
//! node, as an [`Agile<Kept>`]: an apartment-agile reference whose cache is
//! read only as the [`Kept`] shape, which every shape whose elements are
//! kept covers, so a reader knows what it may read whichever request filled
//! the element (`books/dev/src/explanation/design/uia-shapes.md`, section 6). A reader that
//! needs more refreshes the element into a declared shape. NVDA never
//! re-finds an element: it holds the live element on its `NVDAObject`.
//! Caching here gives the same property: object navigation and node
//! re-reads resolve the cached element directly. A node whose element is
//! not kept is not searched for by runtime id, since a `FindFirst` search
//! has no index behind it and enters any child window another process
//! serves (`books/dev/src/reference/adr/0005-calls-that-reach-another-application.md`,
//! "A node whose element is gone"); the
//! outpost finds it only by the focus's route, or answers it gone.
//!
//! Nodes stay until the outpost releases them ([`NodeIdRegistry::retain`]),
//! which it does for every node Core no longer holds
//! (`books/dev/src/reference/crates/verbatim-outpost.md`, held objects). A walk issues and
//! looks up nodes through [`Interning`], which the outpost's object store
//! implements to tag each with the request that named it; the registry
//! implements it too, untagged, for a reader with no store. Unlike the MSAA registry, nodes are not dropped when
//! their window is destroyed: a UIA runtime id has no documented structure
//! naming its window. So a node Core still holds after its window closed
//! (the navigator left there) is the node for any new element given the
//! same runtime id, which needs Windows to reuse the same window handle
//! value while Core holds it. NVDA, comparing elements by runtime id and
//! holding its navigator indefinitely, has the same exposure.
//!
//! A runtime id is unique only among elements alive at the same time: once
//! an element dies, its application may give the id to a new element. File
//! Explorer does, found 2026-10-07: going back from a subfolder, the parent
//! folder's item that took the focus had the runtime id of the subfolder's
//! item, destroyed with its list. Mapped to the old node, the new focus
//! read to Core as the focus it already had, and nothing was spoken. So
//! when a focus event names the runtime id of the focus before it, the
//! focus listener reads whether that earlier element still has the
//! keyboard focus, in the same round trip as the new focus: when it does
//! not, or it is gone, the element behind the id is not the one the node
//! stood for. The node keeps its id, the report carries that evidence to
//! Core, and the outpost evicts the element kept for it
//! ([`NodeIdRegistry::evict_element_if`];
//! `books/dev/src/reference/adr/0001-focus.md`, "Object identity").

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use verbatim_model::NodeId;

use crate::shape::{Agile, Cached, Kept};

/// Elements a [`NodeIdRegistry`] has released. Releasing an element can call
/// into its process, so the caller drops this after any lock it holds is
/// released.
#[must_use = "drop the released elements once no lock is held"]
pub struct Released {
    _elements: Vec<Agile<Kept>>,
}

/// Maps UIA runtime IDs to stable [`NodeId`]s, and back for re-fetching,
/// with a live-element cache per node (module doc): one record per kept
/// node, holding its runtime id and its element, and an index of them by
/// runtime id.
///
/// Cloning shares the underlying tables and counter, so the focus callback
/// thread and the worker mint from one consistent namespace.
#[derive(Clone)]
pub struct NodeIdRegistry {
    counter: Arc<AtomicU64>,
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    /// Each kept node's record.
    nodes: HashMap<NodeId, Node>,
    /// The index of [`Inner::nodes`] by runtime id, each entry naming the
    /// node whose record holds that runtime id.
    by_runtime_id: HashMap<Vec<i32>, NodeId>,
}

/// A kept node: the runtime id it was issued for, and the live element
/// kept for it, when one is.
struct Node {
    runtime_id: Vec<i32>,
    element: Option<Agile<Kept>>,
}

/// How a walk issues and looks up the nodes of the elements it reads: the
/// outpost's object store, which tags every node issued or looked up with
/// the request that named it, or a [`NodeIdRegistry`] itself, untagged.
pub trait Interning {
    /// The node for `runtime_id`, issued on first sight
    /// ([`NodeIdRegistry::id_for`]).
    fn id_for(&self, runtime_id: &[i32]) -> NodeId;

    /// The node for `runtime_id`, issued on first sight, keeping `element`
    /// as its live element ([`NodeIdRegistry::id_for_element`]).
    fn id_for_element(&self, runtime_id: &[i32], element: &Cached<Kept>) -> NodeId;
}

impl Interning for NodeIdRegistry {
    fn id_for(&self, runtime_id: &[i32]) -> NodeId {
        NodeIdRegistry::id_for(self, runtime_id)
    }

    fn id_for_element(&self, runtime_id: &[i32], element: &Cached<Kept>) -> NodeId {
        NodeIdRegistry::id_for_element(self, runtime_id, element)
    }
}

impl NodeIdRegistry {
    /// Creates a registry that mints [`NodeId`]s from `counter`. Pass the same
    /// counter to every backend registry in one outpost to keep identities
    /// unique across backends.
    #[must_use]
    pub fn new(counter: Arc<AtomicU64>) -> Self {
        Self {
            counter,
            inner: Arc::new(Mutex::new(Inner::default())),
        }
    }

    /// Returns the stable [`NodeId`] for `runtime_id`, minting one on first
    /// sight. Empty runtime IDs (unavailable elements) still get an identity
    /// so events are never silently dropped, but they are never deduplicated.
    #[must_use]
    pub fn id_for(&self, runtime_id: &[i32]) -> NodeId {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        Self::id_for_locked(&self.counter, &mut inner, runtime_id)
    }

    /// [`id_for`](Self::id_for), and additionally caches `element` as the
    /// live element behind the returned node (module doc), refreshing any
    /// previously cached one — the newest sighting is the most likely to
    /// still be alive. A caller keeping an element of another shape narrows
    /// it first ([`Cached::narrow`]). The element's agile reference is made
    /// before the lock, and the element it replaces is released after it,
    /// since either can call into its process.
    #[must_use]
    pub fn id_for_element(&self, runtime_id: &[i32], element: &Cached<Kept>) -> NodeId {
        let (id, replaced) = self.keep(runtime_id, element.agile().ok());
        drop(replaced);
        id
    }

    /// [`id_for`](Self::id_for), keeping `element`, when there is one, as
    /// the live element behind the returned node, as
    /// [`id_for_element`](Self::id_for_element) does, from an agile
    /// reference already made; the element it replaces, or `element`
    /// itself when the node is not kept, is returned, for the caller to
    /// drop once no lock is held.
    #[must_use]
    pub fn keep(
        &self,
        runtime_id: &[i32],
        element: Option<Agile<Kept>>,
    ) -> (NodeId, Option<Agile<Kept>>) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let id = Self::id_for_locked(&self.counter, &mut inner, runtime_id);
        let replaced = match (element, inner.nodes.get_mut(&id)) {
            (Some(agile), Some(node)) => node.element.replace(agile),
            // An empty runtime id issues a node that is not kept, so
            // neither is its element.
            (agile, None) => agile,
            (None, Some(_)) => None,
        };
        (id, replaced)
    }

    fn id_for_locked(counter: &AtomicU64, inner: &mut Inner, runtime_id: &[i32]) -> NodeId {
        if !runtime_id.is_empty()
            && let Some(&id) = inner.by_runtime_id.get(runtime_id)
        {
            return id;
        }
        let id = NodeId::new(counter.fetch_add(1, Ordering::Relaxed));
        if !runtime_id.is_empty() {
            inner.by_runtime_id.insert(runtime_id.to_vec(), id);
            inner.nodes.insert(
                id,
                Node {
                    runtime_id: runtime_id.to_vec(),
                    element: None,
                },
            );
        }
        id
    }

    /// The kept node for `runtime_id`, if there is one, without issuing a
    /// node.
    #[must_use]
    pub fn existing_id(&self, runtime_id: &[i32]) -> Option<NodeId> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .by_runtime_id
            .get(runtime_id)
            .copied()
    }

    /// Whether `node` is kept.
    #[must_use]
    pub fn holds(&self, node: NodeId) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nodes
            .contains_key(&node)
    }

    /// Every kept node.
    #[must_use]
    pub fn ids(&self) -> Vec<NodeId> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nodes
            .keys()
            .copied()
            .collect()
    }

    /// Keeps only the nodes for which `keep` returns `true`. The others are
    /// forgotten at once and their elements returned, for the caller to drop
    /// once no lock is held: releasing an element can call into its process.
    pub fn retain(&self, mut keep: impl FnMut(NodeId) -> bool) -> Released {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let gone: Vec<NodeId> = inner
            .nodes
            .keys()
            .copied()
            .filter(|&id| !keep(id))
            .collect();
        let elements = gone
            .iter()
            .filter_map(|id| {
                let node = inner.nodes.remove(id)?;
                inner.by_runtime_id.remove(&node.runtime_id);
                node.element
            })
            .collect();
        Released {
            _elements: elements,
        }
    }

    /// Returns the runtime ID previously mapped to `node`, for re-fetching the
    /// node's current state on the worker.
    #[must_use]
    pub fn runtime_id_of(&self, node: NodeId) -> Option<Vec<i32>> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nodes
            .get(&node)
            .map(|node| node.runtime_id.clone())
    }

    /// Returns the cached live element behind `node`, if one is cached. The
    /// caller must treat a failing COM call on the resolved element as "the
    /// element died" and fall back to a search — the cache is a fast path,
    /// never a liveness guarantee.
    #[must_use]
    pub fn element_of(&self, node: NodeId) -> Option<Agile<Kept>> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nodes
            .get(&node)
            .and_then(|node| node.element.clone())
    }

    /// Takes the cached live element behind `node` out of the cache —
    /// called when a resolved element turns out dead, so the next lookup
    /// goes straight to the search fallback instead of retrying a corpse.
    /// Returns it, for the caller to drop once no lock is held: releasing
    /// an element can call into its process.
    #[must_use]
    pub fn evict_element(&self, node: NodeId) -> Option<Agile<Kept>> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nodes
            .get_mut(&node)
            .and_then(|node| node.element.take())
    }

    /// Takes the cached live element behind `node` out of the cache if it
    /// is still `element`, compared by agile reference, so an eviction
    /// made late never removes an element kept since. Returns it, for the
    /// caller to drop once no lock is held: releasing an element can call
    /// into its process.
    #[must_use]
    pub fn evict_element_if(&self, node: NodeId, element: &Agile<Kept>) -> Option<Agile<Kept>> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = &mut inner.nodes.get_mut(&node)?.element;
        if kept.as_ref().is_some_and(|kept| kept.same_as(element)) {
            kept.take()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_runtime_id_maps_to_same_node_id() {
        let registry = NodeIdRegistry::new(Arc::new(AtomicU64::new(1)));
        let first = registry.id_for(&[42, 7]);
        let again = registry.id_for(&[42, 7]);
        let other = registry.id_for(&[42, 8]);
        assert_eq!(first, again);
        assert_ne!(first, other);
    }

    #[test]
    fn reverse_lookup_round_trips() {
        let registry = NodeIdRegistry::new(Arc::new(AtomicU64::new(1)));
        let id = registry.id_for(&[1, 2, 3]);
        assert_eq!(registry.runtime_id_of(id), Some(vec![1, 2, 3]));
    }

    #[test]
    fn released_nodes_are_forgotten_and_their_runtime_id_issues_anew() {
        let registry = NodeIdRegistry::new(Arc::new(AtomicU64::new(1)));
        let kept = registry.id_for(&[1]);
        let released = registry.id_for(&[2]);
        drop(registry.retain(|id| id == kept));
        assert_eq!(registry.ids(), vec![kept]);
        assert_eq!(registry.runtime_id_of(released), None);
        assert_ne!(registry.id_for(&[2]), released);
    }

    #[test]
    fn shared_counter_keeps_ids_distinct_across_registries() {
        let counter = Arc::new(AtomicU64::new(1));
        let uia = NodeIdRegistry::new(counter.clone());
        let other = NodeIdRegistry::new(counter);
        let a = uia.id_for(&[1]);
        let b = other.id_for(&[1]);
        assert_ne!(a, b, "distinct registries sharing a counter never collide");
    }
}
