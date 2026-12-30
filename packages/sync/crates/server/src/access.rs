use sync_core::id::{AccountId, ScopeKey, ScopePlace};

use crate::ports::product::HiddenOwners;
use crate::ports::store::{RowAddress, ScopeHead, ScopeState};
use crate::refusal::{Refusal, RefusalCode};

// Who reads a tree, for one principal, an account or anonymous, and what one it cannot read answers.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'p> {
    principal: Option<&'p AccountId>,
    hidden: Option<&'p HiddenOwners>,
}

// What of a tree's head says who reads it: its owner while it is alive, and everyone once it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Readership {
    owner: AccountId,
    state: ScopeState,
    open: bool,
}

// A tree its reader reads. `Reader::readable` makes one, and it is all a lock on another's tree is made from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Readable {
    tree: ScopeKey,
}

// A scope its caller may write; only `Reader::writable` makes one, so access is judged before any write lock.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Writable {
    scope: ScopeKey,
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

impl Readership {
    // Its owner's alone, as every scope is created.
    pub fn new(owner: AccountId) -> Self {
        Self {
            owner,
            state: ScopeState::Alive,
            open: false,
        }
    }

    pub fn with_state(self, state: ScopeState) -> Self {
        Self { state, ..self }
    }

    pub fn with_open(self, open: bool) -> Self {
        Self { open, ..self }
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn state(&self) -> ScopeState {
        self.state
    }

    pub fn is_alive(&self) -> bool {
        match self.state {
            ScopeState::Alive => true,
            ScopeState::Dead { .. } | ScopeState::Purged { .. } => false,
        }
    }

    pub fn open(&self) -> bool {
        self.open
    }
}

impl Readable {
    pub fn tree(&self) -> &ScopeKey {
        &self.tree
    }
}

impl Writable {
    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    // The tree an overlay is of, which whoever writes the overlay reads.
    pub fn overlaid_tree(&self) -> Option<Readable> {
        match self.scope.place() {
            ScopePlace::Overlay { tree, .. } => Some(Readable {
                tree: ScopeKey::tree(&tree),
            }),
            ScopePlace::Product { .. } | ScopePlace::Tree(_) => None,
        }
    }

    // The tree a record of this scope governs, its owner whoever writes the record; none by another scope's.
    pub fn governed_tree(&self, governing: &RowAddress) -> Option<Self> {
        if governing.scope() != &self.scope {
            return None;
        }

        let scope = governing.key().governed_tree()?;
        Some(Self { scope })
    }
}

impl<'p> Reader<'p> {
    pub fn new(principal: Option<&'p AccountId>) -> Self {
        Self {
            principal,
            hidden: None,
        }
    }

    pub fn with_hidden(self, hidden: &'p HiddenOwners) -> Self {
        Self {
            hidden: Some(hidden),
            ..self
        }
    }

    // Its owner reads an alive tree, and so does everyone, anonymous included, once it is open and its owner not hidden.
    pub fn access(&self, tree: Option<&Readership>) -> Access<()> {
        let Some(tree) = tree else {
            return Access::NotFound;
        };

        let is_own = self.principal == Some(tree.owner());
        let is_hidden = self.hidden.is_some_and(|hidden| hidden.contains(tree.owner()));
        if tree.is_alive() && (is_own || (tree.open() && !is_hidden)) {
            return Access::Readable(());
        }
        if is_own {
            return Access::Gone;
        }
        Access::NotFound
    }

    pub fn reads(&self, tree: &ScopeHead) -> bool {
        self.access(Some(tree.readership())) == Access::Readable(())
    }

    pub fn principal(&self) -> Option<&'p AccountId> {
        self.principal
    }

    pub fn owns(&self, tree: &ScopeHead) -> bool {
        self.principal == Some(tree.owner())
    }

    // Whether a tree answers as an absent one does: another account's, private or dead.
    pub fn hides(&self, tree: &ScopeHead) -> bool {
        !self.owns(tree) && !self.reads(tree)
    }

