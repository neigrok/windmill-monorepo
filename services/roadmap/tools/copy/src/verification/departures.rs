use std::collections::BTreeMap;

use serde_json::Value;

use crate::verification::cpp_answers::CppAnswers;

// Where a C++ answer breaks the C++ server's own rule and the service keeps it, proven by its other answers.
pub struct Departures<'a> {
    answers: &'a CppAnswers,
}

impl<'a> Departures<'a> {
    // C++ list_trees breaks a dominant-hue tie to the smallest step, links unread; the rule takes the smallest root.
    pub const TIE_BROKEN_WITHOUT_LINKS: &'static str = "tie-broken-without-links";

    pub fn new(answers: &'a CppAnswers) -> Departures<'a> {
        Departures { answers }
    }

    // Why a list_trees difference is the C++ server's own: its tree's get_tree shows the tie broken that way.
    pub fn explain_list_trees(
        &self,
        path: &str,
        expected: &Value,
        answered: &Value,
    ) -> Option<&'static str> {
        let summary = path.strip_suffix("/dominantKind")?;
        let tree = expected.pointer(summary)?.get("id")?.as_str()?;
        let ruled = self.ruled_dominant_kind(tree, expected.pointer(path)?)?;

        let kept = answered.pointer(path)? == ruled;
        kept.then_some(Departures::TIE_BROKEN_WITHOUT_LINKS)
    }

    // The smallest root's hue, where the tree's get_tree pages tie and C++ told the smallest step's hue instead.
    pub fn ruled_dominant_kind(&self, tree: &str, told: &Value) -> Option<&'a Value> {
        let pages = self.answers.get_tree().get(tree)?.pages();
        let steps: Vec<&Value> = pages
            .iter()
            .filter_map(|page| page.get("tree")?.get("nodes")?.as_array())
            .flatten()
            .collect();

        let mut worn: BTreeMap<&str, usize> = BTreeMap::new();
        for step in &steps {
            *worn.entry(step.get("color")?.as_str()?).or_default() += 1;
        }
        let peak = worn.values().max()?;
        if worn.values().filter(|count| *count == peak).count() < 2 {
            return None;
        }

        let id = |step: &&Value| step.get("id").and_then(Value::as_str).map(str::to_owned);
        let smallest = steps.iter().copied().min_by_key(id)?.get("color")?;
        let roots = steps.iter().copied().filter(|step| {
            let prerequisites = step.get("prerequisites").and_then(Value::as_array);
            prerequisites.is_none_or(Vec::is_empty)
        });
        let smallest_root = roots.min_by_key(id)?.get("color")?;

        let tie_broken_without_links = told == smallest;
        tie_broken_without_links.then_some(smallest_root)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::verification::cpp_answers::CppPages;

    // Only the tie C++ broke to the smallest step, answered with the smallest root's hue, departs; no other does.
    #[test]
    fn a_dominant_kind_departs_only_where_the_tie_is_broken_by_the_rule() {
        let tied = json!([{"tree": {"nodes": [
            {"id": "a-rig-the-boat", "color": "sky", "prerequisites": ["b-hoist-the-sail"]},
            {"id": "b-hoist-the-sail", "color": "gold", "prerequisites": []},
            {"id": "c-steer", "color": "sky"},
            {"id": "d-dock", "color": "gold", "prerequisites": ["c-steer"]},
        ]}}]);
        let untied = json!([{"tree": {"nodes": [
            {"id": "a-knead", "color": "sky"},
            {"id": "b-proof", "color": "sky"},
            {"id": "c-bake", "color": "gold"},
        ]}}]);
        let get_tree = [("t_00000000000000a1", tied), ("t_00000000000000a2", untied)]
            .into_iter()
            .map(|(tree, pages)| {
                let pages = pages.as_array().unwrap().clone();
                (tree.to_owned(), CppPages::new(json!({}), pages))
            })
            .collect();
        let answers = CppAnswers::new(get_tree, BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        let departures = Departures::new(&answers);

        let summaries = |first: &str, second: &str| {
            json!([{"trees": [
                {"id": "t_00000000000000a1", "dominantKind": first},
                {"id": "t_00000000000000a2", "dominantKind": second},
            ]}])
        };
        let tied = "/0/trees/0/dominantKind";
        let untied = "/0/trees/1/dominantKind";
        let explained = [
            departures.explain_list_trees(
                untied,
                &summaries("sky", "sky"),
                &summaries("sky", "gold"),
            ),
            departures.explain_list_trees(
                tied,
                &summaries("sky", "sky"),
                &summaries("mauve", "sky"),
            ),
            departures.explain_list_trees(
                tied,
                &summaries("mauve", "sky"),
                &summaries("gold", "sky"),
            ),
            departures.explain_list_trees(
                tied,
                &summaries("sky", "sky"),
                &summaries("gold", "sky"),
            ),
        ];

        assert_eq!(
            explained,
            [None, None, None, Some("tie-broken-without-links")]
        );
    }
}
