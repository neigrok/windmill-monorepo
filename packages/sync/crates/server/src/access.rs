use sync_core::id::AccountId;

use crate::ports::store::{ScopeHead, ScopeState};
use crate::refusal::{Refusal, RefusalCode};

// Who reads a tree, for one principal, an account or anonymous, and what one it cannot read answers.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'p> {
    principal: Option<&'p AccountId>,
}

// What a scope answers its reader: what it reads, or `gone` to a dead tree's owner, `not-found` otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access<T> {
    Readable(T),
    Gone,
    NotFound,
}

impl<T> Access<T> {
    // What an admission answers it: `scope-dead` once gone, `not-found` when it cannot be read.
    pub fn admitted(self) -> Result<T, Refusal> {
        match self {
            Self::Readable(read) => Ok(read),
            Self::Gone => Err(Refusal::new(RefusalCode::ScopeDead)),
            Self::NotFound => Err(Refusal::new(RefusalCode::NotFound)),
        }
    }
}

impl<'p> Reader<'p> {
    pub fn new(principal: Option<&'p AccountId>) -> Self {
        Self { principal }
    }

    // Its owner reads an alive tree, and so does everyone, anonymous included, once the tree is open.
    pub fn reads(&self, tree: &ScopeHead) -> bool {
        let alive = match tree.state() {
            ScopeState::Alive => true,
            ScopeState::Dead { .. } => false,
        };
        alive && (self.owns(tree) || tree.open())
    }

    pub fn principal(&self) -> Option<&'p AccountId> {
        self.principal
    }

    pub fn owns(&self, tree: &ScopeHead) -> bool {
        self.principal == Some(tree.owner())
    }

    pub fn tree<'h>(&self, tree: Option<&'h ScopeHead>) -> Access<&'h ScopeHead> {
        let Some(tree) = tree else {
            return Access::NotFound;
        };

        let dead = match tree.state() {
            ScopeState::Alive => false,
            ScopeState::Dead { .. } => true,
        };
        if dead && self.owns(tree) {
            return Access::Gone;
        }
        if !self.reads(tree) {
            return Access::NotFound;
        }
        Access::Readable(tree)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{ScopeKey, TreeId};
    use sync_core::json::Json;

    use super::*;

    #[test]
    fn a_tree_reads_to_its_owner_alive_to_everyone_open_and_admission_answers_what_it_cannot_read()
    {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = TreeId::new("b_00000001").unwrap();
        let private = ScopeHead::tree(tree, john.clone(), product, governor).unwrap();
        let open = private.clone().with_open(true);
        let dead = open.clone().killed(EpochMs::new(5_000).unwrap());

        let readers = [
            Reader::new(Some(&john)),
            Reader::new(Some(&jane)),
            Reader::new(None),
        ];
        let answers =
            readers.map(|reader| [&private, &open, &dead].map(|tree| reader.tree(Some(tree))));

        assert_eq!(
            answers,
            [
                [
                    Access::Readable(&private),
                    Access::Readable(&open),
                    Access::Gone
                ],
                [Access::NotFound, Access::Readable(&open), Access::NotFound],
                [Access::NotFound, Access::Readable(&open), Access::NotFound],
            ]
        );
        assert_eq!(Reader::new(None).tree(None), Access::NotFound);

        let admitted = answers[0].map(|answer| answer.admitted().map(ScopeHead::open));
        assert_eq!(
            admitted,
            [
                Ok(false),
                Ok(true),
                Err(Refusal::new(RefusalCode::ScopeDead))
            ]
        );
        assert_eq!(
            Reader::new(Some(&jane)).tree(Some(&private)).admitted(),
            Err(Refusal::new(RefusalCode::NotFound))
        );
    }
}
