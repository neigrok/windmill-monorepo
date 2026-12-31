use std::collections::BTreeMap;

use crate::errors::{AgentRefusal, ServedKindsError, TextError};
use crate::folders::Folders;
use crate::ids::{AccountId, AgentId, FolderId, Version};
use crate::records::Kind;
use crate::time::EpochMillis;
use crate::values::{AgentLabel, KindLabel, NameKey};

// What an agent serves: the kinds of these names, in the roadmaps of one folder. Two spellings of one name are one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServedKinds {
    folder: FolderId,
    names: BTreeMap<NameKey, KindLabel>,
}

impl ServedKinds {
    // As many as a legend holds.
    pub const MOST: usize = 6;

    pub fn new(folder: FolderId, names: &[&str]) -> Result<ServedKinds, ServedKindsError> {
        if !(1..=ServedKinds::MOST).contains(&names.len()) {
            return Err(ServedKindsError::Count {
                most: ServedKinds::MOST,
            });
        }

        let mut served = BTreeMap::new();
        for (index, name) in names.iter().enumerate() {
            let label =
                KindLabel::new(name).map_err(|error| ServedKindsError::Name { index, error })?;
            let key = NameKey::new(name);
            if key.is_blank() {
                return Err(ServedKindsError::Name {
                    index,
                    error: TextError::Blank,
                });
            }
            served.entry(key).or_insert(label);
        }

        Ok(ServedKinds {
            folder,
            names: served,
        })
    }

    pub fn folder(&self) -> FolderId {
        self.folder
    }

    pub fn names(&self) -> Vec<&str> {
        self.names.values().map(KindLabel::as_str).collect()
    }

    // By the kind's label and never by its id, which can say anything.
    pub fn includes(&self, kind: &Kind) -> bool {
        self.names.contains_key(&NameKey::new(kind.label()))
    }
}

// An agent as its runner sends it with every request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentAgent {
    id: AgentId,
    name: AgentLabel,
    served: ServedKinds,
}

impl SentAgent {
    pub fn new(id: AgentId, name: AgentLabel, served: ServedKinds) -> SentAgent {
        SentAgent { id, name, served }
    }

    pub fn id(&self) -> &AgentId {
        &self.id
    }

    pub fn name(&self) -> &AgentLabel {
        &self.name
    }

    pub fn served(&self) -> &ServedKinds {
        &self.served
    }
}

// An account's agent: what its runner last sent, and the lease until whose end it counts as running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    owner: AccountId,
    sent: SentAgent,
    running_since: EpochMillis,
    lease_ends_at: EpochMillis,
    version: Option<Version>,
}

impl Agent {
    pub const LEASE_MILLIS: u64 = 15 * 60_000;
    // An agent that asks again after so long, or longer, has begun to run anew.
    pub const SILENCE_MILLIS: u64 = 2 * 60_000;
    // In so long, the others that fell silent with it, as on a Mac that slept, have had time to ask again.
    pub const SETTLED_MILLIS: u64 = 5 * 60_000;

    // As its first request makes it, which no store holds yet.
    pub fn new(owner: AccountId, sent: SentAgent, now: EpochMillis) -> Agent {
        Agent {
            owner,
            sent,
            running_since: now,
            lease_ends_at: EpochMillis::new(now.millis() + Agent::LEASE_MILLIS),
            version: None,
        }
    }

