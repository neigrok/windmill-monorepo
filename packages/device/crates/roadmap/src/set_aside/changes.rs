use std::collections::BTreeMap;

use device_kit::refusals::{Refusal, Refusals};
use product_roadmap::ids::{StepId, TreeId};
use sync_core::id::ScopeRef;
use sync_replica::model::notice::ReadNotice;
use sync_replica::model::references::RecordName;

use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::set_aside::known_names::KnownNames;
use crate::set_aside::lost_drafts::LostDraft;

// Why a change can stand nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    RoadmapDeleted,
    RoadmapFull,
    AccessEnded,
    NoteTooLong,
    StepDeleted,
}

impl Reason {
    // None of a refusal that no person brings about.
    fn new(code: &str, type_name: &str) -> Option<Reason> {
        match code {
            "scope-dead" => Some(Reason::RoadmapDeleted),
            "cap" => Some(Reason::RoadmapFull),
            "forbidden" | "not-found" => Some(Reason::AccessEnded),
            "too-large" if type_name == DrawnRecord::NOTE => Some(Reason::NoteTooLong),
            _ => None,
        }
    }
}

// What a person did, as the list says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    NewStep,
    StepEdited,
    NewKind,
    KindEdited,
    RoadmapRenamed,
    GuideEdited,
    NewSubtask,
    SubtaskEdited,
    NewLink,
    LinkEdited,
    NoteEdited,
}

// One record that a refused change wrote, all its writes together, with the words among them in the order they are read. A mark or a link between steps has none.
struct WrittenRecord {
    scope: ScopeRef,
    name: RecordName,
    is_made: bool,
    values: BTreeMap<Box<str>, String>,
}

impl WrittenRecord {
    // Each record once, where it was first written.
    fn all(refusal: &Refusal) -> Vec<WrittenRecord> {
        let mut records: Vec<WrittenRecord> = Vec::new();
        for record in refusal.records() {
            let written = record.written();
            let registers = written.registers().into_iter().filter_map(|(field, register)| {
                Some((field, register.value().as_str()?.trim().to_owned()))
            });
            let texts = written.texts().into_iter();
            let texts = texts.map(|(field, text)| (field.into(), text.text().trim().to_owned()));
            let values = registers.chain(texts);

            let met = records
                .iter_mut()
                .find(|met| met.scope == *record.scope() && met.name == *written.name());
            match met {
                Some(met) => {
                    met.is_made |= written.creates();
                    met.values.extend(values);
                }
                None => records.push(WrittenRecord {
                    scope: record.scope().clone(),
                    name: written.name().clone(),
                    is_made: written.creates(),
                    values: values.collect(),
                }),
            }
        }

        records
    }

    fn words(&self) -> Vec<&str> {
        let fields: &[&str] = match self.name.type_name() {
            DrawnRecord::STEP | DrawnRecord::KIND => &["label", "description"],
            DrawnRecord::META => &["title", "guide"],
            DrawnRecord::SUBTASK => &["label"],
            DrawnRecord::OWN_LINK => &["title", "url"],
            DrawnRecord::NOTE => &["text"],
            _ => &[],
        };

        fields.iter().filter_map(|field| self.value(field)).collect()
    }

    fn value(&self, field: &str) -> Option<&str> {
        self.values.get(field).map(String::as_str).filter(|value| !value.is_empty())
    }

    fn deed(&self) -> Option<Deed> {
        let deed = match (self.name.type_name(), self.is_made) {
            (DrawnRecord::STEP, true) => Deed::NewStep,
            (DrawnRecord::STEP, false) => Deed::StepEdited,
            (DrawnRecord::KIND, true) => Deed::NewKind,
            (DrawnRecord::KIND, false) => Deed::KindEdited,
            (DrawnRecord::META, _) if self.value("guide").is_some() => Deed::GuideEdited,
            (DrawnRecord::META, _) => Deed::RoadmapRenamed,
            (DrawnRecord::SUBTASK, true) => Deed::NewSubtask,
            (DrawnRecord::SUBTASK, false) => Deed::SubtaskEdited,
            (DrawnRecord::OWN_LINK, true) => Deed::NewLink,
            (DrawnRecord::OWN_LINK, false) => Deed::LinkEdited,
            (DrawnRecord::NOTE, _) => Deed::NoteEdited,
            _ => return None,
        };

        Some(deed)
    }

