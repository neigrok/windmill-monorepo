use std::iter;

use crate::declarations::domain::Shape;
use crate::declarations::fields::FieldDecl;
use crate::errors::{OrderKeyError, ValueError};
use crate::id::RecordId;
use crate::json::Json;

// A record's place in an ordered list: a jitterless base-62 key, which sorts by its bytes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OrderKey(Box<str>);

impl OrderKey {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const SMALLEST_INTEGER: &[u8] = b"A00000000000000000000000000";

    pub fn new(text: &str) -> Result<Self, ValueError> {
        Shape::FracKey.check(&Json::String(text.into()))?;

        Ok(Self(text.into()))
    }

    // The place a value of an order field takes in its list: none of another field, or of a value that is no key.
    pub fn placed(field: &FieldDecl, value: &Json) -> Option<Self> {
        let ordered = field.domain().is_some_and(|domain| matches!(domain.shape(), Shape::FracKey));
        let key = value.as_str().filter(|_| ordered)?;

        Self::new(key).ok()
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
            b'z' => Self::joined(&[integer, &Self::midpoint(fraction, None)]),
            b'Z' => Self("a0".into()),
            shorter @ b'A'..=b'Y' => Self::joined(&[&[shorter + 1], &zeros[1..]]),
            longer => Self::joined(&[&[longer + 1], &zeros, b"0"]),
        }
    }

    // The key that precedes a list's first one, or the first of an empty list: its integer part, or that counted one down.
    pub fn before(first: Option<&Self>) -> Self {
        let Some(first) = first else {
            return Self("a0".into());
        };
        let (integer, fraction) = first.parts();
        let (head, digits) = integer.split_at(1);

        // The smallest integer is no key, so under it only the fractions it carries are left.
        if integer == Self::SMALLEST_INTEGER {
            return Self::joined(&[integer, &Self::midpoint(&[], Some(fraction))]);
        }
        if !fraction.is_empty() {
            return Self::joined(&[integer]);
        }

        if let Some(lowered) = digits.iter().rposition(|&digit| digit != b'0') {
            let previous = match digits[lowered] {
                b'A' => b'9',
                b'a' => b'Z',
                digit => digit - 1,
            };
            let lasts = vec![b'z'; digits.len() - lowered - 1];
            let below = [head, &digits[..lowered], &[previous], &lasts].concat();
            if below == Self::SMALLEST_INTEGER {
                return Self::joined(&[&below, &Self::midpoint(&[], None)]);
            }
            return Self::joined(&[&below]);
        }

        // Every digit is the first one, so the head takes the previous length.
        let lasts = vec![b'z'; digits.len()];
        match head[0] {
            b'a' => Self("Zz".into()),
            longer @ b'B'..=b'Z' => Self::joined(&[&[longer - 1], &lasts, b"z"]),
            shorter => Self::joined(&[&[shorter - 1], &lasts[1..]]),
        }
    }

    // A key strictly between two, an end left open where the list has no key on that side.
    pub fn between(lower: Option<&Self>, upper: Option<&Self>) -> Result<Self, OrderKeyError> {
        let Some(upper) = upper else {
            return Ok(Self::after(lower));
        };
        let Some(lower) = lower else {
            return Ok(Self::before(Some(upper)));
        };
        if lower >= upper {
            return Err(OrderKeyError::NoRoom {
                lower: lower.clone(),
                upper: upper.clone(),
            });
        }

        let (integer, fraction) = lower.parts();
        let (upper_integer, upper_fraction) = upper.parts();
        if integer == upper_integer {
            let midway = Self::midpoint(fraction, Some(upper_fraction));
            return Ok(Self::joined(&[integer, &midway]));
        }

        // The integer parts differ, so the lower one has a next: that is the key, unless it is the upper key itself.
        let next_integer = Self::after(Some(lower));
        if next_integer < *upper {
            return Ok(next_integer);
        }
        let above = Self::midpoint(fraction, None);
        Ok(Self::joined(&[integer, &above]))
    }

    // The key a drop is anchored at: its anchor's as drawn, or else as stored, where the member placed is no member of the stored list.
    pub fn anchored(
        stored: &StoredList,
        drawn: &DrawnList,
        placed: &RecordId,
        anchor: &RecordId,
    ) -> Result<Self, OrderKeyError> {
        let others = stored.members().iter().filter(|member| member.id() != placed);

        let drawn_anchor = drawn.members().iter().find(|member| member.id() == anchor);
        let stored_anchor = others.clone().find(|member| member.id() == anchor);
        let Some(anchor_key) = drawn_anchor.or(stored_anchor).map(ListMember::key) else {
            return Err(OrderKeyError::AnchorAbsent {
                anchor: anchor.clone(),
            });
        };

        Ok(anchor_key.clone())
    }

    // The key of a member dropped into a list: after its anchor, as drawn or else as stored; with no anchor, first.
    pub fn dropped(
        stored: &StoredList,
        drawn: &DrawnList,
        placed: &RecordId,
        anchor: Option<&RecordId>,
    ) -> Result<Self, OrderKeyError> {
        let others = stored.members().iter().filter(|member| member.id() != placed);

        let Some(anchor) = anchor else {
            let first = others.map(ListMember::key).min();
            return Ok(Self::before(first));
        };
        let anchor_key = Self::anchored(stored, drawn, placed, anchor)?;

        let next = others.map(ListMember::key).filter(|key| **key > anchor_key).min();
        Self::between(Some(&anchor_key), next)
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

    // The fraction midway between two under one integer part, the upper open where nothing is above: what they share, then the digit halfway.
    fn midpoint(mut lower: &[u8], mut upper: Option<&[u8]>) -> Vec<u8> {
        let rank = |digit: &u8| Self::DIGITS.iter().position(|own| own == digit);
        let mut fraction = Vec::new();

        loop {
            if let Some(above) = upper {
                let padded = lower.iter().chain(iter::repeat(&b'0'));
                let shared = above.iter().zip(padded).take_while(|(above, below)| above == below);
                let shared = shared.count();

                fraction.extend_from_slice(&above[..shared]);
                lower = lower.get(shared..).unwrap_or_default();
                upper = Some(&above[shared..]);
            }

            let low = lower.first().and_then(rank).unwrap_or(0);
            let high = upper.and_then(<[u8]>::first).and_then(rank).unwrap_or(Self::DIGITS.len());
            if low + 1 < high {
                fraction.push(Self::DIGITS[(low + high).div_ceil(2)]);
                return fraction;
            }
            if let Some(above) = upper.filter(|above| above.len() > 1) {
                fraction.push(above[0]);
                return fraction;
            }

            fraction.push(Self::DIGITS[low]);
            lower = lower.get(1..).unwrap_or_default();
            upper = None;
        }
    }

    fn joined(parts: &[&[u8]]) -> Self {
        Self(parts.concat().into_iter().map(char::from).collect())
    }
}

