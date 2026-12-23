use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, PayloadDigest};
use sync_core::id::{
    AccountId, AccountName, RecordId, RecordKey, ReplicaId, RequestId, ScopeKey, ScopePlace, TreeId,
};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::record::{Part, Record};
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, NameOrder, Seq};
use sync_server::ports::product::Change;
use sync_server::ports::store::{
    Account, Batch, Epoch, Replica, Request, RequestKey, RequestPart, RequestState, ResultKey,
    Revision, RevisionKey, RowAddress, RowState, RowWrite, ScopeHead, ScopeState, Store, Stored,
    StoredResult, StoredRow, TextField,
};

use crate::errors::{StateError, StateFault};
use crate::store::MemoryStore;
use crate::tables::{AccountTable, Tables};

// A product's tables as a server state's `product` section: seeded from it, written back.
pub trait ProductSection: Clone + Send + Sync + 'static {
    // The section's own tables and the product's projection of its rows, each a change from nothing.
    fn seeded(
        section: StateObject<'_>,
        registry: &Registry,
        rows: &[Change],
    ) -> Result<Self, StateError>;

    fn section(&self) -> Object;
}

// A product section kept as the state wrote it, for a product whose tables are not built here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptSection {
    section: Object,
}

impl ProductSection for KeptSection {
    fn seeded(
        section: StateObject<'_>,
        _registry: &Registry,
        _rows: &[Change],
    ) -> Result<Self, StateError> {
        Ok(Self {
            section: section.members(),
        })
    }

    fn section(&self) -> Object {
        self.section.clone()
    }
}

// A server state as the corpus writes it: the store's tables and the engine's clock.
pub struct ServerState<P> {
    store: MemoryStore<P>,
    clock: ServerClock,
}

impl<P: ProductSection> ServerState<P> {
    pub const MEMBERS: [&str; 11] = [
        "epoch",
        "clock",
        "accounts",
        "scopes",
        "rows",
        "spent",
        "revisions",
        "replicas",
        "results",
        "requests",
        "product",
    ];
    pub const SCOPE_MEMBERS: [&str; 8] = [
        "kind",
        "owner",
        "state",
        "seq",
        "counters",
        "digest",
        "governedBy",
        "deadAt",
    ];
    pub const SPENT_MEMBERS: [&str; 5] = ["t", "id", "born", "lifeStamp", "seq"];
    pub const REVISION_MEMBERS: [&str; 5] = ["t", "id", "field", "rev", "text"];
    pub const RESULT_MEMBERS: [&str; 4] = ["n", "digest", "result", "faults"];
    pub const REQUEST_MEMBERS: [&str; 6] = [
        "requestId",
        "digest",
        "state",
        "startedAt",
        "parts",
        "result",
    ];

    pub fn new(store: MemoryStore<P>, clock: ServerClock) -> Self {
        Self { store, clock }
    }

    pub fn store(&self) -> &MemoryStore<P> {
        &self.store
    }

    pub fn into_store(self) -> MemoryStore<P> {
        self.store
    }

    pub fn clock(&self) -> &ServerClock {
        &self.clock
    }

    // The scopes go in last, once their rows say which trees are open and where the clock stands.
    pub fn seeded(state: &Json, registry: Arc<Registry>) -> Result<Self, StateError> {
        let state = StateObject::new("state", state)?.only(&Self::MEMBERS)?;
        let epoch = Epoch::new(state.string("epoch")?)
            .map_err(|error| StateError::new(&state.at("epoch"), StateFault::Epoch(error)))?;
        let clock = Self::decode_clock(state.object("clock")?)?;
        let accounts = Self::decode_accounts(&state.section("accounts")?)?;

        let mut batch = Batch::new();
        Self::decode_rows(&state.section("rows")?, &registry, &mut batch)?;
        Self::decode_spent(&state.section("spent")?, &registry, &mut batch)?;
        Self::decode_revisions(&state.section("revisions")?, &registry, &mut batch)?;
        Self::decode_replicas(&state.section("replicas")?, &mut batch)?;
        Self::decode_results(&state.section("results")?, &mut batch)?;
        Self::decode_requests(&state.section("requests")?, &mut batch)?;

        let mut heads = Self::decode_scopes(&state.section("scopes")?, &registry)?;
        let mut rows = Vec::new();
        for write in batch.rows().values() {
            let stored = write.stored_row();
            let scope = stored.address().scope();
            let section = match stored.state() {
                RowState::Present { .. } | RowState::Dead { .. } => "rows",
                RowState::Spent => "spent",
            };
            let place = format!("state.{section}.{scope}");
            let Some(head) = heads.remove(scope) else {
                return Err(StateError::new(
                    &place,
                    StateFault::HeadlessRows(scope.clone()),
                ));
            };

            let head = Self::head_after(head, stored, &registry, &place)?;
            heads.insert(head.key().clone(), head);

            let row = stored.row();
            let row = row.map_err(|fault| StateError::new(&place, StateFault::Store(fault)))?;
            rows.extend(row.map(|row| Change::new(scope.clone(), None, row, BTreeSet::new())));
        }
        for head in heads.into_values() {
            batch.put_scope(head);
        }

        let product = P::seeded(state.section("product")?, &registry, &rows)?;
        let mut tables = Tables::new(epoch, accounts, product);
        tables.apply(&batch);

        let store = MemoryStore::new(registry, tables)
            .map_err(|fault| StateError::new("state.rows", StateFault::Store(fault)))?;
        Ok(Self::new(store, clock))
    }

    // The state as the corpus writes one, in its canonical text.
    pub fn dump(&self) -> Result<Canonical, StateError> {
        Ok(Canonical::new(&self.to_json()?))
    }

