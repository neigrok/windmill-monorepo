use product_gym::body::{BodyWeight, Units};
use product_gym::coach::{MessageState, Role};
use product_gym::ids::{
    MovementId, RoutineId, RoutineProposalId, SetId, ThreadId, WorkoutId, WorkoutProposalId,
};
use product_gym::movement::{Aliases, Equipment, LoadCount, Pattern, Step};
use product_gym::plan::{Plan, PlanEntry, SetTarget, Targets};
use product_gym::proposal::{Diff, DiffLine, Door, LineChange, RoutineIntent};
use product_gym::routine::{Routine, RoutineCreation};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Name, Reps, RestSeconds, Revision, SetNumber, TargetReps};
use product_gym::workout::{ClosedBy, NotedSet};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

// A JSON value of a register, an argument or a document, read as one of the domain's; none where it is no such value.
#[derive(Clone, Copy, Debug)]
pub struct WireValue<'j>(&'j Json);

impl<'j> WireValue<'j> {
    pub fn new(json: &'j Json) -> Self {
        Self(json)
    }

    pub fn member(self, name: &str) -> Option<Self> {
        self.0.get(name).map(Self)
    }

    pub fn items(self) -> Option<impl Iterator<Item = Self>> {
        Some(self.0.as_array()?.iter().map(Self))
    }

