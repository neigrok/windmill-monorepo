use std::collections::BTreeMap;
use std::sync::Arc;

use domain::account::Account;
use domain::folders::Folders;
use domain::gallery::OwnScopeEditedAt;
use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::reads::summaries::TreeDates;
use domain::records::{Life, Tree};
use domain::time::EpochMillis;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{AccountId, RecordKey};
use sync_core::row::Row;
use sync_server::ports::store::{ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;
use crate::stored_roadmap::{RoadmapRows, StoredRoadmap};

// What a read of the owner's whole account takes: his roadmaps, and his folders where its answer files his trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountRead {
    Roadmaps,
    RoadmapsAndFolders,
}

// The owner's account as one read of the store holds it, and when each tree was written.
pub struct StoredAccount {
    account: Account,
    edited_at: BTreeMap<TreeId, OwnScopeEditedAt>,
    dates: BTreeMap<TreeId, TreeDates>,
}

impl StoredAccount {
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
        taken: AccountRead,
    ) -> Result<StoredAccount, StoredAccountError> {
        let type_id = |roadmap_type: RoadmapType| codec.type_decl(roadmap_type).id();
        let account_scope = codec.account_scope(owner);
        let address = |row: &Row| RowAddress::new(account_scope.clone(), row.key());

        let mut types = vec![
            RoadmapType::Tree,
            RoadmapType::Meta,
            RoadmapType::Node,
            RoadmapType::Edge,
            RoadmapType::Kind,
            RoadmapType::Progress,
            RoadmapType::Pointer,
        ];
        match taken {
            AccountRead::Roadmaps => {}
            AccountRead::RoadmapsAndFolders => types.push(RoadmapType::Folder),
        }
        let declared: Vec<&TypeDecl> =
            types.into_iter().map(|roadmap_type| codec.type_decl(roadmap_type).as_ref()).collect();
        let owned = read.find_owned_rows(owner, &declared).await?;

        let mut trees = Vec::new();
        let mut roadmaps = Vec::new();
        let mut edited_at = BTreeMap::new();
        let mut dates = BTreeMap::new();
        for row in owned.rows(&account_scope, type_id(RoadmapType::Tree)) {
            let tree = codec.tree(&address(row), row.record())?;
            let created_at = EpochMillis::new(row.rc().get());
            let mut written = TreeDates::new(created_at, EpochMillis::new(row.ru().get()));

            if tree.present() {
                let rows = RoadmapRows::owned(codec, &owned, owner, tree.id());
                let stored = StoredRoadmap::new(codec, owner, tree.id(), &rows)?;
                let scope_edited_at = stored.scope_edited_at();
                edited_at.insert(tree.id(), OwnScopeEditedAt::new(scope_edited_at));
                written = written.with_edit(scope_edited_at).with_edit(stored.marked_at());
                roadmaps.push(stored.into_roadmap());
            }
            dates.insert(tree.id(), written);
            trees.push(tree);
        }

        // A read that takes no folders finds none to decode, so no folder of his can fail it.
        let mut folders = Vec::new();
        for row in owned.rows(&account_scope, type_id(RoadmapType::Folder)) {
            if row.record().is_alive() {
                folders.push(codec.folder(&address(row), row.record())?);
            }
        }

        let account = Account::new(DomainAccount::new(owner.as_str()), trees, roadmaps)?;

        Ok(StoredAccount {
            account: account.with_folders(Folders::new(folders)?),
            edited_at,
            dates,
        })
    }

    // The owner's tree records alone, dead ones included: which roadmap hangs from which.
    pub async fn find_trees<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
    ) -> Result<Vec<Tree>, StoredAccountError> {
        let account_scope = codec.account_scope(owner);
        let tree_type = codec.type_decl(RoadmapType::Tree);
        let rows = read.find_rows(&account_scope, tree_type).await?;

        let mut trees = Vec::new();
        for row in &rows {
            let key = RecordKey::new(tree_type.id(), row.id().clone());
            let address = RowAddress::new(account_scope.clone(), key);
            trees.push(codec.tree(&address, row.record())?);
        }

        Ok(trees)
    }

    // The owner's living folders alone, for an edit that files a roadmap without reading his whole account.
    pub async fn find_folders<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
    ) -> Result<Folders, StoredAccountError> {
        let account_scope = codec.account_scope(owner);
        let folder_type = codec.type_decl(RoadmapType::Folder);
        let rows = read.find_rows(&account_scope, folder_type).await?;

        let mut folders = Vec::new();
        for row in rows.iter().filter(|row| row.record().is_alive()) {
            let key = RecordKey::new(folder_type.id(), row.id().clone());
            let address = RowAddress::new(account_scope.clone(), key);
            folders.push(codec.folder(&address, row.record())?);
        }

        Ok(Folders::new(folders)?)
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn into_account(self) -> Account {
        self.account
    }

    // The newest `ru` of the tree's own scope; a tree the account holds no roadmap of was never edited.
    pub fn edited_at(&self, tree: TreeId) -> OwnScopeEditedAt {
        let never = OwnScopeEditedAt::new(EpochMillis::new(0));
        self.edited_at.get(&tree).copied().unwrap_or(never)
    }

    // Every tree record's dates, its roadmap's scope and the owner's marks on it folded in where it has one.
    pub fn dates(&self) -> &BTreeMap<TreeId, TreeDates> {
        &self.dates
    }
}
