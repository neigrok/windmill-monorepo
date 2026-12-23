use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, RowHash};
use sync_core::errors::{RecordError, RecordFault};
use sync_core::id::{AccountId, AccountName, RecordId, ScopeKey, ScopePlace};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};
use sync_core::limits::IMPORT_LINE_BYTES;
use sync_core::number::Number;
use sync_core::record::{ObjectMembers, Record};
use sync_core::row::Row;
use sync_core::seq::{NameOrder, Seq};
use sync_core::stamp::{Actor, ServerStamp, Stamp};
use sync_server::ports::store::{Account, Revision, ScopeHead, ScopeState, Spent, Stored};

use crate::import::errors::ImportRule;
use crate::scopes::ScopeColumns;

// One import entry, in order: accounts by id; each scope by key, then its rows, spent ids and revisions; the totals.
#[derive(Clone, Debug, PartialEq)]
pub enum ImportEntry {
    Account(Account),
    Scope(ImportedScope),
    Record(Stored),
    Revision(ImportedRevision),
    End(ImportTotals),
}

impl ImportEntry {
    const KINDS: [&str; 6] = ["account", "end", "revision", "row", "scope", "spent"];

    // What a line's JSON holds under its one member.
    pub fn decode(registry: &Registry, json: &Json) -> Result<Self, ImportRule> {
        let members = ObjectMembers::new(json, &Self::KINDS)?;
        let [(kind, entry)] = members.object().members() else {
            return Err(ImportRule::NotOneEntry(members.object().members().len()));
        };

        match &**kind {
            "account" => Self::decode_account(entry).map(Self::Account),
            "scope" => ImportedScope::decode(registry, entry).map(Self::Scope),
            "row" => Ok(Self::Record(Stored::Row(Row::decode(registry, entry)?))),
            "spent" => Ok(Self::Record(Stored::Spent(Self::decode_spent(
                registry, entry,
            )?))),
            "revision" => ImportedRevision::decode(entry).map(Self::Revision),
            "end" => ImportTotals::decode(entry).map(Self::End),
            kind => unreachable!("{kind} is none of the members an entry may have"),
        }
    }

    pub fn decode_account(entry: &Json) -> Result<Account, ImportRule> {
        let members = EntryMembers::new(entry, &["id", "name"])?;
        let name = AccountName::new(members.text("name")?).map_err(ImportRule::AccountName)?;
        Ok(Account::new(members.account("id")?, name, NameOrder::ZERO))
    }

    // A thin form, which names no time: `{born?, id, life, seq, t}`.
    pub fn decode_spent(registry: &Registry, entry: &Json) -> Result<Spent, ImportRule> {
        let members = EntryMembers::new(entry, &["born", "id", "life", "seq", "t"])?;

        let type_name = members.text("t")?;
        let Some(type_decl) = registry.type_decl(type_name) else {
            let fault = RecordFault::UndeclaredType(type_name.into());
            return Err(RecordError::new("t", fault).into());
        };
        let id = RecordId::new(members.required("id")?)
            .map_err(|error| RecordError::new("id", RecordFault::Id(error)))?;
        let seq = members.seq("seq")?;
        let record = Record::decode(type_decl, entry)?;
        if record.is_alive() {
            return Err(ImportRule::SpentAlive);
        }

        Ok(Spent::new(id, record, seq))
    }