    pub fn to_json(&self) -> Result<Json, StateError> {
        let tables = self.store.snapshot()?;
        let registry = self.store.registry();

        let mut sections = BTreeMap::new();
        sections.insert("epoch", Json::String(tables.meta().epoch().as_str().into()));
        sections.insert("clock", Self::clock_json(&self.clock));

        let accounts = tables.accounts().all().map(|account| {
            let name = BTreeMap::from([(Box::from("name"), Json::String(account.name().into()))]);
            (
                account.id().as_str().into(),
                Json::Object(Object::new(name)),
            )
        });
        sections.insert("accounts", Json::Object(Object::new(accounts.collect())));

        let scopes = tables
            .scopes()
            .all()
            .map(|head| (head.key().as_str().into(), Self::scope_json(head, registry)));
        sections.insert("scopes", Json::Object(Object::new(scopes.collect())));

        let mut rows = BTreeMap::new();
        let mut spent = BTreeMap::new();
        for scope in tables.rows().scope_keys() {
            let place = format!("state.rows.{scope}");
            let mut kept = Vec::new();
            let mut spent_ids = Vec::new();
            for write in tables.rows().scope(scope).into_iter().flat_map(|rows| rows.all()) {
                let stored = write.stored_row();
                match stored.state() {
                    RowState::Present { .. } | RowState::Dead { .. } => {
                        kept.push(Self::row_json(stored, &place)?);
                    }
                    RowState::Spent => spent_ids.push(Self::spent_json(stored, &place)?),
                }
            }

            if !kept.is_empty() {
                rows.insert(scope.as_str().into(), Json::Array(kept.into()));
            }
            if !spent_ids.is_empty() {
                spent.insert(scope.as_str().into(), Json::Array(spent_ids.into()));
            }
        }
        sections.insert("rows", Json::Object(Object::new(rows)));
        sections.insert("spent", Json::Object(Object::new(spent)));

        let mut revisions: BTreeMap<Box<str>, Vec<Json>> = BTreeMap::new();
        for revision in tables.revisions().all() {
            let scope = revision.key().field().row().scope().as_str();
            let revision =
                Self::revision_json(revision, registry, &format!("state.revisions.{scope}"))?;
            revisions.entry(scope.into()).or_default().push(revision);
        }
        let revisions =
            revisions.into_iter().map(|(scope, kept)| (scope, Json::Array(kept.into())));
        sections.insert("revisions", Json::Object(Object::new(revisions.collect())));

        let replicas = tables.replicas().all().map(|replica| {
            let members = BTreeMap::from([
                (
                    Box::from("account"),
                    Json::String(replica.account().as_str().into()),
                ),
                (
                    Box::from("lastN"),
                    Json::Number(Number::count(replica.last_n().get())),
                ),
            ]);
            (
                replica.id().as_str().into(),
                Json::Object(Object::new(members)),
            )
        });
        sections.insert("replicas", Json::Object(Object::new(replicas.collect())));

        let mut results: BTreeMap<Box<str>, Vec<Json>> = BTreeMap::new();
        for result in tables.results().all() {
            let replica = result.key().replica().as_str();
            results.entry(replica.into()).or_default().push(Self::result_json(result));
        }
        let results =
            results.into_iter().map(|(replica, kept)| (replica, Json::Array(kept.into())));
        sections.insert("results", Json::Object(Object::new(results.collect())));

        let mut requests: BTreeMap<Box<str>, Vec<Json>> = BTreeMap::new();
        for request in tables.requests().all() {
            let account = request.key().account().as_str();
            requests.entry(account.into()).or_default().push(Self::request_json(request));
        }
        let requests =
            requests.into_iter().map(|(account, kept)| (account, Json::Array(kept.into())));
        sections.insert("requests", Json::Object(Object::new(requests.collect())));

        sections.insert("product", Json::Object(tables.product().section()));

        let held = sections.into_iter().filter(|(_, section)| {
            section.as_object().is_none_or(|section| !section.members().is_empty())
        });
        let state = held.map(|(name, section)| (Box::from(name), section));
        Ok(Json::Object(Object::new(state.collect())))
    }

    pub fn decode_clock(clock: StateObject<'_>) -> Result<ServerClock, StateError> {
        let clock = clock.only(&["ms", "counter"])?;
        let ms = clock.count("ms")?;
        let counter = clock.count("counter")?;
        let Ok(counter) = u32::try_from(counter) else {
            let found = Json::Number(Number::count(counter));
            return Err(StateError::not_a(
                &clock.at("counter"),
                "a 32-bit counter",
                &found,
            ));
        };

        ServerClock::new(ms, counter).map_err(|error| clock.fault(StateFault::Stamp(error)))
    }

    pub fn clock_json(clock: &ServerClock) -> Json {
        let members = BTreeMap::from([
            (Box::from("ms"), Json::Number(Number::count(clock.ms()))),
            (
                Box::from("counter"),
                Json::Number(Number::count(u64::from(clock.counter()))),
            ),
        ]);
        Json::Object(Object::new(members))
    }

    pub fn decode_accounts(section: &StateObject<'_>) -> Result<AccountTable, StateError> {
        let mut accounts = AccountTable::default();
        for (id, account) in section.entries() {
            let account = StateObject::new(&section.at(id), account)?.only(&["name"])?;
            let id = AccountId::new(id).map_err(|error| account.fault(StateFault::Id(error)))?;
            let name = AccountName::new(account.string("name")?)
                .map_err(|error| account.fault(StateFault::AccountName(error)))?;
            accounts.insert(Account::new(id, name, NameOrder::ZERO));
        }

        Ok(accounts)
    }

