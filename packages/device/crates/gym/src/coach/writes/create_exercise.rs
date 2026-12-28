use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::CreatedKind;
use product_gym::commands::create_movement::CreateMovement;
use product_gym::ids::MovementId;
use product_gym::intent::Named;
use product_gym::movement::{Equipment, Movement, OwnMovement, Pattern, Step};
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::{GymScope, Kilograms, StoredRecord};

// A movement of the person's own that Coach adds. One that stands under the call's id is what the call made before.
pub struct CreateExercise {
    asked: CreateMovement,
}

impl CreateExercise {
    pub fn new(input: CallInput<'_>) -> Result<CreateExercise, CoachRefusal> {
        let id = MovementId::new(input.text("id")?).map_err(|_| CoachRefusal::InvalidArguments)?;
        let name = input.name()?.ok_or(CoachRefusal::InvalidArguments)?;

        let pattern = input.text("pattern")?;
        let pattern = Pattern::all().into_iter().find(|known| known.name() == pattern);
        let equipment = input.text("equipment")?;
        let equipment = Equipment::all().into_iter().find(|known| known.name() == equipment);
        let step = match input.optional_number("stepKg")? {
            Some(kg) => Some(Step::new(kg).map_err(|_| CoachRefusal::Refused)?),
            None => None,
        };

        let asked = CreateMovement::new(
            id,
            name,
            pattern.ok_or(CoachRefusal::InvalidArguments)?,
            equipment.ok_or(CoachRefusal::InvalidArguments)?,
            step,
        );
        Ok(CreateExercise {
            asked: asked.map_err(|_| CoachRefusal::Refused)?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let id = self.asked.id().as_str();
        let held = gym.made(GymScope::OWN_MOVEMENT, id, StoredRecord::own_movement)?;
        if let Named::Alive(made) = &held {
            return Ok(CoachAnswer::new(CreateExercise::told(made)));
        }

        let movement = self.asked.run(&held, gym.seeds())?;
        let write = RecordWrite::create(GymScope::OWN_MOVEMENT, RecordId::named(id))
            .with_value("name", Json::String(movement.name().as_str().into()))
            .with_value("pattern", Json::String(movement.pattern().name().into()))
            .with_value(
                "equipment",
                Json::String(movement.equipment().name().into()),
            )
            .with_value("stepKg", Kilograms::written(movement.step().kg()));
        let draft = Draft::new().with(write);
        Ok(
            CoachAnswer::new(CreateExercise::told(&movement)).with_write(
                CreatedKind::Movement,
                id,
                draft,
            ),
        )
    }

    fn told(movement: &OwnMovement) -> Json {
        ProgramDocument::movement(&Movement::own(movement, None))
    }
}
