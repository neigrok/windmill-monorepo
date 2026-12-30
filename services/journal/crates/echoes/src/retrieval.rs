use std::cmp::Ordering;
use std::fmt;

use product_journal::day::Day;

use crate::errors::NotFinite;
use crate::ids::PassageId;
use crate::rules::SelectionRules;

// Where the embedder places a text. Two are comparable only under one embedder version.
#[derive(Clone, PartialEq)]
pub struct Embedding(Vec<f32>);

impl Embedding {
    pub fn new(components: Vec<f32>) -> Result<Embedding, NotFinite> {
        match components.iter().position(|component| !component.is_finite()) {
            Some(at) => Err(NotFinite::new(at, components.len())),
            None => Ok(Embedding(components)),
        }
    }

    pub fn components(&self) -> &[f32] {
        &self.0
    }

    // From 0 to 1: opposed is no nearer than unrelated, and a vector without a direction is near nothing.
    pub fn cosine(&self, other: &Embedding) -> f32 {
        if self.0.len() != other.0.len() {
            return 0.0;
        }

        let mut dot = 0.0;
        let mut own_square = 0.0;
        let mut other_square = 0.0;
        for (own, other) in self.0.iter().zip(&other.0) {
            let own = f64::from(*own);
            let other = f64::from(*other);
            dot += own * other;
            own_square += own * own;
            other_square += other * other;
        }
        if own_square == 0.0 || other_square == 0.0 {
            return 0.0;
        }

        let similarity: f64 = dot / (own_square.sqrt() * other_square.sqrt());
        similarity.clamp(0.0, 1.0) as f32
    }
}

// A passage is recoverable in part from its vector, so neither is printed.
impl fmt::Debug for Embedding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Embedding({} components)", self.0.len())
    }
}

// A stored passage as selection reads it.
#[derive(Clone, PartialEq)]
pub struct EmbeddedPassage {
    id: PassageId,
    day: Day,
    text: String,
    embedding: Embedding,
}

impl EmbeddedPassage {
    pub fn new(id: PassageId, day: Day, text: String, embedding: Embedding) -> EmbeddedPassage {
        EmbeddedPassage {
            id,
            day,
            text,
            embedding,
        }
    }

    pub fn id(&self) -> PassageId {
        self.id
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn embedding(&self) -> &Embedding {
        &self.embedding
    }
}

impl fmt::Debug for EmbeddedPassage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "EmbeddedPassage({}, {}, {} bytes)",
            self.id.value(),
            self.day.text(),
            self.text.len()
        )
    }
}

// A passage of the history measured from one passage of the page, its trigger.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    passage: &'a EmbeddedPassage,
    cosine: f32,
    age_days: i64,
}

impl<'a> Candidate<'a> {
    pub fn new(trigger: &EmbeddedPassage, passage: &'a EmbeddedPassage) -> Candidate<'a> {
        Candidate {
            passage,
            cosine: trigger.embedding.cosine(&passage.embedding),
            age_days: trigger.day.days_since(passage.day),
        }
    }

    pub fn passage(&self) -> &'a EmbeddedPassage {
        self.passage
    }

    pub fn cosine(&self) -> f32 {
        self.cosine
    }

    pub fn age_days(&self) -> i64 {
        self.age_days
    }

    // The older day, then the id: what every ranking ends on, so that two runs over one history agree.
    pub fn older_first(&self, other: &Candidate<'_>) -> Ordering {
        let own_place = (self.passage.day, self.passage.id);
        let other_place = (other.passage.day, other.passage.id);
        own_place.cmp(&other_place)
    }

    pub fn closest_first(&self, other: &Candidate<'_>) -> Ordering {
        other.cosine.total_cmp(&self.cosine).then_with(|| self.older_first(other))
    }
}

// The whole history as it stands around one trigger.
pub struct Neighbourhood<'a> {
    candidates: Vec<Candidate<'a>>,
}

impl<'a> Neighbourhood<'a> {
    // The last days of the first four age bands. The fifth has no end.
    const BAND_ENDS: [i64; 4] = [30, 91, 365, 1_095];