    // The name it was given in the change, or else the one it had. A subtask and a link go by their own alone.
    fn title(&self, tree: TreeId, names: &KnownNames) -> Option<String> {
        let id = self.name.id().text().unwrap_or_default();
        let known = |type_name| names.record(tree, type_name, &id);
        let title = match self.name.type_name() {
            DrawnRecord::STEP => self.value("label").or_else(|| known(DrawnRecord::STEP)),
            DrawnRecord::NOTE => known(DrawnRecord::STEP),
            DrawnRecord::KIND => self.value("label").or_else(|| known(DrawnRecord::KIND)),
            DrawnRecord::META => self.value("title").or_else(|| names.roadmap(tree)),
            DrawnRecord::SUBTASK => self.value("label"),
            DrawnRecord::OWN_LINK => self.value("title"),
            _ => None,
        };

        title.filter(|title| !title.is_empty()).map(str::to_owned)
    }
}

// What letting go of a change takes from the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Refusal(ReadNotice),
    Draft { tree: TreeId, step: StepId },
}

// A change that can stand nowhere, with every word a person wrote in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsideChange {
    source: Source,
    tree: TreeId,
    reason: Reason,
    title: String,
    deed: Deed,
    words: String,
}

impl AsideChange {
    // None of a change that holds no words.
    fn refused(refusal: &Refusal, reason: Reason, names: &KnownNames) -> Option<AsideChange> {
        let records = WrittenRecord::all(refusal);
        let worded = records.iter().find(|record| !record.words().is_empty())?;
        let tree = RoadmapScope::named_tree(&worded.scope)?;

        let words: Vec<&str> = records.iter().flat_map(WrittenRecord::words).collect();
        let words = words.join("\n\n");
        let title = worded.title(tree, names);
        Some(AsideChange {
            source: Source::Refusal(refusal.as_read().clone()),
            tree,
            reason,
            title: title.unwrap_or_else(|| AsideChange::first_line(&words)),
            deed: worded.deed()?,
            words,
        })
    }

    fn lost(lost: &LostDraft, names: &KnownNames) -> Option<AsideChange> {
        let words = lost.draft().words().join("\n\n");
        if words.is_empty() {
            return None;
        }

        let typed = lost.draft().name().map(|name| name.text().trim());
        let typed = typed.filter(|name| !name.is_empty());
        let known = || names.record(lost.tree(), DrawnRecord::STEP, lost.step().as_str());
        let title = typed.or_else(known).map(str::to_owned);
        let deed = if lost.draft().new_step().is_some() {
            Deed::NewStep
        } else {
            Deed::StepEdited
        };
        Some(AsideChange {
            source: Source::Draft {
                tree: lost.tree(),
                step: lost.step().clone(),
            },
            tree: lost.tree(),
            reason: lost.reason(),
            title: title.unwrap_or_else(|| AsideChange::first_line(&words)),
            deed,
            words,
        })
    }

    fn first_line(words: &str) -> String {
        words.lines().next().unwrap_or_default().to_owned()
    }

    // It names the change among those that are shown, and tells nothing of it.
    pub fn id(&self) -> String {
        match &self.source {
            Source::Refusal(read) => read.id().to_owned(),
            Source::Draft { tree, step } => format!("draft:{}/{}", tree.text(), step.as_str()),
        }
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn deed(&self) -> Deed {
        self.deed
    }

    pub fn words(&self) -> &str {
        &self.words
    }
}

// The changes of one roadmap that have one reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsideGroup {
    tree: TreeId,
    // None of a roadmap that was never read since the app started.
    roadmap: Option<String>,
    reason: Reason,
    changes: Vec<AsideChange>,
}

impl AsideGroup {
    pub fn roadmap(&self) -> Option<&str> {
        self.roadmap.as_deref()
    }

    pub fn reason(&self) -> Reason {
        self.reason
    }

    pub fn changes(&self) -> &[AsideChange] {
        &self.changes
    }
}

// What a person wrote that no roadmap holds, kept on the phone until they copied it out or discarded it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetAside {
    groups: Vec<AsideGroup>,
    // The refusals no person brings about: a fault of ours, and shown to nobody.
    unexpected: Vec<String>,
}

