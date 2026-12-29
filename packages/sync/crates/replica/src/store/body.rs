use std::fmt;
use std::sync::Arc;

use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::receipt::EffectReceipt;

use crate::errors::{BodyError, BodyFault};
use crate::store::key::{Key, Table};

// A stored body under its key, as a store hands it over and takes it back: bytes, the canonical JSON of its entity where one wrote them. A copy shares the bytes, so a record that a walk met at many search keys is held once.
#[derive(Clone, PartialEq, Eq)]
pub struct Body {
    key: Key,
    bytes: Arc<[u8]>,
}

// A body may hold a person's words: printed, it says its key and how many bytes it is. So does everything that holds bodies: a slice, an answer, a write.
impl fmt::Debug for Body {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut printed = formatter.debug_struct("Body");
        printed.field("key", &self.key).field("bytes", &self.bytes.len());
        printed.finish()
    }
}

impl Body {
    // The body an entity writes: its canonical text.
    pub fn new(key: Key, text: Canonical) -> Self {
        let bytes = text.into_string().into_bytes().into();
        Self { key, bytes }
    }

    // A body as a store hands it back: bytes nothing has read, which the entity that decodes them first judges.
    pub fn stored(key: Key, bytes: &[u8]) -> Self {
        let bytes = bytes.into();
        Self { key, bytes }
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn json(&self) -> Result<Json, BodyError> {
        let parsed = Json::parse(&self.bytes);
        parsed.map_err(|error| BodyError::new(self.key.table(), BodyFault::Json(error)))
    }

    // The canonical text an entity wrote the body as. Other bytes, JSON or not, are a body that does not decode.
    pub fn canonical(&self) -> Result<Canonical, BodyError> {
        let text = Canonical::new(&self.json()?);

        let written = text.as_str().as_bytes();
        if written != &*self.bytes {
            let at = written
                .iter()
                .zip(&*self.bytes)
                .take_while(|(ours, theirs)| ours == theirs)
                .count();
            return Err(BodyError::new(
                self.key.table(),
                BodyFault::NotCanonical { at },
            ));
        }

        Ok(text)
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

    pub fn table(&self) -> Table {
        self.table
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

    // A member that is always there and holds a text, or null for none.
    pub fn nullable_text(&self, member: &'static str) -> Result<Option<&'j str>, BodyError> {
        match self.nullable(member)? {
            Some(value) => {
                value.as_str().map(Some).ok_or_else(|| self.not_a(member, "a string or null"))
            }
            None => Ok(None),
        }
    }

    pub fn scope(&self, member: &'static str) -> Result<ScopeRef, BodyError> {
        ScopeRef::new(self.text(member)?).map_err(|_| self.not_a(member, "a scope"))
    }

    pub fn id(&self, member: &'static str) -> Result<RecordId, BodyError> {
        RecordId::new(self.required(member)?).map_err(|_| self.not_a(member, "a record id"))
    }

    // The one version of its record this build reads: a body of any other does not decode.
    pub fn version(&self, read: u64) -> Result<(), BodyError> {
        match self.count("version") {
            Ok(version) if version == read => Ok(()),
            Ok(_) | Err(_) => Err(self.fault(BodyFault::Version { read })),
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

    pub fn optional_bool(&self, member: &'static str) -> Result<Option<bool>, BodyError> {
        if self.get(member).is_none() {
            return Ok(None);
        }

        self.bool(member).map(Some)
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

    // The receipts of what the server accepted, each read as the wire carries it.
    pub fn optional_receipts(
        &self,
        member: &'static str,
    ) -> Result<Option<Vec<EffectReceipt>>, BodyError> {
        let Some(receipts) = self.optional_items(member)? else {
            return Ok(None);
        };

        let receipts: Option<Vec<EffectReceipt>> =
            receipts.iter().map(EffectReceipt::parse).collect();
        receipts.map(Some).ok_or_else(|| self.not_a(member, "a list of scoped receipts"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_body_is_canonical_text_only_as_the_bytes_an_entity_writes() {
        let key = Key::new(Table::DeviceMeta, Vec::new());
        let written = Body::stored(key.clone(), br#"{"a":1,"b":[true,null]}"#);
        let spaced = Body::stored(key.clone(), br#"{"a":1, "b":[true,null]}"#);
        let turned = Body::stored(key, br#"{"b":[true,null],"a":1}"#);

        let not_canonical = |at| {
            Err(BodyError::new(
                Table::DeviceMeta,
                BodyFault::NotCanonical { at },
            ))
        };
        assert_eq!(
            written.canonical().map(Canonical::into_string),
            Ok(r#"{"a":1,"b":[true,null]}"#.to_string())
        );
        assert_eq!(spaced.canonical(), not_canonical(7));
        assert_eq!(turned.canonical(), not_canonical(2));
    }

    // A body may hold a person's words, so whatever prints one says how many bytes it holds and none of them.
    #[test]
    fn a_body_printed_says_its_key_and_its_size_and_nothing_it_holds() {
        let draft = Body::stored(Key::new(Table::DeviceMeta, Vec::new()), br#""Dear diary""#);

        assert_eq!(
            format!("{draft:?}"),
            "Body { key: Key { bytes: [1], table: DeviceMeta, parts: [] }, bytes: 12 }"
        );
    }
}
