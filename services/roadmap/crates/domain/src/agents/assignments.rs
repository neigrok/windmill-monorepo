use std::collections::BTreeMap;

use crate::agents::agent::{AccountAgents, AskedAgent};
use crate::agents::standings::{HeldStanding, StepStandings};
use crate::batch::{Batch, VersionedBatch};
use crate::ids::{AccountId, AgentId, TreeId, Version};
use crate::reads::summaries::TreeDates;
use crate::records::Parent;
use crate::time::EpochMillis;

// That an agent took a step. It never changes: a step that goes to another agent is forgotten here and taken there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    owner: AccountId,
    agent: AgentId,
    place: Parent,
    taken_at: EpochMillis,
    version: Option<Version>,
}

impl Assignment {
    // As the agent takes the step, which no store holds yet.
    pub fn new(
        owner: AccountId,
        agent: AgentId,
        place: Parent,
        taken_at: EpochMillis,
    ) -> Assignment {
        Assignment {
            owner,
            agent,
            place,
            taken_at,
            version: None,
        }
    }

    pub fn with_version(self, version: Version) -> Assignment {
        Assignment {
            version: Some(version),
            ..self
        }
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn agent(&self) -> &AgentId {
        &self.agent
    }

    pub fn place(&self) -> &Parent {
        &self.place
    }

    pub fn taken_at(&self) -> EpochMillis {
        self.taken_at
    }

    // None until a store holds it.
    pub fn version(&self) -> Option<Version> {
        self.version
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldStep {
    place: Parent,
    standing: HeldStanding,
}

impl HeldStep {
    pub fn new(place: Parent, standing: HeldStanding) -> HeldStep {
        HeldStep { place, standing }
    }

    pub fn place(&self) -> &Parent {
        &self.place
    }

    pub fn standing(&self) -> HeldStanding {
        self.standing
    }
}

// What an agent is answered: every step it holds, the first taken first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSteps {
    holds: Vec<HeldStep>,
}

impl AgentSteps {
    pub fn new(holds: Vec<HeldStep>) -> AgentSteps {
        AgentSteps { holds }
    }

    pub fn holds(&self) -> &[HeldStep] {
        &self.holds
    }

    // The step to work on next, if one it holds can be worked.
    pub fn next(&self) -> Option<&Parent> {
        self.holds
            .iter()
            .find(|held| held.standing() == HeldStanding::Workable)
            .map(HeldStep::place)
    }
}

// A request's answer, and all it saves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsweredAgent {
    steps: AgentSteps,
    batch: VersionedBatch,
}

impl AnsweredAgent {
    pub fn new(steps: AgentSteps, batch: VersionedBatch) -> AnsweredAgent {
        AnsweredAgent { steps, batch }
    }

    pub fn into_steps(self) -> AgentSteps {
        self.steps
    }

    pub fn batch(&self) -> &VersionedBatch {
        &self.batch
    }
}

// What the agents of one account took. One step has one agent: whoever takes it next forgets what stood there.
pub struct AccountAssignments {
    agents: AccountAgents,
    assignments: BTreeMap<Parent, Assignment>,
}

impl AccountAssignments {
    pub fn new(agents: AccountAgents, assignments: Vec<Assignment>) -> AccountAssignments {
        AccountAssignments {
            agents,
            assignments: assignments
                .into_iter()
                .map(|assignment| (assignment.place().clone(), assignment))
                .collect(),
        }
    }

    // The first taken first, those whose hold is over among them.
    pub fn taken_by(&self, agent: &AgentId) -> Vec<&Assignment> {
        let mut taken: Vec<&Assignment> =
            self.assignments.values().filter(|assignment| assignment.agent() == agent).collect();
        taken.sort_by_key(|assignment| assignment.taken_at());

        taken
    }

