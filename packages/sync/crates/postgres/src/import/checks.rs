use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::identity::IdSpace;
use sync_core::declarations::registry::Registry;
use sync_core::digest::{AccountMark, RowHash};
use sync_core::id::{AccountId, ScopeKey, ScopePlace, TypeId};
use sync_core::limits::TOOL_FINDINGS;
use sync_server::ports::store::{
    Account, AccountState, Revision, RowWrite, ScopeHead, ScopeState, Stored,
};

use crate::import::errors::{ImportFault, ImportRefusal, ImportRule};
use crate::import::form::{
    HeldCounts, ImportEntry, ImportLine, ImportTotals, ImportedRevision, ImportedScope,
};
use crate::import::open_scope::OpenScope;
use crate::import::record_rules::RecordRules;
use crate::import::trees::ImportedTrees;

// What a line gives the store once it breaks no rule.
#[derive(Debug)]
pub enum ImportWrite {
    Account(Account),
    Scope(ScopeHead),
    Row(Box<RowWrite>),
    Revision(Revision),
}

// Every import rule over its lines, read once in order; a rule across lines faults the line that could not be read.
pub struct ImportChecks<'r> {
    registry: &'r Registry,
    closed: BTreeMap<AccountMark, AccountState>,
    record_rules: RecordRules<'r>,
    parent_types: HashSet<TypeId>,
    faults: Vec<ImportFault>,
    line: u64,
    lost_line: Option<u64>,
    accounts: BTreeSet<AccountId>,
    scopes: Vec<ScopeKey>,
    open_scope: Option<OpenScope<'r>>,
    holders: HashMap<u128, usize>,
    trees: ImportedTrees,
    totals: Option<ImportTotals>,
}

impl<'r> ImportChecks<'r> {
    pub fn new(
        registry: &'r Registry,
        now: EpochMs,
        closed: BTreeMap<AccountMark, AccountState>,
    ) -> Self {
        let parents = registry.types().iter().filter_map(|declared| declared.parent());
        Self {
            registry,
            closed,
            record_rules: RecordRules::new(registry, now),
            parent_types: parents.filter_map(FieldDecl::target).collect(),
            faults: Vec::new(),
            line: 0,
            lost_line: None,
            accounts: BTreeSet::new(),
            scopes: Vec::new(),
            open_scope: None,
            holders: HashMap::new(),
            trees: ImportedTrees::new(),
            totals: None,
        }
    }

    pub fn has_faults(&self) -> bool {
        !self.faults.is_empty()
    }

    // Whether it has told as many faults as it tells.
    pub fn is_full(&self) -> bool {
        self.faults.len() >= TOOL_FINDINGS
    }

    // The line checked, and what it gives the store, none where it gives nothing.
    pub fn read(&mut self, line: &ImportLine) -> Option<ImportWrite> {
        self.line = line.number();

        let entry = match line.decode(self.registry) {
            Ok(entry) => entry,
            Err(rule) => {
                self.lose_line(line);
                let name = line.record_name();
                self.refuse(name.as_deref(), rule);
                return None;
            }
        };
        if self.totals.is_some() {
            self.refuse(None, ImportRule::Misplaced("the totals"));
            return None;
        }

        match entry {
            ImportEntry::Account(account) => Some(self.read_account(account)),
            ImportEntry::Scope(scope) => Some(self.read_scope(&scope)),
            ImportEntry::Record(record) => self.read_record(&record),
            ImportEntry::Revision(revision) => self.read_revision(&revision),
            ImportEntry::End(totals) => {
                self.close_scope();
                self.totals = Some(totals);
                None
            }
        }
    }

    // What the import held, or every fault of it, once its last line is read.
    pub fn finish(mut self) -> Result<ImportTotals, ImportRefusal> {
        if self.is_full() {
            return Err(ImportRefusal::new(self.faults, Some(self.line)));
        }

        let Some(totals) = self.totals else {
            if self.lost_line != Some(self.line) {
                self.refuse(None, ImportRule::Unclosed);
            }
            return Err(ImportRefusal::new(self.faults, None));
        };
        if self.lost_line.is_none() {
            for (kind, told, read) in [
                ("accounts", totals.accounts(), self.accounts.len()),
                ("scopes", totals.scopes(), self.scopes.len()),
            ] {
                let read = u64::try_from(read).unwrap_or(u64::MAX);
                if told != read {
                    self.refuse(None, ImportRule::TotalOther { kind, told, read });
                }
            }
            self.keep_faults(self.trees.find_faults());
        }

        if self.has_faults() {
            return Err(ImportRefusal::new(self.faults, None));
        }
        Ok(totals)
    }

    fn read_account(&mut self, account: Account) -> ImportWrite {
        if !self.scopes.is_empty() {
            self.refuse(None, ImportRule::Misplaced("a scope"));
        }
        if let Some(last) = self.accounts.last().filter(|last| *last >= account.id()) {
            let after = last.as_str().into();
            self.refuse(None, ImportRule::OutOfOrder { after });
        }
        match self.closed.get(&AccountMark::new(account.id())) {
            Some(AccountState::Erased) => {
                self.refuse(None, ImportRule::Erased(account.id().clone()))
            }
            Some(AccountState::Fenced) => {
                self.refuse(None, ImportRule::Fenced(account.id().clone()))
            }
            Some(AccountState::Open) | None => {}
        }

        self.accounts.insert(account.id().clone());
        ImportWrite::Account(account)
    }

    // A scope's head by itself, once the scope before it is whole.
    fn read_scope(&mut self, scope: &ImportedScope) -> ImportWrite {
        self.close_scope();

        let head = scope.head();
        let Some(kind) = self.registry.scope_kind(&head.key().place().reference()) else {
            unreachable!("an imported scope is of a kind the registry serves");
        };
        let mut rules = Vec::new();
        if let Some(last) = self.scopes.last().filter(|last| *last >= head.key()) {
            let after = last.as_str().into();
            rules.push(ImportRule::OutOfOrder { after });
        }
        if self.lost_line.is_none() && !self.accounts.contains(head.owner()) {
            rules.push(ImportRule::UnknownOwner(head.owner().clone()));
        }

        rules.extend(self.record_rules.find_time_fault("clock", head.clock_ms()));
        let death = ImportedTrees::death(head.state());
        rules.extend(death.and_then(|at| self.record_rules.find_time_fault("deadAt", at.get())));
        match (head.key().place(), death) {
            (ScopePlace::Product { .. }, Some(_)) => rules.push(ImportRule::DeadProduct),
            (ScopePlace::Product { .. }, None)
            | (ScopePlace::Tree(_) | ScopePlace::Overlay { .. }, _) => {}
        }
        match head.state() {
            ScopeState::Purged { .. } if scope.held() != HeldCounts::new() => {
                rules.push(ImportRule::PurgedHolds);
            }
            ScopeState::Alive | ScopeState::Dead { .. } | ScopeState::Purged { .. } => {}
        }
        for type_id in head.counters().keys() {
            let type_decl = self.registry.type_decl_by_id(*type_id);
            if type_decl.cap().is_none() || type_decl.scope() != kind {
                let type_name = type_decl.name().into();
                rules.push(ImportRule::CounterUncapped { type_name });
            }
        }

        self.trees.read_head(self.line, head);
        self.scopes.push(head.key().clone());
        self.open_scope = Some(OpenScope::new(self.line, scope, kind, self.registry));
        for rule in rules {
            self.refuse(None, rule);
        }
        ImportWrite::Scope(head.clone())
    }

