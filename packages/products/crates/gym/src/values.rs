use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use unicode_normalization::UnicodeNormalization;

use crate::errors::{RecordRef, Refusal, ValueError};

// What a person or an agent wrote. A log line takes a value by its `Debug`, so this one tells its length and no letter.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Words(String);

impl Words {
    pub fn new(text: String) -> Words {
        Words(text)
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
    ) -> Result<Words, ValueError> {
        let length = self.0.chars().count();
        self.measured(text, "characters", length, range)
    }

    pub fn within_bytes(
        self,
        text: &'static str,
        range: RangeInclusive<usize>,
    ) -> Result<Words, ValueError> {
        let length = self.0.len();
        self.measured(text, "bytes", length, range)
    }

    // As a door takes it: no table holds a NUL.
    pub fn measured(
        self,
        text: &'static str,
        unit: &'static str,
        length: usize,
        range: RangeInclusive<usize>,
    ) -> Result<Words, ValueError> {
        if self.0.contains('\0') {
            return Err(ValueError::Nul(text));
        }
        if !range.contains(&length) {
            return Err(ValueError::TextLength {
                text,
                unit,
                length,
                range,
            });
        }

        Ok(self)
    }
}

impl fmt::Debug for Words {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Words({} bytes)", self.0.len())
    }
}

// A weight, whatever it weighs and whoever judges it. Its `Debug` keeps the number to itself.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct Kg(f64);

impl Kg {
    pub const fn new(kg: f64) -> Kg {
        Kg(kg)
    }

    pub const fn get(self) -> f64 {
        self.0
    }
}

impl fmt::Debug for Kg {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Kg(..)")
    }
}

// A load as a record holds it or a write brings it, not judged: today's bounds bind only what a write enters.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct HeldLoad(Kg);

impl HeldLoad {
    pub const ZERO: HeldLoad = HeldLoad(Kg::new(0.0));
    // Where a lifter who has never lifted a movement begins.
    pub const EMPTY_BAR: HeldLoad = HeldLoad(Kg::new(20.0));

    pub fn new(kg: f64) -> Result<HeldLoad, ValueError> {
        if !kg.is_finite() {
            return Err(ValueError::NotFinite("load"));
        }

        // A sum with zero drops the sign of a negative zero, which every wire writes as 0.
        Ok(HeldLoad(Kg::new(kg + 0.0)))
    }

    pub fn kg(self) -> f64 {
        self.0.get()
    }

    pub fn entered(self) -> Result<Load, ValueError> {
        Load::new(self.kg())
    }

    pub fn is_past_bound(self) -> bool {
        self.kg().abs() > Load::MAX_KG
    }

    // To the cent a record keeps it in, half away from zero. One so large that it has no cents is left alone.
    pub fn in_cents(self) -> HeldLoad {
        let cents = (self.kg() * 100.0).round();

        match cents.abs() < 1.0 / f64::EPSILON {
            true => HeldLoad(Kg::new(cents / 100.0 + 0.0)),
            false => self,
        }
    }

    pub fn changed_by(self, kg: f64) -> HeldLoad {
        HeldLoad(Kg::new(self.kg() + kg)).in_cents()
    }
}

// A load a write may enter: whole cents within the bound, negative where a machine assists.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Load(Kg);

impl Load {
    pub const MAX_KG: f64 = 2_000.0;

    pub fn new(kg: f64) -> Result<Load, ValueError> {
        let held = HeldLoad::new(kg)?;
        if held.kg().abs() > Load::MAX_KG {
            return Err(ValueError::LoadBound);
        }
        if (held.kg() * 100.0).round() / 100.0 != held.kg() {
            return Err(ValueError::LoadCents);
        }

        Ok(Load(held.0))
    }

    pub fn kg(self) -> f64 {
        self.0.get()
    }

    pub fn is_assisted(self) -> bool {
        self.kg() < 0.0
    }

    pub fn held(self) -> HeldLoad {
        HeldLoad(self.0)
    }
}