    // The entry as the writer writes it, the one text it is read from.
    pub fn encode(&self, registry: &Registry) -> Canonical {
        let mut entry = ObjectWriter::new();
        match self {
            Self::Account(account) => {
                let mut members = entry.object("account");
                members.str("id", account.id().as_str());
                members.str("name", account.name());
            }
            Self::Scope(scope) => entry.canonical("scope", &scope.encode(registry)),
            Self::Record(Stored::Row(row)) => entry.canonical("row", &row.full_form()),
            Self::Record(Stored::Spent(spent)) => entry.canonical("spent", &spent.thin_form()),
            Self::Revision(revision) => {
                let mut members = entry.object("revision");
                members.json("archive", &Json::Object(revision.archive().clone()));
                members.count("archivedAt", revision.archived_at().get());
                members.str("field", revision.field());
                members.count("rev", revision.rev().get());
                members.str("text", revision.text());
            }
            Self::End(totals) => {
                let mut members = entry.object("end");
                members.count("accounts", totals.accounts());
                members.count("scopes", totals.scopes());
            }
        }
        entry.finish()
    }
}

// A scope's head, and how many rows, spent ids and revisions stand after it: a scope cut short says so.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedScope {
    head: ScopeHead,
    held: HeldCounts,
}

impl ImportedScope {
    const MEMBERS: [&str; 12] = [
        "clock",
        "counters",
        "deadAt",
        "digest",
        "key",
        "open",
        "owner",
        "revisions",
        "rows",
        "seq",
        "spent",
        "state",
    ];

    pub fn new(head: ScopeHead, held: HeldCounts) -> Self {
        Self { head, held }
    }

    pub fn decode(registry: &Registry, entry: &Json) -> Result<Self, ImportRule> {
        let members = EntryMembers::new(entry, &Self::MEMBERS)?;

        let key = ScopeKey::parse(members.text("key")?)
            .map_err(|error| RecordError::new("key", RecordFault::Id(error)))?;
        if registry.scope_kind(&key.place().reference()).is_none() {
            return Err(ImportRule::UnservedScope(key));
        }
        let mut head = match key.place() {
            ScopePlace::Product { account, product } => ScopeHead::product(account, product),
            ScopePlace::Overlay { account, tree } => ScopeHead::overlay(account, tree),
            ScopePlace::Tree(tree) => {
                let owner = members.account("owner")?;
                ScopeColumns::governed_tree(registry, tree, owner)
                    .map_err(|error| RecordError::new("key", RecordFault::Id(error)))?
            }
        };

        for (type_name, count) in members.object("counters")?.members() {
            let Some(type_id) = registry.type_id(type_name) else {
                let fault = RecordFault::UndeclaredType(type_name.clone());
                return Err(RecordError::new("counters", fault).into());
            };
            let Some(count) = count.as_number().and_then(Number::safe_count) else {
                return Err(ImportRule::NotACount("counters", count.clone()));
            };
            head = head.with_counter(type_id, count);
        }

        let state = match (members.text("state")?, members.get("deadAt").is_some()) {
            ("alive", false) => ScopeState::Alive,
            ("dead", true) => ScopeState::Dead {
                at: members.epoch_ms("deadAt")?,
            },
            ("purged", true) => ScopeState::Purged {
                at: members.epoch_ms("deadAt")?,
            },
            (state, dated) => {
                let state = state.into();
                return Err(ImportRule::NotAState { state, dated });
            }
        };

        let digest = Digest::parse(members.text("digest")?).map_err(ImportRule::NotADigest)?;
        let clock = Stamp::new(members.count("clock")?, 0, Actor::SERVER);
        let clock = clock.map_err(|error| RecordError::new("clock", RecordFault::Stamp(error)))?;
        let Some(clock) = ServerStamp::new(clock) else {
            unreachable!("a stamp of the server's actor is a server stamp");
        };

        let head = head
            .with_state(state)
            .with_seq(members.seq("seq")?)
            .with_digest(digest)
            .with_open(members.bool("open")?)
            .with_server_stamp(&clock);
        let held = HeldCounts::new()
            .with_rows(members.count("rows")?)
            .with_spent(members.count("spent")?)
            .with_revisions(members.count("revisions")?);
        Ok(Self { head, held })
    }

