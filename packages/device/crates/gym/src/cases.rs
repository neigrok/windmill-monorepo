use std::path::Path;
use std::sync::Arc;

use product_gym::errors::{RecordRef, ValueError};
use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{
    Aliases, Equipment, LoadCount, Loading, Movement, MovementOverride, OwnMovement, Pattern,
    Seeds, Step,
};
use product_gym::plan::Targets;
use product_gym::plan_edit::PlanEditRefusal;
use product_gym::proposal::{RoutineProposal, Verdict, WorkoutProposal};
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Name, Reps};
use product_gym::workout::{LoggedSet, NotedSet};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::ReplicaId;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::record::Record;
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::queue::value::Queue;
use sync_replica::store::key::{Handle, RowSet};
use sync_replica::views::view::{View, ViewKind, ViewPart, ViewSource};

use device_kit::draft::Draft;
use device_kit::zone::ZoneTables;

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{Refused, TargetPlace, Unreadable};
use crate::history::logbook::Logbook;
use crate::history::past::History;
use crate::history::weigh_ins::WeighIns;
use crate::movement_edit::HeldMovements;
use crate::notes::{HeldNotes, Notes};
use crate::proposals::decision::ProposalName;
use crate::records::{GymScope, GymView, HeldGym, PlanLines, StoredRecord};
use crate::rest::RestPreference;
use crate::routine_save::HeldRoutines;
use crate::routines::Routines;
use crate::seeds::SeedList;
use crate::workout::held_workout::HeldWorkout;
use crate::workout::log::{HeldLog, WorkoutLog};

// The cases of one file of the contract, and what they are answered over.
pub struct CaseFile {
    registry: Registry,
    seeds: Seeds,
    cases: Json,
}

impl CaseFile {
    pub fn new(cases: &str) -> CaseFile {
        let registry = include_str!("../../../../api-contract/gym/sync/gym.registry.json");
        let registry = Json::parse(registry.as_bytes()).unwrap();

        CaseFile {
            registry: Registry::load(&registry).unwrap(),
            seeds: SeedList::seeds(),
            cases: Json::parse(cases.as_bytes()).unwrap(),
        }
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn cases(&self) -> Vec<Case<'_>> {
        let cases = self.cases.as_array().unwrap().iter();
        cases
            .map(|case| Case {
                file: self,
                case,
                unsaid_row: None,
            })
            .collect()
    }
}

pub struct Case<'f> {
    file: &'f CaseFile,
    case: &'f Json,
    // A row of the phone's that the contract leaves out of the case.
    unsaid_row: Option<&'static str>,
}

