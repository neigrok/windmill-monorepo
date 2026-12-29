use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use actions::action::Workbench;
use actions::follow_ledger::{FollowError, FollowLedger, LedgerReading, LedgerStep};
use tokio::sync::{Notify, watch};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use vendors::subscriptions::Subscriptions;

// How far the copy was seen to have come, by a reading that is over.
#[derive(Clone, Copy)]
struct Seen {
    reading: u64,
    seq: i64,
    latest_seq: i64,
}

// Readings are counted as they begin, so that whoever waits goes by one that began after they asked.
#[derive(Clone, Copy, Default)]
struct Progress {
    begun: u64,
    seen: Option<Seen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Reached,
    Behind,
    // The copy has all of the ledger, which ends before what was asked for.
    PastTheLedger,
}

// Keeps the copy of the subscriptions' ledger, page after page.
pub struct LedgerFollower {
    ledger: FollowLedger<Subscriptions>,
    progress: watch::Sender<Progress>,
    asked: Notify,
}

impl LedgerFollower {
    const OPERATION: &str = "accounts.ledger";
    const PERIOD: Duration = Duration::from_secs(5);
    const RETRY: Duration = Duration::from_secs(30);
    const STALLED_AFTER: Duration = Duration::from_secs(60);
    const REPORTED_EVERY: Duration = Duration::from_secs(5 * 60);
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    pub fn new(workbench: Workbench, ledger: Arc<Subscriptions>) -> Self {
        Self {
            ledger: FollowLedger::new(workbench, ledger),
            progress: watch::Sender::default(),
            asked: Notify::new(),
        }
    }

    // Has the ledger read at once, and waits a little until the copy holds that event.
    pub async fn reach(&self, seq: i64) -> Reach {
        let mut progress = self.progress.subscribe();
        let asked_at = progress.borrow().begun;
        self.asked.notify_one();

        let later = |progress: &Progress| progress.seen.filter(|seen| seen.reading > asked_at);
        let is_there = |progress: &Progress| later(progress).is_some_and(|seen| seen.seq >= seq);
        let waited = timeout(Self::LONGEST_WAIT, progress.wait_for(is_there)).await;
        if waited.is_ok_and(|reached| reached.is_ok()) {
            return Reach::Reached;
        }

        match later(&self.progress.borrow()) {
            Some(seen) if seen.seq >= seen.latest_seq && seen.latest_seq < seq => {
                Reach::PastTheLedger
            }
            Some(_) | None => Reach::Behind,
        }
    }

    pub async fn follow(&self, stop: CancellationToken) {
        let pace = async {
            let mut known_words = HashSet::new();
            let mut moved_at = Instant::now();
            let mut reported_at: Option<Instant> = None;
            loop {
                self.progress.send_modify(|progress| progress.begun += 1);
                let read = self.ledger.follow().await;
                if let Ok(reading) = &read {
                    self.note(reading, &mut known_words);
                }

                if read.as_ref().is_ok_and(|reading| reading.step != LedgerStep::Behind) {
                    moved_at = Instant::now();
                    reported_at = None;
                }
                let is_stalled = moved_at.elapsed() >= Self::STALLED_AFTER
                    && reported_at.is_none_or(|last| last.elapsed() >= Self::REPORTED_EVERY);
                if is_stalled {
                    reported_at = Some(Instant::now());
                }
                Self::log(&read, is_stalled);

                let wait = Self::wait_after(&read);
                tokio::select! {
                    () = sleep(wait) => {}
                    () = self.asked.notified() => {}
                }
            }
        };
        tokio::select! {
            () = pace => {}
            () = stop.cancelled() => {}
        }
    }

    // A word is told of once, for a person to teach this service what it means.
    fn note(&self, reading: &LedgerReading, known_words: &mut HashSet<String>) {
        for word in &reading.unknown_words {
            if known_words.insert(word.clone()) {
                tracing::error!(
                    operation = Self::OPERATION,
                    outcome = "unknown word",
                    word,
                    "the subscriptions' ledger says a word that is not known here"
                );
            }
        }

        match reading.step {
            LedgerStep::CaughtUp | LedgerStep::Copied { .. } | LedgerStep::Rebuilt { .. } => {
                self.progress.send_modify(|progress| {
                    progress.seen = Some(Seen {
                        reading: progress.begun,
                        seq: reading.seq,
                        latest_seq: reading.latest_seq,
                    });
                });
            }
            LedgerStep::Behind | LedgerStep::Overtaken => {}
        }
    }

    fn wait_after(read: &Result<LedgerReading, FollowError>) -> Duration {
        let Ok(reading) = read else {
            return Self::RETRY;
        };

        match reading.step {
            LedgerStep::Copied { .. } | LedgerStep::Rebuilt { .. }
                if reading.seq < reading.latest_seq =>
            {
                Duration::ZERO
            }
            LedgerStep::CaughtUp | LedgerStep::Copied { .. } | LedgerStep::Rebuilt { .. } => {
                Self::PERIOD
            }
            LedgerStep::Overtaken => Duration::ZERO,
            LedgerStep::Behind => Self::RETRY,
        }
    }

    fn log(read: &Result<LedgerReading, FollowError>, is_stalled: bool) {
        let operation = Self::OPERATION;
        let fault = match read {
            Ok(reading) => match reading.step {
                LedgerStep::CaughtUp | LedgerStep::Overtaken => return,
                LedgerStep::Copied { conflicts } | LedgerStep::Rebuilt { conflicts, .. }
                    if conflicts > 0 =>
                {
                    tracing::error!(
                        operation,
                        outcome = "conflict",
                        conflicts,
                        "a period was recorded again under another account, which changed nothing"
                    );
                    return;
                }
                LedgerStep::Copied { .. } => {
                    let behind = reading.latest_seq - reading.seq;
                    tracing::info!(operation, outcome = "copied", behind);
                    return;
                }
                LedgerStep::Rebuilt { cause, .. } => {
                    tracing::error!(
                        operation,
                        outcome = "rebuilt",
                        cause,
                        "the subscriptions' ledger was restored, and the copy is made anew from it"
                    );
                    return;
                }
                LedgerStep::Behind => "it gives no event, and says it has more".to_owned(),
            },
            Err(FollowError::Ledger(fault)) => fault.0.clone(),
            Err(FollowError::Action(error)) => error.to_string(),
        };

        if is_stalled {
            tracing::error!(operation, outcome = "stalled", fault);
        } else {
            tracing::warn!(operation, outcome = "waiting", fault);
        }
    }
}
