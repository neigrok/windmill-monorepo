use std::collections::BTreeMap;

use crate::store::body::Body;
use crate::store::key::Key;
use crate::store::selection::{Direction, KeySet, Selection};

// One selection and the bodies a store found for it, in the selection's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    selection: Selection,
    bodies: Vec<Body>,
}

impl Answered {
    pub fn new(selection: Selection, bodies: Vec<Body>) -> Self {
        Self { selection, bodies }
    }

    pub fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    // Whether the answer stopped at its limit and not at its range's end: past its last body it says nothing.
    pub fn stopped(&self) -> bool {
        self.selection.limit().is_some_and(|limit| self.bodies.len() >= limit)
    }

    // Whether it says if a key is stored: one asked by name, or within an asked range of keys no further than it reached.
    pub fn knows(&self, key: &Key) -> bool {
        match self.selection.key_set() {
            KeySet::Keys(keys) => keys.contains(key),
            KeySet::KeyRange { table, range } => {
                if *table != key.table() || !range.holds(key.parts()) {
                    return false;
                }
                if !self.stopped() {
                    return true;
                }
                // An answer that stopped before its first body, at a limit of nothing, reached no key.
                let Some(reached) = self.bodies.last() else {
                    return false;
                };
                match self.selection.direction() {
                    Direction::Ascending => key <= reached.key(),
                    Direction::Descending => key >= reached.key(),
                }
            }
            KeySet::SearchRange { .. } => false,
        }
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
}

// What one transaction loaded: each selection asked, with its answer, and where each body it found stands among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slice {
    answered: Vec<Answered>,
    found: BTreeMap<Key, (usize, usize)>,
}

impl Slice {
    pub fn new(answered: Vec<Answered>) -> Self {
        let mut found = BTreeMap::new();
        for (answer, answered) in answered.iter().enumerate() {
            for (position, body) in answered.bodies().iter().enumerate() {
                found.entry(body.key().clone()).or_insert((answer, position));
            }
        }

        Self { answered, found }
    }

    pub fn answered(&self) -> &[Answered] {
        &self.answered
    }

    // The body the store held under a key when the slice was loaded, where an answer found it.
    pub fn body(&self, key: &Key) -> Option<&Body> {
        let (answer, position) = self.found.get(key)?;
        self.answered.get(*answer)?.bodies().get(*position)
    }
}

// A key in a slice: its body, known to be absent, or not loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found<'s> {
    Body(&'s Body),
    Absent,
    Lacking,
}

// Reads a slice for one run of a decision and keeps every selection the run lacked, so that one load brings them all.
pub struct SliceReader<'s> {
    slice: &'s Slice,
    lacks: Vec<Selection>,
}

impl<'s> SliceReader<'s> {
    pub fn new(slice: &'s Slice) -> Self {
        Self {
            slice,
            lacks: Vec::new(),
        }
    }

    // A body by its key. Nothing answers for a key no answer knows: it is lacking, and the lack is kept.
    pub fn find(&mut self, key: &Key) -> Found<'s> {
        let slice = self.slice;
        if let Some(body) = slice.body(key) {
            return Found::Body(body);
        }

        if slice.answered.iter().any(|answered| answered.knows(key)) {
            return Found::Absent;
        }

        self.lack(Selection::new(KeySet::keys(vec![key.clone()])));
        Found::Lacking
    }

    // The bodies of a selection in its order; none where no answer reached as far as it asks, and the lack is kept.
    pub fn select(&mut self, selection: &Selection) -> Option<&'s [Body]> {
        let slice = self.slice;
        let covered = slice.answered.iter().find_map(|answered| answered.covered(selection));
        if covered.is_none() {
            self.lack(selection.clone());
        }

        covered
    }

    pub fn lack(&mut self, selection: Selection) {
        if !self.lacks.contains(&selection) {
            self.lacks.push(selection);
        }
    }

    pub fn lacks(&self) -> &[Selection] {
        &self.lacks
    }
}

#[cfg(test)]
mod tests {
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;

    use super::*;
    use crate::store::key::{KeyPart, Range, SearchKey, Table};

    fn device_row(name: &str) -> Body {
        let key = Key::new(
            Table::DeviceRow,
            ["replica", "probe", name].map(KeyPart::text).to_vec(),
        );
        Body::new(key, Canonical::new(&Json::String(name.into())))
    }

    #[test]
    fn a_key_asked_by_name_is_absent_and_a_key_never_asked_is_not_loaded() {
        let stored = device_row("stored");
        let asked_and_missing = device_row("asked and missing");
        let never_asked = device_row("never asked");

        let asked = KeySet::keys(vec![stored.key().clone(), asked_and_missing.key().clone()]);
        let slice = Slice::new(vec![Answered::new(
            Selection::new(asked),
            vec![stored.clone()],
        )]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(stored.key()), Found::Body(&stored));
        assert_eq!(reader.find(asked_and_missing.key()), Found::Absent);
        assert_eq!(reader.find(never_asked.key()), Found::Lacking);
        assert_eq!(
            reader.lacks(),
            [Selection::new(KeySet::keys(vec![
                never_asked.key().clone()
            ]))]
        );
    }

    #[test]
    fn a_limited_range_of_keys_knows_up_to_its_last_body_and_nothing_past_it() {
        let apple = device_row("apple");
        let cherry = device_row("cherry");
        let under_probe = Range::new(["replica", "probe"].map(KeyPart::text).to_vec());
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);