impl<'f> Case<'f> {
    pub fn name(&self) -> &'f str {
        Case::text(self.case, "name").unwrap()
    }

    pub fn with_unsaid_row(self, key: &'static str) -> Case<'f> {
        Case {
            unsaid_row: Some(key),
            ..self
        }
    }

    // The act or the read it is about.
    pub fn verb(&self) -> &'f str {
        let input = self.case.get("input").unwrap();
        Case::text(input, "action").or(Case::text(input, "read")).unwrap()
    }

    pub fn input(&self) -> &'f Json {
        self.case.get("input").unwrap()
    }

    pub fn asked(&self) -> &'f Json {
        self.input().get("input").unwrap()
    }

    pub fn result(&self) -> Option<&'f Json> {
        self.case.get("expect").unwrap().get("result")
    }

    // The record and the field that nobody can read.
    pub fn unreadable(&self) -> Option<(&'f str, &'f str)> {
        let error = self.case.get("expect").unwrap().get("decodeError")?;
        let field = Case::text(error, "field").unwrap();
        Some((
            Case::text(error, "type").unwrap(),
            field.split('.').next().unwrap(),
        ))
    }

    // The value that breaks a rule of its own.
    pub fn invalid_path(&self) -> Option<&'f str> {
        let decision = self.case.get("expect").unwrap().get("decision").unwrap();
        let invalid = decision.get("refuse")?.get("invalid")?;
        Case::text(invalid, "path")
    }

    pub fn text<'j>(json: &'j Json, name: &str) -> Option<&'j str> {
        json.get(name).and_then(Json::as_str)
    }

    pub fn load_count(json: &Json) -> i64 {
        json.get("loadCount").map_or(2, |count| {
            count.as_number().unwrap().safe_integer().unwrap()
        })
    }

    pub fn equipment(json: &Json) -> Option<Equipment> {
        let named = Case::text(json, "equipment").unwrap();
        Equipment::all().into_iter().find(|equipment| equipment.name() == named)
    }

    pub fn pattern(json: &Json) -> Option<Pattern> {
        let named = Case::text(json, "pattern").unwrap();
        Pattern::all().into_iter().find(|pattern| pattern.name() == named)
    }

    // A movement as a form shows it.
    pub fn movement(form: &Json) -> Movement {
        let id = MovementId::new(Case::text(form, "id").unwrap()).unwrap();
        let fields = form.get("fields").unwrap();
        let own = OwnMovement::new(
            id.clone(),
            Name::new(Case::text(fields, "name").unwrap()),
            Case::pattern(fields).unwrap(),
            Case::equipment(fields).unwrap(),
            Step::new(fields.get("stepKg").unwrap().as_number().unwrap().get()).unwrap(),
            Aliases::default(),
        );
        let count = LoadCount::new(Case::load_count(form)).unwrap();
        let said = MovementOverride::new(id, None, None, Some(count), Aliases::default());

        Movement::own(&own, Some(&said))
    }

    pub fn routine(form: &Json) -> Routine {
        let id = RoutineId::new(Case::text(form, "id").unwrap()).unwrap();
        let fields = form.get("fields").unwrap();
        let lines = PlanLines::read(fields.get("entries").unwrap()).unwrap();
        let position = fields.get("position").unwrap().as_number().unwrap().safe_count().unwrap();

        Routine::new(id, Name::new(Case::text(fields, "name").unwrap()), lines)
            .with_position(position as u32)
    }

    fn record(row: &Json, declared: &Arc<TypeDecl>) -> Record {
        Record::decode(declared, &Case::parts(row, declared).object()).unwrap()
    }

    // What a row holds of its record. A set's number among its fields, where a few of the cases wrote it, is the serial it is.
    fn parts(row: &Json, declared: &TypeDecl) -> ObjectBuilder {
        let fields = row.get("f").unwrap().as_object().unwrap().members().iter();
        let fields = fields.filter(|(name, _)| &**name != "setNumber");
        let fields = fields.fold(ObjectBuilder::new(), |fields, (name, value)| {
            fields.json(name, value.clone())
        });
        let number = row.get("f").unwrap().get("setNumber").and_then(Json::as_array);
        let number = number
            .map(|stamped| ObjectBuilder::new().json("setNumber", stamped[0].clone()).object());

        let serials = row.get("v").cloned().or(number);
        let parts = [
            ("f", (!fields.is_empty()).then(|| fields.object())),
            ("x", row.get("x").cloned()),
            ("v", serials),
            ("life", row.get("life").cloned()),
            // A few of the cases wrote the birth of a record that its key alone makes.
            (
                "born",
                row.get("born").filter(|_| declared.identity().is_born()).cloned(),
            ),
        ];
        let parts = parts.into_iter().filter_map(|(part, value)| Some((part, value?)));
        parts.fold(ObjectBuilder::new(), |record, (part, value)| {
            record.json(part, value)
        })
    }

    // A record as a form shows it, read as the store's own are.
    pub fn form<T>(
        &self,
        type_name: &'static str,
        form: &Json,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> T {
        let stamp = Json::String("1000:0:r_aaaaaaaaaaaa".into());
        let stamped = |value: &Json| Json::Array([value.clone(), stamp.clone()].into());
        let fields = form.get("fields").unwrap().as_object().unwrap().members().iter();
        let fields = fields.fold(ObjectBuilder::new(), |fields, (name, value)| {
            fields.json(name, stamped(value))
        });
        let row = ObjectBuilder::new()
            .json("f", fields.object())
            .json("life", stamped(&Json::String("alive".into())))
            .json("born", stamp.clone());

        let declared = self.file.registry.type_decl(type_name).unwrap();
        let record = Case::record(&row.object(), declared);
        let stored = StoredRecord::new(type_name, &record);
        read(Case::text(form, "id").unwrap(), &stored).unwrap()
    }

    pub fn expected(&self) -> &'f Json {
        self.case.get("expect").unwrap()
    }

    pub fn routine_proposals(&self) -> Vec<RoutineProposal> {
        let read = StoredRecord::routine_proposal;
        self.records("stored", GymScope::ROUTINE_PROPOSAL, read).unwrap()
    }

    pub fn workout_proposals(&self) -> Vec<WorkoutProposal> {
        let read = StoredRecord::workout_proposal;
        self.records("stored", GymScope::WORKOUT_PROPOSAL, read).unwrap()
    }

    pub fn held_notes(&self) -> HeldNotes {
        let notes = |view: &str| {
            Notes::new(
                self.records(view, GymScope::NOTE, StoredRecord::note).unwrap(),
                true,
            )
        };
        HeldNotes::new(notes("drawn"), notes("stored"))
    }

    pub fn registry(&self) -> &'f Registry {
        self.file.registry()
    }

    // What the phone keeps of its own under a key.
    pub fn device_row(&self, key: &str) -> Option<&'f Json> {
        self.case.get("input").unwrap().get("records").unwrap().get("device")?.get(key)
    }

    // A case that names nothing stored stores what it draws.
    pub fn shown(&self, view: &str) -> GymView {
        let records = self.case.get("input").unwrap().get("records").unwrap();
        let rows = records.get(view).or(records.get("drawn")).unwrap().as_array().unwrap();
        let rows = rows.iter().map(|row| {
            let declared = self.file.registry.type_decl(Case::text(row, "t").unwrap()).unwrap();
            let named = ["t", "id", "seq", "rc", "ru"].into_iter();
            let named = named.filter_map(|member| Some((member, row.get(member)?.clone())));
            named
                .fold(Case::parts(row, declared), |row, (member, value)| {
                    row.json(member, value)
                })
                .object()
        });

        Case::view(&self.file.registry, &rows.collect::<Vec<Json>>())
    }

    // The gym of an account that holds these rows, and nothing on the phone waits to be sent. A row says when it was written, or it was long ago.
    pub fn view(registry: &Registry, rows: &[Json]) -> GymView {
        let scope = GymScope::new().unwrap().scope().clone();
        let replica = ReplicaId::new(&format!("rp_{}", "0".repeat(32))).unwrap();
        let row_set = RowSet::new(Handle::new(&replica), scope.clone(), 1);

        let rows = rows.iter().map(|row| {
            let members = row.as_object().unwrap().members().iter();
            let dated = members.fold(ObjectBuilder::new(), |dated, (name, value)| {
                dated.json(name, value.clone())
            });
            let undated = ["rc", "ru"].into_iter().filter(|member| row.get(member).is_none());
            let dated = undated.fold(dated, |dated, member| dated.count(member, 1000));
            ConfirmedRow::new(row_set.clone(), registry, &dated.object()).unwrap()
        });
        let source = ViewSource::new(scope, ViewPart::Whole, rows.collect());
        let queue = Queue::new(Vec::new());
        GymView::new(Arc::new(View::new(
            registry,
            ViewKind::Drawn,
            &source,
            &queue,
        )))
    }

    // What the account holds of one type. A case that names nothing stored stores what it draws, and a record that is dead is in neither.
    pub fn records<T>(
        &self,
        view: &str,
        type_name: &'static str,
        read: fn(&str, &StoredRecord<'_>) -> Result<T, Unreadable>,
    ) -> Result<Vec<T>, Unreadable> {
        let records = self.case.get("input").unwrap().get("records").unwrap();
        let rows = records.get(view).or(records.get("drawn")).unwrap().as_array().unwrap();
        let rows = rows.iter().filter(|row| {
            let life = row.get("life").and_then(Json::as_array);
            let is_dead = life.is_some_and(|life| life[0].as_str() == Some("dead"));
            Case::text(row, "t") == Some(type_name) && !is_dead
        });

        rows.map(|row| {
            let declared = self.file.registry.type_decl(type_name).unwrap();
            let record = Case::record(row, declared);
            read(
                Case::text(row, "id").unwrap(),
                &StoredRecord::new(type_name, &record),
            )
        })
        .collect()
    }

    pub fn catalogue(&self, view: &str) -> Result<Catalogue, Unreadable> {
        let own = self.records(view, GymScope::OWN_MOVEMENT, StoredRecord::own_movement)?;
        let overrides = self.records(
            view,
            GymScope::MOVEMENT_OVERRIDE,
            StoredRecord::movement_override,
        )?;

        let former_names = FormerNames::new(None);
        Ok(Catalogue::new(
            &self.file.seeds,
            own,
            overrides,
            &former_names,
        ))
    }

    pub fn routines(&self, view: &str) -> Routines {
        let routines = self.records(view, GymScope::ROUTINE, StoredRecord::routine);
        Routines::new(routines.unwrap())
    }

    pub fn now(&self) -> EpochMillis {
        let now = self.case.get("input").unwrap().get("now").unwrap();
        EpochMillis::new(now.as_number().unwrap().safe_count().unwrap())
    }

    pub fn log(&self, view: &str) -> WorkoutLog {
        let workouts = self.records(view, GymScope::WORKOUT, StoredRecord::workout);
        let sets = self.records(view, GymScope::SET, StoredRecord::noted_set);
        WorkoutLog::new(workouts.unwrap(), sets.unwrap())
    }

    pub fn held_log(&self) -> HeldLog {
        HeldLog::new(self.log("drawn"), Some(self.log("stored")), self.now())
    }

    // A workout as an act reads it, which is all that the whole log holds of it.
    pub fn held_workout(&self, id: &WorkoutId) -> Option<HeldWorkout> {
        let gym = HeldGym::new(self.shown("drawn"), Some(self.shown("stored")));
        let held = HeldWorkout::shown(&gym, id, self.now()).unwrap();

        let log = HeldLog::shown(&gym, self.now()).unwrap();
        assert_eq!(held, log.workout(id), "{}", self.name());
        held
    }

    // The workout a person is in, by the unfinished ones alone and by the whole log.
    pub fn open_workout(&self) -> Option<HeldWorkout> {
        let gym = HeldGym::new(self.shown("drawn"), Some(self.shown("stored")));
        let open = HeldWorkout::open(&gym, self.now()).unwrap();

        let log = HeldLog::shown(&gym, self.now()).unwrap();
        assert_eq!(open, log.open(), "{}", self.name());
        open
    }

    pub fn weigh_ins(&self) -> WeighIns {
        let kept = self.records("drawn", GymScope::WEIGH_IN, StoredRecord::weigh_in);
        WeighIns::new(kept.unwrap().into_iter().flatten().collect())
    }

    // The log as its screens read it at a moment. Every case with one is at UTC.
    pub fn history(&self, now: EpochMillis) -> History {
        let workouts = self.held_log().workouts();
        let logbook = Logbook::new(workouts.into(), self.weigh_ins(), now, true);

        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        let zone = tables.zone("Etc/UTC").unwrap();
        History::new(&logbook, &self.catalogue("drawn").unwrap(), zone).unwrap()
    }

    pub fn rest(&self) -> RestPreference {
        let kept = self.records("drawn", GymScope::PREFERENCES, StoredRecord::rest);
        kept.unwrap().first().copied().unwrap_or_default()
    }

    // A set as a form or a result shows it.
    pub fn set(form: &Json) -> Result<NotedSet, ValueError> {
        let fields = form.get("fields").unwrap();
        let number = |name: &str| fields.get(name).unwrap().as_number().unwrap();
        let set = LoggedSet::new(
            SetId::new(Case::text(form, "id").unwrap()).unwrap(),
            WorkoutId::new(Case::text(fields, "sessionId").unwrap()).unwrap(),
            MovementId::new(Case::text(fields, "exerciseId").unwrap()).unwrap(),
            HeldLoad::new(number("weightKg").get())?,
            Reps::new(number("reps").safe_integer().unwrap())?,
            EpochMillis::entered(number("completedAt").safe_integer().unwrap())?,
        );

        NotedSet::entered(set, Case::text(fields, "note").unwrap())
    }

    // The line of a plan that a read is asked over, or an open one where it names none.
    pub fn targets(asked: &Json) -> Targets {
        let Some(line) = asked.get("planEntry") else {
            return Targets::default();
        };

        let lines = PlanLines::read(&Json::Array(Box::new([line.clone()]))).unwrap();
        lines[0].targets().clone()
    }

    pub fn held_movements(&self) -> HeldMovements {
        let drawn = self.catalogue("drawn").unwrap();
        let stored = self.catalogue("stored").unwrap();
        HeldMovements::new(drawn, stored, FormerNames::new(None))
    }

    pub fn held_routines(&self) -> HeldRoutines {
        HeldRoutines::new(self.routines("drawn"), self.routines("stored"))
    }

    // Holds what an act came to against what the case expects of it: the refusal in the contract's form, or the gesture.
    pub fn assert_decided(&self, decided: Result<Option<Draft>, Json>) {
        let decision = self.case.get("expect").unwrap().get("decision").unwrap();
        let refusal = decision.get("refuse").cloned();
        assert_eq!(decided.as_ref().err(), refusal.as_ref(), "{}", self.name());

        let Ok(draft) = decided else {
            return;
        };
        let gym = GymScope::new().unwrap();
        let registry = &self.file.registry;
        let draft = draft.map(|draft| match self.unsaid_row {
            Some(key) => draft.with_device_row(key, None),
            None => draft,
        });
        let gesture = draft.map(|draft| draft.gesture(registry, gym.scope()).unwrap());
        let expected = decision.get("write").and_then(|write| write.get("gesture"));
        let expected = expected.map(|gesture| self.gesture(gesture));
        assert_eq!(gesture, expected, "{}", self.name());
    }

    pub fn is_first_pull_complete(&self) -> bool {
        let pulled = self.case.get("input").unwrap().get("firstPullComplete");
        pulled.is_none_or(|pulled| *pulled == Json::Bool(true))
    }

    // The id that the act of the case makes.
    pub fn fresh_id(&self) -> Option<&'f str> {
        self.case.get("input").unwrap().get("ids")?.as_array()?.first()?.as_str()
    }

    // What the act of the case sends, where it writes at all.
    pub fn sent(&self) -> Option<Gesture<SaidChange>> {
        let decision = self.case.get("expect").unwrap().get("decision").unwrap();
        let written = decision.get("write")?.get("gesture")?;

        Some(self.gesture(written))
    }

    // Whether the contract holds a deletion back for an Undo is left out: no screen of this phone has one, so its deletions stand at once.
    fn gesture(&self, written: &Json) -> Gesture<SaidChange> {
        let rows = written.get("local").unwrap().as_array().unwrap().iter();
        let rows = rows.fold(ObjectBuilder::new(), |rows, row| {
            rows.json(
                Case::text(row, "key").unwrap(),
                row.get("value").unwrap().clone(),
            )
        });
        let rows = match self.unsaid_row {
            Some(key) => rows.json(key, Json::Null),
            None => rows,
        };
        let opts = ObjectBuilder::new()
            .json("atomic", written.get("atomic").unwrap().clone())
            .json("guard", written.get("guards").unwrap().clone())
            .json("retire", written.get("retire").unwrap().clone())
            .json("local", rows.object());
        let opts = match written.get("cmd").filter(|command| **command != Json::Null) {
            Some(command) => opts
                .json("cmd", command.clone())
                .json("predict", written.get("predict").unwrap().clone()),
            None => opts,
        };

        let scope = Json::String("self/gym".into());
        let changes = written.get("changes");
        Gesture::decode(
            &self.file.registry,
            Some(&scope),
            changes,
            Some(&opts.object()),
        )
        .unwrap()
    }

    // A refusal as the contract writes it, of an act over a workout or a set, which it names where the account would.
    pub fn workout_refusal(type_name: &str, id: &str, refused: &Refused) -> Json {
        let subject = format!(r#""subject":{{"t":"{type_name}","id":"{id}"}}"#);
        let coded = |name: &str, code: &str, detail: &str| {
            format!(
                r#"{{"{name}":{{"code":"{code}",{subject},"detail":{detail},"path":"predicted"}}}}"#
            )
        };
        let invalid = |rule: &str, path: &str, reason: &str| {
            format!(r#"{{"invalid":{{"rule":"{rule}","path":"{path}",{reason}}}}}"#)
        };
        let custom = |custom: &str| format!(r#""reason":"custom","custom":"{custom}""#);

        let form = match refused {
            Refused::Gone(_) => format!(r#"{{"gone":{{{subject},"path":"predicted"}}}}"#),
            Refused::Taken(_) => format!(r#"{{"taken":{{{subject},"path":"predicted"}}}}"#),
            Refused::Stale(_) => format!(r#"{{"stale":{{{subject},"path":"predicted"}}}}"#),
            Refused::WorkoutOpen(_) => coded("sessionOpen", "session-open", "null"),
            Refused::WorkoutFinished(_) => coded("sessionFinished", "session-finished", "null"),
            Refused::WorkoutUndated => coded("badInstant", "bad-instant", "null"),
            Refused::UnknownMovement(_) => coded("unknownExercise", "unknown-exercise", "null"),
            Refused::SetNumberSpent => invalid(
                "set.setNumber",
                "setNumber",
                r#""reason":"above","max":2147483647"#,
            ),
            Refused::SetLoadBound => invalid(
                "set.loadBound",
                "weightKg",
                r#""reason":"above","max":2000"#,
            ),
            Refused::SetLoadFloor => {
                invalid("set.loadFloor", "weightKg", r#""reason":"below","min":0"#)
            }
            Refused::PlanAbsent => invalid("session.plan.absent", "plan", &custom("absent")),
            Refused::PlanEdit(refusal) => match refusal {
                PlanEditRefusal::OutOfPlan { edit } => {
                    let path = format!("operations.{edit}");
                    invalid("session.plan.operation", &path, &custom("outOfRange"))
                }
                PlanEditRefusal::Logged(movement) => {
                    let detail = format!(r#"{{"exerciseId":"{}"}}"#, movement.as_str());
                    coded("planLogged", "plan-logged", &detail)
                }
                PlanEditRefusal::UnknownMovement(_) => {
                    coded("unknownExercise", "unknown-exercise", "null")
                }
                PlanEditRefusal::Repeated { edit } => {
                    let path = format!("operations.{edit}.exerciseId");
                    invalid("session.plan.duplicate", &path, &custom("duplicate"))
                }
                PlanEditRefusal::SetCount { line } => {
                    let path = format!("plan.entries.{line}.sets");
                    invalid(
                        "routine.entries.sets",
                        &path,
                        r#""reason":"tooMany","max":20"#,
                    )
                }
                PlanEditRefusal::LoadBound { line, set } => {
                    let path = format!("plan.entries.{line}.sets.{set}.weightKg");
                    invalid("routine.loadBound", &path, r#""reason":"above","max":2000"#)
                }
                PlanEditRefusal::LineCount => {
                    let reason = r#""reason":"tooMany","max":50"#;
                    invalid("session.plan.entries", "plan.entries", reason)
                }
            },
            Refused::Name(_)
            | Refused::LineCount
            | Refused::SetCount { .. }
            | Refused::LoadBound(_)
            | Refused::LoadFloor(_)
            | Refused::OtherRoutines
            | Refused::SetReps
            | Refused::SetNote
            | Refused::OtherSet(_)
            | Refused::BodyWeight
            | Refused::WeighInAhead
            | Refused::NotInWorkout(_)
            | Refused::NoteTitle
            | Refused::NoteBody
            | Refused::NotesFull
            | Refused::ProposalSettled(_)
            | Refused::ProposalOutdated(_) => panic!("no case refuses {refused:?}"),
        };
        Json::parse(form.as_bytes()).unwrap()
    }

    // A refusal as the contract writes it, of what a person said to a proposal.
    pub fn proposal_refusal(proposal: &ProposalName, refused: &Refused) -> Json {
        let subject = |type_name: &str, id: &str| {
            format!(r#""subject":{{"t":"{type_name}","id":"{id}"}},"path":"predicted""#)
        };
        let own = subject(proposal.type_name(), proposal.text());
        let load = |rule: &str, place: &TargetPlace, bound: &str| {
            let TargetPlace { line, set } = place;
            format!(
                r#"{{"invalid":{{"rule":"routine.{rule}","path":"changes.{line}.after.sets.{set}.weightKg",{bound}}}}}"#
            )
        };

        let form = match refused {
            Refused::Gone(RecordRef::Routine(id)) => {
                format!(r#"{{"gone":{{{}}}}}"#, subject("routine", id.as_str()))
            }
            Refused::Gone(RecordRef::Workout(id)) => {
                format!(r#"{{"gone":{{{}}}}}"#, subject("session", id.as_str()))
            }
            Refused::ProposalSettled(said) => {
                let state = match said {
                    Verdict::Apply => "applied",
                    Verdict::Dismiss => "dismissed",
                };
                format!(
                    r#"{{"proposalSettled":{{"code":"proposal-settled","detail":{{"state":"{state}"}},{own}}}}}"#
                )
            }
            Refused::ProposalOutdated(reason) => format!(
                r#"{{"proposalSuperseded":{{"code":"proposal-superseded","detail":{{"reason":"{}"}},{own}}}}}"#,
                reason.name()
            ),
            Refused::LoadBound(place) => load("loadBound", place, r#""reason":"above","max":2000"#),
            Refused::LoadFloor(place) => load("loadFloor", place, r#""reason":"below","min":0"#),
            Refused::Name(_)
            | Refused::LineCount
            | Refused::SetCount { .. }
            | Refused::OtherRoutines
            | Refused::WorkoutOpen(_)
            | Refused::WorkoutFinished(_)
            | Refused::WorkoutUndated
            | Refused::UnknownMovement(_)
            | Refused::SetReps
            | Refused::SetNote
            | Refused::SetLoadBound
            | Refused::SetLoadFloor
            | Refused::SetNumberSpent
            | Refused::OtherSet(_)
            | Refused::BodyWeight
            | Refused::WeighInAhead
            | Refused::PlanAbsent
            | Refused::PlanEdit(_)
            | Refused::NotInWorkout(_)
            | Refused::NoteTitle
            | Refused::NoteBody
            | Refused::NotesFull
            | Refused::Gone(_)
            | Refused::Taken(_)
            | Refused::Stale(_) => panic!("no case refuses {refused:?}"),
        };
        Json::parse(form.as_bytes()).unwrap()
    }

    // A refusal as the contract writes it, of an act over a routine or a movement.
    pub fn refusal(type_name: &str, refused: &Refused) -> Json {
        let load = |rule: &str, place: &TargetPlace, bound: &str| {
            let TargetPlace { line, set } = place;
            format!(
                r#"{{"invalid":{{"rule":"routine.{rule}","path":"entries.{line}.sets.{set}.weightKg",{bound}}}}}"#
            )
        };
        let subject = |kind: &str, record: &RecordRef| {
            let (type_name, id) = match record {
                RecordRef::Routine(id) => ("routine", id.as_str()),
                RecordRef::Movement(id) => ("exercise", id.as_str()),
                RecordRef::Note(_)
                | RecordRef::Workout(_)
                | RecordRef::RoutineProposal(_)
                | RecordRef::WorkoutProposal(_)
                | RecordRef::Set(_)
                | RecordRef::LogShare(_) => panic!("no act here is over {record}"),
            };
            format!(
                r#"{{"{kind}":{{"subject":{{"t":"{type_name}","id":"{id}"}},"path":"predicted"}}}}"#
            )
        };

        let form = match refused {
            Refused::Name(ValueError::TextLength { length: 0, .. }) => format!(
                r#"{{"invalid":{{"rule":"{type_name}.name","path":"name","reason":"blank"}}}}"#
            ),
            Refused::LoadBound(place) => {
                load("loadBound", place, r#""reason":"above","max":2000"#)
            }
            Refused::LoadFloor(place) => load("loadFloor", place, r#""reason":"below","min":0"#),
            Refused::OtherRoutines => r#"{"invalid":{"rule":"routine.order","path":"order","reason":"custom","custom":"notPermutation"}}"#.to_owned(),
            Refused::Gone(of) => subject("gone", of),
            Refused::Taken(of) => subject("taken", of),
            Refused::Stale(of) => subject("stale", of),
            Refused::Name(_)
            | Refused::LineCount
            | Refused::SetCount { .. }
            | Refused::WorkoutOpen(_)
            | Refused::WorkoutFinished(_)
            | Refused::WorkoutUndated
            | Refused::UnknownMovement(_)
            | Refused::SetReps
            | Refused::SetNote
            | Refused::SetLoadBound
            | Refused::SetLoadFloor
            | Refused::SetNumberSpent
            | Refused::OtherSet(_)
            | Refused::BodyWeight
            | Refused::WeighInAhead
            | Refused::PlanAbsent
            | Refused::PlanEdit(_)
            | Refused::NotInWorkout(_)
            | Refused::NoteTitle
            | Refused::NoteBody
            | Refused::NotesFull
            | Refused::ProposalSettled(_)
            | Refused::ProposalOutdated(_) => panic!("no case refuses {refused:?}"),
        };
        Json::parse(form.as_bytes()).unwrap()
    }

    pub fn loading(json: &Json) -> Result<Loading, ValueError> {
        Loading::new(Case::equipment(json).unwrap(), Case::load_count(json))
    }
}
