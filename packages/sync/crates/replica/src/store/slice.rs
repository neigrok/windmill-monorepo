use std::collections::{BTreeMap, BTreeSet};

use crate::errors::AnswerError;
use crate::store::batch::StoreWrite;
use crate::store::body::Body;
use crate::store::key::{Key, SearchKey, Table};
use crate::store::selection::{Direction, KeySet, Selection};

// One record as a walk over search keys met it: the search key it stands at there, and its body. A record of several search keys in a range is met at each of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Met {
    search_key: SearchKey,
    body: Body,
}

impl Met {
    pub fn new(search_key: SearchKey, body: Body) -> Self {
        Self { search_key, body }
    }

    pub fn search_key(&self) -> &SearchKey {
        &self.search_key
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    // Where a walk met it: at its search key, and among the records of that search key at its own key. An index keeps this order.
    pub fn at(&self) -> (&SearchKey, &Key) {
        (&self.search_key, self.body.key())
    }
}

// How far an answer reached: to its range's end, or to the last its walk met before its limit, or, at a limit of nothing, nowhere. Writes staged over it move its bodies and not its reach: what they left past it was never read.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Reach {
    Whole,
    Through(Option<(Option<SearchKey>, Key)>),
}

// One selection and the bodies a store found for it, in the selection's order: under a range of search keys, a body for each search key its record was met at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    selection: Selection,
    bodies: Vec<Body>,
    // The search key each body was met at, where the selection walks a range of them: it tells what the index holds of a record without its body being read.
    met_at: Vec<SearchKey>,
    reach: Reach,
}

impl Answered {
    // What a store found for keys named or a range of keys, each record once. A record the selection could not have found makes it no answer: a key it does not hold, a key out of its walk's order, a key a second time, or one past its limit.
    pub fn new(selection: Selection, bodies: Vec<Body>) -> Result<Self, AnswerError> {
        // Keys named come back in any order, so each is told by its name from one that came before. A range's order tells that by itself.
        let mut named = BTreeSet::new();
        let mut met_before: Option<&Key> = None;
        let stray = bodies.iter().enumerate().position(|(position, body)| {
            let key = body.key();
            let past_its_limit = selection.limit().is_some_and(|limit| position >= limit);
            let held = selection.key_set().holds(key);
            let in_its_walk = met_before.replace(key).is_none_or(|met| selection.walks(met, key));
            let again = match selection.key_set() {
                KeySet::Keys(_) => !named.insert(key),
                KeySet::KeyRange { .. } | KeySet::SearchRange { .. } => false,
            };
            past_its_limit || !held || !in_its_walk || again
        });

        match stray {
            Some(position) => Err(AnswerError::new(position)),
            None => {
                let last = bodies.last().map(|body| (None, body.key().clone()));
                let reach = match selection.limit().is_some_and(|limit| bodies.len() >= limit) {
                    true => Reach::Through(last),
                    false => Reach::Whole,
                };
                Ok(Self {
                    selection,
                    bodies,
                    met_at: Vec::new(),
                    reach,
                })
            }
        }
    }

    // What a walk over a range of search keys met: each record at each search key it holds there, so a limit counts those. An entry the walk could not have met makes it no answer: a search key the range does not hold, a record of another table, an entry out of the walk's order, which one met a second time is, or one past the limit.
    pub fn met(selection: Selection, met: Vec<Met>) -> Result<Self, AnswerError> {
        let mut met_before: Option<&Met> = None;
        let stray = met.iter().enumerate().position(|(position, entry)| {
            let past_its_limit = selection.limit().is_some_and(|limit| position >= limit);
            let held = selection.key_set().meets(&entry.search_key, entry.body.key());
            let before = met_before.replace(entry);
            let in_its_walk =
                before.is_none_or(|before| selection.walks_at(before.at(), entry.at()));
            past_its_limit || !held || !in_its_walk
        });

        match stray {
            Some(position) => Err(AnswerError::new(position)),
            None => {
                let last = met.last();
                let last =
                    last.map(|last| (Some(last.search_key.clone()), last.body.key().clone()));
                let reach = match selection.limit().is_some_and(|limit| met.len() >= limit) {
                    true => Reach::Through(last),
                    false => Reach::Whole,
                };
                let (met_at, bodies) =
                    met.into_iter().map(|entry| (entry.search_key, entry.body)).unzip();
                Ok(Self {
                    selection,
                    bodies,
                    met_at,
                    reach,
                })
            }
        }
    }

    pub fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    // Whether the answer stopped at its limit and not at its range's end: past its last body it says nothing.
    pub fn stopped(&self) -> bool {
        self.reach != Reach::Whole
    }

    // Whether it says if a key is stored: one asked by name, or within an asked range of keys no further than it reached. A range of search keys tells of no key: a record it did not meet may hold none of them.
    pub fn knows(&self, key: &Key) -> bool {
        match self.selection.key_set() {
            KeySet::Keys(keys) => keys.contains(key),
            KeySet::KeyRange { table, range } => {
                if *table != key.table() || !range.holds(key) {
                    return false;
                }
                match (&self.reach, self.selection.direction()) {
                    (Reach::Whole, _) => true,
                    (Reach::Through(None), _) => false,
                    (Reach::Through(Some((_, reached))), Direction::Ascending) => key <= reached,
                    (Reach::Through(Some((_, reached))), Direction::Descending) => key >= reached,
                }
            }
            KeySet::SearchRange { .. } => false,
        }
    }

