use std::collections::BTreeSet;
use std::future::Future;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::{AccountId, Entropy, IdSeed, RequestId, TreeId, TreeSeq};
use product_roadmap::plans::create_subtree::NewSubtree;
use product_roadmap::plans::create_tree::{NewTree, TreeCreated};
use product_roadmap::plans::planned::{Caller, Planned};
use sync_server::ports::clock::Entropy as EntropySource;
use sync_server::ports::store::Store;

use crate::calls::{PlannedCalls, ServerCalls};
use crate::create_subtree::{CreateSubtree, SubtreeAnswer};
use crate::create_tree::CreateTree;
use crate::edit_account::EditAccount;
use crate::edit_tree::EditTree;
use crate::errors::EditFailure;

// What an edit reads around its tree: the neighbourhood, with the owner's folders, or every root its openers hang from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditRead {
    Tree,
    TreeAndFolders,
    CountingRoots,
}

// One edit of one tree as the domain plans it; every edit runs the same read, plan and call.
pub trait TreeEdit: Send + Sync {
    type Receipt: Send + Sync;

    // The engine's name for the edit's call, which with its arguments tells a resend from another call.
    const CALL: &'static str;

    const READ: EditRead;

    fn tree(&self) -> TreeId;

    // The trees the edit would open, read with its tree's neighbourhood so the plan can tell the caller's own.
    fn opening(&self) -> BTreeSet<TreeId>;

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<Self::Receipt>, PlanError>;
}

// The answer an edit gives its caller, rendered from its plan before the call, so the call keeps it for a resend.
pub trait Replies<R>: Send + Sync {
    fn reply(&self, receipt: &R, landed: Landed) -> String;
}

// One edit of the caller's own account as the domain plans it, from his whole account, his folders among it.
pub trait AccountEdit: Send + Sync {
    type Receipt: Send + Sync;

    const CALL: &'static str;

    fn plan(
        &self,
        account: Account,
        caller: &Caller,
        seed: &IdSeed,
    ) -> Result<Planned<Self::Receipt>, PlanError>;
}

// The answer an account edit gives, rendered from its plan before the call: it names no tree seq.
pub trait AccountReplies<R>: Send + Sync {
    fn reply(&self, receipt: &R) -> String;
}

// Where the edited tree stands for the reply: as read, by a dry run, or as the edit's call lands it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landed {
    DryRun(TreeSeq),
    Written(TreeSeq),
}

// How an edit was sent: its arguments but the request, then the request, the seq its caller read, and a dry run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    args: String,
    request: Option<RequestId>,
    expected_seq: Option<TreeSeq>,
    dry_run: bool,
}

impl Sending {
    pub fn new(args: String) -> Self {
        Self {
            args,
            request: None,
            expected_seq: None,
            dry_run: false,
        }
    }

    pub fn with_request(self, request: Option<RequestId>) -> Self {
        Self { request, ..self }
    }

    pub fn with_expected_seq(self, expected_seq: Option<TreeSeq>) -> Self {
        Self {
            expected_seq,
            ..self
        }
    }

    pub fn with_dry_run(self, dry_run: bool) -> Self {
        Self { dry_run, ..self }
    }

    pub fn args(&self) -> &str {
        &self.args
    }

    pub fn request(&self) -> Option<&RequestId> {
        self.request.as_ref()
    }

    pub fn expected_seq(&self) -> Option<TreeSeq> {
        self.expected_seq
    }

    pub fn dry_run(&self) -> bool {
        self.dry_run
    }

    // The seed this send's new ids come from: its request, or one draw where it carries none.
    pub fn seed(&self, caller: &AccountId, entropy: &dyn EntropySource) -> IdSeed {
        if let Some(request) = &self.request {
            return IdSeed::Request {
                caller: caller.clone(),
                request: request.clone(),
            };
        }

        let mut drawn = [0; 16];
        entropy.fill(&mut drawn);
        IdSeed::Entropy(Entropy::new(drawn))
    }
}

// What the doors edit through, whatever store and engine run the edit: the port a door holds it by.
pub trait Edits: Send + Sync {
    fn edit<E: TreeEdit, P: Replies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> impl Future<Output = Result<String, EditFailure>> + Send;

    fn edit_account<E: AccountEdit, P: AccountReplies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> impl Future<Output = Result<String, EditFailure>> + Send;

    fn create_tree(
        &self,
        caller: &Caller,
        sending: &Sending,
        tree: &NewTree,
    ) -> impl Future<Output = Result<TreeCreated, EditFailure>> + Send;

    fn create_subtree(
        &self,
        caller: &Caller,
        sending: &Sending,
        holder: TreeId,
        subtree: &NewSubtree,
    ) -> impl Future<Output = Result<SubtreeAnswer, EditFailure>> + Send;
}

// The edits a door runs over the service's store and engine: a tree's, the caller's account's, a founding, a planting.
pub struct StoreEdits<S, C> {
    tree: EditTree<S, C>,
    account: EditAccount<S, C>,
    root: CreateTree<S, C>,
    subtree: CreateSubtree<S, C>,
}

impl<S, C> StoreEdits<S, C> {
    pub fn new(
        tree: EditTree<S, C>,
        account: EditAccount<S, C>,
        root: CreateTree<S, C>,
        subtree: CreateSubtree<S, C>,
    ) -> Self {
        Self {
            tree,
            account,
            root,
            subtree,
        }
    }
}

impl<S: Store, C: PlannedCalls + ServerCalls> Edits for StoreEdits<S, C> {
    fn edit<E: TreeEdit, P: Replies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> impl Future<Output = Result<String, EditFailure>> + Send {
        self.tree.run(caller, sending, edit, replies)
    }

    fn edit_account<E: AccountEdit, P: AccountReplies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> impl Future<Output = Result<String, EditFailure>> + Send {
        self.account.run(caller, sending, edit, replies)
    }

    fn create_tree(
        &self,
        caller: &Caller,
        sending: &Sending,
        tree: &NewTree,
    ) -> impl Future<Output = Result<TreeCreated, EditFailure>> + Send {
        self.root.run(caller, sending, tree)
    }

    fn create_subtree(
        &self,
        caller: &Caller,
        sending: &Sending,
        holder: TreeId,
        subtree: &NewSubtree,
    ) -> impl Future<Output = Result<SubtreeAnswer, EditFailure>> + Send {
        self.subtree.run(caller, sending, holder, subtree)
    }
}
