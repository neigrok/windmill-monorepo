use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::records::Link;
use product_roadmap::values::Links;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::sent_texts::SentTexts;

// What a change does, by the name a call and a record give it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeOp {
    AddStep,
    RemoveStep,
    Rename,
    Describe,
    SetKind,
    Connect,
    Disconnect,
    Merge,
    Split,
    SetProgress,
    AddKind,
    RenameKind,
    RecolorKind,
}

impl ChangeOp {
    pub fn all() -> [ChangeOp; 13] {
        [
            ChangeOp::AddStep,
            ChangeOp::RemoveStep,
            ChangeOp::Rename,
            ChangeOp::Describe,
            ChangeOp::SetKind,
            ChangeOp::Connect,
            ChangeOp::Disconnect,
            ChangeOp::Merge,
            ChangeOp::Split,
            ChangeOp::SetProgress,
            ChangeOp::AddKind,
            ChangeOp::RenameKind,
            ChangeOp::RecolorKind,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            ChangeOp::AddStep => "add_step",
            ChangeOp::RemoveStep => "remove_step",
            ChangeOp::Rename => "rename",
            ChangeOp::Describe => "describe",
            ChangeOp::SetKind => "set_kind",
            ChangeOp::Connect => "connect",
            ChangeOp::Disconnect => "disconnect",
            ChangeOp::Merge => "merge",
            ChangeOp::Split => "split",
            ChangeOp::SetProgress => "set_progress",
            ChangeOp::AddKind => "add_kind",
            ChangeOp::RenameKind => "rename_kind",
            ChangeOp::RecolorKind => "recolor_kind",
        }
    }

    // The fields it must have, and those it may.
    fn fields(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            ChangeOp::AddStep => (
                &["ref", "label"],
                &["description", "kind", "prerequisites", "links"],
            ),
            ChangeOp::RemoveStep => (&["nodeId"], &[]),
            ChangeOp::Rename => (&["nodeId", "label"], &[]),
            ChangeOp::Describe => (&["nodeId"], &["description", "links"]),
            ChangeOp::SetKind => (&["nodeId", "kind"], &[]),
            ChangeOp::Connect | ChangeOp::Disconnect => (&["nodeId", "prerequisiteId"], &[]),
            ChangeOp::Merge => (&["nodeId", "removeId"], &["label", "description"]),
            ChangeOp::Split => (&["nodeId", "parts"], &[]),
            ChangeOp::SetProgress => (&["nodeId", "status"], &[]),
            ChangeOp::AddKind => (&["ref", "label", "hue"], &["description"]),
            ChangeOp::RenameKind => (&["kind", "label"], &[]),
            ChangeOp::RecolorKind => (&["kind", "hue"], &[]),
        }
    }

    fn is_of_a_kind(self) -> bool {
        match self {
            ChangeOp::AddKind | ChangeOp::RenameKind | ChangeOp::RecolorKind => true,
            ChangeOp::AddStep
            | ChangeOp::RemoveStep
            | ChangeOp::Rename
            | ChangeOp::Describe
            | ChangeOp::SetKind
            | ChangeOp::Connect
            | ChangeOp::Disconnect
            | ChangeOp::Merge
            | ChangeOp::Split
            | ChangeOp::SetProgress => false,
        }
    }
}

// One change as a call sends it: its `op`, and fields that name a step or a kind by its id, or a new one by the name an earlier change gave it.
#[derive(Clone, Copy)]
pub struct SentChange<'c>(&'c Json);

impl<'c> SentChange<'c> {
    pub fn new(change: &'c Json) -> SentChange<'c> {
        SentChange(change)
    }

    // Whether a name is of a step or a kind that a proposal is only making: `new:`, and 1 to 32 lowercase letters, digits and dashes, the first no dash.
    pub fn names_a_new_one(name: &str) -> bool {
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let name = name.strip_prefix("new:").unwrap_or_default().as_bytes();
        let starts_plain = name.first().is_some_and(|&first| is_plain(first));

        starts_plain && name.len() <= 32 && name.iter().all(|&byte| is_plain(byte) || byte == b'-')
    }

    pub fn op(self) -> Option<ChangeOp> {
        let name = self.text("op")?;

        ChangeOp::all().into_iter().find(|op| op.name() == name)
    }

    // What a refusal of it names: its step, or else the name it gives a new one, or else its kind.
    pub fn subject(self) -> Option<&'c str> {
        self.text("nodeId").or(self.text("ref")).or(self.text("kind"))
    }

    pub fn steps_named(self) -> Vec<&'c str> {
        let named = [
            self.text("nodeId"),
            self.text("removeId"),
            self.text("prerequisiteId"),
        ];
        let prerequisites = self.items("prerequisites").iter().filter_map(Json::as_str);

