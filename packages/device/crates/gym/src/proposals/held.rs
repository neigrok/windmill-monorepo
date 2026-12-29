use std::collections::{BTreeMap, BTreeSet};

use device_kit::draft::Draft;
use product_gym::errors::RecordRef;
use product_gym::ids::RoutineId;
use product_gym::intent::Named;
use product_gym::movement::Seeds;
use product_gym::proposal::{Outdated, Proposal, RoutineProposal, WorkoutProposal};
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::record::{Born, Register};
use sync_core::row::Row;
use sync_core::stamp::Stamp;
use sync_replica::model::references::RecordName;
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::records::RecordsQuery;
use sync_replica_sqlite::function::LentStore;

use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::{DraftError, ReadError, Refused, Unreadable};
use crate::proposals::decision::{Decision, ProposalName};
use crate::proposals::routine::StandingRoutineProposal;
use crate::proposals::sent::SentDecisions;
use crate::proposals::workout::StandingWorkoutProposal;
use crate::records::{GymScope, GymView, HeldGym, StoredRecord};
use crate::workout::log::HeldLog;

// What waits on the person beside the gym it would change, all of one reading.
pub struct HeldProposals {
    gym: HeldGym,
    catalogue: Catalogue,
    // The routines as the account last answered them, before anything this phone has still to send.
    confirmed: BTreeMap<RoutineId, Routine>,
    // When the account took each proposal, by its own clock.
    taken: BTreeMap<RecordName, EpochMillis>,
    sent: SentDecisions,
    is_signed_out: bool,
    now: EpochMillis,
}

impl HeldProposals {
    pub fn read(
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
        now: EpochMillis,
    ) -> Result<HeldProposals, ReadError> {
        let binding = store.read(&BindingQuery)?;
        let is_signed_out =
            binding.is_some_and(|binding| binding.to_json().get("account").is_none());

        let gym = HeldGym::read(store)?;
        let former_names = FormerNames::read(store)?;

        // Going through what was confirmed takes the whole queue, so nothing is asked where nobody proposes.
        let names = HeldProposals::confirmed_names(gym.stored())?;
        let records = match names.is_empty() {
            true => None,
            false => {
                let named = ScopeNames::new(GymScope::new()?.scope().clone(), names.clone());
                Some(store.read(&RecordsQuery::new(ScopePart::Named(named)))?)
            }
        };
        let rows =
            records.iter().flat_map(|records| names.iter().filter_map(|name| records.row(name)));
        let confirmed: Vec<&Row> = rows.collect();

        let held = HeldProposals::new(gym, seeds, &former_names, is_signed_out, now)?;
        let held = held.with_confirmed(&confirmed)?;
        if is_signed_out {
            return Ok(held);
        }

        Ok(held.with_sent(SentDecisions::read(store)?))
    }

    // What the account is asked for: each proposal, and the routine that it would change.
    fn confirmed_names(stored: &GymView) -> Result<BTreeSet<RecordName>, Unreadable> {
        let proposals =
            stored.records(GymScope::ROUTINE_PROPOSAL, StoredRecord::routine_proposal)?;
        let routines = proposals.iter().map(|proposed| {
            RecordName::new(
                GymScope::ROUTINE,
                RecordId::named(proposed.routine().as_str()),
            )
        });

        let types = [GymScope::ROUTINE_PROPOSAL, GymScope::WORKOUT_PROPOSAL];
        let proposed = types.into_iter().flat_map(|name| stored.names(name));
        Ok(proposed.chain(routines).collect())
    }

    pub fn new(
        gym: HeldGym,
        seeds: &Seeds,
        former_names: &FormerNames,
        is_signed_out: bool,
        now: EpochMillis,
    ) -> Result<HeldProposals, Unreadable> {
        let catalogue = Catalogue::shown(gym.stored(), seeds, former_names)?;

        Ok(HeldProposals {
            gym,
            catalogue,
            confirmed: BTreeMap::new(),
            taken: BTreeMap::new(),
            sent: SentDecisions::default(),
            is_signed_out,
            now,
        })
    }

