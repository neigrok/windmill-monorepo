use std::ops::RangeInclusive;

use unicode_normalization::UnicodeNormalization;

use crate::errors::{RecordRef, Refusal, ValueError};

// A load as a record holds it or a write brings it, not judged: today's bounds bind only what a write enters.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct HeldLoad(f64);

impl HeldLoad {
    pub const ZERO: HeldLoad = HeldLoad(0.0);

    pub fn new(kg: f64) -> Result<HeldLoad, ValueError> {
        if !kg.is_finite() {
            return Err(ValueError::NotFinite {
                quantity: "load",
                value: kg,
            });
        }

        // A sum with zero drops the sign of a negative zero, which every wire writes as 0.
        Ok(HeldLoad(kg + 0.0))
    }

    pub fn kg(self) -> f64 {
        self.0
    }

    pub fn entered(self) -> Result<Load, ValueError> {
        Load::new(self.0)
    }
}

// A load a write may enter: whole cents within the bound, negative where a machine assists.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Load(f64);

impl Load {
    pub const MAX_KG: f64 = 2_000.0;

    pub fn new(kg: f64) -> Result<Load, ValueError> {
        let held = HeldLoad::new(kg)?;
        if held.0.abs() > Load::MAX_KG {
            return Err(ValueError::LoadBound { kg });
        }
        if (held.0 * 100.0).round() / 100.0 != held.0 {
            return Err(ValueError::LoadCents { kg });
        }

        Ok(Load(held.0))
    }

    pub fn kg(self) -> f64 {
        self.0
    }

    pub fn is_assisted(self) -> bool {
        self.0 < 0.0
    }

    pub fn held(self) -> HeldLoad {
        HeldLoad(self.0)
    }
}

// A whole number no write and no record holds outside its range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Whole(u32);

