use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;

use crate::instance::open::Open;

// The engine instance's value: the law's state that lives in memory and in no store, a named part for each owner. A host holds it whole between two calls, hands it to the next that takes one and adopts the one that call answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    actor: Actor,
    open: Open,
}

impl Instance {
    // The value of an engine instance that has only started: the actor that stamps what it commits, and nothing held open.
    pub fn new(actor: Actor) -> Self {
        Self {
            actor,
            open: Open::new(),
        }
    }

    pub fn actor(&self) -> &Actor {
        &self.actor
    }

    pub fn open(&self) -> &Open {
        &self.open
    }

    pub(crate) fn with_open(self, open: Open) -> Self {
        Self { open, ..self }
    }

    // The one form it crosses the door in. It carries no version: no host stores it, so a build reads only what it wrote itself.
    pub fn canonical(&self) -> Canonical {
        let instance = ObjectBuilder::new()
            .str("actor", self.actor.as_str())
            .json("open", self.open.to_json());
        Canonical::new(&instance.object())
    }

    // The value its form holds, where this build wrote it. Anything else is no instance, and never a new one.
    pub(crate) fn decode(instance: &Json) -> Option<Self> {
        let [(first, actor), (second, open)] = instance.as_object()?.members() else {
            return None;
        };
        if &**first != "actor" || &**second != "open" {
            return None;
        }

        let actor = Actor::new(actor.as_str()?).ok()?;
        let open = Open::decode(open)?;
        Some(Self { actor, open })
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
        let actor = Actor::new("r_bbbbbbbbbbbb").unwrap();
        let instance = Instance::new(actor).with_open(open);
        let decoded = |instance: &str| Instance::decode(&Json::parse(instance.as_bytes()).unwrap());

        let crossed = instance.canonical();
        assert_eq!(
            crossed.as_str(),
            concat!(
                r#"{"actor":"r_bbbbbbbbbbbb","open":{"held":[{"holders":1,"scope":"tree/b_00000001"}],"#,
                r#""peers":[{"scopes":["tree/b_00000001"],"tab":"first tab"}]}}"#
            )
        );
        assert_eq!(decoded(crossed.as_str()), Some(instance));
        assert_eq!(
            Instance::new(actor).canonical().as_str(),
            r#"{"actor":"r_bbbbbbbbbbbb","open":{"held":[],"peers":[]}}"#
        );

        // Nothing stands for a new instance: not an empty object, not one without its actor or with an actor that is none, not a part this build does not hold or one under another name, not another value.
        assert_eq!(decoded("{}"), None);
        assert_eq!(decoded("null"), None);
        assert_eq!(decoded(r#"{"open":{"held":[],"peers":[]}}"#), None);
        assert_eq!(
            decoded(r#"{"actor":"","open":{"held":[],"peers":[]}}"#),
            None
        );
        assert_eq!(
            decoded(r#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"live":"closed"}"#),
            None
        );
        assert_eq!(
            decoded(r#"{"actor":"r_aaaaaaaaaaaa","opened":{"held":[],"peers":[]}}"#),
            None
        );
        assert_eq!(
            decoded(r#"{"agent":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]}}"#),
            None
        );
    }
}
