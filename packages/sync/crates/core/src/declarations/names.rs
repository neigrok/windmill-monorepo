use std::collections::BTreeMap;

use crate::errors::{RegistryError, Violation};
use crate::id::{CommandId, FieldId, ProductId, ProductName, TypeId};
use crate::json::Json;

// The grammars of a registry's names: what a registry, product, member, command, code or derive fallback may be called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    Registry,
    Product,
    Member,
    Command,
    Code,
    Fallback,
    Text,
}

impl Name {
    pub fn admits(self, text: &str) -> bool {
        let starts_lower = text.bytes().next().is_some_and(|byte| byte.is_ascii_lowercase());

        match self {
            Self::Registry => {
                starts_lower
                    && text.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
            }
            Self::Product => ProductName::new(text).is_ok(),
            Self::Member => starts_lower && text.bytes().all(|byte| byte.is_ascii_alphanumeric()),
            Self::Command => text.split_once('.').is_some_and(|(product, name)| {
                Self::Product.admits(product) && Self::Member.admits(name)
            }),
            Self::Code => starts_lower && Self::Fallback.admits(text),
            Self::Fallback => text.split('-').all(|word| {
                !word.is_empty()
                    && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            }),
            Self::Text => true,
        }
    }

    pub fn grammar(self) -> &'static str {
        match self {
            Self::Registry => "^[a-z][a-z0-9-]*$",
            Self::Product => "^[a-z][a-z0-9]*$",
            Self::Member => "^[a-z][A-Za-z0-9]*$",
            Self::Command => "^[a-z][a-z0-9]*\\.[a-z][A-Za-z0-9]*$",
            Self::Code => "^[a-z][a-z0-9]*(-[a-z0-9]+)*$",
            Self::Fallback => "^[a-z0-9]+(-[a-z0-9]+)*$",
            Self::Text => "any string",
        }
    }

    pub fn refusal(self, name: &str) -> Violation {
        Violation::NotAName {
            name: name.into(),
            grammar: self.grammar(),
        }
    }
}

// The registry's names, each interned to its id by its rank in its map's name order. Past an id's range there is no Names.
pub struct Names<'a> {
    products: BTreeMap<&'a str, ProductId>,
    types: BTreeMap<&'a str, TypeId>,
    commands: BTreeMap<&'a str, CommandId>,
}

impl<'a> Names<'a> {
    pub fn new(
        product_documents: &BTreeMap<&'a str, &Json>,
        type_documents: &BTreeMap<&'a str, &Json>,
        command_documents: &BTreeMap<&'a str, &Json>,
    ) -> Result<Self, RegistryError> {
        let products = product_documents
            .keys()
            .enumerate()
            .map(|(rank, name)| u16::try_from(rank).map(|rank| (*name, ProductId::new(rank))))
            .collect::<Result<BTreeMap<_, _>, _>>();
        let Ok(products) = products else {
            let violation = Violation::TooMany {
                what: "products",
                length: product_documents.len(),
                most: ProductId::MAX_COUNT,
            };
            return Err(RegistryError::new("products", violation));
        };

        let types = type_documents
            .keys()
            .enumerate()
            .map(|(rank, name)| u16::try_from(rank).map(|rank| (*name, TypeId::new(rank))))
            .collect::<Result<BTreeMap<_, _>, _>>();
        let Ok(types) = types else {
            let violation = Violation::TooMany {
                what: "types",
                length: type_documents.len(),
                most: TypeId::MAX_COUNT,
            };
            return Err(RegistryError::new("types", violation));
        };

        let commands = command_documents
            .keys()
            .enumerate()
            .map(|(rank, name)| u16::try_from(rank).map(|rank| (*name, CommandId::new(rank))))
            .collect::<Result<BTreeMap<_, _>, _>>();
        let Ok(commands) = commands else {
            let violation = Violation::TooMany {
                what: "commands",
                length: command_documents.len(),
                most: CommandId::MAX_COUNT,
            };
            return Err(RegistryError::new("commands", violation));
        };

        Ok(Self {
            products,
            types,
            commands,
        })
    }

    pub fn product_id(&self, name: &str, place: &str) -> Result<ProductId, RegistryError> {
        let Some(id) = self.products.get(name) else {
            return Err(RegistryError::new(
                place,
                Violation::UnknownProduct(name.into()),
            ));
        };

        Ok(*id)
    }