    // Each scope's head by its kind: an account's scope is owned by the account its key names.
    pub fn decode_scopes(
        section: &StateObject<'_>,
        registry: &Registry,
    ) -> Result<BTreeMap<ScopeKey, ScopeHead>, StateError> {
        let mut heads = BTreeMap::new();
        for (key, scope) in section.entries() {
            let scope = StateObject::new(&section.at(key), scope)?.only(&Self::SCOPE_MEMBERS)?;
            let key = ScopeKey::parse(key).map_err(|error| scope.fault(StateFault::Id(error)))?;
            let place = key.place();

            let kind = scope.string("kind")?;
            if kind != place.kind_name() {
                let fault = StateFault::KindMismatch {
                    kind: kind.into(),
                    place: place.kind_name(),
                };
                return Err(scope.fault(fault));
            }

            let owner = AccountId::new(scope.string("owner")?)
                .map_err(|error| scope.fault(StateFault::Id(error)))?;
            if let Some(account) = place.account()
                && *account != owner
            {
                let account = account.clone();
                return Err(scope.fault(StateFault::Owner { owner, account }));
            }

            let governed_by = scope.get("governedBy").map(|_| scope.string("governedBy"));
            let governed_by = governed_by.transpose()?;
            let head = match (place, governed_by) {
                (ScopePlace::Product { account, product }, None) => {
                    ScopeHead::product(account, product)
                }
                (ScopePlace::Product { .. }, Some(governed_by)) => {
                    return Err(scope.fault(StateFault::GovernedProduct(governed_by.into())));
                }
                (ScopePlace::Overlay { account, tree }, Some(governed_by)) => {
                    let tree_key = ScopeKey::named(&ScopePlace::Tree(tree.clone()));
                    if governed_by != tree_key.as_str() {
                        let fault = StateFault::OverlayGovernor {
                            governed_by: governed_by.into(),
                            tree: tree_key,
                        };
                        return Err(scope.fault(fault));
                    }

                    ScopeHead::overlay(account, tree)
                }
                (ScopePlace::Tree(tree), Some(governed_by)) => {
                    Self::decode_tree(&scope, tree, owner, governed_by, registry)?
                }
                (ScopePlace::Overlay { .. } | ScopePlace::Tree(_), None) => {
                    return Err(scope.fault(StateFault::MissingMember("governedBy".into())));
                }
            };

            let digest = Digest::parse(scope.string("digest")?)
                .map_err(|error| scope.fault(StateFault::Digest(error)))?;
            let mut head = head.with_seq(scope.seq("seq")?).with_digest(digest);

            let counters = scope.object("counters")?;
            for (type_name, _) in counters.entries() {
                let Some(type_id) = registry.type_id(type_name) else {
                    return Err(counters.fault(StateFault::UndeclaredType(type_name.clone())));
                };
                head = head.with_counter(type_id, counters.count(type_name)?);
            }

            let dead_at = scope.get("deadAt").map(|_| scope.epoch_ms("deadAt")).transpose()?;
            let state = match (scope.string("state")?, dead_at) {
                ("alive", None) => ScopeState::Alive,
                ("dead", Some(at)) => ScopeState::Dead { at },
                ("purged", Some(at)) => ScopeState::Purged { at },
                ("alive", Some(_)) => {
                    return Err(scope.fault(StateFault::DeadAt { state: "alive" }));
                }
                ("dead", None) => return Err(scope.fault(StateFault::DeadAt { state: "dead" })),
                ("purged", None) => {
                    return Err(scope.fault(StateFault::DeadAt { state: "purged" }));
                }
                (_, _) => {
                    let found = scope.required("state")?;
                    return Err(StateError::not_a(
                        &scope.at("state"),
                        "alive, dead or purged",
                        found,
                    ));
                }
            };

            let head = head.with_state(state);
            heads.insert(head.key().clone(), head);
        }

        Ok(heads)
    }

    // A tree is governed by `<scope>#<governor>#<tree>`, a governing record bearing the tree's id.
    pub fn decode_tree(
        scope: &StateObject<'_>,
        tree: TreeId,
        owner: AccountId,
        governed_by: &str,
        registry: &Registry,
    ) -> Result<ScopeHead, StateError> {
        let refused = || {
            let fault = StateFault::TreeGovernor {
                governed_by: governed_by.into(),
                tree: tree.clone(),
            };
            scope.fault(fault)
        };

        let mut parts = governed_by.rsplitn(3, '#');
        let id = parts.next();
        let type_name = parts.next();
        let holder = parts.next();
        let Some(holder) = holder.filter(|_| id == Some(tree.as_str())) else {
            return Err(refused());
        };
        let Some(type_name) = type_name else {
            return Err(refused());
        };

        let Some(governor) = registry.type_decl(type_name) else {
            return Err(scope.fault(StateFault::UndeclaredType(type_name.into())));
        };
        if !governor.governs() {
            return Err(scope.fault(StateFault::NotAGovernor(type_name.into())));
        }

        let holder = ScopeKey::parse(holder).map_err(|error| scope.fault(StateFault::Id(error)))?;
        ScopeHead::tree(tree, owner, holder, governor.id())
            .map_err(|error| scope.fault(StateFault::Id(error)))
    }

    // A head after one of its rows: open as its opener row says, its clock past the row's srv stamps.
    pub fn head_after(
        head: ScopeHead,
        stored: &StoredRow,
        registry: &Registry,
        place: &str,
    ) -> Result<ScopeHead, StateError> {
        let stored =
            stored.stored().map_err(|fault| StateError::new(place, StateFault::Store(fault)))?;
        let record = match &stored {
            Stored::Row(row) => row.record(),
            Stored::Spent(spent) => spent.record(),
        };

        let opens = match head.key().place() {
            ScopePlace::Tree(_) => record.opens(registry),
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => None,
        };
        let head = match opens {
            Some(open) => head.with_open(open),
            None => head,
        };

        let Some(stamp) = record.latest_server_stamp() else {
            return Ok(head);
        };
        Ok(head.with_server_stamp(&stamp))
    }

