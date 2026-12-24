use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};

use crate::errors::{BodyError, BodyFault};
use crate::store::key::{Key, Table};

// A stored body under its key, as a store hands it over and takes it back: canonical JSON, one text for one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    key: Key,
    text: Canonical,
}

impl Body {
    pub fn new(key: Key, text: Canonical) -> Self {
        Self { key, text }
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn text(&self) -> &Canonical {
        &self.text
    }

    pub fn json(&self) -> Result<Json, BodyError> {
        let parsed = Json::parse(self.text.as_str().as_bytes());
        parsed.map_err(|error| BodyError::new(self.key.table(), BodyFault::Json(error)))
    }
}

// An object of a body, read member by member under the names its type gives them, in its table's name.
pub struct Members<'j> {
    table: Table,
    object: &'j Object,
}

impl<'j> Members<'j> {
    // The members of an object that holds no name but these: any other makes it a body its type does not read.
    pub fn new(
        table: Table,
        place: &'static str,
        value: &'j Json,
        names: &[&str],
    ) -> Result<Self, BodyError> {
        let members = Self::open(table, place, value)?;

        if members.object.members().iter().any(|(name, _)| !names.contains(&&**name)) {
            return Err(members.fault(BodyFault::UnknownMember { place }));
        }

        Ok(members)
    }

    // The members of an object a newer build may add to: a name its reader does not ask for is passed over.
    pub fn open(table: Table, place: &'static str, value: &'j Json) -> Result<Self, BodyError> {
        let Some(object) = value.as_object() else {
            return Err(BodyError::new(table, BodyFault::NotAnObject { place }));
        };

        Ok(Self { table, object })
    }

    pub fn fault(&self, fault: BodyFault) -> BodyError {
        BodyError::new(self.table, fault)
    }

    pub fn not_a(&self, member: &'static str, expected: &'static str) -> BodyError {
        self.fault(BodyFault::NotA { member, expected })
    }

    pub fn get(&self, member: &str) -> Option<&'j Json> {
        self.object.get(member)
    }

    pub fn required(&self, member: &'static str) -> Result<&'j Json, BodyError> {
        self.get(member).ok_or_else(|| self.fault(BodyFault::Missing { member }))
    }

    // A member that is always there and may hold null, which is none.
    pub fn nullable(&self, member: &'static str) -> Result<Option<&'j Json>, BodyError> {
        match self.required(member)? {
            Json::Null => Ok(None),
            value @ (Json::Bool(_)
            | Json::Number(_)
            | Json::String(_)
            | Json::Array(_)
            | Json::Object(_)) => Ok(Some(value)),
        }
    }

    pub fn text(&self, member: &'static str) -> Result<&'j str, BodyError> {
        let value = self.required(member)?;
        value.as_str().ok_or_else(|| self.not_a(member, "a string"))
    }

    pub fn optional_text(&self, member: &'static str) -> Result<Option<&'j str>, BodyError> {
        match self.get(member) {
            Some(value) => value.as_str().map(Some).ok_or_else(|| self.not_a(member, "a string")),
            None => Ok(None),
        }
    }

    pub fn count(&self, member: &'static str) -> Result<u64, BodyError> {
        let count = self.required(member)?.as_number().and_then(|number| number.safe_count());
        count.ok_or_else(|| self.not_a(member, "a whole number"))
    }

    pub fn optional_count(&self, member: &'static str) -> Result<Option<u64>, BodyError> {
        if self.get(member).is_none() {
            return Ok(None);
        }

        self.count(member).map(Some)
    }

    pub fn bool(&self, member: &'static str) -> Result<bool, BodyError> {
        let value = self.required(member)?;
        value.as_bool().ok_or_else(|| self.not_a(member, "true or false"))
    }

    // A mark that is either absent or `true`.
    pub fn mark(&self, member: &'static str) -> Result<bool, BodyError> {
        match self.get(member) {
            Some(Json::Bool(true)) => Ok(true),
            Some(_) => Err(self.not_a(member, "true, the only value a mark holds")),
            None => Ok(false),
        }
    }

    pub fn items(&self, member: &'static str) -> Result<&'j [Json], BodyError> {
        let value = self.required(member)?;
        value.as_array().ok_or_else(|| self.not_a(member, "a list"))
    }

    pub fn optional_items(&self, member: &'static str) -> Result<Option<&'j [Json]>, BodyError> {
        if self.get(member).is_none() {
            return Ok(None);
        }

        self.items(member).map(Some)
    }

    pub fn optional_object(&self, member: &'static str) -> Result<Option<&'j Object>, BodyError> {
        match self.get(member) {
            Some(value) => {
                value.as_object().map(Some).ok_or_else(|| self.not_a(member, "an object"))
            }
            None => Ok(None),
        }
    }
}
