use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use product_gym::commands::log_sets::SetClaim;
use product_gym::ids::{LogShareId, MovementId, WorkoutId};
use product_gym::intent::Named;
use product_gym::movement::{Movements, Seeds};
use product_gym::reads::history::HistoryWorkout;
use product_gym::share::{LogShare, ShareToken, WorkoutShare};
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedWorkout, NotedSet, Span, Workout};
use sync_core::id::AccountId;
use sync_core::order_key::OrderKey;
use sync_server::errors::RuleError;
use sync_server::ports::clock::Entropy;
use sync_server::ports::product::Locked;

use crate::declarations::{GymLink, GymType};
use crate::desk::GymDesk;
use crate::log_tables::{SetTable, WorkoutTable};
use crate::receipts::{Receipt, ReceiptKind, ReceiptTable};
use crate::records::GymRecord;
use crate::share_tables::{LogShareTable, WorkoutShareTable};
use crate::stored_rows::StoredRows;

// The account a door's write is decided over, as it stands under the engine's lock.
pub trait HeldAccount: Send {
    fn now(&self) -> EpochMillis;

    fn seeds(&self) -> &Seeds;

    // The key after the last of these, by which a new record lands below them all.
    fn order_after(&self, last: Option<&str>) -> String;

    // What stands under the id.
    fn find_named<R: GymRecord + Send>(
        &mut self,
        id: &str,
    ) -> impl Future<Output = Result<Named<R>, RuleError>> + Send;

    // What stands under each id, and whether the set first logged there was this one, in the sets' order.
    fn find_claims(
        &mut self,
        sets: &[NotedSet],
    ) -> impl Future<Output = Result<Vec<SetClaim>, RuleError>> + Send;

    // Every alive record of a type an account holds few of.
    fn find_all<R: GymRecord + Send>(
        &mut self,
    ) -> impl Future<Output = Result<Vec<R>, RuleError>> + Send;

    // A workout with its sets.
    fn find_workout(
        &mut self,
        id: &WorkoutId,
    ) -> impl Future<Output = Result<Named<LoggedWorkout>, RuleError>> + Send;

    fn find_open_workouts(
        &mut self,
    ) -> impl Future<Output = Result<Vec<LoggedWorkout>, RuleError>> + Send;

    // Every workout with its sets, for the one write that copies them.
    fn find_log(&mut self) -> impl Future<Output = Result<Vec<LoggedWorkout>, RuleError>> + Send;

    // The first finished workout but this one that the span crosses.
    fn find_crossed(
        &mut self,
        span: Span,
        own: &WorkoutId,
    ) -> impl Future<Output = Result<Vec<Workout>, RuleError>> + Send;

    // What these movements are, by the seeds and what the account holds and says of them.
    fn find_movements(
        &mut self,
        ids: &BTreeSet<&MovementId>,
    ) -> impl Future<Output = Result<Movements<'_>, RuleError>> + Send;

    // How many sets of each of these movements the log holds. One that was never logged is left out.
    fn count_logged(
        &mut self,
        movements: &[MovementId],
    ) -> impl Future<Output = Result<BTreeMap<MovementId, usize>, RuleError>> + Send;

    fn find_receipt(
        &mut self,
        kind: ReceiptKind,
        id: &str,
    ) -> impl Future<Output = Result<Option<Receipt>, RuleError>> + Send;

    // Kept with the write it answers for, or not at all.
    fn add_receipt(
        &mut self,
        receipt: Receipt,
    ) -> impl Future<Output = Result<(), RuleError>> + Send;

    // A token no link has had.
    fn mint_token(&self) -> ShareToken;

    // The workout's link, over or not.
    fn find_share(
        &mut self,
        workout: &WorkoutId,
    ) -> impl Future<Output = Result<Option<WorkoutShare>, RuleError>> + Send;

    fn put_share(
        &mut self,
        share: &WorkoutShare,
    ) -> impl Future<Output = Result<(), RuleError>> + Send;

    fn remove_share(
        &mut self,
        workout: &WorkoutId,
    ) -> impl Future<Output = Result<(), RuleError>> + Send;