    pub fn stored(
        owner: AccountId,
        sent: SentAgent,
        running_since: EpochMillis,
        lease_ends_at: EpochMillis,
        version: Version,
    ) -> Agent {
        Agent {
            owner,
            sent,
            running_since,
            lease_ends_at,
            version: Some(version),
        }
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn id(&self) -> &AgentId {
        self.sent.id()
    }

    pub fn name(&self) -> &AgentLabel {
        self.sent.name()
    }

    pub fn served(&self) -> &ServedKinds {
        self.sent.served()
    }

    pub fn running_since(&self) -> EpochMillis {
        self.running_since
    }

    pub fn lease_ends_at(&self) -> EpochMillis {
        self.lease_ends_at
    }

    // None until a store holds it.
    pub fn version(&self) -> Option<Version> {
        self.version
    }

    // How long ago it last asked, which its lease tells: every request renews it.
    pub fn silent_millis(&self, now: EpochMillis) -> u64 {
        let asked_at = self.lease_ends_at.millis().saturating_sub(Agent::LEASE_MILLIS);

        now.millis().saturating_sub(asked_at)
    }

    pub fn is_running(&self, now: EpochMillis) -> bool {
        now < self.lease_ends_at
    }

    // Whether it has asked for long enough to tell a dead agent from one that was silent together with it.
    pub fn is_settled(&self, now: EpochMillis) -> bool {
        now.millis().saturating_sub(self.running_since.millis()) >= Agent::SETTLED_MILLIS
    }

    // The same agent as its runner sends it now, its lease renewed.
    pub fn renew(self, sent: SentAgent, now: EpochMillis) -> Agent {
        let went_silent = self.silent_millis(now) >= Agent::SILENCE_MILLIS;
        let running_since = if went_silent { now } else { self.running_since };

        Agent {
            sent,
            running_since,
            lease_ends_at: EpochMillis::new(now.millis() + Agent::LEASE_MILLIS),
            ..self
        }
    }
}

// What a request makes of an account's agents: the one that asks, made or renewed, and those whose places it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedAgent {
    agent: Agent,
    replaced: Vec<Agent>,
    asked_at: EpochMillis,
}

impl AskedAgent {
    pub fn new(agent: Agent, replaced: Vec<Agent>, asked_at: EpochMillis) -> AskedAgent {
        AskedAgent {
            agent,
            replaced,
            asked_at,
        }
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    pub fn replaced(&self) -> &[Agent] {
        &self.replaced
    }

    pub fn asked_at(&self) -> EpochMillis {
        self.asked_at
    }

    pub fn replaces(&self, id: &AgentId) -> bool {
        self.replaced.iter().any(|agent| agent.id() == id)
    }

    // Whether it may have a step that the other still holds: it has the other's place, or the other is dead.
    pub fn may_take_over(&self, other: &Agent) -> bool {
        let is_dead = !other.is_running(self.asked_at);

        self.replaces(other.id()) || (is_dead && self.agent.is_settled(self.asked_at))
    }
}

// The agents of one account: `MOST`, where one more takes the place of the longest silent once that is a day.
pub struct AccountAgents {
    owner: AccountId,
    agents: BTreeMap<AgentId, Agent>,
}

impl AccountAgents {
    pub const MOST: usize = 50;
    pub const KEPT_MILLIS: u64 = 24 * 60 * 60_000;

    pub fn new(owner: AccountId, agents: Vec<Agent>) -> AccountAgents {
        AccountAgents {
            owner,
            agents: agents.into_iter().map(|agent| (agent.id().clone(), agent)).collect(),
        }
    }

    pub fn find(&self, id: &AgentId) -> Option<&Agent> {
        self.agents.get(id)
    }

    // A request makes its agent or changes it, and renews its lease.
    pub fn ask(
        &self,
        folders: &Folders,
        sent: SentAgent,
        now: EpochMillis,
    ) -> Result<AskedAgent, AgentRefusal> {
        let folder = sent.served().folder();
        if folders.read_as(folder).is_none() {
            return Err(AgentRefusal::FolderGone { folder });
        }

        if let Some(agent) = self.agents.get(sent.id()) {
            let renewed = agent.clone().renew(sent, now);
            return Ok(AskedAgent::new(renewed, Vec::new(), now));
        }

        let mut replaced = Vec::new();
        let mut longest_silent: Vec<&Agent> = self.agents.values().collect();
        longest_silent.sort_by_key(|agent| agent.lease_ends_at());
        let over = (self.agents.len() + 1).saturating_sub(AccountAgents::MOST);
        for agent in longest_silent.into_iter().take(over) {
            let silent = agent.silent_millis(now);
            if silent < AccountAgents::KEPT_MILLIS {
                return Err(AgentRefusal::Full {
                    most: AccountAgents::MOST,
                    wait_millis: AccountAgents::KEPT_MILLIS - silent,
                });
            }
            replaced.push(agent.clone());
        }

        let made = Agent::new(self.owner.clone(), sent, now);
        Ok(AskedAgent::new(made, replaced, now))
    }
}

#[cfg(test)]
mod tests {
    use crate::folders::{Folder, FolderName};
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    fn hours(count: u64) -> u64 {
        count * 60 * 60_000
    }

