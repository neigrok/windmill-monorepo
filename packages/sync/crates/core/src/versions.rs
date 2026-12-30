use std::collections::BTreeMap;

use crate::declarations::types::TypeDecl;
use crate::json::{Json, Object};
use crate::record::{Life, ObjectMembers, Part, Record, Register, Text};
use crate::seq::Seq;
use crate::stamp::Stamp;

// E-7: the parts of a record that change each on its own, in the order a row lists them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Born,
    Life,
    Field(Box<str>),
    Text(Box<str>),
}

impl Slot {
    // `{kind: 'born' | 'life'}` or `{kind: 'field' | 'text', name}`.
    pub fn parse(slot: &Json) -> Option<Self> {
        let members = ObjectMembers::new(slot, &["kind", "name"]).ok()?;
        let name = members.get("name").map(Json::as_str);

        match (members.get("kind")?.as_str()?, name) {
            ("born", None) => Some(Self::Born),
            ("life", None) => Some(Self::Life),
            ("field", Some(Some(name))) => Some(Self::Field(name.into())),
            ("text", Some(Some(name))) => Some(Self::Text(name.into())),
            _ => None,
        }
    }

    // Whether a record of the type may hold a version there. A serial has none.
    pub fn is_declared(&self, type_decl: &TypeDecl) -> bool {
        match self {
            Self::Born => type_decl.identity().is_born(),
            Self::Life => type_decl.life(),
            Self::Field(name) => {
                let field = type_decl.field(name);
                field.is_some_and(|field| Part::Registers.check(field).is_ok())
            }
            Self::Text(name) => {
                let field = type_decl.field(name);
                field.is_some_and(|field| Part::Texts.check(field).is_ok())
            }
        }
    }

    // The slot's version, none while unset; a field its type no longer declares reads as kept.
    pub fn version(&self, record: &Record) -> Option<SlotVersion> {
        let lattices = record.lattices();
        match self {
            Self::Born => {
                let born = lattices.born()?;
                Some(SlotVersion::Born(born.stamp()))
            }
            Self::Life => {
                let life = lattices.life()?;
                Some(SlotVersion::Life(life.stamp()))
            }
            Self::Field(name) => {
                let stamp = match record.type_decl().field(name) {
                    Some(field) => lattices.register(field)?.stamp(),
                    None => {
                        Register::decode(record.undeclared(Part::Registers, name)?).ok()?.stamp()
                    }
                };
                Some(SlotVersion::Field(name.clone(), stamp))
            }
            Self::Text(name) => {
                let rev = match record.type_decl().field(name) {
                    Some(field) => record.text(field)?.rev(),
                    None => Text::decode(record.undeclared(Part::Texts, name)?).ok()?.rev(),
                };
                Some(SlotVersion::Text(name.clone(), rev))
            }
        }
    }

    pub fn to_json(&self) -> Json {
        let (kind, name) = match self {
            Self::Born => ("born", None),
            Self::Life => ("life", None),
            Self::Field(name) => ("field", Some(name)),
            Self::Text(name) => ("text", Some(name)),
        };

        let kind = (Box::from("kind"), Json::String(kind.into()));
        let name = name.map(|name| (Box::from("name"), Json::String(name.clone())));
        Json::Object(Object::new([kind].into_iter().chain(name).collect()))
    }
}

// A slot with its version: a born, a life or a field by its stamp, a text by its rev.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotVersion {
    Born(Stamp),
    Life(Stamp),
    Field(Box<str>, Stamp),
    Text(Box<str>, Seq),
}

impl SlotVersion {
    // The two members of `{slot, version}`, the version of the kind its slot changes by.
    pub fn parse(slot: &Json, version: &Json) -> Option<Self> {
        let slot = Slot::parse(slot)?;
        let version = Version::parse(version)?;

        match (slot, version) {
            (Slot::Born, Version::Stamp(stamp)) => Some(Self::Born(stamp)),
            (Slot::Life, Version::Stamp(stamp)) => Some(Self::Life(stamp)),
            (Slot::Field(name), Version::Stamp(stamp)) => Some(Self::Field(name, stamp)),
            (Slot::Text(name), Version::Revision(rev)) => Some(Self::Text(name, rev)),
            (Slot::Born | Slot::Life | Slot::Field(_), Version::Revision(_))
            | (Slot::Text(_), Version::Stamp(_)) => None,
        }
    }