    // Whether the step is another's as far as the agent that asks goes, by what that one last asked to serve.
    pub fn is_held(
        &self,
        standings: &StepStandings<'_>,
        asked: &AskedAgent,
        place: &Parent,
        now: EpochMillis,
    ) -> bool {
        let Some(assignment) = self.assignments.get(place) else {
            return false;
        };
        let Some(holder) = self.agents.find(assignment.agent()) else {
            return false;
        };

        let standing = standings.standing(holder.served(), place);
        standing.held().is_some() && !asked.may_take_over(holder, now)
    }

    // An agent keeps what it holds. Only one that is ready, and holds nothing it could work, takes the first free step.
    pub fn answer(
        &self,
        standings: &StepStandings<'_>,
        dates: &BTreeMap<TreeId, TreeDates>,
        asked: &AskedAgent,
        ready: bool,
        now: EpochMillis,
    ) -> AnsweredAgent {
        let agent = asked.agent();
        let mut batch = VersionedBatch::new(Batch::new());
        batch.save_agent(agent.clone());
        for replaced in asked.replaced() {
            batch.forget_agent(replaced.clone());
        }

        let mut holds = Vec::new();
        let mut over = Vec::new();
        for assignment in self.taken_by(agent.id()) {
            let standing = standings.standing(agent.served(), assignment.place());
            match standing.held() {
                Some(held) => holds.push(HeldStep::new(assignment.place().clone(), held)),
                None => over.push(assignment),
            }
        }

        let works_on = holds.iter().any(|held| held.standing() == HeldStanding::Workable);
        if works_on || !ready {
            return AnsweredAgent::new(AgentSteps::new(holds), batch);
        }

        let workable = standings.workable(agent.served(), dates);
        let free = workable.into_iter().find(|place| !self.is_held(standings, asked, place, now));
        let Some(place) = free else {
            return AnsweredAgent::new(AgentSteps::new(holds), batch);
        };

        // What a replaced agent took is deleted with it. Were it forgotten here too, no row would be found, on every run.
        let left = self.assignments.get(&place).filter(|left| !asked.replaces(left.agent()));
        // Whom the step is taken from is saved as it was read, so a request of its own meanwhile refuses this one.
        if let Some(left) = left {
            batch.forget_assignment(left.clone());
            if let Some(holder) = self.agents.find(left.agent()) {
                batch.save_agent(holder.clone());
            }
        }
        for assignment in over {
            batch.forget_assignment(assignment.clone());
        }
        batch.save_assignment(Assignment::new(
            agent.owner().clone(),
            agent.id().clone(),
            place.clone(),
            now,
        ));
        holds.push(HeldStep::new(place, HeldStanding::Workable));

        AnsweredAgent::new(AgentSteps::new(holds), batch)
    }
}

#[cfg(test)]
mod tests {
    use crate::account::Account;
    use crate::agents::agent::{Agent, SentAgent, ServedKinds};
    use crate::folders::{Folder, FolderName, Folders};
    use crate::ids::{FolderId, KindId, StepId};
    use crate::records::{Edge, Hue, Kind, Mark, MarkStatus, Meta, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::{RecordStamp, Stamp};
    use crate::values::AgentLabel;

    use super::*;

    fn john() -> AccountId {
        AccountId::new("john-doe")
    }

    fn tree_id() -> TreeId {
        TreeId::new("t_0000000000000001").unwrap()
    }

    fn folder_id() -> FolderId {
        FolderId::new("f_0000000000000001").unwrap()
    }

    fn place(step: &str) -> Parent {
        Parent::new(tree_id(), StepId::new(step).unwrap())
    }

    // One roadmap: `done-task`, four steps a developer could work, `locked-task` behind `last-task`, and a designer's.
    fn account() -> Account {
        let step_id = |id: &str| StepId::new(id).unwrap();
        let step =
            |id: &str, hue: Hue| Step::new(step_id(id), RecordStamp::Unstamped).with_color(hue);
        let kind = |id: &str, hue: Hue, label: &str| {
            Kind::new(KindId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_hue(hue)
                .with_label(label.to_owned())
        };
        let done = Mark::new(
            step_id("done-task"),
            MarkStatus::Complete,
            RecordStamp::Unstamped,
        );
        let roadmap = Roadmap::new(
            tree_id(),
            Some(Meta::new("Big roadmap".to_owned())),
            vec![
                step("done-task", Hue::Gold),
                step("a-task", Hue::Gold),
                step("b-task", Hue::Gold),
                step("c-task", Hue::Gold),
                step("last-task", Hue::Gold),
                step("locked-task", Hue::Gold),
                step("design-task", Hue::Sky),
            ],
            vec![Edge::new(step_id("last-task"), step_id("locked-task"))],
            vec![
                kind("build", Hue::Gold, "Developer"),
                kind("draw", Hue::Sky, "Designer"),
            ],
            vec![done],
            vec![],
        );

        let born = RecordStamp::Minted(Stamp::new(1000, 0, "r_aaaaaaaaaaaa"));
        let work = Folder::new(folder_id(), born, FolderName::new("Work"));
        let filed = Tree::new(tree_id(), None).with_folder(Some(folder_id()));
        Account::new(john(), vec![filed], vec![roadmap.unwrap()])
            .unwrap()
            .with_folders(Folders::new(vec![work]).unwrap())
    }

    fn sent(id: &str, kind: &str) -> SentAgent {
        SentAgent::new(
            AgentId::new(id).unwrap(),
            AgentLabel::new("Big laptop").unwrap(),
            ServedKinds::new(folder_id(), &[kind]).unwrap(),
        )
    }

    // An agent stored at version 7 that last asked at `asked_at`.
    fn stored(id: &str, kind: &str, running_since: u64, asked_at: u64) -> Agent {
        Agent::stored(
            john(),
            sent(id, kind),
            EpochMillis::new(running_since),
            EpochMillis::new(asked_at + Agent::LEASE_MILLIS),
            Version::new(7),
        )
    }

    fn taken(agent: &str, step: &str, taken_at: u64) -> Assignment {
        let agent = AgentId::new(agent).unwrap();
        Assignment::new(john(), agent, place(step), EpochMillis::new(taken_at))
            .with_version(Version::new(9))
    }

    // What `id` is answered as it asks for a developer's steps, and what is saved, a line for each step and row.
    fn answer(
        agents: Vec<Agent>,
        assignments: Vec<Assignment>,
        id: &str,
        ready: bool,
        now: u64,
    ) -> (Vec<String>, Vec<String>) {
        let now = EpochMillis::new(now);
        let account = account();
        let standings = StepStandings::new(&account);
        let created = EpochMillis::new(1000);
        let dates = BTreeMap::from([(tree_id(), TreeDates::new(created, created))]);

        let agents = AccountAgents::new(john(), agents);
        let asked = agents.ask(account.folders(), sent(id, "Developer"), now).unwrap();
        let account_assignments = AccountAssignments::new(agents, assignments);
        let answered = account_assignments.answer(&standings, &dates, &asked, ready, now);

        let batch = answered.batch();
        let agent_version = |agent: &Agent| match agent.version() {
            Some(version) => format!("{} at {}", agent.id().as_str(), version.value()),
            None => format!("new {}", agent.id().as_str()),
        };
        let mut saved = Vec::new();
        for agent in batch.forgotten_agents().values() {
            saved.push(format!("forget {}", agent_version(agent)));
        }
        for agent in batch.agents().values() {
            let asked_ago = agent.silent_millis(now);
            saved.push(format!(
                "save {}, silent {asked_ago} ms",
                agent_version(agent)
            ));
        }
        for (place, left) in batch.forgotten_assignments() {
            saved.push(format!(
                "{} leaves {}",
                left.agent().as_str(),
                place.step().as_str()
            ));
        }
        for (place, new) in batch.assignments() {
            assert_eq!((new.taken_at(), new.version()), (now, None));
            saved.push(format!(
                "{} takes {}",
                new.agent().as_str(),
                place.step().as_str()
            ));
        }

        let steps = answered.into_steps();
        let next = steps.next().map(|place| format!("next {}", place.step().as_str()));
        let holds = steps.holds().iter().map(|held| {
            let waits = match held.standing() {
                HeldStanding::Workable => "",
                HeldStanding::Locked => ", which waits",
            };
            format!("holds {}{waits}", held.place().step().as_str())
        });
        (next.into_iter().chain(holds).collect(), saved)
    }

    #[test]
    fn a_ready_agent_takes_the_first_free_step_and_one_that_is_not_ready_is_handed_nothing() {
        let agents = || vec![stored("desktop", "Developer", 60_000, 60_000)];
        let others = || {
            vec![
                taken("desktop", "a-task", 2_000),
                taken("desktop", "locked-task", 1_000),
            ]
        };

        let ready = answer(agents(), others(), "laptop", true, 90_000);
        let busy = answer(agents(), others(), "laptop", false, 90_000);

        assert_eq!(ready.0, ["next b-task", "holds b-task"]);
        assert_eq!(
            ready.1,
            ["save new laptop, silent 0 ms", "laptop takes b-task"]
        );
        assert_eq!(busy.0, [""; 0]);
        assert_eq!(busy.1, ["save new laptop, silent 0 ms"]);
    }

    #[test]
    fn an_agent_with_a_step_to_work_is_answered_the_first_it_took_and_is_handed_no_other() {
        let agents = vec![stored("laptop", "Developer", 60_000, 60_000)];
        let assignments = vec![
            taken("laptop", "a-task", 4_000),
            taken("laptop", "c-task", 2_000),
            taken("laptop", "done-task", 1_000),
            taken("laptop", "locked-task", 3_000),
        ];

        let (steps, saved) = answer(agents, assignments, "laptop", true, 90_000);

        assert_eq!(
            steps,
            [
                "next c-task",
                "holds c-task",
                "holds locked-task, which waits",
                "holds a-task",
            ]
        );
        assert_eq!(saved, ["save laptop at 7, silent 0 ms"]);
    }

    #[test]
    fn an_agent_whose_step_waits_keeps_it_as_it_takes_another_and_only_then_leaves_what_is_over() {
        let agents = || vec![stored("laptop", "Developer", 60_000, 60_000)];
        let assignments = || {
            vec![
                taken("laptop", "locked-task", 1_000),
                taken("laptop", "done-task", 2_000),
                taken("laptop", "design-task", 3_000),
            ]
        };

        let ready = answer(agents(), assignments(), "laptop", true, 90_000);
        let busy = answer(agents(), assignments(), "laptop", false, 90_000);

        assert_eq!(
            ready.0,
            [
                "next a-task",
                "holds locked-task, which waits",
                "holds a-task"
            ]
        );
        assert_eq!(
            ready.1,
            [
                "save laptop at 7, silent 0 ms",
                "laptop leaves design-task",
                "laptop leaves done-task",
                "laptop takes a-task",
            ]
        );
        assert_eq!(busy.0, ["holds locked-task, which waits"]);
        assert_eq!(busy.1, ["save laptop at 7, silent 0 ms"]);
    }

    #[test]
    fn a_step_is_taken_from_an_agent_that_serves_its_kind_no_more_which_is_saved_as_it_was_read() {
        let agents = vec![stored("desktop", "Designer", 60_000, 60_000)];
        let assignments = vec![
            taken("desktop", "a-task", 1_000),
            taken("desktop", "b-task", 2_000),
        ];

        let (steps, saved) = answer(agents, assignments, "laptop", true, 90_000);

        assert_eq!(steps, ["next a-task", "holds a-task"]);
        assert_eq!(
            saved,
            [
                "save desktop at 7, silent 30000 ms",
                "save new laptop, silent 0 ms",
                "desktop leaves a-task",
                "laptop takes a-task",
            ]
        );
    }

    // Desktop's lease ends 15 minutes after it last asked. Laptop takes over once it has asked for 5, and not before.
    #[test]
    fn a_dead_agent_s_step_goes_to_one_that_has_asked_for_five_minutes_and_what_waits_stays() {
        let now = 60 * 60_000;
        let ask = |running_since: u64, desktop_asked_at: u64| {
            let agents = vec![
                stored("desktop", "Developer", 0, desktop_asked_at),
                stored("laptop", "Developer", running_since, now - 30_000),
            ];
            let assignments = vec![
                taken("desktop", "a-task", 2_000),
                taken("desktop", "locked-task", 1_000),
            ];

            answer(agents, assignments, "laptop", true, now)
        };

        let taken_over = ask(now - 300_000, now - 900_000);
        let lease_runs = ask(now - 300_000, now - 899_999);
        let not_settled = ask(now - 299_999, now - 900_000);

        assert_eq!(taken_over.0, ["next a-task", "holds a-task"]);
        assert_eq!(
            taken_over.1,
            [
                "save desktop at 7, silent 900000 ms",
                "save laptop at 7, silent 0 ms",
                "desktop leaves a-task",
                "laptop takes a-task",
            ]
        );
        assert_eq!(lease_runs.0, ["next b-task", "holds b-task"]);
        assert_eq!(not_settled.0, ["next b-task", "holds b-task"]);
    }

    #[test]
    fn a_step_that_waited_days_is_still_its_agent_s_and_after_a_silence_too_where_nobody_took_it() {
        let day = 24 * 60 * 60_000;
        let ask = |id: &str, desktop_asked_at: u64| {
            let agents = vec![
                stored("desktop", "Developer", 0, desktop_asked_at),
                stored("laptop", "Developer", 0, 3 * day - 30_000),
            ];
            let assignments = vec![taken("desktop", "a-task", 1_000)];

            answer(agents, assignments, id, true, 3 * day).0
        };

        let another = ask("laptop", 3 * day - 30_000);
        let its_own = ask("desktop", 3 * day - 30_000);
        let its_own_after_a_day = ask("desktop", 2 * day);

        assert_eq!(another, ["next b-task", "holds b-task"]);
        assert_eq!(its_own, ["next a-task", "holds a-task"]);
        assert_eq!(its_own_after_a_day, ["next a-task", "holds a-task"]);
    }

    #[test]
    fn what_an_agent_took_is_free_once_its_place_is_taken_and_the_newcomer_may_have_it() {
        let day = AccountAgents::KEPT_MILLIS;
        let mut agents: Vec<Agent> = (1..AccountAgents::MOST)
            .map(|number| stored(&format!("a-{number:02}"), "Developer", day, day))
            .collect();
        agents.push(stored("silent", "Developer", 1_000, 1_000));
        let assignments = vec![
            taken("a-01", "a-task", 1_000),
            taken("silent", "b-task", 1_000),
            taken("silent", "locked-task", 2_000),
        ];

        let (steps, saved) = answer(agents, assignments, "laptop", true, day + 1_000);

        assert_eq!(steps, ["next b-task", "holds b-task"]);
        assert_eq!(
            saved,
            [
                "forget silent at 7",
                "save new laptop, silent 0 ms",
                "laptop takes b-task",
            ]
        );
    }

    #[test]
    fn a_ready_agent_is_handed_none_where_others_hold_all_it_could_work_and_keeps_what_is_over() {
        let agents = vec![
            stored("desktop", "Developer", 60_000, 60_000),
            stored("laptop", "Developer", 60_000, 60_000),
        ];
        let assignments = vec![
            taken("desktop", "a-task", 1_000),
            taken("desktop", "b-task", 1_000),
            taken("desktop", "c-task", 1_000),
            taken("desktop", "last-task", 1_000),
            taken("laptop", "design-task", 1_000),
        ];

        let (steps, saved) = answer(agents, assignments, "laptop", true, 90_000);

        assert_eq!(steps, [""; 0]);
        assert_eq!(saved, ["save laptop at 7, silent 0 ms"]);
    }
}
