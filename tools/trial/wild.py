# wild.py <first_picture.rs>: for one run only, acts of every kind on any workout there was, each end and the gym after it told in full
import sys
p=sys.argv[1]; s=open(p).read()
def sub(a,b):
    global s
    assert s.count(a)>=1,a[:80]
    s=s.replace(a,b,1)
sub('''    // One thing that a person does to their gym.
''','''    fn goes_wild(&mut self, draws: &mut Draws) {
        use std::cell::RefCell;
        thread_local!(static SEEN: RefCell<(Vec<WorkoutId>, Vec<(product_gym::ids::SetId, SetValues)>)> = RefCell::default());
        let gym = self.reads(Reading::Whole);
        let (workouts, sets) = SEEN.with_borrow_mut(|seen| {
            for noted in gym.logbook().unwrap().workouts() {
                if !seen.0.contains(noted.id()) {
                    seen.0.push(noted.id().clone());
                }
                for set in noted.sets() {
                    if !seen.1.iter().any(|(id, _)| id == set.set().id()) {
                        seen.1.push((set.set().id().clone(), SetValues::from(set)));
                    }
                }
            }
            seen.clone()
        });
        let late = |draws: &mut Draws, count: usize| match draws.below(3) {
            0 => draws.below(count.max(1)),
            _ => count.saturating_sub(1 + draws.below(4)),
        };
        let nobodys = WorkoutId::new("w_nobodys").unwrap();
        let place = late(draws, workouts.len());
        let id = match draws.below(12) {
            0 => nobodys,
            1..=5 => self.open().unwrap_or(nobodys),
            _ => workouts.get(place).cloned().unwrap_or(nobodys),
        };
        let place = late(draws, sets.len());
        let set = sets.get(place).cloned();
        let movement = draws.movement();
        let noted = gym.logbook().unwrap().workouts().iter().find(|noted| *noted.id() == id);
        let entry = PlanEntry::new(movement.clone(), Targets::default());
        let plan = noted.and_then(|noted| noted.workout().plan()).cloned();
        let entry = match plan.map(|plan| plan.entries().to_vec()).unwrap_or_default() {
            lines if lines.is_empty() || draws.below(4) == 0 => entry,
            lines => lines[draws.below(lines.len())].clone(),
        };
        let load = HeldLoad::new([20.0, 60.0, -20.0, 5_000.0][draws.below(4)]).unwrap();
        let targets = Targets::new(Some(vec![SetTarget::new(TargetReps::new(5).ok(), Some(load)); 1 + draws.below(3)]), None);
        let act = match (draws.below(14), set) {
            (0, _) => GymAct::StartWorkout(None),
            (1, _) => GymAct::StartWorkout(gym.program().routines().all().first().map(|routine| routine.id().clone())),
            (2..=4, _) => {
                let set = RackSet::typed(movement, 1 + draws.below(3), load, 5).unwrap();
                let set = NewSet::new(set);
                let set = if draws.below(2) == 0 { set.moving_on() } else { set };
                GymAct::InWorkout(id, WorkoutAct::LogSet(set))
            }
            (5, Some((set, opened))) => {
                let left = SetValues::new(load, 1 + i64::try_from(draws.below(9)).unwrap(), "").unwrap();
                GymAct::InWorkout(id, WorkoutAct::CorrectSet(SetFix::new(set, opened, left).unwrap()))
            }
            (6, Some((set, _))) => GymAct::InWorkout(id, WorkoutAct::DeleteSet(set)),
            (5 | 6, None) | (7, _) => GymAct::InWorkout(id, WorkoutAct::KeepPlan),
            (8, _) => GymAct::InWorkout(id, WorkoutAct::Finish),
            (9, _) => GymAct::InWorkout(id, WorkoutAct::Discard),
            (number, _) => {
                let with = draws.movement();
                let edit = match (number, draws.below(3)) {
                    (10, _) => WorkoutEdit::Retarget { seen: entry, targets },
                    (11, _) => WorkoutEdit::Swap { seen: entry, targets, with },
                    (12, 0) => WorkoutEdit::Add(movement),
                    (12, 1) => WorkoutEdit::Remove(movement),
                    (12, _) => WorkoutEdit::Move { movement, to: draws.below(4) },
                    _ => WorkoutEdit::StandAt { movement: Some(movement), is_hidden: draws.below(2) == 0, dialled: None },
                };
                GymAct::InWorkout(id, WorkoutAct::Edit { edit, made: None })
            }
        };

        let now = EpochMillis::new(self.phone.moment().wall());
        let binding = self.gym.picture(now, Reading::Whole).unwrap().into_parts().0.unwrap();
        let plan = WritePlan::new(binding.binding().cloned(), self.phone.moment());
        println!("ACT {act:?}");
        let asked = match &act { GymAct::InWorkout(id, _) => Some(id.clone()), _ => None };
        let outcome = self.gym.act(plan, act).unwrap().outcome();
        println!("END {outcome:?}");
        self.phone.hear(Heard::InFront);
        let after = self.reads(Reading::Whole);
        println!("OPEN {:?}", after.workout());
        println!("LOG {:?}", after.logbook());
        if let Some(asked) = asked {
            println!("RECEIPT {:?}", self.gym.receipt(&asked, now).unwrap().into_parts().0);
        }
    }

    // One thing that a person does to their gym.
''')
sub('''                _ => handsets[place].takes_a_step(&mut draws),
''','''                _ if draws.below(3) > 0 => handsets[place].goes_wild(&mut draws),
                _ => handsets[place].takes_a_step(&mut draws),
''')
sub("for seed in 0..12 {","for seed in 0..40 {")
sub('''    assert!(met.values().all(|count| *count > 0), "{met:?}");
''','''    println!("MET {met:?}");
''')
sub("    assert_eq!(met.len(), 10);\n","")
open(p,'w').write(s)
