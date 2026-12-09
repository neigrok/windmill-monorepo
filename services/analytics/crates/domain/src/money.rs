// US dollars in billionths, never negative, read exactly from a source's decimal string (spec INV-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NanoUsd(i64);

impl NanoUsd {
    pub const ZERO: Self = Self(0);
    const PER_USD: i64 = 1_000_000_000;

    // The AI wire's form alone: `0` or digits with no leading zero, then at most nine fractional digits after a point.
    // Any other form, or an amount past 64 bits, is None.
    pub fn parse(usd: &str) -> Option<Self> {
        let (whole, fraction) = match usd.split_once('.') {
            Some((_, "")) => return None,
            Some(parts) => parts,
            None => (usd, ""),
        };
        let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        let leading_zero = whole.len() > 1 && whole.starts_with('0');
        if whole.is_empty()
            || leading_zero
            || !digits(whole)
            || !digits(fraction)
            || fraction.len() > 9
        {
            return None;
        }
        let whole: i64 = whole.parse().ok()?;
        let fraction: i64 = format!("{fraction:0<9}").parse().ok()?;
        whole
            .checked_mul(Self::PER_USD)?
            .checked_add(fraction)
            .map(Self)
    }

    pub fn nanos(self) -> i64 {
        self.0
    }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::NanoUsd;

    #[test]
    fn money_is_parsed_exactly_from_the_wires_decimal_form_and_every_other_form_is_refused() {
        let read = [
            ("0", Some(0)),
            ("1", Some(1_000_000_000)),
            ("1.5", Some(1_500_000_000)),
            ("0.16015", Some(160_150_000)),
            ("20.000000001", Some(20_000_000_001)),
            ("0.000000001", Some(1)),
            ("0.10", Some(100_000_000)),
            ("100", Some(100_000_000_000)),
            ("9223372036.854775807", Some(i64::MAX)),
            ("9223372036.854775808", None),
            ("9223372037", None),
            ("1.0000000001", None),
            ("01", None),
            ("00.5", None),
            (".5", None),
            ("1.", None),
            ("", None),
            ("-1", None),
            ("+1", None),
            ("1e3", None),
            (" 1", None),
            ("1 ", None),
            ("1,5", None),
            ("1.2.3", None),
            ("0x10", None),
            ("NaN", None),
            ("١", None),
        ];

        let parsed: Vec<(&str, Option<i64>)> = read
            .iter()
            .map(|(usd, _)| (*usd, NanoUsd::parse(usd).map(NanoUsd::nanos)))
            .collect();

        assert_eq!(parsed, read);
    }
}
