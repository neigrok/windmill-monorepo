use std::collections::{HashMap, HashSet, VecDeque};

use product_journal::day::Day;

use crate::errors::EmbeddingCount;
use crate::ids::PassageId;
use crate::passages::{Identity, Passage};
use crate::retrieval::{EmbeddedPassage, Embedding};
use crate::versions::EmbedVersion;

// A passage as its row holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredPassage {
    id: PassageId,
    passage: Passage,
    embedding: Embedding,
    embed: EmbedVersion,
}

impl StoredPassage {
    pub fn new(
        id: PassageId,
        passage: Passage,
        embedding: Embedding,
        embed: EmbedVersion,
    ) -> StoredPassage {
        StoredPassage {
            id,
            passage,
            embedding,
            embed,
        }
    }

    pub fn id(&self) -> PassageId {
        self.id
    }

    pub fn passage(&self) -> &Passage {
        &self.passage
    }

    // As selection reads it, on the day of its page.
    pub fn into_embedded(self, day: Day) -> EmbeddedPassage {
        let text = self.passage.text().to_owned();

        EmbeddedPassage::new(self.id, day, text, self.embedding)
    }
}

// A passage to store. One without an id is new, and storage mints its id.
#[derive(Clone, Debug, PartialEq)]
pub struct CutPassage {
    id: Option<PassageId>,
    passage: Passage,
    embedding: Embedding,
}

impl CutPassage {
    fn new(id: Option<PassageId>, passage: Passage, embedding: Embedding) -> CutPassage {
        CutPassage {
            id,
            passage,
            embedding,
        }
    }

    pub fn id(&self) -> Option<PassageId> {
        self.id
    }

    pub fn passage(&self) -> &Passage {
        &self.passage
    }

    pub fn embedding(&self) -> &Embedding {
        &self.embedding
    }
}

// A passage of the new cut, with the id its text had on the page before, and its vector where that still holds.
#[derive(Clone, Debug, PartialEq)]
struct ReconciledPassage {
    id: Option<PassageId>,
    passage: Passage,
    embedding: Option<Embedding>,
}

impl ReconciledPassage {
    // A vector is of the very bytes the embedder read, and an identity forgives a blank.
    fn new(
        passage: Passage,
        held: Option<&StoredPassage>,
        embed: &EmbedVersion,
    ) -> ReconciledPassage {
        let embedding = held
            .filter(|held| held.embed == *embed && held.passage.text() == passage.text())
            .map(|held| held.embedding.clone());

        ReconciledPassage {
            id: held.map(StoredPassage::id),
            passage,
            embedding,
        }
    }
}

// A page's new passages told apart from those it had, before the embedder is asked.
#[derive(Clone, Debug, PartialEq)]
pub struct ReconciledPassages {
    passages: Vec<ReconciledPassage>,
    vanished: Vec<PassageId>,
    embed: EmbedVersion,
    is_placed_anew: bool,
}

impl ReconciledPassages {
    // By what they say and never by their place. Of equal texts the first keeps the first id.
    pub fn new(
        stored: &[StoredPassage],
        fresh: Vec<Passage>,
        embed: &EmbedVersion,
    ) -> ReconciledPassages {
        let mut waiting: HashMap<Identity, VecDeque<&StoredPassage>> = HashMap::new();
        for held in stored {
            waiting.entry(Identity::new(held.passage.text())).or_default().push_back(held);
        }

        let mut passages = Vec::new();
        for passage in fresh {
            let held =
                waiting.get_mut(&Identity::new(passage.text())).and_then(VecDeque::pop_front);
            passages.push(ReconciledPassage::new(passage, held, embed));
        }

        let kept: HashSet<PassageId> = passages.iter().filter_map(|passage| passage.id).collect();
        let vanished = stored.iter().map(StoredPassage::id).filter(|id| !kept.contains(id));

        ReconciledPassages {
            vanished: vanished.collect(),
            passages,
            embed: embed.clone(),
            is_placed_anew: stored.iter().any(|held| held.embed != *embed),
        }
    }

