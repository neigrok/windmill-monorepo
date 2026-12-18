use serde_json::{Value, json};

use crate::errors::CopyError;
use crate::verification::cpp_answers::CppAnswers;

// One tree's C++ activity events, held to the service's own feed of the rows written, less what the service burned.
pub struct ActivityAnswer<'a> {
    events: &'a [Value],
}

impl<'a> ActivityAnswer<'a> {
    // The verbs the C++ feed still shows of commands the service burned: their events tell no row.
    pub const BURNED_VERBS: [&str; 3] = ["reordered-kinds", "rerouted", "tidied"];
    // What the C++ feed told of a link across branches of a clean tree, a reading the service burned (§2.1).
    pub const BURNED_SUFFIX: &str = " · cross-branch";

    pub fn new(tree: &str, answer: &'a Value) -> Result<ActivityAnswer<'a>, CopyError> {
        let events = answer.get("events").and_then(Value::as_array).ok_or_else(|| {
            CopyError::UnreadAnswers {
                cause: format!("activity.json holds no list of events for {tree}"),
            }
        })?;

        Ok(ActivityAnswer { events })
    }

    // The C++ events the service tells too: a burned verb's left out, a burned suffix cut from a summary.
    pub fn kept(&self) -> Value {
        let kept: Vec<Value> = self
            .events
            .iter()
            .filter(|event| {
                let verb = event.get("verb").and_then(Value::as_str).unwrap_or_default();
                !ActivityAnswer::BURNED_VERBS.contains(&verb)
            })
            .map(|event| {
                let mut kept = event.clone();
                let summary = event.get("summary").and_then(Value::as_str).unwrap_or_default();
                if let Some(cut) = summary.strip_suffix(ActivityAnswer::BURNED_SUFFIX) {
                    kept["summary"] = json!(cut);
                }
                kept
            })
            .collect();

        json!({"events": kept})
    }

    // Where the service's feed departs from the C++ events it tells too, by JSON pointer.
    pub fn find_differences(&self, answered: &Value) -> Vec<String> {
        CppAnswers::find_differences(&self.kept(), answered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burned_verb_is_left_out_and_a_burned_suffix_cut_before_the_feeds_are_compared() {
        let answer = json!({"events": [
            {"seq": 1, "verb": "added", "summary": "added Big task"},
            {"seq": 2, "verb": "tidied", "summary": "tidied redundant links"},
            {"seq": 3, "verb": "linked", "summary": "linked Big task → Small task · cross-branch"},
        ]});
        let answered = json!({"events": [
            {"seq": 1, "verb": "added", "summary": "added Big task"},
            {"seq": 3, "verb": "linked", "summary": "linked Big task → Small task"},
        ]});

        let activity = ActivityAnswer::new("t_0000000000000001", &answer).unwrap();

        assert_eq!(activity.kept(), answered);
        assert_eq!(activity.find_differences(&answered), Vec::<String>::new());
    }
}