    pub fn scope_json(head: &ScopeHead, registry: &Registry) -> Json {
        let counters = registry.types().iter().filter_map(|declared| {
            let counter = head.counters().get(&declared.id())?;
            Some((
                declared.name().into(),
                Json::Number(Number::count(*counter)),
            ))
        });

        let mut members = BTreeMap::from([
            (
                Box::from("kind"),
                Json::String(head.key().place().kind_name().into()),
            ),
            (
                Box::from("owner"),
                Json::String(head.owner().as_str().into()),
            ),
            (Box::from("state"), Json::String(head.state().name().into())),
            (
                Box::from("seq"),
                Json::Number(Number::count(head.seq().get())),
            ),
            (
                Box::from("counters"),
                Json::Object(Object::new(counters.collect())),
            ),
            (
                Box::from("digest"),
                Json::String(head.digest().to_string().into()),
            ),
        ]);

        match head.state() {
            ScopeState::Alive => {}
            ScopeState::Dead { at } | ScopeState::Purged { at } => {
                members.insert(Box::from("deadAt"), Json::Number(Number::count(at.get())));
            }
        }

        match head.key().place() {
            ScopePlace::Product { .. } => {}
            ScopePlace::Overlay { tree, .. } => {
                let tree = ScopeKey::named(&ScopePlace::Tree(tree));
                members.insert(Box::from("governedBy"), Json::String(tree.as_str().into()));
            }
            ScopePlace::Tree(tree) => {
                let Some(governor) = head.governor() else {
                    unreachable!("a tree's head is built with its governor");
                };
                let governor_type = governor.key().type_id();
                let declared =
                    registry.types().iter().find(|declared| declared.id() == governor_type);
                let Some(declared) = declared else {
                    unreachable!("a tree's governor is of a type the registry declares");
                };

                let governed_by =
                    format!("{}#{}#{}", governor.scope(), declared.name(), tree.as_str());
                members.insert(Box::from("governedBy"), Json::String(governed_by.into()));
            }
        }

        Json::Object(Object::new(members))
    }

    // Every row as stored; a dead row that does not revive keeps no body, so it may hold no field.
    pub fn decode_rows(
        section: &StateObject<'_>,
        registry: &Registry,
        batch: &mut Batch,
    ) -> Result<(), StateError> {
        for (key, rows) in section.entries() {
            let place = section.at(key);
            let scope = ScopeKey::parse(key)
                .map_err(|error| StateError::new(&place, StateFault::Id(error)))?;
            let Some(rows) = rows.as_array() else {
                return Err(StateError::not_a(&place, "a list of rows", rows));
            };

            for (index, row) in rows.iter().enumerate() {
                let place = format!("{place}[{index}]");
                let row = Row::decode(registry, row)
                    .map_err(|error| StateError::new(&place, StateFault::Record(error)))?;

                let record = row.record();
                let kept_by_body = record.is_alive() || row.type_decl().revivable();
                let holds_fields =
                    Part::ALL.iter().any(|part| !record.part_members(*part).is_empty());
                if !kept_by_body && holds_fields {
                    let fault = StateFault::DeadFields(row.type_decl().name().into());
                    return Err(StateError::new(&place, fault));
                }

                batch.put_row(RowWrite::new(scope.clone(), &row));
            }
        }

        Ok(())
    }

    // A present row whole, a dead row by its body, or thin with its rc and ru.
    pub fn row_json(stored: &StoredRow, place: &str) -> Result<Json, StateError> {
        let row = stored.row().map_err(|fault| StateError::new(place, StateFault::Store(fault)))?;
        let Some(row) = row else {
            unreachable!("a spent id is written to its own section");
        };
        let full_form = row.full_form();

        Json::parse(full_form.as_str().as_bytes())
            .map_err(|error| StateError::new(place, StateFault::NotJson(error)))
    }

    // A spent id, `{t, id, born?, lifeStamp, seq}`, is kept as the thin row it died in.
    pub fn decode_spent(
        section: &StateObject<'_>,
        registry: &Registry,
        batch: &mut Batch,
    ) -> Result<(), StateError> {
        for (key, spent) in section.entries() {
            let place = section.at(key);
            let scope = ScopeKey::parse(key)
                .map_err(|error| StateError::new(&place, StateFault::Id(error)))?;
            let Some(spent) = spent.as_array() else {
                return Err(StateError::not_a(&place, "a list of spent ids", spent));
            };

            for (index, entry) in spent.iter().enumerate() {
                let entry = StateObject::new(&format!("{place}[{index}]"), entry)?
                    .only(&Self::SPENT_MEMBERS)?;
                let type_name = entry.string("t")?;
                let Some(type_decl) = registry.type_decl(type_name) else {
                    return Err(entry.fault(StateFault::UndeclaredType(type_name.into())));
                };
                let id = RecordId::new(entry.required("id")?)
                    .map_err(|error| entry.fault(StateFault::Id(error)))?;
                let seq = entry.seq("seq")?;

                let life = [
                    Json::String("dead".into()),
                    entry.required("lifeStamp")?.clone(),
                ];
                let mut thin = BTreeMap::from([
                    (Box::from("t"), entry.required("t")?.clone()),
                    (Box::from("id"), entry.required("id")?.clone()),
                    (Box::from("life"), Json::Array(life.into())),
                    (Box::from("seq"), entry.required("seq")?.clone()),
                ]);
                if let Some(born) = entry.get("born") {
                    thin.insert(Box::from("born"), born.clone());
                }
                let thin = Json::Object(Object::new(thin));
                Record::decode(type_decl, &thin)
                    .map_err(|error| entry.fault(StateFault::Record(error)))?;

                let thin = Canonical::new(&thin);
                let type_decl = Arc::clone(type_decl);
                batch.put_row(RowWrite::spent(scope.clone(), type_decl, id, seq, thin));
            }
        }

        Ok(())
    }

    pub fn spent_json(stored: &StoredRow, place: &str) -> Result<Json, StateError> {
        let thin = Json::parse(stored.wire().as_str().as_bytes())
            .map_err(|error| StateError::new(place, StateFault::NotJson(error)))?;

        let mut members = BTreeMap::new();
        for name in ["t", "id", "born", "seq"] {
            if let Some(value) = thin.get(name) {
                members.insert(Box::from(name), value.clone());
            }
        }
        let life_stamp = thin.get("life").and_then(Json::as_array).and_then(|life| life.get(1));
        if let Some(life_stamp) = life_stamp {
            members.insert(Box::from("lifeStamp"), life_stamp.clone());
        }

        Ok(Json::Object(Object::new(members)))
    }