    pub fn with_confirmed(self, rows: &[&Row]) -> Result<HeldProposals, Unreadable> {
        let mut confirmed = BTreeMap::new();
        let mut taken = BTreeMap::new();
        for row in rows {
            let record = row.record();
            let type_name = row.type_decl().name();
            if type_name != GymScope::ROUTINE {
                let name = RecordName::new(type_name, row.id().clone());
                taken.insert(name, EpochMillis::new(row.rc().get()));
                continue;
            }

            let is_alive = record.lattices().life().is_some_and(|life| life.is_alive());
            let Some(id) = row.id().text().filter(|_| is_alive) else {
                continue;
            };

            let routine =
                StoredRecord::routine(&id, &StoredRecord::new(GymScope::ROUTINE, record))?;
            confirmed.insert(routine.id().clone(), routine);
        }

        Ok(HeldProposals {
            confirmed,
            taken,
            ..self
        })
    }

    pub fn with_sent(self, sent: SentDecisions) -> HeldProposals {
        HeldProposals { sent, ..self }
    }

    pub fn sent(&self) -> &SentDecisions {
        &self.sent
    }

    pub fn draft(&self, decision: &Decision) -> Result<Option<Draft>, DraftError> {
        let stored = self.gym.stored();

        match decision.proposal() {
            ProposalName::Routine(id) => {
                let gone = Refused::Gone(RecordRef::RoutineProposal(id.clone()));
                let read = StoredRecord::routine_proposal;
                let named = stored.named(GymScope::ROUTINE_PROPOSAL, id.as_str(), read)?;
                let Named::Alive(proposed) = named else {
                    return Err(gone.into());
                };
                Ok(self.routine_proposal(proposed)?.draft(decision, &self.catalogue)?)
            }
            ProposalName::Workout(id) => {
                let gone = Refused::Gone(RecordRef::WorkoutProposal(id.clone()));
                let read = StoredRecord::workout_proposal;
                let named = stored.named(GymScope::WORKOUT_PROPOSAL, id.as_str(), read)?;
                let Named::Alive(proposed) = named else {
                    return Err(gone.into());
                };
                let log = HeldLog::shown(&self.gym, self.now)?;
                Ok(self.workout_proposal(proposed, &log)?.draft(decision, &self.catalogue)?)
            }
        }
    }

    pub fn routine_proposals(&self) -> Result<Vec<StandingRoutineProposal>, Unreadable> {
        let stored = self.gym.stored();
        let proposals =
            stored.records(GymScope::ROUTINE_PROPOSAL, StoredRecord::routine_proposal)?;

        proposals.into_iter().map(|proposed| self.routine_proposal(proposed)).collect()
    }

    pub fn workout_proposals(&self) -> Result<Vec<StandingWorkoutProposal>, Unreadable> {
        let stored = self.gym.stored();
        let proposals =
            stored.records(GymScope::WORKOUT_PROPOSAL, StoredRecord::workout_proposal)?;
        // The whole log is read for them alone.
        if proposals.is_empty() {
            return Ok(Vec::new());
        }

        let log = HeldLog::shown(&self.gym, self.now)?;

        proposals.into_iter().map(|proposed| self.workout_proposal(proposed, &log)).collect()
    }

    // When it was made, by the clock its record was born under.
    pub fn born(&self, proposal: &ProposalName) -> Option<Stamp> {
        let record = self.gym.stored().record(proposal.type_name(), proposal.text())?;

        record.lattices().born().copied().map(Born::stamp)
    }

    // When it was made, as a person is told it. None until the account has it, for the phone's clock may be wrong.
    pub fn made_at(&self, proposal: &ProposalName) -> Option<EpochMillis> {
        let name = RecordName::new(proposal.type_name(), RecordId::named(proposal.text()));

        self.taken.get(&name).copied()
    }

    // When the last finished workout of each routine began, also of one that is gone since.
    pub fn last_done(&self) -> Result<BTreeMap<RoutineId, EpochMillis>, Unreadable> {
        let log = HeldLog::shown(&self.gym, self.now)?;

        let mut last_done: BTreeMap<RoutineId, EpochMillis> = BTreeMap::new();
        for noted in log.workouts() {
            let workout = noted.workout();
            let Some(routine) = workout.history_routine().filter(|_| !workout.is_open()) else {
                continue;
            };

            let latest = last_done.entry(routine.clone()).or_insert(workout.started_at());
            *latest = workout.started_at().max(*latest);
        }
        Ok(last_done)
    }