impl Whole {
    fn new(
        quantity: &'static str,
        value: i64,
        range: RangeInclusive<u32>,
    ) -> Result<Whole, ValueError> {
        match u32::try_from(value) {
            Ok(whole) if range.contains(&whole) => Ok(Whole(whole)),
            Ok(_) | Err(_) => Err(ValueError::Range {
                quantity,
                value,
                range,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reps(Whole);

impl Reps {
    pub const RANGE: RangeInclusive<u32> = 1..=500;

    pub fn new(reps: i64) -> Result<Reps, ValueError> {
        Whole::new("a set's reps", reps, Reps::RANGE).map(Reps)
    }

    pub fn count(self) -> u32 {
        self.0.0
    }
}

// The reps a plan asks of a set, a tighter range than a set may log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetReps(Whole);

impl TargetReps {
    pub const RANGE: RangeInclusive<u32> = 1..=100;

    pub fn new(reps: i64) -> Result<TargetReps, ValueError> {
        Whole::new("a target's reps", reps, TargetReps::RANGE).map(TargetReps)
    }

    pub fn count(self) -> u32 {
        self.0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RestSeconds(Whole);

impl RestSeconds {
    pub const RANGE: RangeInclusive<u32> = 15..=900;

    pub fn new(seconds: i64) -> Result<RestSeconds, ValueError> {
        Whole::new("a rest's seconds", seconds, RestSeconds::RANGE).map(RestSeconds)
    }

    pub fn count(self) -> u32 {
        self.0.0
    }
}

// A set's place among its workout's sets of one movement, which the server numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SetNumber(Whole);

impl SetNumber {
    pub const RANGE: RangeInclusive<u32> = 1..=2_147_483_647;

    pub fn new(number: i64) -> Result<SetNumber, ValueError> {
        Whole::new("a set's number", number, SetNumber::RANGE).map(SetNumber)
    }

    // The number after the highest one taken, the first where none is.
    pub fn after(highest: Option<SetNumber>) -> Result<SetNumber, ValueError> {
        let taken = highest.map_or(0, SetNumber::count);
        SetNumber::new(i64::from(taken) + 1)
    }

    pub fn count(self) -> u32 {
        self.0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(Whole);

impl Revision {
    pub const RANGE: RangeInclusive<u32> = 1..=2_147_483_647;
    pub const FIRST: Revision = Revision(Whole(1));

    pub fn new(revision: i64) -> Result<Revision, ValueError> {
        Whole::new("a revision", revision, Revision::RANGE).map(Revision)
    }

    pub fn next(self) -> Result<Revision, ValueError> {
        Revision::new(i64::from(self.count()) + 1)
    }

    pub fn count(self) -> u32 {
        self.0.0
    }
}

// A name a person or an agent gives a record; one that shows nothing is held where it stands and never entered.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    pub const BYTES: RangeInclusive<usize> = 1..=240;

    pub fn new(text: &str) -> Name {
        Name(text.to_owned())
    }

    // A name a door is given, composed and trimmed as every client enters one.
    pub fn entered(typed: &str) -> Result<Name, ValueError> {
        let entered = EnteredText::new(typed).within_bytes("a name", Name::BYTES)?;
        Ok(Name(entered.0))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn refuse_blank(&self, named: RecordRef) -> Result<(), Refusal> {
        match self.is_blank() {
            true => Err(Refusal::BlankName(named)),
            false => Ok(()),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.0.chars().all(EnteredText::is_blank_letter)
    }
}

// Text a door is given, as every client enters it: composed to NFC, without the blanks around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnteredText(String);

impl EnteredText {
    pub fn new(typed: &str) -> EnteredText {
        let composed: String = typed.nfc().collect();
        EnteredText(composed.trim_matches(EnteredText::is_blank_letter).to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_text(self) -> String {
        self.0
    }

    pub fn within_chars(
        self,
        text: &'static str,
        range: RangeInclusive<usize>,
    ) -> Result<EnteredText, ValueError> {
        let length = self.0.chars().count();
        match range.contains(&length) {
            true => Ok(self),
            false => Err(ValueError::TextLength {
                text,
                unit: "characters",
                length,
                range,
            }),
        }
    }

    pub fn within_bytes(
        self,
        text: &'static str,
        range: RangeInclusive<usize>,
    ) -> Result<EnteredText, ValueError> {
        let length = self.0.len();
        match range.contains(&length) {
            true => Ok(self),
            false => Err(ValueError::TextLength {
                text,
                unit: "bytes",
                length,
                range,
            }),
        }
    }

    // JavaScript's blanks, which every client trims by: the byte order mark is one and U+0085 is not.
    pub fn is_blank_letter(letter: char) -> bool {
        matches!(
            letter,
            '\u{9}'..='\u{d}'
                | ' '
                | '\u{a0}'
                | '\u{1680}'
                | '\u{2000}'..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_load_keeps_what_an_old_record_holds_and_only_entering_it_is_judged() {
        let old = HeldLoad::new(2_500.0).unwrap();
        assert_eq!(old.kg(), 2_500.0);
        assert_eq!(
            old.entered().unwrap_err().to_string(),
            "a load lies within 2000 kg either way, and 2500 does not"
        );

        let heaviest = HeldLoad::new(2_000.0).unwrap();
        let most_assisted = HeldLoad::new(-2_000.0).unwrap();
        assert_eq!(heaviest.entered().unwrap().kg(), 2_000.0);
        assert!(most_assisted.entered().unwrap().is_assisted());

        assert_eq!(
            Load::new(82.255).unwrap_err().to_string(),
            "a load is whole cents of a kilogram, and 82.255 is not"
        );
        assert_eq!(
            Load::new(82.25).unwrap().held(),
            HeldLoad::new(82.25).unwrap()
        );
    }

    #[test]
    fn a_load_is_a_number_and_a_negative_zero_is_zero() {
        assert!(HeldLoad::new(-0.0).unwrap().kg().is_sign_positive());
        assert!(!Load::new(-0.0).unwrap().is_assisted());
        assert_eq!(
            HeldLoad::new(f64::NAN).unwrap_err().to_string(),
            "a load is a finite number, and NaN is not"
        );
    }

    #[test]
    fn a_whole_number_outside_its_range_names_the_range() {
        assert_eq!(Reps::new(500).unwrap().count(), 500);
        assert_eq!(
            Reps::new(501).unwrap_err().to_string(),
            "a set's reps must be a whole number from 1 to 500, and 501 is not"
        );
        assert_eq!(
            TargetReps::new(101).unwrap_err().to_string(),
            "a target's reps must be a whole number from 1 to 100, and 101 is not"
        );
        assert_eq!(
            RestSeconds::new(-15).unwrap_err().to_string(),
            "a rest's seconds must be a whole number from 15 to 900, and -15 is not"
        );
    }

    #[test]
    fn a_number_and_a_revision_stop_at_the_last_the_store_holds() {
        let last_number = SetNumber::new(2_147_483_647).unwrap();
        let last_revision = Revision::new(2_147_483_647).unwrap();

        assert_eq!(SetNumber::after(None).unwrap().count(), 1);
        assert_eq!(Revision::FIRST.next().unwrap().count(), 2);
        assert!(SetNumber::after(Some(last_number)).is_err());
        assert!(last_revision.next().is_err());
    }

    #[test]
    fn a_blank_name_holds_only_javascript_s_blanks() {
        assert!(Name::new("").is_blank());
        assert!(Name::new(" \t\u{a0}\u{2003}\u{feff}").is_blank());
        assert!(!Name::new("\u{85}").is_blank());
        assert!(!Name::new("\u{200b}").is_blank());
        assert!(!Name::new(" Big day ").is_blank());
    }
}
