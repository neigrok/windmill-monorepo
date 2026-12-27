use device_kit::acts::Held;
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{ReadError, Unreadable};
use crate::records::HeldGym;
use crate::routines::Program;
use crate::workout::open::OpenWorkout;

// The gym at one moment: the routines, the movements, and the workout a person is in. All of it is one reading, so no screen shows a workout beside a routine of another moment.
#[derive(Clone, Debug, PartialEq)]
pub struct GymPicture {
    program: Program,
    workout: Result<Option<OpenWorkout>, Unreadable>,
}

impl GymPicture {
    // A workout or a set that nobody can read shuts no routine.
    fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        now: EpochMillis,
    ) -> Result<GymPicture, ReadError> {
        let gym = HeldGym::read(store)?;
        let former_names = FormerNames::read(store)?;
        let catalogue = Catalogue::shown(gym.drawn(), seeds, &former_names)?;
        let workout = OpenWorkout::read(store, &gym, &catalogue, now);

        Ok(GymPicture {
            program: Program::shown(gym.drawn(), catalogue)?,
            workout: ReadError::answered(workout)?,
        })
    }

    pub fn program(&self) -> &Program {
        &self.program
    }

    // None where no workout is open, and an error where nobody can say whether one is.
    pub fn workout(&self) -> Result<Option<&OpenWorkout>, Unreadable> {
        match &self.workout {
            Ok(open) => Ok(open.as_ref()),
            Err(unreadable) => Err(*unreadable),
        }
    }
}

// The gym as the phone draws it at a moment, with whose it is, so what a person does to it goes to nobody else's.
pub struct ReadGym<'s> {
    seeds: &'s Seeds,
    now: EpochMillis,
}

impl<'s> ReadGym<'s> {
    pub fn new(seeds: &'s Seeds, now: EpochMillis) -> ReadGym<'s> {
        ReadGym { seeds, now }
    }
}

impl ReadingFunction for ReadGym<'_> {
    type Answer = Result<Held<GymPicture>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let picture = GymPicture::read(store, self.seeds, self.now);

        ReadError::answered(picture.map(|picture| Held::new(binding, picture)))
    }
}
