use std::collections::BTreeMap;
use std::fmt::Write;

use sha2::{Digest, Sha256};
use sync_core::jcs::Canonical;
use sync_core::json::Json;

// The sha256 a receipt remembers a request by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestHash([u8; 32]);

impl RequestHash {
    // Every RPE a set could be rated with while the registry had one, in tenths.
    const RATED_TENTHS: std::ops::RangeInclusive<u32> = 10..=100;

    pub fn new(hashed: [u8; 32]) -> Self {
        Self(hashed)
    }

    // A command's request, by its canonical JSON.
    pub fn canonical(request: &Json) -> Self {
        Self(Sha256::digest(Canonical::new(request).as_str()).into())
    }

    // A set as it was asked for, by the text jsoncpp wrote: its load to the cent, its note empty where it has none.
    pub fn set(request: &Json, workout: &str) -> Self {
        Self::rated_set(request, workout, None)
    }

    pub fn rated_set(request: &Json, workout: &str, rpe: Option<f64>) -> Self {
        let members = request.as_object().map(|object| object.members()).unwrap_or_default();
        let mut asked: BTreeMap<&str, DoorValue<'_>> =
            members.iter().map(|(name, value)| (&**name, DoorValue::Json(value))).collect();

        let empty_note = Json::String("".into());
        let load = request.get("weightKg").and_then(Json::as_number);
        let cents = (load.map_or(0.0, |load| load.get()) * 100.0).round();
        let load = if cents == 0.0 { 0.0 } else { cents / 100.0 };
        asked.remove("setNumber");
        asked.entry("note").or_insert(DoorValue::Json(&empty_note));
        asked.insert("sessionId", DoorValue::Text(workout));
        asked.insert("weightKg", DoorValue::Real(load));
        if let Some(rpe) = rpe {
            asked.insert("rpe", DoorValue::Real(rpe));
        }

        Self::door(&DoorValue::Object(asked))
    }

    // Whether this is the hash of the set asked for, which one that still carried an RPE hashed in.
    pub fn holds_set(self, request: &Json, workout: &str) -> bool {
        self == Self::set(request, workout)
            || Self::RATED_TENTHS.into_iter().any(|tenths| {
                let rpe = f64::from(tenths) / 10.0;
                self == Self::rated_set(request, workout, Some(rpe))
            })
    }

    // An import as C++'s doors hashed it: its sets each by its own hash.
    pub fn door_import(args: &Json) -> Self {
        let mut asked = BTreeMap::new();
        for name in ["id", "startedAt", "finishedAt", "routineId"] {
            if let Some(value) = args.get(name) {
                asked.insert(name, DoorValue::Json(value));
            }
        }

        let workout = args.get("id").and_then(Json::as_str).unwrap_or_default();
        let sets = args.get("sets").and_then(Json::as_array).unwrap_or_default();
        let hashes: Vec<Json> =
            sets.iter().map(|set| Json::String(Self::set(set, workout).hex().into())).collect();
        let hashes = Json::Array(hashes.into());
        asked.insert("sets", DoorValue::Json(&hashes));

        Self::door(&DoorValue::Object(asked))
    }

    // A correction as C++'s retired writer hashed it, without the workout it corrects: only that one kept no request.
    pub fn door_correction(args: &Json) -> Self {
        let members = args.as_object().map(|object| object.members()).unwrap_or_default();
        let mut asked: BTreeMap<&str, DoorValue<'_>> =
            members.iter().map(|(name, value)| (&**name, DoorValue::Json(value))).collect();

        let sets = args.get("sets").and_then(Json::as_array).unwrap_or_default();
        let sets = sets.iter().map(|set| {
            let members = set.as_object().map(|object| object.members()).unwrap_or_default();
            let members = members.iter().map(|(name, value)| match (&**name, value) {
                ("weightKg", Json::Number(load)) => (&**name, DoorValue::Real(load.get())),
                _ => (&**name, DoorValue::Json(value)),
            });
            DoorValue::Object(members.collect())
        });
        asked.remove("sessionId");
        asked.insert("sets", DoorValue::Array(sets.collect()));

        Self::door(&DoorValue::Object(asked))
    }