    pub fn text(self) -> Option<&'j str> {
        self.0.as_str()
    }

    pub fn flag(self) -> Option<bool> {
        self.0.as_bool()
    }

    pub fn integer(self) -> Option<i64> {
        self.0.as_number()?.safe_integer()
    }

    pub fn count(self) -> Option<u32> {
        u32::try_from(self.integer()?).ok()
    }

    pub fn instant(self) -> Option<EpochMillis> {
        self.0.as_number()?.safe_count().map(EpochMillis::new)
    }

    pub fn load(self) -> Option<HeldLoad> {
        HeldLoad::new(self.0.as_number()?.get()).ok()
    }

    pub fn body_weight(self) -> Option<BodyWeight> {
        BodyWeight::new(self.0.as_number()?.get()).ok()
    }

    pub fn step(self) -> Option<Step> {
        Step::new(self.0.as_number()?.get()).ok()
    }

    pub fn reps(self) -> Option<Reps> {
        Reps::new(self.integer()?).ok()
    }

    pub fn target_reps(self) -> Option<TargetReps> {
        TargetReps::new(self.integer()?).ok()
    }

    pub fn rest(self) -> Option<RestSeconds> {
        RestSeconds::new(self.integer()?).ok()
    }

    pub fn revision(self) -> Option<Revision> {
        Revision::new(self.integer()?).ok()
    }

    pub fn set_number(self) -> Option<SetNumber> {
        SetNumber::new(self.integer()?).ok()
    }

    pub fn load_count(self) -> Option<LoadCount> {
        LoadCount::new(self.integer()?).ok()
    }

    pub fn name(self) -> Option<Name> {
        self.text().map(Name::new)
    }

    pub fn aliases(self) -> Option<Aliases> {
        let names = self.items()?.map(Self::name);
        names.collect::<Option<Vec<_>>>().map(Aliases::new)
    }

    pub fn workout_id(self) -> Option<WorkoutId> {
        WorkoutId::new(self.text()?).ok()
    }

    pub fn set_id(self) -> Option<SetId> {
        SetId::new(self.text()?).ok()
    }

    pub fn routine_id(self) -> Option<RoutineId> {
        RoutineId::new(self.text()?).ok()
    }

    pub fn movement_id(self) -> Option<MovementId> {
        MovementId::new(self.text()?).ok()
    }

    pub fn routine_proposal_id(self) -> Option<RoutineProposalId> {
        RoutineProposalId::new(self.text()?).ok()
    }

    pub fn workout_proposal_id(self) -> Option<WorkoutProposalId> {
        WorkoutProposalId::new(self.text()?).ok()
    }

    pub fn thread_id(self) -> Option<ThreadId> {
        ThreadId::new(self.text()?).ok()
    }

    pub fn pattern(self) -> Option<Pattern> {
        let held = self.text()?;
        Pattern::all().into_iter().find(|known| known.name() == held)
    }

    pub fn equipment(self) -> Option<Equipment> {
        let held = self.text()?;
        Equipment::all().into_iter().find(|known| known.name() == held)
    }

    pub fn door(self) -> Option<Door> {
        let held = self.text()?;
        Door::all().into_iter().find(|known| known.name() == held)
    }

    pub fn closed_by(self) -> Option<ClosedBy> {
        let held = self.text()?;
        ClosedBy::all().into_iter().find(|known| known.name() == held)
    }

    pub fn units(self) -> Option<Units> {
        let held = self.text()?;
        Units::all().into_iter().find(|known| known.name() == held)
    }

    pub fn routine_intent(self) -> Option<RoutineIntent> {
        let held = self.text()?;
        RoutineIntent::all().into_iter().find(|known| known.name() == held)
    }

    pub fn role(self) -> Option<Role> {
        let held = self.text()?;
        Role::all().into_iter().find(|known| known.name() == held)
    }

    pub fn message_state(self) -> Option<MessageState> {
        let held = self.text()?;
        MessageState::all().into_iter().find(|known| known.name() == held)
    }

    pub fn plan(self) -> Option<Plan> {
        let routine_name = self.member("routine")?.text()?;
        let entries = self.member("entries")?.entries()?;
        Some(Plan::new(routine_name.to_owned(), entries))
    }

    pub fn entries(self) -> Option<Vec<PlanEntry>> {
        self.items()?.map(Self::entry).collect()
    }

    pub fn entry(self) -> Option<PlanEntry> {
        let movement = self.member("exerciseId")?.movement_id()?;
        Some(PlanEntry::new(movement, self.targets()?))
    }

    pub fn targets(self) -> Option<Targets> {
        let sets = match self.member("sets") {
            Some(sets) => Some(sets.items()?.map(Self::set_target).collect::<Option<Vec<_>>>()?),
            None => None,
        };
        let rest = match self.member("restSeconds") {
            Some(rest) => Some(rest.rest()?),
            None => None,
        };
        Some(Targets::new(sets, rest))
    }

    pub fn set_target(self) -> Option<SetTarget> {
        let reps = match self.member("reps") {
            Some(reps) => Some(reps.target_reps()?),
            None => None,
        };
        let load = match self.member("weightKg") {
            Some(load) => Some(load.load()?),
            None => None,
        };
        Some(SetTarget::new(reps, load))
    }

    pub fn diff(self) -> Option<Diff> {
        let lines = self.items()?.map(Self::diff_line);
        lines.collect::<Option<Vec<_>>>().map(Diff::held)
    }

    pub fn diff_line(self) -> Option<DiffLine> {
        let kind = self.member("kind")?.text()?;
        let change = LineChange::all().into_iter().find(|known| known.name() == kind)?;
        let movement = self.member("exerciseId")?.movement_id()?;

        let before = match self.member("before") {
            Some(before) => Some(before.targets()?),
            None => None,
        };
        let after = match self.member("after") {
            Some(after) => Some(after.targets()?),
            None => None,
        };
        Some(DiffLine::new(change, movement, before, after))
    }

    // The routine as Coach made it, which the snapshot kept of it holds.
    pub fn routine_creation(self) -> Option<RoutineCreation> {
        let routine = Routine::new(
            self.member("id")?.routine_id()?,
            self.member("name")?.name()?,
            self.member("entries")?.entries()?,
        );
        let routine = routine.with_position(self.member("position")?.count()?);
        Some(RoutineCreation::new(&routine))
    }
}

// The domain's values as the registers hold them: the members the registry declares and no other.
pub struct WireJson;

impl WireJson {
    pub fn instant(at: EpochMillis) -> Json {
        Json::Number(Number::count(at.millis()))
    }

    pub fn count(count: u32) -> Json {
        Json::Number(Number::count(u64::from(count)))
    }

