use std::error::Error;
use std::fmt;

use crate::limits::MAX_SAFE_INTEGER;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number(f64);

impl Number {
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
        let bytes = literal.as_bytes();
        let digits_from = |at: usize| {
            let rest = bytes.get(at..).unwrap_or_default();
            rest.iter().take_while(|byte| byte.is_ascii_digit()).count()
        };

        let sign = usize::from(bytes.first() == Some(&b'-'));
        let integer = digits_from(sign);
        let leading_zero = integer > 1 && bytes.get(sign) == Some(&b'0');
        if integer == 0 || leading_zero {
            return Err(LiteralError::Malformed);
        }

        let mut at = sign + integer;
        if bytes.get(at) == Some(&b'.') {
            let fraction = digits_from(at + 1);
            if fraction == 0 {
                return Err(LiteralError::Malformed);
            }
            at += 1 + fraction;
        }
        let mantissa = &bytes[..at];

        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            at += 1;
            if matches!(bytes.get(at), Some(b'+' | b'-')) {
                at += 1;
            }
            let exponent = digits_from(at);
            if exponent == 0 {
                return Err(LiteralError::Malformed);
            }
            at += exponent;
        }

        if at != bytes.len() {
            return Err(LiteralError::Malformed);
        }

        let value: f64 = literal.parse().map_err(|_| LiteralError::Malformed)?;
        if value.is_infinite() {
            return Err(LiteralError::RoundsToInfinity);
        }

        let written_zero = mantissa.iter().all(|byte| matches!(byte, b'-' | b'.' | b'0'));
        if value == 0.0 && !written_zero {
            return Err(LiteralError::RoundsToZero);
        }

        if value == 0.0 {
            return Ok(Self(0.0));
        }

        Ok(Self(value))
    }

    pub fn get(self) -> f64 {
        self.0
    }

    pub fn safe_integer(self) -> Option<i64> {
        let integral = self.0.trunc() == self.0;
        let safe = self.0.abs() <= MAX_SAFE_INTEGER as f64;
        if !(integral && safe) {
            return None;
        }

        Some(self.0 as i64)
    }

    pub fn write(self, out: &mut Vec<u8>) {
        let mut buffer = ryu_js::Buffer::new();
        let text = buffer.format_finite(self.0);
        out.extend_from_slice(text.as_bytes());
    }
}

impl From<u32> for Number {
    fn from(value: u32) -> Self {
        Self(f64::from(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberError {
    NotANumber,
    Infinite,
}

impl fmt::Display for NumberError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber => formatter.write_str("NaN is not a JSON number"),
            Self::Infinite => formatter.write_str("an infinity is not a JSON number"),
        }
    }
}

impl Error for NumberError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiteralError {
    Malformed,
    RoundsToInfinity,
    RoundsToZero,
}

impl fmt::Display for LiteralError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => formatter.write_str("not a JSON number literal"),
            Self::RoundsToInfinity => formatter.write_str("a number literal rounds to infinity"),
            Self::RoundsToZero => formatter.write_str("a nonzero number literal rounds to zero"),
        }
    }
}

impl Error for LiteralError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_zero_is_zero() {
        let parsed = Number::parse("-0.0").unwrap();
        let built = Number::new(-0.0).unwrap();

        assert!(parsed.get().is_sign_positive());
        assert!(built.get().is_sign_positive());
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
        let refused = [
            "", "-", "+1", "01", "-01", "1.", ".5", "1e", "1e+", "1E-", "0x10", "1_0", "inf",
        ]
        .map(Number::parse);

        assert_eq!(refused, [Err(LiteralError::Malformed); 13]);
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
