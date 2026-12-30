use device_kit::errors::StoreError;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::ObjectBuilder;
use sync_replica::clock::ClockReading;
use sync_replica_sqlite::entropy::Entropy;
use sync_replica_sqlite::keyed_table::{Entry, EntryWrite, KeyedTable};

// What a property of an event may say: a word of this program's own, or a number. A text somebody wrote is of neither kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventValue {
    Label(&'static str),
    Number(u32),
}

impl EventValue {
    // As near as a property holds it.
    pub fn count(count: usize) -> EventValue {
        EventValue::Number(u32::try_from(count).unwrap_or(u32::MAX))
    }
}

// Something that happened in the app, by its name and its properties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    name: &'static str,
    properties: Vec<(&'static str, EventValue)>,
}

impl Event {
    pub fn new(name: &'static str, properties: Vec<(&'static str, EventValue)>) -> Event {
        Event { name, properties }
    }
}

// The build an event happened in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventSource {
    version: String,
    build: String,
    release: String,
    environment: String,
}

impl EventSource {
    pub fn new(version: &str, build: &str, release: &str, environment: &str) -> EventSource {
        EventSource {
            version: version.to_owned(),
            build: build.to_owned(),
            release: release.to_owned(),
            environment: environment.to_owned(),
        }
    }
}

// Whose events a batch carries. The two go under ids that nothing joins, and no batch holds both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventSeat {
    SignedOut,
    Person(AccountId),
}

// What one request to the service carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventBatch {
    seat: EventSeat,
    keys: Vec<Vec<u8>>,
    body: String,
}

impl EventBatch {
    pub fn seat(&self) -> &EventSeat {
        &self.seat
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn body(&self) -> &str {
        &self.body
    }
}

// The events the phone has not sent yet, among the rows of its own file. All that is a person's stands under one beginning, and leaves with them.
pub struct EventQueue<'f> {
    table: &'f KeyedTable,
}

impl<'f> EventQueue<'f> {
    const MOST_KEPT: usize = 500;
    const MOST_IN_A_BATCH: usize = 50;

    const ALL: &'static [u8] = b"events/";

    const SIGNED_OUT_ID: &'static [u8] = b"events/signed_out/id";
    const SIGNED_OUT_WAITING: &'static str = "events/signed_out/waiting/";

    const PERSON: &'static [u8] = b"events/person/";
    const PERSON_ACCOUNT: &'static [u8] = b"events/person/account";
    const PERSON_ID: &'static [u8] = b"events/person/id";
    const PERSON_WAITING: &'static str = "events/person/waiting/";

