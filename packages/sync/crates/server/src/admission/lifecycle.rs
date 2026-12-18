use std::collections::{BTreeMap, BTreeSet};

use sync_core::clock::EpochMs;
use sync_core::id::ScopeKey;

use crate::access::Writable;
use crate::admission::working::{HeldRow, Working};
use crate::errors::{FaultCause, StoreFault};
use crate::ports::store::{Batch, LockMode, ScopeHead, ScopeLocks, ScopeState};

// §8.3: where a scope is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeLife {
    Absent,
    Alive,
    Dead,
}

// §8.3: what moves a scope through its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeEvent {
    FirstWrite,
    GoverningCreate,
    GoverningDelete,
    Horizon,
}

impl ScopeLife {
    pub const ALL: [Self; 3] = [Self::Absent, Self::Alive, Self::Dead];

    pub fn new(head: Option<&ScopeHead>) -> Self {
        let Some(head) = head else {
            return Self::Absent;
        };
        match head.state() {
            ScopeState::Alive => Self::Alive,
            ScopeState::Dead { .. } | ScopeState::Purged { .. } => Self::Dead,
        }
    }

    // The life an event moves this one to; none without a move, so a dead scope is never remade.
    pub fn transition(self, event: ScopeEvent) -> Option<Self> {
        match (self, event) {
            (Self::Absent, ScopeEvent::FirstWrite | ScopeEvent::GoverningCreate) => {
                Some(Self::Alive)
            }
            (Self::Alive, ScopeEvent::GoverningDelete) | (Self::Dead, ScopeEvent::Horizon) => {
                Some(Self::Dead)
            }
            (Self::Absent, ScopeEvent::GoverningDelete | ScopeEvent::Horizon)
            | (Self::Alive, ScopeEvent::FirstWrite | ScopeEvent::GoverningCreate)
            | (Self::Alive, ScopeEvent::Horizon)
            | (
                Self::Dead,
                ScopeEvent::FirstWrite | ScopeEvent::GoverningCreate | ScopeEvent::GoverningDelete,
            ) => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Alive => "alive",
            Self::Dead => "dead",
        }
    }
}

impl ScopeEvent {
    pub const ALL: [Self; 4] = [
        Self::FirstWrite,
        Self::GoverningCreate,
        Self::GoverningDelete,
        Self::Horizon,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FirstWrite => "first-write",
            Self::GoverningCreate => "governing-create",
            Self::GoverningDelete => "governing-delete",
            Self::Horizon => "horizon",
        }
    }
}

// Step 15: the trees this admission's governing deaths kill, each with every overlay of it.
pub struct Deaths {
    trees: BTreeSet<Writable>,
}

impl Deaths {
    // Each governing record alive as stored, dead as joined, kills its tree; naming none, a fault.
    pub fn new(working: &Working) -> Result<Self, StoreFault> {
        let mut trees = BTreeSet::new();
        for record in working.records().in_order() {
            if !record.after().type_decl().governs() || record.after().record().is_alive() {
                continue;
            }
            let held = working.row(record.address()).and_then(HeldRow::row);
            if !held.is_some_and(|row| row.record().is_alive()) {
                continue;
            }

            let address = record.address();
            let scope = working.scopes().writable(address.scope());
            let Ok(scope) = scope else {
                unreachable!("an admission writes only into scopes step 3 or 8 cleared for it");
            };
            let Some(tree) = scope.governed_tree(address) else {
                let id = Box::new(address.key().id().clone());
                return Err(StoreFault::Fault(FaultCause::GoverningIdNoTree { id }));
            };
            trees.insert(tree);
        }

        Ok(Self { trees })
    }

