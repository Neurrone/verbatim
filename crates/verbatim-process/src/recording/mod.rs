//! Each process's part of a run recording (`books/dev/src/explanation/design/recording.md`):
//! how it learns whether it records ([`args`]), the guardian's link to
//! the recording process ([`link`]), its log's memory-mapped
//! segments and segment thread ([`segments`]), its blob store
//! ([`store`]), and its recorder's start ([`start`]).

pub mod args;
pub mod link;
pub mod segments;
pub mod start;
pub mod store;