impl SetAside {
    // What was refused in the order it was, then what was lost.
    pub fn new(refusals: &Refusals, lost: &[LostDraft], names: &KnownNames) -> SetAside {
        let mut unexpected = Vec::new();
        let mut changes = Vec::new();
        for refusal in refusals.all() {
            let first = refusal.records().first();
            let type_name = first.map_or("", |record| record.written().name().type_name());
            match Reason::new(refusal.code(), type_name) {
                Some(reason) => changes.extend(AsideChange::refused(refusal, reason, names)),
                None => unexpected.push(refusal.as_read().id().to_owned()),
            }
        }
        changes.extend(lost.iter().filter_map(|lost| AsideChange::lost(lost, names)));

        let mut groups: Vec<AsideGroup> = Vec::new();
        for change in changes {
            let met = groups
                .iter_mut()
                .find(|group| group.tree == change.tree && group.reason == change.reason);
            match met {
                Some(group) => group.changes.push(change),
                None => groups.push(AsideGroup {
                    tree: change.tree,
                    roadmap: names.roadmap(change.tree).map(str::to_owned),
                    reason: change.reason,
                    changes: vec![change],
                }),
            }
        }

        SetAside { groups, unexpected }
    }

    pub fn groups(&self) -> &[AsideGroup] {
        &self.groups
    }

    pub fn count(&self) -> usize {
        self.groups.iter().map(|group| group.changes.len()).sum()
    }

    pub fn unexpected(&self) -> &[String] {
        &self.unexpected
    }

