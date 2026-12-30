use crate::ids::{AccountId, TreeId, TreeSeq};
use crate::plans::planned::Caller;
use crate::reads::reader::Reader;
use crate::records::Meta;

// What a read of a tree loads of its owner's account: the roadmaps around it, or all of them for his guides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Around {
    Tree,
    Account,
}

// A tree as the reads keyed by its id alone find it: its living scope's owner and seq, and its meta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeHead {
    tree: TreeId,
    owner: AccountId,
    seq: TreeSeq,
    meta: Option<Meta>,
}

impl TreeHead {
    pub fn new(tree: TreeId, owner: AccountId, seq: TreeSeq, meta: Option<Meta>) -> TreeHead {
        TreeHead {
            tree,
            owner,
            seq,
            meta,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn seq(&self) -> TreeSeq {
        self.seq
    }

    // The roadmap its meta says it was forked from, whose title its share page may name.
    pub fn forked_from(&self) -> Option<TreeId> {
        self.meta.as_ref().and_then(Meta::forked_from)
    }

    // Whether the caller reads on; whether the tree stands is for the roadmaps around it to tell.
    pub fn is_readable_by(&self, reader: &Reader) -> bool {
        reader.may_read(&self.owner, self.meta.as_ref())
    }

    // A reader's guide is the tree's own, so only the owner's read reaches past the roadmaps around the tree.
    pub fn around(&self, caller: &Caller, asked: Around) -> Around {
        match asked {
            Around::Tree => Around::Tree,
            Around::Account if *caller.account() == self.owner => Around::Account,
            Around::Account => Around::Tree,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::blocks::Blocks;
    use crate::plans::planned::Grant;
    use crate::records::Visibility;

    use super::*;

    // Ann's tree, of the reach given, or bare where none is.
    fn head(reach: Option<Visibility>) -> TreeHead {
        let meta = reach.map(|reach| Meta::new("Big plan".to_owned()).with_reach(reach));
        let tree = TreeId::new("t_0000000000000001").unwrap();

        TreeHead::new(tree, AccountId::new("A"), TreeSeq::new(4), meta)
    }

    #[test]
    fn a_roadmap_is_its_owners_to_read_and_anyones_once_public_signed_in_or_not() {
        let ann = Reader::new(AccountId::new("A"), Blocks::default());
        let bob = Reader::new(AccountId::new("B"), Blocks::default());
        let nobody = Reader::Anonymous;

        let private = head(Some(Visibility::Private));
        let public = head(Some(Visibility::Public));
        let bare = head(None);

        assert_eq!(
            [
                private.is_readable_by(&ann),
                private.is_readable_by(&bob),
                private.is_readable_by(&nobody),
                public.is_readable_by(&bob),
                public.is_readable_by(&nobody),
                bare.is_readable_by(&ann),
                bare.is_readable_by(&bob),
            ],
            [true, false, false, true, true, true, false]
        );
    }

    #[test]
    fn only_the_owner_reads_his_whole_account_for_guides() {
        let ann = Caller::new(AccountId::new("A"), &[Grant::Read]);
        let bob = Caller::new(AccountId::new("B"), &[Grant::Read]);
        let public = head(Some(Visibility::Public));

        assert_eq!(
            [
                public.around(&ann, Around::Account),
                public.around(&bob, Around::Account),
                public.around(&ann, Around::Tree),
            ],
            [Around::Account, Around::Tree, Around::Tree]
        );
    }
}
