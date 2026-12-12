use std::collections::BTreeMap;

use crate::declarations::names::Name;
use crate::declarations::pattern::Pattern;
use crate::errors::{RegistryError, Violation};
use crate::json::{Json, Object};
use crate::number::Number;

// One object of a registry document, read member by member: a member it does not declare is refused.
pub struct Members<'a> {
    place: String,
    object: &'a Object,
}

impl<'a> Members<'a> {
    pub fn new(value: &'a Json, place: &str, declared: &[&str]) -> Result<Self, RegistryError> {
        let Some(object) = value.as_object() else {
            let violation = Violation::Expected {
                expected: "an object",
                found: value.clone(),
            };
            return Err(RegistryError::new(place, violation));
        };
        if let Some((unknown, _)) =
            object.members().iter().find(|(key, _)| !declared.contains(&&**key))
        {
            return Err(RegistryError::new(
                place,
                Violation::UnknownMember(unknown.clone()),
            ));
        }

        Ok(Self {
            place: place.into(),
            object,
        })
    }

    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn within(&self, key: &str) -> String {
        format!("{}.{key}", self.place)
    }

    pub fn has(&self, key: &str) -> bool {
        self.object.get(key).is_some()
    }

    pub fn get(&self, key: &str) -> Option<&'a Json> {
        self.object.get(key)
    }

    pub fn required(&self, key: &str) -> Result<&'a Json, RegistryError> {
        self.object
            .get(key)
            .ok_or_else(|| RegistryError::new(&self.place, Violation::MissingMember(key.into())))
    }

    pub fn string(&self, key: &str) -> Result<Option<&'a str>, RegistryError> {
        let Some(value) = self.object.get(key) else {
            return Ok(None);
        };

        value.as_str().map(Some).ok_or_else(|| {
            RegistryError::new(
                &self.within(key),
                Violation::Expected {
                    expected: "a string",
                    found: value.clone(),
                },
            )
        })
    }

    pub fn required_string(&self, key: &str) -> Result<&'a str, RegistryError> {
        let value = self.required(key)?;

        value.as_str().ok_or_else(|| {
            let violation = Violation::Expected {
                expected: "a string",
                found: value.clone(),
            };
            RegistryError::new(&self.within(key), violation)
        })
    }

    pub fn name(&self, key: &str, grammar: Name) -> Result<&'a str, RegistryError> {
        let name = self.required_string(key)?;
        if !grammar.admits(name) {
            return Err(RegistryError::new(&self.within(key), grammar.refusal(name)));
        }

        Ok(name)
    }

    pub fn pattern(&self, key: &str) -> Result<Option<Pattern>, RegistryError> {
        let Some(source) = self.string(key)? else {
            return Ok(None);
        };

        let pattern = Pattern::new(source)
            .map_err(|error| RegistryError::new(&self.within(key), Violation::Pattern(error)))?;
        Ok(Some(pattern))
    }

    pub fn boolean(&self, key: &str) -> Result<Option<bool>, RegistryError> {
        match self.object.get(key) {
            None => Ok(None),
            Some(Json::Bool(value)) => Ok(Some(*value)),
            Some(
                found @ (Json::Null
                | Json::Number(_)
                | Json::String(_)
                | Json::Array(_)
                | Json::Object(_)),
            ) => {
                let violation = Violation::Expected {
                    expected: "a boolean",
                    found: found.clone(),
                };
                Err(RegistryError::new(&self.within(key), violation))
            }
        }
    }

    pub fn truth(&self, key: &str) -> Result<bool, RegistryError> {
        match self.object.get(key) {
            None => Ok(false),
            Some(Json::Bool(true)) => Ok(true),
            Some(
                found @ (Json::Bool(false)
                | Json::Null
                | Json::Number(_)
                | Json::String(_)
                | Json::Array(_)
                | Json::Object(_)),
            ) => {
                let violation = Violation::Expected {
                    expected: "true or absent",
                    found: found.clone(),
                };
                Err(RegistryError::new(&self.within(key), violation))
            }
        }
    }

    pub fn number(&self, key: &str) -> Result<Option<Number>, RegistryError> {
        let Some(value) = self.object.get(key) else {
            return Ok(None);
        };

        value.as_number().map(Some).ok_or_else(|| {
            RegistryError::new(
                &self.within(key),
                Violation::Expected {
                    expected: "a number",
                    found: value.clone(),
                },
            )
        })
    }

    pub fn count(&self, key: &str, least: u64) -> Result<Option<u64>, RegistryError> {
        let Some(value) = self.object.get(key) else {
            return Ok(None);
        };

        let count = value
            .as_number()
            .and_then(Number::safe_integer)
            .and_then(|count| u64::try_from(count).ok())
            .filter(|&count| count >= least);
        let Some(count) = count else {
            let not_a_count = Violation::NotACount {
                value: value.clone(),
                least,
                most: Number::MAX_SAFE_COUNT,
            };
            return Err(RegistryError::new(&self.within(key), not_a_count));
        };

        Ok(Some(count))
    }

    pub fn array(&self, key: &str) -> Result<Option<&'a [Json]>, RegistryError> {
        let Some(value) = self.object.get(key) else {
            return Ok(None);
        };

        value.as_array().map(Some).ok_or_else(|| {
            RegistryError::new(
                &self.within(key),
                Violation::Expected {
                    expected: "an array",
                    found: value.clone(),
                },
            )
        })
    }

    pub fn object(&self, key: &str) -> Result<Option<&'a Object>, RegistryError> {
        let Some(value) = self.object.get(key) else {
            return Ok(None);
        };

        value.as_object().map(Some).ok_or_else(|| {
            RegistryError::new(
                &self.within(key),
                Violation::Expected {
                    expected: "an object",
                    found: value.clone(),
                },
            )
        })
    }

    // An object of declarations keyed by name, each name of the grammar, in the bytewise order of names.
    pub fn declarations(
        &self,
        key: &str,
        grammar: Name,
    ) -> Result<Option<BTreeMap<&'a str, &'a Json>>, RegistryError> {
        let Some(object) = self.object(key)? else {
            return Ok(None);
        };
        if let Some((misnamed, _)) = object.members().iter().find(|(name, _)| !grammar.admits(name))
        {
            return Err(RegistryError::new(
                &self.within(key),
                grammar.refusal(misnamed),
            ));
        }

        Ok(Some(
            object.members().iter().map(|(name, declared)| (&**name, declared)).collect(),
        ))
    }

    // An array of at least `least` distinct strings, each of the grammar.
    pub fn names(
        &self,
        key: &str,
        grammar: Name,
        least: usize,
    ) -> Result<Option<Vec<&'a str>>, RegistryError> {
        let Some(items) = self.array(key)? else {
            return Ok(None);
        };
        let place = self.within(key);
        if items.len() < least {
            return Err(RegistryError::new(
                &place,
                Violation::TooFew {
                    length: items.len(),
                    least,
                },
            ));
        }

        let mut names: Vec<&str> = Vec::with_capacity(items.len());
        for item in items {
            let Some(name) = item.as_str() else {
                let violation = Violation::Expected {
                    expected: "an array of strings",
                    found: item.clone(),
                };
                return Err(RegistryError::new(&place, violation));
            };
            if !grammar.admits(name) {
                return Err(RegistryError::new(&place, grammar.refusal(name)));
            }
            if names.contains(&name) {
                return Err(RegistryError::new(&place, Violation::Repeated(name.into())));
            }
            names.push(name);
        }

        Ok(Some(names))
    }

    // A literal property path: a nonempty array of member names.
    pub fn path(&self, key: &str) -> Result<Box<[Box<str>]>, RegistryError> {
        let Some(items) = self.array(key)? else {
            return Err(RegistryError::new(
                &self.place,
                Violation::MissingMember(key.into()),
            ));
        };
        let place = self.within(key);
        if items.is_empty() {
            return Err(RegistryError::new(
                &place,
                Violation::TooFew {
                    length: 0,
                    least: 1,
                },
            ));
        }

        let mut path = Vec::with_capacity(items.len());
        for item in items {
            let Some(name) = item.as_str().filter(|name| Name::Member.admits(name)) else {
                return Err(RegistryError::new(
                    &place,
                    Violation::NotAPathStep(item.clone()),
                ));
            };
            path.push(Box::from(name));
        }

        Ok(path.into_boxed_slice())
    }
}
