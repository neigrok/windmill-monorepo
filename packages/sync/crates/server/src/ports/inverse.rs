use std::collections::BTreeSet;
use std::future::Future;

use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, CommandId, RecordId, RecordKey, ScopeKey, ScopePlace, ScopeRef};
use sync_core::json::Json;
use sync_core::record::ObjectMembers;
use sync_core::seq::Seq;
use sync_core::versions::{Footprint, Slot, SlotVersion};

use crate::errors::{BindingError, RuleError};
use crate::ports::product::{
    CommandDelta, Declared, Discovery, Effects, IntentView, Locked, ResolvedPart, WriteEntry,
};
use crate::ports::store::{ExpectedEpoch, RowAddress};

// The engine alone reads the evidence; the product names what it must prove and what the call writes while it holds.
pub trait Inverses<T>: Send + Sync {
    // Step 8: the scopes the call writes. Those its evidence names are the engine's to declare.
    fn declare<D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send;

    // Whether the evidence names everything the call undoes. One that does not is `invalid`.
    fn proves(&self, call: &InverseCall<'_>) -> bool;

    // What the call writes, asked only while every condition of its evidence holds.
    fn undo<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> impl Future<Output = Result<Undo, RuleError>> + Send;
}

// For a product declaring no inverse; a registry that declares one is refused, so no call reaches it unbound.
pub struct NoInverses(RegistryFingerprint);

impl NoInverses {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        match registry.commands().iter().find(|command| command.inverse()) {
            Some(unbound) => Err(BindingError::UnboundCommand(unbound.name().into())),
            None => Ok(Self(registry.fingerprint())),
        }
    }
}

impl ResolvedPart for NoInverses {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.0)
    }
}

impl<T> Inverses<T> for NoInverses {
    async fn declare<D: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        unreachable!("the registry declares no inverse")
    }

    fn proves(&self, _call: &InverseCall<'_>) -> bool {
        unreachable!("the registry declares no inverse")
    }

    async fn undo<L: Locked<T>>(
        &self,
        _call: &InverseCall<'_>,
        _locked: &mut L,
    ) -> Result<Undo, RuleError> {
        unreachable!("the registry declares no inverse")
    }
}

// An inverse as an intent calls it: its arguments without the evidence, and the evidence beside them.
#[derive(Clone, Copy, Debug)]
pub struct InverseCall<'c> {
    intent: IntentView<'c>,
    command: CommandId,
    args: &'c Json,
    evidence: &'c Evidence,
}

impl<'c> InverseCall<'c> {
    pub fn new(
        intent: IntentView<'c>,
        command: CommandId,
        args: &'c Json,
        evidence: &'c Evidence,
    ) -> Self {
        Self {
            intent,
            command,
            args,
            evidence,
        }
    }

    pub fn intent(&self) -> &IntentView<'c> {
        &self.intent
    }

    pub fn command(&self) -> CommandId {
        self.command
    }

    pub fn args(&self) -> &'c Json {
        self.args
    }

    pub fn evidence(&self) -> &'c Evidence {
        self.evidence
    }
}

// What an inverse does: the whole effect, or nothing, for a condition of the product's own.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    Applied {
        effects: Effects<CommandDelta>,
        write: Vec<WriteEntry>,
    },
    Skipped(SkipCode),
}

// Why an operation of a restore, or an inverse, wrote nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipCode {
    EpochChanged,
    VersionChanged,
    RecordDead,
    RecordChanged,
    RecordPresent,
    ScopeChanged,
}

impl SkipCode {
    pub fn name(self) -> &'static str {
        match self {
            Self::EpochChanged => "epoch-changed",
            Self::VersionChanged => "version-changed",
            Self::RecordDead => "record-dead",
            Self::RecordChanged => "record-changed",
            Self::RecordPresent => "record-present",
            Self::ScopeChanged => "scope-changed",
        }
    }
}

// What a client's receipts prove of the act an inverse undoes, typed at step 2; the engine says whether it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    expected_epoch: ExpectedEpoch,
    owned_fields: Vec<(RowAddress, SlotVersion)>,
    created_records: Vec<(RowAddress, Footprint)>,
    created_scopes: Vec<(ScopeKey, Seq)>,
    overlays: Vec<ScopeKey>,
}

impl Evidence {
    const MEMBERS: [&str; 4] = [
        "expectedEpoch",
        "ownedFields",
        "unchangedCreatedRecords",
        "unchangedCreatedScopes",
    ];