    pub fn tree<'h>(&self, tree: Option<&'h ScopeHead>) -> Access<&'h ScopeHead> {
        let Some(tree) = tree else {
            return Access::NotFound;
        };

        match self.access(Some(tree.readership())) {
            Access::Readable(()) => Access::Readable(tree),
            Access::Gone => Access::Gone,
            Access::NotFound => Access::NotFound,
        }
    }

    pub fn readable(&self, tree: &ScopeHead) -> Option<Readable> {
        self.reads(tree).then(|| Readable {
            tree: tree.key().clone(),
        })
    }

    // A product is its account's to write, a tree its owner's, an overlay its account's while it reads the tree.
    pub fn writable(
        &self,
        scope: &ScopeKey,
        tree: Option<&ScopeHead>,
    ) -> Result<Writable, Refusal> {
        let place = scope.place();
        let named = place.tree().map(ScopeKey::tree);
        let tree = tree.filter(|head| Some(head.key()) == named.as_ref());

        let writes = match place {
            ScopePlace::Product { account, .. } => self.principal == Some(&account),
            ScopePlace::Tree(_) => self.owns(self.tree(tree).admitted()?),
            ScopePlace::Overlay { account, .. } => {
                let is_own = self.principal == Some(&account);
                if is_own {
                    self.tree(tree).admitted()?;
                }
                is_own
            }
        };
        if !writes {
            return Err(Refusal::new(RefusalCode::Forbidden));
        }
        Ok(Writable {
            scope: scope.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{RecordKey, ScopeKey, TreeId};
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

    #[test]
    fn a_product_and_an_overlay_write_to_their_account_and_a_tree_to_its_owner_while_it_is_alive() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let johns_product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let johns_overlay = ScopeKey::parse("acct:John Doe/overlay/b_00000001").unwrap();
        let janes_overlay = ScopeKey::parse("acct:Jane Doe/overlay/b_00000001").unwrap();

        let tree_id = TreeId::new("b_00000001").unwrap();
        let private =
            ScopeHead::tree(tree_id, john.clone(), johns_product.clone(), governor).unwrap();
        let tree = private.key().clone();
        let open = private.clone().with_open(true);
        let dead = open.clone().killed(EpochMs::new(5_000).unwrap());

        let scopes = [&johns_product, &tree, &johns_overlay, &janes_overlay];
        let answers = [Some(private), Some(open), Some(dead), None].map(|head| {
            [&john, &jane].map(|account| {
                let reader = Reader::new(Some(account));
                scopes.map(|scope| match reader.writable(scope, head.as_ref()) {
                    Ok(writable) if writable.scope() == scope => "written".to_string(),
                    Ok(writable) => format!("{:?}", writable.scope()),
                    Err(refusal) => refusal.code().name().to_string(),
                })
            })
        });

        assert_eq!(
            answers,
            [
                [
                    ["written", "written", "written", "forbidden"],
                    ["forbidden", "not-found", "forbidden", "not-found"],
                ],
                [
                    ["written", "written", "written", "forbidden"],
                    ["forbidden", "forbidden", "forbidden", "written"],
                ],
                [
                    ["written", "scope-dead", "scope-dead", "forbidden"],
                    ["forbidden", "not-found", "forbidden", "not-found"],
                ],
                [
                    ["written", "not-found", "not-found", "forbidden"],
                    ["forbidden", "not-found", "forbidden", "not-found"],
                ],
            ]
        );

        let janes_product = ScopeKey::parse("acct:Jane Doe/probe").unwrap();
        let board = RecordKey::governing(governor, &TreeId::new("b_00000001").unwrap()).unwrap();
        let johns = Reader::new(Some(&john)).writable(&johns_product, None).unwrap();
        let governed = [johns_product, janes_product]
            .map(|scope| johns.governed_tree(&RowAddress::new(scope, board.clone())));
        let governed_scopes = governed.map(|writable| writable.map(|found| found.scope().clone()));

        assert_eq!(governed_scopes, [Some(tree), None]);
    }
}
