use std::sync::Arc;

use crate::clock::EpochMs;
use crate::declarations::fields::FieldDecl;
use crate::declarations::registry::Registry;
use crate::declarations::types::TypeDecl;
use crate::digest::RowHash;
use crate::errors::{RecordError, RecordFault};
use crate::id::{RecordId, RecordKey};
use crate::jcs::{Canonical, ObjectWriter};
use crate::json::{CanonicalWalk, Json, ObjectBuilder};
use crate::record::{Lattices, ObjectMembers, Part, Record};
use crate::seq::{Seq, Serial};

// What a page carries for a row: an alive row whole, counted in the scope digest, a dead one thin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageForm {
    Full(Canonical),
    Thin(Canonical),
}

impl PageForm {
    pub fn canonical(&self) -> &Canonical {
        match self {
            Self::Full(canonical) | Self::Thin(canonical) => canonical,
        }
    }

    pub fn hash(&self) -> Option<RowHash> {
        match self {
            Self::Full(canonical) => Some(RowHash::new(canonical)),
            Self::Thin(_) => None,
        }
    }
}

// A record in its place, which every copy of the row shares: id, the seq that last wrote it, when created and updated.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    id: RecordId,
    record: Arc<Record>,
    seq: Seq,
    rc: EpochMs,
    ru: EpochMs,
}

impl Row {
    // Room for the full form of a row of a few fields, which writing it then seldom outgrows.
    const FULL_FORM_CAPACITY: usize = 256;

    pub fn new(id: RecordId, record: Record, seq: Seq, rc: EpochMs, ru: EpochMs) -> Self {
        Self {
            id,
            record: Arc::new(record),
            seq,
            rc,
            ru,
        }
    }

    pub fn decode(registry: &Registry, row: &Json) -> Result<Self, RecordError> {
        let members = ObjectMembers::new(row, &Record::MEMBERS)?;

        let type_name = members.required("t")?;
        let Some(type_name) = type_name.as_str() else {
            let fault = RecordFault::NotATypeName(type_name.kind());
            return Err(RecordError::new("t", fault));
        };
        let Some(type_decl) = registry.type_decl(type_name) else {
            let fault = RecordFault::UndeclaredType(type_name.into());
            return Err(RecordError::new("t", fault));
        };

        let id = members.required("id")?;
        let id =
            RecordId::new(id).map_err(|error| RecordError::new("id", RecordFault::Id(error)))?;

        let seq = members.required("seq")?;
        let Some(seq) = Seq::parse(seq) else {
            return Err(RecordError::new("seq", RecordFault::NotASeq(seq.kind())));
        };

        let rc = members.required("rc")?;
        let Some(rc) = EpochMs::parse(rc) else {
            return Err(RecordError::new("rc", RecordFault::NotEpochMs(rc.kind())));
        };

        let ru = members.required("ru")?;
        let Some(ru) = EpochMs::parse(ru) else {
            return Err(RecordError::new("ru", RecordFault::NotEpochMs(ru.kind())));
        };

        let record = Record::decode(type_decl, row)?;
        Ok(Self::new(id, record, seq, rc, ru))
    }

    // A row as a page carries it. A dead one comes thin, without its times, which nobody asks of it: they are read as nought.
    pub fn decode_paged(registry: &Registry, row: &Json) -> Result<Self, RecordError> {
        let life = row.get("life").and_then(Json::as_array).and_then(<[Json]>::first);
        let dead = life.is_some_and(|state| state.as_str() == Some("dead"));
        let Some(thin) = row.as_object().filter(|_| dead && row.get("rc").is_none()) else {
            return Self::decode(registry, row);
        };

        let whole = ObjectBuilder::new().count("rc", 0).count("ru", 0);
        let members = thin.members().iter();
        let whole = members.fold(whole, |whole, (name, value)| {
            whole.json(name, value.clone())
        });
        Self::decode(registry, &whole.object())
    }

