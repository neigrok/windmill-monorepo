use std::cmp::Ordering;
use std::fmt;

use crate::values::{HeldLoad, Reps};

// The most a lifter could lift once, by Epley, from a set of one to ten reps under a load above zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estimate {
    load: HeldLoad,
    reps: Reps,
}

impl Estimate {
    pub const MOST_REPS: u32 = 10;

    pub fn new(load: HeldLoad, reps: Reps) -> Option<Estimate> {
        if load.kg() <= 0.0 || reps.count() > Estimate::MOST_REPS {
            return None;
        }

        Some(Estimate { load, reps })
    }

    // Absent where the load is so large that the estimate of it is no number.
    pub fn kg(&self) -> Option<f64> {
        if self.reps.count() == 1 {
            return Some(self.load.kg());
        }

        let kg = self.load.kg() * (1.0 + f64::from(self.reps.count()) / 30.0);
        Some(kg).filter(|kg| kg.is_finite())
    }

    pub fn score(&self) -> EstimateScore {
        EstimateScore::new(self.load, self.reps)
    }

    // An estimate as the log states it, to a tenth, by which one beats another.
    pub fn stated(kg: f64) -> f64 {
        Decimal::rounded(kg, 1)
    }
}

// What ranks one estimate over another: its exact decimal, since two sets can tie where their floats do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EstimateScore(Decimal);

impl EstimateScore {
    // What a set with no estimate ranks by.
    pub const NONE: EstimateScore = EstimateScore(Decimal::ZERO);

    fn new(load: HeldLoad, reps: Reps) -> EstimateScore {
        let thirtieths = match reps.count() {
            1 => 30,
            count => 30 + count,
        };
        let cents = Decimal::new(Decimal::rounded(load.kg(), 2));

        EstimateScore(cents.times(thirtieths))
    }

    pub fn compare(&self, other: &EstimateScore) -> Ordering {
        self.0.compare(&other.0)
    }
}

// A number at or above zero as its shortest decimal writes it: its digits, and the power of ten of the last one.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Decimal {
    digits: u128,
    exponent: i32,
}

impl fmt::Debug for Decimal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Decimal(..)")
    }
}

impl Decimal {
    const ZERO: Decimal = Decimal {
        digits: 0,
        exponent: 0,
    };

    fn new(value: f64) -> Decimal {
        let text = format!("{value:e}");
        let Some((mantissa, power)) = text.split_once('e') else {
            unreachable!("a number written in powers of ten names its power");
        };
        let Ok(power) = power.parse::<i32>() else {
            unreachable!("a power of ten is whole");
        };

        let digits = mantissa
            .bytes()
            .filter(u8::is_ascii_digit)
            .fold(0, |digits, digit| digits * 10 + u128::from(digit - b'0'));
        let fraction_digit_count =
            mantissa.split_once('.').map_or(0, |(_, fraction)| fraction.len() as i32);
        Decimal {
            digits,
            exponent: power - fraction_digit_count,
        }
    }

    fn times(self, count: u32) -> Decimal {
        Decimal {
            digits: self.digits * u128::from(count),
            ..self
        }
    }

    // Half away from zero. A value already on the grid is left alone, as is one too large to be scaled to it.
    fn rounded(value: f64, places: i32) -> f64 {
        if -Decimal::new(value).exponent <= places {
            return value;
        }

        let steps = 10_f64.powi(places);
        let scaled = value * steps;
        if !scaled.is_finite() {
            return value;
        }

        scaled.round() / steps
    }

    fn compare(&self, other: &Decimal) -> Ordering {
        if self.digits == 0 || other.digits == 0 {
            return self.digits.cmp(&other.digits);
        }

        // Digits past the shorter number's last one are compared by lengthening it, once both begin at one power.
        let length = self.digits.ilog10() as i32;
        let other_length = other.digits.ilog10() as i32;
        let leading_power = length + self.exponent;
        let other_leading_power = other_length + other.exponent;
        leading_power.cmp(&other_leading_power).then_with(|| {
            let aligned = self.digits * 10_u128.pow((other_length - length).max(0) as u32);
            let other_aligned = other.digits * 10_u128.pow((length - other_length).max(0) as u32);
            aligned.cmp(&other_aligned)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn estimate(kg: f64, reps: i64) -> Option<Estimate> {
        Estimate::new(HeldLoad::new(kg).unwrap(), Reps::new(reps).unwrap())
    }

    #[test]
    fn a_set_of_up_to_ten_reps_above_zero_estimates_and_no_other_does() {
        assert_eq!(estimate(100.0, 1).and_then(|one| one.kg()), Some(100.0));
        assert_eq!(estimate(90.0, 10).and_then(|ten| ten.kg()), Some(120.0));

        assert_eq!(estimate(90.0, 11), None);
        assert_eq!(estimate(0.0, 5), None);
        assert_eq!(estimate(-20.0, 5), None);
    }

    #[test]
    fn scores_rank_by_their_exact_decimals() {
        let score = |kg: f64, reps: i64| estimate(kg, reps).unwrap().score();

        assert_eq!(score(70.0, 10).compare(&score(80.0, 5)), Ordering::Equal);
        assert_eq!(score(100.0, 5).compare(&score(100.01, 5)), Ordering::Less);
        assert_eq!(
            score(1e300, 1).compare(&score(100.0, 10)),
            Ordering::Greater
        );
        assert_eq!(EstimateScore::NONE.compare(&score(0.01, 1)), Ordering::Less);
    }

    #[test]
    fn a_stated_estimate_is_rounded_to_a_tenth_half_away_from_zero() {
        assert_eq!(Estimate::stated(116.666_666_666_666_67), 116.7);
        assert_eq!(Estimate::stated(100.25), 100.3);
        assert_eq!(Estimate::stated(1e300), 1e300);
    }
}