    // A superseded text head: `{t, id, field, rev, text}` and its archive metadata, whose `archivedAt` dates it.
    pub fn decode_revisions(
        section: &StateObject<'_>,
        registry: &Registry,
        batch: &mut Batch,
    ) -> Result<(), StateError> {
        for (key, revisions) in section.entries() {
            let place = section.at(key);
            let scope = ScopeKey::parse(key)
                .map_err(|error| StateError::new(&place, StateFault::Id(error)))?;
            let Some(revisions) = revisions.as_array() else {
                return Err(StateError::not_a(&place, "a list of revisions", revisions));
            };

            for (index, revision) in revisions.iter().enumerate() {
                let revision = StateObject::new(&format!("{place}[{index}]"), revision)?;
                let type_name = revision.string("t")?;
                let Some(type_decl) = registry.type_decl(type_name) else {
                    return Err(revision.fault(StateFault::UndeclaredType(type_name.into())));
                };
                let id = RecordId::new(revision.required("id")?)
                    .map_err(|error| revision.fault(StateFault::Id(error)))?;
                let field_name = revision.string("field")?;
                let Some(field) = type_decl.field(field_name) else {
                    return Err(revision.fault(StateFault::UndeclaredField(field_name.into())));
                };

                let archive = revision
                    .entries()
                    .iter()
                    .filter(|(name, _)| !Self::REVISION_MEMBERS.contains(&&**name));
                let archive = Object::new(archive.cloned().collect());
                let archived_at = match revision.get("archivedAt") {
                    Some(_) => revision.epoch_ms("archivedAt")?,
                    None => EpochMs::ZERO,
                };

                let row = RowAddress::new(scope.clone(), RecordKey::new(type_decl.id(), id));
                let key = RevisionKey::new(TextField::new(row, field.id()), revision.seq("rev")?);
                let text = revision.string("text")?;
                batch.keep_revision(Revision::new(key, text, archive, archived_at));
            }
        }

        Ok(())
    }

    pub fn revision_json(
        revision: &Revision,
        registry: &Registry,
        place: &str,
    ) -> Result<Json, StateError> {
        let field = revision.key().field();
        let key = field.row().key();
        let declared = registry.types().iter().find(|declared| declared.id() == key.type_id());
        let Some(declared) = declared else {
            unreachable!("a stored revision's type is the registry's own");
        };
        let Some(field_decl) = declared.field_by_id(field.field()) else {
            unreachable!("a stored revision's field is its type's own");
        };
        let id = Json::parse(key.id().canonical().as_str().as_bytes())
            .map_err(|error| StateError::new(place, StateFault::NotJson(error)))?;

        let mut members: BTreeMap<Box<str>, Json> =
            revision.archive().members().iter().cloned().collect();
        members.insert(Box::from("t"), Json::String(declared.name().into()));
        members.insert(Box::from("id"), id);
        members.insert(Box::from("field"), Json::String(field_decl.name().into()));
        members.insert(
            Box::from("rev"),
            Json::Number(Number::count(revision.key().rev().get())),
        );
        members.insert(Box::from("text"), Json::String(revision.text().into()));

        Ok(Json::Object(Object::new(members)))
    }

    pub fn decode_replicas(section: &StateObject<'_>, batch: &mut Batch) -> Result<(), StateError> {
        for (id, replica) in section.entries() {
            let replica =
                StateObject::new(&section.at(id), replica)?.only(&["account", "lastN"])?;
            let id = ReplicaId::new(id).map_err(|error| replica.fault(StateFault::Id(error)))?;
            let account = AccountId::new(replica.string("account")?)
                .map_err(|error| replica.fault(StateFault::Id(error)))?;
            let Some(last_n) = IntentNumber::new(replica.count("lastN")?) else {
                unreachable!("a safe count is an intent number");
            };

            batch.put_replica(Replica::new(id, account, EpochMs::ZERO).with_last_n(last_n));
        }

        Ok(())
    }

    pub fn decode_results(section: &StateObject<'_>, batch: &mut Batch) -> Result<(), StateError> {
        for (replica, results) in section.entries() {
            let place = section.at(replica);
            let replica = ReplicaId::new(replica)
                .map_err(|error| StateError::new(&place, StateFault::Id(error)))?;
            let Some(results) = results.as_array() else {
                return Err(StateError::not_a(&place, "a list of results", results));
            };

            for (index, result) in results.iter().enumerate() {
                let result = StateObject::new(&format!("{place}[{index}]"), result)?
                    .only(&Self::RESULT_MEMBERS)?;
                let Some(n) = IntentNumber::new(result.count("n")?) else {
                    unreachable!("a safe count is an intent number");
                };
                let digest = PayloadDigest::parse(result.string("digest")?)
                    .map_err(|error| result.fault(StateFault::Digest(error)))?;
                let answer = result.required("result")?;
                let answer = (*answer != Json::Null).then(|| answer.clone());

                let key = ResultKey::new(replica, n);
                batch.put_result(StoredResult::new(
                    key,
                    digest,
                    answer,
                    result.count("faults")?,
                ));
            }
        }

        Ok(())
    }

    pub fn result_json(result: &StoredResult) -> Json {
        let members = BTreeMap::from([
            (
                Box::from("n"),
                Json::Number(Number::count(result.key().n().get())),
            ),
            (
                Box::from("digest"),
                Json::String(result.digest().to_string().into()),
            ),
            (
                Box::from("result"),
                result.result().cloned().unwrap_or(Json::Null),
            ),
            (
                Box::from("faults"),
                Json::Number(Number::count(result.faults())),
            ),
        ]);
        Json::Object(Object::new(members))
    }

