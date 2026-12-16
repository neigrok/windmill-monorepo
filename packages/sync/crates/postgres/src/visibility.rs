use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::{TypeDecl, Visibility};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};

use crate::columns::Column;
use crate::errors::ColumnError;

// The rule each type's `visible` flags follow, spelled so that two registries with one rule spell it alike.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisibilityRules {
    rules: BTreeMap<Box<str>, Canonical>,
}

impl VisibilityRules {
    pub fn new(registry: &Registry) -> Self {
        let rules = registry.types().iter().map(|declared| {
            let rule = Canonical::new(&Self::spelled(declared));
            (Box::from(declared.name()), rule)
        });

        Self {
            rules: rules.collect(),
        }
    }

    // `"always"`, `"alive"`, `"holding"` any register or text whatever its name, or the fields one of which
    // is set.
    pub fn spelled(declared: &TypeDecl) -> Json {
        let fields = match declared.visibility() {
            Visibility::Always => return Json::String("always".into()),
            Visibility::WhileAlive => return Json::String("alive".into()),
            Visibility::WhileHolding => return Json::String("holding".into()),
            Visibility::WhileSet(fields) => fields,
        };

        let names = fields.iter().filter_map(|id| declared.field_by_id(*id));
        let names: BTreeSet<&str> = names.map(|field| field.name()).collect();
        let names = names.into_iter().map(|name| Json::String(name.into())).collect();
        Json::Object(Object::new(BTreeMap::from([(
            Box::from("set"),
            Json::Array(names),
        )])))
    }

    // As `sync.meta` keeps them: `{type: rule}`.
    pub fn decode(text: &str) -> Result<Self, ColumnError> {
        let column = Column::new("sync.meta.visibility");
        let rules = column.json(text)?;
        let Some(rules) = rules.as_object() else {
            return Err(column.unexpected(rules.kind().into(), "an object"));
        };

        let rules = rules.members().iter().map(|(name, rule)| (name.clone(), Canonical::new(rule)));
        Ok(Self {
            rules: rules.collect(),
        })
    }

    pub fn encode(&self) -> Canonical {
        let mut rules = ObjectWriter::new();
        for (name, rule) in &self.rules {
            rules.canonical(name, rule);
        }
        rules.finish()
    }

    pub fn type_names(&self) -> Vec<&str> {
        self.rules.keys().map(|name| &**name).collect()
    }

    // Of the types a store holds rows of, those whose flags were derived by another rule than this one's,
    // or by none that was recorded. A type these rules do not name has no flag anyone reads.
    pub fn find_stale(
        &self,
        recorded: &Self,
        held_types: &BTreeSet<String>,
    ) -> Vec<StaleVisibility> {
        let mut stale = Vec::new();
        for (name, rule) in &self.rules {
            let recorded_rule = recorded.rules.get(name);
            if recorded_rule != Some(rule) && held_types.contains(&**name) {
                stale.push(StaleVisibility::new(
                    name,
                    recorded_rule.cloned(),
                    rule.clone(),
                ));
            }
        }
        stale
    }

    // Whether a rule on record would give way to another one, which a service beside this one may follow:
    // a type nobody recorded a rule for is one that no running service declares.
    pub fn replaces(&self, recorded: &Self) -> bool {
        self.rules
            .iter()
            .any(|(name, rule)| recorded.rules.get(name).is_some_and(|recorded| recorded != rule))
    }

    // These rules over the ones recorded, whose other types keep theirs.
    pub fn over(&self, recorded: &Self) -> Self {
        let mut rules = recorded.rules.clone();
        rules.extend(self.rules.clone());
        Self { rules }
    }

    // The rules without those of the types whose flags are about to change.
    pub fn without(&self, stale: &[StaleVisibility]) -> Self {
        let mut rules = self.rules.clone();
        for stale in stale {
            rules.remove(stale.type_name());
        }
        Self { rules }
    }
}

// A type whose stored flags follow the rule recorded for it, if any is, and not the one declared now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleVisibility {
    type_name: Box<str>,
    recorded: Option<Canonical>,
    declared: Canonical,
}

impl StaleVisibility {
    pub fn new(type_name: &str, recorded: Option<Canonical>, declared: Canonical) -> Self {
        Self {
            type_name: type_name.into(),
            recorded,
            declared,
        }
    }

    pub fn type_name(&self) -> &str {
        &self.type_name
    }
}