    // What letting go of those named takes, as they are shown here.
    pub fn sources(&self, ids: &[String]) -> Vec<Source> {
        let changes = self.groups.iter().flat_map(|group| &group.changes);
        let named = changes.filter(|change| ids.contains(&change.id()));

        named.map(|change| change.source.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};
    use sync_core::id::ReplicaId;
    use sync_replica::model::notice::Notice;
    use sync_replica::store::key::Handle;

    use super::*;
    use crate::cases::CaseRecord;

    fn refusals(notices: &[Value]) -> Refusals {
        let registry = CaseRecord::registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let notices = notices.iter().enumerate().map(|(place, notice)| {
            let mut notice = notice.clone();
            for written in notice["content"]["d"].as_array_mut().unwrap() {
                // A case leaves out what a text was typed over, which no phone does.
                if let Some(text) = written.pointer_mut("/x/text") {
                    text["base"] = json!({ "rev": 1 });
                }
            }
            let notice = CaseRecord::parsed(&notice);
            Notice::new(handle.clone(), place as u64, &registry, &notice).unwrap()
        });

        Refusals::new(&notices.collect::<Vec<Notice>>())
    }

    fn notice(id: &str, code: &str, scope: &str, written: Value) -> Value {
        json!({ "id": id, "scope": scope, "code": code, "content": { "d": written }, "at": 1000 })
    }

    // The names of a roadmap with one step, and how its records' scopes end.
    fn names() -> (KnownNames, String) {
        let nodes = json!([{ "id": "big-task", "label": "Big task", "ord": "a0" }]);
        let records = json!([{ "id": "Home", "own": true, "meta": { "title": "Original roadmap" }, "nodes": nodes }]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(records).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        (
            KnownNames::new(None, &account),
            names.id("Home").unwrap().text(),
        )
    }

    // The cases list a mark too, which holds no word of a person's and is not shown to one.
    #[test]
    fn a_change_is_listed_with_why_and_what_was_written_as_the_shared_cases_say() {
        let cases = include_str!("../../../../../api-contract/roadmap/domain/landing-actions.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();
        let cases = cases.iter().filter(|case| case["input"]["read"] == "cannotLand");

        let mut answered = 0;
        for case in cases {
            let notices = case["input"]["input"]["notices"].as_array().unwrap();
            let expected = &case["expect"]["result"];
            let set_aside = SetAside::new(&refusals(notices), &[], &KnownNames::default());

            let listed = set_aside.groups().iter().flat_map(|group| {
                let changes = group.changes().iter();
                changes.map(|change| {
                    let reason = match group.reason() {
                        Reason::RoadmapDeleted => "roadmapDeleted",
                        Reason::RoadmapFull => "capFilled",
                        Reason::AccessEnded => "accessEnded",
                        Reason::NoteTooLong => "noteTooLong",
                        Reason::StepDeleted => unreachable!("a draft's alone"),
                    };
                    let is_made = change.deed() == Deed::NewStep;
                    (change.id(), reason, is_made, change.words().to_owned())
                })
            });
            let worded = expected["listed"].as_array().unwrap().iter().filter_map(|listed| {
                let fields = ["label", "description", "text"].into_iter();
                let words: Vec<&str> =
                    fields.filter_map(|field| listed["values"][field].as_str()).collect();
                let id = listed["id"].as_str()?.to_owned();
                let reason = listed["reason"].as_str()?;
                (!words.is_empty())
                    .then(|| (id, reason, listed["made"] == true, words.join("\n\n")))
            });
            assert_eq!(
                listed.collect::<Vec<_>>(),
                worded.collect::<Vec<_>>(),
                "{}",
                case["name"]
            );

            let unexpected = expected["unexpected"].as_array().unwrap().iter();
            let unexpected: Vec<&str> =
                unexpected.map(|refusal| refusal["id"].as_str().unwrap()).collect();
            assert_eq!(set_aside.unexpected(), unexpected);
            answered += 1;
        }
        assert_eq!(answered, 2);
    }

    // Copied steps are refused all at once, and Copy is to bring back every word of them.
    #[test]
    fn a_change_of_several_records_goes_by_the_first_with_words_and_keeps_the_words_of_all() {
        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let made = |id: &str, label: &str| json!({ "t": "node", "id": id, "born": stamp, "life": ["alive", stamp], "f": { "label": [label, stamp] } });
        let link = json!({ "t": "edge", "id": ["big-task", "last-task"], "born": stamp, "life": ["alive", stamp] });
        let pasted = json!([
            link,
            made("big-task", " Big task "),
            made("last-task", "Last task")
        ]);
        let (names, tree) = names();

        let refused = refusals(&[notice(
            "notice:g1/0",
            "cap",
            &format!("tree/{tree}"),
            pasted,
        )]);
        let set_aside = SetAside::new(&refused, &[], &names);

        let [group] = set_aside.groups() else {
            panic!("one roadmap for one reason is one group");
        };
        let [change] = group.changes() else {
            panic!("what was refused at once is one change");
        };
        assert_eq!(group.roadmap(), Some("Original roadmap"));
        assert_eq!((change.title(), change.deed()), ("Big task", Deed::NewStep));
        assert_eq!(change.words(), "Big task\n\nLast task");
    }

    #[test]
    fn each_kind_of_change_is_said_by_what_was_done_and_named_by_what_it_had() {
        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let wrote = |type_name: &str, id: &str, field: &str, value: &str| json!([{ "t": type_name, "id": id, "f": { field: [value, stamp] } }]);
        let note = json!([{ "t": "stepNote", "id": "big-task", "x": { "text": { "text": "First line\nLast line" } } }]);
        let (names, tree) = names();
        let overlay = &format!("self/overlay/{tree}");
        let tree = &format!("tree/{tree}");
        let refused = refusals(&[
            notice(
                "notice:g1/0",
                "scope-dead",
                tree,
                wrote("meta", "meta", "title", "New name"),
            ),
            notice(
                "notice:g2/0",
                "scope-dead",
                tree,
                wrote("meta", "meta", "guide", "Be kind."),
            ),
            notice(
                "notice:g3/0",
                "scope-dead",
                tree,
                wrote("kind", "blue", "label", "Water"),
            ),
            notice(
                "notice:g4/0",
                "scope-dead",
                tree,
                wrote("node", "big-task", "description", "All of it."),
            ),
            notice(
                "notice:g9/0",
                "scope-dead",
                tree,
                wrote("node", "big-task", "label", "Bigger task"),
            ),
            notice(
                "notice:g5/0",
                "scope-dead",
                overlay,
                wrote("subtask", "sub00001", "label", "Small task"),
            ),
            notice(
                "notice:g6/0",
                "scope-dead",
                overlay,
                wrote("stepLink", "lnk00001", "url", "https://example.com"),
            ),
            notice("notice:g7/0", "too-large", overlay, note),
            notice("notice:g8/0", "scope-dead", "self/roadmap", json!([])),
            notice(
                "notice:g10/0",
                "too-large",
                tree,
                wrote("meta", "meta", "guide", "Be kind."),
            ),
        ]);

        let set_aside = SetAside::new(&refused, &[], &names);
        let listed: Vec<String> = set_aside
            .groups()
            .iter()
            .flat_map(|group| {
                let reason = group.reason();
                let changes = group.changes().iter();
                changes
                    .map(move |change| format!("{reason:?} {:?} {}", change.deed(), change.title()))
            })
            .collect();
        assert_eq!(
            listed,
            [
                "RoadmapDeleted RoadmapRenamed New name",
                "RoadmapDeleted GuideEdited Original roadmap",
                "RoadmapDeleted KindEdited Water",
                "RoadmapDeleted StepEdited Big task",
                "RoadmapDeleted StepEdited Bigger task",
                "RoadmapDeleted SubtaskEdited Small task",
                "RoadmapDeleted LinkEdited https://example.com",
                "NoteTooLong NoteEdited Big task",
            ]
        );
        assert_eq!(set_aside.count(), 8);
        assert_eq!(set_aside.unexpected(), ["notice:g10/0"]);
    }
}
