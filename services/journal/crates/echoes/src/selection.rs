use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use product_journal::day::{Day, Month};

use crate::ids::{EchoId, PassageId};
use crate::passages::{Identity, IdentityHash};
use crate::retrieval::{Candidate, EmbeddedPassage, Neighbourhood};
use crate::rules::SelectionRules;
use crate::vocabulary::Vocabulary;

// Two texts the reader waved apart. Kept by what they say, so that it outlives the passages and their ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dismissal {
    trigger: IdentityHash,
    matched: IdentityHash,
}

impl Dismissal {
    pub fn new(trigger: IdentityHash, matched: IdentityHash) -> Dismissal {
        Dismissal { trigger, matched }
    }

    pub fn trigger(&self) -> IdentityHash {
        self.trigger
    }

    pub fn matched(&self) -> IdentityHash {
        self.matched
    }
}

// A passage of the page and the older one it may echo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pairing {
    trigger: PassageId,
    matched: PassageId,
    match_day: Day,
    cosine: f32,
    score: f32,
    family_size: usize,
}

impl Pairing {
    pub fn new(trigger: PassageId, note: &CandidateNote) -> Pairing {
        Pairing {
            trigger,
            matched: note.passage,
            match_day: note.day,
            cosine: note.cosine,
            score: note.score as f32,
            family_size: note.family_size,
        }
    }

    pub fn trigger(&self) -> PassageId {
        self.trigger
    }

    pub fn matched(&self) -> PassageId {
        self.matched
    }

    // The echo it is once a curator keeps it.
    pub fn echo(&self) -> EchoId {
        EchoId::new(self.trigger, self.matched)
    }

    pub fn match_day(&self) -> Day {
        self.match_day
    }

    pub fn cosine(&self) -> f32 {
        self.cosine
    }

    pub fn score(&self) -> f32 {
        self.score
    }

    // How many near-copies the older passage stands for, itself among them.
    pub fn family_size(&self) -> usize {
        self.family_size
    }

    // Highest score first; the ids settle a tie, so that two runs over one page agree.
    fn best_first(&self, other: &Pairing) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.trigger.cmp(&other.trigger))
            .then_with(|| self.matched.cmp(&other.matched))
    }
}

// What became of a candidate, in the order the rules run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fate {
    Selected,
    NotRetrieved,
    Restatement,
    NoAnchor,
    FamilyMember,
    RecencyQuota,
    MonthQuota,
    Outranked,
    Dismissed,
    SameDay,
    PageCap,
}

impl Fate {
    pub fn name(self) -> &'static str {
        match self {
            Fate::Selected => "selected",
            Fate::NotRetrieved => "not_retrieved",
            Fate::Restatement => "restatement",
            Fate::NoAnchor => "no_anchor",
            Fate::FamilyMember => "family_member",
            Fate::RecencyQuota => "recency_quota",
            Fate::MonthQuota => "month_quota",
            Fate::Outranked => "outranked",
            Fate::Dismissed => "dismissed",
            Fate::SameDay => "same_day",
            Fate::PageCap => "page_cap",
        }
    }

    // Whether it is a judgement of the pair itself. Losing to another pair says nothing against an echo already stored.
    pub fn refuses_pair(self) -> bool {
        match self {
            Fate::Restatement | Fate::NoAnchor => true,
            Fate::Selected
            | Fate::NotRetrieved
            | Fate::FamilyMember
            | Fate::RecencyQuota
            | Fate::MonthQuota
            | Fate::Outranked
            | Fate::Dismissed
            | Fate::SameDay
            | Fate::PageCap => false,
        }
    }
}

// What selection thought of one candidate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CandidateNote {
    passage: PassageId,
    day: Day,
    cosine: f32,
    age_days: i64,
    z: f64,
    score: f64,
    family_size: usize,
    representative: PassageId,
    fate: Fate,
}

impl CandidateNote {
    pub fn new(candidate: &Candidate<'_>, z: f64, fate: Fate) -> CandidateNote {
        CandidateNote {
            passage: candidate.passage().id(),
            day: candidate.passage().day(),
            cosine: candidate.cosine(),
            age_days: candidate.age_days(),
            z,
            score: 0.0,
            family_size: 1,
            representative: candidate.passage().id(),
            fate,
        }
    }

