use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::{
    Aliases, Equipment, LoadCount, MovementOverride, OwnMovement, Pattern, Step,
};
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::routine::Routine;
use product_gym::values::{HeldLoad, Name, RestSeconds, TargetReps};
use sync_core::id::ScopeRef;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_core::record::Record;
use sync_replica::errors::FrameFault;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::function::LentStore;

use crate::errors::{ReadError, Unreadable};

// The gym's one scope, and the names its records stand under.
pub struct GymScope {
    scope: ScopeRef,
}

impl GymScope {
    pub const ROUTINE: &'static str = "routine";
    pub const OWN_MOVEMENT: &'static str = "exercise";
    pub const MOVEMENT_OVERRIDE: &'static str = "exerciseName";
    // The phone's own row of the names movements went by.
    pub const FORMER_NAMES: &'static str = "rack:catalogue";

    pub fn new() -> Result<GymScope, FrameFault> {
        let scope = ScopeRef::new("self/gym");
        let scope = scope.map_err(|_| FrameFault::shape("scope", "the gym's"))?;

        Ok(GymScope { scope })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // Every record of one type that the view shows, each read by its id.
    pub fn read_all<T>(
        &self,
        store: &mut LentStore<'_, '_>,
        kind: ViewKind,
        type_name: &'static str,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> Result<Vec<T>, ReadError> {
        let of_type = ScopeType::new(store.registry(), self.scope.clone(), type_name)?;
        let view = store.read(&ViewQuery::new(ScopePart::OneType(of_type), kind))?;

        let mut values = Vec::new();
        for shown in view.records().iter().filter(|shown| shown.is_visible()) {
            let (Some(id), Some(record)) = (shown.name().id().text(), shown.record()) else {
                return Err(Unreadable::new(type_name, "id").into());
            };
            values.push(read(&id, &StoredRecord::new(type_name, record))?);
        }

        Ok(values)
    }
}

// A record of the gym's as the store holds it, read into the gym's own values.
pub struct StoredRecord<'r> {
    type_name: &'static str,
    record: &'r Record,
}

impl<'r> StoredRecord<'r> {
    pub fn new(type_name: &'static str, record: &'r Record) -> StoredRecord<'r> {
        StoredRecord { type_name, record }
    }

    pub fn routine(id: &str, stored: &StoredRecord<'_>) -> Result<Routine, Unreadable> {
        let id = RoutineId::new(id).map_err(|_| stored.unreadable("id"))?;
        let name = stored.required("name", stored.name("name")?)?;
        let lines = stored.value("entries").and_then(PlanLines::read);
        let lines = stored.required("entries", lines)?;
        let position = match stored.value("position") {
            Some(position) => {
                let position = position.as_number().and_then(Number::safe_count);
                let position = position.and_then(|position| u32::try_from(position).ok());
                stored.required("position", position)?
            }
            None => 0,
        };

        Ok(Routine::new(id, name, lines).with_position(position))
    }

    pub fn own_movement(id: &str, stored: &StoredRecord<'_>) -> Result<OwnMovement, Unreadable> {
        let step = stored.value("stepKg").and_then(Json::as_number);
        let step = step.and_then(|step| Step::new(step.get()).ok());

        Ok(OwnMovement::new(
            MovementId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.required("name", stored.name("name")?)?,
            stored.required("pattern", stored.pattern()?)?,
            stored.required("equipment", stored.equipment()?)?,
            stored.required("stepKg", step)?,
            stored.aliases()?,
        ))
    }

    pub fn movement_override(
        id: &str,
        stored: &StoredRecord<'_>,
    ) -> Result<MovementOverride, Unreadable> {
        let load_count = match stored.value("loadCount") {
            Some(count) => {
                let count = count.as_number().and_then(Number::safe_integer);
                let count = count.and_then(|count| LoadCount::new(count).ok());
                Some(stored.required("loadCount", count)?)
            }
            None => None,
        };

        Ok(MovementOverride::new(
            MovementId::new(id).map_err(|_| stored.unreadable("id"))?,
            stored.name("name")?,
            stored.equipment()?,
            load_count,
            stored.aliases()?,
        ))
    }

    fn name(&self, field: &'static str) -> Result<Option<Name>, Unreadable> {
        Ok(self.word(field)?.map(Name::new))
    }

    fn pattern(&self) -> Result<Option<Pattern>, Unreadable> {
        let Some(word) = self.word("pattern")? else {
            return Ok(None);
        };

        let pattern = Pattern::all().into_iter().find(|pattern| pattern.name() == word);
        self.required("pattern", pattern).map(Some)
    }

    fn equipment(&self) -> Result<Option<Equipment>, Unreadable> {
        let Some(word) = self.word("equipment")? else {
            return Ok(None);
        };

        let equipment = Equipment::all().into_iter().find(|equipment| equipment.name() == word);
        self.required("equipment", equipment).map(Some)
    }

    fn aliases(&self) -> Result<Aliases, Unreadable> {
        match self.value("aliases") {
            Some(aliases) => self.required("aliases", AliasList::read(aliases)),
            None => Ok(Aliases::default()),
        }
    }

    fn word(&self, field: &'static str) -> Result<Option<&'r str>, Unreadable> {
        match self.value(field) {
            Some(value) => self.required(field, value.as_str()).map(Some),
            None => Ok(None),
        }
    }

    fn required<T>(&self, field: &'static str, value: Option<T>) -> Result<T, Unreadable> {
        value.ok_or(self.unreadable(field))
    }

    fn unreadable(&self, field: &'static str) -> Unreadable {
        Unreadable::new(self.type_name, field)
    }

    // None where the field was never written, or was written away.
    fn value(&self, field: &str) -> Option<&'r Json> {
        let declared = self.record.type_decl().field(field)?;
        let register = self.record.lattices().register(declared)?;

        Some(register.value()).filter(|value| **value != Json::Null)
    }
}