// A whole number no write and no record holds outside its range. Its `Debug` keeps the number to itself.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Whole(u32);

impl fmt::Debug for Whole {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Whole(..)")
    }
}

impl Whole {
    fn new(
        quantity: &'static str,
        value: i64,
        range: RangeInclusive<u32>,
    ) -> Result<Whole, ValueError> {
        match u32::try_from(value) {
            Ok(whole) if range.contains(&whole) => Ok(Whole(whole)),
            Ok(_) | Err(_) => Err(ValueError::Range { quantity, range }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reps(Whole);

impl Reps {
    pub const RANGE: RangeInclusive<u32> = 1..=500;
    pub const FIRST_TIME: Reps = Reps(Whole(5));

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

    // As a set that meets the target logs them.
    pub fn logged(self) -> Reps {
        Reps(self.0)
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

    // It is over the moment the time since the last set comes to it.
    pub fn is_over(self, since_last_set: Duration) -> bool {
        since_last_set >= Duration::from_secs(u64::from(self.count()))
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
pub struct Name(Words);

impl Name {
    pub const BYTES: RangeInclusive<usize> = 1..=240;
    // What an app lets a person type, tighter than what a record may hold.
    pub const CHARS: RangeInclusive<usize> = 1..=60;

    pub fn new(text: &str) -> Name {
        Name(Words::new(text.to_owned()))
    }

    // A name a door is given, composed and trimmed as every client enters one.
    pub fn entered(typed: &str) -> Result<Name, ValueError> {
        let entered = EnteredText::new(typed).within_bytes("a name", Name::BYTES)?;
        Ok(Name(entered.into_words()))
    }

    // A name a person typed on a device.
    pub fn typed(typed: &str) -> Result<Name, ValueError> {
        let entered = EnteredText::new(typed).within_chars("a name", Name::CHARS)?;
        Ok(Name(entered.into_words()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    // Whether a person reads the same name in both, however each composes its letters.
    pub fn reads_as(&self, other: &Name) -> bool {
        self.as_str().nfc().eq(other.as_str().nfc())
    }

    pub fn refuse_blank(&self, named: RecordRef) -> Result<(), Refusal> {
        match self.is_blank() {
            true => Err(Refusal::BlankName(named)),
            false => Ok(()),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.as_str().chars().all(EnteredText::is_blank_letter)
    }
}

// Text a door is given, as every client enters it: composed to NFC, without the blanks around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnteredText(Words);

impl EnteredText {
    pub fn new(typed: &str) -> EnteredText {
        let composed: String = typed.nfc().collect();
        let trimmed = composed.trim_matches(EnteredText::is_blank_letter);
        EnteredText(Words::new(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn into_words(self) -> Words {
        self.0
    }

    pub fn within_chars(
        self,
        text: &'static str,
        range: RangeInclusive<usize>,
    ) -> Result<EnteredText, ValueError> {
        self.0.within_chars(text, range).map(EnteredText)
    }

    pub fn within_bytes(
        self,
        text: &'static str,
        range: RangeInclusive<usize>,
    ) -> Result<EnteredText, ValueError> {
        self.0.within_bytes(text, range).map(EnteredText)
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
    use crate::body::BodyWeight;
    use crate::ids::{MovementId, NoteId, SetId, WorkoutId};
    use crate::movement::{Aliases, Equipment, OwnMovement, Pattern, Step};
    use crate::note::Note;
    use crate::plan::{Plan, PlanEntry, SetTarget, Targets};
    use crate::time::EpochMillis;
    use crate::workout::{LoggedSet, NotedSet, NotedWorkout, Workout};

    #[test]
    fn a_held_load_keeps_what_an_old_record_holds_and_only_entering_it_is_judged() {
        let old = HeldLoad::new(2_500.0).unwrap();
        assert_eq!(old.kg(), 2_500.0);
        assert_eq!(
            old.entered().unwrap_err().to_string(),
            "a load lies within 2000 kg either way, and this one does not"
        );

        let heaviest = HeldLoad::new(2_000.0).unwrap();
        let most_assisted = HeldLoad::new(-2_000.0).unwrap();
        assert_eq!(heaviest.entered().unwrap().kg(), 2_000.0);
        assert!(most_assisted.entered().unwrap().is_assisted());

        assert_eq!(
            Load::new(82.255).unwrap_err().to_string(),
            "a load is whole cents of a kilogram, and this one is not"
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
            "a load is a finite number, and this one is not"
        );
    }

    #[test]
    fn a_whole_number_outside_its_range_names_the_range() {
        assert_eq!(Reps::new(500).unwrap().count(), 500);
        assert_eq!(
            Reps::new(501).unwrap_err().to_string(),
            "a set's reps must be a whole number from 1 to 500, and this one is not"
        );
        assert_eq!(
            TargetReps::new(101).unwrap_err().to_string(),
            "a target's reps must be a whole number from 1 to 100, and this one is not"
        );
        assert_eq!(
            RestSeconds::new(-15).unwrap_err().to_string(),
            "a rest's seconds must be a whole number from 15 to 900, and this one is not"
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

    // A line of a log prints a record by its `Debug`, so nothing a person entered may show in one.
    #[test]
    fn a_value_printed_for_a_log_tells_no_weight_count_or_word() {
        let load = HeldLoad::new(81.25).unwrap();
        let reps = Reps::new(37).unwrap();
        let name = Name::new("Big secret");
        let values = [
            format!("{load:?}, {:?}", load.entered().unwrap()),
            format!("{reps:?}, {:?}", TargetReps::new(37).unwrap()),
            format!(
                "{:?}, {:?}",
                RestSeconds::new(37).unwrap(),
                SetNumber::new(37)
            ),
            format!("{name:?}, {:?}", EnteredText::new("Big secret")),
            format!(
                "{:?}, {:?}",
                BodyWeight::new(81.25).unwrap(),
                Step::new(1.25)
            ),
        ];
        assert_eq!(
            values.join("\n"),
            "HeldLoad(Kg(..)), Load(Kg(..))\n\
             Reps(Whole(..)), TargetReps(Whole(..))\n\
             RestSeconds(Whole(..)), Ok(SetNumber(Whole(..)))\n\
             Name(Words(10 bytes)), EnteredText(Words(10 bytes))\n\
             BodyWeight(Kg(..)), Ok(Step(Kg(..)))"
        );

        let movement = MovementId::new("back-squat").unwrap();
        let target = SetTarget::new(Some(TargetReps::new(37).unwrap()), Some(load));
        let line = PlanEntry::new(movement.clone(), Targets::new(Some(vec![target]), None));
        let set = LoggedSet::new(
            SetId::new("set-0001").unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            movement.clone(),
            load,
            reps,
            EpochMillis::new(1_000),
        );
        let workout = Workout::new(set.workout().clone(), EpochMillis::new(1_000))
            .with_plan(Plan::new("Big secret".to_owned(), vec![line]));
        let noted = NotedWorkout::new(workout, vec![NotedSet::new(set, "Big secret".to_owned())]);
        let own = OwnMovement::new(
            movement,
            name.clone(),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(1.25).unwrap(),
            Aliases::new(vec![name.clone()]),
        );
        let note = Note::new(
            NoteId::new("note-0001").unwrap(),
            name,
            "Big secret".to_owned(),
            "a0".to_owned(),
        );

        let records = format!("{noted:?} {own:?} {note:?}");
        for entered in ["Big secret", "81.25", "37", "1.25"] {
            assert!(!records.contains(entered), "{entered} shows in {records}");
        }
    }

    #[test]
    fn a_nul_is_in_no_text_a_door_takes() {
        let refused = [
            Name::entered("Big\0day").unwrap_err().to_string(),
            EnteredText::new("\0").within_chars("a title", 1..=60).unwrap_err().to_string(),
        ];
        assert_eq!(
            refused,
            [
                "a name holds no NUL character, and this one does",
                "a title holds no NUL character, and this one does",
            ]
        );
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
