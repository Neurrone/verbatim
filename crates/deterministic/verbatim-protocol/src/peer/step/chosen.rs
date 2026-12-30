//! A read whose set of properties is chosen as the program runs, as the rules of
//! extensions choose what is asked of a control.

use std::collections::BTreeSet;

use verbatim_model::property::{BesideIdentity, OF_IDENTITY, PropertyId};

use super::Read;
use crate::peer::batch;
use crate::peer::properties::NodeApi;
use crate::peer::read::{PropertyReads, SetMismatch};
use crate::peer::reference::NodeRef;
use crate::peer::set::{ReadAs, of_node};

/// What a node answered of a set chosen as the program runs, which each step that
/// reads one holds.
#[derive(Debug)]
pub struct Chosen(PropertyReads);

impl Chosen {
    /// The answers, in the set's order: none for a property that the node's API has
    /// no read for.
    #[must_use]
    pub fn into_reads(self) -> PropertyReads {
        self.0
    }
}

impl ReadAs for Chosen {
    type Asked = BTreeSet<BesideIdentity>;

    fn properties(set: &Self::Asked) -> Vec<PropertyId> {
        let set = set.iter().map(|asked| asked.id());
        OF_IDENTITY.into_iter().chain(set).collect()
    }

    fn of_node(
        set: &Self::Asked,
        api: NodeApi,
        values: PropertyReads,
    ) -> Result<Self, SetMismatch> {
        let set: Vec<_> = set.iter().map(|asked| asked.id()).collect();
        of_node(&set, api, values).map(Self)
    }
}

impl Read<Chosen> {
    /// Reads `set` of `subject`.
    #[must_use]
    pub fn chosen(
        subject: impl Into<batch::Subject<NodeRef>>,
        set: BTreeSet<BesideIdentity>,
    ) -> Self {
        Self {
            subject: subject.into(),
            set,
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::property::{PropertyValue, props};

    use super::*;
    use crate::peer::read::PropertyRead;

    fn answered(id: PropertyId, value: PropertyValue) -> PropertyRead {
        PropertyRead {
            id,
            value: Ok(Some(value)),
        }
    }

    fn answers(reads: &[PropertyRead], api: NodeApi) -> Result<Vec<PropertyRead>, SetMismatch> {
        let set = [
            BesideIdentity::of::<props::FocusInside>(),
            BesideIdentity::of::<props::Ia2Attributes>(),
        ];
        let chosen = Chosen::of_node(&set.into(), api, PropertyReads(reads.to_vec()));
        chosen.map(|chosen| chosen.into_reads().0)
    }

    /// Each that the node was asked is answered once, with a value of its type, and
    /// one that its API has no read for is none.
    #[test]
    fn a_chosen_set_is_answered_whole_or_refused() {
        let inside = answered(PropertyId::FocusInside, PropertyValue::Flag(true));
        let none = PropertyRead {
            id: PropertyId::Ia2Attributes,
            value: Ok(None),
        };
        let both = [inside.clone(), none.clone()];
        let in_order = |reads: Vec<PropertyRead>| {
            let mut reads = reads;
            reads.sort_by_key(|read| read.id);
            reads
        };
        assert_eq!(
            answers(&both[..1], NodeApi::Msaa),
            Ok(in_order(both.to_vec()))
        );
        let turned = [none, inside.clone()];
        assert_eq!(answers(&turned, NodeApi::Ia2), Ok(in_order(both.to_vec())));
        let wrong = answered(PropertyId::FocusInside, PropertyValue::Integer(1));
        for reads in [
            &both[..1],
            &[inside.clone(), inside.clone(), both[1].clone()],
            &[wrong, both[1].clone()],
        ] {
            assert!(answers(reads, NodeApi::Ia2).is_err());
        }
        assert!(answers(&both, NodeApi::Msaa).is_err());
    }
}