// The names a movement went by, as a record and the phone's own row hold them.
pub struct AliasList;

impl AliasList {
    pub fn read(names: &Json) -> Option<Aliases> {
        let names = names.as_array()?.iter().map(|name| name.as_str().map(Name::new));

        Some(Aliases::new(names.collect::<Option<Vec<Name>>>()?))
    }

    pub fn written(aliases: &Aliases) -> Json {
        let names = aliases.names().iter().map(|name| Json::String(name.as_str().into()));

        Json::Array(names.collect())
    }
}

// A load or a step, as a record holds it. The write rounds it to the cents its field is kept in.
pub struct Kilograms;

impl Kilograms {
    pub fn written(kg: f64) -> Json {
        let Ok(kg) = Number::new(kg) else {
            unreachable!("a load and a step are finite by their own types");
        };

        Json::Number(kg)
    }
}

// The lines of a routine, as its record holds them.
pub struct PlanLines;

impl PlanLines {
    pub fn read(lines: &Json) -> Option<Vec<PlanEntry>> {
        lines.as_array()?.iter().map(PlanLines::line).collect()
    }

    pub fn written(lines: &[PlanEntry]) -> Json {
        let lines = lines.iter().map(|line| {
            let mut entry = ObjectBuilder::new().str("exerciseId", line.movement().as_str());

            if let Some(targets) = line.targets().sets() {
                let sets = targets.iter().map(PlanLines::written_set).collect();
                entry = entry.json("sets", Json::Array(sets));
            }
            if let Some(rest) = line.targets().rest() {
                entry = entry.count("restSeconds", u64::from(rest.count()));
            }

            entry.object()
        });

        Json::Array(lines.collect())
    }

    fn line(line: &Json) -> Option<PlanEntry> {
        let movement = MovementId::new(line.get("exerciseId")?.as_str()?).ok()?;
        let sets = match line.get("sets") {
            Some(sets) => {
                let sets = sets.as_array()?.iter().map(PlanLines::set);
                Some(sets.collect::<Option<Vec<SetTarget>>>()?)
            }
            None => None,
        };
        let rest = match line.get("restSeconds") {
            Some(rest) => Some(RestSeconds::new(rest.as_number()?.safe_integer()?).ok()?),
            None => None,
        };

        Some(PlanEntry::new(movement, Targets::new(sets, rest)))
    }

    fn set(set: &Json) -> Option<SetTarget> {
        let members = set.as_object()?;
        let reps = match members.get("reps") {
            Some(reps) => Some(TargetReps::new(reps.as_number()?.safe_integer()?).ok()?),
            None => None,
        };
        let load = match members.get("weightKg") {
            Some(load) => Some(HeldLoad::new(load.as_number()?.get()).ok()?),
            None => None,
        };

        Some(SetTarget::new(reps, load))
    }

    fn written_set(target: &SetTarget) -> Json {
        let mut set = ObjectBuilder::new();
        if let Some(reps) = target.reps() {
            set = set.count("reps", u64::from(reps.count()));
        }
        if let Some(load) = target.load() {
            set = set.json("weightKg", Kilograms::written(load.kg()));
        }

        set.object()
    }
}
