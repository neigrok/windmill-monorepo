use device_gym::acts::GymAct;
use device_gym::catalogue::Catalogue;
use device_gym::errors::{Refused, Unreadable};
use device_gym::gym::Gym;
use device_gym::movement_edit::{MovementEdit, NewMovement};
use device_gym::routine_save::{RoutineSave, StagedMovement};
use device_gym::routines::Program;
use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::store::DataPlace;
use product_gym::errors::RecordRef;
use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::{Loading, Pattern};
use product_gym::plan::PlanEntry;
use product_gym::routine::Routine;
use product_gym::values::Name;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::door::{Opened, Performs, Product};
use crate::report::CallName;
use crate::turn::{Answer, Changed, Turn};

impl Opened for Gym {
    const OPENING: CallName = CallName::new("gym.open");

    fn open(place: &DataPlace, presence: Presence) -> Result<Gym, StoreError> {
        Gym::new(place, presence)
    }
}

impl Product for Gym {
    type Shown = Program;
    type Refused = Refused;
    type Unreadable = Unreadable;

    const CHANGED: Changed = Changed::Gym;
    const UNREADABLE: &'static str = "gym.unreadable";

    fn read(&self) -> Result<Option<Held<Program>>, StoreError> {
        let observed = self.program()?;

        Ok(observed.into_parts().0.ok())
    }
}

impl Performs<GymAct> for Gym {
    type Made = ();

    fn perform(
        &self,
        plan: WritePlan,
        act: GymAct,
    ) -> Result<Acted<Refused, Unreadable>, StoreError> {
        self.act(plan, act)
    }
}

// A movement as a person left its form.
#[derive(Clone, Debug)]
pub enum TypedMovement {
    New {
        id: MovementId,
        name: String,
        pattern: Pattern,
        loading: Loading,
    },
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
            TypedMovement::New {
                id,
                name,
                pattern,
                loading,
            } => {
                let movement = NewMovement::new(id, &name, pattern, loading, None);
                movement.map(StagedMovement::New).map_err(Refused::Name)
            }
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

// Each act is done on the program it was asked from, and goes to nobody else's gym.
impl Device {
    // The routines and the movements as they stand, or none where they could not be read.
    pub fn gym_program(&self) -> (Option<Held<Program>>, Turn) {
        self.gym.read(CallName::new("gym.program"))
    }

