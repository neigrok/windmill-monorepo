use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::fields::FieldKind;
use sync_core::declarations::identity::{IdSpace, IdentityKind};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{AccountId, RecordKey, ScopeKey, ScopePlace, TreeId};
use sync_core::record::{Born, LifeState};

use crate::admission::working::{Appended, Effect, HeldRow, JoinedRecord, ScopedEffects, Working};
use crate::errors::{FaultCause, StoreFault};
use crate::ports::product::{IdState, IntentDelta, Stamped, WriteStamp};
use crate::ports::store::{RowAddress, ScopeHead};
use crate::refusal::{Refusal, RefusalCode};

// §4.1: what a delta's shape asks of its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Op {
    Create,
    Update,
    Delete,
    Revive,
    Put,
    Write,
}

impl Op {
    // The op a delta's life and born name for its type, none when they name none.
    pub fn new(
        type_decl: &TypeDecl,
        born: Option<WriteStamp>,
        life: Option<&Stamped<LifeState>>,
    ) -> Option<Self> {
        if type_decl.identity().is_born() {
            let born = born?;
            let Some(life) = life else {
                return Some(Self::Update);
            };
            return match life.value() {
                LifeState::Dead => Some(Self::Delete),
                LifeState::Alive if life.stamp() == born => Some(Self::Create),
                LifeState::Alive => Some(Self::Revive),
            };
        }

        if born.is_some() {
            return None;
        }

        let keyed_with_life =
            type_decl.identity().kind() == IdentityKind::Keyed && type_decl.life();
        match (keyed_with_life, life) {
            (true, Some(_)) => Some(Self::Put),
            (false, None) => Some(Self::Write),
            (true, None) | (false, Some(_)) => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Revive => "revive",
            Self::Put => "put",
            Self::Write => "write",
        }
    }
}

// §4.3's answer for one delta: apply it, skip it as already true, or refuse the intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Apply,
    Skip,
    Refuse(RefusalCode),
}

impl Verdict {
    // The §4.3 table, by the op, the id's state, and whether the delta's born is the stored one.
    pub fn new(type_decl: &TypeDecl, op: Op, state: IdState, born: Option<WriteStamp>) -> Self {
        let same_born = |stored: Option<Born>| match (born, stored) {
            (Some(WriteStamp::Carried(sent)), Some(stored)) => sent == stored.stamp(),
            (None, None) => true,
            (Some(WriteStamp::Carried(_)), None)
            | (Some(WriteStamp::Minted), Some(_) | None)
            | (None, Some(_)) => false,
        };
        let refuse = Self::Refuse;

        match (op, state) {
            (
                Op::Put | Op::Write,
                IdState::None | IdState::Foreign | IdState::Alive { .. } | IdState::Dead { .. },
            ) => Self::Apply,

            (Op::Create, IdState::None) => Self::Apply,
            (Op::Create, IdState::Foreign) => refuse(RefusalCode::IdTaken),
            (Op::Create, IdState::Alive { born }) if same_born(born) => Self::Apply,
            (Op::Create, IdState::Alive { .. }) => refuse(RefusalCode::IdTaken),
            (Op::Create, IdState::Dead { born }) if same_born(born) => Self::Skip,
            (Op::Create, IdState::Dead { .. }) => refuse(RefusalCode::IdSpent),

            (Op::Update, IdState::None | IdState::Foreign) => refuse(RefusalCode::UnknownRecord),
            (Op::Update, IdState::Alive { born }) if same_born(born) => Self::Apply,
            (Op::Update, IdState::Alive { .. }) => refuse(RefusalCode::UnknownRecord),
            (Op::Update, IdState::Dead { born }) if same_born(born) => {
                refuse(RefusalCode::RecordDead)
            }
            (Op::Update, IdState::Dead { .. }) => refuse(RefusalCode::UnknownRecord),

            (Op::Delete, IdState::None) => Self::Apply,
            (Op::Delete, IdState::Foreign) => Self::Skip,
            (Op::Delete, IdState::Alive { born }) if same_born(born) => Self::Apply,
            (Op::Delete, IdState::Alive { .. }) => refuse(RefusalCode::UnknownRecord),
            (Op::Delete, IdState::Dead { born }) if same_born(born) => Self::Apply,
            (Op::Delete, IdState::Dead { .. }) => Self::Skip,

            (Op::Revive, IdState::None | IdState::Foreign) => refuse(RefusalCode::UnknownRecord),
            (Op::Revive, IdState::Alive { born }) if same_born(born) => Self::Apply,
            (Op::Revive, IdState::Alive { .. }) => refuse(RefusalCode::UnknownRecord),
            (Op::Revive, IdState::Dead { born }) if same_born(born) && type_decl.revivable() => {
                Self::Apply
            }
            (Op::Revive, IdState::Dead { born }) if same_born(born) => refuse(RefusalCode::IdSpent),
            (Op::Revive, IdState::Dead { .. }) => refuse(RefusalCode::UnknownRecord),
        }
    }
}

// A delta identity admitted: its op, and the state its id was in before this admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identified {
    op: Op,
    state: IdState,
}