    fn read_record(&mut self, read: &Stored) -> Option<ImportWrite> {
        let Some(scope) = &mut self.open_scope else {
            self.refuse_unscoped();
            return None;
        };
        let type_decl = read.record().type_decl();
        let write = RowWrite::from_stored(scope.key().clone(), read);

        let stored = write.stored_row();
        let mut rules = self.record_rules.find_faults(read, stored);
        rules.extend(scope.read_record(self.line, read, stored, &self.parent_types));
        if type_decl.identity().space() == IdSpace::Global {
            let hash = RowHash::sha256(OpenScope::name(read).as_bytes());
            let [first, second, ..] = hash.limbs();
            let holder = u128::from(first) << 64 | u128::from(second);
            let held_at = *self.holders.entry(holder).or_insert(self.scopes.len() - 1);
            let held_by = self.scopes.get(held_at).filter(|held_by| *held_by != scope.key());
            rules.extend(held_by.cloned().map(ImportRule::IdHeldElsewhere));
        }
        if type_decl.governs() {
            self.trees.read_record(self.line, scope.key(), &OpenScope::name(read), read);
        }

        self.refuse_record(rules);
        Some(ImportWrite::Row(Box::new(write)))
    }

    fn read_revision(&mut self, read: &ImportedRevision) -> Option<ImportWrite> {
        let Some(scope) = &mut self.open_scope else {
            self.refuse_unscoped();
            return None;
        };

        match scope.read_revision(read) {
            Ok((revision, mut rules)) => {
                rules.extend(self.record_rules.find_revision_time_fault(read.archived_at()));
                self.refuse_record(rules);
                Some(ImportWrite::Revision(revision))
            }
            Err(rule) => {
                self.refuse_record(vec![rule]);
                None
            }
        }
    }

    fn close_scope(&mut self) {
        let Some(scope) = self.open_scope.take() else {
            return;
        };
        self.keep_faults(scope.close());
    }

    // What this line said is unknown: a lost scope head ends the scope before it and leaves the next lines headless.
    fn lose_line(&mut self, line: &ImportLine) {
        self.lost_line = Some(line.number());
        if line.starts_scope() {
            self.close_scope();
        }
        if let Some(scope) = &mut self.open_scope {
            scope.lose_line();
        }
    }

    fn refuse(&mut self, record: Option<&str>, rule: ImportRule) {
        let mut fault = ImportFault::new(self.line, rule);
        if let Some(scope) = &self.open_scope {
            fault = fault.in_scope(scope.key());
        }
        if let Some(record) = record {
            fault = fault.in_record(record);
        }
        self.keep_faults(vec![fault]);
    }

    // Faults of the record just read, or of a revision of it.
    fn refuse_record(&mut self, rules: Vec<ImportRule>) {
        let name = self.open_scope.as_ref().and_then(OpenScope::last_name).map(Box::<str>::from);
        for rule in rules {
            self.refuse(name.as_deref(), rule);
        }
    }

    // The first TOOL_FINDINGS of them all.
    fn keep_faults(&mut self, faults: Vec<ImportFault>) {
        self.faults.extend(faults);
        self.faults.truncate(TOOL_FINDINGS);
    }

