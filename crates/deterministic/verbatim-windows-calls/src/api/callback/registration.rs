//! A registration's call as its line holds it, with its arguments' writing
//! and reading: what `api!` writes for a declared API's calls, by hand for
//! those that take a sink (the parent module's docs).

use serde::de::SeqAccess;
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize};

use super::{Handled, HookScope, Route};
#[cfg(doc)]
use super::{UiaEventApi, WinEventApi};
use crate::json::Json;
use crate::object::ObjectId;

/// A registration's call, as its `typed` line holds it: a call that takes a
/// sink, or makes or ends what a sink is registered in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Registration {
    /// One that takes a sink. Its line holds the hook's or handler's id, which
    /// each `delivered` line of its callbacks names, since Windows may call
    /// back before the call returns; its answer says only whether it was made
    /// (Claude, 2026-12-22).
    Sink {
        /// The call, as it is asked for.
        asked: Asked,
        /// The hook's or the handler's id.
        id: ObjectId,
    },
    /// [`UiaEventApi::create_event_handler_group`].
    UiaGroup {},
    /// [`UiaEventApi::add_event_handler_group`].
    UiaAddGroup {
        /// The element.
        element: ObjectId,
        /// The group.
        group: ObjectId,
    },
    /// [`UiaEventApi::remove_event_handler_group`].
    UiaRemoveGroup {
        /// The element.
        element: ObjectId,
        /// The group.
        group: ObjectId,
    },
    /// [`UiaEventApi::remove_focus_handler`].
    UiaRemoveFocus {
        /// The handler.
        handler: ObjectId,
    },
}

/// What is asked of a call that takes a sink, by which the replay finds its
/// line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Asked {
    /// [`WinEventApi::set_win_event_hook`].
    WinEvent {
        /// The event hooked: `eventMin` and `eventMax` both.
        event: u32,
        /// The processes it is scoped to.
        process: HookScope,
    },
    /// [`UiaEventApi::add_handler`].
    UiaHandler {
        /// The group it is added to.
        group: ObjectId,
        /// What it is added for, and over what.
        handled: Handled,
        /// The cache request its events' senders are filled by, which
        /// names the cache's ids.
        request: ObjectId,
        /// The registration of the plan's it is added for.
        route: Route,
    },
    /// [`UiaEventApi::add_focus_handler`].
    UiaFocus {
        /// The cache request the focus's elements are filled by.
        request: ObjectId,
    },
}

impl Registration {
    /// Whether it acts, as each method of an API's list declares it: none
    /// does, since a registration changes only what this process hears, and
    /// what it hears is delivered through it.
    #[must_use]
    pub const fn acts(&self) -> bool {
        match self {
            Self::Sink { .. }
            | Self::UiaGroup {}
            | Self::UiaAddGroup { .. }
            | Self::UiaRemoveGroup { .. }
            | Self::UiaRemoveFocus { .. } => false,
        }
    }

