use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::delta::TextWrite;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::{Json, Object};
use sync_core::record::LifeState;
use sync_core::stamp::Stamp;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Effects, IntentView, Locked, Rules, ServerDelta, WriteStamp,
};
use sync_server::refusal::{Refusal, RefusalCode};

// An admit vector's `effectPlan` (reference/vectors/effect-plan.js): declared scopes, check deltas.
pub struct EffectPlan {
    declared: BTreeSet<ScopeKey>,
    check: Result<Effects<ServerDelta>, Refusal>,
}

impl EffectPlan {
    // Check deltas reach the engine unshaped; one no server delta can hold is the check's refusal.
    pub fn new(plan: Option<&Json>, registry: &Registry) -> Result<Self, &'static str> {
        let Some(plan) = plan else {
            return Ok(Self {
                declared: BTreeSet::new(),
                check: Ok(Effects::new()),
            });
        };

        let mut declared = BTreeSet::new();
        for key in plan.get("declared").and_then(Json::as_array).unwrap_or(&[]) {
            let key = key.as_str().and_then(|key| ScopeKey::parse(key).ok());
            let Some(key) = key else {
                return Err("effectPlan.declared holds no scope key");
            };
            declared.insert(key);
        }

        let unheld = || Refusal::new(RefusalCode::Invalid);
        let stamp = |stamp: &Json| match stamp {
            Json::Null => Some(WriteStamp::Minted),
            Json::String(text) => Stamp::parse(text).ok().map(WriteStamp::Carried),
            Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => None,
        };
        let held = |wire: &Json| -> Result<ServerDelta, Refusal> {
            let type_name = wire.get("t").and_then(Json::as_str);
            let type_decl =
                type_name.and_then(|name| registry.type_decl(name)).ok_or_else(unheld)?;
            let id = wire.get("id").and_then(|id| RecordId::new(id).ok()).ok_or_else(unheld)?;
            let mut delta = ServerDelta::new(Arc::clone(type_decl), id);

            if let Some(born) = wire.get("born") {
                delta = delta.with_born(stamp(born).ok_or_else(unheld)?);
            }
            if let Some(life) = wire.get("life") {
                let (state, at) = match life.as_array() {
                    Some([Json::String(state), at]) if &**state == "alive" => {
                        (LifeState::Alive, at)
                    }
                    Some([Json::String(state), at]) if &**state == "dead" => (LifeState::Dead, at),
                    Some(_) | None => return Err(unheld()),
                };
                delta = delta.with_life(state, stamp(at).ok_or_else(unheld)?);
            }

            let registers = wire.get("f").and_then(Json::as_object);
            for (name, register) in registers.map_or(&[][..], Object::members) {
                let field = type_decl.field(name).ok_or_else(unheld)?;
                let Some([value, at]) = register.as_array() else {
                    return Err(unheld());
                };
                let at = stamp(at).ok_or_else(unheld)?;
                delta = delta.with_register(field, value.clone(), at).map_err(|_| unheld())?;
            }

            let texts = wire.get("x").and_then(Json::as_object);
            for (name, write) in texts.map_or(&[][..], Object::members) {
                let field = type_decl.field(name).ok_or_else(unheld)?;
                let write = TextWrite::decode(write).map_err(|_| unheld())?;
                delta = delta.with_text(field, write).map_err(|_| unheld())?;
            }
            Ok(delta)
        };

        let mut check = Ok(Effects::new());
        let scopes = plan.get("check").and_then(Json::as_object);
        for (key, deltas) in scopes.map_or(&[][..], Object::members) {
            let Ok(key) = ScopeKey::parse(key) else {
                return Err("effectPlan.check names no scope key");
            };
            for wire in deltas.as_array().unwrap_or(&[]) {
                check = match (check, held(wire)) {
                    (Ok(mut effects), Ok(delta)) => {
                        effects.push(key.clone(), delta);
                        Ok(effects)
                    }
                    (Ok(_), Err(refusal)) | (Err(refusal), _) => Err(refusal),
                };
            }
        }

        Ok(Self { declared, check })
    }
}

// The probe's rules with a vector's plan added: its scopes declared, its deltas after the probe's.
pub struct PlannedRules {
    rules: ProbeRules,
    plan: EffectPlan,
}

impl PlannedRules {
    pub fn new(rules: ProbeRules, plan: EffectPlan) -> Self {
        Self { rules, plan }
    }
}

impl<T: ProbeTables> Rules<T> for PlannedRules {
    async fn declare<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError> {
        let probe = Rules::<T>::declare(&self.rules, intent, locked).await?;

        let scopes = probe.scopes().union(&self.plan.declared).cloned().collect();
        Ok(Declared::new(scopes))
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let mut effects = Rules::<T>::check(&self.rules, intent, joined, locked).await?;

        let planned =
            self.plan.check.as_ref().map_err(|refusal| RuleError::Refused(refusal.clone()))?;
        for (scope, deltas) in planned.deltas() {
            for delta in deltas {
                effects.push(scope.clone(), delta.clone());
            }
        }
        Ok(effects)
    }
}