    // The link to the log made under the id, over or not.
    fn find_log_share(
        &mut self,
        id: &LogShareId,
    ) -> impl Future<Output = Result<Option<LogShare>, RuleError>> + Send;

    // A link with what it froze. What the links before it froze that are over by now goes.
    fn add_log_share(
        &mut self,
        share: &LogShare,
        frozen: &[HistoryWorkout],
    ) -> impl Future<Output = Result<(), RuleError>> + Send;

    fn revoke_log_share(
        &mut self,
        id: &LogShareId,
    ) -> impl Future<Output = Result<(), RuleError>> + Send;
}

// What every door's write is decided with: the desk the commands have, the sets, and the links only a door makes.
pub struct DoorDesk<W, S, C, K, G> {
    gym: GymDesk<W, C>,
    sets: Arc<S>,
    shares: K,
    log_shares: Arc<G>,
    entropy: Arc<dyn Entropy>,
}

impl<W, S, C, K, G> DoorDesk<W, S, C, K, G> {
    pub fn new(
        gym: GymDesk<W, C>,
        sets: Arc<S>,
        shares: K,
        log_shares: Arc<G>,
        entropy: Arc<dyn Entropy>,
    ) -> Self {
        Self {
            gym,
            sets,
            shares,
            log_shares,
            entropy,
        }
    }

    pub fn gym(&self) -> &GymDesk<W, C> {
        &self.gym
    }
}

// The account through one admission's lock: rows by the engine, and the rest by gym's own tables.
pub struct LockedAccount<'a, T, L, W, S, C, K, G> {
    desk: &'a DoorDesk<W, S, C, K, G>,
    account: &'a AccountId,
    now: EpochMillis,
    locked: &'a mut L,
    rows: StoredRows,
    storage: PhantomData<fn() -> T>,
}

impl<'a, T, L, W, S, C, K, G> LockedAccount<'a, T, L, W, S, C, K, G> {
    pub fn new(
        desk: &'a DoorDesk<W, S, C, K, G>,
        account: &'a AccountId,
        now: EpochMillis,
        locked: &'a mut L,
    ) -> Self {
        Self {
            rows: desk.gym.rows(&desk.gym.declarations().account_scope(account)),
            desk,
            account,
            now,
            locked,
            storage: PhantomData,
        }
    }

    // What the decision read, which holds the birth of each record it changes.
    pub fn rows(&self) -> &StoredRows {
        &self.rows
    }
}