    pub fn passage(&self) -> PassageId {
        self.passage
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn cosine(&self) -> f32 {
        self.cosine
    }

    pub fn age_days(&self) -> i64 {
        self.age_days
    }

    // How far the cosine stands from the mean of what was retrieved, in standard deviations.
    pub fn z(&self) -> f64 {
        self.z
    }

    // What it was ranked by, and zero where it was not chosen.
    pub fn score(&self) -> f64 {
        self.score
    }

    pub fn family_size(&self) -> usize {
        self.family_size
    }

    pub fn representative(&self) -> PassageId {
        self.representative
    }

    pub fn fate(&self) -> Fate {
        self.fate
    }
}

// Why one passage of the page has the echoes it has.
#[derive(Clone, Debug, PartialEq)]
pub struct TriggerTrace {
    trigger: PassageId,
    crowd: usize,
    is_refrain: bool,
    retrieved: usize,
    mean: f64,
    deviation: f64,
    notes: Vec<CandidateNote>,
}

impl TriggerTrace {
    // A refrain is traced and raises nothing. `nearest` also notes that many of the closest passages not retrieved.
    pub fn new(
        trigger: &EmbeddedPassage,
        history: &[&EmbeddedPassage],
        vocabulary: &Vocabulary,
        dismissals: &HashSet<Dismissal>,
        rules: &SelectionRules,
        nearest: usize,
    ) -> TriggerTrace {
        let neighbourhood = Neighbourhood::new(trigger, history);
        let is_refrain = neighbourhood.is_refrain(rules);
        let retrieved = neighbourhood.retrieve(rules);

        let contenders: &[Candidate<'_>] = if is_refrain { &[] } else { &retrieved };
        let background = Background::new(contenders);
        let mut contest = Contest::new(trigger, contenders, &background, rules);
        let fit = contest.refuse_unfit(vocabulary);
        let standings = contest.gather_families(fit);
        contest.choose(standings);
        contest.retire(dismissals);

        let mut notes = contest.notes;
        if nearest > 0 {
            let missed = neighbourhood.near_misses(&retrieved, nearest);
            let missed_notes =
                missed.iter().map(|missed| CandidateNote::new(missed, 0.0, Fate::NotRetrieved));
            notes.extend(missed_notes);
        }

        TriggerTrace {
            trigger: trigger.id(),
            crowd: neighbourhood.crowd(rules),
            is_refrain,
            retrieved: retrieved.len(),
            mean: background.mean,
            deviation: background.deviation,
            notes,
        }
    }

    pub fn trigger(&self) -> PassageId {
        self.trigger
    }

    pub fn crowd(&self) -> usize {
        self.crowd
    }

    pub fn is_refrain(&self) -> bool {
        self.is_refrain
    }

    pub fn retrieved(&self) -> usize {
        self.retrieved
    }

    pub fn mean(&self) -> f64 {
        self.mean
    }

    pub fn deviation(&self) -> f64 {
        self.deviation
    }

    pub fn notes(&self) -> &[CandidateNote] {
        &self.notes
    }

    pub fn selected(&self) -> Vec<Pairing> {
        let selected = self.notes.iter().filter(|note| note.fate == Fate::Selected);

        selected.map(|note| Pairing::new(self.trigger, note)).collect()
    }
}

// How like the trigger its retrieved passages are on the whole, before any rule narrows them.
struct Background {
    mean: f64,
    deviation: f64,
}

impl Background {
    fn new(candidates: &[Candidate<'_>]) -> Background {
        if candidates.is_empty() {
            return Background {
                mean: 0.0,
                deviation: 0.0,
            };
        }

        let count = candidates.len() as f64;
        let mut mean = 0.0;
        for candidate in candidates {
            mean += f64::from(candidate.cosine());
        }
        mean /= count;

        let mut variance = 0.0;
        for candidate in candidates {
            let distance = f64::from(candidate.cosine()) - mean;
            variance += distance * distance;
        }
        variance /= count;

        Background {
            mean,
            deviation: variance.sqrt(),
        }
    }

    fn z(&self, cosine: f32) -> f64 {
        if self.deviation == 0.0 {
            return 0.0;
        }

        (f64::from(cosine) - self.mean) / self.deviation
    }
}

// How many echoes of one trigger are taken already from the last days and from each calendar month.
#[derive(Default)]
struct Quotas {
    recent: usize,
    months: HashMap<Month, usize>,
}

impl Quotas {
    fn refusal(&self, candidate: &Candidate<'_>, rules: &SelectionRules) -> Option<Fate> {
        if candidate.age_days() <= SelectionRules::RECENT_DAYS && self.recent >= rules.max_recent()
        {
            return Some(Fate::RecencyQuota);
        }

        let from_its_month = self.months.get(&candidate.passage().day().month()).copied();
        (from_its_month.unwrap_or(0) >= rules.max_per_month()).then_some(Fate::MonthQuota)
    }