    // The row of a type that a canonical text holds, read straight into its record. None of any other text, which `decode_paged` reads or refuses: here a row is as `full_form` or `page_form` writes it, and every field is one its type declares.
    pub fn read(type_decl: &Arc<TypeDecl>, text: &[u8]) -> Option<Self> {
        let mut row = CanonicalWalk::new(text)?;
        let mut record = Record::new(Lattices::new(type_decl));

        row.sign(b'{')?;
        record.read_born(&mut row)?;
        record.read_part(Part::Registers, &mut row)?;
        row.member("id")?;
        let id = RecordId::read(&mut row)?;
        record.read_life(&mut row)?;

        // Only a dead row comes without its times.
        let is_timed = row.member("rc").is_some();
        let mut times = [EpochMs::ZERO; 2];
        if is_timed {
            let rc = EpochMs::new(row.count()?)?;
            row.member("ru")?;
            times = [rc, EpochMs::new(row.count()?)?];
        } else if record.is_alive() {
            return None;
        }

        row.member("seq")?;
        let seq = Seq::new(row.count()?)?;
        row.member("t")?;
        if row.plain_text()? != type_decl.name() {
            return None;
        }
        record.read_part(Part::Serials, &mut row)?;
        record.read_part(Part::Texts, &mut row)?;
        row.sign(b'}')?;
        row.end()?;

        let [rc, ru] = times;
        Some(Self::new(id, record, seq, rc, ru))
    }

