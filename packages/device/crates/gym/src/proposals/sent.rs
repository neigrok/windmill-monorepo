use device_kit::refusals::{Refusal, Refusals};
use product_gym::errors::Reason;
use product_gym::proposal::{Outdated, Verdict};
use sync_core::json::Json;
use sync_replica::queries::queued_commands::QueuedCommandsQuery;
use sync_replica_sqlite::function::LentStore;

use crate::errors::ReadError;
use crate::proposals::decision::{Decision, ProposalName};
use crate::records::GymScope;

// Why the account did not apply what a person applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotApplied {
    Outdated(Outdated),
    // It was answered on another device before.
    Settled,
    RoutineGone,
    // A fault of ours, for which a person can only try again.
    Other,
}

impl NotApplied {
    fn new(refusal: &Refusal, proposal: &ProposalName) -> NotApplied {
        let code = refusal.code();
        if code == Reason::PROPOSAL_SETTLED {
            return NotApplied::Settled;
        }
        if code == Reason::PROPOSAL_SUPERSEDED {
            let reason = refusal.detail().and_then(|detail| detail.get("reason"));
            let reason = reason.and_then(Json::as_str).and_then(Outdated::named);
            return reason.map_or(NotApplied::Other, NotApplied::Outdated);
        }

        let gone = [Reason::UnknownRecord, Reason::RecordDead].map(Reason::code);
        match proposal {
            ProposalName::Routine(_) if gone.contains(&code) => NotApplied::RoutineGone,
            ProposalName::Routine(_) | ProposalName::Workout(_) => NotApplied::Other,
        }
    }
}

// What the account makes of a decision this phone sent it, for as long as that is not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SentDecision {
    Unanswered(Verdict),
    NotApplied(NotApplied),
}

// Every decision that is sent, or waits to be, and every one that came back not applied. With nobody signed in there are none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentDecisions(Vec<(ProposalName, SentDecision)>);

impl SentDecisions {
    pub fn read(store: &mut LentStore<'_, '_>) -> Result<SentDecisions, ReadError> {
        let gym = GymScope::new()?;
        let queued = store.read(&QueuedCommandsQuery::new(gym.scope().clone()))?;
        let refusals = Refusals::read(store, GymScope::PRODUCT)?;

        let queued = queued.commands().iter().map(|queued| {
            let command = queued.command();
            let args = command.to_json().get("args").cloned().unwrap_or(Json::Null);
            (command.name().to_owned(), args)
        });
        Ok(SentDecisions::new(&queued.collect::<Vec<_>>(), &refusals))
    }

    // Over the commands that wait, each by its name and what it was given, the first of them first.
    pub fn new(queued: &[(String, Json)], refusals: &Refusals) -> SentDecisions {
        let unanswered = queued.iter().filter_map(|(command, args)| {
            let (proposal, verdict) = Decision::called(command, args)?;
            Some((proposal, SentDecision::Unanswered(verdict)))
        });

        let newest_first = refusals.all().iter().rev();
        let not_applied = newest_first.flat_map(|refusal| {
            let decided = refusal.calls().iter();
            let decided = decided.filter_map(|call| Decision::called(call.name(), call.args()));
            let applied = decided.filter(|(_, verdict)| *verdict == Verdict::Apply);
            applied.map(|(proposal, _)| {
                let why = NotApplied::new(refusal, &proposal);
                (proposal, SentDecision::NotApplied(why))
            })
        });

        SentDecisions(unanswered.chain(not_applied).collect())
    }

    // One that waits hides why the one before it was not applied.
    pub fn find(&self, proposal: &ProposalName) -> Option<SentDecision> {
        let found = self.0.iter().find(|(decided, _)| decided == proposal);

        found.map(|(_, sent)| *sent)
    }
}

#[cfg(test)]
mod tests {
    use product_gym::ids::{RoutineProposalId, WorkoutProposalId};
    use serde_json::{Value, json};
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ReplicaId;
    use sync_replica::model::notice::Notice;
    use sync_replica::store::key::Handle;

    use super::*;

