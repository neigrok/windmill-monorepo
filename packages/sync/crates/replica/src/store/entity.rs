use sync_core::declarations::registry::Registry;

use crate::errors::{BodyError, KeyError};
use crate::store::body::Body;
use crate::store::key::{Key, SearchKey};

// A body and the search keys it is found by: one put. Only an entity makes one, so no key is written by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredRecord {
    body: Body,
    search_keys: Vec<SearchKey>,
}

impl StoredRecord {
    pub(crate) fn new(body: Body, search_keys: Vec<SearchKey>) -> Self {
        Self { body, search_keys }
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    pub fn search_keys(&self) -> &[SearchKey] {
        &self.search_keys
    }
}

// Every record a store holds of an entity as it now is: one for most, and two for an outbox entry.
pub trait Stored {
    fn stored(&self) -> Vec<StoredRecord>;
}

// The bodies a store holds under one entity's keys, each a key its table writes. Only `Entity::read` makes one, so no decoder is handed a body that is not then held against its key.
pub struct Bodies<'b> {
    first: &'b Body,
    others: &'b [Body],
}

impl<'b> Bodies<'b> {
    fn new(first: &'b Body, others: &'b [Body]) -> Result<Self, KeyError> {
        first.key().judge()?;
        for other in others {
            other.key().judge()?;
        }

        Ok(Self { first, others })
    }

    // The body of an entity that is stored whole under one key.
    pub fn whole(&self) -> &'b Body {
        self.first
    }

    // Every body in the order it was handed over, for an entity stored under more keys than one.
    pub fn each(&self) -> Vec<&'b Body> {
        [self.first].into_iter().chain(self.others).collect()
    }
}

// An entity of one table, which a store holds as bodies under the keys it writes.
pub trait Entity: Stored + Sized {
    // The keys it is written under, in the order `stored` gives its records: one for most, and two for an outbox entry.
    fn keys(&self) -> Vec<Key>;

    // What the bodies say, as far as the type reads them and their keys. Only `read` calls it, since nothing else makes its bodies.
    fn decode(bodies: &Bodies<'_>, registry: &Registry) -> Result<Self, BodyError>;

    // The one way an entity leaves a store: from the body under its key, with the others where it is stored under more keys than one. Each key is one its table writes, and together they are the keys the entity is written under: a body under any other key says another record than its key names.
    fn read(body: &Body, others: &[Body], registry: &Registry) -> Result<Self, BodyError> {
        let bodies = Bodies::new(body, others)?;
        let entity = Self::decode(&bodies, registry)?;

        let written = entity.keys();
        let read: Vec<&Key> = bodies.each().into_iter().map(Body::key).collect();
        if read.iter().copied().eq(&written) {
            return Ok(entity);
        }

        // Told by the first key that is not the one written in its place, or the first read past those written, and by the first part in which it is not that key.
        let misnamed = read.iter().copied().zip(&written).find(|(read, written)| read != written);
        let past_those_written = read.get(written.len()).copied().zip(written.last());
        let Some((key, written)) = misnamed.or(past_those_written) else {
            let key = body.key();
            let after_its_last = key.parts().len();
            let names = "followed by the other keys its entity is written under";
            return Err(KeyError::new(key.table(), after_its_last, names).into());
        };

        let part = key.shared_parts(written);
        Err(KeyError::new(key.table(), part, "what its body names it by").into())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{RecordId, ReplicaId, ScopeRef};
    use sync_core::json::Json;

    use super::*;
    use crate::model::confirmed_row::ConfirmedRow;
    use crate::model::device_row::DeviceRow;
    use crate::store::key::{Handle, KeyPart, RowSet, Table};

    fn probe_registry() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // A device row's body is its value and says nothing of its key, so only the table's keys can refuse one.
    #[test]
    fn a_body_under_a_key_its_table_does_not_write_is_refused_whatever_it_says() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let first = Json::String("First".into());
        let draft = DeviceRow::new(handle, &registry, "probe", "draft", first);
        let [written] = draft.stored().try_into().unwrap();
        let named = &written.body().key().parts()[..];

        let read_under = |parts: Vec<KeyPart<'_>>| {
            let body = Body::stored(Key::new(Table::DeviceRow, &parts), written.body().bytes());
            DeviceRow::read(&body, &[], &registry)
        };
        let refused = |part: usize, names: &'static str| -> Result<DeviceRow, BodyError> {
            Err(KeyError::new(Table::DeviceRow, part, names).into())
        };
        let with_a_part_more = [named, &[KeyPart::text("second")]].concat();
        let with_a_part_less = named[..2].to_vec();
        let with_a_number_for_its_name = [&named[..2], &[KeyPart::Number(1)]].concat();
        let under_no_replica = [&[KeyPart::text("replica")], &named[1..]].concat();

        assert_eq!(read_under(named.to_vec()), Ok(draft));
        assert_eq!(
            read_under(with_a_part_more),
            refused(3, "one its table writes")
        );
        assert_eq!(read_under(with_a_part_less), refused(2, "a text"));
        assert_eq!(read_under(with_a_number_for_its_name), refused(2, "a text"));
        assert_eq!(
            read_under(under_no_replica),
            refused(0, "a replica's handle")
        );
    }

    // A row's body names its type and its id, and its key its row set: read together, neither says another record than the other.
    #[test]
    fn a_body_under_another_records_key_is_refused_at_the_part_that_names_another_record() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
        let card = |id: &str| {
            let row = format!(
                r#"{{"t":"card","id":"{id}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{{"title":["Big task","1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"]}}}}"#
            );
            let row = Json::parse(row.as_bytes()).unwrap();
            ConfirmedRow::new(row_set.clone(), &registry, &row).unwrap()
        };

        let big_task = card("cardAAAA0001");
        let [big_task_stored] = big_task.stored().try_into().unwrap();
        let [small_task_stored] = card("cardAAAA0002").stored().try_into().unwrap();
        let big_task_body = big_task_stored.body();
        let small_task_body = small_task_stored.body();

        let read_under = |key: &Key, others: &[Body]| {
            let body = Body::stored(key.clone(), big_task_body.bytes());
            ConfirmedRow::read(&body, others, &registry)
        };
        let refused = |part: usize| -> Result<ConfirmedRow, BodyError> {
            Err(KeyError::new(Table::ConfirmedRow, part, "what its body names it by").into())
        };
        let big_task_id = RecordId::new(&Json::String("cardAAAA0001".into())).unwrap();
        let of_another_type = ConfirmedRow::key(&row_set, "list", &big_task_id);

        assert_eq!(read_under(big_task_body.key(), &[]), Ok(big_task));
        assert_eq!(read_under(small_task_body.key(), &[]), refused(4));
        assert_eq!(read_under(&of_another_type, &[]), refused(3));
        // A row is stored whole under one key: a second body beside it is no part of it.
        assert_eq!(
            read_under(big_task_body.key(), std::slice::from_ref(small_task_body)),
            refused(4)
        );
    }
}