    pub fn type_id(&self, name: &str, place: &str) -> Result<TypeId, RegistryError> {
        let Some(id) = self.types.get(name) else {
            return Err(RegistryError::new(
                place,
                Violation::UnknownType(name.into()),
            ));
        };

        Ok(*id)
    }

    pub fn command_id(&self, name: &str, place: &str) -> Result<CommandId, RegistryError> {
        let Some(id) = self.commands.get(name) else {
            return Err(RegistryError::new(
                place,
                Violation::UnknownCommand(name.into()),
            ));
        };

        Ok(*id)
    }
}

// A type's fields, each interned to its id: they take consecutive ids in name order from the type's first one.
pub struct FieldNames<'a> {
    ids: BTreeMap<&'a str, FieldId>,
}

impl<'a> FieldNames<'a> {
    pub fn new(
        field_documents: &BTreeMap<&'a str, &Json>,
        first: usize,
        place: &str,
    ) -> Result<Self, RegistryError> {
        let ids = field_documents
            .keys()
            .enumerate()
            .map(|(rank, name)| u16::try_from(first + rank).map(|id| (*name, FieldId::new(id))))
            .collect::<Result<BTreeMap<_, _>, _>>();
        let Ok(ids) = ids else {
            let violation = Violation::TooMany {
                what: "fields",
                length: first + field_documents.len(),
                most: FieldId::MAX_COUNT,
            };
            return Err(RegistryError::new(place, violation));
        };

        Ok(Self { ids })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.ids.contains_key(name)
    }

    pub fn field_id(&self, name: &str, place: &str) -> Result<FieldId, RegistryError> {
        let Some(id) = self.ids.get(name) else {
            return Err(RegistryError::new(
                place,
                Violation::UnknownField(name.into()),
            ));
        };

        Ok(*id)
    }

    pub fn field_ids(&self, names: &[&str], place: &str) -> Result<Box<[FieldId]>, RegistryError> {
        names.iter().map(|name| self.field_id(name, place)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_grammar_admits_only_the_names_it_spells_and_a_refusal_quotes_it() {
        let candidates = [
            "mini",
            "p7",
            "moveCard",
            "probe-2",
            "a--b",
            "-a",
            "7-up",
            "Probe",
            "probe.moveCard",
            "probe.Move",
            "",
        ];
        let grammars = [
            Name::Registry,
            Name::Product,
            Name::Member,
            Name::Command,
            Name::Code,
            Name::Fallback,
            Name::Text,
        ];

        let admitted = grammars.map(|grammar| {
            candidates
                .iter()
                .copied()
                .filter(|candidate| grammar.admits(candidate))
                .collect::<Vec<_>>()
        });
        let refusal = Name::Code.refusal("Probe").to_string();

        assert_eq!(
            admitted,
            [
                vec!["mini", "p7", "probe-2", "a--b"],
                vec!["mini", "p7"],
                vec!["mini", "p7", "moveCard"],
                vec!["probe.moveCard"],
                vec!["mini", "p7", "probe-2"],
                vec!["mini", "p7", "probe-2", "7-up"],
                candidates.to_vec(),
            ]
        );
        assert_eq!(
            refusal,
            r#""Probe" does not match ^[a-z][a-z0-9]*(-[a-z0-9]+)*$"#
        );
    }

    #[test]
    fn names_past_an_ids_range_are_refused_naming_the_range() {
        let names: Vec<String> = (0..=65_536).map(|rank| format!("n{rank}")).collect();
        let past_range: BTreeMap<&str, &Json> =
            names.iter().map(|name| (name.as_str(), &Json::Null)).collect();
        let one = BTreeMap::from([("card", &Json::Null)]);

        let refusals = [
            Names::new(&past_range, &one, &one).err(),
            Names::new(&one, &past_range, &one).err(),
            Names::new(&one, &one, &past_range).err(),
            FieldNames::new(&past_range, 0, "types.card").err(),
        ];

        let too_many = |what| Violation::TooMany {
            what,
            length: 65_537,
            most: 65_536,
        };
        assert_eq!(
            refusals,
            [
                Some(RegistryError::new("products", too_many("products"))),
                Some(RegistryError::new("types", too_many("types"))),
                Some(RegistryError::new("commands", too_many("commands"))),
                Some(RegistryError::new("types.card", too_many("fields"))),
            ]
        );
    }
}