    /// The method's name, which a line's call writes after `registration`.
    #[must_use]
    pub const fn method(&self) -> &'static str {
        match self {
            Self::Sink { asked, .. } => match asked {
                Asked::WinEvent { .. } => "win_event",
                Asked::UiaHandler { .. } => "uia_handler",
                Asked::UiaFocus { .. } => "uia_focus",
            },
            Self::UiaGroup {} => "uia_group",
            Self::UiaAddGroup { .. } => "uia_add_group",
            Self::UiaRemoveGroup { .. } => "uia_remove_group",
            Self::UiaRemoveFocus { .. } => "uia_remove_focus",
        }
    }

    /// Writes its arguments into `seq`, in their declared order.
    ///
    /// # Errors
    ///
    /// An argument cannot be written.
    pub(crate) fn write_args<Q: SerializeSeq>(&self, seq: &mut Q) -> Result<(), Q::Error> {
        match self {
            Self::Sink { asked, id } => {
                match asked {
                    Asked::WinEvent { event, process } => {
                        seq.serialize_element(event)?;
                        seq.serialize_element(process)?;
                    }
                    Asked::UiaHandler {
                        group,
                        handled,
                        request,
                        route,
                    } => {
                        seq.serialize_element(group)?;
                        seq.serialize_element(handled)?;
                        seq.serialize_element(request)?;
                        seq.serialize_element(route)?;
                    }
                    Asked::UiaFocus { request } => seq.serialize_element(request)?,
                }
                seq.serialize_element(id)
            }
            Self::UiaGroup {} => Ok(()),
            Self::UiaAddGroup { element, group } | Self::UiaRemoveGroup { element, group } => {
                seq.serialize_element(element)?;
                seq.serialize_element(group)
            }
            Self::UiaRemoveFocus { handler } => seq.serialize_element(handler),
        }
    }

    /// The registration `method` names, its arguments `seq`'s next
    /// elements; none when no registration has that name.
    ///
    /// # Errors
    ///
    /// An argument is missing or not of its type.
    pub(crate) fn read_args<'de, Q: SeqAccess<'de>>(
        method: &str,
        seq: &mut Q,
    ) -> Result<Option<Self>, Q::Error> {
        fn next<'de, T: Deserialize<'de>, Q: SeqAccess<'de>>(
            seq: &mut Q,
            what: &str,
        ) -> Result<T, Q::Error> {
            seq.next_element()?.ok_or_else(|| {
                <Q::Error as serde::de::Error>::custom(format!(
                    "a registration lacks its argument {what}"
                ))
            })
        }
        let asked = match method {
            "win_event" => Some(Asked::WinEvent {
                event: next(seq, "event")?,
                process: next(seq, "process")?,
            }),
            "uia_handler" => Some(Asked::UiaHandler {
                group: next(seq, "group")?,
                handled: next(seq, "handled")?,
                request: next(seq, "request")?,
                route: next(seq, "route")?,
            }),
            "uia_focus" => Some(Asked::UiaFocus {
                request: next(seq, "request")?,
            }),
            _ => None,
        };
        if let Some(asked) = asked {
            let id = next(seq, "id")?;
            return Ok(Some(Self::Sink { asked, id }));
        }
        Ok(Some(match method {
            "uia_group" => Self::UiaGroup {},
            "uia_add_group" => Self::UiaAddGroup {
                element: next(seq, "element")?,
                group: next(seq, "group")?,
            },
            "uia_remove_group" => Self::UiaRemoveGroup {
                element: next(seq, "element")?,
                group: next(seq, "group")?,
            },
            "uia_remove_focus" => Self::UiaRemoveFocus {
                handler: next(seq, "handler")?,
            },
            _ => return Ok(None),
        }))
    }

    /// The object its line gives: the hook's or the handler's id of one that
    /// takes a sink.
    #[must_use]
    pub const fn gives(&self) -> Option<ObjectId> {
        match self {
            Self::Sink { id, .. } => Some(*id),
            Self::UiaGroup {}
            | Self::UiaAddGroup { .. }
            | Self::UiaRemoveGroup { .. }
            | Self::UiaRemoveFocus { .. } => None,
        }
    }

    /// The objects its arguments name, each given before it; the one it gives
    /// is [`gives`](Self::gives)'s.
    #[must_use]
    pub fn objects(&self) -> Vec<ObjectId> {
        match self {
            Self::Sink { asked, .. } => match asked {
                Asked::WinEvent { .. } => Vec::new(),
                Asked::UiaHandler { group, request, .. } => vec![*group, *request],
                Asked::UiaFocus { request } => vec![*request],
            },
            Self::UiaGroup {} => Vec::new(),
            Self::UiaAddGroup { element, group } | Self::UiaRemoveGroup { element, group } => {
                vec![*element, *group]
            }
            Self::UiaRemoveFocus { handler } => vec![*handler],
        }
    }

    /// Changes each object its line names by `change`.
    pub fn objects_mut(&mut self, change: &mut dyn FnMut(&mut ObjectId)) {
        match self {
            Self::Sink { asked, id } => {
                match asked {
                    Asked::WinEvent { .. } => {}
                    Asked::UiaHandler { group, request, .. } => {
                        change(group);
                        change(request);
                    }
                    Asked::UiaFocus { request } => change(request),
                }
                change(id);
            }
            Self::UiaGroup {} => {}
            Self::UiaAddGroup { element, group } | Self::UiaRemoveGroup { element, group } => {
                change(element);
                change(group);
            }
            Self::UiaRemoveFocus { handler } => change(handler),
        }
    }

    /// The objects `answer`, its recorded answer, gives: a group's id.
    ///
    /// # Errors
    ///
    /// The answer is not a registration's answer.
    pub fn answered(&self, answer: &Json) -> Result<Vec<ObjectId>, serde_json::Error> {
        match self {
            Self::Sink {
                asked: Asked::WinEvent { .. },
                ..
            } => {
                let _: bool = serde_json::from_str(answer.text())?;
                Ok(Vec::new())
            }
            Self::UiaGroup {} => {
                let made: Result<ObjectId, i32> = serde_json::from_str(answer.text())?;
                Ok(made.into_iter().collect())
            }
            Self::Sink { .. }
            | Self::UiaAddGroup { .. }
            | Self::UiaRemoveGroup { .. }
            | Self::UiaRemoveFocus { .. } => {
                let _: Result<(), i32> = serde_json::from_str(answer.text())?;
                Ok(Vec::new())
            }
        }
    }
}
