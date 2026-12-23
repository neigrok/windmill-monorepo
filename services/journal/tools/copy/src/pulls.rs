use std::collections::BTreeMap;

use sync_core::clock::EpochMs;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::{AccountId, RecordId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::record::Part;
use sync_core::seq::Seq;

use crate::errors::CopyError;

// A record's name in its scope, in the order an import takes them: by its type, then by its id's JCS.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecordName {
    type_name: Box<str>,
    id: Box<str>,
}

impl RecordName {
    pub fn new(type_name: &str, id: &RecordId) -> RecordName {
        RecordName {
            type_name: type_name.into(),
            id: id.canonical().as_str().into(),
        }
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    // A page of the journal, or else the invitations of its first run.
    pub fn is_page(&self) -> bool {
        &*self.type_name == "page"
    }
}

// A row as the C++ server sent it. No type of journal's has a life, so there is no spent id among them.
#[derive(Clone, PartialEq)]
pub struct PulledRow {
    json: Json,
}

impl PulledRow {
    pub fn new(json: Json) -> PulledRow {
        PulledRow { json }
    }

    pub fn json(&self) -> &Json {
        &self.json
    }

    // The value a register holds, or none where it was never set.
    pub fn register(&self, field: &str) -> Option<&Json> {
        let register = self.json.get(Part::Registers.name())?.get(field)?;
        register.as_array()?.first()
    }

    // The day of a page.
    pub fn id(&self) -> &str {
        self.json.get("id").and_then(Json::as_str).unwrap_or("")
    }

    // When it was last written, by the C++ server's clock.
    pub fn last_saved_at(&self) -> u64 {
        self.json.get("ru").and_then(EpochMs::parse).map_or(0, EpochMs::get)
    }

    // A page's words, empty where it was never given any.
    pub fn body(&self) -> &str {
        let body = self.json.get(Part::Texts.name()).and_then(|texts| texts.get("body"));
        body.and_then(|body| body.get("text")?.as_str()).unwrap_or("")
    }

    // The row without one register, and with everything else as it was sent. A part left empty goes, as a row has none.
    pub fn without_register(&self, field: &str) -> PulledRow {
        let mut kept = BTreeMap::new();
        for (part, value) in self.json.as_object().map_or(&[][..], Object::members) {
            let registers = value.as_object().filter(|_| **part == *Part::Registers.name());
            let Some(registers) = registers else {
                kept.insert(part.clone(), value.clone());
                continue;
            };

            let others = registers.members().iter().filter(|(register, _)| **register != *field);
            let others: BTreeMap<Box<str>, Json> = others.cloned().collect();
            if !others.is_empty() {
                kept.insert(part.clone(), Json::Object(Object::new(others)));
            }
        }

        PulledRow::new(Json::Object(Object::new(kept)))
    }
}

// One answer of the C++ server's pull, asked for one scope: a page of its rows, and its head as the page found it.
pub struct PulledPage {
    scope: ScopeKey,
    seq: Seq,
    digest: Digest,
    has_more: bool,
    rows: Vec<(RecordName, PulledRow)>,
}

impl PulledPage {
    // Read by the members a copy needs; the first it cannot read is named, never what it holds.
    pub fn decode(line: &[u8]) -> Result<PulledPage, &'static str> {
        let answer = Json::parse(line).map_err(|_| "JSON")?;
        let account = answer.get("as").and_then(Json::as_str).ok_or("as")?;
        let account = AccountId::new(account).map_err(|_| "as")?;
        let Some([page]) = answer.get("pages").and_then(Json::as_array) else {
            return Err("pages");
        };

        let scope = page.get("scope").and_then(Json::as_str).ok_or("scope")?;
        let scope = ScopeRef::new(scope).map_err(|_| "scope")?;
        let scope = ScopeKey::new(&scope, Some(&account)).map_err(|_| "scope")?;
        let digest = page.get("digest").and_then(Json::as_str).ok_or("digest")?;

        let mut rows = Vec::new();
        for row in page.get("rows").and_then(Json::as_array).ok_or("rows")? {
            let type_name = row.get("t").and_then(Json::as_str).ok_or("a row's t")?;
            let id = row.get("id").ok_or("a row's id")?;
            let id = RecordId::new(id).map_err(|_| "a row's id")?;
            rows.push((RecordName::new(type_name, &id), PulledRow::new(row.clone())));
        }

        Ok(PulledPage {
            scope,
            seq: page.get("seq").and_then(Seq::parse).ok_or("seq")?,
            digest: Digest::parse(digest).map_err(|_| "digest")?,
            has_more: page.get("more").and_then(Json::as_bool).ok_or("more")?,
            rows,
        })
    }
}

// A scope as its pages leave it: the head its last page told, and each row as it came last.
#[derive(Clone)]
pub struct PulledScope {
    seq: Seq,
    digest: Digest,
    has_more: bool,
    rows: BTreeMap<RecordName, PulledRow>,
}

impl PulledScope {
    pub fn seq(&self) -> Seq {
        self.seq
    }

    pub fn digest(&self) -> Digest {
        self.digest
    }

