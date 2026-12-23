// The numbers echoes are chosen by. `JudgeVersion` digests them, so a page is judged again when one of them moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionRules {
    min_day_gap: i64,
    per_band: usize,
    refrain_radius: f64,
    refrain_crowd: usize,
    refrain_share: f64,
    common_share: f64,
    vocabulary_floor: usize,
    restatement: f64,
    family_radius: f64,
    max_recent: usize,
    max_per_month: usize,
    shown: usize,
    max_per_match_day: usize,
    distance_weight: f64,
    family_penalty: f64,
    diversity_penalty: f64,
}

impl SelectionRules {
    // An echo from this many days back or fewer is a recent one.
    pub const RECENT_DAYS: i64 = 30;
    // The most echoes a page keeps. No part of the digest: it cuts a page's list and judges no pair.
    pub const PAGE_CAP: usize = 10;
    // How many of an account's passages one page is compared with: the newest.
    pub const MOST_COMPARED: usize = 20_000;

    pub const SHIPPED: SelectionRules = SelectionRules {
        min_day_gap: 7,
        per_band: 8,
        refrain_radius: 0.80,
        refrain_crowd: 5,
        refrain_share: 0.05,
        common_share: 0.25,
        vocabulary_floor: 8,
        restatement: 0.97,
        family_radius: 0.85,
        max_recent: 2,
        max_per_month: 2,
        shown: 10,
        max_per_match_day: 1,
        distance_weight: 0.15,
        family_penalty: 0.25,
        diversity_penalty: 0.50,
    };

    // Every number, in the order the versions already stored were digested in. Taken apart by name, so that none is left out.
    pub fn knobs(&self) -> [f64; 16] {
        let SelectionRules {
            min_day_gap,
            per_band,
            refrain_radius,
            refrain_crowd,
            refrain_share,
            common_share,
            vocabulary_floor,
            restatement,
            family_radius,
            max_recent,
            max_per_month,
            shown,
            max_per_match_day,
            distance_weight,
            family_penalty,
            diversity_penalty,
        } = *self;

        [
            min_day_gap as f64,
            shown as f64,
            refrain_radius,
            refrain_crowd as f64,
            family_radius,
            restatement,
            common_share,
            vocabulary_floor as f64,
            refrain_share,
            max_per_match_day as f64,
            per_band as f64,
            max_recent as f64,
            max_per_month as f64,
            distance_weight,
            family_penalty,
            diversity_penalty,
        ]
    }

    pub fn is_far_enough(&self, age_days: i64) -> bool {
        age_days >= self.min_day_gap
    }

    // How many passages are taken from each age band.
    pub fn per_band(&self) -> usize {
        self.per_band
    }

    pub fn is_crowding(&self, cosine: f32) -> bool {
        f64::from(cosine) >= self.refrain_radius
    }

    // A crowd is a share of the history once that is the larger: against a constant, whoever writes most falls silent.
    pub fn refrain_threshold(&self, history: usize) -> usize {
        let share = (self.refrain_share * history as f64).ceil() as usize;
        share.max(self.refrain_crowd)
    }

    // How many passages carry a word before it is the writer's own and no anchor. None is, in too small a journal.
    pub fn common_threshold(&self, passages: usize) -> Option<usize> {
        let threshold = (self.common_share * passages as f64).ceil() as usize;
        (passages >= self.vocabulary_floor).then_some(threshold)
    }

    pub fn is_restatement(&self, cosine: f32) -> bool {
        f64::from(cosine) >= self.restatement
    }

    pub fn is_same_family(&self, cosine: f32) -> bool {
        f64::from(cosine) >= self.family_radius
    }

    // How many echoes one passage may raise.
    pub fn shown(&self) -> usize {
        self.shown
    }

    pub fn max_recent(&self) -> usize {
        self.max_recent
    }

    pub fn max_per_month(&self) -> usize {
        self.max_per_month
    }

    // How many echoes a page keeps into one past day: the reader dismisses a day and not a passage.
    pub fn max_per_match_day(&self) -> usize {
        self.max_per_match_day
    }

    // Likeness above the background, raised by age and lowered by how many near-copies it stands for.
    pub fn base_score(&self, z: f64, age_days: i64, family_size: usize) -> f64 {
        z + self.distance_weight * (1.0 + age_days as f64 / 30.0).ln()
            - self.family_penalty * (1.0 + family_size as f64).ln()
    }

    // What likeness to the closest echo already chosen takes from a score.
    pub fn diversity_penalty(&self, closest: f32) -> f64 {
        self.diversity_penalty * f64::from(closest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_is_the_one_echoes_have_been_chosen_by() {
        assert_eq!(
            SelectionRules::SHIPPED.knobs(),
            [
                7.0, 10.0, 0.80, 5.0, 0.85, 0.97, 0.25, 8.0, 0.05, 1.0, 8.0, 2.0, 2.0, 0.15, 0.25,
                0.50
            ]
        );
        assert_eq!(SelectionRules::PAGE_CAP, 10);
        assert_eq!(SelectionRules::MOST_COMPARED, 20_000);
    }

    #[test]
    fn a_crowd_is_a_share_of_the_history_over_a_floor() {
        let thresholds =
            [0, 20, 100, 101, 200, 600].map(|size| SelectionRules::SHIPPED.refrain_threshold(size));

        assert_eq!(thresholds, [5, 5, 5, 6, 10, 30]);
    }

    #[test]
    fn a_word_is_common_in_a_quarter_of_enough_passages() {
        let thresholds =
            [7, 8, 9, 12, 13].map(|size| SelectionRules::SHIPPED.common_threshold(size));

        assert_eq!(thresholds, [None, Some(2), Some(3), Some(3), Some(4)]);
    }

    #[test]
    fn age_raises_a_score_and_near_copies_lower_it() {
        let score = SelectionRules::SHIPPED.base_score(1.0, 60, 3);

        assert_eq!(score, 1.0 + 0.15 * 3.0_f64.ln() - 0.25 * 4.0_f64.ln());
        assert_eq!(SelectionRules::SHIPPED.diversity_penalty(0.5), 0.25);
    }
}
