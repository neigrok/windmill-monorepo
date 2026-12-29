use std::collections::BTreeMap;

use crate::declarations::names::Name;
use crate::declarations::pattern::Pattern;
use crate::declarations::reader::Members;
use crate::errors::{RegistryError, ValueError, ValueFault, Violation};
use crate::jcs::Canonical;
use crate::json::{Json, Object};
use crate::number::Number;
use crate::stamp::Stamp;

#[derive(Clone, Debug, PartialEq)]
pub struct Domain {
    nullable: bool,
    shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    String {
        values: Option<Box<[Box<str>]>>,
        pattern: Option<Pattern>,
        bounds: Option<Bounds>,
    },
    Number {
        integer: bool,
        min: Option<Number>,
        max: Option<Number>,
        quantum: Option<Quantum>,
    },
    Boolean,
    FracKey,
    Stamp,
    Id,
    Json,
    Array {
        items: Box<Domain>,
        max_items: Option<u64>,
    },
    Object {
        properties: BTreeMap<Box<str>, Domain>,
        required: Box<[Box<str>]>,
    },
}

// The `type` a domain declares, which decides its members and its shape once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainKind {
    String,
    Number,
    Boolean,
    FracKey,
    Stamp,
    Id,
    Json,
    Array,
    Object,
}

impl Domain {
    pub fn new(value: &Json, place: &str) -> Result<Self, RegistryError> {
        let Some(object) = value.as_object() else {
            let violation = Violation::Expected {
                expected: "an object",
                found: value.clone(),
            };
            return Err(RegistryError::new(place, violation));
        };
        let Some(kind) = object.get("type").and_then(Json::as_str) else {
            return Err(RegistryError::new(
                place,
                Violation::MissingMember("type".into()),
            ));
        };
        let kind = DomainKind::new(kind, place)?;

        let members = Members::new(value, place, kind.members())?;
        let nullable = members.boolean("nullable")?.unwrap_or(false);
        let shape = Shape::new(kind, &members)?;

        Ok(Self { nullable, shape })
    }

    pub fn nullable(&self) -> bool {
        self.nullable
    }

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    // The domain a path reaches: None once a json domain opens the shape, Err at the step leaving the objects.
    pub fn along<'a>(&'a self, path: &[Box<str>]) -> Result<Option<&'a Domain>, usize> {
        let mut current = self;
        for (step, name) in path.iter().enumerate() {
            match &current.shape {
                Shape::Json => return Ok(None),
                Shape::Object { properties, .. } => {
                    let Some(property) = properties.get(name) else {
                        return Err(step);
                    };
                    current = property;
                }
                Shape::String { .. }
                | Shape::Number { .. }
                | Shape::Boolean
                | Shape::FracKey
                | Shape::Stamp
                | Shape::Id
                | Shape::Array { .. } => return Err(step),
            }
        }

        Ok(Some(current))
    }

    // A value with every number of it rounded to its domain's quantum, at any depth. A value off its domain's shape is left as it is, for admission to refuse.
    pub fn rounded(&self, value: &Json) -> Json {
        match (&self.shape, value) {
            (
                Shape::Number {
                    quantum: Some(quantum),
                    ..
                },
                Json::Number(number),
            ) => {
                // A step that takes a number past the finite ones leaves it as it came.
                let rounded = Number::new(quantum.round(*number));
                rounded.map_or_else(|_| value.clone(), Json::Number)
            }
            (Shape::Array { items, .. }, Json::Array(values)) => {
                Json::Array(values.iter().map(|value| items.rounded(value)).collect())
            }
            (Shape::Object { properties, .. }, Json::Object(object)) => {
                let members = object.members().iter().map(|(name, value)| {
                    let property = properties.get(name);
                    let rounded =
                        property.map_or_else(|| value.clone(), |inner| inner.rounded(value));
                    (name.clone(), rounded)
                });
                Json::Object(Object::gathered(members.collect()))
            }
            (
                Shape::String { .. }
                | Shape::Number { .. }
                | Shape::Boolean
                | Shape::FracKey
                | Shape::Stamp
                | Shape::Id
                | Shape::Json
                | Shape::Array { .. }
                | Shape::Object { .. },
                Json::Null
                | Json::Bool(_)
                | Json::Number(_)
                | Json::String(_)
                | Json::Array(_)
                | Json::Object(_),
            ) => value.clone(),
        }
    }

    pub fn check(&self, value: &Json) -> Result<(), ValueError> {
        if matches!(value, Json::Null) && self.nullable {
            return Ok(());
        }
        if matches!(value, Json::Null) {
            return Err(ValueError::new(ValueFault::Null));
        }

        self.shape.check(value)
    }
}

