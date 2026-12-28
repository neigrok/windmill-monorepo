use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;

use crate::instance::actor::EngineActor;
use crate::instance::doubts::Doubts;
use crate::instance::live::{Live, LiveFrame};
use crate::instance::open::Open;
use crate::instance::presence::Presence;
use crate::instance::puller::{PullFaults, Puller};
use crate::instance::sender::Sender;
use crate::model::replica_meta::Binding;

// The engine instance's value: the law's state that lives in memory and in no store, a named part for each owner. A host holds it whole between two calls, hands it to the next that takes one and adopts the one that call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    actor: EngineActor,
    open: Open,
    presence: Presence,
    sender: Sender,
    puller: Puller,
    live: Live,
    doubts: Doubts,
}

impl Instance {
    // The value of an engine instance that has only started, with a person before it: the actor that stamps what it commits, and nothing held open. An engine start makes the one a host holds; the proof's hosts start from this where a vector runs no start.
    pub fn new(actor: EngineActor) -> Self {
        Self {
            actor,
            open: Open::new(),
            presence: Presence::new(true),
            sender: Sender::default(),
            puller: Puller::default(),
            live: Live::default(),
            doubts: Doubts::default(),
        }
    }

    pub fn actor(&self) -> &EngineActor {
        &self.actor
    }

    pub fn open(&self) -> &Open {
        &self.open
    }

    pub fn presence(&self) -> &Presence {
        &self.presence
    }

    pub fn sender(&self) -> &Sender {
        &self.sender
    }

    pub fn puller(&self) -> &Puller {
        &self.puller
    }

    pub fn live(&self) -> &Live {
        &self.live
    }

    pub fn doubts(&self) -> &Doubts {
        &self.doubts
    }

    // The instant its host asks for the next pull at: none before the server said hello. The look around that nothing called for is made only while a person is there, and so is the pull of a scope in doubt.
    pub fn pull_due(&self) -> Option<u64> {
        if self.sender.holds_requests() {
            return None;
        }

        let present = self.presence.present();
        let due = self.puller.due().filter(|_| self.puller.is_called() || present);
        let sleeps = self.puller.is_asleep() || self.puller.out().is_some() || !present;
        let doubted = self.doubts.next_due().filter(|_| !sleeps);
        let doubted = doubted.map(|doubted| doubted.max(self.puller.wait().floor()));
        [due, doubted].into_iter().flatten().min()
    }

    // Whether its host keeps a live socket open: while a person is there and the server may be asked, for a set that holds anything. One the replica outlived is closed first, and the next opens in its place.
    pub fn wants_live(&self) -> bool {
        let may_ask = !self.sender.holds_requests() && !self.puller.is_asleep();
        let present = self.presence.present() && !self.live.is_outlived();
        present && may_ask && !self.puller.followable().is_empty()
    }

    // The socket brought into step with the subscription set, and what it is told for that. A scope in doubt is not followed, and one the server just ended is followed again only once the pull that is out for it is answered.
    pub(crate) fn in_step(self, mono: u64) -> (Self, Vec<LiveFrame>) {
        if !self.wants_live() {
            return (self, Vec::new());
        }

        let following = self.live.following();
        let mut wanted = self.puller.followable();
        wanted.retain(|scope| {
            let settled = following.contains(scope) || !self.puller.goes_again(scope);
            settled && !self.doubts.holds(scope)
        });
        let (live, said) = self.live.follow(&wanted);
        let doubts = self.doubts.followed(&live.following(), mono);
        let instance = Self {
            live,
            doubts,
            ..self
        };
        (instance, said)
    }

    // The instance under the binding that stands. Of another it keeps what is this tab's own, and closes the socket that was opened under it.
    pub(crate) fn bound(self, binding: &Binding) -> Self {
        let another = self.puller.binding().is_some_and(|before| before != binding);
        Self {
            live: self.live.bound(binding),
            doubts: match another {
                true => Doubts::default(),
                false => self.doubts,
            },
            puller: self.puller.bound(binding),
            ..self
        }
    }