    fn take(&mut self, candidate: &Candidate<'_>) {
        if candidate.age_days() <= SelectionRules::RECENT_DAYS {
            self.recent += 1;
        }
        *self.months.entry(candidate.passage().day().month()).or_default() += 1;
    }
}

// A family of near-copies, for which its oldest member stands.
struct Standing<'a> {
    representative: Candidate<'a>,
    note: usize,
    base: f64,
    score: f64,
}

impl<'a> Standing<'a> {
    fn new(representative: Candidate<'a>, note: usize, base: f64) -> Standing<'a> {
        Standing {
            representative,
            note,
            base,
            score: base,
        }
    }

    // Being like an echo already chosen costs it, so the score is measured again for every slot.
    fn rank(&mut self, chosen: &[Standing<'_>], rules: &SelectionRules) {
        let embedding = self.representative.passage().embedding();
        let closest = chosen
            .iter()
            .map(|other| embedding.cosine(other.representative.passage().embedding()))
            .fold(0.0, f32::max);

        self.score = self.base - rules.diversity_penalty(closest);
    }

    fn best_first(&self, other: &Standing<'_>) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.representative.older_first(&other.representative))
    }
}

// One trigger's candidates while its echoes are chosen. Each step stamps the notes of those it takes out.
struct Contest<'a> {
    trigger: &'a EmbeddedPassage,
    rules: &'a SelectionRules,
    candidates: &'a [Candidate<'a>],
    notes: Vec<CandidateNote>,
}

impl<'a> Contest<'a> {
    fn new(
        trigger: &'a EmbeddedPassage,
        candidates: &'a [Candidate<'a>],
        background: &Background,
        rules: &'a SelectionRules,
    ) -> Contest<'a> {
        let notes = candidates.iter().map(|candidate| {
            CandidateNote::new(candidate, background.z(candidate.cosine()), Fate::Outranked)
        });

        Contest {
            trigger,
            rules,
            candidates,
            notes: notes.collect(),
        }
    }

    // The same sentence again is no memory, and the curator would keep it. Nor is a pair without an anchor.
    fn refuse_unfit(&mut self, vocabulary: &Vocabulary) -> Vec<usize> {
        let identity = Identity::new(self.trigger.text());
        let mut fit = Vec::new();

        for (at, candidate) in self.candidates.iter().enumerate() {
            let text = candidate.passage().text();
            if self.rules.is_restatement(candidate.cosine()) || Identity::new(text) == identity {
                self.notes[at].fate = Fate::Restatement;
                continue;
            }
            if !vocabulary.is_anchored(self.trigger.text(), text) {
                self.notes[at].fate = Fate::NoAnchor;
                continue;
            }

            fit.push(at);
        }

        fit
    }

    // Single links: two passages that are each close to a third are one family, however far from each other.
    fn gather_families(&mut self, fit: Vec<usize>) -> Vec<Standing<'a>> {
        let mut families: Vec<Vec<usize>> = Vec::new();
        for at in fit {
            let embedding = self.candidates[at].passage().embedding();
            let is_kin = |member: &usize| {
                let other = self.candidates[*member].passage().embedding();
                self.rules.is_same_family(embedding.cosine(other))
            };

            let (kin, others): (Vec<Vec<usize>>, Vec<Vec<usize>>) =
                families.into_iter().partition(|family| family.iter().any(is_kin));
            families = others;
            families.push([kin.concat(), vec![at]].concat());
        }