impl Shape {
    const ORDER_KEY_DIGITS: &[u8] =
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

    pub fn new(kind: DomainKind, members: &Members<'_>) -> Result<Self, RegistryError> {
        match kind {
            DomainKind::String => {
                let values = members.names("enum", Name::Text, 1)?;
                let pattern = members.pattern("pattern")?;

                Ok(Self::String {
                    values: values.map(|values| values.into_iter().map(Box::from).collect()),
                    pattern,
                    bounds: Bounds::new(members)?,
                })
            }
            DomainKind::Number => {
                let quantum = members
                    .number("quantum")?
                    .map(|step| Quantum::new(step, &members.within("quantum")))
                    .transpose()?;

                Ok(Self::Number {
                    integer: members.boolean("integer")?.unwrap_or(false),
                    min: members.number("min")?,
                    max: members.number("max")?,
                    quantum,
                })
            }
            DomainKind::Array => {
                let items = Domain::new(members.required("items")?, &members.within("items"))?;

                Ok(Self::Array {
                    items: Box::new(items),
                    max_items: members.count("maxItems", 0)?,
                })
            }
            DomainKind::Object => {
                let Some(declared) = members.declarations("properties", Name::Member)? else {
                    let violation = Violation::MissingMember("properties".into());
                    return Err(RegistryError::new(members.place(), violation));
                };
                let mut properties = BTreeMap::new();
                for (name, property) in declared {
                    let place = format!("{}.{name}", members.within("properties"));
                    properties.insert(Box::from(name), Domain::new(property, &place)?);
                }

                let required = members.names("required", Name::Member, 0)?.unwrap_or_default();
                Ok(Self::Object {
                    properties,
                    required: required.into_iter().map(Box::from).collect(),
                })
            }
            DomainKind::Boolean => Ok(Self::Boolean),
            DomainKind::FracKey => Ok(Self::FracKey),
            DomainKind::Stamp => Ok(Self::Stamp),
            DomainKind::Id => Ok(Self::Id),
            DomainKind::Json => Ok(Self::Json),
        }
    }