    pub fn new(trigger: &EmbeddedPassage, history: &[&'a EmbeddedPassage]) -> Neighbourhood<'a> {
        Neighbourhood {
            candidates: history.iter().map(|passage| Candidate::new(trigger, passage)).collect(),
        }
    }

    // How many passages say nearly what the trigger says.
    pub fn crowd(&self, rules: &SelectionRules) -> usize {
        self.candidates.iter().filter(|candidate| rules.is_crowding(candidate.cosine)).count()
    }

    // What the writer says all the time echoes nothing.
    pub fn is_refrain(&self, rules: &SelectionRules) -> bool {
        self.crowd(rules) >= rules.refrain_threshold(self.candidates.len())
    }

    // The closest of each age band, the youngest band first, so that last month cannot crowd out last year.
    pub fn retrieve(&self, rules: &SelectionRules) -> Vec<Candidate<'a>> {
        let mut bands: [Vec<Candidate<'a>>; 5] = Default::default();
        for candidate in &self.candidates {
            if rules.is_far_enough(candidate.age_days) {
                let band =
                    Neighbourhood::BAND_ENDS.partition_point(|end| *end < candidate.age_days);
                bands[band].push(*candidate);
            }
        }

        let mut retrieved = Vec::new();
        for mut band in bands {
            band.sort_by(Candidate::closest_first);
            band.truncate(rules.per_band());
            retrieved.extend(band);
        }

        retrieved
    }

    // The closest that were not retrieved: too young, or beaten in their own band.
    pub fn near_misses(&self, retrieved: &[Candidate<'a>], most: usize) -> Vec<Candidate<'a>> {
        let is_retrieved = |candidate: &Candidate<'_>| {
            retrieved.iter().any(|other| other.passage.id == candidate.passage.id)
        };

        let mut missed: Vec<Candidate<'a>> =
            self.candidates.iter().filter(|candidate| !is_retrieved(candidate)).copied().collect();
        missed.sort_by(Candidate::closest_first);
        missed.truncate(most);

        missed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn embedding(components: &[f32]) -> Embedding {
        Embedding::new(components.to_vec()).unwrap()
    }

    // A unit vector this far off the first axis, so that two are as near as the angle between them says.
    fn at(degrees: f64) -> Embedding {
        let radians = degrees.to_radians();
        embedding(&[radians.cos() as f32, radians.sin() as f32])
    }

    fn passage(id: i64, day: &str, embedding: Embedding) -> EmbeddedPassage {
        let day = Day::new(day).unwrap();
        EmbeddedPassage::new(PassageId::new(id), day, "Big task".to_owned(), embedding)
    }

    fn trigger() -> EmbeddedPassage {
        passage(1, "2026-07-20", at(0.0))
    }

    fn ids(candidates: &[Candidate<'_>]) -> Vec<i64> {
        candidates.iter().map(|candidate| candidate.passage().id().value()).collect()
    }

    fn retrieved(history: &[EmbeddedPassage]) -> Vec<i64> {
        let history: Vec<&EmbeddedPassage> = history.iter().collect();
        ids(&Neighbourhood::new(&trigger(), &history).retrieve(&SelectionRules::SHIPPED))
    }

    #[test]
    fn likeness_runs_from_nothing_to_the_same_direction() {
        let likeness = |own: &[f32], other: &[f32]| embedding(own).cosine(&embedding(other));

        assert_eq!(likeness(&[2.0, 4.0, 6.0], &[1.0, 2.0, 3.0]), 1.0);
        assert_eq!(likeness(&[3.0, 4.0], &[1.0, 0.0]), 0.6);
        assert_eq!(likeness(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(likeness(&[1.0, 0.0], &[-1.0, 0.0]), 0.0);
        assert_eq!(likeness(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(likeness(&[1.0, 0.0], &[0.0, 0.0]), 0.0);
        assert_eq!(likeness(&[1.0, 0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(likeness(&[], &[]), 0.0);
    }

    #[test]
    fn a_vector_that_is_no_place_is_refused() {
        assert_eq!(
            Embedding::new(vec![1.0, f32::NAN]),
            Err(NotFinite::new(1, 2))
        );
        assert_eq!(
            Embedding::new(vec![f32::INFINITY]),
            Err(NotFinite::new(0, 1))
        );
    }

    #[test]
    fn a_passage_of_the_last_week_is_never_retrieved() {
        let history = [
            passage(10, "2026-07-14", at(0.0)),
            passage(11, "2026-07-13", at(0.0)),
            passage(12, "2026-07-20", at(0.0)),
            passage(13, "2026-08-20", at(0.0)),
        ];

        assert_eq!(retrieved(&history), [11]);
    }

    #[test]
    fn each_age_band_gives_its_eight_closest_and_the_youngest_band_goes_first() {
        // On both sides of each band's edge, the older day always the closer.
        let mut history = vec![
            passage(30, "2026-06-20", at(40.0)),
            passage(31, "2026-06-19", at(41.0)),
            passage(91, "2026-04-20", at(40.0)),
            passage(92, "2026-04-19", at(41.0)),
            passage(365, "2025-07-20", at(40.0)),
            passage(366, "2025-07-19", at(41.0)),
            passage(1_095, "2023-07-21", at(40.0)),
            passage(1_096, "2023-07-20", at(40.0)),
        ];
        assert_eq!(
            retrieved(&history),
            [30, 91, 31, 365, 92, 1_095, 366, 1_096]
        );

        for id in 2..=10 {
            history.push(passage(id, "2026-07-01", at(id as f64)));
        }
        assert_eq!(
            retrieved(&history),
            [2, 3, 4, 5, 6, 7, 8, 9, 91, 31, 365, 92, 1_095, 366, 1_096]
        );
    }

    #[test]
    fn equally_close_passages_stand_by_day_and_then_by_id() {
        let history = [
            passage(12, "2026-01-02", at(20.0)),
            passage(13, "2026-01-01", at(20.0)),
            passage(11, "2026-01-02", at(20.0)),
        ];

        assert_eq!(retrieved(&history), [13, 11, 12]);
    }

    #[test]
    fn a_passage_said_all_the_time_is_a_refrain() {
        let trigger = trigger();
        let is_refrain = |near: usize, size: usize| {
            let history: Vec<EmbeddedPassage> = (0..size)
                .map(|at_index| if at_index < near { at(36.0) } else { at(37.0) })
                .map(|embedding| passage(10, "2026-01-01", embedding))
                .collect();
            let history: Vec<&EmbeddedPassage> = history.iter().collect();
            let neighbourhood = Neighbourhood::new(&trigger, &history);

            assert_eq!(neighbourhood.crowd(&SelectionRules::SHIPPED), near);
            neighbourhood.is_refrain(&SelectionRules::SHIPPED)
        };

        assert!(!is_refrain(4, 20));
        assert!(is_refrain(5, 20));
        assert!(!is_refrain(9, 200));
        assert!(is_refrain(10, 200));
    }

    #[test]
    fn the_nearest_that_were_not_retrieved_are_told_closest_first() {
        let history = [
            passage(10, "2026-07-18", at(30.0)),
            passage(11, "2026-07-19", at(10.0)),
            passage(12, "2026-07-01", at(5.0)),
            passage(13, "2026-07-17", at(20.0)),
        ];
        let history: Vec<&EmbeddedPassage> = history.iter().collect();

        let trigger = trigger();
        let neighbourhood = Neighbourhood::new(&trigger, &history);
        let retrieved = neighbourhood.retrieve(&SelectionRules::SHIPPED);

        assert_eq!(ids(&neighbourhood.near_misses(&retrieved, 2)), [11, 13]);
    }

    #[test]
    fn neither_a_text_nor_its_vector_is_printed() {
        let passage = passage(11, "2026-10-01", at(0.0));

        assert_eq!(
            format!("{passage:?}"),
            "EmbeddedPassage(11, 2026-10-01, 8 bytes)"
        );
        assert_eq!(
            format!("{:?}", passage.embedding()),
            "Embedding(2 components)"
        );
    }
}