    // The key names the owner of every scope but a tree.
    pub fn encode(&self, registry: &Registry) -> Canonical {
        let counters = self.head.counters().iter().map(|(type_id, count)| {
            let type_name = registry.type_decl_by_id(*type_id).name();
            (type_name.into(), Json::Number(Number::count(*count)))
        });
        let dead_at = match self.head.state() {
            ScopeState::Alive => None,
            ScopeState::Dead { at } | ScopeState::Purged { at } => Some(at),
        };

        let mut scope = ObjectWriter::new();
        scope.count("clock", self.head.clock_ms());
        scope.json(
            "counters",
            &Json::Object(Object::new(counters.collect::<BTreeMap<Box<str>, Json>>())),
        );
        if let Some(at) = dead_at {
            scope.count("deadAt", at.get());
        }
        scope.str("digest", &self.head.digest().to_string());
        scope.str("key", self.head.key().as_str());
        scope.bool("open", self.head.open());
        if self.head.governor().is_some() {
            scope.str("owner", self.head.owner().as_str());
        }
        scope.count("revisions", self.held.revisions);
        scope.count("rows", self.held.rows);
        scope.count("seq", self.head.seq().get());
        scope.count("spent", self.held.spent);
        scope.str("state", self.head.state().name());
        scope.finish()
    }

    pub fn head(&self) -> &ScopeHead {
        &self.head
    }

    pub fn held(&self) -> HeldCounts {
        self.held
    }
}

// How many rows, spent ids and kept revisions a scope holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldCounts {
    rows: u64,
    spent: u64,
    revisions: u64,
}

impl HeldCounts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_rows(self, rows: u64) -> Self {
        Self { rows, ..self }
    }

    pub fn with_spent(self, spent: u64) -> Self {
        Self { spent, ..self }
    }

    pub fn with_revisions(self, revisions: u64) -> Self {
        Self { revisions, ..self }
    }

    pub fn rows(self) -> u64 {
        self.rows
    }

    pub fn spent(self) -> u64 {
        self.spent
    }

    pub fn revisions(self) -> u64 {
        self.revisions
    }
}

// A superseded head of a text field of the row it stands after, with the time it was replaced at.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedRevision {
    field: Box<str>,
    rev: Seq,
    text: Box<str>,
    archive: Object,
    archived_at: EpochMs,
}

impl ImportedRevision {
    pub fn new(registry: &Registry, revision: &Revision) -> Self {
        let field = revision.key().field();
        let type_decl = registry.type_decl_by_id(field.row().key().type_id());
        let Some(field) = type_decl.field_by_id(field.field()) else {
            unreachable!("a revision's field is a field of its row's type");
        };

        Self {
            field: field.name().into(),
            rev: revision.key().rev(),
            text: revision.text().into(),
            archive: revision.archive().clone(),
            archived_at: revision.archived_at(),
        }
    }

    pub fn decode(entry: &Json) -> Result<Self, ImportRule> {
        let names = ["archive", "archivedAt", "field", "rev", "text"];
        let members = EntryMembers::new(entry, &names)?;

        Ok(Self {
            field: members.text("field")?.into(),
            rev: members.seq("rev")?,
            text: members.text("text")?.into(),
            archive: members.object("archive")?.clone(),
            archived_at: members.epoch_ms("archivedAt")?,
        })
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn rev(&self) -> Seq {
        self.rev
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn archive(&self) -> &Object {
        &self.archive
    }

    pub fn archived_at(&self) -> EpochMs {
        self.archived_at
    }
}

// What an import holds in all, told last: one cut short has none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportTotals {
    accounts: u64,
    scopes: u64,
}

impl ImportTotals {
    pub fn new(accounts: u64, scopes: u64) -> Self {
        Self { accounts, scopes }
    }

    pub fn decode(entry: &Json) -> Result<Self, ImportRule> {
        let members = EntryMembers::new(entry, &["accounts", "scopes"])?;
        Ok(Self::new(
            members.count("accounts")?,
            members.count("scopes")?,
        ))
    }

