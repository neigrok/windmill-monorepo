use serde_json::Value;

// What a product answered to the cases it claims of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    claimed: u32,
    failures: Vec<String>,
}

impl Verdict {
    pub fn claimed(&self) -> u32 {
        self.claimed
    }

    pub fn failures(&self) -> &[String] {
        &self.failures
    }

    pub fn with_answer(mut self, case: &str, expected: &Value, answered: &Value) -> Verdict {
        self.claimed += 1;
        if !Verdict::is_same(expected, answered) {
            self.failures.push(format!(
                "{case}\n  expected {expected}\n  answered {answered}"
            ));
        }
        self
    }

    // Numbers are one by their value: a file writes 100.0 and 100 alike.
    fn is_same(expected: &Value, answered: &Value) -> bool {
        match (expected, answered) {
            (Value::Number(expected), Value::Number(answered)) => {
                expected.as_f64() == answered.as_f64()
            }
            (Value::Array(expected), Value::Array(answered)) => {
                expected.len() == answered.len()
                    && expected
                        .iter()
                        .zip(answered)
                        .all(|(expected, answered)| Verdict::is_same(expected, answered))
            }
            (Value::Object(expected), Value::Object(answered)) => {
                expected.len() == answered.len()
                    && expected.iter().all(|(member, value)| {
                        answered.get(member).is_some_and(|other| Verdict::is_same(value, other))
                    })
            }
            (expected, answered) => expected == answered,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_answer_that_differs_in_any_member_is_told_whole_and_numbers_differ_by_value_alone() {
        let expected = json!({"id": "Big task", "steps": [1, 100.0]});

        let verdict = Verdict::default()
            .with_answer(
                "the same",
                &expected,
                &json!({"steps": [1, 100], "id": "Big task"}),
            )
            .with_answer(
                "one step fewer",
                &expected,
                &json!({"id": "Big task", "steps": [1]}),
            )
            .with_answer("one member more", &json!({}), &json!({"id": null}));

        assert_eq!(verdict.claimed(), 3);
        assert_eq!(
            verdict.failures(),
            [
                "one step fewer\n  expected {\"id\":\"Big task\",\"steps\":[1,100.0]}\n  answered {\"id\":\"Big task\",\"steps\":[1]}",
                "one member more\n  expected {}\n  answered {\"id\":null}",
            ]
        );
    }
}
