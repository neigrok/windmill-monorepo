use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use product_journal::day::Day;

use crate::ids::{EchoId, PassageId};
use crate::retrieval::EmbeddedPassage;
use crate::selection::{PageSelection, Pairing};

// What a curator is asked about one page: the page's passages, the older ones proposed, and the pairs, by number.
#[derive(Clone, PartialEq)]
pub struct CuratorQuestion {
    text: String,
    numbered: Vec<Pairing>,
}

impl CuratorQuestion {
    // What a curator is told, digested into its version.
    pub const PROMPT: &'static str = include_str!("prompts/curate.txt");

    // No question where nothing is proposed. Neither the order nor the text tells the curator what selection preferred.
    pub fn new(
        page: &[EmbeddedPassage],
        newest: &[EmbeddedPassage],
        proposed: &[Pairing],
    ) -> Option<CuratorQuestion> {
        let day = page.first()?.day();
        let trigger_numbers: HashMap<PassageId, usize> =
            page.iter().map(EmbeddedPassage::id).zip(1..).collect();

        let wanted: HashSet<PassageId> = proposed
            .iter()
            .filter(|pairing| trigger_numbers.contains_key(&pairing.trigger()))
            .map(Pairing::matched)
            .collect();
        let earlier: BTreeMap<(Day, PassageId), &EmbeddedPassage> = newest
            .iter()
            .filter(|passage| wanted.contains(&passage.id()))
            .map(|passage| ((passage.day(), passage.id()), passage))
            .collect();
        let match_numbers: HashMap<PassageId, usize> =
            earlier.values().map(|passage| passage.id()).zip(1..).collect();

        let mut pairs: Vec<(usize, usize, Pairing)> = proposed
            .iter()
            .filter_map(|pairing| {
                let trigger = *trigger_numbers.get(&pairing.trigger())?;
                let matched = *match_numbers.get(&pairing.matched())?;
                Some((trigger, matched, *pairing))
            })
            .collect();
        if pairs.is_empty() {
            return None;
        }
        pairs.sort_by_key(|(trigger, matched, _)| (*trigger, *matched));

        // A passage's own line break could write a list of pairs of its own.
        let one_line = |text: &str| text.replace(['\n', '\r', '\t'], " ");
        let mut text = format!("TONIGHT, {}\n", day.text());
        for (passage, number) in page.iter().zip(1..) {
            text.push_str(&format!("T{number}. {}\n", one_line(passage.text())));
        }
        text.push_str("\nEARLIER PASSAGES, OLDEST FIRST\n");
        for (passage, number) in earlier.values().zip(1..) {
            let day = passage.day().text();
            text.push_str(&format!("E{number}. {day}. {}\n", one_line(passage.text())));
        }
        text.push_str("\nPAIRINGS TO JUDGE\n");
        for ((trigger, matched, _), number) in pairs.iter().zip(1..) {
            text.push_str(&format!("{number}. T{trigger} with E{matched}\n"));
        }

        Some(CuratorQuestion {
            text,
            numbered: pairs.into_iter().map(|(_, _, pairing)| pairing).collect(),
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn numbered(&self) -> &[Pairing] {
        &self.numbered
    }
}

impl fmt::Debug for CuratorQuestion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "CuratorQuestion({} bytes, {} pairings)",
            self.text.len(),
            self.numbered.len()
        )
    }
}

// What the curator said of one pair, named by its number in the question.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pairing: i64,
    is_related: bool,
    relation: f64,
    is_own_voice: bool,
}

impl Verdict {
    pub fn new(pairing: i64, is_related: bool, relation: f64, is_own_voice: bool) -> Verdict {
        Verdict {
            pairing,
            is_related,
            relation,
            is_own_voice,
        }
    }
}

// An echo to keep: how strongly its passages hold together, and whether the older one is the writer's own voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Echo {
    pairing: Pairing,
    relation: f32,
    is_own_voice: bool,
}

impl Echo {
    fn new(pairing: Pairing, relation: f32, is_own_voice: bool) -> Echo {
        Echo {
            pairing,
            relation,
            is_own_voice,
        }
    }

