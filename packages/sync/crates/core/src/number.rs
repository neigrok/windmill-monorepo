use std::fmt::Write;

use crate::errors::{DecimalError, LiteralError, NumberError};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number(f64);

// The value of plain decimal text: digits only, no sign and no leading zero, within a u64.
pub fn plain_decimal(text: &str) -> Result<u64, DecimalError> {
    let leading_zero = text.len() > 1 && text.starts_with('0');
    if text.is_empty() || leading_zero {
        return Err(DecimalError::NotPlainDecimal);
    }

    // Read to its end past the greatest u64 too, since what is no decimal at all is told first.
    let mut value = Some(0_u64);
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            return Err(DecimalError::NotPlainDecimal);
        }

        let digit = u64::from(byte - b'0');
        value = value.and_then(|value| value.checked_mul(10)?.checked_add(digit));
    }

    value.ok_or(DecimalError::BeyondU64)
}

impl Number {
    pub const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;
    pub const MAX_SAFE_COUNT: u64 = Self::MAX_SAFE_INTEGER as u64;

    pub fn new(value: f64) -> Result<Self, NumberError> {
        if value.is_nan() {
            return Err(NumberError::NotANumber);
        }

        if value.is_infinite() {
            return Err(NumberError::Infinite);
        }

        if value == 0.0 {
            return Ok(Self(0.0));
        }

        Ok(Self(value))
    }

    pub fn parse(literal: &str) -> Result<Self, LiteralError> {
        // Most are whole and safe, and hold what their digits say.
        if let Ok(count) = plain_decimal(literal)
            && count <= Self::MAX_SAFE_COUNT
        {
            return Ok(Self::count(count));
        }

        let bytes = literal.as_bytes();
        let digit_count = |at: usize| {
            let rest = bytes.get(at..).unwrap_or_default();
            rest.iter().take_while(|byte| byte.is_ascii_digit()).count()
        };

        let sign_length = usize::from(bytes.first() == Some(&b'-'));
        let integer_digits = digit_count(sign_length);
        let leading_zero = integer_digits > 1 && bytes.get(sign_length) == Some(&b'0');
        if integer_digits == 0 || leading_zero {
            return Err(LiteralError::Malformed);
        }

        let mut at = sign_length + integer_digits;
        if bytes.get(at) == Some(&b'.') {
            let fraction_digits = digit_count(at + 1);
            if fraction_digits == 0 {
                return Err(LiteralError::Malformed);
            }
            at += 1 + fraction_digits;
        }

        let mantissa = &bytes[..at];
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            at += 1;
            if matches!(bytes.get(at), Some(b'+' | b'-')) {
                at += 1;
            }

            let exponent_digits = digit_count(at);
            if exponent_digits == 0 {
                return Err(LiteralError::Malformed);
            }
            at += exponent_digits;
        }

        if at != bytes.len() {
            return Err(LiteralError::Malformed);
        }

        let value: f64 = literal.parse().map_err(|_| LiteralError::Malformed)?;
        let written_zero = mantissa.iter().all(|byte| matches!(byte, b'-' | b'.' | b'0'));
        if value == 0.0 && !written_zero {
            return Err(LiteralError::RoundsToZero);
        }

