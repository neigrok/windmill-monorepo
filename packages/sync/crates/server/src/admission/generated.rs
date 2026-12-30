use std::collections::BTreeMap;

use sync_core::codes::RefusalCode;
use sync_core::declarations::fields::Writer;
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeKey;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;

use crate::admission::delta_shape::DeltaShape;
use crate::admission::effects::Targets;
use crate::admission::working::{Effect, ScopedEffects};
use crate::errors::{FaultCause, RuleError, StoreFault};
use crate::refusal::Refusal;

// Step 8 over generated deltas: the declared scopes they may reach, and the bytes they may take.
pub struct EffectShape<'e> {
    registry: &'e Registry,
    origin: &'e ScopeKey,
    targets: &'e Targets,
    bound: ByteCount,
}

// Effects shaped in admission order up to the scope that stops them; earlier identities answer before that stop.
#[derive(Debug)]
pub struct Shaped {
    effects: ScopedEffects,
    bytes: ByteCount,
    stop: Option<RuleError>,
}

impl<'e> EffectShape<'e> {
    pub fn new(
        registry: &'e Registry,
        origin: &'e ScopeKey,
        targets: &'e Targets,
        bound: ByteCount,
    ) -> Self {
        Self {
            registry,
            origin,
            targets,
            bound,
        }
    }

    // `generated` is what earlier passes of this admission took of the one budget.
    pub fn shape(&self, effects: ScopedEffects, generated: ByteCount) -> Shaped {
        let mut bytes = generated;
        let mut stop = None;
        let mut shaped = 0;
        for (scope, deltas) in effects.in_order() {
            match self.shape_scope(scope, deltas, bytes) {
                Ok(taken) => bytes = taken,
                Err(stopped) => {
                    stop = Some(stopped);
                    break;
                }
            }
            shaped += 1;
        }

        Shaped {
            effects: effects.first(shaped),
            bytes,
            stop,
        }
    }

    // One scope's deltas, each held to an intent's own rules and then to the budget.
    pub fn shape_scope(
        &self,
        scope: &ScopeKey,
        effects: &[Effect],
        generated: ByteCount,
    ) -> Result<ByteCount, RuleError> {
        if scope != self.origin && !self.targets.scopes().contains(scope) {
            let scope = Box::new(scope.clone());
            let fault = StoreFault::Fault(FaultCause::UndeclaredEffect { scope });
            return Err(RuleError::Store(fault));
        }

        let Some(kind) = self.registry.scope_kind(&scope.place().reference()) else {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        };
        let delta_shape = DeltaShape::new(self.registry, kind, Writer::Server);

        let mut bytes = generated.get();
        for effect in effects {
            let type_decl = effect.delta().type_decl();
            if let Err(foreign) = self.registry.check_declared(type_decl) {
                let fault = StoreFault::Fault(FaultCause::ForeignEffect(Box::new(foreign)));
                return Err(RuleError::Store(fault));
            }

            let wire = effect.to_json();
            if wire.holds_nul() {
                return Err(Refusal::new(RefusalCode::Invalid).into());
            }
            delta_shape.check(effect.delta())?;

            let counted = BTreeMap::from([
                (Box::from("scope"), Json::String(scope.as_str().into())),
                (Box::from("delta"), wire),
            ]);
            let counted = Canonical::new(&Json::Object(Object::new(counted)));
            bytes = bytes.saturating_add(counted.as_str().len());
            if bytes > self.bound.get() {
                return Err(Refusal::new(RefusalCode::TooLarge).into());
            }
        }
        Ok(ByteCount::new(bytes))
    }
}

impl Shaped {
    pub fn effects(&self) -> &ScopedEffects {
        &self.effects
    }

    // Every byte this admission has generated so far.
    pub fn bytes(&self) -> ByteCount {
        self.bytes
    }