    // Every slot a record holds, in E-7's order.
    pub fn held(record: &Record) -> Vec<Self> {
        let registers = record.part_members(Part::Registers).into_iter();
        let fields = registers.map(|member| Slot::Field(member.name().into()));
        let heads = record.part_members(Part::Texts).into_iter();
        let texts = heads.map(|member| Slot::Text(member.name().into()));

        let slots = [Slot::Born, Slot::Life].into_iter().chain(fields).chain(texts);
        slots.filter_map(|slot| slot.version(record)).collect()
    }

    // Whether a record still stands at this version.
    pub fn is_held(&self, record: &Record) -> bool {
        self.slot().version(record).as_ref() == Some(self)
    }

    // The slots `after` holds otherwise than `before`, all when new; values may share a stamp or rev, so values tell.
    pub fn changed(before: Option<&Record>, after: &Record) -> Vec<Self> {
        let mut changed = Self::held(after);
        let Some(before) = before else {
            return changed;
        };

        let type_decl = after.type_decl();
        let held = before.lattices();
        let written = after.lattices();
        changed.retain(|version| match version {
            Self::Born(_) => held.born() != written.born(),
            Self::Life(_) => held.life() != written.life(),
            Self::Field(name, _) => type_decl
                .field(name)
                .is_some_and(|field| held.register(field) != written.register(field)),
            Self::Text(name, _) => {
                type_decl.field(name).is_some_and(|field| before.text(field) != after.text(field))
            }
        });
        changed
    }

    pub fn slot(&self) -> Slot {
        match self {
            Self::Born(_) => Slot::Born,
            Self::Life(_) => Slot::Life,
            Self::Field(name, _) => Slot::Field(name.clone()),
            Self::Text(name, _) => Slot::Text(name.clone()),
        }
    }

    // The version by itself, of the kind its slot changes by.
    pub fn version(&self) -> Version {
        match self {
            Self::Born(stamp) | Self::Life(stamp) | Self::Field(_, stamp) => Version::Stamp(*stamp),
            Self::Text(_, rev) => Version::Revision(*rev),
        }
    }

    pub fn to_json(&self) -> Json {
        let members = BTreeMap::from([
            (Box::from("slot"), self.slot().to_json()),
            (Box::from("version"), self.version().to_json()),
        ]);
        Json::Object(Object::new(members))
    }
}

// A slot's version by itself, as a receipt and a reference give one: a stamp, or a text's revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Version {
    Stamp(Stamp),
    Revision(Seq),
}

impl Version {
    // `{kind: 'stamp', stamp}` or `{kind: 'text', revision}`. No slot stands at the unset stamp, and a text's first head is rev 1 or later.
    pub fn parse(version: &Json) -> Option<Self> {
        match version.get("kind").and_then(Json::as_str) {
            Some("stamp") => {
                let members = ObjectMembers::new(version, &["kind", "stamp"]).ok()?;
                let stamp = Stamp::decode(members.get("stamp")?).ok()?;

                (!stamp.is_unset()).then_some(Self::Stamp(stamp))
            }
            Some("text") => {
                let members = ObjectMembers::new(version, &["kind", "revision"]).ok()?;
                let rev = Seq::parse(members.get("revision")?)?;

                (rev > Seq::ZERO).then_some(Self::Revision(rev))
            }
            Some(_) | None => None,
        }
    }

    pub fn to_json(&self) -> Json {
        let members = match self {
            Self::Stamp(stamp) => BTreeMap::from([
                (Box::from("kind"), Json::String("stamp".into())),
                (Box::from("stamp"), stamp.to_json()),
            ]),
            Self::Revision(rev) => BTreeMap::from([
                (Box::from("kind"), Json::String("text".into())),
                (Box::from("revision"), rev.to_json()),
            ]),
        };
        Json::Object(Object::new(members))
    }
}

// A record as its creation left it: alive at its row's seq, with the version of every slot it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footprint {
    row_seq: Seq,
    slots: Vec<SlotVersion>,
}

impl Footprint {
    // Its slots are the type's own, one at least, each once and in E-7's order.
    pub fn parse(type_decl: &TypeDecl, row_seq: &Json, slots: &Json) -> Option<Self> {
        let row_seq = Seq::parse(row_seq).filter(|row_seq| *row_seq > Seq::ZERO)?;

        let mut versions: Vec<SlotVersion> = Vec::new();
        for slot in slots.as_array()? {
            let members = ObjectMembers::new(slot, &["slot", "version"]).ok()?;
            let version = SlotVersion::parse(members.get("slot")?, members.get("version")?)?;

            let follows = versions.last().is_none_or(|last| last.slot() < version.slot());
            if !follows || !version.slot().is_declared(type_decl) {
                return None;
            }
            versions.push(version);
        }

        (!versions.is_empty()).then_some(Self {
            row_seq,
            slots: versions,
        })
    }

