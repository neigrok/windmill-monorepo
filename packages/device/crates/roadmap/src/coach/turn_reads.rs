use std::collections::BTreeMap;

use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Link, Step};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::stamps::RecordStamps;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::coach::standing_roadmap::StandingRoadmap;
use crate::words::StepWords;

// The long words of a step as a turn has read them, each where a read gave all of it.
#[derive(Clone, Default, PartialEq)]
pub struct ReadWords {
    description: Option<String>,
    links: Option<Vec<Json>>,
}

impl ReadWords {
    pub fn new(description: Option<String>, links: Option<Vec<Json>>) -> ReadWords {
        ReadWords { description, links }
    }

    pub fn is_empty(&self) -> bool {
        self.description.is_none() && self.links.is_none()
    }

    // With what one line of a read gives of the step. A part after the first goes on from those before it, and a summary that was not cut is all of the description.
    fn reading(self, line: &Json) -> ReadWords {
        let part = line.get("part").and_then(Json::as_number).and_then(|part| part.safe_count());
        let goes_on = part.is_some_and(|part| part > 1);
        let text = |name| line.get(name).and_then(Json::as_str);

        let summary = text("summary")
            .filter(|summary| summary.chars().count() <= StandingRoadmap::SUMMARY_CHARS);
        let before = if goes_on {
            self.description.clone()
        } else {
            None
        };
        let description =
            text("description").map(|description| before.unwrap_or_default() + description);

        let links = line.get("links").and_then(Json::as_array).map(|links| {
            let before = if goes_on { self.links.clone() } else { None };
            [before.unwrap_or_default(), links.to_vec()].concat()
        });

        ReadWords {
            description: description.or(summary.map(str::to_owned)).or(self.description),
            links: links.or(self.links),
        }
    }

    // With what the turn itself wrote, which it knows as it stands.
    fn written(self, words: &StepWords) -> ReadWords {
        words.changes(None).into_iter().fold(self, |read, (field, value)| match (field, value) {
            ("description", Json::String(description)) => ReadWords {
                description: Some(description.into()),
                ..read
            },
            ("links", Json::Array(links)) => ReadWords {
                links: Some(links.into()),
                ..read
            },
            (_, _) => read,
        })
    }

    pub fn json(&self, tree: TreeId, step: &StepId) -> Json {
        let words = ObjectBuilder::new().str("tree", &tree.text()).str("step", step.as_str());
        let words = match &self.description {
            Some(description) => words.str("description", description),
            None => words,
        };

        match &self.links {
            Some(links) => words.json("links", Json::Array(links.clone().into())).object(),
            None => words.object(),
        }
    }
}

// What one turn has read of the person's roadmaps, and wrote itself, to which its writes and its proposals are held.
#[derive(Clone, Default)]
pub struct TurnReads {
    seen: Vec<RecordStamps>,
    // The steps in the order the turn first read of each.
    order: Vec<(TreeId, StepId)>,
    words: BTreeMap<(TreeId, StepId), ReadWords>,
}

impl TurnReads {
    pub fn with_words(mut self, tree: TreeId, step: StepId, words: ReadWords) -> TurnReads {
        self.hold(tree, step, words);
        self
    }

    pub fn with_seen(self, seen: Vec<RecordStamps>) -> TurnReads {
        TurnReads { seen, ..self }
    }

    pub fn seen(&self) -> &[RecordStamps] {
        &self.seen
    }

    pub fn words(&self) -> Vec<(TreeId, &StepId, &ReadWords)> {
        let read = self.order.iter();
        let read = read.filter_map(|key| self.words.get(key).map(|words| (key.0, &key.1, words)));

        read.collect()
    }

    // Takes in what a read answered of one roadmap. One of no roadmap in particular leaves nothing to hold a write to.
    pub fn note_answer(&mut self, roadmaps: &StandingRoadmaps, tree: TreeId, answer: &Json) {
        let lines = ["steps", "completed"].into_iter();
        let lines = lines.filter_map(|list| answer.get(list)).filter_map(Json::as_array).flatten();
        let lines = lines.filter_map(|line| {
            let step = line.get("id").and_then(Json::as_str);
            step.and_then(|step| StepId::new(step).ok()).map(|step| (step, line))
        });
        let lines: Vec<(StepId, &Json)> = lines.collect();

        let steps: Vec<&StepId> = lines.iter().map(|(step, _)| step).collect();
        self.see(roadmaps, tree, &steps, answer.get("tree").is_some());
        for (step, line) in lines {
            let words = self.read_words(tree, &step).reading(line);
            self.hold(tree, step, words);
        }
    }

    // Takes in what the turn wrote, over the roadmaps as it left them.
    pub fn note_write(&mut self, roadmaps: &StandingRoadmaps, write: &CoachWrite, step: &StepId) {
        self.see(roadmaps, write.tree(), &[step], false);

        let written = match write.write() {
            StepWrite::Change { words, .. } | StepWrite::Create { words, .. } => words,
            StepWrite::Mark(..) | StepWrite::Link(_) => return,
        };
        let words = self.read_words(write.tree(), step).written(written);
        self.hold(write.tree(), step.clone(), words);
    }

    // Whether these words would go over some that stand and that the turn has not read as they stand.
    pub fn replaces_unread(
        &self,
        tree: TreeId,
        step: &Step,
        description: Option<&str>,
        links: Option<&[Link]>,
    ) -> bool {
        let read = self.read_words(tree, step.id());

        let stands = step.description();
        let is_new = description.is_some_and(|said| said != stands);
        if is_new && !stands.is_empty() && read.description.as_deref() != Some(stands) {
            return true;
        }

        let is_new = links.is_some_and(|said| said != step.links());
        let stand = StandingRoadmap::links(step);
        is_new && !step.links().is_empty() && read.links.as_deref() != stand.as_array()
    }

    fn read_words(&self, tree: TreeId, step: &StepId) -> ReadWords {
        self.words.get(&(tree, step.clone())).cloned().unwrap_or_default()
    }

    fn hold(&mut self, tree: TreeId, step: StepId, words: ReadWords) {
        if words.is_empty() {
            return;
        }

        let key = (tree, step);
        if self.words.insert(key.clone(), words).is_none() {
            self.order.push(key);
        }
    }

    fn see(
        &mut self,
        roadmaps: &StandingRoadmaps,
        tree: TreeId,
        steps: &[&StepId],
        has_kinds: bool,
    ) {
        let stamps = roadmaps.copy(tree).map(RoadmapCopy::stamps).unwrap_or_default().iter();
        let answered = stamps.filter(|stamps| {
            let is_kind = has_kinds && stamps.tells_of_kind(tree);
            is_kind || steps.iter().any(|step| stamps.tells_of_step(tree, step))
        });

        self.seen.extend(answered.cloned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_description_is_read_once_each_part_of_it_is() {
        let parsed = |line: &str| Json::parse(line.as_bytes()).unwrap();
        let first = parsed(
            r#"{"description":"Tie the ","links":[{"label":"","url":"https://a.example/"}],"part":1}"#,
        );
        let second = parsed(
            r#"{"description":"bowline","links":[{"label":"","url":"https://b.example/"}],"part":2}"#,
        );

        let read = ReadWords::default().reading(&first).reading(&second);

        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = StepId::new("big-task").unwrap();
        let whole = r#"{"description":"Tie the bowline","links":[{"label":"","url":"https://a.example/"},{"label":"","url":"https://b.example/"}],"step":"big-task","tree":"t_0000000000000001"}"#;
        assert_eq!(read.json(tree, &step), parsed(whole));
    }
}