    pub fn parse(registry: &Registry, caller: &AccountId, evidence: &Json) -> Option<Self> {
        let members = ObjectMembers::new(evidence, &Self::MEMBERS).ok()?;
        let expected_epoch = ExpectedEpoch::parse(members.get("expectedEpoch")?)?;

        let mut owned_fields = Vec::new();
        for owned in members.get("ownedFields")?.as_array()? {
            let owned = ObjectMembers::new(owned, &["target", "version"]).ok()?;
            let target = ObjectMembers::new(owned.get("target")?, &["id", "scope", "slot", "t"]);
            let target = target.ok()?;

            let address = Self::parse_address(registry, caller, &target)?;
            let version = SlotVersion::parse(target.get("slot")?, owned.get("version")?)?;
            owned_fields.push((address, version));
        }

        let mut created_records = Vec::new();
        for created in members.get("unchangedCreatedRecords")?.as_array()? {
            let created = ObjectMembers::new(created, &["footprint", "record", "rowSeq"]).ok()?;
            let record = ObjectMembers::new(created.get("record")?, &["id", "scope", "t"]).ok()?;

            let address = Self::parse_address(registry, caller, &record)?;
            let type_decl = registry.type_decl_by_id(address.key().type_id());
            let row_seq = created.get("rowSeq")?;
            let footprint = Footprint::parse(type_decl, row_seq, created.get("footprint")?)?;
            created_records.push((address, footprint));
        }

        let mut created_scopes = Vec::new();
        let mut overlays = Vec::new();
        for created in members.get("unchangedCreatedScopes")?.as_array()? {
            let created = ObjectMembers::new(created, &["scope", "seq"]).ok()?;
            let scope = ScopeRef::new(created.get("scope")?.as_str()?).ok()?;
            registry.scope_kind(&scope)?;

            let scope = ScopeKey::new(&scope, Some(caller)).ok()?;
            match scope.place() {
                ScopePlace::Product { .. } => return None,
                ScopePlace::Tree(tree) => overlays.push(ScopeKey::named(&ScopePlace::Overlay {
                    account: caller.clone(),
                    tree,
                })),
                ScopePlace::Overlay { .. } => {}
            }
            created_scopes.push((scope, Seq::parse(created.get("seq")?)?));
        }

        Some(Self {
            expected_epoch,
            owned_fields,
            created_records,
            created_scopes,
            overlays,
        })
    }

    // `{scope, t, id}`: a record in a scope of its type's kind, as the caller names that scope.
    pub fn parse_address(
        registry: &Registry,
        caller: &AccountId,
        address: &ObjectMembers<'_>,
    ) -> Option<RowAddress> {
        let scope = ScopeRef::new(address.get("scope")?.as_str()?).ok()?;
        let type_decl = registry.type_decl(address.get("t")?.as_str()?)?;
        if registry.scope_kind(&scope)? != type_decl.scope() {
            return None;
        }

        let id = address.get("id")?;
        registry.check_id(type_decl, id).ok()?;
        let key = RecordKey::new(type_decl.id(), RecordId::new(id).ok()?);
        Some(RowAddress::new(
            ScopeKey::new(&scope, Some(caller)).ok()?,
            key,
        ))
    }

    pub fn expected_epoch(&self) -> &ExpectedEpoch {
        &self.expected_epoch
    }

    pub fn owned_fields(&self) -> &[(RowAddress, SlotVersion)] {
        &self.owned_fields
    }

    pub fn created_records(&self) -> &[(RowAddress, Footprint)] {
        &self.created_records
    }

    pub fn created_scopes(&self) -> &[(ScopeKey, Seq)] {
        &self.created_scopes
    }

    // Whether it names the slot as one its act wrote last.
    pub fn owns(&self, address: &RowAddress, slot: &Slot) -> bool {
        self.owned_fields.iter().any(|(owned, version)| owned == address && version.slot() == *slot)
    }

    // Whether it names the record as one its act created.
    pub fn covers_record(&self, address: &RowAddress) -> bool {
        self.created_records.iter().any(|(created, _)| created == address)
    }

    // Whether it names the scope as one its act created.
    pub fn covers_scope(&self, scope: &ScopeKey) -> bool {
        self.created_scopes.iter().any(|(created, _)| created == scope)
    }

    // Every record its conditions read, each once.
    pub fn addresses(&self) -> Vec<RowAddress> {
        let owned = self.owned_fields.iter().map(|(address, _)| address);
        let created = self.created_records.iter().map(|(address, _)| address);
        let addresses: BTreeSet<&RowAddress> = owned.chain(created).collect();
        addresses.into_iter().cloned().collect()
    }