        let mut standings = Vec::new();
        for mut family in families {
            family.sort_by(|at, other| self.candidates[*at].older_first(&self.candidates[*other]));
            let representative = self.candidates[family[0]];

            for (rank, at) in family.iter().enumerate() {
                let note = &mut self.notes[*at];
                note.family_size = family.len();
                note.representative = representative.passage().id();
                if rank > 0 {
                    note.fate = Fate::FamilyMember;
                }
            }

            let z = self.notes[family[0]].z;
            let base = self.rules.base_score(z, representative.age_days(), family.len());
            standings.push(Standing::new(representative, family[0], base));
        }

        standings
    }

    // The best for each slot within the quotas, and the oldest of all whether or not it won one.
    fn choose(&mut self, standings: Vec<Standing<'a>>) {
        let mut waiting = standings;
        let mut chosen: Vec<Standing<'a>> = Vec::new();
        let mut quotas = Quotas::default();

        while chosen.len() < self.rules.shown() {
            for standing in &mut waiting {
                standing.rank(&chosen, self.rules);
            }

            waiting.sort_by(Standing::best_first);
            let best = waiting.iter().position(|standing| {
                quotas.refusal(&standing.representative, self.rules).is_none()
            });
            let Some(best) = best else {
                break;
            };

            let standing = waiting.remove(best);
            quotas.take(&standing.representative);
            chosen.push(standing);
        }

        for standing in &waiting {
            let refusal = quotas.refusal(&standing.representative, self.rules);
            self.notes[standing.note].fate = refusal.unwrap_or(Fate::Outranked);
        }

        waiting
            .sort_by(|standing, other| standing.representative.older_first(&other.representative));
        let is_eldest = |standing: &Standing<'_>| {
            chosen
                .iter()
                .all(|other| standing.representative.older_first(&other.representative).is_lt())
        };
        if waiting.first().is_some_and(is_eldest) {
            let mut eldest = waiting.swap_remove(0);
            chosen.sort_by(Standing::best_first);
            chosen.truncate(self.rules.shown() - 1);

            eldest.rank(&chosen, self.rules);
            chosen.push(eldest);
        }

        for standing in &chosen {
            let note = &mut self.notes[standing.note];
            note.fate = Fate::Selected;
            note.score = standing.score;
        }
    }

    fn retire(&mut self, dismissals: &HashSet<Dismissal>) {
        let trigger = Identity::new(self.trigger.text()).hash();

        for (note, candidate) in self.notes.iter_mut().zip(self.candidates) {
            let matched = Identity::new(candidate.passage().text()).hash();
            if note.fate == Fate::Selected && dismissals.contains(&Dismissal::new(trigger, matched))
            {
                note.fate = Fate::Dismissed;
            }
        }
    }
}

// The echoes proposed for a page, best first, and why each candidate was or was not among them.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSelection {
    pairings: Vec<Pairing>,
    traces: Vec<TriggerTrace>,
}

impl PageSelection {
    // `newest` may hold the page's own passages: they belong to the vocabulary and never to the history.
    pub fn new(
        page: &[EmbeddedPassage],
        newest: &[EmbeddedPassage],
        dismissals: &HashSet<Dismissal>,
        rules: &SelectionRules,
        nearest: usize,
    ) -> PageSelection {
        let is_of_page =
            |passage: &EmbeddedPassage| page.iter().any(|own| own.day() == passage.day());
        let history: Vec<&EmbeddedPassage> =
            newest.iter().filter(|passage| !is_of_page(passage)).collect();
        let texts: Vec<&str> =
            history.iter().copied().chain(page).map(EmbeddedPassage::text).collect();
        let vocabulary = Vocabulary::new(&texts, rules);

        let traces = page.iter().map(|trigger| {
            TriggerTrace::new(trigger, &history, &vocabulary, dismissals, rules, nearest)
        });
        let mut selection = PageSelection {
            pairings: Vec::new(),
            traces: traces.collect(),
        };
        selection.deal_cards(rules);

        selection
    }

    pub fn pairings(&self) -> &[Pairing] {
        &self.pairings
    }

    pub fn traces(&self) -> &[TriggerTrace] {
        &self.traces
    }