    pub fn into_stop(self) -> Option<RuleError> {
        self.stop
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sync_core::id::AccountId;

    use sync_core::errors::ForeignDeclaration;

    use super::*;
    use crate::admission::effects::Declarations;
    use crate::admission::scopes::KnownScopes;
    use crate::ports::product::{Declared, ServerDelta};

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn check(registry: &Registry, delta: &str) -> Effect {
        let delta = Json::parse(delta.as_bytes()).unwrap();
        Effect::Check(ServerDelta::decode(registry, &delta).unwrap())
    }

    #[test]
    fn a_generated_delta_is_held_to_the_rules_of_an_intents_own() {
        let registry = probe();
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let overlay = ScopeKey::parse("acct:John Doe/overlay/b_00000001").unwrap();
        let declared = Declared::new(BTreeSet::from([tree.clone(), overlay.clone()]));
        let johns_scopes = KnownScopes::new(&AccountId::new("John Doe").unwrap());
        let targets = Declarations::new(&product, &[declared], None).settled(&johns_scopes);
        let bound = ByteCount::new(1_000);
        let shape = EffectShape::new(&registry, &product, &targets, bound);

        let stopped = [
            (&tree, r#"{"t": "card", "id": "card0001", "life": ["alive", null], "born": null}"#),
            (&tree, r#"{"t": "tag", "id": "No spaces", "life": ["alive", null], "born": null}"#),
            (&tree, r#"{"t": "meta", "id": "meta", "f": {"title": ["Thirteen char", null]}}"#),
            (&tree, r#"{"t": "meta", "id": "meta", "f": {"title": ["Pl\u0000an", null]}}"#),
            (&overlay, r#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "a\u0000", "base": {"rev": 0}}}}"#),
            (&overlay, r#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "a", "base": {"text": "\u0000"}}}}"#),
            (&product, r#"{"t": "fact", "id": "2000-01-01", "life": ["alive", null], "f": {"value": [1, null]}}"#),
            (&product, r#"{"t": "lap", "id": "lap00001"}"#),
        ]
        .map(|(scope, delta)| shape.shape_scope(scope, &[check(&registry, delta)], ByteCount::new(0)));
        let server_field = check(
            &registry,
            r#"{"t": "meta", "id": "meta", "f": {"visibility": ["public", null]}}"#,
        );
        let shaped = shape.shape_scope(&tree, &[server_field], ByteCount::new(0));

        let invalid = || Err(RuleError::Refused(Refusal::new(RefusalCode::Invalid)));
        assert_eq!(stopped, [(); 8].map(|()| invalid()));
        let counted = r#"{"delta":{"f":{"visibility":["public",null]},"id":"meta","t":"meta"},"scope":"tree:b_00000001"}"#;
        assert_eq!(shaped, Ok(ByteCount::new(counted.len())));
    }

    #[test]
    fn an_effect_built_under_any_load_of_the_registry_is_shaped_and_under_another_is_a_fault_naming_both()
     {
        let registry = probe();
        let document = include_str!("../../../../../api-contract/sync/probe.registry.json");
        let done_domain = r#"{ "type": "boolean", "nullable": true } }"#;
        let defaulted_done = r#"{ "type": "boolean", "nullable": true }, "default": false }"#;
        let other_document = document.replacen(done_domain, defaulted_done, 1);
        let other_registry =
            Registry::load(&Json::parse(other_document.as_bytes()).unwrap()).unwrap();

        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let declared = Declared::new(BTreeSet::from([tree.clone()]));
        let johns_scopes = KnownScopes::new(&AccountId::new("John Doe").unwrap());
        let targets = Declarations::new(&product, &[declared], None).settled(&johns_scopes);
        let shape = EffectShape::new(&registry, &product, &targets, ByteCount::new(1_000));

        let title = r#"{"t": "meta", "id": "meta", "f": {"title": ["Plan", null]}}"#;
        let second_load = shape.shape_scope(&tree, &[check(&probe(), title)], ByteCount::new(0));
        let other = shape.shape_scope(&tree, &[check(&other_registry, title)], ByteCount::new(0));

        let counted = r#"{"delta":{"f":{"title":["Plan",null]},"id":"meta","t":"meta"},"scope":"tree:b_00000001"}"#;
        let foreign =
            ForeignDeclaration::new("meta", registry.fingerprint(), other_registry.fingerprint());
        let fault = StoreFault::Fault(FaultCause::ForeignEffect(Box::new(foreign)));
        assert_eq!(
            [second_load, other],
            [
                Ok(ByteCount::new(counted.len())),
                Err(RuleError::Store(fault))
            ]
        );
    }

    #[test]
    fn both_passes_share_one_budget_and_a_stop_keeps_the_scopes_before_it() {
        let registry = probe();
        let product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let first_tree = ScopeKey::parse("tree:b_00000001").unwrap();
        let second_tree = ScopeKey::parse("tree:b_00000002").unwrap();
        let undeclared_tree = ScopeKey::parse("tree:b_00000003").unwrap();
        let declared = Declared::new(BTreeSet::from([first_tree.clone(), second_tree.clone()]));
        let johns_scopes = KnownScopes::new(&AccountId::new("John Doe").unwrap());
        let targets = Declarations::new(&product, &[declared], None).settled(&johns_scopes);
        let titled = |scopes: &[&ScopeKey]| {
            let title = r#"{"t": "meta", "id": "meta", "f": {"title": ["Plan", null]}}"#;
            let effects =
                scopes.iter().map(|scope| ((*scope).clone(), vec![check(&registry, title)]));
            ScopedEffects::new(&product, effects.collect())
        };
        let shaped = |bound: usize, effects: ScopedEffects, generated: ByteCount| {
            let bound = ByteCount::new(bound);
            let shape = EffectShape::new(&registry, &product, &targets, bound);
            let shaped = shape.shape(effects, generated);
            let scopes: Vec<String> =
                shaped.effects().in_order().map(|(scope, _)| scope.to_string()).collect();
            (scopes, shaped.bytes(), shaped.into_stop())
        };

        let one = r#"{"delta":{"f":{"title":["Plan",null]},"id":"meta","t":"meta"},"scope":"tree:b_00000001"}"#;
        let one = one.len();
        let nothing = ByteCount::new(0);
        let both = [&first_tree, &second_tree];
        let at_bound = shaped(2 * one, titled(&both), nothing);
        let past_bound = shaped(2 * one - 1, titled(&both), nothing);
        let second_pass = shaped(2 * one, titled(&[&first_tree]), ByteCount::new(one + 1));
        let undeclared = shaped(3 * one, titled(&[&second_tree, &undeclared_tree]), nothing);

        let too_large = || Some(RuleError::Refused(Refusal::new(RefusalCode::TooLarge)));
        let first = || "tree:b_00000001".to_string();
        let second = || "tree:b_00000002".to_string();
        let scope = Box::new(undeclared_tree.clone());
        let fault = StoreFault::Fault(FaultCause::UndeclaredEffect { scope });
        assert_eq!(
            at_bound,
            (vec![first(), second()], ByteCount::new(2 * one), None)
        );
        assert_eq!(
            past_bound,
            (vec![first()], ByteCount::new(one), too_large())
        );
        assert_eq!(
            second_pass,
            (Vec::new(), ByteCount::new(one + 1), too_large())
        );
        assert_eq!(
            undeclared,
            (
                vec![second()],
                ByteCount::new(one),
                Some(RuleError::Store(fault))
            )
        );
    }
}