    // A record before any scope, unless its scope's head is the line that could not be read.
    fn refuse_unscoped(&mut self) {
        if self.lost_line.is_none() {
            self.refuse(None, ImportRule::Unscoped);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use sync_core::digest::Digest;
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::record::{LifeState, Record};

    use super::*;
    use crate::import::form::ImportLines;

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // Two people, a board with its tree and Jane's marks over it, and a board that died with its tree.
    fn whole_import() -> Vec<String> {
        let entries = [
            r#"{"account":{"id":"Jane Doe","name":"Jane"}}"#,
            r#"{"account":{"id":"John Doe","name":"John"}}"#,
            r#"{"scope":{"clock":0,"counters":{},"digest":"SUM","key":"acct:Jane Doe/overlay/b_00000001","open":false,"revisions":1,"rows":1,"seq":2,"spent":0,"state":"alive"}}"#,
            r#"{"row":{"f":{"done":[true,"2000:0:r_aaaaaaaaaaaa"]},"id":"big-task","rc":1000,"ru":2000,"seq":2,"t":"mark","x":{"memo":{"merged":false,"rev":2,"text":"Second draft"}}}}"#,
            r#"{"revision":{"archive":{"savedAt":1000},"archivedAt":2000,"field":"memo","rev":1,"text":"First draft"}}"#,
            r#"{"scope":{"clock":1000,"counters":{"card":1},"digest":"SUM","key":"acct:John Doe/probe","open":false,"revisions":0,"rows":6,"seq":9,"spent":1,"state":"alive"}}"#,
            r#"{"row":{"born":"1000:0:r_aaaaaaaaaaaa","f":{"parent":[null,"1000:0:srv"]},"id":"b_00000001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":1000,"seq":1,"t":"board"}}"#,
            r#"{"row":{"born":"2000:0:r_aaaaaaaaaaaa","id":"b_00000002","life":["dead","3000:0:r_aaaaaaaaaaaa"],"rc":2000,"ru":3000,"seq":3,"t":"board"}}"#,
            r#"{"row":{"born":"4000:0:r_aaaaaaaaaaaa","f":{"mood":["calm","4000:0:r_aaaaaaaaaaaa"],"size":[20,"4000:0:r_aaaaaaaaaaaa"],"title":["Big task","4000:0:r_aaaaaaaaaaaa"]},"id":"card0001","life":["alive","4000:0:r_aaaaaaaaaaaa"],"rc":4000,"ru":4000,"seq":4,"t":"card"}}"#,
            r#"{"spent":{"born":"4000:0:r_aaaaaaaaaaaa","id":"card0002","life":["dead","5000:0:r_aaaaaaaaaaaa"],"seq":5,"t":"card"}}"#,
            r#"{"row":{"f":{"at":[6000,"6000:0:r_aaaaaaaaaaaa"],"value":[100,"6000:0:r_aaaaaaaaaaaa"]},"id":"2001-01-01","life":["alive","6000:0:r_aaaaaaaaaaaa"],"rc":6000,"ru":6000,"seq":6,"t":"fact"}}"#,
            r#"{"row":{"born":"8000:0:r_aaaaaaaaaaaa","f":{"at":[8000,"8000:0:r_aaaaaaaaaaaa"],"runId":["run00001","8000:0:r_aaaaaaaaaaaa"]},"id":"lap00001","life":["alive","8000:0:r_aaaaaaaaaaaa"],"rc":8000,"ru":8000,"seq":8,"t":"lap","v":{"no":1}}}"#,
            r#"{"row":{"born":"7000:0:r_aaaaaaaaaaaa","f":{"startedAt":[7000,"7000:0:r_aaaaaaaaaaaa"]},"id":"run00001","life":["alive","7000:0:r_aaaaaaaaaaaa"],"rc":7000,"ru":7000,"seq":7,"t":"run"}}"#,
            r#"{"scope":{"clock":2000,"counters":{},"digest":"SUM","key":"tree:b_00000001","open":true,"owner":"John Doe","revisions":0,"rows":4,"seq":4,"spent":0,"state":"alive"}}"#,
            r#"{"row":{"f":{"strength":[5,"2000:0:r_aaaaaaaaaaaa"]},"id":["big-task","small-task"],"life":["alive","2000:0:r_aaaaaaaaaaaa"],"rc":2000,"ru":2000,"seq":3,"t":"link"}}"#,
            r#"{"row":{"f":{"title":["Big tree","1000:0:r_aaaaaaaaaaaa"],"visibility":["public","2000:0:srv"]},"id":"meta","rc":1000,"ru":2000,"seq":2,"t":"meta"}}"#,
            r#"{"row":{"born":"1000:0:r_aaaaaaaaaaaa","f":{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]},"id":"big-task","life":["alive","1000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":1000,"seq":1,"t":"tag"}}"#,
            r#"{"row":{"born":"1000:0:r_aaaaaaaaaaaa","f":{"label":["Small task","1000:0:r_aaaaaaaaaaaa"]},"id":"small-task","life":["dead","3000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":3000,"seq":4,"t":"tag"}}"#,
            r#"{"scope":{"clock":0,"counters":{},"deadAt":3000,"digest":"SUM","key":"tree:b_00000002","open":false,"owner":"John Doe","revisions":0,"rows":0,"seq":5,"spent":0,"state":"purged"}}"#,
            r#"{"end":{"accounts":2,"scopes":4}}"#,
        ];
        entries.map(String::from).to_vec()
    }

    // The import with one entry changed, named by a text that it alone holds first.
    fn changed(entry: &str, changes: &[(&str, &str)]) -> Vec<String> {
        let mut entries = whole_import();
        let at = entries.iter().position(|text| text.contains(entry)).unwrap();
        for (from, to) in changes {
            assert!(
                entries[at].contains(from),
                "{from} stands in {}",
                entries[at]
            );
            entries[at] = entries[at].replacen(from, to, 1);
        }
        entries
    }

    // Each scope's SUM as the digest its rows come to, so a changed row breaks its own rule and no other.
    fn summed(entries: &[String]) -> Vec<String> {
        let registry = probe();
        let mut lines: Vec<String> = Vec::new();
        let mut scope = None;
        let mut digest = Digest::ZERO;
        for entry in entries.iter().map(String::as_str).chain([""]) {
            if entry.starts_with(r#"{"scope""#) || entry.is_empty() {
                if let Some(at) = scope {
                    let head: &String = &lines[at];
                    lines[at] = head.replace("SUM", &digest.to_string());
                }
                scope = Some(lines.len());
                digest = Digest::ZERO;
            }

            let row = entry.strip_prefix(r#"{"row":"#).and_then(|row| row.strip_suffix('}'));
            let json = row.and_then(|row| Json::parse(row.as_bytes()).ok());
            let declared = json.as_ref().and_then(|json| json.get("t")?.as_str());
            if let (Some(json), Some(declared)) = (&json, declared)
                && let Some(type_decl) = registry.type_decl(declared)
                && let Ok(record) = Record::decode(type_decl, json)
                && LifeState::new(record.lattices().life()) == LifeState::Alive
            {
                digest = digest.add_hash(RowHash::new(&Canonical::new(json)));
            }
            lines.push(entry.into());
        }
        lines.pop();
        lines
    }

    fn hashed(entries: &[String]) -> String {
        let lines = entries.iter().map(|entry| {
            let hash = RowHash::sha256(entry.as_bytes());
            format!("{hash} {entry}\n")
        });
        lines.collect()
    }

    // The faults of an import read at 10,000 ms, each as an operator reads it.
    fn faults(input: &str) -> Vec<String> {
        faults_beside(input, BTreeMap::new())
    }

    // The faults of an import into a store that closed the accounts of these marks.
    fn faults_beside(input: &str, closed: BTreeMap<AccountMark, AccountState>) -> Vec<String> {
        let registry = probe();
        let mut input = BufReader::new(input.as_bytes());
        let mut lines = ImportLines::new(&mut input);
        let mut checks = ImportChecks::new(&registry, EpochMs::new(10_000).unwrap(), closed);
        while let Some(line) = lines.read().unwrap() {
            checks.read(&line);
        }

        match checks.finish() {
            Ok(_) => Vec::new(),
            Err(refusal) => refusal.faults().iter().map(ImportFault::to_string).collect(),
        }
    }

    // The faults of a change its writer owns, so its hash and its scope's digest are taken over it.
    fn faults_after(entry: &str, changes: &[(&str, &str)]) -> Vec<String> {
        faults(&hashed(&summed(&changed(entry, changes))))
    }

    #[test]
    fn a_whole_import_has_no_fault() {
        assert_eq!(
            faults(&hashed(&summed(&whole_import()))),
            Vec::<String>::new()
        );
    }

    // The import is refused at the erased or fenced account's line, whatever else the account holds.
    #[test]
    fn an_account_the_store_erased_or_fenced_is_refused_where_it_stands() {
        let john = AccountId::new("John Doe").unwrap();
        let erased = BTreeMap::from([(AccountMark::new(&john), AccountState::Erased)]);
        let fenced = BTreeMap::from([(AccountMark::new(&john), AccountState::Fenced)]);

        let refused =
            [erased, fenced].map(|closed| faults_beside(&hashed(&summed(&whole_import())), closed));

        assert_eq!(
            refused,
            [
                ["line 2: account John Doe is erased in this store"],
                ["line 2: account John Doe is fenced in this store"]
            ]
        );
    }

    #[test]
    fn an_entry_is_one_its_writer_writes() {
        assert_eq!(
            faults_after(r#""name":"John""#, &[(r#""account""#, r#""person""#)]),
            ["line 2: holds an unknown member"]
        );

        assert_eq!(
            faults_after(r#""name":"John""#, &[(r#""John"}"#, r#""John"},"end":{}"#)]),
            ["line 2: 2 entries in one line, which holds one"]
        );

        assert_eq!(
            faults_after(r#""name":"John""#, &[(r#""id""#, r#""key""#)]),
            ["line 2: holds an unknown member"]
        );

        assert_eq!(
            faults_after(r#""name":"John""#, &[(r#""John"}"#, "7}")]),
            ["line 2: name: 7 is not a string"]
        );

        assert_eq!(
            faults_after(r#""name":"John""#, &[("John Doe", "John/Doe")]),
            [
                r#"line 2: id: "John/Doe" is no account id: 1 to 64 bytes with no control character, quote, backslash or slash"#
            ]
        );

        assert_eq!(
            faults_after(r#""name":"John""#, &[(r#""John"}"#, r#""Jo\u0000n"}"#)]),
            ["line 2: holds U+0000, which no admission takes"]
        );

        assert_eq!(
            faults_after(r#""name":"John""#, &[(r#","name""#, r#", "name""#)]),
            [
                "line 2: reads back otherwise from byte 28: not canonical, or more than its record keeps"
            ]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""rows":6"#, r#""rows":-1"#)]),
            ["line 6: rows: -1 is not a count from 0 to 2^53 - 1"]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""card":1"#, r#""card":-1"#)]),
            ["line 6: counters: -1 is not a count from 0 to 2^53 - 1"]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""card":1"#, r#""widget":1"#)]),
            [r#"line 6: counters: "widget" is no type the registry declares"#]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""SUM""#, r#""abc""#)]),
            ["line 6: digest: a digest is 64 hexadecimal characters, not 3 bytes"]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""seq":9"#, r#""seq":0.5"#)]),
            ["line 6: seq: 0.5 is not a seq from 0 to 2^53 - 1"]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""open":false"#, r#""open":0"#)]),
            ["line 6: open: 0 is neither true nor false"]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[("acct:John Doe/probe", "acct:John Doe")]
            ),
            [
                r#"line 6: key: "acct:John Doe" is no scope key: acct:<A>/<product>, tree:<T> or acct:<A>/overlay/<T>"#
            ]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""alive""#, r#""dead""#)]),
            [r#"line 6: state: "dead" without a deadAt, where alive alone has none"#]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[(r#""digest""#, r#""deadAt":3000,"digest""#)]
            ),
            [r#"line 6: state: "alive" with a deadAt, where dead or purged has one"#]
        );

        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[(r#""t":"board""#, r#""t":"widget""#)]
            ),
            [
                r#"line 7, acct:John Doe/probe, widget "b_00000001": t: "widget" is no type the registry declares"#
            ]
        );

        assert_eq!(
            faults_after(r#""b_00000001","life""#, &[(r#""alive""#, r#""asleep""#)]),
            [
                r#"line 7, acct:John Doe/probe, board "b_00000001": life: the state is a string, neither alive nor dead"#
            ]
        );

        assert_eq!(
            faults_after(r#""lap00001","life""#, &[(r#""no":1"#, r#""no":0"#)]),
            [
                r#"line 12, acct:John Doe/probe, lap "lap00001": v.no: 0 is not a serial from 1 to 2^53 - 1"#
            ]
        );

        assert_eq!(
            faults_after(r#""card0002""#, &[(r#""seq":5"#, r#""rc":1000,"seq":5"#)]),
            [r#"line 10, acct:John Doe/probe, card "card0002": holds an unknown member"#]
        );

        assert_eq!(
            faults_after(r#""card0002""#, &[(r#""dead""#, r#""alive""#)]),
            [r#"line 10, acct:John Doe/probe, card "card0002": a spent id that is alive"#]
        );

        assert_eq!(
            faults_after(r#""First draft""#, &[(r#"{"savedAt":1000}"#, "null")]),
            ["line 5, acct:Jane Doe/overlay/b_00000001: archive: null, not an object"]
        );

        assert_eq!(
            faults_after("tree:b_00000001", &[(r#""owner":"John Doe","#, "")]),
            ["line 14: missing member owner"]
        );
    }

    #[test]
    fn a_scope_is_one_the_service_serves_to_an_account() {
        assert_eq!(
            faults_after("acct:John Doe/probe", &[("/probe", "/gym")]),
            ["line 6: the registry serves no scope acct:John Doe/gym"]
        );

        assert_eq!(
            faults_after("tree:b_00000001", &[("John Doe", "Jack Doe")]),
            [
                "line 14, tree:b_00000001: its owner Jack Doe is no account above",
                "line 14, tree:b_00000001: acct:Jack Doe/probe holds no record of this tree"
            ]
        );

        assert_eq!(
            faults_after("tree:b_00000001", &[("John Doe", "Jane Doe")]),
            ["line 14, tree:b_00000001: acct:Jane Doe/probe holds no record of this tree"]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[
                    (r#""digest""#, r#""deadAt":3000,"digest""#),
                    (r#""alive""#, r#""dead""#)
                ]
            ),
            ["line 6, acct:John Doe/probe: a product's scope never dies"]
        );
    }

    #[test]
    fn a_scopes_head_tells_what_stands_after_it() {
        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""rows":6"#, r#""rows":7"#)]),
            ["line 6, acct:John Doe/probe: 7 rows told, 6 read"]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""spent":1"#, r#""spent":0"#)]),
            ["line 6, acct:John Doe/probe: 0 spent ids told, 1 read"]
        );

        assert_eq!(
            faults_after(
                "acct:Jane Doe/overlay",
                &[(r#""revisions":1"#, r#""revisions":2"#)]
            ),
            ["line 3, acct:Jane Doe/overlay/b_00000001: 2 revisions told, 1 read"]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[(
                    "SUM",
                    "0000000000000000000000000000000000000000000000000000000000000000"
                )]
            ),
            [
                "line 6, acct:John Doe/probe: its digest is 0000000000000000000000000000000000000000000000000000000000000000, its alive rows sum to 89739dcee447b58bcdb96a95f5b2ed1b505f84b79376fa3386e0abc7998dde16"
            ]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#""card":1"#, r#""card":2"#)]),
            ["line 6, acct:John Doe/probe: its counter of card is 2, it holds 1 alive"]
        );

        assert_eq!(
            faults_after("acct:John Doe/probe", &[(r#"{"card":1}"#, "{}")]),
            ["line 6, acct:John Doe/probe: its counter of card is 0, it holds 1 alive"]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[(r#""card":1"#, r#""card":1,"run":0"#)]
            ),
            ["line 6, acct:John Doe/probe: a counter of run, which has no cap in this scope"]
        );

        assert_eq!(
            faults_after("tree:b_00000001", &[("{}", r#"{"card":0}"#)]),
            ["line 14, tree:b_00000001: a counter of card, which has no cap in this scope"]
        );

        assert_eq!(
            faults_after("tree:b_00000001", &[(r#""open":true"#, r#""open":false"#)]),
            ["line 14, tree:b_00000001: open is false, where what it holds makes it true"]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[(r#""open":false"#, r#""open":true"#)]
            ),
            ["line 6, acct:John Doe/probe: open is true, where what it holds makes it false"]
        );

        assert_eq!(
            faults_after(
                r#""key":"tree:b_00000002""#,
                &[(r#""open":false"#, r#""open":true"#)]
            ),
            Vec::<String>::new(),
            "a purged scope has lost what opened it"
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[(r#""clock":1000"#, r#""clock":999"#)]
            ),
            [
                "line 6, acct:John Doe/probe: its clock is 999, behind the server's stamp at 1000 it holds"
            ]
        );

        assert_eq!(
            faults_after(
                "acct:John Doe/probe",
                &[(r#""clock":1000"#, r#""clock":310001"#)]
            ),
            [
                "line 6, acct:John Doe/probe: its clock is at 310001, past now, 10000, by more than clocks differ"
            ]
        );

        assert_eq!(
            faults_after("tree:b_00000002", &[("3000", "310001")]),
            [
                "line 19, tree:b_00000002: its deadAt is at 310001, past now, 10000, by more than clocks differ"
            ]
        );

        assert_eq!(
            faults_after(
                "tree:b_00000002",
                &[(r#""revisions":0"#, r#""revisions":1"#)]
            ),
            [
                "line 19, tree:b_00000002: purged, and tells of rows, spent ids or revisions",
                "line 19, tree:b_00000002: 1 revisions told, 0 read"
            ]
        );

        assert_eq!(
            faults_after(r#""end""#, &[(r#""accounts":2"#, r#""accounts":1"#)]),
            ["line 20: 1 accounts told, 2 read"]
        );

        assert_eq!(
            faults_after(r#""end""#, &[(r#""scopes":4"#, r#""scopes":5"#)]),
            ["line 20: 5 scopes told, 4 read"]
        );
    }

    #[test]
    fn a_record_is_of_its_scope_and_under_an_id_its_type_takes() {
        assert_eq!(
            faults_after(
                r#""small-task","life""#,
                &[(r#""t":"tag""#, r#""t":"run""#)]
            ),
            [
                r#"line 18, tree:b_00000001, run "small-task": a dead row, where its type spends the id of one"#,
                r#"line 18, tree:b_00000001, run "small-task": dead with fields, where its type never revives one"#,
                r#"line 18, tree:b_00000001, run "small-task": stands after tag "big-task", which it equals or comes before"#,
                r#"line 18, tree:b_00000001, run "small-task": its type lives in scopes of another kind"#
            ]
        );

        assert_eq!(
            faults_after(r#""b_00000001","life""#, &[("b_00000001", "b_0000000X")]),
            [
                r#"line 7, acct:John Doe/probe, board "b_0000000X": id: does not match ^b_[0-9a-f]{8}$"#,
                r#"line 8, acct:John Doe/probe, board "b_00000002": stands after board "b_0000000X", which it equals or comes before"#,
                "line 14, tree:b_00000001: acct:John Doe/probe holds no record of this tree",
                r#"line 7, acct:John Doe/probe, board "b_0000000X": alive, and its tree's scope is missing"#
            ]
        );
    }

    #[test]
    fn a_record_is_alive_or_dead_as_its_type_lets_it() {
        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[(r#""life":["alive","1000:0:r_aaaaaaaaaaaa"],"#, "")]
            ),
            [r#"line 7, acct:John Doe/probe, board "b_00000001": no life, where its type has one"#]
        );

        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[(r#""born":"1000:0:r_aaaaaaaaaaaa","#, "")]
            ),
            [
                r#"line 7, acct:John Doe/probe, board "b_00000001": alive without a born, which its type's ids have"#
            ]
        );

        assert_eq!(
            faults_after(r#""card0001""#, &[(r#""alive""#, r#""dead""#)]),
            [
                r#"line 9, acct:John Doe/probe, card "card0001": a dead row, where its type spends the id of one"#,
                r#"line 9, acct:John Doe/probe, card "card0001": dead with fields, where its type never revives one"#,
                "line 6, acct:John Doe/probe: its counter of card is 1, it holds 0 alive"
            ]
        );

        assert_eq!(
            faults_after(
                r#""b_00000002","life""#,
                &[
                    (r#"{"row""#, r#"{"spent""#),
                    (r#""rc":2000,"ru":3000,"#, "")
                ]
            ),
            [
                r#"line 8, acct:John Doe/probe, board "b_00000002": a spent id, where its type keeps a dead row"#,
                "line 6, acct:John Doe/probe: 6 rows told, 5 read",
                "line 6, acct:John Doe/probe: 1 spent ids told, 2 read"
            ]
        );

        assert_eq!(
            faults_after(
                r#""b_00000002","life""#,
                &[(r#""id""#, r#""f":{"parent":[null,"1000:0:srv"]},"id""#)]
            ),
            [
                r#"line 8, acct:John Doe/probe, board "b_00000002": dead with fields, where its type never revives one"#
            ]
        );

        assert_eq!(
            faults_after(r#""2001-01-01""#, &[(r#"[100,"6000"#, r#"[100,"5000"#)]),
            [
                r#"line 11, acct:John Doe/probe, fact "2001-01-01": f.value: not of its life's put, which writes every client field at one stamp"#
            ]
        );

        assert_eq!(
            faults_after(
                r#""2001-01-01""#,
                &[(r#""at":[6000,"6000:0:r_aaaaaaaaaaaa"],"#, "")]
            ),
            [
                r#"line 11, acct:John Doe/probe, fact "2001-01-01": f.at: not of its life's put, which writes every client field at one stamp"#
            ]
        );
    }

    #[test]
    fn a_records_stamps_times_and_seqs_are_ones_an_admission_wrote() {
        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[("1000:0:r_aaaaaaaaaaaa", "0:0:")]
            ),
            [r#"line 7, acct:John Doe/probe, board "b_00000001": holds the unset stamp"#]
        );

        assert_eq!(
            faults_after(r#""b_00000001","life""#, &[("1000:0:srv", "0:0:")]),
            [r#"line 7, acct:John Doe/probe, board "b_00000001": holds the unset stamp"#]
        );

        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[("1000:0:r_aaaaaaaaaaaa", "310001:0:r_aaaaaaaaaaaa")]
            ),
            [
                r#"line 7, acct:John Doe/probe, board "b_00000001": its stamp is at 310001, past now, 10000, by more than clocks differ"#
            ]
        );

        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[(r#""ru":1000"#, r#""ru":310001"#)]
            ),
            [
                r#"line 7, acct:John Doe/probe, board "b_00000001": its ru is at 310001, past now, 10000, by more than clocks differ"#
            ]
        );

        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[(r#""rc":1000"#, r#""rc":310001"#)]
            ),
            [
                r#"line 7, acct:John Doe/probe, board "b_00000001": its rc is at 310001, past now, 10000, by more than clocks differ"#
            ]
        );

        // Written again after the server's clock was set back.
        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[(r#""rc":1000"#, r#""rc":310000"#)]
            ),
            Vec::<String>::new()
        );

        assert_eq!(
            faults_after(r#""b_00000001","life""#, &[(r#""seq":1"#, r#""seq":0"#)]),
            [
                r#"line 7, acct:John Doe/probe, board "b_00000001": its seq is 0, outside 1 to its scope's 9"#
            ]
        );

        assert_eq!(
            faults_after(r#""lap00001","life""#, &[(r#""seq":8"#, r#""seq":10"#)]),
            [
                r#"line 12, acct:John Doe/probe, lap "lap00001": its seq is 10, outside 1 to its scope's 9"#
            ]
        );
    }

    #[test]
    fn a_records_fields_are_ones_its_type_takes() {
        assert_eq!(
            faults_after(r#""card0001""#, &[(r#""mood""#, r#""mode""#)]),
            [
                r#"line 9, acct:John Doe/probe, card "card0001": f: holds a field the registry neither declares nor has retired"#
            ]
        );

        assert_eq!(
            faults_after(r#""Second draft""#, &[(r#""memo""#, r#""nemo""#)]),
            [
                r#"line 4, acct:Jane Doe/overlay/b_00000001, mark "big-task": x: holds a field the registry neither declares nor has retired"#
            ]
        );

        assert_eq!(
            faults_after(r#""card0001""#, &[("[20,", r#"["20","#)]),
            [r#"line 9, acct:John Doe/probe, card "card0001": f.size: a string, not a number"#]
        );

        assert_eq!(
            faults_after(
                r#""card0001""#,
                &[(r#""Big task""#, r#""Big task, again""#)]
            ),
            [
                r#"line 9, acct:John Doe/probe, card "card0001": f.title: 15 chars is longer than 12"#
            ]
        );

        assert_eq!(
            faults_after(
                r#""Second draft""#,
                &[("Second draft", "A second draft, one byte past the fortieth")]
            ),
            [
                r#"line 4, acct:Jane Doe/overlay/b_00000001, mark "big-task": x.memo: longer than 40 bytes"#
            ]
        );

        assert_eq!(
            faults_after(r#""Second draft""#, &[(r#""rev":2"#, r#""rev":3"#)]),
            [
                r#"line 4, acct:Jane Doe/overlay/b_00000001, mark "big-task": x.memo: its rev is 3, outside 1 to the row's seq, 2"#
            ]
        );
        assert_eq!(
            faults_after(r#""Second draft""#, &[(r#""rev":2"#, r#""rev":0"#)]),
            [
                r#"line 4, acct:Jane Doe/overlay/b_00000001, mark "big-task": x.memo: its rev is 0, outside 1 to the row's seq, 2"#,
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": a revision of memo at rev 1, outside 1 to below 0, where it was superseded"#
            ]
        );

        assert_eq!(
            faults_after(r#""lap00001","life""#, &[(r#","v":{"no":1}"#, "")]),
            [r#"line 12, acct:John Doe/probe, lap "lap00001": alive without its serial no"#]
        );

        assert_eq!(
            faults_after(
                r#""lap00001","life""#,
                &[(r#","runId":["run00001","8000:0:r_aaaaaaaaaaaa"]"#, "")]
            ),
            [r#"line 12, acct:John Doe/probe, lap "lap00001": alive without its parent, runId"#]
        );

        assert_eq!(
            faults_after(r#""lap00001","life""#, &[(r#"["run00001""#, "[null")]),
            [
                r#"line 12, acct:John Doe/probe, lap "lap00001": f.runId: null is outside the domain"#,
                r#"line 12, acct:John Doe/probe, lap "lap00001": alive without its parent, runId"#
            ]
        );

        assert_eq!(
            faults_after(r#""lap00001","life""#, &[("run00001", "run00002")]),
            [
                r#"line 12, acct:John Doe/probe, lap "lap00001": its parent "run00002" is not in its scope"#
            ]
        );
    }

    #[test]
    fn a_revision_is_of_a_text_above_it_and_older_than_it() {
        assert_eq!(
            faults_after(r#""First draft""#, &[(r#""memo""#, r#""done""#)]),
            [
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": a revision of done, which is no text of its row's type"#
            ]
        );

        assert_eq!(
            faults_after(r#""First draft""#, &[(r#""rev":1"#, r#""rev":0"#)]),
            [
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": a revision of memo at rev 0, outside 1 to below 2, where it was superseded"#
            ]
        );

        assert_eq!(
            faults_after(r#""First draft""#, &[(r#""rev":1"#, r#""rev":2"#)]),
            [
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": a revision of memo at rev 2, outside 1 to below 2, where it was superseded"#
            ]
        );

        assert_eq!(
            faults_after(
                r#""First draft""#,
                &[("First draft", "A first draft, one byte past the fortieth")]
            ),
            [
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": x.memo: longer than 40 bytes"#
            ]
        );
    }

    #[test]
    fn a_revision_under_a_blank_text_that_forgets_is_refused() {
        let faults_under = |page: &str| {
            let mut entries = changed(r#""First draft""#, &[(r#""memo""#, r#""diary""#)]);
            let diary = format!(r#""x":{{"diary":{{"merged":false,"rev":2,"text":"{page}"}},"#);
            entries[3] = entries[3].replace(r#""x":{"#, &diary);

            faults(&hashed(&summed(&entries)))
        };

        assert_eq!(faults_under("Second draft"), Vec::<String>::new());
        assert_eq!(
            faults_under(" "),
            [
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": a revision of diary at rev 1, whose text is blank and forgot its older versions"#
            ]
        );
    }

    // The import's clock stands at 10,000 ms; an entry of the form before the time was told is refused whole.
    #[test]
    fn a_revision_tells_when_its_text_was_replaced_at_the_latest_now() {
        let replaced_now = [(r#""archivedAt":2000"#, r#""archivedAt":10000"#)];
        assert_eq!(
            faults_after(r#""First draft""#, &replaced_now),
            Vec::<String>::new()
        );

        let replaced_later = [(r#""archivedAt":2000"#, r#""archivedAt":10001"#)];
        assert_eq!(
            faults_after(r#""First draft""#, &replaced_later),
            [
                r#"line 5, acct:Jane Doe/overlay/b_00000001, mark "big-task": a revision replaced at 10001, after the import's own clock, 10000"#
            ]
        );

        let untold = [(r#""archivedAt":2000,"#, "")];
        assert_eq!(
            faults_after(r#""First draft""#, &untold),
            ["line 5, acct:Jane Doe/overlay/b_00000001: missing member archivedAt"]
        );
    }

    #[test]
    fn a_tree_lives_and_dies_with_its_record_and_its_overlays_with_it() {
        assert_eq!(
            faults_after(
                r#""b_00000001","life""#,
                &[
                    (r#""f":{"parent":[null,"1000:0:srv"]},"#, ""),
                    (r#""alive""#, r#""dead""#)
                ]
            ),
            ["line 14, tree:b_00000001: the tree is alive, and its record is dead"]
        );

        assert_eq!(
            faults_after(r#""b_00000002","life""#, &[(r#""dead""#, r#""alive""#)]),
            ["line 19, tree:b_00000002: the tree is purged, and its record is alive"]
        );

        assert_eq!(
            faults_after(r#""b_00000001","life""#, &[("b_00000001", "b_00000000")]),
            [
                "line 14, tree:b_00000001: acct:John Doe/probe holds no record of this tree",
                r#"line 7, acct:John Doe/probe, board "b_00000000": alive, and its tree's scope is missing"#
            ]
        );

        assert_eq!(
            faults_after("acct:Jane Doe/overlay", &[("b_00000001", "b_00000003")]),
            ["line 3, acct:Jane Doe/overlay/b_00000003: its tree's scope is missing"]
        );

        assert_eq!(
            faults_after("acct:Jane Doe/overlay", &[("b_00000001", "b_00000002")]),
            [
                "line 3, acct:Jane Doe/overlay/b_00000002: the overlay is alive, and its tree dead since 3000"
            ]
        );

        assert_eq!(
            faults_after(
                "acct:Jane Doe/overlay",
                &[
                    (r#""digest""#, r#""deadAt":3000,"digest""#),
                    (r#""alive""#, r#""dead""#)
                ]
            ),
            [
                "line 3, acct:Jane Doe/overlay/b_00000001: the overlay is dead since 3000, and its tree alive"
            ]
        );

        assert_eq!(
            faults_after(
                "acct:Jane Doe/overlay",
                &[
                    ("b_00000001", "b_00000002"),
                    (r#""digest""#, r#""deadAt":3001,"digest""#),
                    (r#""alive""#, r#""dead""#)
                ]
            ),
            [
                "line 3, acct:Jane Doe/overlay/b_00000002: the overlay is dead since 3001, and its tree dead since 3000"
            ]
        );
    }

    #[test]
    fn a_dead_scope_holds_no_row_written_after_its_death() {
        let mut dead_overlay = changed(
            "acct:Jane Doe/overlay",
            &[
                ("b_00000001", "b_00000002"),
                (r#""rows":1"#, r#""rows":2"#),
                (r#""digest""#, r#""deadAt":3000,"digest""#),
                (r#""alive""#, r#""dead""#),
            ],
        );
        let older = r#"{"row":{"f":{"done":[true,"2000:0:r_aaaaaaaaaaaa"]},"id":"small-task","rc":1000,"ru":2000,"seq":1,"t":"mark"}}"#;
        dead_overlay.insert(5, older.into());

        let mut written_at = [303_000, 303_001].map(|_| dead_overlay.clone());
        written_at[0][3] = dead_overlay[3].replace(r#""ru":2000"#, r#""ru":303000"#);
        written_at[1][3] = dead_overlay[3].replace(r#""ru":2000"#, r#""ru":303001"#);

        let refused = written_at.map(|entries| faults(&hashed(&summed(&entries))));

        assert_eq!(
            refused,
            [
                vec![],
                vec![
                    "line 3, acct:Jane Doe/overlay/b_00000002: its deadAt is 3000, before the ru of a row it holds, 303001, by more than clocks differ"
                ]
            ]
        );
    }

    #[test]
    fn an_import_is_refused_with_any_of_its_lines_missing_doubled_or_moved_down() {
        let whole = whole_import();

        let mut taken = Vec::new();
        for at in 0..whole.len() {
            let mut missing = whole.clone();
            missing.remove(at);
            if faults(&hashed(&summed(&missing))).is_empty() {
                taken.push(format!("missing {}", whole[at]));
            }

            let mut doubled = whole.clone();
            doubled.insert(at, whole[at].clone());
            if faults(&hashed(&summed(&doubled))).is_empty() {
                taken.push(format!("doubled {}", whole[at]));
            }

            let mut moved = whole.clone();
            moved.swap(at, (at + 1) % whole.len());
            if faults(&hashed(&summed(&moved))).is_empty() {
                taken.push(format!("moved {}", whole[at]));
            }
        }

        assert_eq!(taken, Vec::<String>::new());
    }

    #[test]
    fn a_misplaced_line_is_named_with_what_it_stands_after() {
        let whole = whole_import();

        let mut late_account = whole.clone();
        let account = late_account.remove(1);
        late_account.insert(2, account);
        assert_eq!(
            faults(&hashed(&summed(&late_account))),
            [
                "line 3, acct:Jane Doe/overlay/b_00000001: stands after a scope, where none of its kind does"
            ]
        );

        let mut early_row = whole.clone();
        let row = early_row.remove(3);
        early_row.insert(2, row);
        assert_eq!(
            faults(&hashed(&summed(&early_row))),
            [
                "line 3: stands before any scope",
                "line 5, acct:Jane Doe/overlay/b_00000001: a revision without its row before it",
                "line 4, acct:Jane Doe/overlay/b_00000001: 1 rows told, 0 read"
            ]
        );

        let mut early_revision = whole.clone();
        early_revision.swap(3, 4);
        assert_eq!(
            faults(&hashed(&summed(&early_revision))),
            ["line 4, acct:Jane Doe/overlay/b_00000001: a revision without its row before it"]
        );

        let mut early_totals = whole.clone();
        early_totals.swap(18, 19);
        assert_eq!(
            faults(&hashed(&summed(&early_totals))),
            [
                "line 20: stands after the totals, where none of its kind does",
                "line 20: 4 scopes told, 3 read"
            ]
        );

        let mut no_totals = whole.clone();
        no_totals.pop();
        assert_eq!(
            faults(&hashed(&summed(&no_totals))),
            ["line 19, tree:b_00000002: the import ends without its totals"]
        );

        let mut doubled = whole.clone();
        doubled.insert(5, whole[4].clone());
        assert_eq!(
            faults(&hashed(&summed(&doubled))),
            [
                r#"line 6, acct:Jane Doe/overlay/b_00000001, mark "big-task": stands after memo at rev 1, which it equals or comes before"#,
                "line 3, acct:Jane Doe/overlay/b_00000001: 1 revisions told, 2 read"
            ]
        );

        // A spent id told twice and counted twice, and a scope that holds nothing.
        let mut doubled_id = changed(
            r#""key":"acct:John Doe/probe""#,
            &[(r#""spent":1"#, r#""spent":2"#)],
        );
        doubled_id.insert(10, whole[9].clone());
        assert_eq!(
            faults(&hashed(&summed(&doubled_id))),
            [
                r#"line 11, acct:John Doe/probe, card "card0002": stands after card "card0002", which it equals or comes before"#
            ]
        );

        let mut doubled_scope = whole.clone();
        doubled_scope.insert(18, whole[18].clone());
        doubled_scope[20] = whole[19].replace(r#""scopes":4"#, r#""scopes":5"#);
        assert_eq!(
            faults(&hashed(&summed(&doubled_scope))),
            [
                "line 20, tree:b_00000002: stands after tree:b_00000002, which it equals or comes before"
            ]
        );
    }

    #[test]
    fn a_global_id_is_held_by_one_scope() {
        let mut entries = whole_import();
        let scope =
            entries[5].replace("John Doe", "Jane Doe").replace(r#""rows":6"#, r#""rows":0"#);
        let scope = scope.replace(r#"{"card":1}"#, "{}");
        let spent = entries[9].clone();
        entries.splice(5..5, [scope, spent]);
        let end = entries.pop().unwrap();
        entries.push(end.replace(r#""scopes":4"#, r#""scopes":5"#));

        assert_eq!(
            faults(&hashed(&summed(&entries))),
            [
                r#"line 12, acct:John Doe/probe, card "card0002": its id is one acct:Jane Doe/probe holds too"#
            ]
        );
    }

    #[test]
    fn a_record_is_no_larger_than_an_admission_lets_it_grow() {
        let key = "a".repeat(1_048_576);
        let ord = format!(r#""ord":["{key}","4000:0:r_aaaaaaaaaaaa"],"size""#);

        let faults = faults_after(r#""card0001""#, &[(r#""size""#, &ord)]);

        assert_eq!(
            faults,
            [
                r#"line 9, acct:John Doe/probe, card "card0001": 1048866 bytes, past the record's 1048576"#
            ]
        );

        // An admission numbers a record after it measured it: one that fills the bound without its serial.
        let noted = |length| {
            let note = format!(
                r#""note":["{}","8000:0:r_aaaaaaaaaaaa"],"runId""#,
                "a".repeat(length)
            );
            faults_after(r#""lap00001","life""#, &[(r#""runId""#, &note)])
        };
        let undeclared = r#"line 12, acct:John Doe/probe, lap "lap00001": f: holds a field the registry neither declares nor has retired"#;
        assert_eq!(noted(1_048_326), [undeclared]);
        assert_eq!(
            noted(1_048_327),
            [
                r#"line 12, acct:John Doe/probe, lap "lap00001": 1048577 bytes, past the record's 1048576"#,
                undeclared
            ]
        );
    }

    // A line that cannot be read is one fault, and what its neighbours would say of it is none.
    #[test]
    fn a_line_altered_after_it_was_written_is_the_only_fault() {
        let input = hashed(&summed(&whole_import()));

        assert_eq!(
            faults(&input.replacen(r#""id":"Jane Doe""#, r#""id":"Jake Doe""#, 1)),
            [
                "line 1: its text hashes to d493b40db119dc462a62f722f52a5e8e195056f6402a41564532a894412bb66b, not to the hash before it"
            ]
        );
        assert_eq!(
            faults(&input.replacen(r#""counters":{"card":1}"#, r#""counters":{"card":2}"#, 1)),
            [
                "line 6: its text hashes to 8c61f381dee10442791f66d39408780cf0831afbe6ef6c60e46fc8b7f4abf5d0, not to the hash before it"
            ]
        );
        assert_eq!(
            faults(&input.replacen(r#""startedAt":[7000"#, r#""startedAt":[7001"#, 1)),
            [
                r#"line 13, acct:John Doe/probe, run "run00001": its text hashes to 9a73f121452e1b5a6bf7b7ca5a3cdcb742e5e1ea2c4ccc004e8a49ba3d0b49e4, not to the hash before it"#
            ]
        );
        assert_eq!(
            faults(&input.replacen("First draft", "Final draft", 1)),
            [
                "line 5, acct:Jane Doe/overlay/b_00000001: its text hashes to 5fb50a1fce6d657c20724a26720ff581a3ea7753779000790fee211162d08005, not to the hash before it"
            ]
        );
        assert_eq!(
            faults(&input.replacen(r#""scopes":4"#, r#""scopes":3"#, 1)),
            [
                "line 20, tree:b_00000002: its text hashes to 27847907d36121fc4d2ebff1fc5551d66a2d1eb5cdefa079743a995e17dcd0d9, not to the hash before it",
            ]
        );
    }

    #[test]
    fn the_first_hundred_faults_are_told_and_the_line_it_stopped_at() {
        let registry = probe();
        let mut checks =
            ImportChecks::new(&registry, EpochMs::new(10_000).unwrap(), BTreeMap::new());
        // The hundredth line breaks two rules: a product's scope is dead, and its clock past now.
        let dead_product = changed(
            "acct:John Doe/probe",
            &[
                (r#""clock":1000"#, r#""clock":9000000"#),
                (r#""digest""#, r#""deadAt":3000,"digest""#),
                (r#""alive""#, r#""dead""#),
            ],
        );
        let input = "no entry\n".repeat(99) + &hashed(&summed(&dead_product[5..6])) + "no entry\n";
        let mut input = BufReader::new(input.as_bytes());
        let mut lines = ImportLines::new(&mut input);

        while !checks.is_full() {
            let line = lines.read().unwrap().unwrap();
            checks.read(&line);
        }
        let refusal = checks.finish().unwrap_err();

        assert_eq!(
            (refusal.faults().len(), refusal.stopped_at()),
            (100, Some(100))
        );
        assert_eq!(
            refusal.faults()[99].to_string(),
            "line 100, acct:John Doe/probe: its clock is at 9000000, past now, 10000, by more than clocks differ"
        );
    }
}