        match Self::new(value) {
            Ok(number) => Ok(number),
            Err(NumberError::Infinite) => Err(LiteralError::RoundsToInfinity),
            Err(NumberError::NotANumber) => {
                unreachable!("a JSON number literal never parses to NaN")
            }
        }
    }

    pub fn get(self) -> f64 {
        self.0
    }

    pub fn safe_integer(self) -> Option<i64> {
        let integral = self.0.trunc() == self.0;
        let safe = self.0.abs() <= Self::MAX_SAFE_INTEGER as f64;
        if !(integral && safe) {
            return None;
        }

        Some(self.0 as i64)
    }

    // A safe integer from zero on: a seq, a count, a time.
    pub fn safe_count(self) -> Option<u64> {
        let integer = self.safe_integer()?;
        u64::try_from(integer).ok()
    }

    // The number's ECMAScript text, formatted in the caller's buffer.
    pub fn text(self, buffer: &mut ryu_js::Buffer) -> &str {
        buffer.format_finite(self.0)
    }

    // A safe integer as its digits, which is how ECMAScript writes one; any other number as ryu formats it.
    pub fn write(self, out: &mut String) {
        if let Some(integer) = self.safe_integer() {
            let Ok(()) = write!(out, "{integer}") else {
                unreachable!("a string takes every write");
            };
            return;
        }

        let mut buffer = ryu_js::Buffer::new();
        out.push_str(self.text(&mut buffer));
    }

    // A safe count, held as ECMAScript holds an integer within 2^53 - 1.
    pub fn count(count: u64) -> Self {
        Self(count as f64)
    }

    // A safe integer of either sign, held the same way.
    pub fn integer(integer: i64) -> Self {
        Self(integer as f64)
    }

    // A safe count's text: its digits.
    pub fn write_count(count: u64, out: &mut String) {
        Self::count(count).write(out);
    }
}

impl From<u32> for Number {
    fn from(value: u32) -> Self {
        Self(f64::from(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_decimal_text_is_digits_alone_up_to_the_greatest_u64_and_what_is_no_decimal_is_told_first()
     {
        let read = [
            "0",
            "10",
            "18446744073709551615",
            "18446744073709551616",
            "99999999999999999999",
            "99999999999999999999:",
            "",
            "00",
            "+1",
            "1/",
            "1:",
        ]
        .map(plain_decimal);

        assert_eq!(
            read,
            [
                Ok(0),
                Ok(10),
                Ok(18_446_744_073_709_551_615),
                Err(DecimalError::BeyondU64),
                Err(DecimalError::BeyondU64),
                Err(DecimalError::NotPlainDecimal),
                Err(DecimalError::NotPlainDecimal),
                Err(DecimalError::NotPlainDecimal),
                Err(DecimalError::NotPlainDecimal),
                Err(DecimalError::NotPlainDecimal),
                Err(DecimalError::NotPlainDecimal),
            ]
        );
    }

    #[test]
    fn negative_zero_is_zero() {
        let parsed = Number::parse("-0.0").unwrap();
        let built = Number::new(-0.0).unwrap();

        let bits = [parsed, built].map(|number| number.get().to_bits());

        assert_eq!(bits, [0, 0]);
    }

    #[test]
    fn a_literal_holds_a_finite_double_and_rounds_to_zero_only_when_written_as_zero() {
        let parsed = [
            "1e400",
            "-1e400",
            "1e-400",
            "0.000e-400",
            "-0e999",
            "4.9e-324",
        ]
        .map(Number::parse);

        assert_eq!(
            parsed,
            [
                Err(LiteralError::RoundsToInfinity),
                Err(LiteralError::RoundsToInfinity),
                Err(LiteralError::RoundsToZero),
                Ok(Number(0.0)),
                Ok(Number(0.0)),
                Ok(Number(f64::from_bits(1))),
            ]
        );
    }

    #[test]
    fn a_literal_keeps_to_the_json_grammar() {
        let refused = ["-", "01", "1.", "1e+", "0x10"].map(Number::parse);

        assert_eq!(refused, [Err(LiteralError::Malformed); 5]);
    }

    #[test]
    fn nan_and_infinities_are_not_numbers() {
        let built = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY].map(Number::new);

        assert_eq!(
            built,
            [
                Err(NumberError::NotANumber),
                Err(NumberError::Infinite),
                Err(NumberError::Infinite),
            ]
        );
    }

    #[test]
    fn safe_integers_stop_at_two_to_the_fifty_three_minus_one() {
        let numbers = [
            9_007_199_254_740_991.0,
            -9_007_199_254_740_991.0,
            9_007_199_254_740_992.0,
            1.5,
            1e300,
        ];

        let integers = numbers.map(|value| Number::new(value).unwrap().safe_integer());

        assert_eq!(
            integers,
            [
                Some(9_007_199_254_740_991),
                Some(-9_007_199_254_740_991),
                None,
                None,
                None
            ]
        );
    }
}
