use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use sync_replica::outcome::{Moved, Next};
use sync_replica_sqlite::asked::{AskedRequest, SaidWord};
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::errors::{CallError, FileFault, TurnError};
use sync_replica_sqlite::function::{ReadingFunction, WritePlan, WritingFunction, Written};
use sync_replica_sqlite::watch::{Observed, Revision, Settled, Watch};

// What the last turns of one engine moved, by names alone. It lies in memory and holds so many turns.
#[derive(Default)]
struct TurnLog {
    turns: VecDeque<(Revision, Moved)>,
}

impl TurnLog {
    // A mark that a person makes comes back in some five turns, and a screen looks once in half a second.
    const TURNS: usize = 32;

    fn add(&mut self, settled: &Settled) {
        if self.turns.len() == Self::TURNS {
            self.turns.pop_front();
        }
        self.turns.push_back((settled.revision(), Moved::new(settled.decided())));
    }

    // A turn that is not here, since it is long ago or has not been added yet, may have moved anything.
    fn outdates(&self, watch: &Watch, last: Revision) -> bool {
        let unseen = self.turns.iter().filter(|(turn, _)| *turn > watch.as_of() && *turn <= last);
        let unseen: Vec<&Moved> = unseen.map(|(_, moved)| moved).collect();

        let is_told_whole = unseen.len() as u64 == last.turns_since(watch.as_of());
        !is_told_whole || unseen.into_iter().any(|moved| watch.basis().is_touched_by(moved))
    }
}

// The engine of a store with the log of its turns. Whatever changes the store goes through here, so no turn is left out of it.
pub struct LoggedEngine {
    engine: Engine,
    log: Mutex<TurnLog>,
}

impl LoggedEngine {
    pub fn new(engine: Engine) -> LoggedEngine {
        LoggedEngine {
            engine,
            log: Mutex::default(),
        }
    }

    pub fn decide(&self, asked: AskedRequest) -> Result<Settled, CallError<TurnError>> {
        let settled = self.engine.decide(asked)?;

        self.log().add(&settled);
        Ok(settled)
    }

    pub fn write_through<F: WritingFunction>(
        &self,
        plan: WritePlan,
        function: F,
    ) -> Result<Written<F::Answer>, CallError<TurnError>> {
        let written = self.engine.write_through(plan, function)?;

        if let Some(settled) = written.settled() {
            self.log().add(settled);
        }
        Ok(written)
    }

    pub fn read_through<F: ReadingFunction>(
        &self,
        function: F,
    ) -> Result<Observed<F::Answer>, CallError<TurnError>> {
        self.engine.read_through(function)
    }

    pub fn hear(&self, said: SaidWord) -> Result<Next, CallError<TurnError>> {
        self.engine.hear(said)
    }

    pub fn empty_log(&self) -> Result<(), CallError<FileFault>> {
        self.engine.empty_log()
    }

    // Whether an answer may be another by now. Where the engine stopped, nobody knows yet what stands.
    pub fn outdates(&self, watch: &Watch) -> bool {
        let last = self.engine.revision();

        self.engine.is_stopped() || self.log().outdates(watch, last)
    }

    // A turn is added in one step, so a lock left by one that panicked holds a whole log.
    fn log(&self) -> MutexGuard<'_, TurnLog> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