    // The instance under a fresh actor, once its replica has another id: what it stamps from here on is told from what it stamped before, and every scope is pulled again.
    pub(crate) fn with_actor(self, actor: EngineActor) -> Self {
        Self {
            actor,
            puller: self.puller.wanting_every().with_faults(PullFaults::default()),
            live: self.live.outlived(),
            doubts: Doubts::default(),
            ..self
        }
    }

    pub(crate) fn with_open(self, open: Open) -> Self {
        Self { open, ..self }
    }

    pub(crate) fn with_presence(self, presence: Presence) -> Self {
        Self { presence, ..self }
    }

    pub(crate) fn with_sender(self, sender: Sender) -> Self {
        Self { sender, ..self }
    }

    pub(crate) fn with_puller(self, puller: Puller) -> Self {
        Self { puller, ..self }
    }

    pub(crate) fn with_live(self, live: Live) -> Self {
        Self { live, ..self }
    }

    pub(crate) fn with_doubts(self, doubts: Doubts) -> Self {
        Self { doubts, ..self }
    }

    // The one form it crosses the door in. A puller that wants nothing yet, a socket that is closed and doubts of nothing are left out. It carries no version: no host stores it, so a build reads only what it wrote itself.
    pub fn canonical(&self) -> Canonical {
        let instance = ObjectBuilder::new()
            .str("actor", self.actor.as_str())
            .json("open", self.open.to_json())
            .json("presence", self.presence.to_json())
            .json("sender", self.sender.to_json());
        let instance = match self.puller == Puller::default() {
            true => instance,
            false => instance.json("puller", self.puller.to_json()),
        };
        let instance = match &self.live {
            Live::Closed => instance,
            Live::Open(_) => instance.json("live", self.live.to_json()),
        };
        match self.doubts == Doubts::default() {
            true => Canonical::new(&instance.object()),
            false => Canonical::new(&instance.json("doubts", self.doubts.to_json()).object()),
        }
    }