// A record in a list. Members order as a list does: by key, and equal keys by the bytes of the id's canonical text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListMember {
    key: OrderKey,
    id: RecordId,
}

impl ListMember {
    pub fn new(id: RecordId, key: OrderKey) -> Self {
        Self { key, id }
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    pub fn key(&self) -> &OrderKey {
        &self.key
    }
}

// A list's members as the stored view holds them: those inside a delete window are among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredList(Vec<ListMember>);

impl StoredList {
    pub fn new(members: Vec<ListMember>) -> Self {
        Self(members)
    }

    pub fn members(&self) -> &[ListMember] {
        &self.0
    }
}

// The same list as the drawn view holds it, which is what a person sees and drops into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawnList(Vec<ListMember>);

impl DrawnList {
    pub fn new(members: Vec<ListMember>) -> Self {
        Self(members)
    }

    pub fn members(&self) -> &[ListMember] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::select;
    use proptest::test_runner::TestRunner;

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

    #[test]
    fn a_key_before_another_is_a_key_that_sorts_before_it_at_every_length_of_the_integer() {
        let floor = format!("A{}", "0".repeat(26));
        let firsts = [
            "a0",
            "a0V",
            "aA",
            "aa",
            "b00",
            "Z0",
            "Zz",
            &format!("B{}", "0".repeat(25)),
            &format!("{floor}V"),
            &format!("A{}1", "0".repeat(25)),
        ];

        let befores = firsts.map(|first| {
            let first = OrderKey::new(first).unwrap();
            let before = OrderKey::before(Some(&first));
            assert_eq!(OrderKey::new(before.as_str()), Ok(before.clone()));
            assert!(before < first, "{before:?} is not before {first:?}");
            before.as_str().to_owned()
        });

        assert_eq!(
            befores,
            [
                "Zz",
                "a0",
                "a9",
                "aZ",
                "az",
                "Yzz",
                "Zy",
                &format!("A{}", "z".repeat(26)),
                &format!("{floor}G"),
                &format!("{floor}V"),
            ]
        );
    }

