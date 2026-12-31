use std::collections::BTreeMap;

use sync_core::cursor::{Cursor, CursorMode};
use sync_core::declarations::registry::Registry;
use sync_core::digest::Digest;
use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::errors::BodyError;
use crate::model::confirmed_row::ConfirmedRow;
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, RowSet, Table};
use crate::store::selection::KeySet;

// What a cursor's record keeps of one row set, so that no decision counts or sums it: its digest and its capped counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tally {
    generation: u64,
    digest: Digest,
    counts: BTreeMap<Box<str>, u64>,
}

impl Tally {
    // The tally of a row set that holds no row yet.
    pub fn new(generation: u64) -> Self {
        Self {
            generation,
            digest: Digest::ZERO,
            counts: BTreeMap::new(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn digest(&self) -> Digest {
        self.digest
    }

    pub fn count(&self, type_name: &str) -> u64 {
        self.counts.get(type_name).copied().unwrap_or_default()
    }

    // The tally of a row set no sum can be taken of, a row of it being one its type does not read: what its device states.
    pub fn stating(self, digest: Digest) -> Self {
        Self { digest, ..self }
    }

    // The tally of the same rows with none counted yet, and once one more of them is: how a store is counted again under another registry's caps. The digest is the rows' own, which no registry moves.
    pub fn uncounted(self) -> Self {
        Self {
            counts: BTreeMap::new(),
            ..self
        }
    }

    pub fn counting(mut self, row: &ConfirmedRow) -> Self {
        if let Some(type_name) = row.counted() {
            *self.counts.entry(type_name.into()).or_default() += 1;
        }
        self
    }

    // The tally once a row is written over the one it replaces, or removed: the one place a digest and a count move.
    pub fn confirmed(
        self,
        replaced: Option<&ConfirmedRow>,
        written: Option<&ConfirmedRow>,
    ) -> Self {
        let before = replaced.and_then(ConfirmedRow::hash);
        let after = written.and_then(ConfirmedRow::hash);
        let digest = self.digest.apply(before, after);

        let mut counts = self.counts;
        if let Some(type_name) = replaced.and_then(ConfirmedRow::counted) {
            let count = counts.entry(type_name.into()).or_default();
            *count = count.saturating_sub(1);
        }
        if let Some(type_name) = written.and_then(ConfirmedRow::counted) {
            *counts.entry(type_name.into()).or_default() += 1;
        }
        counts.retain(|_, count| *count > 0);

        Self {
            generation: self.generation,
            digest,
            counts,
        }
    }
}

// A scope's cursor in a replica and what its pulls left to say, with the tally of its row set and of a boot's staging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorRec {
    handle: Handle,
    scope: ScopeRef,
    cursor: Option<Cursor>,
    booted: bool,
    behind: bool,
    mismatch_reset: bool,
    digest_stop: Option<Box<str>>,
    current: Tally,
    staging: Option<Tally>,
    // The row sets no view reads any more, whose rows are still to be deleted: a boot's own rows took the place of one, or a boot that was dropped had staged another.
    leaving: Vec<u64>,
}

// What the check of a scope's digest came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestCheck {
    Matched,
    Mismatched,
    // The checks of the scope stopped, for this version of the app.
    Stopped,
}

impl CursorRec {
    // The law's name for the rows a boot has staged, which a store keeps among the confirmed ones.
    pub const STAGING: &'static str = "Staging";

    const TABLE: Table = Table::CursorRec;
    const LAW: [&str; 6] = [
        "cursor",
        "digest",
        "booted",
        "behind",
        "mismatchReset",
        "digestStop",
    ];
    const BODY: [&str; 10] = [
        "cursor",
        "digest",
        "booted",
        "behind",
        "mismatchReset",
        "digestStop",
        "rowSet",
        "counts",
        "staging",
        "leaving",
    ];

    pub fn key(handle: &Handle, scope: &ScopeRef) -> Key {
        let parts = [KeyPart::text(handle.as_str()), KeyPart::scope(scope)];
        Key::new(Self::TABLE, &parts)
    }

    // A record from the law's form of it and the tallies of its row sets, which that form leaves out.
    pub fn new(
        handle: Handle,
        scope: ScopeRef,
        law: &Json,
        current: Tally,
        staging: Option<Tally>,
    ) -> Result<Self, BodyError> {
        let members = Members::new(Self::TABLE, "cursor", law, &Self::LAW)?;

        Self::read_members(handle, scope, &members, current, staging)
    }