    pub fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }

    pub fn trees(&self) -> Vec<Writable> {
        self.trees.iter().cloned().collect()
    }

    // The dying trees, in the one mode that waits out every shared hold on them, before overlays.
    pub fn tree_locks(&self) -> ScopeLocks {
        let mut locks = ScopeLocks::new();
        for tree in &self.trees {
            locks.lock(tree, LockMode::Update);
        }
        locks
    }

    // Each dying tree and locked overlay dead at `serverNow`; one the machine cannot kill faults.
    pub fn kill(
        &self,
        applied: &Batch,
        locked: &[ScopeHead],
        at: EpochMs,
    ) -> Result<Vec<ScopeHead>, StoreFault> {
        let locked: BTreeMap<&ScopeKey, &ScopeHead> =
            locked.iter().map(|head| (head.key(), head)).collect();
        let trees = self.trees.iter().map(Writable::scope);
        let dying: BTreeSet<&ScopeKey> = trees.chain(locked.keys().copied()).collect();

        let mut killed = Vec::new();
        for scope in dying {
            let head = applied.scopes().get(scope).or_else(|| locked.get(scope).copied());
            let from = ScopeLife::new(head);
            let event = ScopeEvent::GoverningDelete;
            let head = match (from.transition(event), head) {
                (Some(ScopeLife::Dead), Some(head)) => head,
                (Some(ScopeLife::Dead), None) => {
                    unreachable!("the scope machine kills no absent scope")
                }
                (Some(ScopeLife::Absent | ScopeLife::Alive) | None, _) => {
                    return Err(StoreFault::Fault(FaultCause::ScopeTransition {
                        scope: Box::new(scope.clone()),
                        from,
                        event,
                    }));
                }
            };
            killed.push(head.clone().killed(at));
        }

        Ok(killed)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, ReplicaId, TreeId};
    use sync_core::json::Json;
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::row::Row;
    use sync_core::seq::{IntentNumber, Seq};

    use super::*;
    use crate::access::Reader;
    use crate::admission::identity;
    use crate::admission::join::JoinPass;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, StoredRow};

    #[test]
    fn the_scope_machine_makes_a_scope_once_kills_it_once_and_never_makes_a_dead_one_again() {
        let moves: Vec<Vec<Option<&str>>> = ScopeLife::ALL
            .iter()
            .map(|life| {
                let moved = ScopeEvent::ALL.iter().map(|event| life.transition(*event));
                moved.map(|to| to.map(ScopeLife::name)).collect()
            })
            .collect();

        assert_eq!(
            moves,
            [
                [Some("alive"), Some("alive"), None, None],
                [None, None, Some("dead"), None],
                [None, None, None, Some("dead")],
            ]
        );
    }

    #[test]
    fn a_death_kills_each_scope_as_the_admission_left_it_and_faults_on_a_tree_already_dead_or_absent()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let at = EpochMs::new(5_000).unwrap();
        let governing = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = ScopeHead::tree(
            TreeId::new("b_00000001").unwrap(),
            john.clone(),
            governing.key().clone(),
            registry.type_decl("board").unwrap().id(),
        )
        .unwrap();
        let janes_overlay = ScopeHead::overlay(jane.clone(), TreeId::new("b_00000001").unwrap());
        let dying = Reader::new(Some(&john)).writable(tree.key(), Some(&tree)).unwrap();
        let deaths = Deaths {
            trees: BTreeSet::from([dying]),
        };

        let mut applied = Batch::new();
        applied.put_scope(tree.clone().with_seq(Seq::new(7).unwrap()));
        let killed = deaths.kill(&applied, &[tree.clone(), janes_overlay.clone()], at);
        let dead_again = deaths.kill(&Batch::new(), &[tree.clone().killed(at)], at);
        let absent = deaths.kill(&Batch::new(), std::slice::from_ref(&janes_overlay), at);

        let killed: Vec<(String, u64, bool)> = killed
            .unwrap()
            .iter()
            .map(|head| {
                let dead = head.state() == ScopeState::Dead { at };
                (head.key().as_str().to_string(), head.seq().get(), dead)
            })
            .collect();
        assert_eq!(
            killed,
            [
                ("acct:Jane Doe/overlay/b_00000001".to_string(), 0, true),
                ("tree:b_00000001".to_string(), 7, true),
            ]
        );
        assert_eq!(
            dead_again.map_err(|fault| fault.to_string()),
            Err("fault: tree:b_00000001 is dead, and the scope machine takes no governing-delete from dead".into())
        );
        assert_eq!(
            absent.map_err(|fault| fault.to_string()),
            Err("fault: tree:b_00000001 is absent, and the scope machine takes no governing-delete from absent".into())
        );
    }

    #[test]
    fn a_governing_record_alive_as_stored_and_dead_as_joined_kills_its_tree_and_a_new_or_dead_one_kills_none()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let board = Json::parse(
            br#"{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let board = StoredRow::new(head.key().clone(), &Row::decode(&registry, &board).unwrap());
        let dead_board = Json::parse(
            br#"{"t": "board", "id": "b_00000003", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "seq": 2, "rc": 1000, "ru": 2000}"#,
        )
        .unwrap();
        let dead_board = StoredRow::new(
            head.key().clone(),
            &Row::decode(&registry, &dead_board).unwrap(),
        );
        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [
                {"t": "board", "id": "b_00000001", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]},
                {"t": "board", "id": "b_00000002", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]},
                {"t": "board", "id": "b_00000003", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
        )
        .unwrap();
        let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

        let working = Working::new(&john, intent, server_now)
            .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
            .with_rows(vec![board, dead_board])
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        let working = JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES)
            .run()
            .unwrap();
        let deaths = Deaths::new(&working).unwrap();

        let trees: Vec<String> =
            deaths.trees().iter().map(|tree| tree.scope().to_string()).collect();
        let locks: Vec<String> = deaths
            .tree_locks()
            .locks()
            .iter()
            .map(|(tree, lock)| format!("{tree} {:?}", lock.mode()))
            .collect();
        assert_eq!(trees, ["tree:b_00000001"]);
        assert_eq!(locks, ["tree:b_00000001 Update"]);
    }
}
