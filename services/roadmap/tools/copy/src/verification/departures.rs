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

        let told = expected.pointer(path)? == smallest && answered.pointer(path)? == smallest_root;
        told.then_some(Departures::TIE_BROKEN_WITHOUT_LINKS)
    }
}