    // The members the law names, which a body and the law's form both hold.
    fn read_members(
        handle: Handle,
        scope: ScopeRef,
        members: &Members<'_>,
        current: Tally,
        staging: Option<Tally>,
    ) -> Result<Self, BodyError> {
        let cursor = match members.nullable("cursor")? {
            Some(cursor) => {
                let cursor = cursor.as_str().and_then(|text| Cursor::decode(text).ok());
                Some(cursor.ok_or_else(|| members.not_a("cursor", "a cursor or null"))?)
            }
            None => None,
        };

        Ok(Self {
            handle,
            scope,
            cursor,
            booted: members.bool("booted")?,
            behind: members.mark("behind")?,
            mismatch_reset: members.mark("mismatchReset")?,
            digest_stop: members.optional_text("digestStop")?.map(Box::from),
            current,
            staging,
            leaving: Vec::new(),
        })
    }

    // The record of a scope no page of which has come yet.
    pub fn unpulled(handle: Handle, scope: ScopeRef) -> Self {
        Self {
            handle,
            scope,
            cursor: None,
            booted: false,
            behind: false,
            mismatch_reset: false,
            digest_stop: None,
            current: Tally::new(0),
            staging: None,
            leaving: Vec::new(),
        }
    }

    pub fn cursor(&self) -> Option<&Cursor> {
        self.cursor.as_ref()
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn current(&self) -> &Tally {
        &self.current
    }

    pub fn staging(&self) -> Option<&Tally> {
        self.staging.as_ref()
    }

    // The row set a view reads the scope's confirmed rows from.
    pub fn row_set(&self) -> RowSet {
        RowSet::new(
            self.handle.clone(),
            self.scope.clone(),
            self.current.generation,
        )
    }

    // The row set a boot stages the scope's rows in, until its swap.
    pub fn staging_set(&self) -> Option<RowSet> {
        let staging = self.staging.as_ref()?;
        Some(RowSet::new(
            self.handle.clone(),
            self.scope.clone(),
            staging.generation,
        ))
    }

    // The next row set whose rows are to be deleted.
    pub fn leaving_set(&self) -> Option<RowSet> {
        let generation = self.leaving.first()?;
        Some(RowSet::new(
            self.handle.clone(),
            self.scope.clone(),
            *generation,
        ))
    }

    // Whether a row under this key is of a set no view reads any more.
    pub fn leaves(&self, row: &Key) -> bool {
        let mut leaving = self
            .leaving
            .iter()
            .map(|generation| RowSet::new(self.handle.clone(), self.scope.clone(), *generation));
        leaving.any(|set| KeySet::row_set(&set).holds(row))
    }

    // The record once the last row of the set it lets go of first is deleted.
    pub fn swept(mut self) -> Self {
        self.leaving.drain(..1.min(self.leaving.len()));
        self
    }

    // The record with a staging that holds no row yet, for a boot that begins beside the rows a view reads. What a boot before it had staged goes.
    pub fn staged_afresh(self) -> Self {
        let dropped = self.staging.as_ref().map(Tally::generation);
        let generations = self.leaving.iter().copied().chain(dropped);
        let last = generations.fold(self.current.generation, u64::max);
        let leaving = self.leaving.iter().copied().chain(dropped).collect();
        Self {
            staging: Some(Tally::new(last + 1)),
            leaving,
            ..self
        }
    }

    // The record once a row of one of its two row sets is written over the one it replaces, or removed. A chunk of a page wrote it, so the rows may be past the cursor until the page's last one says.
    pub fn received(
        self,
        staged: bool,
        replaced: Option<&ConfirmedRow>,
        written: Option<&ConfirmedRow>,
    ) -> Self {
        match (staged, self.staging) {
            (true, Some(staging)) => Self {
                staging: Some(staging.confirmed(replaced, written)),
                ..self
            },
            (true | false, staging) => Self {
                current: self.current.confirmed(replaced, written),
                staging,
                ..self
            },
        }
    }

    pub fn left_behind(self) -> Self {
        Self {
            behind: true,
            ..self
        }
    }

    // The record at a page's end: its cursor moves, and a boot whose scan the page ends puts what it staged in place of the rows a view read.
    pub fn moved(self, cursor: Cursor, more: bool) -> Self {
        let booting = self.cursor.as_ref().is_none_or(|from| match from.mode() {
            CursorMode::Boot { .. } => true,
            CursorMode::Live => false,
        });
        let ends_boot = booting && matches!(cursor.mode(), CursorMode::Live);
        let booted = self.booted || ends_boot;
        let moved = Self {
            cursor: Some(cursor),
            behind: more,
            booted,
            ..self
        };
        if !ends_boot {
            return moved;
        }

        match moved.staging {
            Some(staging) => {
                let mut leaving = moved.leaving;
                leaving.push(moved.current.generation);
                Self {
                    current: staging,
                    staging: None,
                    leaving,
                    ..moved
                }
            }
            None => moved,
        }
    }

    // The seq the rows stand at whole, after which the server's next change of the scope may be applied as it comes: none while a pull or a boot has brought a part.
    pub fn stands_whole(&self) -> Option<u64> {
        let cursor = self.cursor.as_ref().filter(|_| !self.behind)?;
        let is_live = matches!(cursor.mode(), CursorMode::Live) && cursor.key().is_none();
        is_live.then(|| cursor.seq().get())
    }

    // Whether the rows stand where the server's digest of the scope at a seq is of the same ones: at its head, with no boot under way.
    pub fn stands_at(&self, seq: u64) -> bool {
        let live = self.cursor.as_ref().is_some_and(|cursor| {
            matches!(cursor.mode(), CursorMode::Live)
                && cursor.key().is_none()
                && cursor.seq().get() == seq
        });
        live && self.staging.is_none()
    }

    // The record once its digest is held against the server's. The first mismatch reads the scope anew from its start; one that follows with no match between them stops the checks for this version of the app.
    pub fn checked(self, digest: Digest, app_version: &str) -> (Self, DigestCheck) {
        if self.digest_stop.as_deref() == Some(app_version) {
            return (self, DigestCheck::Stopped);
        }

        let checked = Self {
            digest_stop: None,
            mismatch_reset: false,
            ..self
        };
        if checked.current.digest == digest {
            return (checked, DigestCheck::Matched);
        }
        let mismatched = match self.mismatch_reset {
            true => Self {
                digest_stop: Some(app_version.into()),
                ..checked
            },
            false => Self {
                cursor: None,
                mismatch_reset: true,
                ..checked
            },
        };
        (mismatched, DigestCheck::Mismatched)
    }

    // The seq up to which its replica received the scope whole: its cursor's, one less while the cursor stands within that seq; none while a boot runs or before the first pull.
    pub fn clean_seq(&self) -> Option<u64> {
        let cursor = self.cursor.as_ref()?;
        match cursor.mode() {
            CursorMode::Live => {
                let within = u64::from(cursor.key().is_some());
                cursor.seq().get().checked_sub(within)
            }
            CursorMode::Boot { .. } => None,
        }
    }

    pub fn booted(&self) -> bool {
        self.booted
    }

    // The seq through which its confirmed rows are the server's in an epoch, which a product may stand on: a live cursor's of that epoch, at the end of its seq. None while the scope is behind its server, after a sum that did not match until the next that does, or while a boot is staged.
    pub fn checkpoint(&self, epoch: Option<&str>) -> Option<u64> {
        let cursor = self.cursor.as_ref()?;
        let is_live = matches!(cursor.mode(), CursorMode::Live) && cursor.key().is_none();
        let is_doubted = self.behind || self.mismatch_reset || self.digest_stop.is_some();
        let stands =
            is_live && Some(cursor.epoch()) == epoch && !is_doubted && self.staging.is_none();

        stands.then(|| cursor.seq().get())
    }

    // The record once the server knows none of its places, as after a restore of it: the scope is read anew from its start, and what a boot had staged goes.
    pub fn rewound(self) -> Self {
        let dropped = self.staging.as_ref().map(Tally::generation);
        let leaving = self.leaving.iter().copied().chain(dropped).collect();
        Self {
            cursor: None,
            staging: None,
            leaving,
            ..self
        }
    }

    // The record with none of its rows counted yet, and once one more is, in the tally of the row set the row is of; a row of neither set leaves it as it was.
    pub fn uncounted(self) -> Self {
        Self {
            current: self.current.uncounted(),
            staging: self.staging.map(Tally::uncounted),
            ..self
        }
    }

    pub fn counting(self, row: &ConfirmedRow) -> Self {
        if self.row_set() == *row.row_set() {
            let current = self.current.counting(row);
            return Self { current, ..self };
        }
        if self.staging_set().as_ref() == Some(row.row_set()) {
            let staging = self.staging.map(|staging| staging.counting(row));
            return Self { staging, ..self };
        }
        self
    }

    // The law's name for the table a row under this key is kept in: `Staging` in the row set a boot stages, `ConfirmedRow` in any other.
    pub fn rows_table(&self, row: &Key) -> &'static str {
        let staged = self.staging_set().is_some_and(|staging| KeySet::row_set(&staging).holds(row));
        if staged {
            return Self::STAGING;
        }

        Table::ConfirmedRow.name()
    }