    pub fn save_routine(&self, program: &Held<Program>, typed: TypedRoutine) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.save_routine"),
            self.gym_plan(program),
            || typed.save(program.shown()).map(GymAct::SaveRoutine),
        )
    }

    // Every routine that is shown, in the order they now stand.
    pub fn reorder_routines(
        &self,
        program: &Held<Program>,
        order: Vec<RoutineId>,
    ) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.reorder_routines"),
            self.gym_plan(program),
            || Ok(GymAct::ReorderRoutines(order)),
        )
    }

    pub fn delete_routine(&self, program: &Held<Program>, id: RoutineId) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.delete_routine"),
            self.gym_plan(program),
            || Ok(GymAct::DeleteRoutine(id)),
        )
    }

    pub fn save_movement(&self, program: &Held<Program>, typed: TypedMovement) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.save_movement"),
            self.gym_plan(program),
            || {
                let staged = typed.staged(program.shown().catalogue())?;

                Ok(match staged {
                    StagedMovement::New(movement) => GymAct::AddMovement(movement),
                    StagedMovement::Edited(edit) => GymAct::EditMovement(edit),
                })
            },
        )
    }

    pub fn mint_routine_id(&self, program: &Held<Program>) -> (Option<RoutineId>, Turn) {
        let plan = self.gym_plan(program);

        self.gym.ask(CallName::new("gym.mint_routine_id"), |gym| {
            gym.mint_routine_id(plan)
        })
    }

    pub fn mint_movement_id(&self, program: &Held<Program>) -> (Option<MovementId>, Turn) {
        let plan = self.gym_plan(program);

        self.gym.ask(CallName::new("gym.mint_movement_id"), |gym| {
            gym.mint_movement_id(plan)
        })
    }

    fn gym_plan(&self, program: &Held<Program>) -> WritePlan {
        WritePlan::new(program.binding().cloned(), self.clock.now())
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
            let start = DeviceStart::new(Presence::new(true), "first boot", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn program(&self) -> Held<Program> {
            let (program, turn) = self.device.gym_program();
            assert_eq!(turn, Turn::default());
            program.unwrap()
        }

        fn add_routine(&self, name: &str) -> RoutineId {
            let id = self.device.mint_routine_id(&self.program()).0.unwrap();
            let typed = TypedRoutine::new(id.clone(), name.to_owned(), vec![line("back-squat")]);
            assert_eq!(self.device.save_routine(&self.program(), typed), written());
            id
        }

        fn routine_names(&self) -> Vec<String> {
            let program = self.program();
            let routines = program.shown().routines().all().iter();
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
        Answer::new(End::Done(()), Turn::default().with_change(Changed::Gym))
    }

    fn refused(refused: Refused) -> Answer<Refused> {
        Answer::new(End::Refused(refused), Turn::default())
    }

    #[test]
    fn a_new_routine_goes_after_the_rest_and_an_edited_one_stays_where_it_was() {
        let phone = Phone::new("placed");
        let small = phone.add_routine("Small day");
        let big = phone.add_routine("Big day");
        let program = phone.program();
        let positions = program.shown().routines().all().iter().map(Routine::position);
        assert_eq!(phone.routine_names(), ["Small day", "Big day"]);
        assert_eq!(positions.collect::<Vec<_>>(), [0, 1]);

        let lines = vec![line("back-squat")];
        let typed = TypedRoutine::new(small.clone(), "Light day".to_owned(), lines).edited();
        assert_eq!(
            phone.device.save_routine(&phone.program(), typed),
            written()
        );
        assert_eq!(phone.routine_names(), ["Light day", "Big day"]);

        let order = vec![big, small];
        assert_eq!(
            phone.device.reorder_routines(&phone.program(), order),
            written()
        );
        assert_eq!(phone.routine_names(), ["Big day", "Light day"]);
    }

    #[test]
    fn an_editor_left_open_over_a_routine_since_deleted_does_not_bring_it_back() {
        let phone = Phone::new("deleted");
        let id = phone.add_routine("Big day");
        let opened = phone.program();
        assert_eq!(phone.device.delete_routine(&opened, id.clone()), written());
        let again = phone.device.delete_routine(&opened, id.clone());
        assert_eq!(again, Answer::new(End::Done(()), Turn::default()));

        let lines = vec![line("back-squat")];
        let typed = TypedRoutine::new(id.clone(), "Bigger day".to_owned(), lines).edited();
        let gone = refused(Refused::Gone(RecordRef::Routine(id)));
        assert_eq!(phone.device.save_routine(&opened, typed.clone()), gone);
        assert_eq!(phone.device.save_routine(&phone.program(), typed), gone);
        assert!(phone.routine_names().is_empty());
    }

    #[test]
    fn a_routine_is_saved_with_the_movements_that_wait_for_it_and_a_movement_by_itself() {
        let phone = Phone::new("movements");
        let press = phone.device.mint_movement_id(&phone.program()).0.unwrap();
        let single = Loading::new(Equipment::Dumbbell, 1).unwrap();
        let renamed = |name: &str| TypedMovement::Edited {
            id: press.clone(),
            name: name.to_owned(),
            loading: single,
        };
        let name = || {
            let program = phone.program();
            let movement = program.shown().catalogue().find(&press).unwrap();
            assert_eq!(movement.loading(), single);
            movement.name().as_str().to_owned()
        };

        let made = TypedMovement::New {
            id: press.clone(),
            name: "Small press".to_owned(),
            pattern: Pattern::Press,
            loading: single,
        };
        let id = phone.device.mint_routine_id(&phone.program()).0.unwrap();
        let typed = TypedRoutine::new(id, "Big day".to_owned(), vec![line(press.as_str())]);
        let first = typed.clone().with_movements(vec![made]);
        assert_eq!(
            phone.device.save_routine(&phone.program(), first),
            written()
        );
        assert_eq!(name(), "Small press");

        let second = typed.edited().with_movements(vec![renamed("Big press")]);
        assert_eq!(
            phone.device.save_routine(&phone.program(), second),
            written()
        );
        assert_eq!(name(), "Big press");

        let edited = phone.device.save_movement(&phone.program(), renamed("Bigger press"));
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
        assert_eq!(phone.device.save_movement(&phone.program(), typed), gone);
    }
}