    // Whether the record stored at `row_seq` is still the one created: alive, with no write since.
    pub fn is_current(&self, record: &Record, row_seq: Seq) -> bool {
        let alive = record.lattices().life().is_some_and(Life::is_alive);
        alive && row_seq == self.row_seq && SlotVersion::held(record) == self.slots
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarations::registry::Registry;
    use crate::row::Row;

    fn probe() -> Registry {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn json(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn a_changed_record_names_the_slots_it_holds_otherwise_than_before_and_every_slot_when_new() {
        let registry = probe();
        let mark = |done: &str, memo: u64| {
            let row = format!(
                r#"{{"t": "mark", "id": "oak", "f": {{"done": [true, "{done}"]}},
                    "x": {{"memo": {{"text": "Big memo", "rev": {memo}, "merged": false}}}}, "seq": 5, "rc": 1000, "ru": 1000}}"#
            );
            Row::decode(&registry, &json(&row)).unwrap()
        };
        let before = mark("1000:0:r_aaaaaaaaaaaa", 1);
        let ticked = mark("2000:0:r_aaaaaaaaaaaa", 1);
        let rewritten = mark("1000:0:r_aaaaaaaaaaaa", 5);

        let slots = [
            SlotVersion::changed(None, before.record()),
            SlotVersion::changed(Some(before.record()), before.record()),
            SlotVersion::changed(Some(before.record()), ticked.record()),
            SlotVersion::changed(Some(before.record()), rewritten.record()),
        ];

        let done = |stamp: &str| SlotVersion::Field("done".into(), Stamp::parse(stamp).unwrap());
        let memo = |rev: u64| SlotVersion::Text("memo".into(), Seq::new(rev).unwrap());
        assert_eq!(
            slots,
            [
                vec![done("1000:0:r_aaaaaaaaaaaa"), memo(1)],
                Vec::new(),
                vec![done("2000:0:r_aaaaaaaaaaaa")],
                vec![memo(5)],
            ]
        );
    }

    #[test]
    fn a_slot_changes_by_its_value_where_two_writes_join_at_one_stamp_or_one_rev() {
        let registry = probe();
        let mark = |done: &str, memo: &str| {
            let row = format!(
                r#"{{"t": "mark", "id": "oak", "f": {{"done": [{done}, "1000:0:srv"]}},
                    "x": {{"memo": {{"text": "{memo}", "rev": 1, "merged": false}}}}, "seq": 5, "rc": 1000, "ru": 1000}}"#
            );
            Row::decode(&registry, &json(&row)).unwrap()
        };
        let tag = |life: &str| {
            let row = format!(
                r#"{{"t": "tag", "id": "oak", "life": ["{life}", "1000:0:srv"], "born": "1000:0:srv", "seq": 5, "rc": 1000, "ru": 1000}}"#
            );
            Row::decode(&registry, &json(&row)).unwrap()
        };
        let unticked = mark("false", "Big memo");
        let alive = tag("alive");

        let changed = [
            SlotVersion::changed(Some(unticked.record()), mark("true", "Big memo").record()),
            SlotVersion::changed(
                Some(unticked.record()),
                mark("false", "Small memo").record(),
            ),
            SlotVersion::changed(Some(alive.record()), tag("dead").record()),
        ];