impl Identified {
    pub fn new(op: Op, state: IdState) -> Self {
        Self { op, state }
    }

    pub fn op(&self) -> Op {
        self.op
    }

    pub fn state(&self) -> IdState {
        self.state
    }

    // An id no scope here held: a create or a death that a serial numbers.
    pub fn is_new(&self) -> bool {
        match self.state {
            IdState::None | IdState::Foreign => true,
            IdState::Alive { .. } | IdState::Dead { .. } => false,
        }
    }
}

// §4.2: an id's state from its locked row, its holders elsewhere and the tree it would govern.
pub fn id_state(type_decl: &TypeDecl, address: &RowAddress, working: &Working) -> IdState {
    if let Some(held) = working.row(address) {
        return held.id_state();
    }

    if working.is_held_elsewhere(address) {
        return IdState::Foreign;
    }

    if !type_decl.governs() {
        return IdState::None;
    }
    let tree = governed_tree(address.key()).and_then(|tree| working.tree(&tree));
    match tree.map(ScopeHead::governor) {
        Some(governor) if governor != Some(address) => IdState::Foreign,
        Some(_) | None => IdState::None,
    }
}

// The tree a governing record's id names: `tree:<id>`, when the id is a tree id.
pub fn governed_tree(key: &RecordKey) -> Option<ScopeKey> {
    let id = key.id().to_json();
    let tree = TreeId::new(id.as_str()?).ok()?;
    Some(ScopeKey::named(&ScopePlace::Tree(tree)))
}

// Step 3.6's keys: every touched id of a global id space, once each in key order.
pub fn global_keys(registry: &Registry, addresses: &[RowAddress]) -> Vec<RecordKey> {
    let global = addresses.iter().map(RowAddress::key).filter(|key| {
        let type_decl = registry.types().get(key.type_id().index());
        type_decl.is_some_and(|type_decl| type_decl.identity().space() == IdSpace::Global)
    });
    let keys: BTreeSet<&RecordKey> = global.collect();
    keys.into_iter().cloned().collect()
}

// Step 14: each new alive governing record creates its absent tree; an id no tree holds faults.
pub fn created_trees(working: &Working, caller: &AccountId) -> Result<Vec<ScopeHead>, StoreFault> {
    let mut created = Vec::new();
    for record in working.records().in_order() {
        let type_decl = record.after().type_decl();
        if !type_decl.governs() || !record.is_new() || !record.after().is_alive() {
            continue;
        }

        let id = record.address().key().id();
        let tree = id.to_json().as_str().and_then(|id| TreeId::new(id).ok());
        let Some(tree) = tree else {
            let id = Box::new(id.clone());
            return Err(StoreFault::Fault(FaultCause::GoverningIdNoTree { id }));
        };
        let key = ScopeKey::named(&ScopePlace::Tree(tree.clone()));
        if working.head(&key).is_some() || working.tree(&key).is_some() {
            continue;
        }

        let scope = record.address().scope().clone();
        let head = ScopeHead::tree(tree, caller.clone(), scope, type_decl.id());
        let Ok(head) = head else {
            unreachable!("a tree id taken from a record id is a record id");
        };
        created.push(head);
    }
    Ok(created)
}

// Steps 5 and 6 for the intent's deltas, with §4.4's const and time rule for a replica's write.
pub fn apply(working: &Working) -> Result<BTreeMap<RecordKey, Identified>, Refusal> {
    let intent = working.intent();
    let mut identified = BTreeMap::new();

    for delta in intent.deltas() {
        let type_decl = delta.type_decl();
        let key = RecordKey::new(type_decl.id(), delta.id().clone());
        let address = RowAddress::new(intent.scope().clone(), key.clone());

        let life = delta.life();
        let born = delta.born();
        let Some(op) = Op::new(type_decl, born, life.as_ref()) else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        let state = id_state(type_decl, &address, working);
        match Verdict::new(type_decl, op, state, born) {
            Verdict::Refuse(code) => return Err(Refusal::new(code)),
            Verdict::Skip => continue,
            Verdict::Apply => {}
        }

        if let IntentDelta::Replica { delta, .. } = delta {
            let stored = working.row(&address).map(HeldRow::record);
            let rewritten = delta.lattices().registers().any(|(field, register)| {
                let fixed = matches!(field.kind(), FieldKind::Const | FieldKind::Time);
                let current = stored.and_then(|stored| stored.lattices().register(field));
                let other_stamp =
                    current.is_some_and(|current| current.stamp() != register.stamp());
                let other_value =
                    current.is_some_and(|current| current.value() != register.value());
                fixed && other_stamp && other_value
            });
            if rewritten {
                return Err(Refusal::new(RefusalCode::Invalid));
            }
        }

        identified.insert(key, Identified::new(op, state));
    }

    Ok(identified)
}