    // The value its form holds, where this build wrote it. Anything else is no instance, and never a new one: an actor that is the server's among it, which no instance bears.
    pub(crate) fn decode(instance: &Json) -> Option<Self> {
        let members = instance.as_object()?;
        let parts = [
            "actor", "doubts", "live", "open", "presence", "puller", "sender",
        ];
        if !members.holds_only(&parts) {
            return None;
        }

        let actor = members.get("actor")?;
        let actor = Actor::new(actor.as_str()?).ok().and_then(EngineActor::new)?;
        let open = Open::decode(members.get("open")?)?;
        let presence = Presence::decode(members.get("presence")?)?;
        let sender = Sender::decode(members.get("sender")?)?;
        let puller = match members.get("puller") {
            Some(puller) => Puller::decode(puller)?,
            None => Puller::default(),
        };
        let live = match members.get("live") {
            Some(live) => Live::decode(live)?,
            None => Live::Closed,
        };
        let doubts = match members.get("doubts") {
            Some(doubts) => Doubts::decode(doubts)?,
            None => Doubts::default(),
        };
        Some(Self {
            actor,
            open,
            presence,
            sender,
            puller,
            live,
            doubts,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sync_core::id::{ScopeRef, TreeId};

    use super::*;
    use crate::instance::open::{OpenScope, TabId};

    #[test]
    fn an_instance_crosses_in_its_own_form_and_anything_else_is_no_instance() {
        let big = OpenScope::Tree(TreeId::new("b_00000001").unwrap());
        let open = Open::new().with_holder(&big).with_peer(&TabId::new("first tab"), &[big]);
        let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
        let instance = Instance::new(actor).with_open(open);
        let decoded = |instance: &str| Instance::decode(&Json::parse(instance.as_bytes()).unwrap());

        let crossed = instance.canonical();
        assert_eq!(
            crossed.as_str(),
            concat!(
                r#"{"actor":"r_bbbbbbbbbbbb","open":{"held":[{"holders":1,"scope":"tree/b_00000001"}],"#,
                r#""peers":[{"scopes":["tree/b_00000001"],"tab":"first tab"}]},"presence":{"present":true},"#,
                r#""sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
            )
        );
        assert_eq!(decoded(crossed.as_str()), Some(instance));

        let alone = Instance::new(actor).with_presence(Presence::new(false));
        let crossed_alone = alone.canonical();
        assert_eq!(
            crossed_alone.as_str(),
            concat!(
                r#"{"actor":"r_bbbbbbbbbbbb","open":{"held":[],"peers":[]},"presence":{"present":false},"#,
                r#""sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
            )
        );
        assert_eq!(decoded(crossed_alone.as_str()), Some(alone));

        // Nothing stands for a new instance: not an empty object, not one without its actor or with an actor that is none or the server's, not one without a part, not a part this build does not hold or one under another name, not another value.
        let open = r#""open":{"held":[],"peers":[]}"#;
        let present = r#""presence":{"present":true}"#;
        let idle = r#""sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}"#;
        let actor = r#""actor":"r_aaaaaaaaaaaa""#;
        assert!(decoded(&format!("{{{actor},{open},{present},{idle}}}")).is_some());
        let no_instances = [
            "{}".to_string(),
            "null".to_string(),
            format!("{{{open},{present},{idle}}}"),
            format!(r#"{{"actor":"",{open},{present},{idle}}}"#),
            format!(r#"{{"actor":"srv",{open},{present},{idle}}}"#),
            format!("{{{actor},{open},{idle}}}"),
            format!("{{{actor},{open},{present}}}"),
            format!(r#"{{{actor},{open},{present},{idle},"puller":"idle"}}"#),
            format!(r#"{{{actor},"opened":{{"held":[],"peers":[]}},{present},{idle}}}"#),
            format!(r#"{{"agent":"r_aaaaaaaaaaaa",{open},{present},{idle}}}"#),
            format!(r#"{{{actor},{open},"presence":{{"present":"yes"}},{idle}}}"#),
            format!(r#"{{{actor},{open},"presence":{{"visible":true}},{idle}}}"#),
            format!(r#"{{{actor},{open},{present},"sender":"idle"}}"#),
        ];
        for no_instance in no_instances {
            assert_eq!(decoded(&no_instance), None, "{no_instance}");
        }
    }

    // A socket that is open and has begun to follow a tree, and one more tree the server ended where the replica knows better.
    #[test]
    fn an_instance_crosses_with_what_its_socket_follows_and_what_is_doubted() {
        let binding =
            r#"{"account":"John Doe","handle":"rp_000000000000000000000000000000b1"}"#.as_bytes();
        let binding = Binding::decode(&Json::parse(binding).unwrap()).unwrap();
        let there = ScopeRef::new("tree/b_00000001").unwrap();
        let doubted = ScopeRef::new("tree/b_00000002").unwrap();
        let (live, _) = Live::opened(binding).follow(&BTreeSet::from([there]));
        let doubts = Doubts::default().followed(&live.following(), 3);
        let doubts = doubts.ended(&doubted, 4, [128, 0, 0, 0, 0, 0, 0, 0]);
        let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
        let instance = Instance::new(actor).with_live(live.outlived()).with_doubts(doubts);

        let crossed = instance.canonical();

        assert_eq!(
            crossed.as_str(),
            concat!(
                r#"{"actor":"r_bbbbbbbbbbbb","#,
                r#""doubts":[{"followedSince":3,"scope":"tree/b_00000001","slept":0,"standing":false},"#,
                r#"{"due":504,"scope":"tree/b_00000002","slept":1,"standing":true}],"#,
                r#""live":{"binding":{"account":"John Doe","handle":"rp_000000000000000000000000000000b1"},"#,
                r#""following":["tree/b_00000001"],"outlived":true},"#,
                r#""open":{"held":[],"peers":[]},"presence":{"present":true},"#,
                r#""sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
            )
        );
        let read = Instance::decode(&Json::parse(crossed.as_str().as_bytes()).unwrap());
        assert_eq!(read, Some(instance));
    }
}
