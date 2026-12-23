use crate::declarations::domain::Shape;
use crate::errors::ValueError;
use crate::json::Json;

// A record's place in an ordered list: a jitterless base-62 key, which sorts by its bytes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OrderKey(Box<str>);

impl OrderKey {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

    pub fn new(text: &str) -> Result<Self, ValueError> {
        Shape::FracKey.check(&Json::String(text.into()))?;

        Ok(Self(text.into()))
    }

    // The key that follows a list's last one, or the first of an empty list: its integer part, counted one up.
    pub fn after(last: Option<&Self>) -> Self {
        let Some(last) = last else {
            return Self("a0".into());
        };
        let (integer, fraction) = last.parts();
        let (head, digits) = integer.split_at(1);

        if let Some(raised) = digits.iter().rposition(|&digit| digit != b'z') {
            let next = match digits[raised] {
                b'9' => b'A',
                b'Z' => b'a',
                digit => digit + 1,
            };
            let zeros = vec![b'0'; digits.len() - raised - 1];
            return Self::joined(&[head, &digits[..raised], &[next], &zeros]);
        }

        // Every digit is the last one, so the head takes the next length; past `z` only a fraction is left to grow.
        let zeros = vec![b'0'; digits.len()];
        match head[0] {
            b'z' => {
                let full = fraction.iter().take_while(|&&digit| digit == b'z').count();
                let below = fraction.get(full);
                let below = below.and_then(|digit| Self::DIGITS.iter().position(|d| d == digit));
                let middle = (below.unwrap_or(0) + Self::DIGITS.len()).div_ceil(2);
                Self::joined(&[integer, &fraction[..full], &[Self::DIGITS[middle]]])
            }
            b'Z' => Self("a0".into()),
            shorter @ b'A'..=b'Y' => Self::joined(&[&[shorter + 1], &zeros[1..]]),
            longer => Self::joined(&[&[longer + 1], &zeros, b"0"]),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    // The integer part, whose length its head gives, and the fraction after it.
    fn parts(&self) -> (&[u8], &[u8]) {
        let bytes = self.0.as_bytes();
        let digits = match bytes[0] {
            head @ b'A'..=b'Z' => b'Z' - head + 1,
            head => head - b'a' + 1,
        };
        bytes.split_at(usize::from(digits) + 1)
    }

    fn joined(parts: &[&[u8]]) -> Self {
        Self(parts.concat().into_iter().map(char::from).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_after_another_is_a_key_that_sorts_after_it_at_every_length_of_the_integer() {
        let top = format!("z{}", "z".repeat(26));
        let lasts = [
            "A00000000000000000000000001",
            "Yzz",
            "Zz",
            "a9",
            "aZ",
            "a0V",
            "az",
            "bzz",
            &top,
            &format!("{top}V"),
            &format!("{top}zz"),
        ];

        let afters = lasts.map(|last| {
            let last = OrderKey::new(last).unwrap();
            let after = OrderKey::after(Some(&last));
            assert_eq!(OrderKey::new(after.as_str()), Ok(after.clone()));
            assert!(after > last, "{after:?} is not after {last:?}");
            after.as_str().to_owned()
        });

        assert_eq!(
            afters,
            [
                "A00000000000000000000000002",
                "Z0",
                "a0",
                "aA",
                "aa",
                "a1",
                "b00",
                "c000",
                &format!("{top}V"),
                &format!("{top}l"),
                &format!("{top}zzV"),
            ]
        );
    }
}
