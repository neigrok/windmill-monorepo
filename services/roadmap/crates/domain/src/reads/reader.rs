use crate::account::Account;
use crate::blocks::{Block, Blocks};
use crate::errors::{BlockError, PlanError};
use crate::ids::{AccountId, TreeId};
use crate::reads::head::TreeHead;
use crate::records::{Meta, Visibility};
use crate::roadmap::Roadmap;
use crate::time::EpochMillis;

// Who reads a roadmap: nobody signed in, or an account, with the owners it blocked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reader {
    Anonymous,
    Account { account: AccountId, blocks: Blocks },
}

impl Reader {
    pub fn new(account: AccountId, blocks: Blocks) -> Reader {
        Reader::Account { account, blocks }
    }

    pub fn account(&self) -> Option<&AccountId> {
        match self {
            Reader::Anonymous => None,
            Reader::Account { account, .. } => Some(account),
        }
    }

    pub fn owns(&self, owner: &AccountId) -> bool {
        match self {
            Reader::Anonymous => false,
            Reader::Account { account, .. } => account == owner,
        }
    }

    // The owners none of whose roadmaps there is to this reader.
    pub fn hidden_owners(&self) -> Vec<&AccountId> {
        match self {
            Reader::Anonymous => Vec::new(),
            Reader::Account { blocks, .. } => blocks.owners(),
        }
    }

    // A roadmap is its owner's to read, and once its meta reaches the public, that of everyone who did not block them.
    pub fn may_read(&self, owner: &AccountId, meta: Option<&Meta>) -> bool {
        let public = meta.is_some_and(|meta| meta.reach() == Visibility::Public);
        let hidden = match self {
            Reader::Anonymous => false,
            Reader::Account { blocks, .. } => blocks.hides(owner),
        };

        self.owns(owner) || (public && !hidden)
    }

    // The block of the roadmap's owner this reader makes by pressing it there; none where that very one stands.
    pub fn press_block(
        &self,
        tree: TreeId,
        head: Option<&TreeHead>,
        at: EpochMillis,
    ) -> Result<Option<Block>, BlockError> {
        let Reader::Account { account, blocks } = self else {
            return Err(BlockError::NoSuchTree { tree });
        };
        if blocks.pressed_on(tree).is_some() {
            return Ok(None);
        }

        let readable = head.filter(|head| head.is_readable_by(self) && !self.owns(head.owner()));
        let Some(head) = readable else {
            return Err(BlockError::NoSuchTree { tree });
        };
        if blocks.count() >= Blocks::MOST {
            return Err(BlockError::Limit { most: Blocks::MOST });
        }

        let owner = head.owner().clone();
        Ok(Some(Block::new(account.clone(), owner, tree, at)))
    }

    // The roadmap where it stands and the reader may read it; to him there is no such tree otherwise.
    pub fn readable_roadmap<'a>(
        &self,
        account: &'a Account,
        tree: TreeId,
    ) -> Result<&'a Roadmap, PlanError> {
        let stood = account.roadmap(tree).filter(|_| account.standing(tree).stands());
        let Some(roadmap) = stood else {
            return Err(PlanError::NoSuchTree { tree });
        };

        if !self.may_read(account.owner(), roadmap.meta()) {
            return Err(PlanError::NoSuchTree { tree });
        }

        Ok(roadmap)
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::TreeSeq;

    use super::*;

    #[test]
    fn a_press_blocks_a_roadmap_s_owner_once_and_only_by_one_the_reader_may_read_of_another() {
        let head = |owner: &str, reach: Visibility| {
            let meta = Meta::new("Big plan".to_owned()).with_reach(reach);
            TreeHead::new(
                TreeId::derived(1),
                AccountId::new(owner),
                TreeSeq::new(1),
                Some(meta),
            )
        };
        let of = |owner: &str, tree: u64| {
            let at = EpochMillis::new(1_000);
            Block::new(
                AccountId::new("Jane Doe"),
                AccountId::new(owner),
                TreeId::derived(tree),
                at,
            )
        };
        let jane =
            |blocks: Vec<Block>| Reader::new(AccountId::new("Jane Doe"), Blocks::new(blocks));
        let press = |reader: Reader, head: Option<TreeHead>| {
            let pressed =
                reader.press_block(TreeId::derived(1), head.as_ref(), EpochMillis::new(1_000));
            pressed.map_err(|refused| refused.to_string())
        };
        let johns = || Some(head("John Doe", Visibility::Public));
        let full =
            (0..1_000).map(|number| of(&format!("Owner {number}"), 0x100 + number)).collect();

        let first = press(jane(vec![]), johns());
        let again = press(jane(vec![of("John Doe", 1)]), johns());
        let again_closed = press(jane(vec![of("John Doe", 1)]), None);
        let refused = [
            press(jane(vec![of("John Doe", 2)]), johns()),
            press(jane(vec![]), Some(head("John Doe", Visibility::Private))),
            press(jane(vec![]), Some(head("Jane Doe", Visibility::Public))),
            press(jane(vec![]), None),
            press(Reader::Anonymous, johns()),
        ];
        let past_the_most = press(jane(full), johns());

        let no_tree = Err("no tree t_0000000000000001 the caller may read".to_owned());
        assert_eq!(first, Ok(Some(of("John Doe", 1))));
        assert_eq!((again, again_closed), (Ok(None), Ok(None)));
        assert_eq!(refused, [(); 5].map(|()| no_tree.clone()));
        assert_eq!(
            past_the_most,
            Err("an account holds 1000 blocks at most: take one back to press another".to_owned())
        );
    }
}
