use std::collections::{BTreeMap, BTreeSet};

use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::number::Number;

use crate::errors::BudgetError;
use crate::ledger::Service;
use crate::names::{CorpusPath, EntryName};

pub const BUDGETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/budgets.json");

// The statements PostgreSQL is sent: for each operation, a push of n intents, and each file served.
#[derive(Clone, Debug, PartialEq)]
pub struct Budgets {
    operations: Vec<OperationBudget>,
    pushes: Vec<PushBudget>,
    files: BTreeMap<CorpusPath, usize>,
}

impl Budgets {
    pub fn parse(text: &[u8]) -> Result<Self, BudgetError> {
        let budgets = Json::parse(text).map_err(BudgetError::NotJson)?;
        let rows = |section: &'static str| {
            let rows = budgets.get(section).and_then(Json::as_array);
            rows.ok_or(BudgetError::Malformed(section))
        };

        let operations = rows("operations")?.iter().map(OperationBudget::decode);
        let operations: Option<Vec<_>> = operations.collect();
        let pushes: Option<Vec<_>> = rows("pushes")?.iter().map(PushBudget::decode).collect();
        let files = rows("files")?.iter().map(|row| {
            let path = row.get("file").and_then(Json::as_str)?;
            Some((CorpusPath::new(path), count(row, "statements")?))
        });
        let files: Option<BTreeMap<_, _>> = files.collect();

        Ok(Self {
            operations: operations.ok_or(BudgetError::Malformed("operations"))?,
            pushes: pushes.ok_or(BudgetError::Malformed("pushes"))?,
            files: files.ok_or(BudgetError::Malformed("files"))?,
        })
    }

    pub fn operations(&self) -> &[OperationBudget] {
        &self.operations
    }

    // What a service of the corpus sent for the same operations, with the pushes and files measured.
    pub fn counted(&self, service: &Service, pushes: Vec<PushBudget>) -> Result<Self, BudgetError> {
        let mut operations = Vec::with_capacity(self.operations.len());
        for budget in &self.operations {
            let run = service.runs().get(&budget.file);
            let answer = run.and_then(|run| run.answer(&budget.entry));
            let Some(answer) = answer else {
                return Err(BudgetError::Unserved {
                    operation: budget.operation.clone(),
                    file: budget.file.clone(),
                    entry: budget.entry.clone(),
                });
            };
            operations.push(budget.clone().with_statements(answer.statements()));
        }

        let files = service.runs().iter().map(|(path, run)| (path.clone(), run.statements()));
        Ok(Self {
            operations,
            pushes,
            files: files.collect(),
        })
    }

    // Each name whose count is not its budget, with both.
    pub fn differences(&self, counted: &Self) -> Vec<String> {
        let budgets = self.costs();
        let counts = counted.costs();
        let names: BTreeSet<&String> = budgets.keys().chain(counts.keys()).collect();

        let differing = names.into_iter().filter(|name| budgets.get(*name) != counts.get(*name));
        let differences = differing.map(|name| {
            let budget = budgets.get(name).map_or("none", String::as_str);
            let count = counts.get(name).map_or("none", String::as_str);
            format!("{name}: budget {budget}, counted {count}")
        });
        differences.collect()
    }

    fn costs(&self) -> BTreeMap<String, String> {
        let operations = self.operations.iter().map(|operation| {
            let name = operation.operation.clone();
            (name, operation.statements.to_string())
        });
        let pushes = self.pushes.iter().map(|push| {
            let cost = format!("{} and {} an intent", push.statements, push.each_intent);
            (push.push.clone(), cost)
        });
        let files = self.files.iter().map(|(path, statements)| {
            let name = path.as_str().to_string();
            (name, statements.to_string())
        });
        operations.chain(pushes).chain(files).collect()
    }

    // The file's text: one line to each budget.
    pub fn to_text(&self) -> String {
        let quoted = |text: &str| Canonical::new(&Json::String(text.into())).as_str().to_string();

        let operations = self.operations.iter().map(|operation| {
            format!(
                r#"    {{"operation": {}, "statements": {}, "file": {}, "entry": {}}}"#,
                quoted(&operation.operation),
                operation.statements,
                quoted(operation.file.as_str()),
                quoted(operation.entry.as_str())
            )
        });
        let pushes = self.pushes.iter().map(|push| {
            format!(
                r#"    {{"push": {}, "statements": {}, "eachIntent": {}}}"#,
                quoted(&push.push),
                push.statements,
                push.each_intent
            )
        });
        let files = self.files.iter().map(|(path, statements)| {
            let path = quoted(path.as_str());
            format!(r#"    {{"file": {path}, "statements": {statements}}}"#)
        });

        let operations: Vec<String> = operations.collect();
        let pushes: Vec<String> = pushes.collect();
        let files: Vec<String> = files.collect();
        format!(
            "{{\n  \"operations\": [\n{}\n  ],\n  \"pushes\": [\n{}\n  ],\n  \"files\": [\n{}\n  ]\n}}\n",
            operations.join(",\n"),
            pushes.join(",\n"),
            files.join(",\n")
        )
    }
}