    #[test]
    fn a_key_between_two_is_a_key_that_sorts_strictly_between_them() {
        let mut runner = TestRunner::deterministic();
        let digit = || select(b"01Vyz".to_vec());
        let key = (
            select(b"AYZabz".to_vec()),
            vec(digit(), 26),
            vec(digit(), 0..3),
        );
        let key = key.prop_filter_map("a key's shape", |(head, digits, fraction)| {
            let integer_digits = match head {
                b'A'..=b'Z' => usize::from(b'Z' - head) + 1,
                lowercase => usize::from(lowercase - b'a') + 1,
            };
            let bytes = [&[head], &digits[..integer_digits], fraction.as_slice()].concat();
            OrderKey::new(str::from_utf8(&bytes).unwrap()).ok()
        });

        let outcome = runner.run(&(key.clone(), key), |(one, other)| {
            let lower = one.clone().min(other.clone());
            let upper = one.max(other);
            prop_assume!(lower < upper);

            let after = OrderKey::between(Some(&lower), None).unwrap();
            let before = OrderKey::between(None, Some(&upper)).unwrap();
            let between = OrderKey::between(Some(&lower), Some(&upper)).unwrap();

            for made in [&after, &before, &between] {
                let read = OrderKey::new(made.as_str());
                prop_assert_eq!(read.as_ref(), Ok(made));
            }
            prop_assert!(lower < after, "{after:?} is not after {lower:?}");
            prop_assert!(before < upper, "{before:?} is not before {upper:?}");
            prop_assert!(
                lower < between && between < upper,
                "{lower:?} {between:?} {upper:?}"
            );
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn two_keys_that_leave_no_room_between_them_are_refused() {
        let first = OrderKey::new("a1").unwrap();
        let second = OrderKey::new("a2").unwrap();

        let refusals = [
            OrderKey::between(Some(&first), Some(&first)),
            OrderKey::between(Some(&second), Some(&first)),
        ];

        assert_eq!(
            refusals,
            [
                Err(OrderKeyError::NoRoom {
                    lower: first.clone(),
                    upper: first.clone(),
                }),
                Err(OrderKeyError::NoRoom {
                    lower: second,
                    upper: first,
                }),
            ]
        );
    }

    #[test]
    fn a_member_dropped_below_itself_keeps_its_place_and_an_anchor_in_neither_view_is_refused() {
        let member =
            |id: &str, key: &str| ListMember::new(RecordId::named(id), OrderKey::new(key).unwrap());
        let big_task = RecordId::named("Big task");
        let unknown_task = RecordId::named("Unknown task");

        let stored = StoredList::new(vec![
            member("Small task", "a0"),
            member("Big task", "a1"),
            member("Held task", "a2"),
            member("Last task", "a3"),
        ]);
        let drawn = DrawnList::new(vec![
            member("Small task", "a0"),
            member("Big task", "a1"),
            member("Last task", "a3"),
        ]);
        let nothing_drawn = DrawnList::new(Vec::new());

        let below_itself = OrderKey::dropped(&stored, &drawn, &big_task, Some(&big_task));
        let below_unknown = OrderKey::dropped(&stored, &drawn, &big_task, Some(&unknown_task));
        let stored_alone = OrderKey::dropped(&stored, &nothing_drawn, &big_task, Some(&big_task));

        assert_eq!(below_itself, Ok(OrderKey::new("a1V").unwrap()));
        assert_eq!(
            [below_unknown, stored_alone],
            [
                Err(OrderKeyError::AnchorAbsent {
                    anchor: unknown_task
                }),
                Err(OrderKeyError::AnchorAbsent { anchor: big_task }),
            ]
        );
    }
}
