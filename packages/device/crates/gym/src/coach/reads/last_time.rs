use product_gym::ids::MovementId;
use product_gym::movement::Movements;
use product_gym::reads::last_time::LastTime;
use product_gym::reads::receipt::ReadReceipt;
use product_gym::workout::{NotedSet, NotedWorkout};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::log::LogDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;

// The last finished workout that trained a movement, and its sets of it. A movement nobody ever trained answers with its id alone.
pub struct LastTimeOfOne<'c> {
    movement: &'c str,
}

impl<'c> LastTimeOfOne<'c> {
    pub fn new(input: CallInput<'c>) -> Result<LastTimeOfOne<'c>, CoachRefusal> {
        Ok(LastTimeOfOne {
            movement: input.text("exerciseId")?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let movements = gym.movements()?;
        let workouts = gym.log()?.workouts();
        let found = MovementMemory::new(self.movement, &movements, &workouts);
        let memory = found.ok_or(CoachRefusal::Refused)?;

        let mut read = ReadReceipt::default();
        memory.receive(&mut read);
        let told = match memory.routine_name() {
            Some(name) => memory.told().str("routine", name),
            None => memory.told(),
        };
        Ok(CoachAnswer::new(told.object()).with_read(read))
    }
}

// What the log remembers of a movement that the gym knows, or that was trained in it before it was gone.
pub struct MovementMemory {
    movement: MovementId,
    last: Option<LastTime>,
}

impl MovementMemory {
    pub fn new(
        movement: &str,
        movements: &Movements<'_>,
        workouts: &[NotedWorkout],
    ) -> Option<MovementMemory> {
        let movement = MovementId::new(movement).ok()?;
        let last = LastTime::new(&movement, workouts);

        let is_known = last.is_some() || movements.find(&movement).is_some();
        is_known.then_some(MovementMemory { movement, last })
    }

    pub fn is_trained(&self) -> bool {
        self.last.is_some()
    }

    pub fn routine_name(&self) -> Option<&str> {
        self.last.as_ref()?.workout().shown_name().filter(|name| !name.is_empty())
    }

    // The sets by their number, and one that has none yet before them.
    pub fn told(&self) -> ObjectBuilder {
        let told = ObjectBuilder::new().str("exerciseId", self.movement.as_str());
        let Some(last) = &self.last else {
            return told;
        };

        let mut sets: Vec<&NotedSet> = last.sets().iter().collect();
        sets.sort_by_key(|noted| (noted.set().number(), noted.set().id()));
        let sets = sets.into_iter().map(LogDocument::set).collect();
        told.json("session", LogDocument::workout(last.workout())).json("sets", Json::Array(sets))
    }

    pub fn receive(&self, read: &mut ReadReceipt) {
        let Some(last) = &self.last else {
            return;
        };

        read.saw_workout(last.workout());
        for noted in last.sets() {
            read.saw_set(noted.set());
        }
    }
}