    pub fn decode_requests(section: &StateObject<'_>, batch: &mut Batch) -> Result<(), StateError> {
        for (account, requests) in section.entries() {
            let place = section.at(account);
            let account = AccountId::new(account)
                .map_err(|error| StateError::new(&place, StateFault::Id(error)))?;
            let Some(requests) = requests.as_array() else {
                return Err(StateError::not_a(&place, "a list of requests", requests));
            };

            for (index, request) in requests.iter().enumerate() {
                let request = StateObject::new(&format!("{place}[{index}]"), request)?
                    .only(&Self::REQUEST_MEMBERS)?;
                let id = RequestId::new(request.string("requestId")?)
                    .map_err(|error| request.fault(StateFault::Id(error)))?;
                let digest = PayloadDigest::parse(request.string("digest")?)
                    .map_err(|error| request.fault(StateFault::Digest(error)))?;
                let key = RequestKey::new(account.clone(), id);
                let mut stored = Request::new(key, digest, request.epoch_ms("startedAt")?);

                let parts = request.required("parts")?;
                let Some(parts) = parts.as_array() else {
                    return Err(StateError::not_a(
                        &request.at("parts"),
                        "a list of parts",
                        parts,
                    ));
                };
                for (index, part) in parts.iter().enumerate() {
                    let part =
                        StateObject::new(&format!("{}[{index}]", request.at("parts")), part)?
                            .only(&["k", "result"])?;
                    stored = stored.with_part(RequestPart::new(
                        part.count("k")?,
                        part.required("result")?.clone(),
                    ));
                }

                let stored = match (request.string("state")?, request.get("result")) {
                    ("running", None) => stored,
                    ("done", Some(result)) => stored.done(result.clone()),
                    (_, _) => {
                        let found = request.required("state")?;
                        return Err(StateError::not_a(
                            &request.at("state"),
                            "running without a result, or done with one",
                            found,
                        ));
                    }
                };

                batch.put_request(stored);
            }
        }

        Ok(())
    }

    pub fn request_json(request: &Request) -> Json {
        let parts = request.parts().iter().map(|part| {
            let members = BTreeMap::from([
                (Box::from("k"), Json::Number(Number::count(part.k()))),
                (Box::from("result"), part.result().clone()),
            ]);
            Json::Object(Object::new(members))
        });

        let mut members = BTreeMap::from([
            (
                Box::from("requestId"),
                Json::String(request.key().id().as_str().into()),
            ),
            (
                Box::from("digest"),
                Json::String(request.digest().to_string().into()),
            ),
            (
                Box::from("startedAt"),
                Json::Number(Number::count(request.started_at().get())),
            ),
            (Box::from("parts"), Json::Array(parts.collect())),
        ]);
        match request.state() {
            RequestState::Running => {
                members.insert(Box::from("state"), Json::String("running".into()));
            }
            RequestState::Done(result) => {
                members.insert(Box::from("state"), Json::String("done".into()));
                members.insert(Box::from("result"), result.clone());
            }
        }

        Json::Object(Object::new(members))
    }
}

// An object of a server state at its place, whose refusals name it; absent, it reads as empty.
pub struct StateObject<'j> {
    place: Box<str>,
    object: Option<&'j Object>,
}

impl<'j> StateObject<'j> {
    pub fn new(place: &str, value: &'j Json) -> Result<Self, StateError> {
        let Some(object) = value.as_object() else {
            return Err(StateError::not_a(place, "an object", value));
        };

        Ok(Self {
            place: place.into(),
            object: Some(object),
        })
    }

    // Refuses a member outside `names`.
    pub fn only(self, names: &[&str]) -> Result<Self, StateError> {
        let unknown = self.entries().iter().find(|(name, _)| !names.contains(&&**name));
        if let Some((name, _)) = unknown {
            return Err(self.fault(StateFault::UnknownMember(name.clone())));
        }

        Ok(self)
    }

    pub fn section(&self, name: &'static str) -> Result<StateObject<'j>, StateError> {
        let place = self.at(name);
        match self.get(name) {
            Some(value) => StateObject::new(&place, value),
            None => Ok(StateObject {
                place: place.into(),
                object: None,
            }),
        }
    }

    pub fn object(&self, name: &'static str) -> Result<StateObject<'j>, StateError> {
        StateObject::new(&self.at(name), self.required(name)?)
    }

    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}.{name}", self.place)
    }

    pub fn fault(&self, fault: StateFault) -> StateError {
        StateError::new(&self.place, fault)
    }

    pub fn members(&self) -> Object {
        self.object.cloned().unwrap_or_default()
    }

    pub fn entries(&self) -> &'j [(Box<str>, Json)] {
        self.object.map_or(&[], Object::members)
    }

    pub fn get(&self, name: &str) -> Option<&'j Json> {
        self.object?.get(name)
    }

    pub fn required(&self, name: &str) -> Result<&'j Json, StateError> {
        self.get(name).ok_or_else(|| self.fault(StateFault::MissingMember(name.into())))
    }

    pub fn string(&self, name: &str) -> Result<&'j str, StateError> {
        let value = self.required(name)?;
        value.as_str().ok_or_else(|| StateError::not_a(&self.at(name), "a string", value))
    }

    pub fn count(&self, name: &str) -> Result<u64, StateError> {
        let value = self.required(name)?;
        let count = value.as_number().and_then(Number::safe_count);
        count.ok_or_else(|| StateError::not_a(&self.at(name), "a safe count", value))
    }

    pub fn seq(&self, name: &str) -> Result<Seq, StateError> {
        let value = self.required(name)?;
        Seq::parse(value).ok_or_else(|| StateError::not_a(&self.at(name), "a seq", value))
    }

    pub fn epoch_ms(&self, name: &str) -> Result<EpochMs, StateError> {
        let value = self.required(name)?;
        EpochMs::parse(value).ok_or_else(|| StateError::not_a(&self.at(name), "an epoch ms", value))
    }
}

#[cfg(test)]
mod tests {
    use sync_server::errors::EpochError;
    use sync_server::ports::clock::ClockFloor;

    use super::*;

    fn probe_registry() -> Arc<Registry> {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let document = Json::parse(document).unwrap();
        Arc::new(Registry::load(&document).unwrap())
    }