    fn refusals(refused: &[(&str, &str, Value)]) -> Refusals {
        let registry = include_str!("../../../../../api-contract/gym/sync/gym.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        let notices = refused.iter().zip(0..).map(|((command, proposal, answer), place)| {
            let call = json!({ "name": command, "args": { "proposalId": proposal } });
            let mut notice = json!({
                "id": format!("notice:g{place}/0"),
                "scope": "self/gym",
                "content": { "cmd": call, "d": [] },
                "at": 1000,
            });
            let answer = answer.as_object().unwrap().clone();
            notice.as_object_mut().unwrap().extend(answer);
            let notice = Json::parse(notice.to_string().as_bytes()).unwrap();
            Notice::new(handle.clone(), place, &registry, &notice).unwrap()
        });
        Refusals::new(&notices.collect::<Vec<Notice>>())
    }

    fn routine(id: &str) -> ProposalName {
        ProposalName::Routine(RoutineProposalId::new(id).unwrap())
    }

    fn workout(id: &str) -> ProposalName {
        ProposalName::Workout(WorkoutProposalId::new(id).unwrap())
    }

    fn not_applied(why: NotApplied) -> Option<SentDecision> {
        Some(SentDecision::NotApplied(why))
    }

    #[test]
    fn each_word_of_the_service_says_why_a_proposal_was_not_applied() {
        let outdated =
            |reason: &str| json!({ "code": "proposal-superseded", "detail": { "reason": reason } });
        let refusals = refusals(&[
            (
                "gym.applyProposal",
                "changed-01",
                outdated("routine-changed"),
            ),
            (
                "gym.applyWorkoutProposal",
                "moved-01",
                outdated("workout-changed"),
            ),
            ("gym.applyProposal", "unread-01", outdated("a newer word")),
            (
                "gym.applyProposal",
                "settled-01",
                json!({ "code": "proposal-settled" }),
            ),
            (
                "gym.applyProposal",
                "gone-0001",
                json!({ "code": "record-dead" }),
            ),
            (
                "gym.applyWorkoutProposal",
                "ended-01",
                json!({ "code": "record-dead" }),
            ),
            ("gym.dismissProposal", "dismissed-01", outdated("replaced")),
        ]);
        let sent = SentDecisions::new(&[], &refusals);

        assert_eq!(
            [
                sent.find(&routine("changed-01")),
                sent.find(&workout("moved-01")),
                sent.find(&routine("unread-01")),
                sent.find(&routine("settled-01")),
                sent.find(&routine("gone-0001")),
                sent.find(&workout("ended-01")),
                sent.find(&routine("dismissed-01")),
                sent.find(&workout("changed-01")),
            ],
            [
                not_applied(NotApplied::Outdated(Outdated::RoutineChanged)),
                not_applied(NotApplied::Outdated(Outdated::WorkoutChanged)),
                not_applied(NotApplied::Other),
                not_applied(NotApplied::Settled),
                not_applied(NotApplied::RoutineGone),
                not_applied(NotApplied::Other),
                None,
                None,
            ]
        );
    }

    #[test]
    fn a_decision_that_waits_hides_why_the_one_before_it_was_not_applied_and_the_newest_is_told() {
        let refusals = refusals(&[
            (
                "gym.applyProposal",
                "big-task",
                json!({ "code": "invalid" }),
            ),
            (
                "gym.applyProposal",
                "big-task",
                json!({ "code": "proposal-settled" }),
            ),
            (
                "gym.applyProposal",
                "small-task",
                json!({ "code": "invalid" }),
            ),
        ]);
        let args =
            |id: &str| Json::parse(format!(r#"{{"proposalId":"{id}"}}"#).as_bytes()).unwrap();
        let queued = [
            ("gym.finish".to_owned(), args("big-task")),
            ("gym.dismissProposal".to_owned(), args("small-task")),
            ("gym.applyWorkoutProposal".to_owned(), args("big-task")),
            ("gym.dismissWorkoutProposal".to_owned(), args("small-task")),
        ];
        let sent = SentDecisions::new(&queued, &refusals);

        assert_eq!(
            [
                sent.find(&routine("big-task")),
                sent.find(&routine("small-task")),
                sent.find(&workout("big-task")),
                sent.find(&workout("small-task")),
            ],
            [
                not_applied(NotApplied::Settled),
                Some(SentDecision::Unanswered(Verdict::Dismiss)),
                Some(SentDecision::Unanswered(Verdict::Apply)),
                Some(SentDecision::Unanswered(Verdict::Dismiss)),
            ]
        );
    }
}