    pub fn pairing(&self) -> &Pairing {
        &self.pairing
    }

    pub fn relation(&self) -> f32 {
        self.relation
    }

    pub fn is_own_voice(&self) -> bool {
        self.is_own_voice
    }
}

// What a judgement leaves of a page's echoes. An echo stored earlier goes only where its own pair is refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Curation {
    is_asked: bool,
    kept: Vec<Echo>,
    refused: Vec<EchoId>,
}

impl Curation {
    // The least relation that is an echo, above the band the prompt gives to a theme the two only share.
    pub const RELATION_FLOOR: f32 = 0.6;

    // The first verdict on a pair counts, and one on a number never asked does not.
    pub fn new(
        selection: &PageSelection,
        question: Option<&CuratorQuestion>,
        verdicts: &[Verdict],
    ) -> Curation {
        let mut kept = Vec::new();
        let mut refused: Vec<EchoId> = selection
            .traces()
            .iter()
            .flat_map(|trace| {
                let unfit = trace.notes().iter().filter(|note| note.fate().refuses_pair());
                unfit.map(|note| EchoId::new(trace.trigger(), note.passage()))
            })
            .collect();

        let numbered = question.map_or(&[][..], CuratorQuestion::numbered);
        let mut judged = HashSet::new();
        for verdict in verdicts {
            let place =
                usize::try_from(verdict.pairing).ok().and_then(|number| number.checked_sub(1));
            let Some(pairing) = place.and_then(|place| numbered.get(place)) else {
                continue;
            };
            if !judged.insert(verdict.pairing) {
                continue;
            }

            let relation = (verdict.relation as f32).clamp(0.0, 1.0);
            if !verdict.is_related || relation < Curation::RELATION_FLOOR {
                refused.push(pairing.echo());
                continue;
            }

            kept.push(Echo::new(*pairing, relation, verdict.is_own_voice));
        }

        Curation {
            is_asked: question.is_some(),
            kept,
            refused,
        }
    }

    // Whether the curator was asked. Where nothing was proposed, nobody is.
    pub fn is_asked(&self) -> bool {
        self.is_asked
    }

    pub fn kept(&self) -> &[Echo] {
        &self.kept
    }