    pub fn door(request: &DoorValue<'_>) -> Self {
        let mut text = String::new();
        request.write(&mut text);
        Self(Sha256::digest(text).into())
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

// A value of a request as jsoncpp wrote it: members in the order of their bytes, text in ASCII, a real kept from a count.
pub enum DoorValue<'j> {
    Json(&'j Json),
    Text(&'j str),
    Real(f64),
    Array(Vec<DoorValue<'j>>),
    Object(BTreeMap<&'j str, DoorValue<'j>>),
}

impl DoorValue<'_> {
    // The digits jsoncpp wrote a real to, and the powers of ten between which it wrote no exponent.
    const REAL_DIGITS: i32 = 17;
    const PLAIN_EXPONENTS: std::ops::Range<i32> = -4..DoorValue::REAL_DIGITS;

    pub fn write(&self, out: &mut String) {
        match self {
            Self::Json(json) => Self::write_json(json, out),
            Self::Text(text) => Self::write_text(text, out),
            Self::Real(real) => Self::write_real(*real, out),
            Self::Array(items) => {
                out.push('[');
                for (place, item) in items.iter().enumerate() {
                    if place > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(members) => {
                let mut separator = '{';
                for (name, value) in members {
                    out.push(separator);
                    Self::write_text(name, out);
                    out.push(':');
                    value.write(out);
                    separator = ',';
                }
                if members.is_empty() {
                    out.push('{');
                }
                out.push('}');
            }
        }
    }

    pub fn write_json(json: &Json, out: &mut String) {
        match json {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Number(number) => match number.safe_integer() {
                Some(count) => out.push_str(&count.to_string()),
                None => Self::write_real(number.get(), out),
            },
            Json::String(text) => Self::write_text(text, out),
            Json::Array(items) => {
                DoorValue::Array(items.iter().map(DoorValue::Json).collect()).write(out);
            }
            Json::Object(object) => {
                let members = object.members().iter();
                let by_bytes = members.map(|(name, value)| (&**name, DoorValue::Json(value)));
                DoorValue::Object(by_bytes.collect()).write(out);
            }
        }
    }

    // C's `%.17g`, with the fraction that tells a real from a count.
    pub fn write_real(real: f64, out: &mut String) {
        let fraction_digits = usize::try_from(Self::REAL_DIGITS - 1).unwrap_or_default();
        let scientific = format!("{real:.fraction_digits$e}");
        let Some((mantissa, exponent)) = scientific.split_once('e') else {
            unreachable!("a number written in powers of ten names its power");
        };
        let exponent: i32 = exponent.parse().unwrap_or_default();

        if Self::PLAIN_EXPONENTS.contains(&exponent) {
            let decimals = usize::try_from(Self::REAL_DIGITS - 1 - exponent).unwrap_or_default();
            let plain = format!("{real:.decimals$}");
            let plain = match plain.contains('.') {
                true => plain.trim_end_matches('0').trim_end_matches('.'),
                false => &plain,
            };
            out.push_str(plain);
            if !plain.contains('.') {
                out.push_str(".0");
            }
            return;
        }

        out.push_str(mantissa.trim_end_matches('0').trim_end_matches('.'));
        let sign = if exponent < 0 { '-' } else { '+' };
        out.push_str(&format!("e{sign}{:02}", exponent.abs()));
    }

    pub fn write_text(text: &str, out: &mut String) {
        out.push('"');
        for character in text.chars() {
            match character {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                ' '..='\u{7f}' => out.push(character),
                _ => {
                    for unit in character.encode_utf16(&mut [0; 2]) {
                        let Ok(()) = write!(out, "\\u{unit:04x}") else {
                            unreachable!("a string takes every write");
                        };
                    }
                }
            }
        }
        out.push('"');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What C++ hashed, and which repeats its receipts held: each case with the hash it recorded.
    fn recorded(kind: &str) -> Vec<(String, Json, RequestHash)> {
        let recorded =
            include_str!("../../../../../packages/api-contract/gym/sync/receipts/digests.json");
        let cases = Json::parse(recorded.as_bytes()).unwrap();
        let of_kind = cases
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| case.get("kind").and_then(Json::as_str) == Some(kind));
        of_kind
            .map(|case| {
                let hex = case.get("hash").and_then(Json::as_str).unwrap().as_bytes();
                let bytes: Vec<u8> = hex
                    .chunks(2)
                    .map(|pair| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16).unwrap())
                    .collect();
                let name = case.get("name").and_then(Json::as_str).unwrap();
                (
                    name.to_owned(),
                    case.clone(),
                    RequestHash::new(bytes.try_into().unwrap()),
                )
            })
            .collect()
    }

    fn differing(kind: &str, hashed: fn(&Json) -> RequestHash) -> (usize, Vec<String>) {
        let cases = recorded(kind);
        let differing = cases.iter().filter(|(_, case, hash)| hashed(case) != *hash);
        (
            cases.len(),
            differing.map(|(name, _, _)| name.clone()).collect(),
        )
    }

    #[test]
    fn a_request_is_hashed_by_its_canonical_json() {
        let hashed = |case: &Json| RequestHash::canonical(case.get("request").unwrap());

        assert_eq!(differing("canonical", hashed), (4, vec![]));
    }

    #[test]
    fn a_set_is_hashed_as_cpp_hashed_it_with_the_rpe_it_was_rated() {
        let hashed = |case: &Json| {
            let request = case.get("request").unwrap();
            let workout = case.get("session").and_then(Json::as_str).unwrap();
            let rpe = request.get("rpe").and_then(Json::as_number).map(|rpe| rpe.get());
            RequestHash::rated_set(request, workout, rpe)
        };

        assert_eq!(differing("set", hashed), (19, vec![]));
    }

    #[test]
    fn a_receipt_holds_the_repeats_cpp_held() {
        let mut answered = Vec::new();
        let mut expected = Vec::new();
        for (name, case, hash) in recorded("set") {
            for repeat in case.get("repeats").and_then(Json::as_array).unwrap_or_default() {
                let request = repeat.get("request").unwrap();
                let workout = repeat.get("session").and_then(Json::as_str).unwrap();
                answered.push((name.clone(), hash.holds_set(request, workout)));
                expected.push((
                    name.clone(),
                    repeat.get("holds").and_then(Json::as_bool).unwrap(),
                ));
            }
        }

        assert_eq!(answered.len(), 22);
        assert_eq!(answered, expected);
    }

    #[test]
    fn an_import_and_a_correction_are_hashed_as_the_doors_hashed_them() {
        let import = |case: &Json| RequestHash::door_import(case.get("request").unwrap());
        let correction = |case: &Json| RequestHash::door_correction(case.get("request").unwrap());

        assert_eq!(differing("import", import), (3, vec![]));
        assert_eq!(differing("correction", correction), (2, vec![]));
    }
}