    fn at(millis: u64) -> EpochMillis {
        EpochMillis::new(millis)
    }

    fn john() -> AccountId {
        AccountId::new("john-doe")
    }

    fn folder_id(number: u64) -> FolderId {
        FolderId::new(&format!("f_{number:016}")).unwrap()
    }

    // Folders 1 and 2.
    fn folders() -> Folders {
        let folder = |number: u64, name: &str| {
            let born = RecordStamp::Minted(Stamp::new(1000 * number, 0, "r_aaaaaaaaaaaa"));
            Folder::new(folder_id(number), born, FolderName::new(name))
        };

        Folders::new(vec![folder(1, "Big folder"), folder(2, "Small folder")]).unwrap()
    }

    fn sent(id: &str, name: &str, folder: u64, kinds: &[&str]) -> SentAgent {
        SentAgent::new(
            AgentId::new(id).unwrap(),
            AgentLabel::new(name).unwrap(),
            ServedKinds::new(folder_id(folder), kinds).unwrap(),
        )
    }

    // An agent of John Doe's that serves folder 1 and last asked at `asked_at`, stored at version 7.
    fn stored(id: &str, running_since: u64, asked_at: u64) -> Agent {
        Agent::stored(
            john(),
            sent(id, "Big laptop", 1, &["Developer"]),
            at(running_since),
            at(asked_at + Agent::LEASE_MILLIS),
            Version::new(7),
        )
    }

    // Agents `a-00`, `a-01` and so on, each asking a minute after the one before, the first at hour 1.
    fn asked_in_turn(count: u64) -> Vec<Agent> {
        (0..count)
            .map(|number| {
                let asked_at = hours(1) + number * 60_000;
                stored(&format!("a-{number:02}"), asked_at, asked_at)
            })
            .collect()
    }

    // Who asked, and whose places it took.
    fn ids(asked: &AskedAgent) -> (&str, Vec<&str>) {
        let replaced = asked.replaced().iter().map(|agent| agent.id().as_str());

        (asked.agent().id().as_str(), replaced.collect())
    }

    #[test]
    fn an_agent_serves_1_to_6_kinds_each_named_as_a_legend_could_and_once_however_spelled() {
        let served = |names: &[&str]| {
            ServedKinds::new(folder_id(1), names)
                .map(|served| served.names().join(", "))
                .map_err(|error| error.to_string())
        };

        let answers = [
            served(&["Owner", "Developer", " developer "]),
            served(&["1", "2", "3", "4", "5", "6"]),
            served(&["1", "2", "3", "4", "5", "6", "7"]),
            served(&[]),
            served(&["Developer", "\u{a0}"]),
            served(&["Developer\0"]),
            served(&["A name of 25 characters.."]),
        ];

        assert_eq!(
            answers,
            [
                Ok("Developer, Owner".to_owned()),
                Ok("1, 2, 3, 4, 5, 6".to_owned()),
                Err("an agent serves 1 to 6 kinds".to_owned()),
                Err("an agent serves 1 to 6 kinds".to_owned()),
                Err("the name of kind 1 holds nothing but white space".to_owned()),
                Err("the name of kind 0 holds a NUL character".to_owned()),
                Err("the name of kind 0 is 25 characters, 1 over the 24 cap".to_owned()),
            ]
        );
    }

    #[test]
    fn a_first_request_makes_the_agent_and_a_later_one_changes_it_and_renews_its_lease() {
        let first = sent("laptop", "Big laptop", 1, &["Developer"]);
        let second = sent("laptop", "Small laptop", 2, &["Designer"]);
        let held = stored("laptop", 1_000, 60_000);

        let nobody = AccountAgents::new(john(), vec![]);
        let made = nobody.ask(&folders(), first.clone(), at(5_000)).unwrap();
        let laptop = AccountAgents::new(john(), vec![held]);
        let changed = laptop.ask(&folders(), second.clone(), at(90_000)).unwrap();

        let new = Agent::new(john(), first, at(5_000));
        let renewed = Agent::stored(
            john(),
            second,
            at(1_000),
            at(90_000 + 15 * 60_000),
            Version::new(7),
        );
        assert_eq!(made, AskedAgent::new(new, vec![], at(5_000)));
        assert_eq!(changed, AskedAgent::new(renewed, vec![], at(90_000)));
    }

