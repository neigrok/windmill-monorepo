use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::CreatedKind;
use product_gym::commands::create_routine::CreateRoutine as NewRoutine;
use product_gym::ids::RoutineId;
use product_gym::intent::Named;
use product_gym::routine::Routine;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::{GymScope, PlanLines, StoredRecord};

// A new routine, which lands without asking, for it takes nothing away. The same one under the call's id is what the call made before, and it is told as it was made whatever the person changed since.
pub struct CreateRoutine {
    asked: NewRoutine,
}

impl CreateRoutine {
    pub fn new(input: CallInput<'_>) -> Result<CreateRoutine, CoachRefusal> {
        let id = RoutineId::new(input.text("id")?).map_err(|_| CoachRefusal::InvalidArguments)?;
        let name = input.name()?.ok_or(CoachRefusal::InvalidArguments)?;
        let position = i64::from(input.position()?);

        let asked = NewRoutine::new(id, name, position, input.lines()?);
        Ok(CreateRoutine {
            asked: asked.map_err(|_| CoachRefusal::Refused)?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let asked = self.asked.routine();
        let id = asked.id().as_str();
        let creation = gym.made(
            GymScope::ROUTINE_CREATION,
            id,
            StoredRecord::routine_creation,
        )?;
        if let Named::Alive(Some(made)) = creation {
            return Ok(CoachAnswer::new(made));
        }

        let held = gym.made(GymScope::ROUTINE, id, StoredRecord::routine)?;
        if let Named::Alive(made) = &held
            && CreateRoutine::is_the_same(made, asked)
        {
            return Ok(CoachAnswer::new(ProgramDocument::routine(made).object()));
        }

        let routine = self.asked.run(&held, &gym.movements()?)?;
        let position = Json::Number(Number::count(u64::from(routine.position())));
        let write = RecordWrite::create(GymScope::ROUTINE, RecordId::named(id))
            .with_value("name", Json::String(routine.name().as_str().into()))
            .with_value("position", position)
            .with_value("entries", PlanLines::written(routine.entries()));
        let told = ProgramDocument::routine(&routine).object();
        Ok(CoachAnswer::new(told).with_write(CreatedKind::Routine, id, Draft::new().with(write)))
    }

    fn is_the_same(made: &Routine, asked: &Routine) -> bool {
        made.name() == asked.name()
            && made.position() == asked.position()
            && made.entries() == asked.entries()
    }
}