    #[test]
    fn a_state_seeds_its_rows_spent_ids_and_server_clock_and_dumps_back_without_its_empty_parts() {
        let state = Json::parse(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 2},
                "accounts": {"John Doe": {"name": "John"}},
                "scopes": {
                    "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 3,
                        "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                    "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 2,
                        "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000bb",
                        "governedBy": "acct:John Doe/probe#board#b_00000001"}
                },
                "rows": {
                    "acct:John Doe/probe": [
                        {"t": "board", "id": "b_00000002", "life": ["dead", "3000:0:r_aaaaaaaaaaaa"],
                         "born": "2000:0:r_aaaaaaaaaaaa", "seq": 3, "rc": 2000, "ru": 3000},
                        {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                         "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                         "seq": 1, "rc": 1000, "ru": 1000}
                    ],
                    "tree:b_00000001": [
                        {"t": "meta", "id": "meta", "f": {"visibility": ["public", "2000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 2000},
                        {"t": "tag", "id": "elm", "life": ["dead", "2600:0:r_aaaaaaaaaaaa"], "born": "2100:0:r_aaaaaaaaaaaa",
                         "f": {"label": ["Elm", "2100:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 2100, "ru": 2600}
                    ]
                },
                "spent": {
                    "acct:John Doe/probe": [
                        {"t": "card", "id": "card0002", "born": "1500:0:r_aaaaaaaaaaaa", "lifeStamp": "1700:0:srv", "seq": 2}
                    ]
                },
                "revisions": {
                    "acct:John Doe/overlay/b_00000001": [
                        {"t": "mark", "id": "oak", "field": "memo", "rev": 1, "text": "Big plan", "archivedAt": 2500}
                    ]
                },
                "replicas": {"rp_0000000000000000000000000000000a": {"account": "John Doe", "lastN": 1}},
                "results": {"rp_0000000000000000000000000000000a": [
                    {"n": 1, "digest": "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d", "result": null, "faults": 1}
                ]},
                "requests": {},
                "product": {"receipts": {"acct:John Doe/probe": {"run00001": "run00001"}}}
            }"#,
        )
        .unwrap();
        let registry = probe_registry();
        let card = registry.type_id("card").unwrap();

        let seeded = ServerState::<KeptSection>::seeded(&state, Arc::clone(&registry)).unwrap();
        let dumped = seeded.dump().unwrap();

        let tables = seeded.store().snapshot().unwrap();
        let product_scope = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let stored: Vec<String> = [&product_scope, &tree]
            .into_iter()
            .flat_map(|scope| tables.rows().scope(scope).into_iter().flat_map(|rows| rows.all()))
            .map(RowWrite::stored_row)
            .map(|row| match row.state() {
                RowState::Present { .. } => format!("present {}", row.wire().as_str()),
                RowState::Dead {
                    body: Some(body), ..
                } => format!("dead {} with body {}", row.wire().as_str(), body.as_str()),
                RowState::Dead { body: None, .. } => format!("dead {}", row.wire().as_str()),
                RowState::Spent => format!("spent {}", row.wire().as_str()),
            })
            .collect();
        let open: Vec<bool> = tables.scopes().all().map(ScopeHead::open).collect();
        let clock_ms: Vec<u64> = tables.scopes().all().map(ScopeHead::clock_ms).collect();
        let counters: Vec<u64> = tables.scopes().all().map(|head| head.counter(card)).collect();

        let archived_at: Vec<u64> =
            tables.revisions().all().map(|revision| revision.archived_at().get()).collect();

        let mut clock = *seeded.clock();
        let next_stamp = clock.tick(EpochMs::new(5000).unwrap()).unwrap();

        let mut expected = state.as_object().unwrap().members().to_vec();
        expected.retain(|(name, _)| &**name != "requests");
        let expected = Json::Object(Object::new(expected.into_iter().collect()));
        assert_eq!(dumped, Canonical::new(&expected));

        assert_eq!(
            stored,
            [
                r#"dead {"born":"2000:0:r_aaaaaaaaaaaa","id":"b_00000002","life":["dead","3000:0:r_aaaaaaaaaaaa"],"seq":3,"t":"board"}"#,
                r#"present {"born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":1000,"seq":1,"t":"card"}"#,
                r#"spent {"born":"1500:0:r_aaaaaaaaaaaa","id":"card0002","life":["dead","1700:0:srv"],"seq":2,"t":"card"}"#,
                r#"present {"f":{"visibility":["public","2000:0:srv"]},"id":"meta","rc":1000,"ru":2000,"seq":1,"t":"meta"}"#,
                r#"dead {"born":"2100:0:r_aaaaaaaaaaaa","id":"elm","life":["dead","2600:0:r_aaaaaaaaaaaa"],"seq":2,"t":"tag"} with body {"born":"2100:0:r_aaaaaaaaaaaa","f":{"label":["Elm","2100:0:r_aaaaaaaaaaaa"]},"id":"elm","life":["dead","2600:0:r_aaaaaaaaaaaa"],"rc":2100,"ru":2600,"seq":2,"t":"tag"}"#,
            ]
        );
        assert_eq!(open, [false, true]);
        assert_eq!(clock_ms, [1700, 2000]);
        assert_eq!(tables.scopes().clock_floor(), ClockFloor::new(2000));
        assert_eq!(counters, [1, 0]);
        assert_eq!(archived_at, [2500]);
        assert_eq!(next_stamp.stamp().to_string(), "10000:3:srv");
    }

    #[test]
    fn a_tree_is_open_only_while_its_opener_holds_an_opening_value() {
        let state = Json::parse(
            br#"{
                "epoch": "ep-1",
                "clock": {"ms": 10000, "counter": 0},
                "scopes": {
                    "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1,
                        "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                        "governedBy": "acct:John Doe/probe#board#b_00000001"},
                    "tree:b_00000002": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1,
                        "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                        "governedBy": "acct:John Doe/probe#board#b_00000002"},
                    "tree:b_00000003": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 0,
                        "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                        "governedBy": "acct:John Doe/probe#board#b_00000003"}
                },
                "rows": {
                    "tree:b_00000001": [
                        {"t": "meta", "id": "meta", "f": {"visibility": ["public", "2000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 2000}
                    ],
                    "tree:b_00000002": [
                        {"t": "meta", "id": "meta", "f": {"visibility": ["private", "2000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 2000}
                    ]
                }
            }"#,
        )
        .unwrap();

        let seeded = ServerState::<KeptSection>::seeded(&state, probe_registry()).unwrap();

        let tables = seeded.store().snapshot().unwrap();
        let open: Vec<bool> = tables.scopes().all().map(ScopeHead::open).collect();
        assert_eq!(open, [true, false, false]);
    }

    #[test]
    fn a_state_the_store_cannot_hold_is_refused_where_it_breaks() {
        let states = [
            r#"{"epoch": "", "clock": {"ms": 10000, "counter": 0}}"#,
            r#"{"epoch": "Epoch one, written sixty-five bytes long: one past what D-18 lets", "clock": {"ms": 10000, "counter": 0}}"#,
            r#"{"epoch": "Epoch\u0001one", "clock": {"ms": 10000, "counter": 0}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 4294967296}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"tree:b_00000001": {"kind": "product",
                "owner": "John Doe", "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"acct:John Doe/probe": {"kind": "product",
                "owner": "Jane Doe", "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"acct:John Doe/probe": {"kind": "product",
                "owner": "John Doe", "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "tree:b_00000001"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"acct:John Doe/overlay/b_00000001": {"kind": "overlay",
                "owner": "John Doe", "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "tree:b_00000002"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"tree:b_00000001": {"kind": "tree",
                "owner": "John Doe", "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:John Doe/probe#board#b_00000002"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"tree:b_00000001": {"kind": "tree",
                "owner": "John Doe", "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:John Doe/probe#card#b_00000001"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "scopes": {"acct:John Doe/probe": {"kind": "product",
                "owner": "John Doe", "state": "dead", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "rows": {"acct:John Doe/probe": [
                {"t": "card", "id": "card0001", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                 "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1000, "ru": 2000}]}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "spent": {"acct:John Doe/probe": [
                {"t": "card", "id": "card0002", "lifeStamp": "1700:0:r_aaaaaaaaaaaa"}]}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "rows": {"tree:b_00000001": [
                {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "spent": {"acct:John Doe/probe": [
                {"t": "card", "id": "card0002", "born": "1500:0:r_aaaaaaaaaaaa", "lifeStamp": "1700:0:r_aaaaaaaaaaaa", "seq": 2}]}}"#,
            r#"{"epoch": "ep-1", "clock": {"ms": 10000, "counter": 0}, "sessions": {}}"#,
        ];

        let refusals: Vec<StateError> = states
            .map(|state| {
                let state = Json::parse(state.as_bytes()).unwrap();
                ServerState::<KeptSection>::seeded(&state, probe_registry()).err().unwrap()
            })
            .into_iter()
            .collect();

        let found_counter = Json::Number(Number::count(4_294_967_296));
        assert_eq!(
            refusals,
            [
                StateError::new("state.epoch", StateFault::Epoch(EpochError::Empty)),
                StateError::new(
                    "state.epoch",
                    StateFault::Epoch(EpochError::TooLong { bytes: 65 })
                ),
                StateError::new(
                    "state.epoch",
                    StateFault::Epoch(EpochError::Escaped { character: '\u{1}' })
                ),
                StateError::not_a("state.clock.counter", "a 32-bit counter", &found_counter),
                StateError::new(
                    "state.scopes.tree:b_00000001",
                    StateFault::KindMismatch {
                        kind: "product".into(),
                        place: "tree",
                    },
                ),
                StateError::new(
                    "state.scopes.acct:John Doe/probe",
                    StateFault::Owner {
                        owner: AccountId::new("Jane Doe").unwrap(),
                        account: AccountId::new("John Doe").unwrap(),
                    },
                ),
                StateError::new(
                    "state.scopes.acct:John Doe/probe",
                    StateFault::GovernedProduct("tree:b_00000001".into()),
                ),
                StateError::new(
                    "state.scopes.acct:John Doe/overlay/b_00000001",
                    StateFault::OverlayGovernor {
                        governed_by: "tree:b_00000002".into(),
                        tree: ScopeKey::parse("tree:b_00000001").unwrap(),
                    },
                ),
                StateError::new(
                    "state.scopes.tree:b_00000001",
                    StateFault::TreeGovernor {
                        governed_by: "acct:John Doe/probe#board#b_00000002".into(),
                        tree: TreeId::new("b_00000001").unwrap(),
                    },
                ),
                StateError::new(
                    "state.scopes.tree:b_00000001",
                    StateFault::NotAGovernor("card".into()),
                ),
                StateError::new(
                    "state.scopes.acct:John Doe/probe",
                    StateFault::DeadAt { state: "dead" }
                ),
                StateError::new(
                    "state.rows.acct:John Doe/probe[0]",
                    StateFault::DeadFields("card".into())
                ),
                StateError::new(
                    "state.spent.acct:John Doe/probe[0]",
                    StateFault::MissingMember("seq".into())
                ),
                StateError::new(
                    "state.rows.tree:b_00000001",
                    StateFault::HeadlessRows(ScopeKey::parse("tree:b_00000001").unwrap())
                ),
                StateError::new(
                    "state.spent.acct:John Doe/probe",
                    StateFault::HeadlessRows(ScopeKey::parse("acct:John Doe/probe").unwrap())
                ),
                StateError::new("state", StateFault::UnknownMember("sessions".into())),
            ]
        );
        assert_eq!(
            refusals[0].to_string(),
            "state.epoch: an empty text is no epoch"
        );
        assert_eq!(
            refusals[1].to_string(),
            "state.epoch: an epoch of 65 bytes is longer than 64"
        );
        assert_eq!(
            refusals[2].to_string(),
            "state.epoch: an epoch holds U+0001, which jcs escapes"
        );
        assert_eq!(
            refusals[3].to_string(),
            "state.clock.counter holds 4294967296, not a 32-bit counter"
        );
        assert_eq!(
            refusals[14].to_string(),
            "state.spent.acct:John Doe/probe names the scope acct:John Doe/probe, but state.scopes holds no head of it"
        );
    }
}