    pub fn check(&self, value: &Json) -> Result<(), ValueError> {
        match (self, value) {
            (
                Self::String {
                    values,
                    pattern,
                    bounds,
                },
                Json::String(text),
            ) => {
                if values.as_ref().is_some_and(|values| !values.contains(text)) {
                    return Err(ValueError::new(ValueFault::NotOneOf(value.kind())));
                }
                if let Some(pattern) = pattern.as_ref().filter(|pattern| !pattern.matches(text)) {
                    return Err(ValueError::new(ValueFault::OffPattern(
                        pattern.source().into(),
                    )));
                }
                bounds.as_ref().map_or(Ok(()), |bounds| bounds.check(value))
            }
            (
                Self::Number {
                    integer,
                    min,
                    max,
                    quantum,
                },
                Json::Number(number),
            ) => {
                if *integer && number.safe_integer().is_none() {
                    return Err(ValueError::new(ValueFault::NotASafeInteger));
                }
                if let Some(min) = min.filter(|min| number.get() < min.get()) {
                    return Err(ValueError::new(ValueFault::Below { min: min.get() }));
                }
                if let Some(max) = max.filter(|max| number.get() > max.get()) {
                    return Err(ValueError::new(ValueFault::Above { max: max.get() }));
                }
                if let Some(quantum) = quantum.filter(|quantum| !quantum.admits(*number)) {
                    return Err(ValueError::new(ValueFault::OffQuantum {
                        step: quantum.step(),
                    }));
                }
                Ok(())
            }
            (Self::FracKey, Json::String(key)) => {
                let bytes = key.as_bytes();
                let integer_length = match bytes.first() {
                    Some(head @ b'a'..=b'z') => usize::from(head - b'a') + 2,
                    Some(head @ b'A'..=b'Z') => usize::from(b'Z' - head) + 2,
                    Some(_) | None => usize::MAX,
                };
                let smallest_integer = bytes.len() == 27
                    && bytes[0] == b'A'
                    && bytes[1..].iter().all(|&digit| digit == b'0');
                let digits = bytes.iter().all(|byte| Self::ORDER_KEY_DIGITS.contains(byte));
                let fraction = bytes.get(integer_length..);
                let trailing_zero = fraction.and_then(<[u8]>::last) == Some(&b'0');
                if !digits || fraction.is_none() || smallest_integer || trailing_zero {
                    return Err(ValueError::new(ValueFault::NotAnOrderKey(value.kind())));
                }
                Ok(())
            }
            (Self::Stamp, Json::String(stamp)) => match Stamp::parse(stamp) {
                Ok(_) => Ok(()),
                Err(_) => Err(ValueError::new(ValueFault::NotAStamp(value.kind()))),
            },
            (Self::Array { items, max_items }, Json::Array(values)) => {
                let items_length = values.len() as u64;
                if let Some(max_items) = max_items.filter(|&max_items| items_length > max_items) {
                    return Err(ValueError::new(ValueFault::TooManyItems {
                        items_length,
                        max_items,
                    }));
                }
                values.iter().enumerate().try_for_each(|(index, item)| {
                    items.check(item).map_err(|error| error.within(&index.to_string()))
                })
            }
            (
                Self::Object {
                    properties,
                    required,
                    ..
                },
                Json::Object(object),
            ) => {
                if let Some(missing) = required.iter().find(|name| object.get(name).is_none()) {
                    return Err(ValueError::new(ValueFault::MissingProperty(
                        missing.clone(),
                    )));
                }
                object.members().iter().try_for_each(|(key, inner)| {
                    let Some(property) = properties.get(key) else {
                        return Err(ValueError::new(ValueFault::UnknownProperty));
                    };
                    property.check(inner).map_err(|error| error.within(key))
                })
            }
            (Self::Boolean, Json::Bool(_)) | (Self::Id, Json::String(_)) | (Self::Json, _) => {
                Ok(())
            }
            (Self::String { .. } | Self::FracKey | Self::Stamp | Self::Id, _) => {
                Err(ValueError::new(ValueFault::NotAString(value.kind())))
            }
            (Self::Number { .. }, _) => Err(ValueError::new(ValueFault::NotANumber(value.kind()))),
            (Self::Boolean, _) => Err(ValueError::new(ValueFault::NotABoolean(value.kind()))),
            (Self::Array { .. }, _) => Err(ValueError::new(ValueFault::NotAnArray(value.kind()))),
            (Self::Object { .. }, _) => Err(ValueError::new(ValueFault::NotAnObject(value.kind()))),
        }
    }
}

impl DomainKind {
    pub fn new(kind: &str, place: &str) -> Result<Self, RegistryError> {
        match kind {
            "string" => Ok(Self::String),
            "number" => Ok(Self::Number),
            "boolean" => Ok(Self::Boolean),
            "fracKey" => Ok(Self::FracKey),
            "stamp" => Ok(Self::Stamp),
            "id" => Ok(Self::Id),
            "json" => Ok(Self::Json),
            "array" => Ok(Self::Array),
            "object" => Ok(Self::Object),
            other => Err(RegistryError::new(
                place,
                Violation::DomainType(other.into()),
            )),
        }
    }

