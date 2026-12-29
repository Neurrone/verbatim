//! A tree dump as the protocol tells it: each node by the API Core read it
//! through, with only that API's properties, each read as Core read it.

use serde::{Deserialize, Serialize};
use verbatim_model::{CellPosition, Rect, Role, StateSet, TableCounts};
use verbatim_protocol::peer::NotRead;
use verbatim_protocol::peer::walk_answers::{PauseWhy, StopWhy};

use super::FieldRead;

/// Answer to [`Request::DumpTree`](super::Request::DumpTree): the walked
/// tree, and how its walk ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeDump {
    /// The root: the top-level window's own node.
    pub root: DumpedNode,
    /// How the walk ended.
    pub end: DumpEnd,
}

/// How a tree dump's walk ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DumpEnd {
    /// At the tree's end: every node is in the dump.
    Whole,
    /// Paused, and let go: the nodes after the pause are not in the dump.
    Paused(PauseWhy),
    /// Whole before the tree's end, at a node it had reached already or one
    /// too deep: what it read is in the dump.
    Stopped(StopWhy),
}

/// Why a tree dump has no tree: the answer to
/// [`Request::DumpTree`](super::Request::DumpTree) that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TreeNotDumped {
    /// No focus is committed.
    NoFocus,
    /// The focus's window has no program Verbatim could read, or no entry
    /// of its ancestry was read through an API whose tree a walk reads.
    NoProgram,
    /// The walk was not answered, or did not run.
    NotRead(NotRead),
}

/// One node of a tree dump, by the API Core read it through, with its
/// children, each of any API. It carries no reader's id, since a dump's ids
/// name nothing once it is answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DumpedNode {
    /// A UI Automation element.
    Uia {
        /// What every API reads of it.
        properties: DumpedProperties,
        /// Its cell's read: the row and column alone, without the table
        /// the cell is in, which comes back with the port of tables
        /// (2026-12-19).
        cell: FieldRead<CellPosition>,
        /// Its table's counts' read.
        table_counts: FieldRead<TableCounts>,
        /// Its children, in order.
        children: Vec<DumpedNode>,
    },
    /// A plain MSAA object.
    Msaa {
        /// What every API reads of it.
        properties: DumpedProperties,
        /// Its children, in order.
        children: Vec<DumpedNode>,
    },
    /// An `IAccessible2` object, read as MSAA reads it: no property of
    /// `IAccessible2`'s own is read yet.
    Ia2 {
        /// What every API reads of it.
        properties: DumpedProperties,
        /// Its children, in order.
        children: Vec<DumpedNode>,
    },
}

/// What a dump reads of a node of any API, each read as Core read it: a
/// value, none, or why the application's call failed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DumpedProperties {
    /// Its role's read.
    pub role: FieldRead<Role>,
    /// Its name's read.
    pub name: FieldRead<String>,
    /// Its value's read.
    pub value: FieldRead<String>,
    /// Its states' read. They hold `Offscreen` only when its location was
    /// read.
    pub states: FieldRead<StateSet>,
    /// Its description's read.
    pub description: FieldRead<String>,
    /// Its keyboard shortcut's read.
    pub keyboard_shortcut: FieldRead<String>,
    /// Its position in its set's read.
    pub position_in_set: FieldRead<u32>,
    /// Its set's size's read.
    pub set_size: FieldRead<u32>,
    /// Its level's read.
    pub level: FieldRead<u32>,
    /// Its class name's read.
    pub class_name: FieldRead<String>,
    /// Its location, when the request asked for it.
    pub location: Location,
}

/// A node's location, read only when the request asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    /// The request did not ask for it.
    NotAsked,
    /// Its read.
    Read(FieldRead<Rect>),
}