    // Every scope its conditions read, once, and the caller's overlay of each tree it created.
    pub fn scopes(&self) -> BTreeSet<ScopeKey> {
        let records = self.addresses().into_iter().map(|address| address.scope().clone());
        let created = self.created_scopes.iter().map(|(scope, _)| scope.clone());
        records.chain(created).chain(self.overlays.iter().cloned()).collect()
    }

    // Each tree it names as created, which the call may kill.
    pub fn created_trees(&self) -> BTreeSet<ScopeKey> {
        let created = self.created_scopes.iter().map(|(scope, _)| scope);
        let trees = created.filter(|scope| match scope.place() {
            ScopePlace::Tree(_) => true,
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        });
        trees.cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_product_binds_no_inverse_only_where_its_registry_declares_none_and_answers_that_registry()
    {
        let documents = [
            include_bytes!("../../../../../api-contract/sync/probe.registry.json").as_slice(),
            include_bytes!("../../../../../api-contract/roadmap/sync/roadmap.registry.json")
                .as_slice(),
            include_bytes!("../../../../../api-contract/gym/sync/gym.registry.json").as_slice(),
        ];

        let bound = documents.map(|document| {
            let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
            NoInverses::new(&registry).map(|inverses| inverses.registry_fingerprint())
        });

        let gym = Registry::load(&Json::parse(documents[2]).unwrap()).unwrap();
        assert_eq!(
            bound,
            [
                Err(BindingError::UnboundCommand("probe.unbranch".into())),
                Err(BindingError::UnboundCommand(
                    "roadmap.redoCreateSubtree".into()
                )),
                Ok(Some(gym.fingerprint())),
            ]
        );
    }

    #[test]
    fn evidence_names_records_and_scopes_as_its_caller_does_and_answers_for_what_it_names_alone() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let parsed = |epoch: &str, field: &str, record: &str, scope: &str| {
            let evidence = format!(
                r#"{{"expectedEpoch": "{epoch}",
                    "ownedFields": [{{"target": {{{field}, "slot": {{"kind": "field", "name": "title"}}}},
                        "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}],
                    "unchangedCreatedRecords": [{{"record": {{{record}}}, "rowSeq": 1, "footprint": [
                        {{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "{scope}", "seq": 1}}]}}"#
            );
            Evidence::parse(&registry, &john, &Json::parse(evidence.as_bytes()).unwrap())
        };
        let meta = r#""scope": "tree/b_00000001", "t": "meta", "id": "meta""#;
        let board = r#""scope": "self/probe", "t": "board", "id": "b_00000002""#;

        let refused = [
            parsed("", meta, board, "tree/b_00000002"),
            parsed(
                "ep-1",
                &meta.replace("tree/b_00000001", "self/probe"),
                board,
                "tree/b_00000002",
            ),
            parsed(
                "ep-1",
                &meta.replace(r#""id": "meta""#, r#""id": "title""#),
                board,
                "tree/b_00000002",
            ),
            parsed(
                "ep-1",
                meta,
                &board.replace("b_00000002", "board"),
                "tree/b_00000002",
            ),
            parsed("ep-1", meta, board, "self/probe"),
            parsed("ep-1", meta, board, "tree/board"),
        ];
        assert_eq!(refused, [const { None }; 6]);

        let evidence = parsed("ep-1", meta, board, "self/overlay/b_00000002").unwrap();
        let address = |scope: &str, type_name: &str, id: &str| {
            let scope = ScopeKey::new(&ScopeRef::new(scope).unwrap(), Some(&john)).unwrap();
            let type_id = registry.type_decl(type_name).unwrap().id();
            RowAddress::new(scope, RecordKey::new(type_id, RecordId::named(id)))
        };
        let meta = address("tree/b_00000001", "meta", "meta");
        let other_meta = address("tree/b_00000002", "meta", "meta");
        let board = address("self/probe", "board", "b_00000002");
        let title = Slot::Field("title".into());
        let overlay = address("self/overlay/b_00000002", "mark", "oak");
        assert_eq!(
            [
                evidence.owns(&meta, &title),
                evidence.owns(&meta, &Slot::Field("visibility".into())),
                evidence.owns(&other_meta, &title),
            ],
            [true, false, false]
        );
        assert_eq!(
            [&board, &meta].map(|record| evidence.covers_record(record)),
            [true, false]
        );
        assert_eq!(
            [&overlay, &meta].map(|record| evidence.covers_scope(record.scope())),
            [true, false]
        );
        assert_eq!(evidence.addresses(), [board.clone(), meta.clone()]);
        assert_eq!(
            evidence.scopes().iter().map(ScopeKey::as_str).collect::<Vec<&str>>(),
            [
                "acct:John Doe/overlay/b_00000002",
                "acct:John Doe/probe",
                "tree:b_00000001"
            ]
        );
    }
}
