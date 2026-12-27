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

// One record as a walk met it, in the store's terms: the table it is kept in, and under a range of search keys the bytes of the search key it stands at there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteMet<'s> {
    table: &'s str,
    search_key: Option<&'s [u8]>,
    record: &'s ByteRecord,
}

impl<'s> ByteMet<'s> {
    pub fn search_key(&self) -> Option<&'s [u8]> {
        self.search_key
    }

    pub fn record(&self) -> &'s ByteRecord {
        self.record
    }
}

// One write of a decision as its host applies it: a record put under its table's name, or every record of a set deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ByteWrite {
    Put { table: String, record: ByteRecord },
    Delete(ByteSet),
}

// The store port as a host of the door keeps it, in memory: a table for each name, ordered by the bytes of its keys. It builds and reads no key.
#[derive(Clone, Default)]
pub struct ByteStore {
    tables: BTreeMap<String, BTreeMap<Vec<u8>, ByteRecord>>,
}

impl ByteStore {
    pub fn new() -> Self {
        Self::default()
    }

    // What a walk of a set meets as the store stands, upwards: each record once at its key, or under a range of search keys each entry of the index, by its search key and then by its record's key.
    pub fn met(&self, set: &ByteSet) -> Vec<ByteMet<'_>> {
        let between = |bytes: &[u8], lower: &[u8], upper: &[u8]| lower <= bytes && bytes < upper;

        match set {
            ByteSet::Keys(keys) => {
                let held = keys.iter().filter_map(|(table, key)| {
                    let (table, records) = self.tables.get_key_value(table)?;
                    let record = records.get(key)?;
                    Some(ByteMet {
                        table,
                        search_key: None,
                        record,
                    })
                });
                held.collect()
            }
            ByteSet::KeyRange {
                table,
                lower,
                upper,
            } => {
                let records = self.tables.get_key_value(table).into_iter();
                let held = records.flat_map(|(table, records)| {
                    records.values().map(move |record| ByteMet {
                        table,
                        search_key: None,
                        record,
                    })
                });
                held.filter(|met| between(met.record.key(), lower, upper)).collect()
            }
            ByteSet::SearchRange {
                table,
                lower,
                upper,
            } => {
                let records = self.tables.get_key_value(table).into_iter();
                let entries = records.flat_map(|(table, records)| {
                    records.values().flat_map(move |record| {
                        record
                            .search_keys()
                            .iter()
                            .map(move |search_key| (search_key, table, record))
                    })
                });

                let mut met: Vec<ByteMet<'_>> = entries
                    .filter(|(search_key, _, _)| between(search_key, lower, upper))
                    .map(|(search_key, table, record)| ByteMet {
                        table,
                        search_key: Some(search_key),
                        record,
                    })
                    .collect();
                met.sort_by_key(|met| (met.search_key, met.record.key()));
                met
            }
        }
    }

    // A selection's answer as a store gives it by itself: what the walk met, in its direction and no further than its limit, which under a range of search keys counts the entries of the index.
    pub fn load(&self, selection: &ByteSelection) -> Vec<ByteMet<'_>> {
        let mut met = self.met(&selection.set);
        if selection.descending {
            met.reverse();
        }
        met.truncate(selection.limit.unwrap_or(usize::MAX));

        met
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
                    let met = self.met(&set).into_iter();
                    let taken: Vec<(String, Vec<u8>)> =
                        met.map(|met| (met.table.to_string(), met.record.key().to_vec())).collect();
                    for (table, key) in taken {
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