        named.into_iter().flatten().chain(prerequisites).collect()
    }

    // The names it gives to new steps or a new kind, in order.
    pub fn refs(self) -> Vec<&'c str> {
        let of_parts = self.parts().into_iter().map(|part| part.text("ref"));

        [self.text("ref")].into_iter().chain(of_parts).flatten().collect()
    }

    pub fn adds_kind(self) -> bool {
        self.op() == Some(ChangeOp::AddKind)
    }

    // The rules of what is sent, before any of what it is sent about. `given` are the names that the changes before it gave.
    pub fn refusal(self, given: &BTreeSet<&str>) -> Option<CoachRefusal> {
        let refused = |code, about: Option<&str>| match about {
            Some(about) => CoachRefusal::naming(code, about),
            None => CoachRefusal::new(code),
        };
        let Some(op) = self.op().filter(|&op| self.is_whole(op)) else {
            return Some(refused(RefusalCode::InvalidInput, self.subject()));
        };

        let mut giving = given.clone();
        if let Some(twice) = self.refs().into_iter().find(|&name| !giving.insert(name)) {
            return Some(refused(RefusalCode::InvalidInput, Some(twice)));
        }

        let sent = [(self.subject(), self)].into_iter();
        let of_parts = self.parts().into_iter().map(|part| (part.text("ref"), part));
        let sent: Vec<(Option<&str>, SentChange<'_>)> = sent.chain(of_parts).collect();
        let codes = sent.iter().map(|(about, change)| (about, change.texts_refusal(op)));
        let codes: Vec<_> = codes.filter_map(|(about, code)| Some((*about, code?))).collect();
        let malformed = codes.iter().find(|(_, code)| *code == RefusalCode::InvalidInput);
        if let Some((about, code)) = malformed.or(codes.first()) {
            return Some(refused(*code, *about));
        }

        let is_unshown = |link: &Link| Links::shown_url(link.url()).is_none();
        let unshown = sent.iter().find(|(_, change)| change.links().iter().any(is_unshown));
        unshown.map(|(about, _)| refused(RefusalCode::AddressNotAllowed, *about))
    }

    // The change as a record keeps it: each new step and kind under the id it is to have, wherever it is named. All else stays as it was sent.
    pub fn recorded(self, ids: &BTreeMap<String, String>) -> Json {
        let name = |value: &Json| match value.as_str().and_then(|name| ids.get(name)) {
            Some(id) => Json::String(id.as_str().into()),
            None => value.clone(),
        };
        let own_id = match self.adds_kind() {
            true => "kind",
            false => "nodeId",
        };

        let members = self.0.as_object().into_iter().flat_map(|change| change.members());
        let recorded = members.fold(
            ObjectBuilder::new(),
            |recorded, (field, value)| match &**field {
                "ref" => recorded.json(own_id, name(value)),
                "nodeId" | "prerequisiteId" | "removeId" | "kind" => {
                    recorded.json(field, name(value))
                }
                "prerequisites" => {
                    let prerequisites = self.items(field).iter().map(name);
                    recorded.json(field, Json::Array(prerequisites.collect()))
                }
                "parts" => {
                    let parts = self.parts().into_iter().map(|part| part.recorded(ids));
                    recorded.json(field, Json::Array(parts.collect()))
                }
                field => recorded.json(field, value.clone()),
            },
        );
        recorded.object()
    }

    fn text(self, field: &str) -> Option<&'c str> {
        self.0.get(field).and_then(Json::as_str)
    }

    fn items(self, field: &str) -> &'c [Json] {
        self.0.get(field).and_then(Json::as_array).unwrap_or_default()
    }

    fn parts(self) -> Vec<SentChange<'c>> {
        self.items("parts").iter().map(SentChange).collect()
    }

    fn links(self) -> Vec<Link> {
        let links = CallInput::new(self.0).optional_links("links");

        links.ok().flatten().unwrap_or_default()
    }

    // Whether it has the fields of its op and no other, and says something by them.
    fn is_whole(self, op: ChangeOp) -> bool {
        let (required, optional) = op.fields();
        let members = self.0.as_object().into_iter().flat_map(|change| change.members());
        let mut fields = members.map(|(field, _)| &**field).filter(|field| *field != "op");
        let is_known = fields.all(|field| required.contains(&field) || optional.contains(&field));
        if !is_known || !required.iter().all(|field| self.0.get(field).is_some()) {
            return false;
        }

        match op {
            ChangeOp::Merge => self.text("nodeId") != self.text("removeId"),
            ChangeOp::Describe => {
                self.0.get("description").is_some() || self.0.get("links").is_some()
            }
            ChangeOp::Split => self.items("parts").len() > 1,
            ChangeOp::AddStep
            | ChangeOp::RemoveStep
            | ChangeOp::Rename
            | ChangeOp::SetKind
            | ChangeOp::Connect
            | ChangeOp::Disconnect
            | ChangeOp::SetProgress
            | ChangeOp::AddKind
            | ChangeOp::RenameKind
            | ChangeOp::RecolorKind => true,
        }
    }

    fn texts_refusal(self, op: ChangeOp) -> Option<RefusalCode> {
        let label = self.text("label");
        let description = self.text("description");
        let links = self.links();
        let sent = SentTexts::default();
        let sent = match op.is_of_a_kind() {
            true => sent.with_kind_label(label).with_kind_description(description),
            false => sent.with_label(label).with_description(description),
        };

        let is_over = links.len() > Links::MAX_LINKS;
        sent.with_links(&links).refusal().or(is_over.then_some(RefusalCode::OverLimit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_one_is_named_by_its_mark_and_a_short_plain_name() {
        let longest = format!("new:{}", "a".repeat(32));
        let names = ["new:a", "new:0-a-", &longest];
        assert_eq!(names.map(SentChange::names_a_new_one), [true; 3]);

        let too_long = format!("new:{}", "a".repeat(33));
        let others = ["", "a", "new:", "new:-a", "new:A", "new:a_b", &too_long];
        assert_eq!(others.map(SentChange::names_a_new_one), [false; 7]);
    }
}