    pub fn accounts(self) -> u64 {
        self.accounts
    }

    pub fn scopes(self) -> u64 {
        self.scopes
    }
}

// An entry's members, each required and read as its kind.
pub struct EntryMembers<'j> {
    members: ObjectMembers<'j>,
}

impl<'j> EntryMembers<'j> {
    pub fn new(entry: &'j Json, names: &[&str]) -> Result<Self, RecordError> {
        Ok(Self {
            members: ObjectMembers::new(entry, names)?,
        })
    }

    pub fn get(&self, name: &str) -> Option<&'j Json> {
        self.members.get(name)
    }

    pub fn required(&self, name: &'static str) -> Result<&'j Json, RecordError> {
        self.members.required(name)
    }

    pub fn text(&self, name: &'static str) -> Result<&'j str, RecordError> {
        let value = self.required(name)?;
        value.as_str().ok_or_else(|| RecordError::new(name, RecordFault::NotAString(value.clone())))
    }

    pub fn bool(&self, name: &'static str) -> Result<bool, RecordError> {
        let value = self.required(name)?;
        value.as_bool().ok_or_else(|| RecordError::new(name, RecordFault::NotABool(value.clone())))
    }

    pub fn count(&self, name: &'static str) -> Result<u64, ImportRule> {
        let value = self.required(name)?;
        let count = value.as_number().and_then(Number::safe_count);
        count.ok_or_else(|| ImportRule::NotACount(name, value.clone()))
    }

    pub fn seq(&self, name: &'static str) -> Result<Seq, RecordError> {
        let value = self.required(name)?;
        Seq::parse(value).ok_or_else(|| RecordError::new(name, RecordFault::NotASeq(value.clone())))
    }

    pub fn epoch_ms(&self, name: &'static str) -> Result<EpochMs, RecordError> {
        let value = self.required(name)?;
        EpochMs::parse(value)
            .ok_or_else(|| RecordError::new(name, RecordFault::NotEpochMs(value.clone())))
    }

    pub fn account(&self, name: &'static str) -> Result<AccountId, RecordError> {
        AccountId::new(self.text(name)?)
            .map_err(|error| RecordError::new(name, RecordFault::Id(error)))
    }

    pub fn object(&self, name: &'static str) -> Result<&'j Object, RecordError> {
        let value = self.required(name)?;
        value
            .as_object()
            .ok_or_else(|| RecordError::new(name, RecordFault::NotAnObject(value.kind())))
    }
}

// Writes an import's entries, each on a line of its own: the sha256 of its text, a space and the text.
pub struct ImportWriter<'r, W> {
    out: W,
    registry: &'r Registry,
    totals: ImportTotals,
}

impl<'r, W: Write> ImportWriter<'r, W> {
    pub fn new(out: W, registry: &'r Registry) -> Self {
        Self {
            out,
            registry,
            totals: ImportTotals::default(),
        }
    }

    pub fn write(&mut self, entry: &ImportEntry) -> io::Result<()> {
        match entry {
            ImportEntry::Account(_) => self.totals.accounts += 1,
            ImportEntry::Scope(_) => self.totals.scopes += 1,
            ImportEntry::Record(_) | ImportEntry::Revision(_) | ImportEntry::End(_) => {}
        }

        let text = entry.encode(self.registry);
        let hash = RowHash::new(&text);
        writeln!(self.out, "{hash} {}", text.as_str())
    }

    // The totals last, without which an import is cut short.
    pub fn finish(mut self) -> io::Result<W> {
        let totals = ImportEntry::End(self.totals);
        self.write(&totals)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

// An import's lines, each read no further than IMPORT_LINE_BYTES.
pub struct ImportLines<'i> {
    input: &'i mut (dyn BufRead + Send),
    number: u64,
}

impl<'i> ImportLines<'i> {
    pub fn new(input: &'i mut (dyn BufRead + Send)) -> Self {
        Self { input, number: 0 }
    }

    // The next line, numbered from 1 without its line feed, or the rule its length breaks; none at the input's end.
    pub fn read(&mut self) -> io::Result<Option<ImportLine>> {
        let max = IMPORT_LINE_BYTES.get();
        let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
        let mut bytes = Vec::new();
        if (&mut *self.input).take(limit).read_until(b'\n', &mut bytes)? == 0 {
            return Ok(None);
        }

        self.number += 1;
        let is_whole = bytes.pop_if(|last| *last == b'\n').is_some();
        let is_long = bytes.len() > max;
        if is_long {
            self.input.skip_until(b'\n')?;
        }
        Ok(Some(ImportLine {
            number: self.number,
            bytes,
            is_whole,
            is_long,
        }))
    }
}

pub struct ImportLine {
    number: u64,
    bytes: Vec<u8>,
    is_whole: bool,
    is_long: bool,
}

impl ImportLine {
    const HASH_DIGITS: usize = 64;

    pub fn number(&self) -> u64 {
        self.number
    }

    // Whether it was written as a scope's, whatever it holds by now: the lines after it are that scope's.
    pub fn starts_scope(&self) -> bool {
        self.text().is_some_and(|text| text.starts_with(br#"{"scope":"#))
    }

    // The record it tells of by its type and its id's JCS, where a line of no entry still names one.
    pub fn record_name(&self) -> Option<Box<str>> {
        let json = Json::parse(self.text()?).ok()?;
        let (_, record) = json.as_object()?.members().first()?;
        let type_name = record.get("t")?.as_str()?;
        let id = Canonical::new(record.get("id")?);
        Some(format!("{type_name} {}", id.as_str()).into())
    }

    pub fn bytes(&self) -> usize {
        self.bytes.len()
    }

    // What follows the hash and its space.
    pub fn text(&self) -> Option<&[u8]> {
        let (_, text) = self.bytes.split_at_checked(Self::HASH_DIGITS)?;
        text.strip_prefix(b" ")
    }

    // The one entry this line is the writer's text of, proven by its hash.
    pub fn decode(&self, registry: &Registry) -> Result<ImportEntry, ImportRule> {
        if self.is_long {
            return Err(ImportRule::LineTooLong);
        }
        if !self.is_whole {
            return Err(ImportRule::LineCut);
        }
        let Some(text) = self.text() else {
            return Err(ImportRule::LineWithoutHash);
        };
        let found = RowHash::sha256(text);
        if self.bytes.get(..Self::HASH_DIGITS) != Some(found.to_string().as_bytes()) {
            return Err(ImportRule::HashOther(found));
        }

        let json = Json::parse(text).map_err(ImportRule::NotJson)?;
        if json.holds_nul() {
            return Err(ImportRule::HoldsNul);
        }

        let entry = ImportEntry::decode(registry, &json)?;
        let written = entry.encode(registry);
        if written.as_str().as_bytes() != text {
            let alike =
                written.as_str().bytes().zip(text).take_while(|(ours, given)| ours == *given);
            return Err(ImportRule::WrittenOtherwise { at: alike.count() });
        }
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use sync_core::id::{ProductName, TreeId};

    use super::*;

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn read_entries(input: &[u8]) -> Vec<Result<ImportEntry, ImportRule>> {
        let registry = probe();
        let mut input = BufReader::new(input);
        let mut lines = ImportLines::new(&mut input);
        let mut entries = Vec::new();
        while let Some(line) = lines.read().unwrap() {
            entries.push(line.decode(&registry));
        }
        entries
    }

    #[test]
    fn an_entry_reads_back_from_the_line_it_was_written_on() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let board = registry.type_id("board").unwrap();
        let card = registry.type_id("card").unwrap();
        let died = ScopeState::Dead {
            at: EpochMs::new(3000).unwrap(),
        };

        let probe_scope = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap())
            .with_seq(Seq::new(2).unwrap())
            .with_counter(card, 1);
        let governing_scope = probe_scope.key().clone();
        let tree = TreeId::new("b_00000001").unwrap();
        let tree_scope = ScopeHead::tree(tree.clone(), john.clone(), governing_scope, board);
        let overlay = ScopeHead::overlay(john.clone(), tree);
        let row = br#"{"f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":1000,"seq":1,"t":"card"}"#;
        let spent =
            br#"{"id":"card0002","life":["dead","2000:0:r_aaaaaaaaaaaa"],"seq":2,"t":"card"}"#;
        let spent = Json::parse(spent).unwrap();
        let revision =
            br#"{"archive":{"savedAt":1000},"archivedAt":2000,"field":"memo","rev":1,"text":"First draft"}"#;

        let held = HeldCounts::new().with_rows(1).with_spent(1);
        let entries = [
            ImportEntry::Account(Account::new(
                john,
                AccountName::new("John").unwrap(),
                NameOrder::ZERO,
            )),
            ImportEntry::Scope(ImportedScope::new(probe_scope, held)),
            ImportEntry::Record(Stored::Row(
                Row::decode(&registry, &Json::parse(row).unwrap()).unwrap(),
            )),
            ImportEntry::Record(Stored::Spent(
                ImportEntry::decode_spent(&registry, &spent).unwrap(),
            )),
            ImportEntry::Scope(ImportedScope::new(
                tree_scope.unwrap().with_state(died),
                HeldCounts::new(),
            )),
            ImportEntry::Scope(ImportedScope::new(
                overlay.with_state(died),
                HeldCounts::new(),
            )),
            ImportEntry::Revision(
                ImportedRevision::decode(&Json::parse(revision).unwrap()).unwrap(),
            ),
        ];

        let mut writer = ImportWriter::new(Vec::new(), &registry);
        for entry in &entries {
            writer.write(entry).unwrap();
        }
        let written = writer.finish().unwrap();

        let totals = ImportEntry::End(ImportTotals::new(1, 3));
        let told: Vec<ImportEntry> = entries.into_iter().chain([totals]).collect();
        let read: Vec<ImportEntry> =
            read_entries(&written).into_iter().map(Result::unwrap).collect();
        assert_eq!(read, told);
    }

    #[test]
    fn a_line_with_any_of_its_bytes_changed_or_cut_off_holds_no_entry() {
        let registry = probe();
        let john = Account::new(
            AccountId::new("John Doe").unwrap(),
            AccountName::new("John").unwrap(),
            NameOrder::ZERO,
        );
        let mut writer = ImportWriter::new(Vec::new(), &registry);
        writer.write(&ImportEntry::Account(john)).unwrap();
        let written = writer.finish().unwrap();
        let end = written.iter().position(|byte| *byte == b'\n').unwrap();
        let line = &written[..=end];

        for at in 0..line.len() {
            for byte in [b'0', b'f', b' ', b'"', b'\n', 0xff] {
                let mut altered = line.to_vec();
                altered[at] = byte;
                if altered != line {
                    assert!(
                        read_entries(&altered).iter().all(Result::is_err),
                        "{at} as {byte}"
                    );
                }
            }
            assert!(
                read_entries(&line[..at]).iter().all(Result::is_err),
                "cut at {at}"
            );
        }
    }

    #[test]
    fn a_line_past_the_bound_is_read_past_and_the_next_one_read() {
        let mut input = vec![b'a'; 8_388_609];
        input.extend_from_slice(b"\nno entry\ncut");

        let rules: Vec<String> =
            read_entries(&input).into_iter().map(|entry| entry.unwrap_err().to_string()).collect();

        assert_eq!(
            rules,
            [
                "longer than 8388608 bytes",
                "not 64 hex digits of a sha256, a space and a text",
                "cut before its line feed",
            ]
        );
    }
}