    // The members the law names, which a body and the law's form both hold.
    fn law(&self) -> ObjectBuilder {
        let cursor = self.cursor.as_ref().map(|cursor| Json::String(cursor.encode().into()));
        let mut record = ObjectBuilder::new()
            .json("cursor", cursor.unwrap_or(Json::Null))
            .str("digest", &self.current.digest.to_string())
            .bool("booted", self.booted);
        if self.behind {
            record = record.bool("behind", true);
        }
        if self.mismatch_reset {
            record = record.bool("mismatchReset", true);
        }
        if let Some(app_version) = &self.digest_stop {
            record = record.str("digestStop", app_version);
        }

        record
    }

    // The law's form: the cursor's record without what a store keeps beside it.
    pub fn canonical(&self) -> Canonical {
        Canonical::new(&self.law().object())
    }
}

impl Entity for CursorRec {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.scope)]
    }

    fn decode(bodies: &Bodies<'_>, _: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        let json = body.json()?;
        let members = Members::new(Self::TABLE, "cursor", &json, &Self::BODY)?;
        let tally = |set: &Members<'_>| -> Result<Tally, BodyError> {
            let digest = Digest::parse(set.text("digest")?);
            let counts = match set.get("counts") {
                Some(counts) => {
                    let counts = counts.as_object().map(|counts| counts.members().iter());
                    let counts = counts.ok_or_else(|| set.not_a("counts", "counts by type"))?;
                    let counts = counts.map(|(type_name, count)| {
                        let count = count.as_number().and_then(|count| count.safe_count());
                        Some((type_name.clone(), count?))
                    });
                    let counts: Option<BTreeMap<Box<str>, u64>> = counts.collect();
                    counts.ok_or_else(|| set.not_a("counts", "counts by type"))?
                }
                None => BTreeMap::new(),
            };
            Ok(Tally {
                generation: set.count("rowSet")?,
                digest: digest.map_err(|_| set.not_a("digest", "a scope digest"))?,
                counts,
            })
        };

        let current = tally(&members)?;
        let staging = match members.get("staging") {
            Some(staging) => {
                let names = ["rowSet", "digest", "counts"];
                Some(tally(&Members::new(
                    Self::TABLE,
                    "staging",
                    staging,
                    &names,
                )?)?)
            }
            None => None,
        };

        let leaving = match members.get("leaving") {
            Some(leaving) => {
                let sets = leaving.as_array().map(<[Json]>::iter);
                let sets = sets.map(|sets| sets.map(|set| set.as_number()?.safe_count()));
                let sets = sets.and_then(|sets| sets.collect::<Option<Vec<u64>>>());
                sets.ok_or_else(|| members.not_a("leaving", "row sets"))?
            }
            None => Vec::new(),
        };

        let handle = body.key().handle()?;
        let scope = body.key().scope(1)?;
        Ok(Self {
            leaving,
            ..Self::read_members(handle, scope, &members, current, staging)?
        })
    }
}

impl Stored for CursorRec {
    fn stored(&self) -> Vec<StoredRecord> {
        let counts = |tally: &Tally| {
            let counts =
                tally.counts.iter().fold(ObjectBuilder::new(), |counts, (type_name, count)| {
                    counts.count(type_name, *count)
                });
            counts.object()
        };

        let mut record = self
            .law()
            .count("rowSet", self.current.generation)
            .json("counts", counts(&self.current));
        if let Some(staging) = &self.staging {
            let staging = ObjectBuilder::new()
                .count("rowSet", staging.generation)
                .str("digest", &staging.digest.to_string())
                .json("counts", counts(staging));
            record = record.json("staging", staging.object());
        }
        if !self.leaving.is_empty() {
            let leaving =
                self.leaving.iter().map(|generation| Json::Number(Number::count(*generation)));
            record = record.json("leaving", Json::Array(leaving.collect()));
        }

        let body = Body::new(
            Self::key(&self.handle, &self.scope),
            Canonical::new(&record.object()),
        );
        vec![StoredRecord::new(body, Vec::new())]
    }
}
