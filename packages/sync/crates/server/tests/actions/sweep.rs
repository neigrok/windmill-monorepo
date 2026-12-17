use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_server::actions::sweep::{Pass, Sweep};
use sync_server::errors::{AdapterReport, FaultCause, StoreFault};
use sync_server::ports::store::{
    Batch, Dated, Replica, ReplicaRepository, Store, WriteTransaction,
};
use sync_server::retention::{Expired, ReplicaRetention, Retention};
use tokio::runtime::Builder;

use crate::recorded::{FailedWrite, RecordedProbe};

// What a turn logs over a store with one replica of John's unseen for longer than a year.
fn logged(failed_write: Option<FailedWrite>) -> Vec<String> {
    let probe = RecordedProbe::new(failed_write);
    let mut batch = Batch::new();
    let phone = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
    let john = AccountId::new("John Doe").unwrap();
    batch.put_replica(Replica::new(phone, john, EpochMs::ZERO));
    probe.log().record_run(async {
        let transaction = probe.engine().store().maintain().await.unwrap();
        transaction.commit(batch).await.unwrap();
    });

    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let _timers = runtime.enter();
    let mut sweep = Sweep::new(probe.engine());
    probe.log().record_run(sweep.run(EpochMs::new(40_000_000_000).unwrap()));

    let mut events = probe.log().events();
    events.retain(|event| event != "write");
    events
}

#[test]
fn a_turn_logs_what_each_kind_removed_by_its_counts_and_a_kind_that_failed_with_its_cause() {
    let removed_one = "INFO a sweep removed what is past its horizon kind=replicas replicas=1 results=0 requests=0 scopes=0 rows=0 revisions=0 more=false";
    let nothing = |kind: &str| {
        format!(
            "INFO a sweep removed what is past its horizon kind={kind} replicas=0 results=0 requests=0 scopes=0 rows=0 revisions=0 more=false"
        )
    };

    assert_eq!(
        logged(None),
        [removed_one, &nothing("requests"), &nothing("scopes")]
    );
    assert_eq!(
        logged(Some(FailedWrite::Lost(2))),
        [
            "WARN a sweep's batch failed kind=replicas more=false fault=transient connection failure (recorded: the connection is gone)",
            &nothing("requests"),
            &nothing("scopes"),
        ]
    );
    assert_eq!(
        logged(Some(FailedWrite::Faulted(3))),
        [
            removed_one,
            "ERROR a sweep's batch failed kind=requests more=false fault=fault: recorded: the disk is full",
            &nothing("scopes"),
        ]
    );
    assert_eq!(
        logged(Some(FailedWrite::Panicked(4))),
        [
            removed_one,
            &nothing("requests"),
            "ERROR a sweep's batch failed kind=scopes more=false fault=fault: a panic: write 4 is past the end of the pool",
        ]
    );
}

// Replicas two a batch: one among them that no lock can read, and one whose removal another commit overtakes.
struct DamagedReplicas<'s, S> {
    unreadable: ReplicaId,
    overtaken: ReplicaId,
    store: &'s S,
}

impl<S: Store> Retention<S::Write> for DamagedReplicas<'_, S> {
    type Key = ReplicaId;
    type Entry = Replica;

    const NAME: &'static str = "damaged";
    const KEPT: Duration = Duration::from_secs(1);
    const BATCH: usize = 2;

    async fn find(
        &self,
        after: Option<&Dated<ReplicaId>>,
        before: EpochMs,
        limit: usize,
        transaction: &mut S::Write,
    ) -> Result<Vec<Dated<ReplicaId>>, StoreFault> {
        ReplicaRetention.find(after, before, limit, transaction).await
    }

    async fn lock(
        &self,
        keys: &[ReplicaId],
        transaction: &mut S::Write,
    ) -> Result<Vec<Replica>, StoreFault> {
        if keys.contains(&self.unreadable) {
            let report = AdapterReport::new("recorded", "a replica holds no account");
            return Err(StoreFault::Fault(FaultCause::Adapter(report)));
        }
        transaction.replicas().lock_all(keys).await
    }

    fn kept_since(&self, replica: &Replica) -> Option<EpochMs> {
        Some(replica.last_seen())
    }

    async fn remove(
        &self,
        expired: Vec<Expired<Replica>>,
        batch: &mut Batch,
        transaction: &mut S::Write,
    ) -> Result<(), StoreFault> {
        if let Some(overtaken) = expired.iter().find(|one| *one.entry().id() == self.overtaken) {
            let mut first = Batch::new();
            first.put_replica(overtaken.entry().clone());
            self.store.maintain().await?.commit(first).await?;
        }
        ReplicaRetention.remove(expired, batch, transaction).await
    }
}

#[test]
fn a_failed_batch_is_logged_by_its_entries_times_with_what_its_commit_may_have_removed() {
    let probe = RecordedProbe::new(None);
    let john = AccountId::new("John Doe").unwrap();
    let phone = |n: u64| ReplicaId::new(&format!("rp_{n:032x}")).unwrap();
    let mut batch = Batch::new();
    for n in 1..=7 {
        batch.put_replica(Replica::new(
            phone(n),
            john.clone(),
            EpochMs::new(n).unwrap(),
        ));
    }
    probe.log().record_run(async {
        let transaction = probe.engine().store().maintain().await.unwrap();
        transaction.commit(batch).await.unwrap();
    });

    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let _timers = runtime.enter();
    let store = probe.engine().store();
    let mut pass = Pass::new(DamagedReplicas {
        unreadable: phone(3),
        overtaken: phone(6),
        store,
    });
    let mut turns = 0;
    while probe.log().record_run(pass.run(store, EpochMs::new(2_000).unwrap())).is_some() {
        turns += 1;
    }

    let mut events = probe.log().events();
    events.retain(|event| event != "write");
    assert_eq!(turns, 4);
    assert_eq!(
        events,
        [
            "INFO a sweep removed what is past its horizon kind=damaged replicas=2 results=0 requests=0 scopes=0 rows=0 revisions=0 more=true",
            "ERROR a sweep's batch failed kind=damaged first_since=3 last_since=4 more=true fault=fault: recorded: a replica holds no account",
            "WARN a sweep's batch failed kind=damaged first_since=5 last_since=6 may_have_removed=2 replicas more=true fault=transient serialization failure (memory: a transaction begun at commit 2 met commit 3)",
            "INFO a sweep removed what is past its horizon kind=damaged replicas=1 results=0 requests=0 scopes=0 rows=0 revisions=0 more=false",
        ]
    );
}
