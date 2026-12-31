use std::collections::BTreeMap;

use product_roadmap::ids::{StepId, TreeId};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::text::diff3::Diff3;

use crate::step::new_step::NewStep;
use crate::step::workspace::ItemId;

// Words a person typed and has not saved, with those they were typed over. So a save can tell what was written elsewhere since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    text: String,
    over: String,
}

impl Typed {
    pub fn new(text: String, over: String) -> Typed {
        Typed { text, over }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn over(&self) -> &str {
        &self.over
    }

    // Long words over those that stand now: what was written elsewhere since stays beside them.
    pub fn joined(&self, now: &str) -> String {
        Diff3::new(&self.over, now, &self.text).text().to_owned()
    }

    // Whether a line became another one since, which one line has no room for beside itself.
    pub fn is_overtaken(&self, now: &str) -> bool {
        now != self.over && now != self.text.trim()
    }

    fn from_row(row: &Json) -> Option<Typed> {
        let text = |member: &str| row.get(member).and_then(Json::as_str).map(str::to_owned);

        Some(Typed::new(text("text")?, text("over")?))
    }

    fn row(&self) -> ObjectBuilder {
        ObjectBuilder::new().str("text", &self.text).str("over", &self.over)
    }
}

// What the line of a step's card that is being written will be, or what it renames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineTarget {
    NewSubtask,
    NewLink,
    Subtask(ItemId),
    Link(ItemId),
}

impl LineTarget {
    fn from_row(row: &Json) -> Option<LineTarget> {
        let named = row.get("renames").and_then(Json::as_str);

        match (row.get("kind").and_then(Json::as_str)?, named) {
            ("subtask", None) => Some(LineTarget::NewSubtask),
            ("subtask", Some(id)) => Some(LineTarget::Subtask(ItemId::new(id))),
            ("link", None) => Some(LineTarget::NewLink),
            ("link", Some(id)) => Some(LineTarget::Link(ItemId::new(id))),
            (_, None | Some(_)) => None,
        }
    }

