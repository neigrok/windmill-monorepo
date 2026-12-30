use crate::ids::KindId;
use crate::records::{Hue, Life, Step};
use crate::roadmap::Roadmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Relevance {
    ExactId,
    IdPrefix,
    Label,
    IdPart,
    Description,
    Unranked,
}

impl Relevance {
    // The needle is folded as the step's texts are to be.
    fn new(step: &Step, needle: &str, folding: LetterFolding) -> Option<Relevance> {
        if needle.is_empty() {
            return Some(Relevance::Unranked);
        }

        let id = folding.folded(step.id().as_str());
        if id == needle {
            return Some(Relevance::ExactId);
        }
        if id.starts_with(needle) {
            return Some(Relevance::IdPrefix);
        }
        if folding.folded(step.label()).contains(needle) {
            return Some(Relevance::Label);
        }
        if id.contains(needle) {
            return Some(Relevance::IdPart);
        }
        if folding.folded(step.description()).contains(needle) {
            return Some(Relevance::Description);
        }

        None
    }
}

// Which letters a search takes in either case: those of ASCII, as the server's does, or every one, as Coach's does on a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LetterFolding {
    Ascii,
    Every,
}

impl LetterFolding {
    // A letter whose capital is two letters folds as those two, and a sigma as itself wherever it stands in its word.
    fn folded(self, text: &str) -> String {
        match self {
            LetterFolding::Ascii => text.to_ascii_lowercase(),
            LetterFolding::Every => {
                text.chars().flat_map(char::to_uppercase).flat_map(char::to_lowercase).collect()
            }
        }
    }
}

pub struct StepSearch {
    query: String,
    folding: LetterFolding,
    color: Option<Hue>,
    kind: Option<KindId>,
}

impl StepSearch {
    pub fn new(query: &str) -> StepSearch {
        StepSearch {
            query: query.to_owned(),
            folding: LetterFolding::Ascii,
            color: None,
            kind: None,
        }
    }

    pub fn with_folding(self, folding: LetterFolding) -> StepSearch {
        StepSearch { folding, ..self }
    }

    pub fn with_color(self, color: Hue) -> StepSearch {
        StepSearch {
            color: Some(color),
            ..self
        }
    }

    pub fn with_kind(self, kind: KindId) -> StepSearch {
        StepSearch {
            kind: Some(kind),
            ..self
        }
    }

    pub fn find<'a>(&self, roadmap: &'a Roadmap) -> Vec<&'a Step> {
        let kind_hue = match &self.kind {
            None => None,
            Some(kind) => {
                let Some(searched_kind) =
                    roadmap.kinds().iter().find(|record| record.present() && record.id() == kind)
                else {
                    return Vec::new();
                };
                Some(searched_kind.hue())
            }
        };

        let needle = self.folding.folded(&self.query);
        let mut ranked: Vec<(Relevance, &'a Step)> = roadmap
            .steps()
            .iter()
            .filter(|step| step.present())
            .filter(|step| self.color.is_none_or(|color| step.color() == color))
            .filter(|step| kind_hue.is_none_or(|hue| step.color() == hue))
            .filter_map(|step| {
                Relevance::new(step, &needle, self.folding).map(|relevance| (relevance, step))
            })
            .collect();
        ranked.sort_by_key(|&(relevance, _)| relevance);

        ranked.into_iter().map(|(_, step)| step).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{FracKey, StepId, TreeId};
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn a_label_match_ranks_before_an_id_match() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let steps = [
            ("old-big-task", "a0", ""),
            ("first", "a1", "Big task"),
            ("second-big", "a2", "Big task too"),
        ]
        .map(|(id, ord, label)| {
            let id = StepId::new(id).unwrap();
            Step::new(id, RecordStamp::Unstamped)
                .with_ord(FracKey::new(ord))
                .with_label(label.to_owned())
        });
        let roadmap =
            Roadmap::new(home, None, steps.to_vec(), vec![], vec![], vec![], vec![]).unwrap();

        let ranked = StepSearch::new("big").find(&roadmap);

        let ids: Vec<&str> = ranked.iter().map(|step| step.id().as_str()).collect();
        assert_eq!(ids, ["first", "second-big", "old-big-task"]);
    }

    #[test]
    fn a_word_is_found_in_either_case_of_its_letters_as_far_as_the_search_folds_them() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let steps = ["ΣΟΦΟΣ", "Straße", "Big task"].map(|label| {
            let id = StepId::new(&label.to_ascii_lowercase()).unwrap();
            Step::new(id, RecordStamp::Unstamped).with_label(label.to_owned())
        });
        let roadmap =
            Roadmap::new(home, None, steps.to_vec(), vec![], vec![], vec![], vec![]).unwrap();
        let found = |query: &str, folding: LetterFolding| -> Vec<&str> {
            let steps = StepSearch::new(query).with_folding(folding).find(&roadmap);
            steps.into_iter().map(Step::label).collect()
        };

        assert_eq!(found("σοφος", LetterFolding::Every), ["ΣΟΦΟΣ"]);
        assert_eq!(found("STRASSE", LetterFolding::Every), ["Straße"]);
        assert_eq!(found("BIG", LetterFolding::Every), ["Big task"]);

        assert_eq!(found("σοφος", LetterFolding::Ascii), Vec::<&str>::new());
        assert_eq!(found("BIG", LetterFolding::Ascii), ["Big task"]);
    }
}
