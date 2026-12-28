use product_roadmap::ids::{KindId, ProposalId, StepId};
use product_roadmap::records::{Kind, Link, Step};
use product_roadmap::roadmap::Roadmap;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::proposals::review_row::{NamedStep, ReviewRow};
use crate::step::workspace::{OwnLink, Subtask, Workspace, Workspaces};

// What a step or a kind said before the person applied a proposal that says it anew, or lets go of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordsBefore {
    id: String,
    label: String,
    description: String,
    note: String,
    subtasks: Vec<String>,
    shared: Vec<Link>,
    links: Vec<Link>,
}

impl WordsBefore {
    fn step(step: &Step) -> WordsBefore {
        WordsBefore {
            id: step.id().as_str().to_owned(),
            label: step.label().to_owned(),
            description: step.description().to_owned(),
            ..WordsBefore::default()
        }
    }

    // A step that goes takes with it what the person keeps beside it.
    fn lost(step: &Step, beside: &Workspace) -> WordsBefore {
        let links = beside.links().iter();
        let links =
            links.map(|link: &OwnLink| Link::new(link.url().to_owned(), link.title().to_owned()));

        WordsBefore {
            note: beside.note().to_owned(),
            subtasks: beside.subtasks().iter().map(Subtask::label).map(str::to_owned).collect(),
            shared: step.links().to_vec(),
            links: links.collect(),
            ..WordsBefore::step(step)
        }
    }

    fn kind(kind: &Kind) -> WordsBefore {
        WordsBefore {
            id: kind.id().as_str().to_owned(),
            label: kind.label().to_owned(),
            ..WordsBefore::default()
        }
    }

    fn with_shared(self, shared: Vec<Link>) -> WordsBefore {
        WordsBefore { shared, ..self }
    }

    // None of what is no such words, for this row alone holds them and one that is broken is not to hide the rest.
    fn from_row(row: &Json) -> Option<WordsBefore> {
        let text = |member: &str| row.get(member).and_then(Json::as_str).map(str::to_owned);
        let listed = |member: &str| row.get(member).and_then(Json::as_array).unwrap_or_default();
        let links = |member: &str| {
            let links = listed(member).iter().filter_map(|link| {
                let text = |member: &str| link.get(member).and_then(Json::as_str);
                Some(Link::new(
                    text("url")?.to_owned(),
                    text("label")?.to_owned(),
                ))
            });
            links.collect()
        };

        Some(WordsBefore {
            id: text("id")?,
            label: text("label").unwrap_or_default(),
            description: text("description").unwrap_or_default(),
            note: text("note").unwrap_or_default(),
            subtasks: listed("subtasks")
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_owned)
                .collect(),
            shared: links("shared"),
            links: links("links"),
        })
    }

    fn row(&self) -> Json {
        let links = |links: &[Link]| {
            let links = links.iter().map(|link| {
                ObjectBuilder::new().str("url", link.url()).str("label", link.label()).object()
            });
            Json::Array(links.collect())
        };
        let subtasks = self.subtasks.iter().map(|label| Json::String(label.as_str().into()));

        ObjectBuilder::new()
            .str("id", &self.id)
            .str("label", &self.label)
            .str("description", &self.description)
            .str("note", &self.note)
            .json("subtasks", Json::Array(subtasks.collect()))
            .json("shared", links(&self.shared))
            .json("links", links(&self.links))
            .object()
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn subtasks(&self) -> &[String] {
        &self.subtasks
    }

    // The links of the step that everybody sees.
    pub fn shared(&self) -> &[Link] {
        &self.shared
    }

    // The person's own.
    pub fn links(&self) -> &[Link] {
        &self.links
    }
}

// The person's words that an Apply takes the place of. An Apply is not taken back on a phone, so the row that is written with it is where they are read from then on, and no other device has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacedWords {
    steps: Vec<WordsBefore>,
    kinds: Vec<WordsBefore>,
}

impl ReplacedWords {
    pub const KIND: &'static str = "replaced";

    pub fn key(proposal: &ProposalId) -> String {
        format!("{}:{}", ReplacedWords::KIND, proposal.as_str())
    }

    pub fn proposal(key: &str) -> Option<ProposalId> {
        let proposal = key.strip_prefix(ReplacedWords::KIND)?.strip_prefix(':')?;

        ProposalId::new(proposal).ok()
    }

    pub fn new(rows: &[ReviewRow], roadmap: &Roadmap, workspaces: &Workspaces) -> ReplacedWords {
        let of_step = |row: &ReviewRow| row.touched().step().cloned();
        let rewritten = rows.iter().filter(|row| {
            let is_rewritten =
                row.renamed().is_some() || row.described().is_some() || row.has_new_links();
            !row.is_removed() && is_rewritten
        });
        let rewritten = rewritten.filter_map(|row| {
            let step = row.touched().step().and_then(|step| roadmap.step(step))?;
            let words = WordsBefore::step(step);
            Some(match row.has_new_links() {
                true => words.with_shared(step.links().to_vec()),
                false => words,
            })
        });

        let removed = rows.iter().filter(|row| row.is_removed()).filter_map(of_step);
        let merged = rows.iter().flat_map(ReviewRow::merged).map(NamedStep::id).cloned();
        let lost: Vec<StepId> = removed.chain(merged).collect();
        let lost = lost.iter().filter_map(|step| roadmap.step(step));
        let lost = lost.map(|step| WordsBefore::lost(step, workspaces.step(step.id())));

        let kinds = rows.iter().filter(|row| row.renamed().is_some());
        let kinds = kinds.filter_map(|row| row.touched().kind());
        let kinds = kinds.filter_map(|kind| roadmap.kind(kind)).map(WordsBefore::kind);
        ReplacedWords {
            steps: rewritten.chain(lost).collect(),
            kinds: kinds.collect(),
        }
    }

    pub fn from_row(row: &Json) -> ReplacedWords {
        let listed = |member: &str| {
            let listed = row.get(member).and_then(Json::as_array).unwrap_or_default().iter();
            listed.filter_map(WordsBefore::from_row).collect()
        };

        ReplacedWords {
            steps: listed("steps"),
            kinds: listed("kinds"),
        }
    }

    pub fn row(&self) -> Json {
        let listed =
            |words: &[WordsBefore]| Json::Array(words.iter().map(WordsBefore::row).collect());

        ObjectBuilder::new()
            .json("steps", listed(&self.steps))
            .json("kinds", listed(&self.kinds))
            .object()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.kinds.is_empty()
    }

    pub fn step(&self, id: &StepId) -> Option<&WordsBefore> {
        self.steps.iter().find(|words| words.id == id.as_str())
    }

    pub fn kind(&self, id: &KindId) -> Option<&WordsBefore> {
        self.kinds.iter().find(|words| words.id == id.as_str())
    }
}
