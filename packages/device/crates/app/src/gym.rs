use device_gym::acts::GymAct;
use device_gym::catalogue::Catalogue;
use device_gym::errors::{Refused, Unreadable};
use device_gym::gym::Gym;
use device_gym::movement_edit::{MovementEdit, NewMovement};
use device_gym::picture::{GymPicture, Reading};
use device_gym::routine_save::{RoutineSave, StagedMovement};
use device_gym::routines::Program;
use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use product_gym::errors::RecordRef;
use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::{Loading, Pattern};
use product_gym::plan::PlanEntry;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::Name;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::door::{Door, Opened, Performs, Product, Synced};
use crate::report::CallName;
use crate::turn::{Answer, End, Lane, Turn};

impl Opened for Gym {
    const OPENING: CallName = CallName::new("gym.open");
    const SETTING_ASIDE: CallName = CallName::new("gym.set_aside");
    const FILES: &'static str = "gym";

    fn open(place: &DataPlace, presence: Presence) -> Result<Gym, StoreError> {
        Gym::new(place, presence)
    }
}

impl Product for Gym {
    type Unreadable = Unreadable;

    const LANE: Lane = Lane::Gym;
    const UNREADABLE: &'static str = "gym.unreadable";

    fn has_forgotten(&self) -> bool {
        self.store().has_forgotten()
    }
}

impl Synced for Gym {
    const SYNCING: CallName = CallName::new("gym.sync");

    fn store(&self) -> &ProductStore {
        self.store()
    }
}

impl Performs<GymAct> for Gym {
    type Made = ();
    type Refused = Refused;

    fn perform(
        &self,
        plan: WritePlan,
        act: GymAct,
    ) -> Result<Acted<Refused, Unreadable>, StoreError> {
        self.act(plan, act)
    }
}

// A movement as a person made it in its form.
#[derive(Clone, Debug)]
pub struct MadeMovement {
    id: MovementId,
    name: String,
    pattern: Pattern,
    loading: Loading,
}

impl MadeMovement {
    pub fn new(id: MovementId, name: String, pattern: Pattern, loading: Loading) -> MadeMovement {
        MadeMovement {
            id,
            name,
            pattern,
            loading,
        }
    }

    pub(crate) fn checked(self) -> Result<NewMovement, Refused> {
        let made = NewMovement::new(self.id, &self.name, self.pattern, self.loading, None);

        made.map_err(Refused::Name)
    }
}

// A movement as a person left its form.
#[derive(Clone, Debug)]
pub enum TypedMovement {
    New(MadeMovement),
    Edited {
        id: MovementId,
        name: String,
        loading: Loading,
    },
}

impl TypedMovement {
    // Beside the movement its form was opened over.
    fn staged(self, catalogue: &Catalogue) -> Result<StagedMovement, Refused> {
        match self {
            TypedMovement::New(made) => made.checked().map(StagedMovement::New),
            TypedMovement::Edited { id, name, loading } => {
                let Some(opened) = catalogue.find(&id) else {
                    return Err(Refused::Gone(RecordRef::Movement(id)));
                };

                let edit = MovementEdit::new(opened.clone(), &name, loading);
                Ok(StagedMovement::Edited(edit))
            }
        }
    }
}

// A routine as a person left its editor, with the movements that wait for it.
#[derive(Clone, Debug)]
pub struct TypedRoutine {
    id: RoutineId,
    is_new: bool,
    name: String,
    lines: Vec<PlanEntry>,
    movements: Vec<TypedMovement>,
}

impl TypedRoutine {
    pub fn new(id: RoutineId, name: String, lines: Vec<PlanEntry>) -> TypedRoutine {
        TypedRoutine {
            id,
            is_new: true,
            name,
            lines,
            movements: Vec::new(),
        }
    }

    // One that stood in the program its editor was opened over.
    pub fn edited(self) -> TypedRoutine {
        TypedRoutine {
            is_new: false,
            ..self
        }
    }

    pub fn with_movements(self, movements: Vec<TypedMovement>) -> TypedRoutine {
        TypedRoutine { movements, ..self }
    }

    // Beside the routine its editor was opened over. A new one goes after the rest.
    fn save(self, program: &Program) -> Result<RoutineSave, Refused> {
        let movements = self.movements.into_iter();
        let movements = movements.map(|movement| movement.staged(program.catalogue()));
        let movements: Vec<StagedMovement> = movements.collect::<Result<_, _>>()?;

        let name = Name::new(&self.name);
        if self.is_new {
            let position = program.routines().next_position();
            let routine = Routine::new(self.id, name, self.lines).with_position(position);
            return Ok(RoutineSave::new(None, routine, movements));
        }

        let Some(opened) = program.routines().find(&self.id) else {
            return Err(Refused::Gone(RecordRef::Routine(self.id)));
        };
        let edited = opened.clone().with_name(name).with_entries(self.lines);
        Ok(RoutineSave::new(Some(opened.clone()), edited, movements))
    }
}