    // What the embedder is to be asked, in order. Nothing to ask is no call.
    pub fn unplaced(&self) -> Vec<&str> {
        let unplaced = self.passages.iter().filter(|passage| passage.embedding.is_none());
        unplaced.map(|passage| passage.passage.text()).collect()
    }

    pub fn place(self, embeddings: Vec<Embedding>) -> Result<PagePassages, EmbeddingCount> {
        let asked = self.unplaced().len();
        if embeddings.len() != asked {
            return Err(EmbeddingCount::new(asked, embeddings.len()));
        }

        // Vectors of two embedders are never compared, so one placed anew is found where it was not before.
        let is_changed = self.is_placed_anew
            || !self.vanished.is_empty()
            || self.passages.iter().any(|passage| passage.id.is_none());

        let mut answers = embeddings.into_iter();
        let placed = self.passages.into_iter().filter_map(|passage| {
            let embedding = passage.embedding.or_else(|| answers.next())?;
            Some(CutPassage::new(passage.id, passage.passage, embedding))
        });

        Ok(PagePassages::new(
            placed.collect(),
            self.vanished,
            self.embed,
            is_changed,
        ))
    }
}

// All that is to be stored of a page's passages, in place of what was.
#[derive(Clone, Debug, PartialEq)]
pub struct PagePassages {
    passages: Vec<CutPassage>,
    vanished: Vec<PassageId>,
    embed: EmbedVersion,
    is_changed: bool,
}

impl PagePassages {
    fn new(
        passages: Vec<CutPassage>,
        vanished: Vec<PassageId>,
        embed: EmbedVersion,
        is_changed: bool,
    ) -> PagePassages {
        PagePassages {
            passages,
            vanished,
            embed,
            is_changed,
        }
    }

    pub fn passages(&self) -> &[CutPassage] {
        &self.passages
    }

    // Those the page had and has no more. An echo of one, on either side, goes with it.
    pub fn vanished(&self) -> &[PassageId] {
        &self.vanished
    }

    // What placed every one of them.
    pub fn embed(&self) -> &EmbedVersion {
        &self.embed
    }