    pub(crate) fn new(table: &'f KeyedTable) -> EventQueue<'f> {
        EventQueue { table }
    }

    // Who is signed in from now on. Each sign-in draws an id of its own, and the events of whoever was there before go unsent.
    pub fn seat(
        &self,
        signed_in: Option<&AccountId>,
        entropy: &dyn Entropy,
    ) -> Result<(), StoreError> {
        let kept = self.table.value(EventQueue::PERSON_ACCOUNT)?;
        if kept.as_deref() == signed_in.map(|account| account.as_str().as_bytes()) {
            return Ok(());
        }

        let mut writes = self.forgotten_person()?;
        if let Some((account, id)) = signed_in.zip(EventQueue::random_id(entropy)) {
            let account = Entry::new(EventQueue::PERSON_ACCOUNT, account.as_str().as_bytes());
            writes.push(EntryWrite::Put(account));
            let id = Entry::new(EventQueue::PERSON_ID, id.as_bytes());
            writes.push(EntryWrite::Put(id));
        }

        Ok(self.table.write(&writes)?)
    }

    // Whether it is kept, which it is not where as many wait already as the phone keeps.
    pub fn add(
        &self,
        event: &Event,
        source: &EventSource,
        now: &ClockReading,
        entropy: &dyn Entropy,
    ) -> Result<bool, StoreError> {
        let is_signed_in = self.table.value(EventQueue::PERSON_ACCOUNT)?.is_some();
        let signed_out = self.waiting(EventQueue::SIGNED_OUT_WAITING)?;
        let of_person = self.waiting(EventQueue::PERSON_WAITING)?;
        if signed_out.len() + of_person.len() >= EventQueue::MOST_KEPT {
            return Ok(false);
        }
        let Some(id) = EventQueue::random_id(entropy) else {
            return Ok(false);
        };

        let (beginning, before) = if is_signed_in {
            (EventQueue::PERSON_WAITING, of_person)
        } else {
            (EventQueue::SIGNED_OUT_WAITING, signed_out)
        };
        let place = before.last().map_or(0, |last| EventQueue::place(beginning, last) + 1);

        // The id in the key keeps an answer to a batch from taking an event that came to stand in the same place later.
        let key = format!("{beginning}{place:010}/{id}");
        let text = EventQueue::text(event, source, now, &id);
        let kept = Entry::new(key.as_bytes(), text.as_bytes());
        self.table.write(&[EntryWrite::Put(kept)])?;
        Ok(true)
    }

    // The oldest events of the person, or of those made signed out, as one request carries them.
    pub fn batch(
        &self,
        is_of_person: bool,
        entropy: &dyn Entropy,
    ) -> Result<Option<EventBatch>, StoreError> {
        let (id_key, beginning) = if is_of_person {
            (EventQueue::PERSON_ID, EventQueue::PERSON_WAITING)
        } else {
            (EventQueue::SIGNED_OUT_ID, EventQueue::SIGNED_OUT_WAITING)
        };
        let entries = self.table.entries(beginning.as_bytes(), EventQueue::MOST_IN_A_BATCH)?;
        if entries.is_empty() {
            return Ok(None);
        }

        let account = self.text_under(EventQueue::PERSON_ACCOUNT)?;
        let account = account.and_then(|account| AccountId::new(&account).ok());
        let seat = match (is_of_person, account) {
            (false, _) => EventSeat::SignedOut,
            (true, Some(account)) => EventSeat::Person(account),
            (true, None) => return Ok(None),
        };
        let id = match self.text_under(id_key)? {
            Some(id) => id,
            None => {
                let Some(id) = EventQueue::random_id(entropy) else {
                    return Ok(None);
                };
                let drawn = Entry::new(id_key, id.as_bytes());
                self.table.write(&[EntryWrite::Put(drawn)])?;
                id
            }
        };

        let events: Vec<&str> =
            entries.iter().filter_map(|entry| str::from_utf8(entry.value()).ok()).collect();
        let events = events.join(",");
        Ok(Some(EventBatch {
            seat,
            keys: entries.iter().map(|entry| entry.key().to_vec()).collect(),
            body: format!(r#"{{"events":[{events}],"platform":"android","sessionKey":"{id}"}}"#),
        }))
    }

    // The service has them.
    pub fn let_go(&self, batch: &EventBatch) -> Result<(), StoreError> {
        let keys = batch.keys.iter().cloned();
        let deleted: Vec<EntryWrite> = keys.map(|key| EntryWrite::Delete { key }).collect();

        Ok(self.table.write(&deleted)?)
    }

    // What leaves with a person: their id and whatever of theirs was not sent.
    pub(crate) fn forgotten_person(&self) -> Result<Vec<EntryWrite>, StoreError> {
        self.deleted(EventQueue::PERSON)
    }

    // What stays with the phone this file was copied from: the ids its events go under, and whatever was not sent.
    pub(crate) fn forgotten_phone(&self) -> Result<Vec<EntryWrite>, StoreError> {
        self.deleted(EventQueue::ALL)
    }

    fn deleted(&self, beginning: &[u8]) -> Result<Vec<EntryWrite>, StoreError> {
        let entries = self.table.entries(beginning, usize::MAX)?;
        let keys = entries.iter().map(|entry| entry.key().to_vec());

        Ok(keys.map(|key| EntryWrite::Delete { key }).collect())
    }

    fn waiting(&self, beginning: &str) -> Result<Vec<Vec<u8>>, StoreError> {
        let entries = self.table.entries(beginning.as_bytes(), EventQueue::MOST_KEPT)?;

        Ok(entries.iter().map(|entry| entry.key().to_vec()).collect())
    }

    fn text_under(&self, key: &[u8]) -> Result<Option<String>, StoreError> {
        let kept = self.table.value(key)?;

        Ok(kept.and_then(|text| String::from_utf8(text).ok()))
    }

    fn place(beginning: &str, key: &[u8]) -> u64 {
        let key = str::from_utf8(key).ok().and_then(|key| key.strip_prefix(beginning));

        key.and_then(|key| key.split('/').next()?.parse().ok()).unwrap_or(0)
    }

    // 128 random bits, in letters the service takes for an id.
    fn random_id(entropy: &dyn Entropy) -> Option<String> {
        let drawn = entropy.draw(16)?;

        Some(drawn.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    fn text(event: &Event, source: &EventSource, now: &ClockReading, id: &str) -> String {
        let build = ObjectBuilder::new()
            .str("version", &source.version)
            .str("build", &source.build)
            .str("release", &source.release)
            .str("environment", &source.environment);
        let properties =
            event.properties.iter().fold(build, |properties, (name, value)| match value {
                EventValue::Label(label) => properties.str(name, label),
                EventValue::Number(number) => properties.count(name, u64::from(*number)),
            });

        let event = ObjectBuilder::new()
            .str("id", id)
            .str("name", event.name)
            .count("clientMs", now.wall())
            .json("props", properties.object());
        Canonical::new(&event.object()).into_string()
    }
}