// Each act is done on the gym it was asked from, and goes to nobody else's.
impl Device {
    // The gym as it stands, or none where it could not be read.
    pub fn gym_picture(&self) -> (Option<Held<GymPicture>>, Turn) {
        self.picture(Reading::Whole)
    }

    // The same at once, for whoever has seen nothing of it yet. Where the log is not read in it, that is read next.
    pub fn first_gym_picture(&self) -> (Option<Held<GymPicture>>, Turn) {
        self.picture(Reading::First)
    }

    fn picture(&self, reading: Reading) -> (Option<Held<GymPicture>>, Turn) {
        let (gym, turn) = self.read_gym(reading);
        let Some(gym) = gym else {
            return (None, turn);
        };

        let (gym, sent) = self.with_not_taken_sent(gym, reading);
        let turn = turn.followed_by(sent);
        let Some(gym) = gym else {
            return (None, turn);
        };

        let (gym, told) = self.with_unsent_sets(gym);
        (Some(gym), turn.followed_by(told))
    }

    // What goes again by itself goes as it is first seen here, before a person is told of it: one after the other, each in a write that lets go of its refusal. Only a start that was refused goes so, and it goes as an import, so one that is refused again waits for the person.
    fn with_not_taken_sent(
        &self,
        gym: Held<GymPicture>,
        reading: Reading,
    ) -> (Option<Held<GymPicture>>, Turn) {
        let going = gym.shown().not_taken().count_going_by_themselves();
        if going == 0 {
            return (Some(gym), Turn::default());
        }

        let sent = (0..going).fold(Turn::default(), |turn, _| {
            turn.followed_by(self.send_not_taken(&gym).turn().clone())
        });
        let (gym, read) = self.read_gym(reading);
        (gym, sent.followed_by(read))
    }

    // Only a workout that is under way has sets to mark, and a gym that nobody can say this of is shown all the same.
    fn with_unsent_sets(&self, gym: Held<GymPicture>) -> (Held<GymPicture>, Turn) {
        let Ok(Some(open)) = gym.shown().workout() else {
            return (gym, Turn::default());
        };

        let call = CallName::new("gym.unsent_sets");
        let (unsent, turn) = self.gym.read(call, |gym| {
            gym.unsent_sets(&self.app_version, open).map(Some)
        });
        match unsent {
            Some(unsent) => (gym.with_shown(|picture| picture.with_unsent(unsent)), turn),
            None => (gym, turn),
        }
    }

    // Where the workout or the log alone could not be read, that is told beside the rest.
    fn read_gym(&self, reading: Reading) -> (Option<Held<GymPicture>>, Turn) {
        let call = CallName::new("gym.picture");
        let now = EpochMillis::new(self.clock.now().wall());
        let (gym, turn) = self.gym.read(call, |gym| {
            Ok(gym.picture(now, reading)?.into_parts().0.ok())
        });

        match gym.as_ref().is_none_or(|gym| gym.shown().is_readable()) {
            true => (gym, turn),
            false => (gym, turn.with_report(Door::<Gym>::unreadable(call))),
        }
    }