    pub fn rows(&self) -> &BTreeMap<RecordName, PulledRow> {
        &self.rows
    }

    // The digest its rows come to, each hashed as it was sent.
    pub fn summed_digest(&self) -> Digest {
        self.rows.values().fold(Digest::ZERO, |digest, row| {
            digest.add_hash(RowHash::new(&Canonical::new(row.json())))
        })
    }

    pub fn body_bytes(&self) -> u64 {
        self.rows.values().map(|row| row.body().len() as u64).sum()
    }
}

// Every scope the C++ server was pulled for, as `tools/products-copy/old_server/pull.py` writes them: an answer a line.
pub struct PulledScopes {
    scopes: BTreeMap<ScopeKey, PulledScope>,
}

impl PulledScopes {
    pub fn read(text: &[u8]) -> Result<PulledScopes, CopyError> {
        let mut scopes: BTreeMap<ScopeKey, PulledScope> = BTreeMap::new();
        for (line, number) in text.split(|byte| *byte == b'\n').zip(1..) {
            if line.is_empty() {
                continue;
            }

            let page = PulledPage::decode(line).map_err(|member| CopyError::UnreadPulls {
                line: number,
                member,
            })?;
            let earlier_rows = scopes.remove(&page.scope).map(|scope| scope.rows);
            let mut rows = earlier_rows.unwrap_or_default();
            rows.extend(page.rows);

            let scope = PulledScope {
                seq: page.seq,
                digest: page.digest,
                has_more: page.has_more,
                rows,
            };
            scopes.insert(page.scope, scope);
        }

        if let Some((cut, _)) = scopes.iter().find(|(_, scope)| scope.has_more) {
            return Err(CopyError::CutPull { scope: cut.clone() });
        }
        Ok(PulledScopes { scopes })
    }

    pub fn scopes(&self) -> &BTreeMap<ScopeKey, PulledScope> {
        &self.scopes
    }

    // The scopes without one register of one type, each digest worked out again from the rows left.
    pub fn without_register(&self, type_name: &str, field: &str) -> PulledScopes {
        let scopes = self.scopes.iter().map(|(key, scope)| {
            let rows = scope.rows.iter().map(|(name, row)| {
                let row = if name.type_name() == type_name {
                    row.without_register(field)
                } else {
                    row.clone()
                };
                (name.clone(), row)
            });

            let kept = PulledScope {
                rows: rows.collect(),
                ..scope.clone()
            };
            let digest = kept.summed_digest();
            (key.clone(), PulledScope { digest, ..kept })
        });

        PulledScopes {
            scopes: scopes.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One answer about John's journal, of one page.
    fn answer(more: bool, digest: &str, registers: &str, day: &str, seq: u64) -> String {
        format!(
            r#"{{"as":"00000000-0000-4000-8000-00000000000a","pages":[{{"kind":"rows","scope":"self/journal","seq":2,
                "digest":"{digest}","more":{more},"rows":[{{"t":"page","id":"{day}","seq":{seq},"rc":1000,"ru":1000,
                "f":{{{registers}}},
                "x":{{"body":{{"merged":false,"rev":{seq},"text":"Big task"}}}}}}]}}]}}"#
        )
        .replace('\n', "")
    }

    #[test]
    fn a_register_left_behind_is_taken_out_by_its_name_and_nothing_else_of_the_scope() {
        let stamp =
            r#""documentStamp":[{"actor":"johndoephone","counter":1,"ms":1000},"1000:0:srv"]"#;
        let rated = format!(r#"{stamp},"mood":[7,"1000:0:srv"]"#);
        let digest = "4f49e8cdfb601557dbb7e6cb881795c8302d971a2edf4d471dfb68f39e65fb87";
        let text = [
            answer(true, digest, &rated, "2026-01-05", 1),
            answer(false, digest, stamp, "2026-01-06", 2),
        ];

        let pulled = PulledScopes::read(text.join("\n").as_bytes()).unwrap();
        let kept = pulled.without_register("page", "documentStamp");

        let [scope] = pulled.scopes().values().collect::<Vec<_>>()[..] else {
            panic!("one scope was pulled");
        };
        assert_eq!(scope.summed_digest(), scope.digest());

        let [scope] = kept.scopes().values().collect::<Vec<_>>()[..] else {
            panic!("one scope was kept");
        };
        let rows: Vec<String> =
            scope.rows().values().map(|row| Canonical::new(row.json()).as_str().into()).collect();
        assert_eq!(
            rows,
            [
                r#"{"f":{"mood":[7,"1000:0:srv"]},"id":"2026-01-05","rc":1000,"ru":1000,"seq":1,"t":"page","x":{"body":{"merged":false,"rev":1,"text":"Big task"}}}"#,
                r#"{"id":"2026-01-06","rc":1000,"ru":1000,"seq":2,"t":"page","x":{"body":{"merged":false,"rev":2,"text":"Big task"}}}"#,
            ]
        );
        assert_eq!(scope.seq().get(), 2);
        assert_eq!(
            scope.digest().to_string(),
            "f08b6b4686a357ed4ff83506631d9db3e4fb9664cb957a7da68c045375c6321a"
        );
    }
}