    fn onto_row(&self, row: ObjectBuilder) -> ObjectBuilder {
        match self {
            LineTarget::NewSubtask => row.str("kind", "subtask"),
            LineTarget::NewLink => row.str("kind", "link"),
            LineTarget::Subtask(id) => row.str("kind", "subtask").str("renames", id.as_str()),
            LineTarget::Link(id) => row.str("kind", "link").str("renames", id.as_str()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftLine {
    target: LineTarget,
    words: Typed,
}

impl DraftLine {
    pub fn new(target: LineTarget, words: Typed) -> DraftLine {
        DraftLine { target, words }
    }

    pub fn target(&self) -> &LineTarget {
        &self.target
    }

    pub fn words(&self) -> &Typed {
        &self.words
    }

    fn from_row(row: &Json) -> Option<DraftLine> {
        let target = LineTarget::from_row(row)?;

        Some(DraftLine::new(target, Typed::from_row(row)?))
    }

    fn row(&self) -> Json {
        self.target.onto_row(self.words.row()).object()
    }
}

// The parts of a step's page a person has typed in and not saved. One they left alone is none, and shows what stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepDraft {
    // What was chosen of a step that is still to be made.
    new_step: Option<NewStep>,
    name: Option<Typed>,
    description: Option<Typed>,
    note: Option<Typed>,
    line: Option<DraftLine>,
    // Those that could not be saved while the next was being written already, the first of them first.
    waiting: Vec<DraftLine>,
}

impl StepDraft {
    pub fn with_new_step(self, new_step: Option<NewStep>) -> StepDraft {
        StepDraft { new_step, ..self }
    }

    pub fn with_name(self, name: Option<Typed>) -> StepDraft {
        StepDraft { name, ..self }
    }

    pub fn with_description(self, description: Option<Typed>) -> StepDraft {
        StepDraft {
            description,
            ..self
        }
    }

    pub fn with_note(self, note: Option<Typed>) -> StepDraft {
        StepDraft { note, ..self }
    }

    pub fn with_line(self, line: Option<DraftLine>) -> StepDraft {
        StepDraft { line, ..self }
    }

    pub fn with_waiting(self, waiting: Vec<DraftLine>) -> StepDraft {
        StepDraft { waiting, ..self }
    }

    pub fn new_step(&self) -> Option<&NewStep> {
        self.new_step.as_ref()
    }

    pub fn name(&self) -> Option<&Typed> {
        self.name.as_ref()
    }

    pub fn description(&self) -> Option<&Typed> {
        self.description.as_ref()
    }

    pub fn note(&self) -> Option<&Typed> {
        self.note.as_ref()
    }

    pub fn line(&self) -> Option<&DraftLine> {
        self.line.as_ref()
    }

    pub fn waiting(&self) -> &[DraftLine] {
        &self.waiting
    }

    pub fn is_empty(&self) -> bool {
        self.texts() == 0 && self.new_step.as_ref().is_none_or(NewStep::is_blank)
    }

    // What was typed that stands nowhere else, in the order the page has it.
    pub fn words(&self) -> Vec<&str> {
        let fields = [&self.name, &self.description, &self.note].into_iter().flatten();
        let lines = self.line.iter().chain(&self.waiting).map(DraftLine::words);
        let is_typed = |typed: &&Typed| typed.text != typed.over;

        let mut words: Vec<&str> = fields.filter(is_typed).map(Typed::text).collect();
        for link in self.new_step.iter().flat_map(NewStep::links) {
            words.push(link.label());
            words.push(link.url());
        }
        words.extend(lines.filter(is_typed).map(Typed::text));

        words.iter_mut().for_each(|text| *text = text.trim());
        words.retain(|text| !text.is_empty());
        words
    }

    // How many texts are unsaved on the page, those that wait among them.
    pub fn texts(&self) -> usize {
        let fields = [&self.name, &self.description, &self.note];
        let fields = fields.into_iter().flatten().count();

        let links = self.new_step.iter().flat_map(NewStep::links).count();

        fields + links + self.line.iter().count() + self.waiting.len()
    }

    // With what was typed on the same page on the phone's other seat. Where words stand here already the others wait as lines of their own, for the page to bring back one by one.
    pub fn joined(self, came: StepDraft) -> StepDraft {
        let mut waiting = self.waiting;
        let parts = [
            (self.name, came.name),
            (self.description, came.description),
            (self.note, came.note),
        ];
        let [name, description, note] = parts.map(|parts| match parts {
            (Some(stood), Some(came)) => {
                if !came.text.trim().is_empty() && came.text != stood.text {
                    let words = Typed::new(came.text, String::new());
                    waiting.push(DraftLine::new(LineTarget::NewSubtask, words));
                }
                Some(stood)
            }
            (stood, came) => stood.or(came),
        });

        let line = match (self.line, came.line) {
            (Some(stood), Some(came)) => {
                if came != stood {
                    waiting.push(came);
                }
                Some(stood)
            }
            (stood, came) => stood.or(came),
        };
        for came in came.waiting {
            if !waiting.contains(&came) {
                waiting.push(came);
            }
        }

        StepDraft {
            new_step: self.new_step.or(came.new_step),
            name,
            description,
            note,
            line,
            waiting,
        }
    }

    fn from_row(step: &StepId, row: &Json) -> StepDraft {
        let typed = |member: &str| row.get(member).and_then(Typed::from_row);
        let waiting = row.get("waiting").and_then(Json::as_array).unwrap_or_default();

        StepDraft {
            new_step: row.get("new").map(|new| NewStep::from_row(step.clone(), new)),
            name: typed("name"),
            description: typed("description"),
            note: typed("note"),
            line: row.get("line").and_then(DraftLine::from_row),
            waiting: waiting.iter().filter_map(DraftLine::from_row).collect(),
        }
    }

    fn row(&self) -> Json {
        let texts = [
            ("name", &self.name),
            ("description", &self.description),
            ("note", &self.note),
        ];
        let texts = texts.into_iter().filter_map(|(member, typed)| Some((member, typed.as_ref()?)));
        let row = texts.fold(ObjectBuilder::new(), |row, (member, typed)| {
            row.json(member, typed.row().object())
        });

        let row = match &self.new_step {
            Some(new_step) => row.json("new", new_step.row()),
            None => row,
        };
        let row = match &self.line {
            Some(line) => row.json("line", line.row()),
            None => row,
        };
        if self.waiting.is_empty() {
            return row.object();
        }

        let waiting: Vec<Json> = self.waiting.iter().map(DraftLine::row).collect();
        row.json("waiting", Json::Array(waiting.into())).object()
    }
}

// A save of some of a draft. The step is everybody's who sees the roadmap, and what stands beside it is the person's alone: they lie in two scopes, so they are two gestures, and each lets go of the words it saved and of no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saving {
    saved: StepDraft,
    kept: StepDraft,
}

impl Saving {
    // `kept` is what goes on being unsaved: the rest of a page whose line alone is saved.
    pub fn new(saved: StepDraft, kept: StepDraft) -> Saving {
        Saving { saved, kept }
    }

    pub fn saved(&self) -> &StepDraft {
        &self.saved
    }

    // What is unsaved still once the step's own words are written.
    pub fn after_step(&self) -> StepDraft {
        StepDraft {
            note: self.saved.note.clone().or_else(|| self.kept.note.clone()),
            line: self.saved.line.clone(),
            ..self.kept.clone()
        }
    }

    // And once those beside it are too.
    pub fn after_all(&self) -> &StepDraft {
        &self.kept
    }
}

// The unsaved words of a roadmap's steps. They lie in a row that never leaves the phone, so they outlive the app, and no length is too much for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepDrafts(BTreeMap<StepId, StepDraft>);

impl StepDrafts {
    // The kind of row the registry declares it under.
    pub const KIND: &'static str = "stepDrafts";

    pub fn key(tree: TreeId) -> String {
        format!("{}:{}", StepDrafts::KIND, tree.text())
    }

    // The roadmap that a row's drafts are about.
    pub fn tree(row_key: &str) -> Option<TreeId> {
        let tree = row_key.strip_prefix(StepDrafts::KIND)?.strip_prefix(':')?;

        TreeId::new(tree).ok()
    }

    // What of the row can be read: it is the phone's own, and nothing is refused for its sake.
    pub fn new(row: &Json) -> StepDrafts {
        let members = row.as_object().into_iter().flat_map(|row| row.members());
        let drafts = members.filter_map(|(step, draft)| {
            let step = StepId::new(step).ok()?;
            let draft = StepDraft::from_row(&step, draft);
            Some((step, draft)).filter(|(_, draft)| !draft.is_empty())
        });

        StepDrafts(drafts.collect())
    }

    pub fn draft(&self, step: &StepId) -> Option<&StepDraft> {
        self.0.get(step)
    }

    // The step that was left half made. Of two, the phone's other seat having brought one, the second waits for the first.
    pub fn half_made(&self) -> Option<&StepDraft> {
        self.0.values().find(|draft| draft.new_step.is_some())
    }

    pub fn all(&self) -> &BTreeMap<StepId, StepDraft> {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn with_draft(mut self, step: StepId, draft: StepDraft) -> StepDrafts {
        if draft.is_empty() {
            self.0.remove(&step);
        } else {
            self.0.insert(step, draft);
        }
        self
    }

    pub fn texts(&self) -> usize {
        self.0.values().map(StepDraft::texts).sum()
    }

    // With the drafts that came to this row, each beside that of its own step.
    pub fn joined(self, came: StepDrafts) -> StepDrafts {
        came.0.into_iter().fold(self, |mut drafts, (step, came)| {
            let stood = drafts.0.remove(&step).unwrap_or_default();
            drafts.with_draft(step, stood.joined(came))
        })
    }

    pub fn without_steps(mut self, steps: &[StepId]) -> StepDrafts {
        self.0.retain(|step, _| !steps.contains(step));
        self
    }

    // None once nothing is unsaved.
    pub fn row(&self) -> Option<Json> {
        if self.is_empty() {
            return None;
        }

        let drafts = self.0.iter();
        let row = drafts.fold(ObjectBuilder::new(), |row, (step, draft)| {
            row.json(step.as_str(), draft.row())
        });
        Some(row.object())
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::records::{Hue, Link};
    use sync_core::jcs::Canonical;

    use super::*;

    #[test]
    fn unsaved_words_come_back_from_their_row_whatever_they_were_typed_into() {
        let typed = |text: &str| Typed::new(text.to_owned(), "Original words".to_owned());
        let targets = [
            LineTarget::NewSubtask,
            LineTarget::NewLink,
            LineTarget::Subtask(ItemId::new("sub00001")),
            LineTarget::Link(ItemId::new("lnk00001")),
        ];

        let mut drafts = StepDrafts::default();
        for (place, target) in targets.into_iter().enumerate() {
            let step = StepId::new(&format!("step-{place}")).unwrap();
            let begun = NewStep::new(step.clone())
                .with_hue(Hue::Plum)
                .with_requires(vec![StepId::new("step-3").unwrap()])
                .with_opens(vec![StepId::new("step-2").unwrap()])
                .with_roadmap(TreeId::new("t_00000000000000ff").ok())
                .with_links(vec![Link::new(
                    "https://example.com".to_owned(),
                    "First".to_owned(),
                )]);
            let draft = StepDraft::default()
                .with_new_step((place == 0).then_some(begun))
                .with_name(Some(typed("Big task")))
                .with_description(Some(typed("New \"words\"\n")))
                .with_note(Some(typed("")))
                .with_line(Some(DraftLine::new(target.clone(), typed("Small task"))))
                .with_waiting(vec![
                    DraftLine::new(target, typed("First task")),
                    DraftLine::new(LineTarget::NewSubtask, typed("Second task")),
                ]);
            drafts = drafts.with_draft(step, draft);
        }

        let row = drafts.row().unwrap();
        let kept = Json::parse(Canonical::new(&row).as_str().as_bytes()).unwrap();
        assert_eq!(StepDrafts::new(&kept), drafts);
    }

    #[test]
    fn a_row_that_cannot_be_read_holds_no_words_and_the_rest_of_it_does() {
        let row = r#"{ "big-task": { "name": { "text": "Big task", "over": "" }, "note": 1 },
            "small-task": { "line": { "kind": "shared", "text": "a", "over": "" } }, "last-task": [] }"#;

        let drafts = StepDrafts::new(&Json::parse(row.as_bytes()).unwrap());

        let name = Typed::new("Big task".to_owned(), String::new());
        let big = StepDraft::default().with_name(Some(name));
        let step = StepId::new("big-task").unwrap();
        assert_eq!(drafts, StepDrafts::default().with_draft(step, big));
    }

    #[test]
    fn a_line_from_the_other_seat_waits_behind_the_one_that_stands_and_is_there_once() {
        let line = |text: &str| {
            let words = Typed::new(text.to_owned(), String::new());
            DraftLine::new(LineTarget::NewSubtask, words)
        };
        let page = |text: &str, waiting: &[&str]| {
            let waiting = waiting.iter().map(|text| line(text)).collect();
            StepDraft::default().with_line(Some(line(text))).with_waiting(waiting)
        };

        let stood = page("Big task", &["First task"]);
        let came = page("Small task", &["First task", "Second task"]);
        let met = page("Big task", &["First task", "Small task", "Second task"]);
        assert_eq!(stood.joined(came), met);

        let alone = page("Big task", &[]);
        assert_eq!(alone.clone().joined(alone.clone()), alone);
        assert_eq!(StepDraft::default().joined(alone.clone()), alone);
    }

    #[test]
    fn a_draft_that_holds_nothing_leaves_no_row() {
        let step = StepId::new("big-task").unwrap();
        let note = Some(Typed::new("Its words".to_owned(), String::new()));
        let draft = StepDraft::default().with_note(note);
        let drafts = StepDrafts::default().with_draft(step.clone(), draft);

        assert_eq!(
            drafts.clone().with_draft(step.clone(), StepDraft::default()).row(),
            None
        );
        assert_eq!(drafts.without_steps(&[step]).row(), None);
    }

    #[test]
    fn long_words_are_joined_to_those_written_meanwhile_and_a_line_is_overtaken() {
        let words = Typed::new("One\nTwo\nMine\n".to_owned(), "One\nTwo\n".to_owned());
        let joined = words.joined("Theirs\nOne\nTwo\n");
        assert_eq!(joined, "Theirs\nOne\nTwo\nMine\n");

        let line = Typed::new(" Mine ".to_owned(), "Original name".to_owned());
        let overtaken = ["Original name", "Mine", "Theirs"].map(|now| line.is_overtaken(now));
        assert_eq!(overtaken, [false, false, true]);
    }
}