    // One card for each past day, and then the page's cap, so that the cap counts cards.
    fn deal_cards(&mut self, rules: &SelectionRules) {
        let mut proposed: Vec<Pairing> =
            self.traces.iter().flat_map(TriggerTrace::selected).collect();
        proposed.sort_by(Pairing::best_first);

        let mut cards: HashMap<Day, usize> = HashMap::new();
        for pairing in proposed {
            let from_its_day = cards.entry(pairing.match_day).or_default();
            *from_its_day += 1;

            if *from_its_day > rules.max_per_match_day() {
                self.stamp(&pairing, Fate::SameDay);
            } else if self.pairings.len() == SelectionRules::PAGE_CAP {
                self.stamp(&pairing, Fate::PageCap);
            } else {
                self.pairings.push(pairing);
            }
        }
    }

    fn stamp(&mut self, pairing: &Pairing, fate: Fate) {
        let own_trace = self.traces.iter_mut().filter(|trace| trace.trigger == pairing.trigger);
        let own_note = own_trace
            .flat_map(|trace| &mut trace.notes)
            .filter(|note| note.passage == pairing.matched);
        for note in own_note {
            note.fate = fate;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::retrieval::Embedding;

    use super::*;

    fn passage(id: i64, day: &str, text: &str, components: &[f32]) -> EmbeddedPassage {
        EmbeddedPassage::new(
            PassageId::new(id),
            Day::new(day).unwrap(),
            text.to_owned(),
            Embedding::new(components.to_vec()).unwrap(),
        )
    }

    fn trigger(components: &[f32]) -> EmbeddedPassage {
        passage(
            1,
            "2026-07-20",
            "i want to learn rust with marta",
            components,
        )
    }

    fn older(id: i64, day: &str, components: &[f32]) -> EmbeddedPassage {
        passage(id, day, "the rust compiler again", components)
    }

    // One of so many axes, which have nothing in common: no two make a family or crowd each other.
    fn axis(dimensions: usize, which: usize) -> Vec<f32> {
        (0..dimensions).map(|at| if at == which { 1.0 } else { 0.0 }).collect()
    }

    // On the first two of three axes, this far from the first.
    fn flat(degrees: f64) -> [f32; 3] {
        let radians = degrees.to_radians();
        [radians.cos() as f32, radians.sin() as f32, 0.0]
    }

    // As near to the first axis as asked, and out of the plane of `flat`.
    fn lifted(cosine: f64) -> [f32; 3] {
        [cosine as f32, 0.0, (1.0 - cosine * cosine).sqrt() as f32]
    }

    fn trace(trigger: &EmbeddedPassage, history: &[EmbeddedPassage]) -> TriggerTrace {
        let vocabulary = Vocabulary::new(&[], &SelectionRules::SHIPPED);
        let history: Vec<&EmbeddedPassage> = history.iter().collect();
        TriggerTrace::new(
            trigger,
            &history,
            &vocabulary,
            &HashSet::new(),
            &SelectionRules::SHIPPED,
            0,
        )
    }

    fn select(page: &[EmbeddedPassage], newest: &[EmbeddedPassage]) -> PageSelection {
        PageSelection::new(page, newest, &HashSet::new(), &SelectionRules::SHIPPED, 0)
    }

    fn fates(trace: &TriggerTrace) -> Vec<(i64, &'static str)> {
        trace.notes().iter().map(|note| (note.passage().value(), note.fate().name())).collect()
    }

    // The ids of the older passages, the best echo first.
    fn ranked(trace: &TriggerTrace) -> Vec<i64> {
        let mut selected = trace.selected();
        selected.sort_by(Pairing::best_first);
        matches(&selected)
    }

    fn matches(pairings: &[Pairing]) -> Vec<i64> {
        pairings.iter().map(|pairing| pairing.matched().value()).collect()
    }

    #[test]
    fn a_restatement_and_a_pair_without_an_anchor_are_no_echo() {
        let history = [
            older(11, "2025-01-01", &[1.0, 0.01, 0.0]),
            passage(
                12,
                "2025-02-01",
                " i want  to learn rust with\nmarta",
                &[0.0, 1.0, 0.0],
            ),
            passage(13, "2025-03-01", "the kitchen was cold", &[0.7, 0.0, 0.7]),
            older(14, "2025-04-01", &lifted(0.6)),
        ];

        let trace = trace(&trigger(&[1.0, 0.0, 0.0]), &history);

        assert_eq!(
            fates(&trace),
            [
                (11, "restatement"),
                (13, "no_anchor"),
                (14, "selected"),
                (12, "restatement")
            ]
        );
        assert_eq!(ranked(&trace), [14]);
    }

    #[test]
    fn near_copies_are_one_family_and_its_oldest_stands_for_it() {
        // The first and the last are no kin of each other, and the one between them is of both.
        let history = [
            older(11, "2025-03-01", &flat(40.0)),
            older(12, "2025-02-01", &flat(90.0)),
            older(13, "2025-04-01", &flat(65.0)),
            older(14, "2025-01-01", &lifted(0.6)),
        ];

        let trace = trace(&trigger(&[1.0, 0.0, 0.0]), &history);

        let families: Vec<(i64, i64, usize, &str)> = trace
            .notes()
            .iter()
            .map(|note| {
                let representative = note.representative().value();
                (
                    note.passage().value(),
                    representative,
                    note.family_size(),
                    note.fate().name(),
                )
            })
            .collect();
        assert_eq!(
            families,
            [
                (11, 12, 3, "family_member"),
                (14, 14, 1, "selected"),
                (13, 12, 3, "family_member"),
                (12, 12, 3, "selected"),
            ]
        );
    }

    #[test]
    fn a_lone_passage_goes_before_one_that_stands_for_many_copies() {
        let history = [
            older(11, "2024-06-15", &flat(44.29)),
            older(12, "2024-07-01", &flat(40.0)),
            older(13, "2024-07-02", &flat(41.43)),
            older(14, "2024-07-03", &flat(42.86)),
            older(15, "2024-07-04", &flat(45.71)),
            older(16, "2024-07-05", &flat(47.14)),
            older(17, "2024-07-06", &flat(48.57)),
            older(18, "2024-06-16", &lifted(0.706)),
        ];

        let trace = trace(&trigger(&[1.0, 0.0, 0.0]), &history);

        assert_eq!(ranked(&trace), [18, 11]);
    }

    #[test]
    fn two_echoes_at_most_are_from_the_last_thirty_days() {
        let weights = [6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.5];
        let history = [
            older(11, "2026-07-10", &axis(7, 0)),
            older(12, "2026-07-05", &axis(7, 1)),
            older(13, "2026-06-30", &axis(7, 2)),
            older(14, "2026-06-20", &axis(7, 3)),
            older(15, "2025-06-15", &axis(7, 4)),
            older(16, "2024-06-15", &axis(7, 5)),
            older(17, "2026-06-19", &axis(7, 6)),
        ];

        let trace = trace(&trigger(&weights), &history);

        assert_eq!(ranked(&trace), [11, 12, 15, 16, 17]);
        assert_eq!(
            fates(&trace),
            [
                (11, "selected"),
                (12, "selected"),
                (13, "recency_quota"),
                (14, "recency_quota"),
                (17, "selected"),
                (15, "selected"),
                (16, "selected"),
            ]
        );
    }

    #[test]
    fn two_echoes_at_most_are_from_one_calendar_month() {
        let history = [
            older(11, "2024-03-05", &axis(6, 0)),
            older(12, "2024-03-10", &axis(6, 1)),
            older(13, "2024-03-31", &axis(6, 2)),
            older(14, "2024-04-01", &axis(6, 3)),
            older(15, "2023-03-20", &axis(6, 4)),
            older(16, "2024-01-10", &axis(6, 5)),
        ];

        let trace = trace(&trigger(&[6.0, 5.0, 4.0, 3.0, 2.0, 1.0]), &history);

        assert_eq!(
            fates(&trace),
            [
                (11, "selected"),
                (12, "selected"),
                (13, "month_quota"),
                (14, "selected"),
                (16, "selected"),
                (15, "selected"),
            ]
        );
    }

    #[test]
    fn being_like_an_echo_already_chosen_costs_a_place() {
        let history = [
            older(11, "2025-06-15", &flat(25.0)),
            older(12, "2024-06-15", &flat(62.0)),
            older(13, "2024-06-16", &lifted(0.45)),
        ];

        let trace = trace(&trigger(&[1.0, 0.0, 0.0]), &history);

        assert_eq!(ranked(&trace), [11, 13, 12]);
    }

    #[test]
    fn a_score_is_the_likeness_above_the_background_with_what_age_and_company_make_of_it() {
        let history = [
            older(11, "2026-05-21", &[0.8, 0.6, 0.0]),
            older(12, "2026-05-21", &lifted(0.4)),
        ];

        let trace = trace(&trigger(&[1.0, 0.0, 0.0]), &history);

        let first = trace.notes()[0];
        let second = trace.notes()[1];
        let age_and_copies = 0.15 * 3.0_f64.ln() - 0.25 * 2.0_f64.ln();
        let likeness = f64::from(history[0].embedding().cosine(history[1].embedding()));
        assert_eq!(
            trace.mean(),
            (f64::from(0.8_f32) + f64::from(0.4_f32)) / 2.0
        );
        assert!((trace.deviation() - 0.2).abs() < 1e-7);
        assert_eq!(
            (first.passage().value(), first.age_days(), first.cosine()),
            (11, 60, 0.8)
        );
        assert!((first.score() - (1.0 + age_and_copies)).abs() < 1e-7);
        assert!((second.score() - (-1.0 + age_and_copies - 0.5 * likeness)).abs() < 1e-7);
    }

    #[test]
    fn the_oldest_of_all_takes_the_last_place_where_it_won_none() {
        let days = [
            "2026-06-01",
            "2026-05-01",
            "2026-04-01",
            "2026-03-01",
            "2026-02-01",
            "2026-01-01",
            "2025-12-01",
            "2025-11-01",
            "2025-10-01",
            "2025-09-01",
            "2022-07-01",
        ];
        let weights: Vec<f32> = (0..11).map(|at| 11.0 - at as f32).collect();
        let history: Vec<EmbeddedPassage> = days
            .iter()
            .zip(0..)
            .map(|(day, at)| older(10 + at as i64, day, &axis(11, at)))
            .collect();

        let trace = trace(&trigger(&weights), &history);

        let outranked: Vec<(i64, &str)> =
            fates(&trace).into_iter().filter(|(_, fate)| *fate != "selected").collect();
        assert_eq!(outranked, [(19, "outranked")]);
        assert_eq!(ranked(&trace), [10, 11, 12, 13, 14, 15, 16, 17, 18, 20]);
    }

    #[test]
    fn equal_scores_stand_by_day_and_then_by_id() {
        let history = [
            older(12, "2025-01-10", &axis(4, 1)),
            older(13, "2025-03-10", &axis(4, 2)),
            older(11, "2025-01-10", &axis(4, 0)),
        ];

        let trace = trace(&trigger(&[1.0, 1.0, 1.0, 1.0]), &history);

        assert_eq!(trace.deviation(), 0.0);
        assert_eq!(ranked(&trace), [11, 12, 13]);
        assert_eq!(trace.notes()[0].z(), 0.0);
    }

    #[test]
    fn families_with_one_score_take_the_last_place_by_the_day_and_id_that_stand_for_them() {
        // The closest member of the younger family comes before that of the older one.
        let history = [
            older(11, "2025-01-10", &axis(4, 0)),
            older(12, "2025-01-20", &axis(4, 1)),
            older(13, "2025-01-20", &axis(4, 2)),
            older(14, "2025-01-21", &[0.0, 0.9, 0.0, 0.3]),
            older(15, "2025-01-21", &[0.0, 0.0, 0.95, 0.1]),
        ];

        let trace = trace(&trigger(&[2.0, 1.0, 1.0, 0.0]), &history);

        assert_eq!(
            fates(&trace),
            [
                (11, "selected"),
                (12, "selected"),
                (13, "month_quota"),
                (15, "family_member"),
                (14, "family_member"),
            ]
        );
    }

    #[test]
    fn a_refrain_raises_no_echo_and_is_traced() {
        let history: Vec<EmbeddedPassage> =
            (10..15).map(|id| older(id, "2025-01-01", &[1.0, 0.7])).collect();

        let selection = select(&[trigger(&[1.0, 0.0])], &history);

        let trace = &selection.traces()[0];
        assert_eq!(selection.pairings(), []);
        assert_eq!(
            (trace.crowd(), trace.is_refrain(), trace.retrieved()),
            (5, true, 5)
        );
        assert_eq!(
            (trace.mean(), trace.deviation(), trace.notes()),
            (0.0, 0.0, &[][..])
        );
    }

    #[test]
    fn a_page_keeps_one_echo_of_a_past_day_and_ten_in_all() {
        let words = [
            "rust", "marta", "piano", "garden", "violin", "kitchen", "lisbon", "tickets",
            "compiler", "thesis", "marathon", "dentist",
        ];
        let page = [
            passage(1, "2026-07-20", &words[..6].join(" "), &axis(14, 0)),
            passage(2, "2026-07-20", &words[6..].join(" "), &axis(14, 1)),
        ];

        // Six passages for each trigger, the first of them the closest, and one more on the day of the closest.
        let mut history: Vec<EmbeddedPassage> = Vec::new();
        for (word, at) in words.iter().zip(0..) {
            let mut components = axis(14, 2 + at);
            components[at / 6] = 0.7 - 0.05 * (at % 6) as f32;
            let day = format!("{}-{:02}-15", 2025 - at / 6, at % 6 + 1);
            history.push(passage(10 + at as i64, &day, word, &components));
        }
        let mut components = axis(14, 13);
        components[0] = 0.1;
        history.push(passage(30, "2025-01-15", "rust, slowly", &components));

        let selection = select(&page, &history);

        assert_eq!(selection.pairings().len(), 10);
        let left_out: Vec<(i64, &str)> = selection
            .traces()
            .iter()
            .flat_map(fates)
            .filter(|(_, fate)| !["selected", "no_anchor"].contains(fate))
            .collect();
        assert_eq!(
            left_out,
            [(15, "page_cap"), (30, "same_day"), (21, "page_cap")]
        );
    }

    #[test]
    fn what_the_reader_waved_away_is_not_proposed_again_in_any_spelling_of_its_blanks() {
        let page = [trigger(&[1.0, 0.0, 0.0])];
        let history = [
            older(11, "2025-01-01", &lifted(0.6)),
            older(12, "2025-02-01", &[0.6, 0.8, 0.0]),
            older(13, "2025-03-01", &[0.59, 0.8, 0.0]),
        ];
        let hash = |text: &str| Identity::new(text).hash();
        let dismissal = Dismissal::new(
            hash("i want to learn  rust with marta"),
            hash("the rust\ncompiler again"),
        );
        let reversed = Dismissal::new(dismissal.matched(), dismissal.trigger());
        let selection = |dismissal: Dismissal| {
            let dismissals = HashSet::from([dismissal]);
            PageSelection::new(&page, &history, &dismissals, &SelectionRules::SHIPPED, 0)
        };

        let waved = selection(dismissal);
        assert_eq!(waved.pairings(), []);
        assert_eq!(
            fates(&waved.traces()[0]),
            [(11, "dismissed"), (12, "dismissed"), (13, "family_member")]
        );

        assert_eq!(matches(selection(reversed).pairings()), [11, 12]);
    }

    #[test]
    fn a_page_s_own_passages_are_no_history_and_belong_to_its_vocabulary() {
        let page: Vec<EmbeddedPassage> =
            (1..=6).map(|id| passage(id, "2026-07-20", "rust and marta", &[1.0, 0.0])).collect();
        let mut newest = page.clone();
        newest.push(passage(11, "2025-01-01", "rust", &[0.7, 0.7]));
        newest.push(passage(12, "2025-02-01", "dentist", &[0.7, -0.7]));

        let selection = select(&page, &newest);

        // In seven of eight passages, so it anchors nothing here.
        assert_eq!(
            fates(&selection.traces()[0]),
            [(11, "no_anchor"), (12, "no_anchor")]
        );
        assert_eq!(selection.traces()[0].crowd(), 0);
        assert_eq!(matches(select(&page[..1], &newest[6..]).pairings()), [11]);
    }

    #[test]
    fn near_misses_are_noted_only_where_they_are_asked_for() {
        let page = [trigger(&[1.0, 0.0])];
        let history = [
            older(11, "2026-07-18", &[0.9, 0.1]),
            older(12, "2026-07-19", &[0.8, 0.6]),
        ];
        let noted = |nearest: usize| {
            let rules = SelectionRules::SHIPPED;
            let selection = PageSelection::new(&page, &history, &HashSet::new(), &rules, nearest);
            fates(&selection.traces()[0])
        };

        assert_eq!(noted(0), []);
        assert_eq!(noted(1), [(11, "not_retrieved")]);
        assert_eq!(noted(5), [(11, "not_retrieved"), (12, "not_retrieved")]);
    }
}