    pub fn members(self) -> &'static [&'static str] {
        match self {
            Self::String => &["type", "nullable", "enum", "pattern", "unit", "min", "max"],
            Self::Number => &["type", "nullable", "integer", "min", "max", "quantum"],
            Self::Array => &["type", "nullable", "items", "maxItems"],
            Self::Object => &["type", "nullable", "properties", "required"],
            Self::Boolean | Self::FracKey | Self::Stamp | Self::Id | Self::Json => {
                &["type", "nullable"]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Chars,
    Bytes,
}

impl Unit {
    pub fn new(name: &str, place: &str) -> Result<Self, RegistryError> {
        match name {
            "chars" => Ok(Self::Chars),
            "bytes" => Ok(Self::Bytes),
            other => Err(RegistryError::new(
                place,
                Violation::NotOneOf(other.into(), "chars or bytes"),
            )),
        }
    }

    pub fn measure(self, text: &str) -> u64 {
        match self {
            Self::Chars => text.chars().count() as u64,
            Self::Bytes => text.len() as u64,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Chars => "chars",
            Self::Bytes => "bytes",
        }
    }
}

// A length bound in its stated unit: a string measures itself, any other value its JCS text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    unit: Unit,
    min: Option<u64>,
    max: Option<u64>,
}

impl Bounds {
    pub fn new(members: &Members<'_>) -> Result<Option<Self>, RegistryError> {
        let unit = members.string("unit")?;
        let unit = unit.map(|unit| Unit::new(unit, &members.within("unit"))).transpose()?;
        let min = members.count("min", 0)?;
        let max = members.count("max", 1)?;

        match (unit, min.or(max)) {
            (Some(unit), _) => Ok(Some(Self { unit, min, max })),
            (None, Some(bound)) => Err(RegistryError::new(
                members.place(),
                Violation::BoundWithoutUnit(bound),
            )),
            (None, None) => Ok(None),
        }
    }

    pub fn unit(&self) -> Unit {
        self.unit
    }

    pub fn max(&self) -> Option<u64> {
        self.max
    }

    // Whether a text outgrows the max, in the bounds' own unit.
    pub fn is_exceeded_by(&self, text: &str) -> bool {
        self.max.is_some_and(|max| self.unit.measure(text) > max)
    }

    pub fn check(&self, value: &Json) -> Result<(), ValueError> {
        if self.min.is_none() && self.max.is_none() {
            return Ok(());
        }

        let length = match value {
            Json::String(text) => self.unit.measure(text),
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => {
                let canonical = Canonical::new(value);
                self.unit.measure(canonical.as_str())
            }
        };
        if let Some(min) = self.min.filter(|&min| length < min) {
            return Err(ValueError::new(ValueFault::Shorter {
                length,
                min,
                unit: self.unit.name(),
            }));
        }
        if let Some(max) = self.max.filter(|&max| length > max) {
            return Err(ValueError::new(ValueFault::Longer {
                length,
                max,
                unit: self.unit.name(),
            }));
        }

        Ok(())
    }
}

// A number's step: a positive integer, or 1/k for an integer k.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantum(f64);

impl Quantum {
    pub fn new(step: Number, place: &str) -> Result<Self, RegistryError> {
        let step = step.get();
        let integral = step >= 1.0 && step.fract() == 0.0;
        let reciprocal = step > 0.0 && step < 1.0 && (1.0 / step).fract() == 0.0;
        if !(integral || reciprocal) {
            return Err(RegistryError::new(place, Violation::Quantum(step)));
        }

        Ok(Self(step))
    }

    pub fn step(&self) -> f64 {
        self.0
    }

    // A step rounds half away from zero, never to -0; a value with no more decimals than a 1/10^n step has stays.
    pub fn round(&self, value: Number) -> f64 {
        let value = value.get();
        if self.0.fract() == 0.0 {
            let scaled = value / self.0;
            let rounded = scaled.abs().round().copysign(scaled);
            if rounded == 0.0 {
                return 0.0;
            }
            return rounded * self.0;
        }

        let steps = (1.0 / self.0).round();
        let mut decimal_scale = 1.0_f64;
        for places in 0..=22_i64 {
            if steps == decimal_scale {
                let mut buffer = ryu_js::Buffer::new();
                let text = buffer.format_finite(value);
                let mantissa = text.split('e').next().unwrap_or(text);
                let exponent = text.split_once('e').map_or(0, |(_, exponent)| {
                    exponent.parse::<i64>().unwrap_or_default()
                });
                let fraction_digits =
                    mantissa.split_once('.').map_or(0, |(_, fraction)| fraction.len() as i64);
                if fraction_digits - exponent <= places {
                    return value;
                }
                break;
            }
            decimal_scale *= 10.0;
        }

        let scaled = value * steps;
        if !scaled.is_finite() {
            return value;
        }

        let rounded = scaled.abs().round().copysign(scaled);
        if rounded == 0.0 {
            return 0.0;
        }
        rounded / steps
    }

    pub fn admits(&self, value: Number) -> bool {
        self.round(value) == value.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_admits_the_values_inside_it_and_names_the_first_fault_of_one_outside() {
        let domain = |text: &str| Domain::new(&Json::parse(text.as_bytes()).unwrap(), "d").unwrap();
        let title = domain(r#"{"type":"string","unit":"chars","min":2,"max":4}"#);
        let stage = domain(r#"{"type":"string","enum":["draft","done"]}"#);
        let code = domain(r#"{"type":"string","pattern":"^[a-z]+$"}"#);
        let weight = domain(r#"{"type":"number","min":0,"max":500,"quantum":0.5,"nullable":true}"#);
        let reps = domain(r#"{"type":"number","integer":true}"#);
        let tags = domain(r#"{"type":"array","items":{"type":"string"},"maxItems":2}"#);
        let note = domain(
            r#"{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}"#,
        );
        let order = domain(r#"{"type":"fracKey"}"#);
        let smallest_order = format!("A{}", "0".repeat(26));
        let widest_order = format!("A{}1", "0".repeat(25));

        let checks = [
            title.check(&Json::String("ab".into())),
            title.check(&Json::String("abcd".into())),
            title.check(&Json::String("a".into())),
            title.check(&Json::String("abcde".into())),
            stage.check(&Json::String("done".into())),
            stage.check(&Json::String("dusk".into())),
            code.check(&Json::String("oak".into())),
            code.check(&Json::String("Oak".into())),
            weight.check(&Json::Null),
            weight.check(&Json::parse(b"82.5").unwrap()),
            weight.check(&Json::parse(b"0").unwrap()),
            weight.check(&Json::parse(b"500").unwrap()),
            weight.check(&Json::parse(b"82.25").unwrap()),
            weight.check(&Json::parse(b"-0.5").unwrap()),
            weight.check(&Json::parse(b"500.5").unwrap()),
            reps.check(&Json::parse(b"5.5").unwrap()),
            reps.check(&Json::Null),
            tags.check(&Json::parse(br#"["oak","ash"]"#).unwrap()),
            tags.check(&Json::parse(br#"["oak","ash","elm"]"#).unwrap()),
            tags.check(&Json::parse(br#"["oak",1]"#).unwrap()),
            note.check(&Json::parse(br#"{"text":"Big task"}"#).unwrap()),
            note.check(&Json::parse(br#"{}"#).unwrap()),
            note.check(&Json::parse(br#"{"text":"Big task","owner":"John Doe"}"#).unwrap()),
            order.check(&Json::String("a0V".into())),
            order.check(&Json::String("Y00".into())),
            order.check(&Json::String("a0".into())),
            order.check(&Json::String("Zz".into())),
            order.check(&Json::String(widest_order.as_str().into())),
            order.check(&Json::String(smallest_order.as_str().into())),
            order.check(&Json::String("a0V0".into())),
            order.check(&Json::String("a".into())),
        ];

        let checks = checks.map(|check| check.map_err(|error| error.to_string()));
        assert_eq!(
            checks,
            [
                Ok(()),
                Ok(()),
                Err("1 chars is shorter than 2".to_string()),
                Err("5 chars is longer than 4".to_string()),
                Ok(()),
                Err("a string is not one of the domain's values".to_string()),
                Ok(()),
                Err("does not match ^[a-z]+$".to_string()),
                Ok(()),
                Ok(()),
                Ok(()),
                Ok(()),
                Err("a number off the quantum 0.5".to_string()),
                Err("a number below 0".to_string()),
                Err("a number above 500".to_string()),
                Err("a number that is not a safe integer".to_string()),
                Err("null is outside the domain".to_string()),
                Ok(()),
                Err("3 items, more than 2".to_string()),
                Err("1: a number, not a string".to_string()),
                Ok(()),
                Err("missing property text".to_string()),
                Err("holds an unknown property".to_string()),
                Ok(()),
                Ok(()),
                Ok(()),
                Ok(()),
                Ok(()),
                Err("a string is not an order key".to_string()),
                Err("a string is not an order key".to_string()),
                Err("a string is not an order key".to_string()),
            ]
        );
    }

    // What a product hands over is rounded where its domain says how. A value that is not of the domain's shape is left as it came: admission refuses that one, with its reason.
    #[test]
    fn a_number_is_rounded_to_its_quantum_wherever_its_domain_holds_one() {
        let domain = |text: &str| Domain::new(&Json::parse(text.as_bytes()).unwrap(), "d").unwrap();
        let weight = domain(r#"{"type":"number","quantum":0.5}"#);
        let weights = domain(r#"{"type":"array","items":{"type":"number","quantum":0.5}}"#);
        let lift =
            domain(r#"{"type":"object","properties":{"weight":{"type":"number","quantum":0.5}}}"#);
        let rounded = |domain: &Domain, value: &str| {
            let value = Json::parse(value.as_bytes()).unwrap();
            Canonical::new(&domain.rounded(&value)).into_string()
        };

        let values = [
            rounded(&weight, "82.26"),
            rounded(&weight, "-0.25"),
            rounded(&weight, r#""heavy""#),
            rounded(&weight, "null"),
            rounded(&weights, r#"[82.26,"heavy",[82.26]]"#),
            rounded(&weights, "82.26"),
            rounded(&lift, r#"{"reps":5.26,"weight":82.26}"#),
        ];

        assert_eq!(
            values,
            [
                "82.5",
                "-0.5",
                r#""heavy""#,
                "null",
                r#"[82.5,"heavy",[82.26]]"#,
                "82.26",
                r#"{"reps":5.26,"weight":82.5}"#,
            ]
        );
    }

    #[test]
    fn a_quantum_rounds_half_away_from_zero_and_keeps_values_already_on_its_decimal_step() {
        let cents = Quantum::new(Number::new(0.01).unwrap(), "cents").unwrap();
        let fives = Quantum::new(Number::new(5.0).unwrap(), "fives").unwrap();

        let rounded = [
            cents.round(Number::new(0.1 + 0.2).unwrap()),
            cents.round(Number::new(2.675).unwrap()),
            cents.round(Number::new(-0.005).unwrap()),
            cents.round(Number::new(1e-7).unwrap()),
            cents.round(Number::new(35_200_000_000_000.2).unwrap()),
            fives.round(Number::new(12.5).unwrap()),
            fives.round(Number::new(22.0).unwrap()),
            fives.round(Number::new(-12.5).unwrap()),
        ];
        let refused = Quantum::new(Number::new(0.3).unwrap(), "thirds").err();

        assert_eq!(
            rounded,
            [
                0.3,
                2.68,
                -0.01,
                0.0,
                35_200_000_000_000.2,
                15.0,
                20.0,
                -15.0
            ]
        );
        assert_eq!(
            refused,
            Some(RegistryError::new("thirds", Violation::Quantum(0.3)))
        );
    }
}