    // The body a walk over a range of keys found under one, by the order it met them in; none under any other selection.
    fn walked(&self, key: &Key) -> Option<&Body> {
        let KeySet::KeyRange { .. } = self.selection.key_set() else {
            return None;
        };

        let found = self.bodies.binary_search_by(|body| match self.selection.direction() {
            Direction::Ascending => body.key().cmp(key),
            Direction::Descending => key.cmp(body.key()),
        });
        self.bodies.get(found.ok()?)
    }

    // The bodies of a selection of the same key set walked the same way, where this answer reached as far as it asks.
    pub fn covered(&self, asked: &Selection) -> Option<&[Body]> {
        if self.selection.key_set() != asked.key_set() {
            return None;
        }
        if self.selection.direction() != asked.direction() {
            return None;
        }

        let wanted = asked.limit().unwrap_or(usize::MAX);
        if self.stopped() && wanted > self.bodies.len() {
            return None;
        }

        Some(&self.bodies[..wanted.min(self.bodies.len())])
    }

    // The search key each of those bodies was met at, in their order; none under a selection of keys, which meets no search key.
    pub fn covered_at(&self, asked: &Selection) -> Option<&[SearchKey]> {
        let covered = self.covered(asked)?;
        Some(&self.met_at[..covered.len().min(self.met_at.len())])
    }

    // The same selection answered over the store as the writes leave it, as far as this answer reached: a record put stands where its walk now meets it, and one deleted or moved away stands there no longer.
    fn after(&self, writes: &[&StoreWrite]) -> Self {
        let mut met: Vec<(Option<SearchKey>, Body)> = match self.selection.key_set() {
            KeySet::Keys(_) | KeySet::KeyRange { .. } => {
                self.bodies.iter().map(|body| (None, body.clone())).collect()
            }
            KeySet::SearchRange { .. } => {
                self.met_at.iter().cloned().map(Some).zip(self.bodies.iter().cloned()).collect()
            }
        };

        for write in writes {
            match write {
                StoreWrite::Put(record) => {
                    let key = record.body().key();
                    met.retain(|(_, body)| body.key() != key);
                    if self.selection.key_set().holds(key) {
                        met.push((None, record.body().clone()));
                    }
                    let search_keys = record.search_keys().iter();
                    let there = search_keys.filter(|at| self.selection.key_set().meets(at, key));
                    met.extend(there.map(|at| (Some(at.clone()), record.body().clone())));
                }
                StoreWrite::Delete(deleted) => met.retain(|(_, body)| !deleted.holds(body.key())),
            }
        }

        // A range keeps its walk's order, and holds nothing past its reach. Keys named come in any order, and were asked whole.
        let is_a_range = !matches!(self.selection.key_set(), KeySet::Keys(_));
        if is_a_range {
            let walks = |from: &(Option<SearchKey>, Key), to: &(Option<SearchKey>, Key)| match self
                .selection
                .direction()
            {
                Direction::Ascending => from.cmp(to),
                Direction::Descending => to.cmp(from),
            };
            let place = |(at, body): &(Option<SearchKey>, Body)| (at.clone(), body.key().clone());
            met.retain(|entry| match &self.reach {
                Reach::Whole => true,
                Reach::Through(None) => false,
                Reach::Through(Some(reached)) => walks(&place(entry), reached).is_le(),
            });
            met.sort_by(|left, right| walks(&place(left), &place(right)));
        }

        let (met_at, bodies): (Vec<Option<SearchKey>>, Vec<Body>) = met.into_iter().unzip();
        Self {
            selection: self.selection.clone(),
            bodies,
            met_at: met_at.into_iter().flatten().collect(),
            reach: self.reach.clone(),
        }
    }
}

// What one transaction loaded: each selection asked, with its answer. The rest says where to look, so that a key or a selection is asked of the answers that can tell and not of every answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slice {
    answered: Vec<Answered>,
    // Where each body stands that was asked by its name or met at a search key. A range of keys finds its own by their order.
    found: BTreeMap<Key, (usize, usize)>,
    // The keys asked by name that no answer had found by then. A body found since is looked for first.
    absent: BTreeSet<Key>,
    // The answers of each key set, in the order they came.
    asked: BTreeMap<KeySet, Vec<usize>>,
    // The answers of a range of keys, by the table it walks: only they tell of a key nobody named.
    ranged: BTreeMap<Table, Vec<usize>>,
}

impl Slice {
    pub fn new(answered: Vec<Answered>) -> Self {
        Self::default().with(answered)
    }

    // The slice with the answers of one more round. A body an earlier answer found stands where it was found, and a key asked by name is known absent where no answer finds its body.
    pub fn with(mut self, answered: Vec<Answered>) -> Self {
        for answered in answered {
            let answer = self.answered.len();
            let key_set = answered.selection.key_set();
            self.asked.entry(key_set.clone()).or_default().push(answer);
            match key_set {
                KeySet::Keys(_) | KeySet::SearchRange { .. } => {
                    for (position, body) in answered.bodies().iter().enumerate() {
                        self.found.entry(body.key().clone()).or_insert((answer, position));
                    }
                }
                KeySet::KeyRange { table, .. } => {
                    self.ranged.entry(*table).or_default().push(answer);
                }
            }

            if let KeySet::Keys(keys) = key_set {
                let unfound = keys
                    .iter()
                    .filter(|key| !self.found.contains_key(*key) && self.walked(key).is_none());
                self.absent.extend(unfound.cloned().collect::<Vec<Key>>());
            }
            self.answered.push(answered);
        }

        self
    }