    pub fn text(text: &str) -> Json {
        Json::String(text.into())
    }

    pub fn optional_text(text: Option<&str>) -> Json {
        text.map_or(Json::Null, Self::text)
    }

    pub fn load(load: HeldLoad) -> Json {
        let Ok(number) = Number::new(load.kg()) else {
            unreachable!("a held load is a finite number");
        };
        Json::Number(number)
    }

    pub fn step(step: Step) -> Json {
        let Ok(number) = Number::new(step.kg()) else {
            unreachable!("a step is a finite number");
        };
        Json::Number(number)
    }

    pub fn aliases(aliases: &Aliases) -> Json {
        let names = aliases.names().iter();
        Json::Array(names.map(|name| Self::text(name.as_str())).collect())
    }

    pub fn plan(plan: &Plan) -> Json {
        ObjectBuilder::new()
            .str("routine", plan.routine_name())
            .json("entries", Self::entries(plan.entries()))
            .object()
    }

    pub fn entries(entries: &[PlanEntry]) -> Json {
        Json::Array(entries.iter().map(|entry| Self::entry(entry).object()).collect())
    }

    pub fn routine_creation(creation: &RoutineCreation) -> Json {
        let placed_entries = creation.entries().iter().zip(1..);
        let lines = placed_entries
            .map(|(entry, position)| Self::entry(entry).count("position", position).object());

        ObjectBuilder::new()
            .str("id", creation.routine().as_str())
            .str("name", creation.name().as_str())
            .json("position", Self::count(creation.position()))
            .json("entries", Json::Array(lines.collect()))
            .json("revision", Self::count(RoutineCreation::REVISION.count()))
            .object()
    }

    // A line's members, to which a snapshot adds the place it stood at.
    pub fn entry(entry: &PlanEntry) -> ObjectBuilder {
        let line = ObjectBuilder::new().str("exerciseId", entry.movement().as_str());
        Self::targets(line, entry.targets())
    }

    // What is asked of a movement, among the members of the line or of the side of a diff that asks it.
    pub fn targets(asking: ObjectBuilder, targets: &Targets) -> ObjectBuilder {
        let asking = match targets.rest() {
            Some(rest) => asking.json("restSeconds", Self::count(rest.count())),
            None => asking,
        };
        match targets.sets() {
            Some(sets) => {
                let targets = sets.iter().map(Self::set_target);
                asking.json("sets", Json::Array(targets.collect()))
            }
            None => asking,
        }
    }

    pub fn diff(diff: &Diff) -> Json {
        Json::Array(diff.lines().iter().map(Self::diff_line).collect())
    }

    pub fn diff_line(line: &DiffLine) -> Json {
        let members = ObjectBuilder::new()
            .str("kind", line.change().name())
            .str("exerciseId", line.movement().as_str());
        let members = match line.before() {
            Some(before) => {
                let before = Self::targets(ObjectBuilder::new(), before);
                members.json("before", before.object())
            }
            None => members,
        };
        let members = match line.after() {
            Some(after) => {
                let after = Self::targets(ObjectBuilder::new(), after);
                members.json("after", after.object())
            }
            None => members,
        };
        members.object()
    }

    // A set as a phone or an agent performed it, before the server numbered it.
    pub fn performed_set(noted: &NotedSet) -> Json {
        let set = noted.set();
        ObjectBuilder::new()
            .str("id", set.id().as_str())
            .str("exerciseId", set.movement().as_str())
            .json("weightKg", Self::load(set.load()))
            .json("reps", Self::count(set.reps().count()))
            .str("note", noted.note())
            .json("completedAt", Self::instant(set.completed_at()))
            .object()
    }

    pub fn set_target(target: &SetTarget) -> Json {
        let members = ObjectBuilder::new();
        let members = match target.reps() {
            Some(reps) => members.json("reps", Self::count(reps.count())),
            None => members,
        };
        let members = match target.load() {
            Some(load) => members.json("weightKg", Self::load(load)),
            None => members,
        };
        members.object()
    }
}