impl fmt::Display for StaleVisibility {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let recorded = self.recorded.as_ref().map_or("none on record", Canonical::as_str);
        let declared = self.declared.as_str();
        write!(
            formatter,
            "{} by {declared}, where the store's rule is {recorded}",
            self.type_name
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Dots are visible while they hold a field, pins as their rule says.
    fn registry(pin_rule: &str) -> Registry {
        let document = format!(
            r#"{{
                "registry": "mini", "version": 1, "minVersion": 1, "products": {{"p": {{}}}}, "commands": [],
                "types": [
                    {{"type": "day", "scope": "product:p", "identity": "keyed", "idPattern": "^d[0-9]$", "life": true,
                     "deadRows": "spent", "origins": ["replica"], "fields": {{"score": {{"kind": "lww", "writer": "client"}}}}}},
                    {{"type": "dot", "scope": "product:p", "identity": "keyed", "idPattern": "^d[0-9]$", "life": false,
                     "origins": ["replica"],
                     "fields": {{"size": {{"kind": "lww", "writer": "client"}}, "ink": {{"kind": "lww", "writer": "client"}}}}}},
                    {{"type": "pin", "scope": "product:p", "identity": "keyed", "idPattern": "^p[0-9]$", "life": false,
                     "origins": ["replica"], {pin_rule}
                     "fields": {{"done": {{"kind": "lww", "writer": "client"}}, "memo": {{"kind": "lww", "writer": "client"}}}}}},
                    {{"type": "title", "scope": "product:p", "identity": "singleton", "singletonId": "title", "idPattern": "^title$", "life": false,
                     "origins": ["replica"], "fields": {{"text": {{"kind": "lww", "writer": "client"}}}}}}
                ]
            }}"#
        );
        Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn a_rule_is_spelled_by_what_makes_a_record_visible_and_read_back_as_spelled() {
        let memo_then_done = VisibilityRules::new(&registry(r#""visibleWhen": ["memo", "done"],"#));
        let done_then_memo = VisibilityRules::new(&registry(r#""visibleWhen": ["done", "memo"],"#));

        let spelled = memo_then_done.encode();

        assert_eq!(
            spelled.as_str(),
            r#"{"day":"alive","dot":"holding","pin":{"set":["done","memo"]},"title":"always"}"#
        );
        assert_eq!(done_then_memo, memo_then_done);
        assert_eq!(
            VisibilityRules::decode(spelled.as_str()).unwrap(),
            memo_then_done
        );
    }

    #[test]
    fn a_field_more_or_less_is_no_other_rule_of_a_type_visible_while_it_holds_any() {
        let document = include_str!("../../../../api-contract/sync/roadmap.registry.json");
        let without_mark = document.replacen(r#""mark": {"#, r#""tick": {"#, 1);
        assert_ne!(without_mark, document, "progress is declared as read here");
        let registries = [document, &without_mark]
            .map(|document| Registry::load(&Json::parse(document.as_bytes()).unwrap()).unwrap());
        let [declared, other_field] = registries.each_ref().map(VisibilityRules::new);
        let held = BTreeSet::from(["progress".to_string()]);

        assert_eq!(other_field.find_stale(&declared, &held), []);
        assert!(!other_field.replaces(&declared));
    }

    #[test]
    fn only_a_type_held_under_another_rule_or_under_none_recorded_is_stale() {
        let recorded =
            VisibilityRules::decode(r#"{"dot":"holding","gone":"alive","pin":{"set":["done"]}}"#)
                .unwrap();
        let declared = VisibilityRules::new(&registry(r#""visibleWhen": ["done", "memo"],"#));
        let held = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();

        let of_every_type = declared.find_stale(&recorded, &held(&["day", "dot", "gone", "pin"]));
        let of_types_alike = declared.find_stale(&recorded, &held(&["dot", "gone"]));

        let rule = |text: &str| Canonical::parse(text.as_bytes()).unwrap();
        assert_eq!(
            of_every_type,
            [
                StaleVisibility::new("day", None, rule(r#""alive""#)),
                StaleVisibility::new(
                    "pin",
                    Some(rule(r#"{"set":["done"]}"#)),
                    rule(r#"{"set":["done","memo"]}"#)
                ),
            ]
        );
        assert_eq!(of_types_alike, []);
        assert_eq!(
            declared.over(&recorded).without(&of_every_type).encode().as_str(),
            r#"{"dot":"holding","gone":"alive","title":"always"}"#
        );
    }
}
