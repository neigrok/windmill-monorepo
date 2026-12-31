use std::collections::BTreeMap;

use product_gym::body::WeighIn;
use product_gym::ids::{RoutineProposalId, WorkoutId};
use product_gym::intent::Named;
use product_gym::movement::{Movements, Seeds};
use product_gym::note::Note;
use product_gym::proposal::RoutineProposal;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::LoggedWorkout;
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::records::RecordsQuery;
use sync_replica_sqlite::function::LentStore;

use crate::errors::{ReadError, Unreadable};
use crate::history::weigh_ins::WeighIns;
use crate::records::{GymScope, HeldGym, StoredRecord};
use crate::workout::held_workout::HeldWorkout;
use crate::workout::log::HeldLog;

// The gym one call of Coach's is answered over, all of one reading. Each part is read as a call asks for it, so a record nobody can read stops only the calls that need it.
pub struct StandingGym<'s> {
    gym: HeldGym,
    // When the account took each proposal in, which no view tells. One that is still on its way has no time.
    received: BTreeMap<RoutineProposalId, EpochMillis>,
    seeds: &'s Seeds,
    now: EpochMillis,
}

impl<'s> StandingGym<'s> {
    pub fn new(
        gym: HeldGym,
        received: BTreeMap<RoutineProposalId, EpochMillis>,
        seeds: &'s Seeds,
        now: EpochMillis,
    ) -> StandingGym<'s> {
        StandingGym {
            gym,
            received,
            seeds,
            now,
        }
    }

    pub fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &'s Seeds,
        now: EpochMillis,
    ) -> Result<StandingGym<'s>, ReadError> {
        let gym = HeldGym::read(store)?;

        let names = gym.drawn().names(GymScope::ROUTINE_PROPOSAL);
        let named = ScopeNames::new(GymScope::new()?.scope().clone(), names.clone());
        let records = store.read(&RecordsQuery::new(ScopePart::Named(named)))?;
        let received = names.iter().filter_map(|name| {
            let id = RoutineProposalId::new(&name.id().text()?).ok()?;
            Some((id, EpochMillis::new(records.row(name)?.rc().get())))
        });
        let received = received.collect();

        Ok(StandingGym::new(gym, received, seeds, now))
    }

    pub fn seeds(&self) -> &'s Seeds {
        self.seeds
    }

    pub fn now(&self) -> EpochMillis {
        self.now
    }

    pub fn movements(&self) -> Result<Movements<'s>, Unreadable> {
        let drawn = self.gym.drawn();
        let own = drawn.records(GymScope::OWN_MOVEMENT, StoredRecord::own_movement)?;
        let overrides =
            drawn.records(GymScope::MOVEMENT_OVERRIDE, StoredRecord::movement_override)?;

        Ok(Movements::new(self.seeds, own, overrides))
    }

    pub fn log(&self) -> Result<HeldLog, Unreadable> {
        HeldLog::shown(&self.gym, self.now)
    }

    // A workout as a change to its plan is held to it: a set that was just deleted counts until its deletion lands.
    pub fn workout(&self, id: &WorkoutId) -> Result<Named<LoggedWorkout>, Unreadable> {
        let Some(held) = HeldWorkout::shown(&self.gym, id, self.now)? else {
            return Ok(Named::Unknown);
        };

        held.standing().plan()?;
        Ok(Named::Alive(held.logged()))
    }

    pub fn routines(&self) -> Result<Vec<Routine>, Unreadable> {
        self.gym.drawn().records(GymScope::ROUTINE, StoredRecord::routine)
    }

    pub fn routine_proposals(&self) -> Result<Vec<RoutineProposal>, Unreadable> {
        let proposals =
            self.gym.drawn().records(GymScope::ROUTINE_PROPOSAL, StoredRecord::routine_proposal)?;

        let received =
            proposals.into_iter().map(|proposed| match self.received.get(proposed.id()) {
                Some(at) => {
                    let received = proposed.proposal().clone().with_created_at(*at);
                    proposed.with_proposal(received)
                }
                None => proposed,
            });
        Ok(received.collect())
    }

    pub fn weigh_ins(&self) -> Result<Vec<WeighIn>, Unreadable> {
        Ok(WeighIns::shown(self.gym.drawn())?.into_all())
    }

    // In the page's order.
    pub fn notes(&self) -> Result<Vec<Note>, Unreadable> {
        let mut notes = self.gym.drawn().records(GymScope::NOTE, StoredRecord::note)?;

        notes.sort_by(Note::compare_place);
        Ok(notes)
    }

    // The notes the account counts and places, one that was just deleted among them until its deletion lands.
    pub fn stored_notes(&self) -> Result<Vec<Note>, Unreadable> {
        let mut notes = self.gym.stored().records(GymScope::NOTE, StoredRecord::note)?;

        notes.sort_by(Note::compare_place);
        Ok(notes)
    }

    // What stands under the id a call was given for what it makes.
    pub fn made<T>(
        &self,
        type_name: &'static str,
        id: &str,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> Result<Named<T>, Unreadable> {
        self.gym.stored().named(type_name, id, read)
    }
}
