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
    fn new(step: &Step, needle: &str) -> Option<Relevance> {
        if needle.is_empty() {
            return Some(Relevance::Unranked);
        }

        let id = step.id().as_str();
        let holds = |text: &str| {
            text.as_bytes()
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
        };

        if id.eq_ignore_ascii_case(needle) {
            return Some(Relevance::ExactId);
        }
        if id
            .as_bytes()
            .get(..needle.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle.as_bytes()))
        {
            return Some(Relevance::IdPrefix);
        }
        if holds(step.label()) {
            return Some(Relevance::Label);
        }
        if holds(id) {
            return Some(Relevance::IdPart);
        }
        if holds(step.description()) {
            return Some(Relevance::Description);
        }

        None
    }
}

pub struct StepSearch {
    needle: String,
    color: Option<Hue>,
    kind: Option<KindId>,
}

impl StepSearch {
    pub fn new(query: &str) -> StepSearch {
        StepSearch {
            needle: query.to_owned(),
            color: None,
            kind: None,
        }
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

        let mut ranked: Vec<(Relevance, &'a Step)> = roadmap
            .steps()
            .iter()
            .filter(|step| step.present())
            .filter(|step| self.color.is_none_or(|color| step.color() == color))
            .filter(|step| kind_hue.is_none_or(|hue| step.color() == hue))
            .filter_map(|step| {
                Relevance::new(step, &self.needle).map(|relevance| (relevance, step))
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
}