        assert_eq!(
            changed.map(|versions| versions.iter().map(SlotVersion::slot).collect::<Vec<Slot>>()),
            [
                vec![Slot::Field("done".into())],
                vec![Slot::Text("memo".into())],
                vec![Slot::Life],
            ]
        );
    }

    #[test]
    fn a_footprint_is_current_until_the_record_dies_moves_on_or_holds_one_slot_more() {
        let registry = probe();
        let card = registry.type_decl("card").unwrap();
        let footprint = json(
            r#"[{"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:r_a"}},
                {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000:0:r_a"}},
                {"slot": {"kind": "field", "name": "title"}, "version": {"kind": "stamp", "stamp": "1000:0:r_a"}}]"#,
        );
        let footprint = Footprint::parse(card, &json("4"), &footprint).unwrap();
        let created = |life: &str, fields: &str, seq: u64| {
            let row = format!(
                r#"{{"t": "card", "id": "card0001", "life": ["{life}", "1000:0:r_a"], "born": "1000:0:r_a",
                    "f": {{{fields}}}, "seq": {seq}, "rc": 1000, "ru": 1000}}"#
            );
            let row = Row::decode(&registry, &json(&row)).unwrap();
            footprint.is_current(row.record(), row.seq())
        };

        let title = r#""title": ["Big task", "1000:0:r_a"]"#;
        let renamed = r#""title": ["Small task", "2000:0:r_a"]"#;
        let filled = r#""title": ["Big task", "1000:0:r_a"], "body": ["Big body", "1000:0:r_a"]"#;
        let dropped = r#""title": ["Big task", "1000:0:r_a"], "shine": ["gold", "1000:0:r_a"]"#;
        assert_eq!(
            [
                created("alive", title, 4),
                created("dead", title, 4),
                created("alive", title, 5),
                created("alive", renamed, 4),
                created("alive", filled, 4),
                created("alive", dropped, 4),
            ],
            [true, false, false, false, false, false]
        );
    }

    #[test]
    fn a_footprint_lists_slots_its_type_holds_each_once_in_order_at_a_version_of_their_kind() {
        let registry = probe();
        let at = |slot: &str, version: &str| {
            format!(r#"{{"slot": {{"kind": {slot}}}, "version": {{"kind": {version}}}}}"#)
        };
        let stamp = r#""stamp", "stamp": "1000:0:srv""#;
        let rev = r#""text", "revision": 1"#;
        let born = at(r#""born""#, stamp);
        let life = at(r#""life""#, stamp);
        let done = at(r#""field", "name": "done""#, stamp);
        let memo = at(r#""text", "name": "memo""#, rev);
        let title = at(r#""field", "name": "title""#, stamp);

        let footprints = [
            (
                "a mark's slots",
                "mark",
                "1",
                vec![done.clone(), memo.clone()],
            ),
            (
                "a card's slots",
                "card",
                "1",
                vec![born.clone(), life.clone(), title],
            ),
            ("row seq 0", "mark", "0", vec![done.clone()]),
            ("no slot", "mark", "1", vec![]),
            ("out of order", "mark", "1", vec![memo, done.clone()]),
            (
                "one slot twice",
                "mark",
                "1",
                vec![done.clone(), done.clone()],
            ),
            ("a birth its type has none of", "mark", "1", vec![born]),
            ("a life its type has none of", "mark", "1", vec![life]),
            ("another type's field", "card", "1", vec![done]),
            (
                "a birth by a name",
                "card",
                "1",
                vec![at(r#""born", "name": "born""#, stamp)],
            ),
            (
                "a life by a name",
                "card",
                "1",
                vec![at(r#""life", "name": "life""#, stamp)],
            ),
            (
                "a field as a text",
                "mark",
                "1",
                vec![at(r#""text", "name": "done""#, rev)],
            ),
            (
                "a text as a field",
                "mark",
                "1",
                vec![at(r#""field", "name": "memo""#, stamp)],
            ),
            (
                "a field at a rev",
                "mark",
                "1",
                vec![at(r#""field", "name": "done""#, rev)],
            ),
            (
                "a stamp of no kind",
                "mark",
                "1",
                vec![at(
                    r#""field", "name": "done""#,
                    r#""at", "stamp": "1000:0:srv""#,
                )],
            ),
            (
                "the unset stamp",
                "mark",
                "1",
                vec![at(
                    r#""field", "name": "done""#,
                    r#""stamp", "stamp": "0:0:""#,
                )],
            ),
            (
                "a stamp with a rev beside it",
                "mark",
                "1",
                vec![at(
                    r#""field", "name": "done""#,
                    r#""stamp", "stamp": "1000:0:srv", "revision": 1"#,
                )],
            ),
            (
                "a rev of no kind",
                "mark",
                "1",
                vec![at(r#""text", "name": "memo""#, r#""at", "revision": 1"#)],
            ),
            (
                "rev 0",
                "mark",
                "1",
                vec![at(r#""text", "name": "memo""#, r#""text", "revision": 0"#)],
            ),
        ];

        let read = footprints.iter().filter(|(_, type_name, row_seq, slots)| {
            let type_decl = registry.type_decl(type_name).unwrap();
            let slots = json(&format!("[{}]", slots.join(", ")));
            Footprint::parse(type_decl, &json(row_seq), &slots).is_some()
        });
        let read: Vec<&str> = read.map(|(name, ..)| *name).collect();
        assert_eq!(read, ["a mark's slots", "a card's slots"]);
    }
}
