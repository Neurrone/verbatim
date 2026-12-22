//! Each process's part of a run recording:
//! how it learns whether it records ([`args`]), the guardian's link to
//! the recording process ([`link`]), its log's memory-mapped
//! segments and segment thread ([`segments`]), the thread that copies its
//! ring to a file ([`copier`]), its blob store
//! ([`store`]), a traced run's sections and dumps folder ([`trace`]), the
//! one dump function ([`dump`]), and
//! its recorder's start ([`start`]).

pub mod args;
pub mod copier;
pub mod dump;
pub mod link;
pub mod segments;
pub mod start;
pub mod store;
pub mod trace;
#[cfg(test)]
mod trace_measure;
