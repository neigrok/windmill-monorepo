use std::collections::BTreeMap;

use sync_core::digest::{Digest, RowHash};
use sync_core::id::{AccountId, RecordId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_core::seq::Seq;

use crate::counts::RecordCounts;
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
}

// A row as the C++ server sent it: an alive one whole, a dead one as its spent id.
#[derive(Clone, Debug, PartialEq)]
pub struct PulledRow {
    json: Json,
}

impl PulledRow {
    pub fn new(json: Json) -> PulledRow {
        PulledRow { json }
    }

    // A row under the name its own members give it; the first of them that cannot be read is named.
    pub fn decode(json: &Json) -> Result<(RecordName, PulledRow), &'static str> {
        let type_name = json.get("t").and_then(Json::as_str).ok_or("a row's t")?;
        let id = json.get("id").ok_or("a row's id")?;
        let id = RecordId::new(id).map_err(|_| "a row's id")?;
        Ok((
            RecordName::new(type_name, &id),
            PulledRow::new(json.clone()),
        ))
    }

    pub fn json(&self) -> &Json {
        &self.json
    }

    pub fn is_alive(&self) -> bool {
        let life = self.json.get("life").and_then(Json::as_array);
        let state = life.and_then(|life| life.first()?.as_str());
        state != Some(LifeState::Dead.name())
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
            rows.push(PulledRow::decode(row)?);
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

// A scope as its pages leave it: the head its last page told, and each row and spent id as it came last.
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

    // The digest its alive rows come to, each hashed as it was sent.
    pub fn summed_digest(&self) -> Digest {
        let alive_rows = self.rows.values().filter(|row| row.is_alive());
        alive_rows.fold(Digest::ZERO, |digest, row| {
            digest.add_hash(RowHash::new(&Canonical::new(row.json())))
        })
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

    pub fn counts(&self) -> RecordCounts {
        let mut counts = RecordCounts::new();
        for (key, scope) in &self.scopes {
            for (name, row) in &scope.rows {
                let alive = u64::from(row.is_alive());
                counts.add(key, name.type_name(), alive, 1 - alive);
            }
        }
        counts
    }
}
