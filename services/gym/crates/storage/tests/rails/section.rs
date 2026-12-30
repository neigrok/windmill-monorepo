use std::collections::BTreeMap;
use std::sync::OnceLock;

use binding::binding::GymBinding;
use binding::log_tables::WorkoutRow;
use binding::receipts::{Receipt, ReceiptKind};
use binding::records::{GymRecord, StoredRecord};
use product_gym::ids::{SetId, WorkoutId};
use product_gym::workout::LoggedSet;
use sync_core::declarations::registry::Registry;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::row::Row;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{ProductSection, StateObject};
use sync_server::ports::product::Change;

// Gym's three tables in memory, as a corpus state seeds them: the log from its rows, the receipts from its section.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GymSection {
    seeds: Option<Json>,
    pub workouts: BTreeMap<(AccountId, WorkoutId), WorkoutRow>,
    pub sets: BTreeMap<(AccountId, SetId), LoggedSet>,
    pub receipts: BTreeMap<(AccountId, ReceiptKind, Box<str>), Receipt>,
}

impl GymSection {
    pub const RECEIPTS: [(&'static str, ReceiptKind); 6] = [
        ("starts", ReceiptKind::Start),
        ("imports", ReceiptKind::Import),
        ("corrections", ReceiptKind::Correction),
        ("proposalApplies", ReceiptKind::AppliedRoutineProposal),
        (
            "workoutProposalApplies",
            ReceiptKind::AppliedWorkoutProposal,
        ),
        ("sets", ReceiptKind::Set),
    ];

    // Bound once a run: a state is seeded several times a vector, and each binding reads the whole registry.
    pub fn binding() -> &'static GymBinding {
        static BINDING: OnceLock<GymBinding> = OnceLock::new();
        BINDING.get_or_init(|| GymBinding::new().unwrap())
    }

    pub fn account(scope: &ScopeKey) -> AccountId {
        match scope.place() {
            ScopePlace::Product { account, .. } => account,
            ScopePlace::Tree(_) | ScopePlace::Overlay { .. } => {
                unreachable!("gym's records live in products' scopes")
            }
        }
    }

    pub fn row<R: GymRecord>(binding: &GymBinding, scope: &ScopeKey, row: &Row) -> R {
        R::decode(&StoredRecord::new(binding.declarations(), scope, row)).unwrap()
    }

    // A receipt as a corpus state writes one, by the request it was given, or as a section wrote it, by its digest.
    pub fn receipt(kind: ReceiptKind, id: &str, held: &Json) -> Option<Receipt> {
        let digest = |held: &Json| match held.as_str() {
            Some(hex) => PayloadDigest::parse(hex).ok(),
            None => Some(PayloadDigest::new(&Canonical::new(held))),
        };

        match kind {
            // The reference keeps of a start the workout it came to alone, and the service what was sent beside it.
            ReceiptKind::Start => match held.get("sessionId") {
                Some(workout) => {
                    let sent = digest(held.get("args")?);
                    Some(Receipt::new(kind, id, sent, Some(workout.as_str()?)))
                }
                None => Some(Receipt::new(kind, id, None, Some(held.as_str()?))),
            },
            ReceiptKind::Import | ReceiptKind::Set => {
                Some(Receipt::new(kind, id, digest(held), None))
            }
            ReceiptKind::Correction => {
                let workout = held.get("sessionId")?.as_str()?;
                Some(Receipt::new(
                    kind,
                    id,
                    digest(held.get("args")?),
                    Some(workout),
                ))
            }
            ReceiptKind::AppliedRoutineProposal | ReceiptKind::AppliedWorkoutProposal => {
                held.as_bool()?.then(|| Receipt::new(kind, id, None, None))
            }
            ReceiptKind::Routine
            | ReceiptKind::RoutineProposal
            | ReceiptKind::Movement
            | ReceiptKind::MovementEdit
            | ReceiptKind::Note => None,
        }
    }

    pub fn held(receipt: &Receipt) -> Json {
        let digest = receipt.digest().map(|digest| Json::String(digest.to_string().into()));
        match (digest, receipt.result()) {
            (None, None) => Json::Bool(true),
            (None, Some(result)) => Json::String(result.into()),
            (Some(digest), None) => digest,
            (Some(digest), Some(result)) => {
                ObjectBuilder::new().str("sessionId", result).json("args", digest).object()
            }
        }
    }

    // The section as the reference keeps one: no seeds, no set's receipt, and of a start's no digest of what was sent.
    pub fn compared(&self) -> Json {
        let mut compared = self.clone();
        for receipt in compared.receipts.values_mut() {
            if receipt.kind() == ReceiptKind::Start {
                *receipt = Receipt::new(receipt.kind(), receipt.id(), None, receipt.result());
            }
        }

        let members = compared.section();
        let members = members.members().iter();
        let compared = members.filter(|(name, _)| !matches!(&**name, "seeds" | "sets")).cloned();
        Json::Object(Object::new(compared.collect()))
    }
}

impl ProductSection for GymSection {
    fn seeded(
        section: StateObject<'_>,
        _registry: &Registry,
        rows: &[Change],
    ) -> Result<Self, StateError> {
        let binding = Self::binding();
        let mut held = Self::default();

        for (name, kept) in section.entries() {
            if &**name == "seeds" {
                held.seeds = Some(kept.clone());
                continue;
            }

            let unread = || section.fault(StateFault::Product(format!("{name} {kept:?}").into()));
            let (_, kind) =
                Self::RECEIPTS.iter().find(|(known, _)| **known == **name).ok_or_else(unread)?;
            for (scope, receipts) in kept.as_object().ok_or_else(unread)?.members() {
                let account = Self::account(&ScopeKey::parse(scope).map_err(|_| unread())?);
                for (id, receipt) in receipts.as_object().ok_or_else(unread)?.members() {
                    let receipt = Self::receipt(*kind, id, receipt).ok_or_else(unread)?;
                    held.receipts.insert((account.clone(), *kind, id.clone()), receipt);
                }
            }
        }

        for change in rows.iter().filter(|change| change.after().record().is_alive()) {
            let account = Self::account(change.scope());
            match change.after().type_decl().name() {
                "session" => {
                    let row: WorkoutRow = Self::row(binding, change.scope(), change.after());
                    held.workouts.insert((account, row.id().clone()), row);
                }
                "set" => {
                    let set: LoggedSet = Self::row(binding, change.scope(), change.after());
                    held.sets.insert((account, set.id().clone()), set);
                }
                _ => {}
            }
        }
        Ok(held)
    }

    fn section(&self) -> Object {
        let mut section: BTreeMap<Box<str>, Json> = BTreeMap::new();
        if let Some(seeds) = &self.seeds {
            section.insert("seeds".into(), seeds.clone());
        }

        for (name, kind) in Self::RECEIPTS {
            let mut scopes: BTreeMap<Box<str>, BTreeMap<Box<str>, Json>> = BTreeMap::new();
            for ((account, held_kind, id), receipt) in &self.receipts {
                if *held_kind == kind {
                    let scope = format!("acct:{}/gym", account.as_str()).into();
                    scopes.entry(scope).or_default().insert(id.clone(), Self::held(receipt));
                }
            }
            if !scopes.is_empty() {
                let scopes = scopes
                    .into_iter()
                    .map(|(scope, receipts)| (scope, Json::Object(Object::new(receipts))));
                section.insert(name.into(), Json::Object(Object::new(scopes.collect())));
            }
        }
        Object::new(section)
    }
}
