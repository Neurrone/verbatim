//! How a walk issues and looks up the nodes of the elements it reads.

use verbatim_model::NodeId;

use crate::shape::{Cached, Kept};

/// How a walk issues and looks up the nodes of the elements it reads: the
/// shapes' snapshots name each element by the node this gives it.
pub trait Interning {
    /// The node for `runtime_id`, issued on first sight.
    fn id_for(&self, runtime_id: &[i32]) -> NodeId;

    /// The node for `runtime_id`, issued on first sight, keeping `element`
    /// as its live element.
    fn id_for_element(&self, runtime_id: &[i32], element: &Cached<Kept>) -> NodeId;
}
