use sync_core::errors::StampError;
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::{ACCOUNT_ID_BYTES, ByteCount};
use sync_core::number::Number;
use sync_core::stamp::{Actor, Stamp};

use crate::clock::ClockReading;
use crate::errors::Refusal;
use crate::model::intent::Intent;
use crate::model::outbox_entry::Lineage;
use crate::model::replica_meta::Binding;
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::store::key::Handle;

// The head of a write: the active replica that writes, as its record stood at the gate, under the binding the write was planned under, with the actor that stamps it and its one moment. It is made here and nowhere else, so a product's function and the commit that follows it pass the same gate.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    active: ReplicaMeta,
    actor: Actor,
    now: u64,
}

impl Head {
    // The gate of the law's commit. A store that holds no replica that writes is not writable, whatever was planned; a write planned under another binding than the active replica's lands nothing, and one planned under none was planned while no binding stood.
    pub fn new(
        replicas: &Replicas,
        planned: Option<&Binding>,
        actor: Actor,
        moment: &ClockReading,
    ) -> Result<Self, Refusal> {
        let Some(active) = replicas.active() else {
            return Err(Refusal::NotWritable);
        };
        if planned != Some(&active.binding()) {
            return Err(Refusal::ReplicaChanged);
        }

        // The law's physical now: the device's wall clock moved by what the replica knows of the server's. It is held to the times the wire carries: no earlier than zero, and no later than the last safe count. The moment's other two clocks tell a jump of the wall clock, which is the sender's to read and not the gate's.
        let offset = active.server_offset().server_offset_ms();
        let now = moment.wall().saturating_add_signed(offset).min(Number::MAX_SAFE_COUNT);

        Ok(Self {
            active: active.clone(),
            actor,
            now,
        })
    }

    // The id of the replica the write goes to.
    pub fn replica(&self) -> &ReplicaId {
        self.active.replica()
    }

    // The handle every key of that replica stands under.
    pub fn handle(&self) -> &Handle {
        self.active.handle()
    }

    pub fn actor(&self) -> &Actor {
        &self.actor
    }

    pub fn now(&self) -> u64 {
        self.now
    }

    // Whose work a write under it is: the account's the replica is bound to, and nobody's yet in a replica nobody is signed in to.
    pub fn lineage(&self) -> Lineage {
        match self.active.state() {
            ReplicaState::Bound(account) | ReplicaState::Dormant(account) => {
                Lineage::Account(account.clone())
            }
            ReplicaState::Anon => Lineage::Anon,
        }
    }

    // The bytes of the push of its replica that carries an intent alone, at its widest: the intent's number and the acknowledgement beside it at the last safe count, under the replica's account, and under the longest an account may be where nobody is signed in, who may sign in before it is pushed.
    pub fn widest_alone(&self, intent: &Intent) -> ByteCount {
        let longest_account = "a".repeat(ACCOUNT_ID_BYTES.get());
        let account = match self.active.state() {
            ReplicaState::Bound(account) | ReplicaState::Dormant(account) => account.as_str(),
            ReplicaState::Anon => longest_account.as_str(),
        };
        let widest = Number::MAX_SAFE_COUNT;

        let intents = [intent.to_json(Some(widest))];
        let push = ObjectBuilder::new()
            .str("replica", self.active.replica().as_str())
            .str("account", account)
            .count("ackThrough", widest)
            .json("intents", Json::Array(Box::new(intents)));

        ByteCount::new(Canonical::new(&push.object()).as_str().len())
    }

    // The stamp of a write under it: the replica's clock, moved past the highest stamp it has seen, ticked at the write's one moment. It moves nothing: the clock is written back by what accepts the write.
    pub fn stamp(&self) -> Result<Stamp, StampError> {
        let mut clock = self.active.clock(self.actor)?;
        clock.tick(self.now)
    }

    // The replica's record once a write under the stamp is accepted, for the batch that accepts it. The head stays what the gate answered.
    pub fn accepted(&self, stamp: &Stamp) -> ReplicaMeta {
        self.active.clone().with_clock_at(stamp)
    }

