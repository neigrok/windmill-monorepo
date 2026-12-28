use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Stamp;

use crate::errors::BodyError;
use crate::model::references::RecordName;
use crate::store::body::Members;
use crate::store::key::Table;

// A record a command wrote, as its entry keeps it: the id the command was called with, the id its server resolved that to, and the birth of the record there, where the server told one. A command that is sent again after its server lost its answer is held to the same records by them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteTarget {
    source: RecordName,
    id: RecordId,
    born: Option<Stamp>,
}

impl WriteTarget {
    pub fn new(source: RecordName, id: RecordId, born: Option<Stamp>) -> Self {
        Self { source, id, born }
    }

    pub fn decode(table: Table, target: &Json) -> Result<Self, BodyError> {
        let members = Members::new(table, "writeTargets", target, &["t", "from", "id", "born"])?;
        let born = match members.get("born") {
            Some(born) => Some(Stamp::decode(born).map_err(|_| members.not_a("born", "a stamp"))?),
            None => None,
        };

        let source = RecordName::new(members.text("t")?, members.id("from")?);
        Ok(Self::new(source, members.id("id")?, born))
    }

    // The record as the command was called with it.
    pub fn source(&self) -> &RecordName {
        &self.source
    }

    // The record as the server holds it.
    pub fn name(&self) -> RecordName {
        RecordName::new(self.source.type_name(), self.id.clone())
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn born(&self) -> Option<Stamp> {
        self.born
    }

    // Whether the server joined the record the command named to another.
    pub fn is_joined(&self) -> bool {
        *self.source.id() != self.id
    }

    pub fn to_json(&self) -> Json {
        let target = ObjectBuilder::new()
            .str("t", self.source.type_name())
            .json("from", self.source.id().to_json())
            .json("id", self.id.to_json());

        match &self.born {
            Some(born) => target.json("born", born.to_json()).object(),
            None => target.object(),
        }
    }
}
