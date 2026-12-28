use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;

use crate::instance::actor::EngineActor;
use crate::instance::open::Open;
use crate::instance::presence::Presence;
use crate::instance::sender::Sender;

// The engine instance's value: the law's state that lives in memory and in no store, a named part for each owner. A host holds it whole between two calls, hands it to the next that takes one and adopts the one that call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    actor: EngineActor,
    open: Open,
    presence: Presence,
    sender: Sender,
}

impl Instance {
    // The value of an engine instance that has only started, with a person before it: the actor that stamps what it commits, and nothing held open. An engine start makes the one a host holds; the proof's hosts start from this where a vector runs no start.
    pub fn new(actor: EngineActor) -> Self {
        Self {
            actor,
            open: Open::new(),
            presence: Presence::new(true),
            sender: Sender::default(),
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

    // The instance under a fresh actor, once its replica has another id: what it stamps from here on is told from what it stamped before.
    pub(crate) fn with_actor(self, actor: EngineActor) -> Self {
        Self { actor, ..self }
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

    // The one form it crosses the door in. It carries no version: no host stores it, so a build reads only what it wrote itself.
    pub fn canonical(&self) -> Canonical {
        let instance = ObjectBuilder::new()
            .str("actor", self.actor.as_str())
            .json("open", self.open.to_json())
            .json("presence", self.presence.to_json())
            .json("sender", self.sender.to_json());
        Canonical::new(&instance.object())
    }

    // The value its form holds, where this build wrote it. Anything else is no instance, and never a new one: an actor that is the server's among it, which no instance bears.
    pub(crate) fn decode(instance: &Json) -> Option<Self> {
        let [
            (first, actor),
            (second, open),
            (third, presence),
            (fourth, sender),
        ] = instance.as_object()?.members()
        else {
            return None;
        };
        let names = [first, second, third, fourth].map(|name| &**name);
        if names != ["actor", "open", "presence", "sender"] {
            return None;
        }

        let actor = Actor::new(actor.as_str()?).ok().and_then(EngineActor::new)?;
        let open = Open::decode(open)?;
        let presence = Presence::decode(presence)?;
        let sender = Sender::decode(sender)?;
        Some(Self {
            actor,
            open,
            presence,
            sender,
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::TreeId;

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
}