    // The form a host reads it in, to hand a product's function what the law lends it.
    pub fn canonical(&self) -> Canonical {
        let head = ObjectBuilder::new()
            .str("actor", self.actor.as_str())
            .json("binding", self.active.binding().to_json())
            .count("now", self.now)
            .str("replica", self.active.replica().as_str());
        Canonical::new(&head.object())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;
    use crate::model::replica_meta::ReplicaMeta;
    use crate::store::key::Handle;

    // A replica's meta under the handle of the id it was created with: the id it has now, its state with its account, and the offset it knows of the server's clock.
    fn meta(created_as: &str, replica: &str, state_and_account: &str, offset: i64) -> ReplicaMeta {
        let handle = Handle::new(&ReplicaId::new(created_as).unwrap());
        let meta = format!(
            r#"{{"replica":"{replica}",{state_and_account},"nextN":1,
                "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":{offset},
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}"#
        );
        ReplicaMeta::new(handle, &Json::parse(meta.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn a_write_passes_the_gate_under_the_binding_it_was_planned_under_and_under_no_other() {
        let actor = Actor::new("r_aaaaaaaaaaaa").unwrap();
        let moment = ClockReading::new(5000, 100, "first boot");
        // John's replica was re-identified since it was created, and Jane's lies dormant beside it.
        let john = meta(
            "rp_00000000000000000000000000000001",
            "rp_00000000000000000000000000000003",
            r#""state":"bound","account":"John""#,
            -2000,
        );
        let jane = meta(
            "rp_00000000000000000000000000000002",
            "rp_00000000000000000000000000000002",
            r#""state":"dormant","account":"Jane""#,
            0,
        );
        let replicas = Replicas::new(vec![jane.clone(), john.clone()]);

        let head = Head::new(&replicas, Some(&john.binding()), actor, &moment).unwrap();

        assert_eq!(
            head.canonical().as_str(),
            concat!(
                r#"{"actor":"r_aaaaaaaaaaaa","binding":{"account":"John","handle":"rp_00000000000000000000000000000001"},"#,
                r#""now":3000,"replica":"rp_00000000000000000000000000000003"}"#
            )
        );

        // Planned before a sign-in bound the replica in place, under the account of another, under John's account in another replica, or under the dormant replica: each is another binding than the active replica's.
        let planned =
            |binding: &str| Binding::decode(&Json::parse(binding.as_bytes()).unwrap()).unwrap();
        let before_sign_in = planned(r#"{"handle":"rp_00000000000000000000000000000001"}"#);
        let as_jane =
            planned(r#"{"account":"Jane","handle":"rp_00000000000000000000000000000001"}"#);
        let johns_elsewhere =
            planned(r#"{"account":"John","handle":"rp_00000000000000000000000000000004"}"#);
        for other in [before_sign_in, as_jane, johns_elsewhere, jane.binding()] {
            let turned_away = Head::new(&replicas, Some(&other), actor, &moment);
            assert_eq!(turned_away, Err(Refusal::ReplicaChanged));
        }
        // The handle is half of a binding while nobody is signed in too: nobody's replica is not another replica of nobody.
        let nobodys = "rp_00000000000000000000000000000005";
        let signed_out = Replicas::new(vec![meta(nobodys, nobodys, r#""state":"anon""#, 0)]);
        let nobodys_elsewhere = planned(r#"{"handle":"rp_00000000000000000000000000000004"}"#);
        let turned_away = Head::new(&signed_out, Some(&nobodys_elsewhere), actor, &moment);
        assert_eq!(turned_away, Err(Refusal::ReplicaChanged));

        // Planned under none, while no binding stood: a replica has become active since.
        let planned_under_none = Head::new(&replicas, None, actor, &moment);
        assert_eq!(planned_under_none, Err(Refusal::ReplicaChanged));

        // A store of no replica that writes is not writable, whatever was planned: a dormant one alone, or none, and there also a write planned under none, as the store answers its binding.
        let dormant_alone = Replicas::new(vec![jane.clone()]);
        let under_the_dormant = Head::new(&dormant_alone, Some(&jane.binding()), actor, &moment);
        assert_eq!(under_the_dormant, Err(Refusal::NotWritable));

        let no_replica = Replicas::new(Vec::new());
        let under_johns = Head::new(&no_replica, Some(&john.binding()), actor, &moment);
        assert_eq!(under_johns, Err(Refusal::NotWritable));
        let under_none = Head::new(&no_replica, None, actor, &moment);
        assert_eq!(under_none, Err(Refusal::NotWritable));
    }

    #[test]
    fn now_is_the_wall_clock_moved_by_the_servers_offset_and_stays_a_time_the_wire_carries() {
        let actor = Actor::new("r_aaaaaaaaaaaa").unwrap();
        let replica = "rp_00000000000000000000000000000001";
        let now = |wall: u64, offset: i64| {
            let anon = meta(replica, replica, r#""state":"anon""#, offset);
            let binding = anon.binding();
            let moment = ClockReading::new(wall, 100, "first boot");
            Head::new(&Replicas::new(vec![anon]), Some(&binding), actor, &moment).unwrap().now()
        };

        assert_eq!(now(5000, 250), 5250);
        assert_eq!(now(5000, -250), 4750);
        // An offset that would carry the clock before its zero, or past the last safe count, leaves it at that end.
        assert_eq!(now(1000, -2000), 0);
        assert_eq!(now(9_007_199_254_740_000, 5000), 9_007_199_254_740_991);
    }
}