// One operation as it is measured: everything sent to serve one entry of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct OperationBudget {
    operation: String,
    statements: usize,
    file: CorpusPath,
    entry: EntryName,
}

impl OperationBudget {
    fn decode(row: &Json) -> Option<Self> {
        Some(Self {
            operation: row.get("operation")?.as_str()?.to_string(),
            statements: count(row, "statements")?,
            file: CorpusPath::new(row.get("file")?.as_str()?),
            entry: EntryName::new(row.get("entry")?.as_str()?),
        })
    }

    pub fn with_statements(self, statements: usize) -> Self {
        Self { statements, ..self }
    }

    pub fn operation(&self) -> &str {
        &self.operation
    }

    pub fn statements(&self) -> usize {
        self.statements
    }

    pub fn file(&self) -> &CorpusPath {
        &self.file
    }

    pub fn entry(&self) -> &EntryName {
        &self.entry
    }
}

// A push of n intents: what it sends once, and again for each intent, however many there are.
#[derive(Clone, Debug, PartialEq)]
pub struct PushBudget {
    push: String,
    statements: usize,
    each_intent: usize,
}

impl PushBudget {
    fn decode(row: &Json) -> Option<Self> {
        Some(Self {
            push: row.get("push")?.as_str()?.to_string(),
            statements: count(row, "statements")?,
            each_intent: count(row, "eachIntent")?,
        })
    }

    // The line through a push's count at each number of intents, or none where they are on none.
    pub fn fitted(push: &str, counts: &BTreeMap<usize, usize>) -> Option<Self> {
        let (fewest, fewest_count) = counts.first_key_value()?;
        let (most, most_count) = counts.last_key_value()?;
        let more_statements = most_count.checked_sub(*fewest_count)?;
        let each_intent = more_statements.checked_div(most - fewest)?;
        let fitted = Self {
            push: push.to_string(),
            statements: fewest_count.checked_sub(each_intent * fewest)?,
            each_intent,
        };

        let on_line = |(intents, count): (&usize, &usize)| {
            *count == fitted.statements + fitted.each_intent * intents
        };
        counts.iter().all(on_line).then_some(fitted)
    }
}

fn count(row: &Json, member: &str) -> Option<usize> {
    let count = row.get(member)?.as_number().and_then(Number::safe_count)?;
    usize::try_from(count).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_off_its_budget_is_named_with_both_and_the_file_reads_back_as_it_was_written() {
        let written = r#"{
  "operations": [
    {"operation": "big hello", "statements": 5, "file": "pull/hello.json", "entry": "an entry \"quoted\""},
    {"operation": "small page", "statements": 9, "file": "pull/pages.json", "entry": "an entry"}
  ],
  "pushes": [
    {"push": "a push of days", "statements": 6, "eachIntent": 10}
  ],
  "files": [
    {"file": "pull/hello.json", "statements": 20},
    {"file": "pull/pages.json", "statements": 30}
  ]
}
"#;
        let counted = written
            .replace(
                r#""small page", "statements": 9"#,
                r#""small page", "statements": 8"#,
            )
            .replace(r#""eachIntent": 10"#, r#""eachIntent": 11"#)
            .replace(
                "pull/pages.json\", \"statements\": 30",
                "pull/other.json\", \"statements\": 30",
            );

        let budgets = Budgets::parse(written.as_bytes()).unwrap();
        let counted = Budgets::parse(counted.as_bytes()).unwrap();

        assert_eq!(budgets.to_text(), written);
        assert_eq!(budgets.differences(&budgets), Vec::<String>::new());
        assert_eq!(
            budgets.differences(&counted),
            [
                "a push of days: budget 6 and 10 an intent, counted 6 and 11 an intent",
                "pull/other.json: budget none, counted 30",
                "pull/pages.json: budget 30, counted none",
                "small page: budget 9, counted 8",
            ]
        );
    }

    #[test]
    fn a_push_fits_one_count_to_an_intent_only_where_every_count_is_on_the_line() {
        let fitted = |counts: &[(usize, usize)]| {
            let counts = counts.iter().copied().collect();
            let fitted = PushBudget::fitted("a push of days", &counts);
            fitted.map(|budget| (budget.statements, budget.each_intent))
        };

        assert_eq!(fitted(&[(1, 16), (8, 86), (64, 646)]), Some((6, 10)));
        assert_eq!(fitted(&[(1, 9), (8, 9), (64, 9)]), Some((9, 0)));
        assert_eq!(fitted(&[(1, 16), (8, 87), (64, 646)]), None);
        assert_eq!(fitted(&[(1, 16), (8, 86), (64, 650)]), None);
        assert_eq!(fitted(&[(1, 16), (8, 9)]), None);
        assert_eq!(fitted(&[(1, 16)]), None);
    }
}