    fn routine_proposal(
        &self,
        proposed: RoutineProposal,
    ) -> Result<StandingRoutineProposal, Unreadable> {
        let id = proposed.routine().clone();
        let find =
            |view: &GymView| view.named(GymScope::ROUTINE, id.as_str(), StoredRecord::routine);
        let routine = find(self.gym.stored())?.alive().cloned();
        let is_in_sight = find(self.gym.drawn())?.alive().is_some();

        let standing = StandingRoutineProposal::new(proposed, routine)
            .with_sight(is_in_sight)
            .with_confirmed(self.confirmed.get(&id).cloned());
        if !self.is_signed_out {
            return Ok(standing);
        }

        let overtaken = self.overtaken_routine(standing.proposed())?;
        Ok(standing.signed_out(overtaken))
    }

    fn workout_proposal(
        &self,
        proposed: WorkoutProposal,
        log: &HeldLog,
    ) -> Result<StandingWorkoutProposal, Unreadable> {
        let id = proposed.workout().clone();
        let workout = match log.stored().find(&id) {
            Some(held) => {
                held.plan()?;
                Some(log.stored().logged(held.workout()))
            }
            None => None,
        };
        let is_in_sight = log.drawn().find(&id).is_some();

        let standing = StandingWorkoutProposal::new(proposed, workout, is_in_sight, self.now);
        if !self.is_signed_out {
            return Ok(standing);
        }

        let overtaken = self.overtaken_workout(standing.proposed())?;
        Ok(standing.signed_out(overtaken))
    }

    // The stamps of the records say what the account would at sign-in, when it takes the same writes in the same order: a later proposal takes the place of this one, and what was written since changed the routine under it, even back to what it was.
    fn overtaken_routine(
        &self,
        proposed: &RoutineProposal,
    ) -> Result<Option<Outdated>, Unreadable> {
        let read = StoredRecord::routine_proposal;
        let all = self.gym.stored().records(GymScope::ROUTINE_PROPOSAL, read)?;
        let of_routine = all.iter().filter(|other| other.routine() == proposed.routine());
        let rivals: Vec<ProposalName> = of_routine
            .filter(|other| HeldProposals::is_rival(other.proposal(), proposed.proposal()))
            .map(|other| ProposalName::Routine(other.id().clone()))
            .collect();

        let name = ProposalName::Routine(proposed.id().clone());
        let changed = (GymScope::ROUTINE, proposed.routine().as_str());
        Ok(self.overtaken(
            &name,
            &rivals,
            changed,
            &["name", "entries"],
            Outdated::RoutineChanged,
        ))
    }

    fn overtaken_workout(
        &self,
        proposed: &WorkoutProposal,
    ) -> Result<Option<Outdated>, Unreadable> {
        let read = StoredRecord::workout_proposal;
        let all = self.gym.stored().records(GymScope::WORKOUT_PROPOSAL, read)?;
        let of_workout = all.iter().filter(|other| other.workout() == proposed.workout());
        let rivals: Vec<ProposalName> = of_workout
            .filter(|other| HeldProposals::is_rival(other.proposal(), proposed.proposal()))
            .map(|other| ProposalName::Workout(other.id().clone()))
            .collect();

        let name = ProposalName::Workout(proposed.id().clone());
        let changed = (GymScope::WORKOUT, proposed.workout().as_str());
        Ok(self.overtaken(&name, &rivals, changed, &["plan"], Outdated::WorkoutChanged))
    }

    fn is_rival<I: Clone + PartialEq>(other: &Proposal<I>, proposal: &Proposal<I>) -> bool {
        other.source().is_the_same_as(proposal.source())
    }