        let first_two = Selection::first(probe_rows, 2, Direction::Ascending);
        let slice = Slice::new(vec![Answered::new(
            first_two,
            vec![apple.clone(), cherry.clone()],
        )]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(cherry.key()), Found::Body(&cherry));
        assert_eq!(reader.find(device_row("banana").key()), Found::Absent);
        assert_eq!(reader.find(device_row("damson").key()), Found::Lacking);
    }

    #[test]
    fn a_limited_range_walked_downwards_knows_from_its_top_down_to_its_last_body() {
        let cherry = device_row("cherry");
        let damson = device_row("damson");
        let under_probe = Range::new(["replica", "probe"].map(KeyPart::text).to_vec());
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);

        let last_two = Selection::first(probe_rows, 2, Direction::Descending);
        let slice = Slice::new(vec![Answered::new(
            last_two,
            vec![damson.clone(), cherry.clone()],
        )]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(cherry.key()), Found::Body(&cherry));
        assert_eq!(reader.find(device_row("elder").key()), Found::Absent);
        assert_eq!(reader.find(device_row("cranberry").key()), Found::Absent);
        assert_eq!(reader.find(device_row("banana").key()), Found::Lacking);
    }

    #[test]
    fn an_answer_with_a_limit_of_nothing_knows_no_key_and_covers_no_longer_walk() {
        let under_probe = Range::new(["replica", "probe"].map(KeyPart::text).to_vec());
        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let whole = Selection::new(probe_rows.clone());
        let first_none = Selection::first(probe_rows.clone(), 0, Direction::Ascending);
        let first_one = Selection::first(probe_rows, 1, Direction::Ascending);

        let slice = Slice::new(vec![Answered::new(first_none.clone(), Vec::new())]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(device_row("apple").key()), Found::Lacking);
        assert_eq!(reader.select(&first_none), Some(&[][..]));
        assert_eq!(reader.select(&first_one), None);
        assert_eq!(reader.select(&whole), None);
    }

    #[test]
    fn a_range_of_keys_that_ended_before_its_limit_knows_every_key_it_holds() {
        let apple = device_row("apple");
        let under_probe = Range::new(["replica", "probe"].map(KeyPart::text).to_vec());
        let other_product = Key::new(
            Table::DeviceRow,
            ["replica", "other", "apple"].map(KeyPart::text).to_vec(),
        );

        let probe_rows = KeySet::key_range(Table::DeviceRow, under_probe);
        let first_two = Selection::first(probe_rows, 2, Direction::Ascending);
        let slice = Slice::new(vec![Answered::new(first_two, vec![apple])]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.find(device_row("damson").key()), Found::Absent);
        assert_eq!(reader.find(&other_product), Found::Lacking);
    }

    #[test]
    fn a_limited_range_of_search_keys_answers_as_far_as_it_reached_and_tells_of_no_key() {
        let apple = device_row("apple");
        let cherry = device_row("cherry");
        let gesture = SearchKey::gesture(&sync_core::id::GestureId::new("g_0001"));

        let of_gesture = KeySet::search_range(Table::DeviceRow, gesture);
        let whole = Selection::new(of_gesture.clone());
        let first_two = Selection::first(of_gesture.clone(), 2, Direction::Ascending);
        let slice = Slice::new(vec![Answered::new(
            first_two.clone(),
            vec![apple.clone(), cherry.clone()],
        )]);
        let mut reader = SliceReader::new(&slice);

        let first_one = Selection::first(of_gesture.clone(), 1, Direction::Ascending);
        let first_three = Selection::first(of_gesture, 3, Direction::Ascending);
        assert_eq!(reader.select(&first_one), Some(&[apple.clone()][..]));
        assert_eq!(reader.select(&first_two), Some(&[apple, cherry][..]));
        assert_eq!(reader.select(&first_three), None);
        assert_eq!(reader.select(&whole), None);
        assert_eq!(reader.find(device_row("banana").key()), Found::Lacking);
    }

    #[test]
    fn a_range_that_found_nothing_is_empty_and_a_range_never_asked_is_not_loaded() {
        let asked = Selection::new(KeySet::search_range(
            Table::Notice,
            SearchKey::gesture(&sync_core::id::GestureId::new("g_0001")),
        ));
        let never_asked = Selection::new(KeySet::search_range(
            Table::Notice,
            SearchKey::gesture(&sync_core::id::GestureId::new("g_0002")),
        ));

        let slice = Slice::new(vec![Answered::new(asked.clone(), Vec::new())]);
        let mut reader = SliceReader::new(&slice);

        assert_eq!(reader.select(&asked), Some(&[][..]));
        assert_eq!(reader.select(&never_asked), None);
    }

    #[test]
    fn one_run_keeps_every_lack_it_meets_and_each_once() {
        let slice = Slice::new(Vec::new());
        let mut reader = SliceReader::new(&slice);
        let first_key = device_row("first").key().clone();
        let second_key = device_row("second").key().clone();
        let probe_rows = Selection::new(KeySet::key_range(
            Table::DeviceRow,
            Range::new(["replica", "probe"].map(KeyPart::text).to_vec()),
        ));

        reader.find(&first_key);
        reader.select(&probe_rows);
        reader.find(&second_key);
        reader.find(&first_key);

        let lacks = [
            Selection::new(KeySet::keys(vec![first_key])),
            probe_rows,
            Selection::new(KeySet::keys(vec![second_key])),
        ];
        assert_eq!(reader.lacks(), lacks);
    }
}
