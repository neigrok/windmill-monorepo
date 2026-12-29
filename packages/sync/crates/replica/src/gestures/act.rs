use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::json::{Json, Object};

use crate::errors::FrameFault;
use crate::gestures::gesture::{Gesture, SaidChange};
use crate::model::references::RecordName;

// An ordered act: gestures of one or more scopes committed as one, each over what those before it leave, under one gesture id and one hold. The act so far is the same value with the gestures its product returned so far, and is what they are read through.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Act {
    hold: bool,
    gesture_id: Option<GestureId>,
    // The ids its product was given for the records it creates, each with the scope it was given in.
    given: Vec<(ScopeRef, RecordName)>,
    gestures: Vec<Gesture<SaidChange>>,
}

impl Act {
    // An act of no gesture yet. Whether it holds is said before its first: every segment is held where one is.
    pub fn new(hold: bool, gesture_id: Option<GestureId>) -> Self {
        Self {
            hold,
            gesture_id,
            given: Vec::new(),
            gestures: Vec::new(),
        }
    }

    // An act from its arguments: whether it holds, the id its product gave it, the ids given for the records it creates, and its gestures in order, each a scope, changes and opts as a commit has them.
    pub fn decode(registry: &Registry, members: &Object) -> Result<Self, FrameFault> {
        let shape = FrameFault::shape;
        let hold = match members.get("hold") {
            Some(hold) => hold.as_bool().ok_or(shape("args.hold", "true or false"))?,
            None => false,
        };
        let gesture_id = match members.get("gestureId") {
            Some(id) => {
                let id = id.as_str().ok_or(shape("args.gestureId", "a gesture id"))?;
                Some(GestureId::new(id))
            }
            None => None,
        };

        let no_given = shape("args.given", "ids, each a scope, a type and an id");
        let listed = match members.get("given") {
            Some(given) => given.as_array().ok_or(no_given.clone())?,
            None => &[],
        };
        let mut act = Self::new(hold, gesture_id);
        for given in listed {
            let members = given.as_object().filter(|said| said.holds_only(&["id", "scope", "t"]));
            let members = members.ok_or(no_given.clone())?;

            let scope = members.get("scope").and_then(Json::as_str);
            let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
            let type_name = members.get("t").and_then(Json::as_str);
            let id = members.get("id").and_then(|id| RecordId::new(id).ok());
            let (Some(scope), Some(type_name), Some(id)) = (scope, type_name, id) else {
                return Err(no_given);
            };
            act = act.with_given(scope, RecordName::new(type_name, id));
        }

        let no_gestures = shape("args.gestures", "each a scope, its changes and its opts");
        let gestures = members.get("gestures").and_then(Json::as_array);
        for gesture in gestures.ok_or(no_gestures.clone())? {
            let read = ["changes", "opts", "scope"];
            let members = gesture.as_object().filter(|members| members.holds_only(&read));
            let members = members.ok_or(no_gestures.clone())?;

            let gesture = Gesture::decode(
                registry,
                members.get("scope"),
                members.get("changes"),
                members.get("opts"),
            )?;
            act = act.with_gesture(gesture)?;
        }

        Ok(act)
    }

    // The act once its product was given an id for a record it is to create in a scope.
    pub fn with_given(mut self, scope: ScopeRef, name: RecordName) -> Self {
        self.given.push((scope, name));
        self
    }

    // The act once its product returned one more gesture. The hold and the id are the act's: a gesture that holds in an act that does not, or that names itself, says one of them twice.
    pub fn with_gesture(mut self, gesture: Gesture<SaidChange>) -> Result<Self, FrameFault> {
        if gesture.gesture_id().is_some() {
            return Err(FrameFault::shape(
                "args.opts.gestureId",
                "no id on an act's gesture: the act names them all",
            ));
        }
        if gesture.hold() && !self.hold {
            return Err(FrameFault::shape(
                "args.opts.hold",
                "a hold on an act's gesture only where the act holds",
            ));
        }

        if self.hold && !gesture.let_go().is_empty() {
            return Err(FrameFault::shape(
                "args.opts.letGo",
                "none in an act an Undo may take back",
            ));
        }

        self.gestures.push(gesture.with_hold(self.hold));
        Ok(self)
    }

    pub fn hold(&self) -> bool {
        self.hold
    }

    // The id its product gave it; none where its host mints one.
    pub fn gesture_id(&self) -> Option<&GestureId> {
        self.gesture_id.as_ref()
    }

    pub fn given(&self) -> &[(ScopeRef, RecordName)] {
        &self.given
    }

    pub fn gestures(&self) -> &[Gesture<SaidChange>] {
        &self.gestures
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // An act of these members, and the place its reader found at fault.
    fn fault(args: &str) -> Option<&'static str> {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let args = Json::parse(args.as_bytes()).unwrap();
        let decoded = Act::decode(&registry, args.as_object().unwrap());
        decoded.err().and_then(|fault| fault.place())
    }

    // The hold and the id are said once, of the whole act: a gesture may only say again that it holds.
    #[test]
    fn an_act_takes_no_gesture_that_says_the_acts_own_part_otherwise() {
        let gesture = |opts: &str| {
            format!(
                r#"{{"scope":"self/probe","changes":[{{"op":"delete","t":"card","id":"card0001"}}],"opts":{opts}}}"#
            )
        };
        let held = gesture(r#"{"hold":true}"#);
        let named = gesture(r#"{"gestureId":"g_own"}"#);
        let undone = held.replace(r#""opts""#, r#""undo":{},"opts""#);

        assert_eq!(
            fault(&format!(r#"{{"hold":true,"gestures":[{held}]}}"#)),
            None
        );
        assert_eq!(
            [
                fault(&format!(r#"{{"gestures":[{held}]}}"#)),
                fault(&format!(r#"{{"gestures":[{named}]}}"#)),
                fault(&format!(r#"{{"hold":true,"gestures":[{undone}]}}"#)),
                fault("{}"),
                fault(r#"{"gestures":[],"hold":1}"#),
                fault(r#"{"gestures":[],"gestureId":1}"#),
                fault(r#"{"gestures":[],"given":[{"scope":"self/probe","t":"card"}]}"#),
                fault(
                    r#"{"gestures":[],"given":[{"scope":"self/probe","t":"card","id":"card0001","n":1}]}"#
                ),
            ],
            [
                Some("args.opts.hold"),
                Some("args.opts.gestureId"),
                Some("args.gestures"),
                Some("args.gestures"),
                Some("args.hold"),
                Some("args.gestureId"),
                Some("args.given"),
                Some("args.given"),
            ]
        );
    }
}
