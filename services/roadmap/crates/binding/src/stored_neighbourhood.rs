use std::sync::Arc;

use product_roadmap::account::Account;
use product_roadmap::gallery::OwnScopeEditedAt;
use product_roadmap::ids::{AccountId as DomainAccount, TreeId};
use product_roadmap::reads::neighbourhood::{Neighbourhood, Reach, Records, Wave};
use product_roadmap::time::EpochMillis;
use sync_core::id::{AccountId, RecordKey};
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapLink, RoadmapType};
use crate::errors::StoredAccountError;
use crate::stored_roadmap::StoredRoadmap;

// The owner's trees around one tree, read wave by wave as its neighbourhood asks, and when its own scope was written.
pub struct StoredNeighbourhood {
    account: Account,
    edited_at: OwnScopeEditedAt,
}

impl StoredNeighbourhood {
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
        tree: TreeId,
        reach: Reach,
    ) -> Result<StoredNeighbourhood, StoredAccountError> {
        let neighbourhood = Neighbourhood::new(DomainAccount::new(owner.as_str()), tree, reach);

        StoredNeighbourhood::find_waves(codec, read, owner, neighbourhood).await
    }

    // Each wave in a fixed number of statements: tree records, roadmaps by their scopes together, or openers by ref.
    pub async fn find_waves<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
        mut neighbourhood: Neighbourhood,
    ) -> Result<StoredNeighbourhood, StoredAccountError> {
        let account_scope = codec.account_scope(owner);
        let tree_type = codec.type_decl(RoadmapType::Tree);
        let opens = codec.ref_field(RoadmapLink::PointerOpens);
        let tree = neighbourhood.tree();

        let mut edited_at = OwnScopeEditedAt::new(EpochMillis::new(0));
        loop {
            neighbourhood = match neighbourhood.wave() {
                Wave::Records(asked) => {
                    let rows = match &asked {
                        Records::Every => read.find_rows(&account_scope, tree_type).await?,
                        Records::Of(trees) => {
                            let ids = codec.tree_record_ids(trees);
                            read.find_rows_by_ids(&account_scope, tree_type, &ids).await?
                        }
                    };

                    let mut trees = Vec::new();
                    for row in &rows {
                        let key = RecordKey::new(tree_type.id(), row.id().clone());
                        let address = RowAddress::new(account_scope.clone(), key);
                        trees.push(codec.tree(&address, row.record())?);
                    }
                    neighbourhood.with_records(&asked, trees)
                }
                Wave::Roadmaps(asked) => {
                    let found = StoredRoadmap::find_many(codec, read, owner, &asked).await?;

                    let mut roadmaps = Vec::new();
                    for stored in found {
                        if stored.roadmap().tree() == tree {
                            edited_at = OwnScopeEditedAt::new(stored.scope_edited_at());
                        }
                        roadmaps.push(stored.into_roadmap());
                    }
                    neighbourhood.with_roadmaps(&asked, roadmaps)
                }
                Wave::OpenersOf(searched) => {
                    let ids = codec.tree_record_ids(&searched);

                    let pointers = read.find_owned_by_ref(owner, opens, &ids).await?;
                    let openers =
                        pointers.keys().map(|address| codec.held_tree(address.scope())).collect();
                    neighbourhood.with_openers(&searched, openers)
                }
                Wave::Done => break,
            };
        }

        Ok(StoredNeighbourhood {
            account: neighbourhood.into_account()?,
            edited_at,
        })
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn into_account(self) -> Account {
        self.account
    }

    // The newest `ru` of the tree's own scope; a tree it holds no roadmap of was never edited.
    pub fn edited_at(&self) -> OwnScopeEditedAt {
        self.edited_at
    }
}