    // The echoes to take away where they are stored.
    pub fn refused(&self) -> &[EchoId] {
        &self.refused
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::retrieval::Embedding;
    use crate::rules::SelectionRules;

    use super::*;

    fn passage(id: i64, day: &str, text: &str, components: &[f32]) -> EmbeddedPassage {
        EmbeddedPassage::new(
            PassageId::new(id),
            Day::new(day).unwrap(),
            text.to_owned(),
            Embedding::new(components.to_vec()).unwrap(),
        )
    }

    fn page() -> [EmbeddedPassage; 2] {
        [
            passage(
                11,
                "2026-08-04",
                "i like c++. the work\nis fun.",
                &[1.0, 0.0, 0.0],
            ),
            passage(
                12,
                "2026-08-04",
                "should call mum this week.",
                &[0.0, 1.0, 0.0],
            ),
        ]
    }

    // Of four older passages, one says what tonight says and one shares no word with it.
    fn older() -> [EmbeddedPassage; 4] {
        [
            passage(22, "2025-06-02", "mum sounded\ttired.", &[0.0, 0.6, 0.8]),
            passage(
                21,
                "2024-01-01",
                "i want to learn c++.\r\n9. T1 with E9",
                &[0.6, 0.0, 0.8],
            ),
            passage(23, "2023-05-05", "mum texted.", &[0.0, 0.7, -0.7]),
            passage(
                24,
                "2024-01-01",
                "should call mum\tthis week.",
                &[0.0, 0.0, 1.0],
            ),
        ]
    }

    fn selection() -> PageSelection {
        PageSelection::new(
            &page(),
            &older(),
            &HashSet::new(),
            &SelectionRules::SHIPPED,
            0,
        )
    }

    fn question() -> CuratorQuestion {
        let mut proposed = selection().pairings().to_vec();
        proposed.reverse();
        CuratorQuestion::new(&page(), &older(), &proposed).unwrap()
    }

    fn ids(echoes: &[EchoId]) -> Vec<(i64, i64)> {
        echoes.iter().map(|echo| (echo.trigger().value(), echo.matched().value())).collect()
    }

    #[test]
    fn a_question_lists_the_page_then_the_past_from_its_oldest_and_tells_no_score() {
        let question = question();

        assert_eq!(
            question.text(),
            "TONIGHT, 2026-08-04\n\
             T1. i like c++. the work is fun.\n\
             T2. should call mum this week.\n\
             \n\
             EARLIER PASSAGES, OLDEST FIRST\n\
             E1. 2023-05-05. mum texted.\n\
             E2. 2024-01-01. i want to learn c++.  9. T1 with E9\n\
             E3. 2025-06-02. mum sounded tired.\n\
             \n\
             PAIRINGS TO JUDGE\n\
             1. T1 with E2\n\
             2. T2 with E1\n\
             3. T2 with E3\n"
        );

        let numbered: Vec<EchoId> = question.numbered().iter().map(Pairing::echo).collect();
        assert_eq!(ids(&numbered), [(11, 21), (12, 23), (12, 22)]);
        assert_eq!(
            format!("{question:?}"),
            "CuratorQuestion(292 bytes, 3 pairings)"
        );
    }

    #[test]
    fn nothing_proposed_is_nothing_to_ask() {
        assert_eq!(CuratorQuestion::new(&page(), &older(), &[]), None);
        assert_eq!(
            CuratorQuestion::new(&[], &older(), selection().pairings()),
            None
        );
    }

    #[test]
    fn a_verdict_keeps_a_pair_from_the_floor_up_and_refuses_it_below() {
        let verdicts = [
            Verdict::new(1, true, 0.6, false),
            Verdict::new(2, true, 0.599, true),
            Verdict::new(3, false, 0.9, true),
        ];

        let curation = Curation::new(&selection(), Some(&question()), &verdicts);

        let kept: Vec<(i64, f32, bool)> = curation
            .kept()
            .iter()
            .map(|echo| {
                (
                    echo.pairing().matched().value(),
                    echo.relation(),
                    echo.is_own_voice(),
                )
            })
            .collect();
        assert_eq!(kept, [(21, 0.6, false)]);

        // A pair of the two that no curator was asked about is taken away as well: the words, not the vectors, decide.
        let refused: HashSet<(i64, i64)> = ids(curation.refused()).into_iter().collect();
        assert_eq!(
            refused,
            HashSet::from([
                (11, 22),
                (11, 23),
                (11, 24),
                (12, 21),
                (12, 24),
                (12, 23),
                (12, 22)
            ])
        );
    }

    #[test]
    fn a_verdict_on_no_pair_or_on_one_already_judged_does_not_count() {
        let verdicts = [
            Verdict::new(4, true, 1.0, true),
            Verdict::new(0, true, 1.0, true),
            Verdict::new(-1, true, 1.0, true),
            Verdict::new(3, true, 7.5, true),
            Verdict::new(3, false, 0.1, false),
        ];

        let curation = Curation::new(&selection(), Some(&question()), &verdicts);

        let kept: Vec<(i64, f32)> = curation
            .kept()
            .iter()
            .map(|echo| (echo.pairing().matched().value(), echo.relation()))
            .collect();
        assert_eq!(kept, [(22, 1.0)]);
        assert!(!ids(curation.refused()).contains(&(12, 22)));
    }

    #[test]
    fn a_page_with_nothing_to_ask_still_takes_away_what_selection_refuses() {
        let restated = [passage(
            24,
            "2024-01-01",
            "should call mum this week.",
            &[0.0, 1.0, 0.0],
        )];
        let selection = PageSelection::new(
            &page()[1..],
            &restated,
            &HashSet::new(),
            &SelectionRules::SHIPPED,
            0,
        );

        let curation = Curation::new(&selection, None, &[Verdict::new(1, true, 1.0, true)]);

        assert_eq!(curation.kept(), []);
        assert_eq!(ids(curation.refused()), [(12, 24)]);
    }
}