// Steps 5 and 6 for generated deltas in admission order, each scope's ops before its identities.
pub fn apply_effects(working: &Working, effects: &ScopedEffects) -> Result<Vec<Appended>, Refusal> {
    let mut appended = Vec::new();

    for (scope, effects) in effects.in_order() {
        let mut ops = Vec::with_capacity(effects.len());
        for effect in effects {
            let delta = effect.delta();
            let Some(op) = Op::new(delta.type_decl(), delta.born(), delta.life()) else {
                return Err(Refusal::new(RefusalCode::Invalid));
            };
            ops.push(op);
        }

        for (effect, op) in effects.iter().zip(ops) {
            let delta = effect.delta();
            let type_decl = delta.type_decl();
            let key = RecordKey::new(type_decl.id(), delta.id().clone());
            let address = RowAddress::new(scope.clone(), key);

            let joined = working.records().get(&address).map(JoinedRecord::after);
            let state = match (joined, effect) {
                (Some(joined), Effect::Check(_)) if joined.is_alive() => IdState::Alive {
                    born: joined.lattices().born().copied(),
                },
                (Some(joined), Effect::Check(_)) => IdState::Dead {
                    born: joined.lattices().born().copied(),
                },
                (Some(_) | None, Effect::Check(_) | Effect::Command(_)) => {
                    id_state(type_decl, &address, working)
                }
            };

            match Verdict::new(type_decl, op, state, delta.born()) {
                Verdict::Refuse(code) => return Err(Refusal::new(code)),
                Verdict::Skip => continue,
                Verdict::Apply => {}
            }
            appended.push(Appended::new(
                scope.clone(),
                Identified::new(op, state),
                effect.clone(),
            ));
        }
    }

    Ok(appended)
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{ProductName, ReplicaId};
    use sync_core::json::Json;
    use sync_core::row::Row;
    use sync_core::seq::IntentNumber;
    use sync_core::stamp::Stamp;

    use super::*;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, StoredRow};

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    #[test]
    fn a_server_create_never_matches_a_stored_born_so_it_takes_an_alive_id_as_taken() {
        let registry = probe();
        let card = registry.type_decl("card").unwrap();
        let stored = Born::new(Stamp::parse("1000:0:r_aaaaaaaaaaaa").unwrap());
        let alive = IdState::Alive { born: Some(stored) };
        let created = Stamped::new(LifeState::Alive, WriteStamp::Minted);

        let op = Op::new(card, Some(WriteStamp::Minted), Some(&created));
        let verdicts = [
            Verdict::new(card, Op::Create, alive, Some(WriteStamp::Minted)),
            Verdict::new(card, Op::Create, IdState::None, Some(WriteStamp::Minted)),
            Verdict::new(card, Op::Delete, IdState::Foreign, Some(WriteStamp::Minted)),
        ];

        assert_eq!(op, Some(Op::Create));
        assert_eq!(
            verdicts,
            [
                Verdict::Refuse(RefusalCode::IdTaken),
                Verdict::Apply,
                Verdict::Skip
            ]
        );
    }

    #[test]
    fn a_dead_non_revivable_id_refuses_a_revive_as_spent_and_a_revivable_one_applies_it() {
        let registry = probe();
        let card = registry.type_decl("card").unwrap();
        let tag = registry.type_decl("tag").unwrap();
        let stamp = Stamp::parse("1000:0:r_aaaaaaaaaaaa").unwrap();
        let dead = IdState::Dead {
            born: Some(Born::new(stamp)),
        };
        let born = Some(WriteStamp::Carried(stamp));

        let verdicts = [
            Verdict::new(card, Op::Revive, dead, born),
            Verdict::new(tag, Op::Revive, dead, born),
        ];

        assert_eq!(
            verdicts,
            [Verdict::Refuse(RefusalCode::IdSpent), Verdict::Apply]
        );
    }

    #[test]
    fn a_const_field_refuses_a_rewrite_only_under_another_stamp_with_another_value() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let row = Json::parse(
            br#"{"t": "lap", "id": "lap00001", "life": ["alive", "1200:0:r_aaaaaaaaaaaa"],
                "born": "1200:0:r_aaaaaaaaaaaa", "f": {"runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"],
                "at": [1200, "1200:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(head.key().clone(), &Row::decode(&registry, &row).unwrap());

        let rewrite = |run_id: &str, stamp: &str| {
            let intent = format!(
                r#"{{"scope": "self/probe", "d": [{{"t": "lap", "id": "lap00001", "born": "1200:0:r_aaaaaaaaaaaa",
                    "f": {{"runId": ["{run_id}", "{stamp}"]}}}}]}}"#
            );
            let intent = Json::parse(intent.as_bytes()).unwrap();
            let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();
            let working = Working::new(intent, server_now)
                .with_locked(vec![HeldScope::new(head.clone(), false)])
                .with_rows(vec![row.clone()])
                .unwrap();
            apply(&working).map(|identified| identified.len())
        };
        let answers = [
            rewrite("run00002", "1200:0:r_aaaaaaaaaaaa"),
            rewrite("run00001", "1300:0:r_aaaaaaaaaaaa"),
            rewrite("run00002", "1300:0:r_aaaaaaaaaaaa"),
        ];

        assert_eq!(
            answers,
            [Ok(1), Ok(1), Err(Refusal::new(RefusalCode::Invalid))]
        );
    }
}