impl<T, L, W, S, C, K, G> HeldAccount for LockedAccount<'_, T, L, W, S, C, K, G>
where
    T: Send,
    L: Locked<T>,
    W: WorkoutTable<T>,
    S: SetTable<T>,
    C: ReceiptTable<T>,
    K: WorkoutShareTable<T>,
    G: LogShareTable<T>,
{
    fn now(&self) -> EpochMillis {
        self.now
    }

    fn seeds(&self) -> &Seeds {
        self.desk.gym.seeds()
    }

    fn order_after(&self, last: Option<&str>) -> String {
        let last = last.and_then(|last| OrderKey::new(last).ok());
        OrderKey::after(last.as_ref()).as_str().to_owned()
    }

    async fn find_named<R: GymRecord + Send>(&mut self, id: &str) -> Result<Named<R>, RuleError> {
        self.rows.find(R::TYPE, &BTreeSet::from([id]), self.locked).await?;

        Ok(self.rows.named(id)?)
    }

    async fn find_claims(&mut self, sets: &[NotedSet]) -> Result<Vec<SetClaim>, RuleError> {
        let ids = sets.iter().map(|noted| noted.set().id().as_str()).collect();
        self.rows.find(GymType::Set, &ids, self.locked).await?;

        let mut claims = Vec::with_capacity(sets.len());
        for noted in sets {
            let id = noted.set().id().as_str();
            let receipt = self.find_receipt(ReceiptKind::Set, id).await?;
            let is_same_set = receipt.map(|receipt| receipt.answers(&Receipt::set(noted)));
            claims.push(SetClaim::new(self.rows.named(id)?, is_same_set));
        }
        Ok(claims)
    }

    async fn find_all<R: GymRecord + Send>(&mut self) -> Result<Vec<R>, RuleError> {
        let scope = self.locked.own_scope();
        let type_decl = self.desk.gym.declarations().type_decl(R::TYPE);
        for row in self.locked.find_rows(&scope, type_decl).await? {
            self.rows.keep(&row);
        }

        Ok(self.rows.records()?)
    }

    async fn find_workout(&mut self, id: &WorkoutId) -> Result<Named<LoggedWorkout>, RuleError> {
        let ids = BTreeSet::from([id.as_str()]);
        self.rows.find(GymType::Workout, &ids, self.locked).await?;
        self.rows.find_linked(GymLink::SetWorkout, &ids, self.locked).await?;

        Ok(self.rows.logged_workout(id)?)
    }

    async fn find_open_workouts(&mut self) -> Result<Vec<LoggedWorkout>, RuleError> {
        self.desk.gym.find_open(self.account, &mut self.rows, self.locked).await?;

        Ok(self.rows.open_workouts()?)
    }

    async fn find_log(&mut self) -> Result<Vec<LoggedWorkout>, RuleError> {
        let workouts = self.find_all().await?;
        let sets = self.desk.sets.find_all(self.locked.storage(), self.account).await?;

        Ok(LoggedWorkout::all(workouts, sets))
    }

    async fn find_crossed(
        &mut self,
        span: Span,
        own: &WorkoutId,
    ) -> Result<Vec<Workout>, RuleError> {
        self.desk.gym.find_crossed(self.account, span, own, &mut self.rows, self.locked).await?;

        Ok(self.rows.finished_workouts()?)
    }

    async fn find_movements(
        &mut self,
        ids: &BTreeSet<&MovementId>,
    ) -> Result<Movements<'_>, RuleError> {
        let seeds = self.desk.gym.seeds();
        self.rows.find_movements(&BTreeSet::new(), ids, seeds, self.locked).await?;

        Ok(self.rows.movements(seeds)?)
    }

    async fn count_logged(
        &mut self,
        movements: &[MovementId],
    ) -> Result<BTreeMap<MovementId, usize>, RuleError> {
        let storage = self.locked.storage();
        Ok(self.desk.sets.count_by_movements(storage, self.account, movements).await?)
    }

    async fn find_receipt(
        &mut self,
        kind: ReceiptKind,
        id: &str,
    ) -> Result<Option<Receipt>, RuleError> {
        self.desk.gym.find_receipt(self.account, kind, id, self.locked).await
    }

    async fn add_receipt(&mut self, receipt: Receipt) -> Result<(), RuleError> {
        self.desk.gym.add_receipt(self.account, receipt, self.locked).await
    }

    fn mint_token(&self) -> ShareToken {
        let mut bytes = [0; ShareToken::BYTES];
        self.desk.entropy.fill(&mut bytes);
        ShareToken::minted(&bytes)
    }

    async fn find_share(&mut self, workout: &WorkoutId) -> Result<Option<WorkoutShare>, RuleError> {
        let storage = self.locked.storage();
        Ok(self.desk.shares.find(storage, self.account, workout).await?)
    }

    async fn put_share(&mut self, share: &WorkoutShare) -> Result<(), RuleError> {
        Ok(self.desk.shares.put(self.locked.storage(), self.account, share).await?)
    }

    async fn remove_share(&mut self, workout: &WorkoutId) -> Result<(), RuleError> {
        Ok(self.desk.shares.remove(self.locked.storage(), self.account, workout).await?)
    }

    async fn find_log_share(&mut self, id: &LogShareId) -> Result<Option<LogShare>, RuleError> {
        Ok(self.desk.log_shares.find(self.locked.storage(), self.account, id).await?)
    }

    async fn add_log_share(
        &mut self,
        share: &LogShare,
        frozen: &[HistoryWorkout],
    ) -> Result<(), RuleError> {
        let log_shares = &self.desk.log_shares;
        log_shares.remove_lapsed(self.locked.storage(), self.account, self.now).await?;

        Ok(log_shares.add(self.locked.storage(), self.account, share, frozen).await?)
    }

    async fn revoke_log_share(&mut self, id: &LogShareId) -> Result<(), RuleError> {
        Ok(self.desk.log_shares.revoke(self.locked.storage(), self.account, id).await?)
    }
}