    #[test]
    fn an_agent_runs_since_its_first_request_after_two_minutes_or_more_of_silence() {
        let running_since = [60_000, 179_999, 180_000, hours(90)].map(|now| {
            let agent = stored("laptop", 1_000, 60_000);
            let same = sent("laptop", "Big laptop", 1, &["Developer"]);
            agent.renew(same, at(now)).running_since()
        });

        assert_eq!(
            running_since,
            [at(1_000), at(1_000), at(180_000), at(hours(90))]
        );
    }

    #[test]
    fn a_request_for_a_folder_that_is_gone_is_refused_whether_the_agent_is_new_or_not() {
        let agents = AccountAgents::new(john(), vec![stored("laptop", 1_000, 1_000)]);

        let refusals = ["laptop", "desktop"].map(|id| {
            let lost = sent(id, "Big laptop", 3, &["Developer"]);
            agents.ask(&folders(), lost, at(2_000)).unwrap_err()
        });

        let gone = AgentRefusal::FolderGone {
            folder: folder_id(3),
        };
        assert_eq!(refusals, [gone.clone(), gone]);
    }

    #[test]
    fn a_51st_agent_is_refused_until_the_longest_silent_has_been_so_for_a_day_and_then_replaces_it()
    {
        let full = AccountAgents::new(john(), asked_in_turn(50));
        let one_more = |now: u64| {
            let newcomer = sent("newcomer", "Big laptop", 1, &["Developer"]);
            full.ask(&folders(), newcomer, at(now))
        };

        let early = [hours(2), hours(25) - 1].map(|now| one_more(now).unwrap_err());
        let on_time = one_more(hours(25)).unwrap();
        let known = full
            .ask(
                &folders(),
                sent("a-07", "Big laptop", 1, &["Developer"]),
                at(hours(2)),
            )
            .unwrap();

        let refused = |wait_millis: u64| AgentRefusal::Full {
            most: 50,
            wait_millis,
        };
        assert_eq!(early, [refused(hours(23)), refused(1)]);
        assert_eq!(ids(&on_time), ("newcomer", vec!["a-00"]));
        assert_eq!(ids(&known), ("a-07", vec![]));
    }

    #[test]
    fn the_agent_replaced_is_the_one_that_asked_longest_ago_not_the_first_by_id_or_the_first_to_run()
     {
        let mut agents = asked_in_turn(48);
        agents.push(stored("0-running-for-long", 0, hours(20)));
        agents.push(stored("z-silent", hours(1) - 90_000, hours(1) - 60_000));
        let full = AccountAgents::new(john(), agents);
        let newcomer = sent("newcomer", "Big laptop", 1, &["Developer"]);

        let asked = full.ask(&folders(), newcomer, at(hours(25) - 60_000)).unwrap();

        assert_eq!(ids(&asked), ("newcomer", vec!["z-silent"]));
    }

    #[test]
    fn an_account_found_past_its_most_gives_up_as_many_of_the_longest_silent_as_one_more_needs() {
        let past = AccountAgents::new(john(), asked_in_turn(52));
        let newcomer = sent("newcomer", "Big laptop", 1, &["Developer"]);

        let asked = past.ask(&folders(), newcomer, at(hours(90))).unwrap();

        assert_eq!(ids(&asked), ("newcomer", vec!["a-00", "a-01", "a-02"]));
    }

    #[test]
    fn an_account_with_a_place_left_takes_one_more_and_keeps_the_silent() {
        let agents = AccountAgents::new(john(), asked_in_turn(49));
        let newcomer = sent("newcomer", "Big laptop", 1, &["Developer"]);

        let asked = agents.ask(&folders(), newcomer, at(hours(90))).unwrap();

        assert_eq!(ids(&asked), ("newcomer", vec![]));
    }
}