    // A serial of one of its record's own serial fields, in place of the one it held.
    pub fn with_serial(self, field: &FieldDecl, serial: Serial) -> Result<Self, RecordError> {
        let record = Arc::unwrap_or_clone(self.record).with_serial(field, serial)?;
        Ok(Self {
            record: Arc::new(record),
            ..self
        })
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        self.record.type_decl()
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    // The key it is held under among its scope's rows.
    pub fn key(&self) -> RecordKey {
        RecordKey::new(self.type_decl().id(), self.id.clone())
    }

    pub fn record(&self) -> &Record {
        &self.record
    }

    // The same record for whoever goes on holding it, so that nothing of it is copied.
    pub fn shared_record(&self) -> &Arc<Record> {
        &self.record
    }

    pub fn seq(&self) -> Seq {
        self.seq
    }

    pub fn rc(&self) -> EpochMs {
        self.rc
    }

    pub fn ru(&self) -> EpochMs {
        self.ru
    }

    // `{born?, f?, id, life?, rc, ru, seq, t, v?, x?}`: the whole row, as an alive row's page carries it.
    pub fn full_form(&self) -> Canonical {
        let mut row = ObjectWriter::with_capacity(Self::FULL_FORM_CAPACITY);
        self.record.write_born(&mut row);
        self.record.write_part(Part::Registers, &mut row);
        row.canonical("id", self.id.canonical());
        self.record.write_life(&mut row);
        row.count("rc", self.rc.get());
        row.count("ru", self.ru.get());
        row.count("seq", self.seq.get());
        row.str("t", self.type_decl().name());
        self.record.write_part(Part::Serials, &mut row);
        self.record.write_part(Part::Texts, &mut row);

        row.finish()
    }

    // A dead row pages thin, `{born?, id, life, seq, t}`, and counts in no digest.
    pub fn page_form(&self) -> PageForm {
        if self.record.is_alive() {
            return PageForm::Full(self.full_form());
        }

        let mut row = ObjectWriter::new();
        self.record.write_born(&mut row);
        row.canonical("id", self.id.canonical());
        self.record.write_life(&mut row);
        row.count("seq", self.seq.get());
        row.str("t", self.type_decl().name());

        PageForm::Thin(row.finish())
    }

    // The full form a dead row of a revivable type keeps beside its thin page form, to revive from.
    pub fn body(&self) -> Option<Canonical> {
        if self.record.is_alive() || !self.type_decl().revivable() {
            return None;
        }

        Some(self.full_form())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::JSON_MAX_DEPTH;

    fn card_registry() -> Registry {
        let document = Json::parse(
            br#"{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {"p": {}}, "commands": [],
                "types": [
                    {"type": "card", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": true, "deadRows": "keep", "origins": ["replica"],
                     "fields": {
                        "title": {"kind": "lww", "writer": "client"},
                        "stage": {"kind": "ranked", "writer": "client", "rank": {"draft": 0, "done": 1}},
                        "notes": {"kind": "text", "writer": "client", "unit": "bytes", "max": 100}
                     }},
                    {"type": "task", "scope": "product:p", "identity": "minted", "idSpace": "global",
                     "idPattern": "^[a-z0-9]{8}$", "mint": {"prefix": "", "alphabet": "abcdefgh", "length": 8},
                     "life": true, "revivable": false, "deadRows": "spent", "origins": ["replica"],
                     "fields": {"title": {"kind": "lww", "writer": "client"}}},
                    {"type": "pin", "scope": "product:p", "identity": "keyed", "idPattern": "^p[0-9]$",
                     "life": false, "origins": ["replica"], "fields": {"done": {"kind": "lww", "writer": "client"}}}
                ]
            }"#,
        )
        .unwrap();

        Registry::load(&document).unwrap()
    }

    #[test]
    fn an_alive_row_pages_whole_as_read_and_so_does_a_row_of_a_type_without_life() {
        let registry = card_registry();
        let card = concat!(
            r#"{"born":"5:0:r_aaaaaaaaaaaa","#,
            r#""f":{"shine":["gold","4:0:r_aaaaaaaaaaaa"],"stage":["draft","5:0:r_aaaaaaaaaaaa"],"title":["Big task","5:0:r_aaaaaaaaaaaa"]},"#,
            r#""id":"abcdefgh","life":["alive","5:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":2000,"seq":7,"t":"card","#,
            r#""x":{"notes":{"merged":false,"rev":3,"text":"First draft"}}}"#,
        );
        let pin = r#"{"f":{"done":[true,"5:0:r_aaaaaaaaaaaa"]},"id":"p1","rc":1000,"ru":2000,"seq":8,"t":"pin"}"#;
        let forms = [card, pin].map(|wire| Canonical::parse(wire.as_bytes()).unwrap());

        let rows = forms.clone().map(|wire| {
            Row::decode(&registry, &Json::parse(wire.as_str().as_bytes()).unwrap()).unwrap()
        });

        let page_forms = rows.clone().map(|row| row.page_form());
        let hashes = page_forms.clone().map(|form| form.hash());
        let bodies = rows.map(|row| row.body());
        assert_eq!(page_forms, forms.clone().map(PageForm::Full));
        assert_eq!(hashes, forms.map(|wire| Some(RowHash::new(&wire))));
        assert_eq!(bodies, [None, None]);
    }

    #[test]
    fn a_dead_row_pages_thin_and_a_revivable_one_keeps_its_full_form_as_its_body() {
        let registry = card_registry();
        let card = concat!(
            r#"{"born":"5:0:r_aaaaaaaaaaaa","f":{"title":["Big task","5:0:r_aaaaaaaaaaaa"]},"#,
            r#""id":"abcdefgh","life":["dead","9:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":2000,"seq":8,"t":"card"}"#,
        );
        let thin_card = concat!(
            r#"{"born":"5:0:r_aaaaaaaaaaaa","id":"abcdefgh","#,
            r#""life":["dead","9:0:r_aaaaaaaaaaaa"],"seq":8,"t":"card"}"#,
        );
        let task = r#"{"id":"abcdefgh","life":["dead","9:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":2000,"seq":9,"t":"task"}"#;

        let card = Row::decode(&registry, &Json::parse(card.as_bytes()).unwrap()).unwrap();
        let task = Row::decode(&registry, &Json::parse(task.as_bytes()).unwrap()).unwrap();

        let page_form = card.page_form();
        assert_eq!(page_form.canonical().as_str(), thin_card);
        assert_eq!(page_form.hash(), None);
        assert_eq!(card.body(), Some(card.full_form()));
        assert_eq!(task.body(), None);
    }

    // Texts as a store and a page hold them: every member there is, a dead row whole and thin, one of a type without life, and values that nest and that need escapes.
    fn written_rows() -> [&'static str; 5] {
        [
            concat!(
                r#"{"born":"5:0:r_aaaaaaaaaaaa","f":{"stage":["done","5:0:r_aaaaaaaaaaaa"],"#,
                r#""title":["Big \"task\"\n\u0001 😀","12:3:srv"]},"id":"abcdefgh","life":["alive","5:0:r_aaaaaaaaaaaa"],"#,
                r#""rc":1000,"ru":2000,"seq":7,"t":"card","x":{"notes":{"merged":true,"rev":3,"text":"First\tdraft"}}}"#,
            ),
            concat!(
                r#"{"born":"5:0:r_aaaaaaaaaaaa","f":{"title":[{"a":[1.5,null,-7,"b"],"c":{}},"5:0:r_aaaaaaaaaaaa"]},"#,
                r#""id":"abcdefgh","life":["dead","9:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":2000,"seq":8,"t":"card"}"#,
            ),
            concat!(
                r#"{"born":"5:0:r_aaaaaaaaaaaa","id":"abcdefgh","#,
                r#""life":["dead","9:0:r_aaaaaaaaaaaa"],"seq":8,"t":"card"}"#,
            ),
            r#"{"f":{"done":[true,"0:0:"]},"id":["p1",["p2"]],"rc":0,"ru":9007199254740991,"seq":0,"t":"pin"}"#,
            r#"{"id":"quote \" here","rc":1,"ru":1,"seq":1,"t":"pin"}"#,
        ]
    }

    #[test]
    fn a_row_is_read_from_its_text_as_from_its_tree() {
        let registry = card_registry();

        for written in written_rows() {
            let tree = Json::parse(written.as_bytes()).unwrap();
            let type_name = tree.get("t").and_then(Json::as_str).unwrap();
            let read = Row::read(registry.type_decl(type_name).unwrap(), written.as_bytes());
            assert_eq!(read, Some(Row::decode_paged(&registry, &tree).unwrap()));
        }
    }

    // Whatever became of a text on a disk: it is read as its tree is, or left to the tree, which reads or refuses it.
    #[test]
    fn a_text_with_a_byte_changed_is_never_read_as_its_tree_is_not() {
        let registry = card_registry();
        let replacements = b"{}[],:\"\\09-. eant\n\x7f\xff";

        for written in written_rows() {
            let tree = Json::parse(written.as_bytes()).unwrap();
            let type_name = tree.get("t").and_then(Json::as_str).unwrap();
            let type_decl = registry.type_decl(type_name).unwrap();

            let bytes = written.as_bytes();
            let mut changed: Vec<Vec<u8>> = Vec::new();
            for at in 0..bytes.len() {
                let (before, after) = bytes.split_at(at);
                changed.push(before.to_vec());
                changed.push([before, &after[1..]].concat());
                changed.push([before, &after[..1], after].concat());
                changed
                    .extend(replacements.iter().map(|new| [before, &[*new], &after[1..]].concat()));
            }
            changed.push([bytes, b" "].concat());
            changed.push([bytes, bytes].concat());

            for text in changed {
                let Some(read) = Row::read(type_decl, &text) else {
                    continue;
                };
                let tree = Json::parse(&text).unwrap();
                assert_eq!(read, Row::decode_paged(&registry, &tree).unwrap());
            }
        }
    }

    #[test]
    fn a_text_is_read_only_where_its_members_are_its_types_own_and_no_value_nests_too_deep() {
        let registry = card_registry();
        let pin = registry.type_decl("pin").unwrap();
        let row = |f: &str| {
            format!(r#"{{"f":{{{f}}},"id":"p1","rc":1,"ru":1,"seq":1,"t":"pin"}}"#).into_bytes()
        };
        let nested = |depth: usize| {
            let value = "[".repeat(depth) + &"]".repeat(depth);
            row(&format!(r#""done":[{value},"5:0:srv"]"#))
        };
        // The row, its part and the register are three.
        let deepest = JSON_MAX_DEPTH - 3;
        assert!(Row::read(pin, &nested(deepest)).is_some());

        let left_to_the_tree = [
            nested(deepest + 1),
            row(""),
            row(r#""shine":["gold","4:0:srv"]"#),
            row(r#""done":[true,"4:0:srv"],"done":[true,"4:0:srv"]"#),
            row(r#""done":[true,"4:0:srv"],"shine":["gold","4:0:srv"]"#),
            row(r#""done": [true,"4:0:srv"]"#),
            br#"{"id":"p1","seq":1,"t":"pin"}"#.to_vec(),
        ];
        let read = left_to_the_tree.map(|text| Row::read(pin, &text));
        assert_eq!(read, [None, None, None, None, None, None, None]);
    }

    #[test]
    fn a_row_refuses_a_place_it_cannot_stand_in() {
        let registry = card_registry();
        let rows = [
            r#"{"id":"abcdefgh","seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"widget","id":"abcdefgh","seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"card","id":7,"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"card","id":"abcdefgh","seq":-1,"rc":1,"ru":1}"#,
            r#"{"t":"card","id":"abcdefgh","seq":1,"rc":1.5,"ru":1}"#,
            r#"{"t":"card","id":"abcdefgh","seq":1,"rc":1,"ru":-1}"#,
        ];

        let refusals: Vec<String> = rows
            .iter()
            .map(|row| Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()))
            .map(|decoded| decoded.unwrap_err().to_string())
            .collect();

        assert_eq!(
            refusals,
            [
                "missing member t",
                r#"t: "widget" is no type the registry declares"#,
                "id: a number is neither a string nor a nonempty array of ids",
                "seq: a number is not a seq from 0 to 2^53 - 1",
                "rc: a number is not an epoch ms from 0 to 2^53 - 1",
                "ru: a number is not an epoch ms from 0 to 2^53 - 1",
            ]
        );
    }
}
