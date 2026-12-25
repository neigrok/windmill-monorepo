use std::collections::BTreeMap;

// One record as a host of the door keeps it: bytes under bytes, with the bytes its index finds it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteRecord {
    key: Vec<u8>,
    body: Vec<u8>,
    search_keys: Vec<Vec<u8>>,
}

impl ByteRecord {
    pub fn new(key: Vec<u8>, body: Vec<u8>, search_keys: Vec<Vec<u8>>) -> Self {
        Self {
            key,
            body,
            search_keys,
        }
    }

    pub fn key(&self) -> &[u8] {
        &self.key
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    pub fn search_keys(&self) -> &[Vec<u8>] {
        &self.search_keys
    }
}

// What a host asks its store for, in the store's own terms: the name of a table, and bytes it compares and never reads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ByteSet {
    Keys(Vec<(String, Vec<u8>)>),
    KeyRange {
        table: String,
        lower: Vec<u8>,
        upper: Vec<u8>,
    },
    SearchRange {
        table: String,
        lower: Vec<u8>,
        upper: Vec<u8>,
    },
}

// A set walked one way and no further than a limit, as a `Lacks` asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteSelection {
    set: ByteSet,
    descending: bool,
    limit: Option<usize>,
}

impl ByteSelection {
    pub fn new(set: ByteSet, descending: bool, limit: Option<usize>) -> Self {
        Self {
            set,
            descending,
            limit,
        }
    }
}

// One write of a decision as its host applies it: a record put under its table's name, or every record of a set deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ByteWrite {
    Put { table: String, record: ByteRecord },
    Delete(ByteSet),
}

// The store port as a host of the door keeps it, in memory: a table for each name, ordered by the bytes of its keys. It builds and reads no key.
#[derive(Default)]
pub struct ByteStore {
    tables: BTreeMap<String, BTreeMap<Vec<u8>, ByteRecord>>,
}

impl ByteStore {
    pub fn new() -> Self {
        Self::default()
    }

    // The table and key of every record a set names as the store stands, upwards: under a range of search keys, at each of them it holds.
    pub fn met(&self, set: &ByteSet) -> Vec<(String, Vec<u8>)> {
        let between = |bytes: &[u8], lower: &[u8], upper: &[u8]| lower <= bytes && bytes < upper;

        match set {
            ByteSet::Keys(keys) => {
                let held = keys.iter().filter(|(table, key)| {
                    self.tables.get(table).is_some_and(|records| records.contains_key(key))
                });
                held.cloned().collect()
            }
            ByteSet::KeyRange {
                table,
                lower,
                upper,
            } => {
                let keys = self.tables.get(table).into_iter().flat_map(BTreeMap::keys);
                let held = keys.filter(|key| between(key, lower, upper));
                held.map(|key| (table.clone(), key.clone())).collect()
            }
            ByteSet::SearchRange {
                table,
                lower,
                upper,
            } => {
                let records = self.tables.get(table).into_iter().flat_map(BTreeMap::values);
                let mut met: Vec<(&[u8], &[u8])> = records
                    .flat_map(|record| {
                        record
                            .search_keys()
                            .iter()
                            .map(move |search| (search.as_slice(), record.key()))
                    })
                    .filter(|(search, _)| between(search, lower, upper))
                    .collect();
                met.sort();
                met.into_iter().map(|(_, key)| (table.clone(), key.to_vec())).collect()
            }
        }
    }

    // A selection's records in its order. A range of search keys answers a record once, at the first of its keys met.
    pub fn load(&self, selection: &ByteSelection) -> Vec<&ByteRecord> {
        let mut met = self.met(&selection.set);
        if selection.descending {
            met.reverse();
        }

        let mut once: Vec<(String, Vec<u8>)> = Vec::new();
        for named in met {
            if !once.contains(&named) {
                once.push(named);
            }
        }
        once.truncate(selection.limit.unwrap_or(usize::MAX));

        let records = once.iter().filter_map(|(table, key)| self.tables.get(table)?.get(key));
        records.collect()
    }

    // A decision's writes, in their order. A delete takes every record its set names as the store then stands.
    pub fn apply(&mut self, writes: Vec<ByteWrite>) {
        for write in writes {
            match write {
                ByteWrite::Put { table, record } => {
                    let records = self.tables.entry(table).or_default();
                    records.insert(record.key().to_vec(), record);
                }
                ByteWrite::Delete(set) => {
                    for (table, key) in self.met(&set) {
                        self.tables.entry(table).or_default().remove(&key);
                    }
                }
            }
        }
    }

    // Every record with its table's name, by table and then by the bytes of its key.
    pub fn records(&self) -> Vec<(&str, &ByteRecord)> {
        let records = self.tables.iter().flat_map(|(table, records)| {
            records.values().map(move |record| (table.as_str(), record))
        });
        records.collect()
    }
}