    // Whether another page could now find here what it did not before, or no longer find what it did.
    pub fn is_changed(&self) -> bool {
        self.is_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served() -> EmbedVersion {
        EmbedVersion::new("served")
    }

    fn embedding(component: f32) -> Embedding {
        Embedding::new(vec![component]).unwrap()
    }

    // A passage stored under this id, whose vector is its id too.
    fn stored(id: u8, text: &str) -> StoredPassage {
        StoredPassage::new(
            PassageId::new(i64::from(id)),
            Passage::new(0, text.to_owned()),
            embedding(f32::from(id)),
            served(),
        )
    }

    fn fresh(texts: &[&str]) -> Vec<Passage> {
        texts.iter().map(|text| Passage::new(0, (*text).to_owned())).collect()
    }

    // The ids of the new passages, none where one is to be minted.
    fn kept_ids(stored: &[StoredPassage], texts: &[&str]) -> Vec<Option<i64>> {
        let reconciled = ReconciledPassages::new(stored, fresh(texts), &served());
        reconciled.passages.iter().map(|passage| passage.id.map(PassageId::value)).collect()
    }

    #[test]
    fn a_passage_keeps_its_id_wherever_it_moves() {
        let page = [
            stored(11, "slept badly."),
            stored(12, "rain."),
            stored(13, "called mum."),
        ];

        assert_eq!(
            kept_ids(&page, &["called mum.", "new line.", "  slept \n badly. "]),
            [Some(13), None, Some(11)]
        );
        assert_eq!(kept_ids(&page, &["slept badly", "Rain."]), [None, None]);
    }

    #[test]
    fn equal_passages_keep_their_ids_in_order_and_one_more_is_new() {
        let page = [
            stored(11, "tired."),
            stored(12, "rain."),
            stored(13, "tired."),
        ];

        assert_eq!(
            kept_ids(&page, &["tired.", "tired.", "rain.", "tired."]),
            [Some(11), Some(13), Some(12), None]
        );
    }

    #[test]
    fn only_a_text_the_embedder_has_not_read_is_placed_again() {
        let elsewhere = StoredPassage::new(
            PassageId::new(13),
            Passage::new(0, "called mum.".to_owned()),
            embedding(13.0),
            EmbedVersion::new("older"),
        );
        let page = [
            stored(11, "slept badly."),
            stored(12, "rain again."),
            elsewhere,
        ];
        let texts = ["new line.", "slept badly.", "rain  again.", "called mum."];

        let reconciled = ReconciledPassages::new(&page, fresh(&texts), &served());
        assert_eq!(
            reconciled.unplaced(),
            ["new line.", "rain  again.", "called mum."]
        );

        let placed =
            reconciled.place(vec![embedding(1.0), embedding(2.0), embedding(3.0)]).unwrap();
        let rows: Vec<(Option<i64>, &str, f32)> = placed
            .passages()
            .iter()
            .map(|passage| {
                let id = passage.id().map(PassageId::value);
                (
                    id,
                    passage.passage().text(),
                    passage.embedding().components()[0],
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (None, "new line.", 1.0),
                (Some(11), "slept badly.", 11.0),
                (Some(12), "rain  again.", 2.0),
                (Some(13), "called mum.", 3.0),
            ]
        );
    }

    #[test]
    fn a_page_is_changed_where_it_says_something_new_or_no_longer_does() {
        let page = [stored(11, "slept badly."), stored(12, "rain.")];
        let change = |texts: &[&str]| {
            let reconciled = ReconciledPassages::new(&page, fresh(texts), &served());
            let asked = reconciled.unplaced().len();
            let placed = reconciled.place(vec![embedding(1.0); asked]).unwrap();
            let vanished: Vec<i64> = placed.vanished().iter().map(|id| id.value()).collect();
            (placed.is_changed(), vanished)
        };

        assert_eq!(change(&["rain.", "slept  badly."]), (false, vec![]));
        assert_eq!(change(&["rain."]), (true, vec![11]));
        assert_eq!(
            change(&["rain.", "slept badly.", "new line."]),
            (true, vec![])
        );
        assert_eq!(change(&["slept well."]), (true, vec![11, 12]));

        let still_empty = ReconciledPassages::new(&[], vec![], &served()).place(vec![]).unwrap();
        assert!(!still_empty.is_changed());
    }

    #[test]
    fn a_page_another_embedder_places_is_changed_though_every_word_and_id_stands() {
        let page = [stored(11, "slept badly."), stored(12, "rain.")];
        let newer = EmbedVersion::new("newer");

        let reconciled = ReconciledPassages::new(&page, fresh(&["slept badly.", "rain."]), &newer);
        let placed = reconciled.place(vec![embedding(1.0), embedding(2.0)]).unwrap();

        let ids: Vec<Option<PassageId>> = placed.passages().iter().map(CutPassage::id).collect();
        assert_eq!(ids, [Some(PassageId::new(11)), Some(PassageId::new(12))]);
        assert_eq!((placed.is_changed(), placed.embed()), (true, &newer));
        assert_eq!(placed.vanished(), []);
    }

    #[test]
    fn vectors_that_cannot_be_told_to_their_texts_are_refused() {
        let reconciled = ReconciledPassages::new(&[], fresh(&["one.", "two."]), &served());

        let placed = reconciled.place(vec![embedding(1.0)]);

        assert_eq!(placed, Err(EmbeddingCount::new(2, 1)));
    }

    #[test]
    fn a_stored_passage_is_read_by_selection_on_its_page_s_day() {
        let day = Day::new("2026-10-01").unwrap();

        let embedded = stored(11, "slept badly.").into_embedded(day);

        let expected = EmbeddedPassage::new(
            PassageId::new(11),
            day,
            "slept badly.".to_owned(),
            embedding(11.0),
        );
        assert_eq!(embedded, expected);
    }
}