    // The slice as a transaction would load it once the writes were in, which nobody has applied: what a segment of an act reads through those before it. Every record written is known by its key, and one an earlier answer found is found as it was left.
    pub fn after(&self, writes: &[&StoreWrite]) -> Self {
        let mut written = BTreeMap::new();
        for write in writes {
            match write {
                StoreWrite::Put(record) => {
                    written.insert(record.body().key().clone(), Some(record.body().clone()));
                }
                StoreWrite::Delete(KeySet::Keys(keys)) => {
                    written.extend(keys.iter().map(|key| (key.clone(), None)));
                }
                StoreWrite::Delete(KeySet::KeyRange { .. } | KeySet::SearchRange { .. }) => {
                    unreachable!("a segment deletes the records it read, each by its key")
                }
            }
        }
        let keys = KeySet::keys(written.keys().cloned().collect());
        let named = Answered {
            selection: Selection::new(keys),
            bodies: written.into_values().flatten().collect(),
            met_at: Vec::new(),
            reach: Reach::Whole,
        };

        let answered = self.answered.iter().map(|answered| answered.after(writes));
        Self::new(answered.chain([named]).collect())
    }

    pub fn answered(&self) -> &[Answered] {
        &self.answered
    }

    // The body the store held under a key when the slice was loaded, where an answer found it.
    pub fn body(&self, key: &Key) -> Option<&Body> {
        let Some((answer, position)) = self.found.get(key) else {
            return self.walked(key);
        };
        self.answered.get(*answer)?.bodies().get(*position)
    }

    fn walked(&self, key: &Key) -> Option<&Body> {
        self.ranges(key.table()).find_map(|answered| answered.walked(key))
    }

    // The answers of a range of a table's keys.
    fn ranges(&self, table: Table) -> impl Iterator<Item = &Answered> {
        let ranges = self.ranged.get(&table).into_iter().flatten();
        ranges.filter_map(|answer| self.answered.get(*answer))
    }
}

// A key in a slice: its body, known to be absent, or not loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found<'s> {
    Body(&'s Body),
    Absent,
    Lacking,
}

// Reads a slice for one run of a decision and keeps everything the run lacked, so that one load brings it all.
pub struct SliceReader<'s> {
    slice: &'s Slice,
    // Each selection the run lacked, in the order it was first asked, and the same as a set: asked twice, it is lacked once.
    lacked: Vec<Selection>,
    lacked_once: BTreeSet<Selection>,
    // The keys lacked by name leave as one selection, however many they are: a load a key would cost a host one request each.
    lacked_keys: BTreeSet<Key>,
}

impl<'s> SliceReader<'s> {
    pub fn new(slice: &'s Slice) -> Self {
        Self {
            slice,
            lacked: Vec::new(),
            lacked_once: BTreeSet::new(),
            lacked_keys: BTreeSet::new(),
        }
    }

    // A body by its key. Nothing answers for a key no answer knows: it is lacking, and the lack is kept.
    pub fn find(&mut self, key: &Key) -> Found<'s> {
        let slice = self.slice;
        if let Some(body) = slice.body(key) {
            return Found::Body(body);
        }

        let mut ranges = slice.ranges(key.table());
        if slice.absent.contains(key) || ranges.any(|answered| answered.knows(key)) {
            return Found::Absent;
        }