    pub fn save_routine(&self, gym: &Held<GymPicture>, typed: TypedRoutine) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.save_routine"),
            self.gym_plan(gym),
            || typed.save(gym.shown().program()).map(GymAct::SaveRoutine),
        )
    }

    pub fn delete_routine(&self, gym: &Held<GymPicture>, id: RoutineId) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.delete_routine"),
            self.gym_plan(gym),
            || Ok(GymAct::DeleteRoutine(id)),
        )
    }

    // The line that this picture of the gym tells is closed. Where it tells none, that is done already.
    pub fn close_refused_change(&self, gym: &Held<GymPicture>) -> Answer<Refused> {
        let Some(refused) = gym.shown().refused() else {
            return Answer::new(End::Done(()), Turn::default());
        };

        self.gym.act(
            CallName::new("gym.close_refused_change"),
            self.gym_plan(gym),
            || Ok(GymAct::CloseRefused(refused.as_read().clone())),
        )
    }

    pub fn save_movement(&self, gym: &Held<GymPicture>, typed: TypedMovement) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.save_movement"),
            self.gym_plan(gym),
            || {
                let staged = typed.staged(gym.shown().program().catalogue())?;

                Ok(match staged {
                    StagedMovement::New(movement) => GymAct::AddMovement(movement),
                    StagedMovement::Edited(edit) => GymAct::EditMovement(edit),
                })
            },
        )
    }

    pub fn mint_routine_id(&self, gym: &Held<GymPicture>) -> (Option<RoutineId>, Turn) {
        let plan = self.gym_plan(gym);

        self.gym.ask(CallName::new("gym.mint_routine_id"), |gym| {
            gym.mint_routine_id(plan)
        })
    }

    pub fn mint_movement_id(&self, gym: &Held<GymPicture>) -> (Option<MovementId>, Turn) {
        let plan = self.gym_plan(gym);

        self.gym.ask(CallName::new("gym.mint_movement_id"), |gym| {
            gym.mint_movement_id(plan)
        })
    }

    pub(crate) fn gym_plan<S>(&self, shown: &Held<S>) -> WritePlan {
        WritePlan::new(shown.binding().cloned(), self.clock.now())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use product_gym::movement::Equipment;
    use product_gym::plan::Targets;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::End;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_gym_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn gym(&self) -> Held<GymPicture> {
            let (gym, turn) = self.device.gym_picture();
            assert_eq!(turn, Turn::default());
            gym.unwrap()
        }

        fn add_routine(&self, name: &str) -> RoutineId {
            let id = self.device.mint_routine_id(&self.gym()).0.unwrap();
            let typed = TypedRoutine::new(id.clone(), name.to_owned(), vec![line("back-squat")]);
            assert_eq!(self.device.save_routine(&self.gym(), typed), written());
            id
        }

        fn routine_names(&self) -> Vec<String> {
            let gym = self.gym();
            let routines = gym.shown().program().routines().all().iter();
            routines.map(|routine| routine.name().as_str().to_owned()).collect()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn line(movement: &str) -> PlanEntry {
        PlanEntry::new(MovementId::new(movement).unwrap(), Targets::default())
    }

    fn written() -> Answer<Refused> {
        Answer::new(End::Done(()), Turn::written(Lane::Gym))
    }

    fn refused(refused: Refused) -> Answer<Refused> {
        Answer::new(End::Refused(refused), Turn::default())
    }

    #[test]
    fn a_new_routine_goes_after_the_rest_and_an_edited_one_stays_where_it_was() {
        let phone = Phone::new("placed");
        let small = phone.add_routine("Small day");
        phone.add_routine("Big day");
        let gym = phone.gym();
        let positions = gym.shown().program().routines().all().iter().map(Routine::position);
        assert_eq!(phone.routine_names(), ["Small day", "Big day"]);
        assert_eq!(positions.collect::<Vec<_>>(), [0, 1]);

        let lines = vec![line("back-squat")];
        let typed = TypedRoutine::new(small, "Light day".to_owned(), lines).edited();
        assert_eq!(phone.device.save_routine(&phone.gym(), typed), written());
        assert_eq!(phone.routine_names(), ["Light day", "Big day"]);
    }

    #[test]
    fn an_editor_left_open_over_a_routine_since_deleted_does_not_bring_it_back() {
        let phone = Phone::new("deleted");
        let id = phone.add_routine("Big day");
        let opened = phone.gym();
        assert_eq!(phone.device.delete_routine(&opened, id.clone()), written());
        let again = phone.device.delete_routine(&opened, id.clone());
        assert_eq!(again, Answer::new(End::Done(()), Turn::default()));

        let lines = vec![line("back-squat")];
        let typed = TypedRoutine::new(id.clone(), "Bigger day".to_owned(), lines).edited();
        let gone = refused(Refused::Gone(RecordRef::Routine(id)));
        assert_eq!(phone.device.save_routine(&opened, typed.clone()), gone);
        assert_eq!(phone.device.save_routine(&phone.gym(), typed), gone);
        assert!(phone.routine_names().is_empty());
    }

    #[test]
    fn a_routine_is_saved_with_the_movements_that_wait_for_it_and_a_movement_by_itself() {
        let phone = Phone::new("movements");
        let press = phone.device.mint_movement_id(&phone.gym()).0.unwrap();
        let single = Loading::new(Equipment::Dumbbell, 1).unwrap();
        let renamed = |name: &str| TypedMovement::Edited {
            id: press.clone(),
            name: name.to_owned(),
            loading: single,
        };
        let name = || {
            let gym = phone.gym();
            let movement = gym.shown().program().catalogue().find(&press).unwrap();
            assert_eq!(movement.loading(), single);
            movement.name().as_str().to_owned()
        };

        let made = MadeMovement::new(
            press.clone(),
            "Small press".to_owned(),
            Pattern::Press,
            single,
        );
        let id = phone.device.mint_routine_id(&phone.gym()).0.unwrap();
        let typed = TypedRoutine::new(id, "Big day".to_owned(), vec![line(press.as_str())]);
        let first = typed.clone().with_movements(vec![TypedMovement::New(made)]);
        assert_eq!(phone.device.save_routine(&phone.gym(), first), written());
        assert_eq!(name(), "Small press");

        let second = typed.edited().with_movements(vec![renamed("Big press")]);
        assert_eq!(phone.device.save_routine(&phone.gym(), second), written());
        assert_eq!(name(), "Big press");

        let edited = phone.device.save_movement(&phone.gym(), renamed("Bigger press"));
        assert_eq!(edited, written());
        assert_eq!(name(), "Bigger press");
    }

    #[test]
    fn a_form_over_a_movement_the_gym_does_not_have_is_told_it_is_gone() {
        let phone = Phone::new("no_movement");
        let missing = MovementId::new("no-such-movement").unwrap();
        let typed = TypedMovement::Edited {
            id: missing.clone(),
            name: "Big press".to_owned(),
            loading: Loading::new(Equipment::Barbell, 2).unwrap(),
        };

        let gone = refused(Refused::Gone(RecordRef::Movement(missing)));
        assert_eq!(phone.device.save_movement(&phone.gym(), typed), gone);
    }
}