    fn overtaken(
        &self,
        proposal: &ProposalName,
        rivals: &[ProposalName],
        changed: (&'static str, &str),
        fields: &[&str],
        because: Outdated,
    ) -> Option<Outdated> {
        let born = self.born(proposal)?;
        if rivals.iter().any(|rival| self.born(rival).is_some_and(|other| other > born)) {
            return Some(Outdated::Replaced);
        }

        let record = self.gym.stored().record(changed.0, changed.1)?;
        let written = |field: &str| {
            let declared = record.type_decl().field(field)?;
            record.lattices().register(declared).map(Register::stamp)
        };
        let is_changed = fields.iter().any(|field| written(field).is_some_and(|at| at > born));
        is_changed.then_some(because)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use device_kit::refusals::Refusals;
    use product_gym::ids::{RoutineProposalId, WorkoutProposalId};
    use product_gym::proposal::Verdict;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ReplicaId;
    use sync_core::json::Json;
    use sync_replica::model::confirmed_row::{ConfirmedRow, Kept};
    use sync_replica::model::notice::Notice;
    use sync_replica::queue::value::Queue;
    use sync_replica::store::key::{Handle, RowSet};
    use sync_replica::views::view::{View, ViewKind, ViewPart, ViewSource};

    use super::*;
    use crate::errors::TargetPlace;
    use crate::proposals::board::{ProposalBoard, ProposalCard};
    use crate::proposals::decision::ProposalStanding;
    use crate::proposals::sent::{NotApplied, SentDecision};
    use crate::seeds::SeedList;

    // The records of an account or of a phone without one, each field said at a second of its own.
    struct Records(Registry);

    impl Records {
        fn new() -> Records {
            let registry = include_str!("../../../../../api-contract/gym/sync/gym.registry.json");
            Records(Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap())
        }

        fn row(
            &self,
            name: (&str, &str),
            life: &str,
            fields: &[(&str, &str, u32)],
        ) -> ConfirmedRow {
            let (type_name, id) = name;
            let stamp = |second: &u32| format!(r#""{second}000:0:r_aaaaaaaaaaaa""#);
            let fields = fields
                .iter()
                .map(|(field, value, second)| format!(r#""{field}":[{value},{}]"#, stamp(second)));
            let fields: Vec<String> = fields.collect();
            let born = stamp(&id.bytes().last().map_or(1, |last| u32::from(last - b'0')));
            let row = format!(
                r#"{{"t":"{type_name}","id":"{id}","seq":1,"rc":1000,"ru":1000,"life":["{life}",{born}],"born":{born},"f":{{{}}}}}"#,
                fields.join(",")
            );

            let gym = GymScope::new().unwrap();
            let replica = ReplicaId::new(&format!("rp_{}", "0".repeat(32))).unwrap();
            let row_set = RowSet::new(Handle::new(&replica), gym.scope().clone(), 1);
            ConfirmedRow::new(row_set, &self.0, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        }

        fn taken(row: &ConfirmedRow) -> &Row {
            match row.kept() {
                Kept::Read(row) => row,
                Kept::Unread { .. } => panic!("it is written as it is read"),
            }
        }

        fn routine(&self, name: &str, second: u32, more: &[(&str, &str, u32)]) -> ConfirmedRow {
            let name = format!(r#""{name}""#);
            let mut fields = vec![("name", name.as_str(), second), ("position", "0", 1)];
            fields.push(("entries", r#"[{"exerciseId":"back-squat"}]"#, 1));
            fields.retain(|(field, _, _)| more.iter().all(|(other, _, _)| other != field));
            fields.extend(more);
            self.row(("routine", "routine1"), "alive", &fields)
        }

        // Born at the second its id ends with.
        fn proposal(&self, id: &str, routine: &str, more: &[(&str, &str, u32)]) -> ConfirmedRow {
            let routine = format!(r#""{routine}""#);
            let changes = r#"[{"kind":"added","exerciseId":"dip","after":{}},{"kind":"removed","exerciseId":"back-squat","before":{}}]"#;
            let mut fields = vec![
                ("routineId", routine.as_str(), 1),
                ("intent", r#""revise""#, 1),
                ("proposedName", r#""Big day""#, 1),
                ("summary", r#""Small change""#, 1),
                ("door", r#""ask""#, 1),
                ("connection", r#""""#, 1),
                ("agent", r#""""#, 1),
                ("changes", changes, 1),
            ];
            fields.retain(|(field, _, _)| more.iter().all(|(other, _, _)| other != field));
            fields.extend(more);
            self.row(("proposal", id), "alive", &fields)
        }

        fn workout(&self, id: &str, replanned: u32, more: &[(&str, &str, u32)]) -> ConfirmedRow {
            let plan = r#"{"routine":"Big day","entries":[{"exerciseId":"back-squat"}]}"#;
            let mut fields = vec![
                ("startedAt", "1000", 1),
                ("plan", plan, replanned),
                ("planRevision", "3", 1),
            ];
            fields.retain(|(field, _, _)| more.iter().all(|(other, _, _)| other != field));
            fields.extend(more);
            self.row(("session", id), "alive", &fields)
        }

        fn workout_proposal(
            &self,
            id: &str,
            workout: &str,
            more: &[(&str, &str, u32)],
        ) -> ConfirmedRow {
            let workout = format!(r#""{workout}""#);
            let changes = r#"[{"kind":"added","exerciseId":"dip","after":{}},{"kind":"removed","exerciseId":"back-squat","before":{}}]"#;
            let mut fields = vec![
                ("sessionId", workout.as_str(), 1),
                ("summary", r#""Small change""#, 1),
                ("changes", changes, 1),
                ("door", r#""ask""#, 1),
                ("connection", r#""""#, 1),
                ("agent", r#""""#, 1),
            ];
            fields.retain(|(field, _, _)| more.iter().all(|(other, _, _)| other != field));
            fields.extend(more);
            self.row(("workoutProposal", id), "alive", &fields)
        }

        fn view(&self, rows: &[ConfirmedRow]) -> GymView {
            let scope = GymScope::new().unwrap().scope().clone();
            let source = ViewSource::new(scope, ViewPart::Whole, rows.to_vec());
            let queue = Queue::new(Vec::new());
            GymView::new(Arc::new(View::new(
                &self.0,
                ViewKind::Drawn,
                &source,
                &queue,
            )))
        }

        fn held(&self, drawn: &[ConfirmedRow], is_signed_out: bool) -> HeldProposals {
            let gym = HeldGym::new(self.view(drawn), None);
            self.proposals(gym, is_signed_out)
        }

        fn proposals(&self, gym: HeldGym, is_signed_out: bool) -> HeldProposals {
            let seeds = SeedList::seeds();
            let now = EpochMillis::new(9000);
            HeldProposals::new(gym, &seeds, &FormerNames::new(None), is_signed_out, now).unwrap()
        }
    }

    fn routine_proposal(id: &str) -> ProposalName {
        ProposalName::Routine(RoutineProposalId::new(id).unwrap())
    }

    fn workout_proposal(id: &str) -> ProposalName {
        ProposalName::Workout(WorkoutProposalId::new(id).unwrap())
    }

    fn standing(held: &HeldProposals, name: &ProposalName) -> ProposalStanding {
        ProposalBoard::shown(held, true).unwrap().find(name).unwrap().standing()
    }

    fn decided(held: &HeldProposals, name: &ProposalName, said: Verdict) -> Result<bool, Refused> {
        let decision = Decision::new(name.clone(), said, EpochMillis::new(9000));
        match held.draft(&decision) {
            Ok(draft) => Ok(draft.is_some()),
            Err(DraftError::Refused(refused)) => Err(refused),
            Err(DraftError::Read(error)) => panic!("{error:?}"),
        }
    }

    #[test]
    fn the_account_is_asked_for_what_is_proposed_and_its_routine_and_for_nothing_without_a_proposal()
     {
        let records = Records::new();
        let routines = [
            records.routine("Big day", 1, &[]),
            records.row(
                ("routine", "routine2"),
                "alive",
                &[("name", r#""Small day""#, 1)],
            ),
        ];
        let proposals = [
            records.proposal("proposal1", "routine1", &[]),
            records.workout_proposal("proposal2", "workout1", &[]),
        ];
        let asked =
            |rows: &[ConfirmedRow]| HeldProposals::confirmed_names(&records.view(rows)).unwrap();
        let name = |type_name, id| RecordName::new(type_name, RecordId::named(id));

        assert_eq!(asked(&routines), BTreeSet::new());
        assert_eq!(
            asked(&[&routines[..], &proposals[..]].concat()),
            BTreeSet::from([
                name("proposal", "proposal1"),
                name("routine", "routine1"),
                name("workoutProposal", "proposal2"),
            ])
        );
    }

    #[test]
    fn a_phone_without_an_account_tells_by_the_stamps_which_proposal_another_or_a_change_overtook()
    {
        let records = Records::new();
        let of_agent = [
            ("door", r#""mcp""#, 1),
            ("connection", r#""connection1""#, 1),
            ("agent", r#""Agent""#, 1),
        ];
        let rows = [
            records.routine("Big day", 1, &[]),
            records.proposal("proposal2", "routine1", &[]),
            records.proposal("proposal3", "routine1", &[]),
            records.proposal("proposal4", "routine2", &[]),
            records.proposal("proposal5", "routine1", &of_agent),
        ];
        let held = records.held(&rows, true);
        let older = routine_proposal("proposal2");
        let newer = routine_proposal("proposal3");
        let replaced = ProposalStanding::Outdated(Outdated::Replaced);
        assert_eq!(standing(&held, &older), replaced);
        assert_eq!(standing(&held, &newer), ProposalStanding::Waiting);

        let board = ProposalBoard::shown(&held, true).unwrap();
        let shown = board.all().iter().map(|card| card.name().text());
        assert_eq!(
            shown.collect::<Vec<&str>>(),
            ["proposal5", "proposal4", "proposal3", "proposal2"]
        );

        let renamed = [records.routine("Big day", 4, &[]), rows[2].clone()];
        let held = records.held(&renamed, true);
        let changed = Refused::ProposalOutdated(Outdated::RoutineChanged);
        assert_eq!(
            decided(&held, &newer, Verdict::Dismiss),
            Err(changed.clone())
        );
        assert_eq!(decided(&held, &newer, Verdict::Apply), Err(changed));
        let held = records.held(&renamed, false);
        assert_eq!(decided(&held, &newer, Verdict::Apply), Ok(true));

        let same_lines = ("entries", r#"[{"exerciseId":"back-squat"}]"#, 4);
        let rewritten = [
            records.routine("Big day", 1, &[same_lines]),
            rows[2].clone(),
        ];
        assert_eq!(
            standing(&records.held(&rewritten, true), &newer),
            ProposalStanding::Outdated(Outdated::RoutineChanged)
        );
    }

    #[test]
    fn a_proposal_to_a_workout_is_overtaken_by_a_later_one_and_by_a_new_plan() {
        let records = Records::new();
        let rows = [
            records.workout("workout1", 1, &[]),
            records.workout_proposal("proposal2", "workout1", &[]),
            records.workout_proposal("proposal3", "workout1", &[]),
            records.workout_proposal("proposal4", "workout2", &[]),
        ];
        let older = workout_proposal("proposal2");
        let newer = workout_proposal("proposal3");
        let held = records.held(&rows, true);
        let replaced = Refused::ProposalOutdated(Outdated::Replaced);
        assert_eq!(
            decided(&held, &older, Verdict::Apply),
            Err(replaced.clone())
        );
        assert_eq!(decided(&held, &older, Verdict::Dismiss), Err(replaced));
        assert_eq!(standing(&held, &newer), ProposalStanding::Waiting);

        let replanned = [records.workout("workout1", 4, &[]), rows[2].clone()];
        assert_eq!(
            standing(&records.held(&replanned, true), &newer),
            ProposalStanding::Outdated(Outdated::WorkoutChanged)
        );
        assert_eq!(
            standing(&records.held(&replanned, false), &newer),
            ProposalStanding::Waiting
        );

        let finished = records.workout("workout1", 4, &[("finishedAt", "5000", 5)]);
        let finished = [finished, rows[2].clone()];
        assert_eq!(
            standing(&records.held(&finished, true), &newer),
            ProposalStanding::Outdated(Outdated::WorkoutFinished)
        );
    }

    #[test]
    fn an_account_s_proposal_waits_until_the_phone_or_the_account_holds_another_routine() {
        let records = Records::new();
        let proposal = routine_proposal("proposal2");
        let rows = [
            records.routine("Big day", 1, &[]),
            records.proposal("proposal2", "routine1", &[("baseRevision", "3", 1)]),
        ];
        let held = |confirmed: &ConfirmedRow| {
            records.held(&rows, false).with_confirmed(&[confirmed.row().unwrap()]).unwrap()
        };
        assert_eq!(
            standing(&held(&rows[0]), &proposal),
            ProposalStanding::Waiting
        );
        let other = records.routine("Small day", 1, &[]);
        assert_eq!(
            standing(&held(&other), &proposal),
            ProposalStanding::Outdated(Outdated::RoutineChanged)
        );
        let dead = records.row(("routine", "routine1"), "dead", &[("position", "0", 1)]);
        assert_eq!(standing(&held(&dead), &proposal), ProposalStanding::Waiting);

        // Without a revision of the routine only the account can say why it was set aside.
        let set_aside = [("baseRevision", "3", 1), ("state", r#""superseded""#, 1)];
        let rows = [
            rows[0].clone(),
            records.proposal("proposal2", "routine1", &set_aside),
        ];
        let held = records.held(&rows, false);
        assert_eq!(decided(&held, &proposal, Verdict::Apply), Ok(true));
    }

    #[test]
    fn a_load_is_held_to_its_movement_though_that_waits_to_be_deleted_and_not_where_nobody_knows_it()
     {
        let records = Records::new();
        let below = |movement: &str| {
            let changes = format!(
                r#"[{{"kind":"added","exerciseId":"{movement}","after":{{"sets":[{{"reps":5,"weightKg":-10}}]}}}}]"#
            );
            records.proposal("proposal2", "routine1", &[("changes", &changes, 1)])
        };
        let press = [
            ("name", r#""Own press""#, 1),
            ("pattern", r#""press""#, 1),
            ("equipment", r#""barbell""#, 1),
            ("stepKg", "2.5", 1),
        ];
        let press = records.row(("exercise", "movement1"), "alive", &press);
        let proposal = routine_proposal("proposal2");

        let drawn = [records.routine("Big day", 1, &[]), below("movement1")];
        let stored = [drawn[0].clone(), drawn[1].clone(), press];
        let gym = HeldGym::new(records.view(&drawn), Some(records.view(&stored)));
        let held = records.proposals(gym, false);
        let floor = Refused::LoadFloor(TargetPlace { line: 0, set: 0 });
        assert_eq!(decided(&held, &proposal, Verdict::Apply), Err(floor));

        let held = records.held(&drawn, false);
        assert_eq!(decided(&held, &proposal, Verdict::Apply), Ok(true));
    }

    #[test]
    fn a_decided_proposal_is_told_by_its_own_lines_whatever_became_of_what_it_changed() {
        let records = Records::new();
        let swapped = r#"[{"kind":"kept","exerciseId":"dip","before":{},"after":{}},{"kind":"kept","exerciseId":"back-squat","before":{},"after":{}}]"#;
        let applied = [("state", r#""applied""#, 1), ("changes", swapped, 1)];
        let entries = r#"[{"exerciseId":"back-squat"},{"exerciseId":"dip"}]"#;
        let plan = &format!(r#"{{"routine":"Big day","entries":{entries}}}"#);
        let routine = [
            ("name", r#""Big day""#, 1),
            ("position", "0", 1),
            ("entries", entries, 1),
        ];
        let rows = [
            records.row(("routine", "routine1"), "alive", &routine),
            records.proposal("proposal2", "routine1", &applied),
            records.workout("workout1", 1, &[("plan", plan, 1)]),
            records.workout_proposal("proposal3", "workout1", &applied),
            records.workout_proposal("proposal4", "workout2", &applied),
        ];
        let told =
            |card: &ProposalCard| (card.blocks().len(), card.unchanged(), card.change_count());

        let held = records.held(&rows, false);
        let board = ProposalBoard::shown(&held, true).unwrap();
        assert_eq!(
            told(board.find(&routine_proposal("proposal2")).unwrap()),
            (0, 2, None)
        );
        assert_eq!(
            told(board.find(&workout_proposal("proposal3")).unwrap()),
            (0, 2, None)
        );

        let gone = workout_proposal("proposal4");
        assert_eq!(decided(&held, &gone, Verdict::Apply), Ok(false));
    }

    #[test]
    fn a_proposal_says_why_it_was_not_applied_until_it_is_decided_some_other_way() {
        let records = Records::new();
        let dismissed = [("state", r#""dismissed""#, 1)];
        let rows = [
            records.proposal("proposal1", "routine1", &dismissed),
            records.proposal("proposal2", "routine1", &[]),
        ];
        let refusals = Refusals::new(&["proposal1", "proposal2"].map(|proposal| {
            let notice = format!(
                r#"{{"id":"notice:{proposal}/0","scope":"self/gym","content":{{"cmd":{{"name":"gym.applyProposal","args":{{"proposalId":"{proposal}"}}}},"d":[]}},"at":1000,"code":"proposal-settled"}}"#
            );
            let handle = Handle::new(&ReplicaId::new(&format!("rp_{}", "0".repeat(32))).unwrap());
            let notice = Json::parse(notice.as_bytes()).unwrap();
            Notice::new(handle, 1, &records.0, &notice).unwrap()
        }));

        let sent = SentDecisions::new(&[], &refusals);
        let held = records.held(&rows, false).with_sent(sent);
        let board = ProposalBoard::shown(&held, true).unwrap();
        let sent = ["proposal1", "proposal2"]
            .map(|proposal| board.find(&routine_proposal(proposal)).unwrap().sent());
        let settled = SentDecision::NotApplied(NotApplied::Settled);
        assert_eq!(sent, [None, Some(settled)]);
    }

    #[test]
    fn a_proposal_says_when_the_account_took_it_and_a_removal_when_its_routine_was_last_done() {
        let records = Records::new();
        let done = |id: &str, routine: &str, started: &str, more: &[(&str, &str, u32)]| {
            let routine = format!(r#""{routine}""#);
            let mut fields = vec![
                ("historyRoutineId", routine.as_str(), 1),
                ("startedAt", started, 1),
            ];
            fields.extend(more);
            records.workout(id, 1, &fields)
        };
        let finished = [("finishedAt", "8000", 1)];
        let removal = [("intent", r#""remove""#, 1), ("changes", "[]", 1)];
        let rows = [
            records.proposal("proposal1", "routine1", &[]),
            records.proposal("proposal2", "routine1", &removal),
            records.proposal("proposal3", "routine3", &removal),
            records.workout_proposal("proposal4", "workout3", &[]),
            done("workout1", "routine1", "3000", &finished),
            done("workout2", "routine1", "2000", &finished),
            done("workout3", "routine1", "5000", &[]),
            done("workout4", "routine2", "6000", &finished),
        ];
        let told =
            |held: &HeldProposals, is_whole: bool| -> Vec<(String, Option<u64>, Option<u64>)> {
                let board = ProposalBoard::shown(held, is_whole).unwrap();
                let cards = board.all().iter().map(|card| {
                    let made_at = card.made_at().map(EpochMillis::millis);
                    let last_done_at = card.last_done_at().map(EpochMillis::millis);
                    (card.name().text().to_owned(), made_at, last_done_at)
                });
                cards.collect()
            };
        let line = |id: &str, made_at: Option<u64>, last_done_at: Option<u64>| {
            (id.to_owned(), made_at, last_done_at)
        };

        let unsent = records.held(&rows, true);
        let expected = [
            line("proposal4", None, None),
            line("proposal3", None, None),
            line("proposal2", None, Some(3000)),
            line("proposal1", None, None),
        ];
        assert_eq!(told(&unsent, true), expected);

        let taken: Vec<&Row> = [&rows[1], &rows[3]].map(Records::taken).to_vec();
        let sent = records.held(&rows, false).with_confirmed(&taken).unwrap();
        let expected = [
            line("proposal4", Some(1000), None),
            line("proposal3", None, None),
            line("proposal2", Some(1000), None),
            line("proposal1", None, None),
        ];
        assert_eq!(told(&sent, false), expected);
    }
}
