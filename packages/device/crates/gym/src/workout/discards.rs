use std::collections::BTreeSet;

use device_kit::draft::Draft;
use device_kit::refusals::Refusals;
use product_gym::ids::WorkoutId;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::references::{RecordName, Reference};
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::queued_commands::{QueuedCommand, QueuedCommandsQuery};
use sync_replica_sqlite::function::LentStore;

use crate::errors::ReadError;
use crate::records::GymScope;

// The workouts a person discarded on this phone. Each was finished first, and where another phone had discarded it already that finish is refused, though all they asked for has come about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Discards(BTreeSet<WorkoutId>);

impl Discards {
    pub fn new(row: Option<&Json>) -> Discards {
        let members = row.and_then(Json::as_object).map(|row| row.members()).unwrap_or_default();
        let workouts = members.iter().filter_map(|(id, _)| WorkoutId::new(id).ok());

        Discards(workouts.collect())
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<Discards, ReadError> {
        let gym = GymScope::new()?;
        let keys = DeviceRowsPart::Keys(BTreeSet::from([GymScope::DISCARDS.into()]));
        let row = DeviceRowsQuery::new(store.registry(), gym.scope(), keys)?;
        let rows = store.read(&row)?;

        Ok(Discards::new(rows.first().map(DeviceRow::value)))
    }

    // Those whose finish the account has yet to answer, or has refused. No other can be told of again.
    pub fn read_unsettled(store: &mut LentStore<'_, '_>) -> Result<Discards, ReadError> {
        let gym = GymScope::new()?;
        let discards = Discards::read(store)?;
        let queued = store.read(&QueuedCommandsQuery::new(gym.scope().clone()))?;
        let refusals = Refusals::read(store, GymScope::PRODUCT)?;

        let queued = queued.commands().iter().map(QueuedCommand::command);
        let queued = queued.flat_map(|command| command.touched()).map(Reference::name);
        let refused = refusals.all().iter().filter_map(|refusal| refusal.subject());
        let unsettled: BTreeSet<&RecordName> = queued.chain(refused).collect();

        let discards = discards.0.into_iter().filter(|workout| {
            unsettled.iter().any(|name| {
                name.type_name() == GymScope::WORKOUT
                    && name.id().text().as_deref() == Some(workout.as_str())
            })
        });
        Ok(Discards(discards.collect()))
    }

    pub fn with(mut self, workout: WorkoutId) -> Discards {
        self.0.insert(workout);
        self
    }

    pub fn contains(&self, workout: &str) -> bool {
        self.0.iter().any(|discarded| discarded.as_str() == workout)
    }

    // Beside the act that discards the last of them.
    pub fn drafted(&self, draft: Draft) -> Draft {
        let row = self.0.iter().fold(ObjectBuilder::new(), |row, workout| {
            row.bool(workout.as_str(), true)
        });

        draft.with_device_row(GymScope::DISCARDS, Some(row.object()))
    }
}