        self.lacked_keys.insert(key.clone());
        Found::Lacking
    }

    // The bodies of a selection in its order; none where no answer reached as far as it asks, and the lack is kept. Under a range of search keys a record stands once for each search key it was met at.
    pub fn select(&mut self, selection: &Selection) -> Option<&'s [Body]> {
        // A list of no key names no record: it is answered here, and no store is asked for nothing.
        if matches!(selection.key_set(), KeySet::Keys(keys) if keys.is_empty()) {
            return Some(&[]);
        }

        self.answer(selection)?.covered(selection)
    }

    // The search keys a walk over a range of them met its records at, in its order: what the index holds of each, whatever its body. None where no answer reached as far as the selection asks, and the lack is kept.
    pub fn met_at(&mut self, selection: &Selection) -> Option<&'s [SearchKey]> {
        self.answer(selection)?.covered_at(selection)
    }

    // The answer that reached as far as a selection asks. Here alone a lack is kept, so a selection read for its bodies and for its search keys is lacked once.
    fn answer(&mut self, selection: &Selection) -> Option<&'s Answered> {
        let slice = self.slice;
        let asked = slice.asked.get(selection.key_set()).into_iter().flatten();
        let mut answers = asked.filter_map(|answer| slice.answered.get(*answer));
        let reached = answers.find(|answered| answered.covered(selection).is_some());
        if reached.is_some() {
            return reached;
        }

        // A slice that writes are staged over may hold an answer that was asked this far and has lost records since: the store is asked past it, each time as far again.
        let asked = slice.asked.get(selection.key_set()).into_iter().flatten();
        let answers = asked.filter_map(|answer| slice.answered.get(*answer));
        let walked = answers.filter(|answered| {
            answered.stopped() && answered.selection.direction() == selection.direction()
        });
        let walked = walked.filter_map(|answered| answered.selection.limit()).max();
        let wanted = match (selection.limit(), walked) {
            (Some(limit), Some(walked)) if walked >= limit => Selection::first(
                selection.key_set().clone(),
                walked.saturating_mul(2).max(1),
                selection.direction(),
            ),
            (Some(_) | None, Some(_) | None) => selection.clone(),
        };
        if self.lacked_once.insert(wanted.clone()) {
            self.lacked.push(wanted);
        }

        None
    }

    // The bodies of every selection of one level, or none where any of them is lacking: each is asked, so one load brings them all.
    pub fn select_all(&mut self, selections: &[Selection]) -> Option<Vec<&'s [Body]>> {
        let asked: Vec<Option<&'s [Body]>> =
            selections.iter().map(|selection| self.select(selection)).collect();
        asked.into_iter().collect()
    }

    // The slice it reads, which outlives the reader.
    pub fn slice(&self) -> &'s Slice {
        self.slice
    }

    // What another reader lacked, over this slice with writes staged on it: one load brings both. Each selection stays as it was asked, since an answer is found by the very set of keys it was asked for.
    pub fn lack(&mut self, lacks: Vec<Selection>) {
        for selection in lacks {
            if self.lacked_once.insert(selection.clone()) {
                self.lacked.push(selection);
            }
        }
    }

    // Everything the run lacked: each selection as it was asked, and last the keys lacked by name, as one. The slice it read is free again, to go back with them or to be spent.
    pub fn into_lacks(self) -> Vec<Selection> {
        let mut lacks = self.lacked;
        if !self.lacked_keys.is_empty() {
            lacks.push(Selection::new(KeySet::keys(self.lacked_keys)));
        }

        lacks
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::order_key::OrderKey;

    use super::*;
    use crate::model::confirmed_row::ConfirmedRow;
    use crate::store::entity::StoredRecord;
    use crate::store::key::{Handle, KeyPart, Range, RowSet, Table};

    fn device_row(name: &str) -> Body {
        let key = Key::new(
            Table::DeviceRow,
            &["replica", "probe", name].map(KeyPart::text),
        );
        Body::new(key, Canonical::new(&Json::String(name.into())))
    }

    // A slice of one answer.
    fn loaded(selection: Selection, bodies: Vec<Body>) -> Slice {
        Slice::new(vec![Answered::new(selection, bodies).unwrap()])
    }

    #[test]
    fn what_a_selection_could_not_have_found_is_no_answer_of_it() {
        let apple = device_row("apple");
        let cherry = device_row("cherry");
        let of_another_product = Body::new(
            Key::new(
                Table::DeviceRow,
                &["replica", "other", "apple"].map(KeyPart::text),
            ),
            Canonical::new(&Json::String("apple".into())),
        );
        let of_another_table = Body::new(
            Key::new(Table::Notice, &[KeyPart::text("replica")]),
            Canonical::new(&Json::String("notice".into())),
        );

        let named = KeySet::keys(BTreeSet::from([apple.key().clone()]));
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let gesture = SearchKey::gesture(&GestureId::new("g_0001"));
        let of_gesture = KeySet::search_range(Table::DeviceRow, gesture);
        let stray = |selection: Selection, found: &[&Body]| {
            let found = found.iter().map(|body| (*body).clone());
            Answered::new(selection, found.collect()).err()
        };

        // A key the selection does not hold: none of its keys, outside its range, or of another table.
        assert_eq!(
            stray(Selection::new(named), &[&apple, &cherry]),
            Some(AnswerError::new(1))
        );
        assert_eq!(
            stray(
                Selection::new(probe_rows.clone()),
                &[&apple, &of_another_product]
            ),
            Some(AnswerError::new(1))
        );
        assert_eq!(
            stray(Selection::new(probe_rows.clone()), &[&of_another_table]),
            Some(AnswerError::new(0))
        );

        // A range of search keys names no record by its key: a body without the search key it was met at is no answer of it.
        assert_eq!(
            stray(Selection::new(of_gesture), &[&cherry]),
            Some(AnswerError::new(0))
        );

        // A key a second time, and a record past the limit.
        let first_one = Selection::first(probe_rows.clone(), 1, Direction::Ascending);
        let first_none = Selection::first(probe_rows.clone(), 0, Direction::Ascending);
        assert_eq!(
            stray(Selection::new(probe_rows), &[&apple, &cherry, &apple]),
            Some(AnswerError::new(2))
        );
        assert_eq!(
            stray(first_one, &[&apple, &cherry]),
            Some(AnswerError::new(1))
        );
        assert_eq!(stray(first_none, &[&apple]), Some(AnswerError::new(0)));
    }

    // What a host that passes a walk's direction over hands back would make a stored row read as absent.
    #[test]
    fn a_range_of_keys_answered_out_of_its_walks_order_is_no_answer_of_it() {
        let [apple, banana, cherry, damson] =
            ["apple", "banana", "cherry", "damson"].map(device_row);
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let first_two = Selection::first(probe_rows.clone(), 2, Direction::Ascending);
        let last_two = Selection::first(probe_rows.clone(), 2, Direction::Descending);
        let stray = |selection: &Selection, found: &[&Body]| {
            let found = found.iter().map(|body| (*body).clone());
            Answered::new(selection.clone(), found.collect()).err()
        };

        // The last two, downwards: from the front, or the right two upwards.
        assert_eq!(stray(&last_two, &[&damson, &cherry]), None);
        assert_eq!(
            stray(&last_two, &[&apple, &banana]),
            Some(AnswerError::new(1))
        );
        assert_eq!(
            stray(&last_two, &[&cherry, &damson]),
            Some(AnswerError::new(1))
        );

        // The first two, upwards, and a whole range, which is walked upwards too.
        assert_eq!(stray(&first_two, &[&apple, &banana]), None);
        assert_eq!(
            stray(&first_two, &[&damson, &cherry]),
            Some(AnswerError::new(1))
        );
        assert_eq!(
            stray(&Selection::new(probe_rows), &[&apple, &cherry, &banana]),
            Some(AnswerError::new(2))
        );
    }

    #[test]
    fn a_key_asked_by_name_is_absent_and_a_key_never_asked_is_not_loaded() {
        let stored = device_row("stored");
        let asked_and_missing = device_row("asked and missing");
        let never_asked = device_row("never asked");

        let asked = [stored.key().clone(), asked_and_missing.key().clone()];
        let asked = Selection::new(KeySet::keys(BTreeSet::from(asked)));
        let slice = loaded(asked, vec![stored.clone()]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(stored.key()), Found::Body(&stored));
        assert_eq!(reader.find(asked_and_missing.key()), Found::Absent);
        assert_eq!(reader.find(never_asked.key()), Found::Lacking);
        assert_eq!(
            reader.into_lacks(),
            [Selection::new(KeySet::keys(BTreeSet::from([never_asked
                .key()
                .clone()])))]
        );
    }

    #[test]
    fn a_limited_range_of_keys_knows_up_to_its_last_body_and_nothing_past_it() {
        let apple = device_row("apple");
        let cherry = device_row("cherry");
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);

        let first_two = Selection::first(probe_rows, 2, Direction::Ascending);
        let slice = loaded(first_two, vec![apple.clone(), cherry.clone()]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(cherry.key()), Found::Body(&cherry));
        assert_eq!(reader.find(device_row("banana").key()), Found::Absent);
        assert_eq!(reader.find(device_row("damson").key()), Found::Lacking);
    }

    #[test]
    fn a_limited_range_walked_downwards_knows_from_its_top_down_and_answers_no_walk_upwards() {
        let cherry = device_row("cherry");
        let damson = device_row("damson");
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);

        let first_two = Selection::first(probe_rows.clone(), 2, Direction::Ascending);
        let last_two = Selection::first(probe_rows, 2, Direction::Descending);
        let slice = loaded(last_two, vec![damson.clone(), cherry.clone()]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(cherry.key()), Found::Body(&cherry));
        assert_eq!(reader.find(device_row("elder").key()), Found::Absent);
        assert_eq!(reader.find(device_row("cranberry").key()), Found::Absent);
        assert_eq!(reader.find(device_row("banana").key()), Found::Lacking);
        assert_eq!(reader.select(&first_two), None);
    }

    #[test]
    fn an_answer_with_a_limit_of_nothing_knows_no_key_and_covers_no_longer_walk() {
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let whole = Selection::new(probe_rows.clone());
        let first_none = Selection::first(probe_rows.clone(), 0, Direction::Ascending);
        let first_one = Selection::first(probe_rows, 1, Direction::Ascending);

        let slice = loaded(first_none.clone(), Vec::new());
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(device_row("apple").key()), Found::Lacking);
        assert_eq!(reader.select(&first_none), Some(&[][..]));
        assert_eq!(reader.select(&first_one), None);
        assert_eq!(reader.select(&whole), None);
    }

    #[test]
    fn a_range_of_keys_that_ended_before_its_limit_knows_every_key_it_holds() {
        let apple = device_row("apple");
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let other_product = Key::new(
            Table::DeviceRow,
            &["replica", "other", "apple"].map(KeyPart::text),
        );

        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let first_two = Selection::first(probe_rows, 2, Direction::Ascending);
        let slice = loaded(first_two, vec![apple]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(device_row("damson").key()), Found::Absent);
        assert_eq!(reader.find(&other_product), Found::Lacking);
    }

    // The queue's list of one scope, and what it holds: one entry that wrote two cards, so it stands at two places, and a second at a third.
    fn queued_cards() -> (KeySet, [Met; 3]) {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();
        let writing = |local_id: &str| {
            let parts = [handle.as_str(), local_id, "writing"].map(KeyPart::text);
            Body::new(
                Key::new(Table::OutboxEntry, &parts),
                Canonical::new(&Json::String(local_id.into())),
            )
        };
        let place = |order_key: &str| {
            let order_key = OrderKey::new(order_key).unwrap();
            SearchKey::queued_place(&handle, &scope, "card", "ord", &order_key)
        };

        let list = SearchKey::queued_list(&handle, &scope, "card", "ord");
        let cards = KeySet::list(Table::OutboxEntry, list, None);
        let met = [
            Met::new(place("a1"), writing("g_0001/0")),
            Met::new(place("a2"), writing("g_0001/0")),
            Met::new(place("a3"), writing("g_0002/0")),
        ];
        (cards, met)
    }

    // What both stores answer by themselves: the first two entries of the index, which are one record twice. Read as one record, the list would end before its third place.
    #[test]
    fn a_limit_over_search_keys_counts_each_search_key_a_record_is_met_at() {
        let (cards, [first_place, second_place, third_place]) = queued_cards();
        let first_entry = first_place.body().clone();
        let second_entry = third_place.body().clone();
        let whole = Selection::new(cards.clone());
        let first_one = Selection::first(cards.clone(), 1, Direction::Ascending);
        let first_two = Selection::first(cards.clone(), 2, Direction::Ascending);
        let first_three = Selection::first(cards, 3, Direction::Ascending);

        let met = vec![first_place.clone(), second_place.clone()];
        let answered = Answered::met(first_two.clone(), met).unwrap();
        assert!(answered.stopped());

        let slice = Slice::new(vec![answered]);
        let mut reader = SliceReader::new(&slice);
        let twice = [first_entry.clone(), first_entry.clone()];
        assert_eq!(reader.select(&first_one), Some(&twice[..1]));
        assert_eq!(reader.select(&first_two), Some(&twice[..]));
        assert_eq!(reader.select(&first_three), None);
        assert_eq!(reader.met_at(&first_three), None);
        assert_eq!(reader.select(&whole), None);
        // It tells of no key: a record it did not meet may hold no search key of the range.
        assert_eq!(reader.find(second_entry.key()), Found::Lacking);

        // A walk read for its bodies and for the search keys it met them at is lacked once.
        let second_entry_named = KeySet::keys(BTreeSet::from([second_entry.key().clone()]));
        assert_eq!(
            reader.into_lacks(),
            [
                first_three.clone(),
                whole.clone(),
                Selection::new(second_entry_named)
            ]
        );

        // The list walked whole answers every shorter walk of it.
        let met = vec![
            first_place.clone(),
            second_place.clone(),
            third_place.clone(),
        ];
        let slice = Slice::new(vec![Answered::met(whole, met.clone()).unwrap()]);
        let mut reader = SliceReader::new(&slice);
        let thrice = [first_entry.clone(), first_entry, second_entry];
        assert_eq!(reader.select(&first_two), Some(&thrice[..2]));
        assert_eq!(reader.select(&first_three), Some(&thrice[..]));

        // The search keys it met them at stand as the bodies do, and are cut where they are.
        let places =
            [&first_place, &second_place, &third_place].map(|met| met.search_key().clone());
        assert_eq!(reader.met_at(&first_two), Some(&places[..2]));

        // An entry past the limit is none the walk met.
        assert_eq!(
            Answered::met(first_two, met).err(),
            Some(AnswerError::new(2))
        );
    }

    // The two walks that reach two rows of three, with one row put before what each reached, one past it, and one it reached deleted. Each knows what it knew: a row that moved in is there, one that moved out is absent, and past its reach it tells of nothing it was not told by name.
    #[test]
    fn writes_staged_over_a_walk_move_its_rows_and_never_its_reach() {
        let [apple, banana, cherry, damson, elder] =
            ["apple", "banana", "cherry", "damson", "elder"].map(device_row);
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let first_one = Selection::first(probe_rows.clone(), 1, Direction::Ascending);
        let first_two = Selection::first(probe_rows.clone(), 2, Direction::Ascending);
        let last_two = Selection::first(probe_rows.clone(), 2, Direction::Descending);
        let put = |body: &Body| StoreWrite::Put(StoredRecord::new(body.clone(), Vec::new()));
        let delete =
            |body: &Body| StoreWrite::Delete(KeySet::keys(BTreeSet::from([body.key().clone()])));

        let upwards = loaded(first_two.clone(), vec![apple.clone(), cherry.clone()]);
        let upwards = upwards.after(&[&delete(&apple), &put(&banana), &put(&elder)]);
        let mut reader = SliceReader::new(&upwards);
        assert_eq!(
            reader.select(&first_two),
            Some(&[banana.clone(), cherry.clone()][..])
        );
        assert_eq!(reader.find(apple.key()), Found::Absent);
        assert_eq!(reader.find(elder.key()), Found::Body(&elder));
        assert_eq!(reader.find(damson.key()), Found::Lacking);

        // Downwards, the row put past its reach is none of the walk's.
        let downwards = loaded(last_two.clone(), vec![elder.clone(), cherry.clone()]);
        let downwards = downwards.after(&[&put(&damson), &put(&apple)]);
        let mut reader = SliceReader::new(&downwards);
        assert_eq!(reader.select(&last_two), Some(&[elder.clone(), damson][..]));
        assert_eq!(reader.find(banana.key()), Found::Lacking);

        // One of the two gone, the walk holds the other alone: the row past its reach is not taken for the second.
        let shortened = loaded(first_two.clone(), vec![apple.clone(), cherry.clone()]);
        let shortened = shortened.after(&[&delete(&apple), &put(&elder)]);
        let mut reader = SliceReader::new(&shortened);
        assert_eq!(reader.select(&first_one), Some(&[cherry.clone()][..]));
        assert_eq!(reader.select(&first_two), None);

        // A walk that lost what it had met asks further than it was asked before, and does not take the rest for missing.
        let emptied = loaded(first_two.clone(), vec![apple.clone(), cherry.clone()]);
        let emptied = emptied.after(&[&delete(&apple), &delete(&cherry)]);
        let mut reader = SliceReader::new(&emptied);
        assert_eq!(reader.select(&first_one), None);
        assert_eq!(
            reader.into_lacks(),
            [Selection::first(probe_rows, 4, Direction::Ascending)]
        );
    }

    #[test]
    fn a_record_staged_at_other_search_keys_leaves_the_places_it_stood_at() {
        let (cards, [first_place, second_place, third_place]) = queued_cards();
        let whole = Selection::new(cards);
        let met = vec![first_place.clone(), second_place.clone()];
        let slice = Slice::new(vec![Answered::met(whole.clone(), met).unwrap()]);

        // The entry of the first two places stands now at the third alone.
        let moved = StoredRecord::new(
            first_place.body().clone(),
            vec![third_place.search_key().clone()],
        );
        let slice = slice.after(&[&StoreWrite::Put(moved)]);

        let mut reader = SliceReader::new(&slice);
        assert_eq!(
            reader.select(&whole),
            Some(&[first_place.body().clone()][..])
        );
        assert_eq!(
            reader.met_at(&whole),
            Some(&[third_place.search_key().clone()][..])
        );
    }

    #[test]
    fn a_record_met_at_a_search_key_its_range_does_not_hold_is_no_answer_of_it() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
        let id = |id: &str| RecordId::new(&Json::String(id.into())).unwrap();
        let small_note = Body::new(
            ConfirmedRow::key(&row_set, "note", &id("noteAAAA0001")),
            Canonical::new(&Json::String("Small note".into())),
        );
        let big_task = id("cardAAAA0001");
        let small_task = id("cardAAAA0002");

        let under_big_task = Selection::new(KeySet::children(&row_set, "note", &big_task));
        let under_small_task = Selection::new(KeySet::children(&row_set, "note", &small_task));
        let names_small_task = SearchKey::parent(&row_set, "note", &small_task);
        let met = vec![Met::new(names_small_task.clone(), small_note.clone())];

        // The children of two parents, answered to each other: the note names the small task alone.
        assert_eq!(
            Answered::met(under_small_task, met.clone()).map(|_| ()),
            Ok(())
        );
        assert_eq!(
            Answered::met(under_big_task, met.clone()).err(),
            Some(AnswerError::new(0))
        );

        // A record of another table at a search key of the range, and a walk of keys answered by what a walk of search keys met.
        let acts_under_small_task =
            Selection::new(KeySet::search_range(Table::ReversibleAct, names_small_task));
        let rows = Selection::new(KeySet::row_set(&row_set));
        assert_eq!(
            Answered::met(acts_under_small_task, met.clone()).err(),
            Some(AnswerError::new(0))
        );
        assert_eq!(Answered::met(rows, met).err(), Some(AnswerError::new(0)));
    }

    #[test]
    fn a_range_of_search_keys_answered_out_of_its_walks_order_is_no_answer_of_it() {
        let (cards, [first_place, second_place, third_place]) = queued_cards();
        let whole = Selection::new(cards.clone());
        let last_two = Selection::first(cards, 2, Direction::Descending);
        let stray = |selection: &Selection, met: &[&Met]| {
            let met = met.iter().map(|entry| (*entry).clone());
            Answered::met(selection.clone(), met.collect()).err()
        };

        // The last two, downwards: from the front, or the right two upwards.
        assert_eq!(stray(&last_two, &[&third_place, &second_place]), None);
        assert_eq!(
            stray(&last_two, &[&first_place, &second_place]),
            Some(AnswerError::new(1))
        );
        assert_eq!(
            stray(&last_two, &[&second_place, &third_place]),
            Some(AnswerError::new(1))
        );

        // One entry of the index is met once, though its record may be met again at another.
        assert_eq!(
            stray(&whole, &[&first_place, &first_place]),
            Some(AnswerError::new(1))
        );

        // Under one search key records are met in the order of their own keys, whichever way the walk goes.
        let shares_the_second = Met::new(
            second_place.search_key().clone(),
            third_place.body().clone(),
        );
        assert_eq!(stray(&whole, &[&second_place, &shares_the_second]), None);
        assert_eq!(
            stray(&whole, &[&shares_the_second, &second_place]),
            Some(AnswerError::new(1))
        );
        assert_eq!(stray(&last_two, &[&shares_the_second, &second_place]), None);
        assert_eq!(
            stray(&last_two, &[&second_place, &shares_the_second]),
            Some(AnswerError::new(1))
        );
    }

    #[test]
    fn a_range_that_found_nothing_is_empty_and_a_range_never_asked_is_not_loaded() {
        let asked = Selection::new(KeySet::search_range(
            Table::Notice,
            SearchKey::gesture(&GestureId::new("g_0001")),
        ));
        let never_asked = Selection::new(KeySet::search_range(
            Table::Notice,
            SearchKey::gesture(&GestureId::new("g_0002")),
        ));

        let slice = Slice::new(vec![Answered::met(asked.clone(), Vec::new()).unwrap()]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.select(&asked), Some(&[][..]));
        assert_eq!(reader.select(&never_asked), None);
    }

    #[test]
    fn a_list_of_no_key_is_answered_nothing_and_is_never_lacked() {
        let no_key = Selection::new(KeySet::keys(BTreeSet::new()));
        let nothing_loaded = Slice::default();
        let mut reader = SliceReader::new(&nothing_loaded);

        assert_eq!(reader.select(&no_key), Some(&[][..]));
        assert_eq!(reader.into_lacks(), []);
    }

    #[test]
    fn one_run_keeps_every_lack_it_meets_each_once_and_the_keys_it_lacks_as_one_selection() {
        let slice = Slice::new(Vec::new());
        let mut reader = SliceReader::new(&slice);
        let first_key = device_row("first").key().clone();
        let second_key = device_row("second").key().clone();
        let probe_rows = Selection::new(KeySet::key_range(
            Table::DeviceRow,
            Range::new(&["replica", "probe"].map(KeyPart::text)),
        ));

        reader.find(&first_key);
        reader.select(&probe_rows);
        reader.find(&second_key);
        reader.find(&first_key);

        reader.select(&probe_rows);

        let lacks = [
            probe_rows,
            Selection::new(KeySet::keys(BTreeSet::from([first_key, second_key]))),
        ];
        assert_eq!(reader.into_lacks(), lacks);
    }

    // A count of work: what a Delete of five thousand records lacks by name is one load, and its answer one that every later find asks.
    #[test]
    fn the_keys_one_run_lacks_by_name_leave_as_one_selection_however_many_they_are() {
        let rows: Vec<Body> = (0..5000).map(|row| device_row(&format!("row {row:04}"))).collect();
        let nothing = Slice::new(Vec::new());

        let mut reader = SliceReader::new(&nothing);
        let lacking = rows.iter().filter(|row| reader.find(row.key()) == Found::Lacking).count();
        let lacks = reader.into_lacks();

        let named = lacks.iter().map(|selection| match selection.key_set() {
            KeySet::Keys(keys) => keys.len(),
            KeySet::KeyRange { .. } | KeySet::SearchRange { .. } => 0,
        });
        assert_eq!(lacking, 5000);
        assert_eq!(named.collect::<Vec<usize>>(), [5000]);

        // The one answer to it tells of each of them, found or not, so the next run lacks nothing.
        let found: Vec<Body> = rows.iter().step_by(2).cloned().collect();
        let answered = Slice::new(vec![Answered::new(lacks[0].clone(), found).unwrap()]);
        let mut reader = SliceReader::new(&answered);
        let told = rows.iter().filter(|row| reader.find(row.key()) != Found::Lacking).count();
        assert_eq!(answered.answered().len(), 1);
        assert_eq!(told, 5000);
        assert_eq!(reader.into_lacks(), []);
    }

    // The slice looks an answer up by its key set and by its table: an answer that came later, or beside others, tells as much as one alone.
    #[test]
    fn among_many_answers_each_key_and_selection_is_told_by_the_answer_that_can_tell() {
        let apple = device_row("apple");
        let banana = device_row("banana");
        let under_probe = Range::new(&["replica", "probe"].map(KeyPart::text));
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let first_one = Selection::first(probe_rows.clone(), 1, Direction::Ascending);
        let whole = Selection::new(probe_rows);

        let notice = Key::new(Table::Notice, &[KeyPart::text("replica")]);
        let named = Selection::new(KeySet::keys(BTreeSet::from([notice.clone()])));
        let acts = Selection::new(KeySet::table(Table::ReversibleAct));

        let slice = Slice::new(vec![
            Answered::new(first_one.clone(), vec![apple.clone()]).unwrap(),
            Answered::new(named, Vec::new()).unwrap(),
            Answered::new(whole.clone(), vec![apple.clone(), banana.clone()]).unwrap(),
        ]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.select(&first_one), Some(&[apple.clone()][..]));
        assert_eq!(reader.select(&whole), Some(&[apple, banana][..]));
        assert_eq!(reader.find(device_row("cherry").key()), Found::Absent);
        assert_eq!(reader.find(&notice), Found::Absent);

        let act = Key::new(Table::ReversibleAct, &[KeyPart::text("replica")]);
        assert_eq!(reader.find(&act), Found::Lacking);
        assert_eq!(reader.select(&acts), None);
        assert_eq!(reader.select(&acts), None);

        let lacks = [acts, Selection::new(KeySet::keys(BTreeSet::from([act])))];
        assert_eq!(reader.into_lacks(), lacks);
    }

    #[test]
    fn a_level_asked_whole_keeps_every_lack_of_it_and_answers_once_none_is_lacking() {
        let stored = device_row("stored");
        let probe_rows = Selection::new(KeySet::key_range(
            Table::DeviceRow,
            Range::new(&["replica", "probe"].map(KeyPart::text)),
        ));
        let notices = Selection::new(KeySet::table(Table::Notice));
        let acts = Selection::new(KeySet::table(Table::ReversibleAct));
        let slice = loaded(probe_rows.clone(), vec![stored.clone()]);

        let mut lacking = SliceReader::new(&slice);
        let level = [notices.clone(), probe_rows.clone(), acts.clone()];
        let answered = lacking.select_all(&level);
        assert_eq!(answered, None);
        assert_eq!(lacking.into_lacks(), [notices, acts]);

        let mut loaded = SliceReader::new(&slice);
        let answered = loaded.select_all(&[probe_rows]);
        assert_eq!(answered, Some(vec![&[stored][..]]));
        assert_eq!(loaded.into_lacks(), []);
    }
}
