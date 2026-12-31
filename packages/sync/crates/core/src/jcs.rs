use std::borrow::BorrowMut;
use std::cmp::Ordering;
use std::iter;
use std::time::Duration;

use crate::digest::RowHash;
use crate::errors::{CanonicalError, JsonError};
use crate::json::Json;
use crate::number::Number;
use crate::stamp::Stamp;

// Canonical text, ordered by its bytes: the order records take by their ids.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Canonical(String);

impl Canonical {
    const CONTROLS: [&str; 0x20] = [
        "\\u0000", "\\u0001", "\\u0002", "\\u0003", "\\u0004", "\\u0005", "\\u0006", "\\u0007",
        "\\b", "\\t", "\\n", "\\u000b", "\\f", "\\r", "\\u000e", "\\u000f", "\\u0010", "\\u0011",
        "\\u0012", "\\u0013", "\\u0014", "\\u0015", "\\u0016", "\\u0017", "\\u0018", "\\u0019",
        "\\u001a", "\\u001b", "\\u001c", "\\u001d", "\\u001e", "\\u001f",
    ];

    pub fn new(value: &Json) -> Self {
        let mut text = String::new();
        Self::write(value, &mut text);

        Self(text)
    }

    // The canonical text of a string.
    pub fn string(text: &str) -> Self {
        let mut string = String::with_capacity(text.len() + 2);
        Self::write_str(text, &mut string);

        Self(string)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, CanonicalError> {
        let value = Json::parse(bytes).map_err(CanonicalError::NotJson)?;
        let canonical = Self::new(&value);
        let encoded = canonical.as_str().as_bytes();
        if encoded == bytes {
            return Ok(canonical);
        }

        let at = encoded.iter().zip(bytes).take_while(|(ours, theirs)| ours == theirs).count();
        Err(CanonicalError::NotCanonical { at })
    }

    // A stored text, read back only as what its kept hash was taken over: the `Canonical` it was.
    pub fn proven(text: Vec<u8>, kept: RowHash) -> Result<Self, CanonicalError> {
        let found = RowHash::sha256(&text);
        if found != kept {
            return Err(CanonicalError::NotHashed { found, kept });
        }

        let text = String::from_utf8(text).map_err(|error| {
            let at = error.utf8_error().valid_up_to();
            CanonicalError::NotJson(JsonError::NotUtf8 { at })
        })?;
        Ok(Self(text))
    }

    // Orders two values as their canonical bytes order, writing neither: containers walk in step.
    pub fn compare(a: &Json, b: &Json) -> Ordering {
        let mut walks: Vec<Walk<'_>> = Vec::new();
        let mut ours = a;
        let mut theirs = b;
        let mut our_next = None;
        let mut their_next = None;
        loop {
            let order = match (ours, theirs) {
                (Json::Array(our_items), Json::Array(their_items)) => {
                    match (our_items.first(), their_items.first()) {
                        (Some(our_item), Some(their_item)) => {
                            walks.push(Walk::Items {
                                ours: our_items,
                                theirs: their_items,
                                at: 0,
                                our_after: our_next,
                                their_after: their_next,
                            });
                            ours = our_item;
                            theirs = their_item;
                            our_next = Some(if our_items.len() > 1 { b',' } else { b']' });
                            their_next = Some(if their_items.len() > 1 { b',' } else { b']' });
                            continue;
                        }
                        (None, Some(their_item)) => b']'.cmp(&Self::first_byte(their_item)),
                        (Some(our_item), None) => Self::first_byte(our_item).cmp(&b']'),
                        (None, None) => our_next.cmp(&their_next),
                    }
                }
                (Json::Object(our_object), Json::Object(their_object)) => {
                    let our_members = our_object.members();
                    let their_members = their_object.members();
                    match (our_members.first(), their_members.first()) {
                        (Some((our_key, our_item)), Some((their_key, their_item))) => {
                            let keys = Self::str_bytes(our_key).cmp(Self::str_bytes(their_key));
                            if keys != Ordering::Equal {
                                return keys;
                            }

                            walks.push(Walk::Members {
                                ours: our_members,
                                theirs: their_members,
                                at: 0,
                                our_after: our_next,
                                their_after: their_next,
                            });
                            ours = our_item;
                            theirs = their_item;
                            our_next = Some(if our_members.len() > 1 { b',' } else { b'}' });
                            their_next = Some(if their_members.len() > 1 { b',' } else { b'}' });
                            continue;
                        }
                        (None, Some(_)) => b'}'.cmp(&b'"'),
                        (Some(_), None) => b'"'.cmp(&b'}'),
                        (None, None) => our_next.cmp(&their_next),
                    }
                }
                (Json::Null, Json::Null) => our_next.cmp(&their_next),
                (Json::Bool(our_bool), Json::Bool(their_bool)) if our_bool == their_bool => {
                    our_next.cmp(&their_next)
                }
                (Json::Number(our_number), Json::Number(their_number)) => {
                    let mut our_buffer = ryu_js::Buffer::new();
                    let mut their_buffer = ryu_js::Buffer::new();
                    let our_bytes = our_number.text(&mut our_buffer).bytes().chain(our_next);
                    let their_bytes =
                        their_number.text(&mut their_buffer).bytes().chain(their_next);
                    our_bytes.cmp(their_bytes)
                }
                (Json::String(our_text), Json::String(their_text)) => {
                    let our_bytes = Self::str_bytes(our_text).chain(our_next);
                    let their_bytes = Self::str_bytes(their_text).chain(their_next);
                    our_bytes.cmp(their_bytes)
                }
                (
                    Json::Null
                    | Json::Bool(_)
                    | Json::Number(_)
                    | Json::String(_)
                    | Json::Array(_)
                    | Json::Object(_),
                    Json::Null
                    | Json::Bool(_)
                    | Json::Number(_)
                    | Json::String(_)
                    | Json::Array(_)
                    | Json::Object(_),
                ) => Self::first_byte(ours).cmp(&Self::first_byte(theirs)),
            };
            if order != Ordering::Equal {
                return order;
            }

            // The pair and the bytes after it are equal, so both containers hold the same count.
            loop {
                let Some(walk) = walks.last_mut() else {
                    return Ordering::Equal;
                };

                match walk {
                    Walk::Items {
                        ours: our_items,
                        theirs: their_items,
                        at,
                        our_after,
                        their_after,
                    } => {
                        *at += 1;
                        let at = *at;
                        let our_items: &[Json] = our_items;
                        let their_items: &[Json] = their_items;
                        let (Some(our_item), Some(their_item)) =
                            (our_items.get(at), their_items.get(at))
                        else {
                            let after = our_after.cmp(&their_after);
                            if after != Ordering::Equal {
                                return after;
                            }

                            walks.pop();
                            continue;
                        };

                        ours = our_item;
                        theirs = their_item;
                        our_next = Some(if at + 1 < our_items.len() { b',' } else { b']' });
                        their_next = Some(if at + 1 < their_items.len() {
                            b','
                        } else {
                            b']'
                        });
                        break;
                    }
                    Walk::Members {
                        ours: our_members,
                        theirs: their_members,
                        at,
                        our_after,
                        their_after,
                    } => {
                        *at += 1;
                        let at = *at;
                        let our_members: &[(Box<str>, Json)] = our_members;
                        let their_members: &[(Box<str>, Json)] = their_members;
                        let (Some((our_key, our_item)), Some((their_key, their_item))) =
                            (our_members.get(at), their_members.get(at))
                        else {
                            let after = our_after.cmp(&their_after);
                            if after != Ordering::Equal {
                                return after;
                            }

                            walks.pop();
                            continue;
                        };

                        let keys = Self::str_bytes(our_key).cmp(Self::str_bytes(their_key));
                        if keys != Ordering::Equal {
                            return keys;
                        }

                        ours = our_item;
                        theirs = their_item;
                        our_next = Some(if at + 1 < our_members.len() {
                            b','
                        } else {
                            b'}'
                        });
                        their_next = Some(if at + 1 < their_members.len() {
                            b','
                        } else {
                            b'}'
                        });
                        break;
                    }
                }
            }
        }
    }

    // The first byte a value's canonical text holds; values of different kinds differ in it.
    pub fn first_byte(value: &Json) -> u8 {
        match value {
            Json::Null => b'n',
            Json::Bool(true) => b't',
            Json::Bool(false) => b'f',
            Json::Number(number) => {
                let mut buffer = ryu_js::Buffer::new();
                let text = number.text(&mut buffer);
                text.bytes().next().unwrap_or(b'0')
            }
            Json::String(_) => b'"',
            Json::Array(_) => b'[',
            Json::Object(_) => b'{',
        }
    }

    // Recursive on the value's depth, which JSON_MAX_DEPTH keeps within a 2 MiB thread.
    pub fn write(value: &Json, out: &mut String) {
        match value {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Number(number) => number.write(out),
            Json::String(text) => Self::write_str(text, out),
            Json::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    Self::write(item, out);
                }
                out.push(']');
            }
            Json::Object(object) => {
                out.push('{');
                for (index, (key, item)) in object.members().iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    Self::write_str(key, out);
                    out.push(':');
                    Self::write(item, out);
                }
                out.push('}');
            }
        }
    }

    pub fn write_str(text: &str, out: &mut String) {
        out.push('"');
        Self::write_escaped(text, out);
        out.push('"');
    }

    // A string's characters as canonical text writes them between its quotes: each run between escapes as it is.
    pub fn write_escaped(text: &str, out: &mut String) {
        let mut run_start = 0;
        // What is escaped is ASCII, so a text is looked through by its bytes, and one with nothing to escape is one run.
        for (at, byte) in text.bytes().enumerate() {
            let Some(escape) = Self::escape(char::from(byte)) else {
                continue;
            };
            out.push_str(&text[run_start..at]);
            out.push_str(escape);
            run_start = at + 1;
        }
        out.push_str(&text[run_start..]);
    }

    // The escape for a quote, a backslash or a control; none for any other character.
    pub fn escape(character: char) -> Option<&'static str> {
        match character {
            '"' => Some("\\\""),
            '\\' => Some("\\\\"),
            '\0'..='\u{1f}' => Self::CONTROLS.get(character as usize).copied(),
            _ => None,
        }
    }

    // The bytes write_str writes for a string, quotes included, one at a time.
    pub fn str_bytes(text: &str) -> impl Iterator<Item = u8> + '_ {
        let escaped = text.chars().flat_map(|character| {
            let mut buffer = [0; 6];
            let length = match Self::escape(character) {
                Some(escape) => {
                    buffer[..escape.len()].copy_from_slice(escape.as_bytes());
                    escape.len()
                }
                None => character.encode_utf8(&mut buffer).len(),
            };
            buffer.into_iter().take(length)
        });
        iter::once(b'"').chain(escaped).chain(iter::once(b'"'))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    // The same text keeping no memory but its bytes, for one that is held: writing leaves room to grow.
    pub fn shrunk(mut self) -> Self {
        self.0.shrink_to_fit();
        self
    }
}

// Two containers Canonical::compare walks in step: their items, the index, the bytes after each.
enum Walk<'v> {
    Items {
        ours: &'v [Json],
        theirs: &'v [Json],
        at: usize,
        our_after: Option<u8>,
        their_after: Option<u8>,
    },
    Members {
        ours: &'v [(Box<str>, Json)],
        theirs: &'v [(Box<str>, Json)],
        at: usize,
        our_after: Option<u8>,
        their_after: Option<u8>,
    },
}

// A canonical text being written, and the containers still open in it, innermost last.
pub struct OpenText {
    text: String,
    open: Vec<OpenContainer>,
}

impl OpenText {
    // Closes what writers deeper than `depth` left open, then readies the next value at `depth`.
    fn next_value(&mut self, depth: usize) -> &mut String {
        for container in self.open.drain(depth + 1..).rev() {
            self.text.push(container.closing);
        }

        let Some(container) = self.open.last_mut() else {
            unreachable!("a writer's own container stays open while the writer lives");
        };
        if !container.empty {
            self.text.push(',');
        }
        container.empty = false;

        &mut self.text
    }

    fn open(&mut self, opening: char, closing: char) {
        self.text.push(opening);
        self.open.push(OpenContainer {
            closing,
            empty: true,
            #[cfg(debug_assertions)]
            last_member: None,
        });
    }

    // Whether `name` follows, in UTF-16 order, the member written last at `depth`, which it becomes.
    #[cfg(debug_assertions)]
    fn follows(&mut self, depth: usize, name: &str) -> bool {
        let Some(container) = self.open.get_mut(depth) else {
            unreachable!("a writer's own container stays open while the writer lives");
        };
        let last = container.last_member.replace(name.into());
        last.is_none_or(|last| last.encode_utf16().lt(name.encode_utf16()))
    }
}

// A container open in a text: its closing byte, whether it holds a value yet, and in debug the last member's name.
struct OpenContainer {
    closing: char,
    empty: bool,
    #[cfg(debug_assertions)]
    last_member: Option<Box<str>>,
}

// An object written member by member, in jcs order, from typed values only.
#[must_use]
pub struct ObjectWriter<T> {
    text: T,
    depth: usize,
}

impl ObjectWriter<OpenText> {
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    // One whose text has room for `capacity` bytes before it grows.
    pub fn with_capacity(capacity: usize) -> Self {
        let mut text = OpenText {
            text: String::with_capacity(capacity),
            open: Vec::new(),
        };
        text.open('{', '}');

        Self { text, depth: 0 }
    }

    // Closes every container still open, this object last.
    pub fn finish(self) -> Canonical {
        let OpenText { mut text, open } = self.text;
        for container in open.into_iter().rev() {
            text.push(container.closing);
        }

        Canonical(text)
    }
}

impl Default for ObjectWriter<OpenText> {
    fn default() -> Self {
        Self::new()
    }
}

// A nested writer has no finish: its container closes when its opener writes again or finishes.
impl<T: BorrowMut<OpenText>> ObjectWriter<T> {
    fn member(&mut self, name: &str) -> &mut String {
        #[cfg(debug_assertions)]
        {
            let follows = self.text.borrow_mut().follows(self.depth, name);
            assert!(
                follows,
                "jcs orders the member {name:?} before one already written"
            );
        }

        let text = self.text.borrow_mut().next_value(self.depth);
        Canonical::write_str(name, text);
        text.push(':');
        text
    }

    pub fn json(&mut self, name: &str, value: &Json) {
        Canonical::write(value, self.member(name));
    }

    pub fn canonical(&mut self, name: &str, value: &Canonical) {
        self.member(name).push_str(value.as_str());
    }

    // An array of canonical items as a store kept them, comma-joined, written verbatim.
    pub fn stored_items(&mut self, name: &str, joined: &str) {
        let text = self.member(name);
        text.push('[');
        text.push_str(joined);
        text.push(']');
    }

    // Every member of another object, in its own order, each after those written here.
    pub fn members(&mut self, object: &Canonical) {
        let members = object.as_str().strip_prefix('{').and_then(|text| text.strip_suffix('}'));
        let Some(members) = members else {
            unreachable!("an object's canonical text stands between its braces");
        };
        if members.is_empty() {
            return;
        }

        self.text.borrow_mut().next_value(self.depth).push_str(members);
    }

    pub fn count(&mut self, name: &str, count: u64) {
        Number::write_count(count, self.member(name));
    }

    // A duration as its whole milliseconds.
    pub fn millis(&mut self, name: &str, duration: Duration) {
        let millis = u64::try_from(duration.as_millis()).unwrap_or(Number::MAX_SAFE_COUNT);
        self.count(name, millis);
    }

    pub fn str(&mut self, name: &str, text: &str) {
        Canonical::write_str(text, self.member(name));
    }

    pub fn str_or_null(&mut self, name: &str, text: Option<&str>) {
        let value = self.member(name);
        match text {
            Some(text) => Canonical::write_str(text, value),
            None => value.push_str("null"),
        }
    }

    pub fn null(&mut self, name: &str) {
        self.member(name).push_str("null");
    }

    pub fn bool(&mut self, name: &str, value: bool) {
        let literal = if value { "true" } else { "false" };
        self.member(name).push_str(literal);
    }

    pub fn stamp(&mut self, name: &str, stamp: Stamp) {
        stamp.write(self.member(name));
    }

    pub fn object(&mut self, name: &str) -> ObjectWriter<&mut OpenText> {
        self.member(name);
        let text = self.text.borrow_mut();
        text.open('{', '}');

        ObjectWriter {
            text,
            depth: self.depth + 1,
        }
    }

    pub fn array(&mut self, name: &str) -> ArrayWriter<'_> {
        self.member(name);
        let text = self.text.borrow_mut();
        text.open('[', ']');

        ArrayWriter {
            text,
            depth: self.depth + 1,
        }
    }
}

// An array written item by item, each item typed; it closes as a nested object writer does.
#[must_use]
pub struct ArrayWriter<'w> {
    text: &'w mut OpenText,
    depth: usize,
}

impl ArrayWriter<'_> {
    pub fn json(&mut self, value: &Json) {
        Canonical::write(value, self.text.next_value(self.depth));
    }

    pub fn object(&mut self) -> ObjectWriter<&mut OpenText> {
        self.text.next_value(self.depth);
        self.text.open('{', '}');

        ObjectWriter {
            text: &mut *self.text,
            depth: self.depth + 1,
        }
    }

    pub fn canonical(&mut self, value: &Canonical) {
        self.text.next_value(self.depth).push_str(value.as_str());
    }

    pub fn str(&mut self, text: &str) {
        Canonical::write_str(text, self.text.next_value(self.depth));
    }

    pub fn stamp(&mut self, stamp: Stamp) {
        stamp.write(self.text.next_value(self.depth));
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::{btree_map, vec};
    use proptest::prelude::*;
    use proptest::sample::select;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    use super::*;
    use crate::errors::JsonError;
    use crate::json::Object;
    use crate::number::Number;

    #[test]
    fn a_kept_hash_proves_the_text_it_was_taken_of_and_no_other() {
        let text = Canonical::new(&Json::String("Big task".into()));
        let kept = RowHash::new(&text);

        let same = Canonical::proven(br#""Big task""#.to_vec(), kept);
        let altered = Canonical::proven(br#""Bad task""#.to_vec(), kept);
        let cut_short = Canonical::proven(br#""Big "#.to_vec(), kept);

        assert_eq!(same, Ok(text));
        assert_eq!(
            [altered, cut_short].map(|read| read.unwrap_err().to_string()),
            [
                "not the text its hash was kept for: it hashes to 69a6b038952e4099fdde561549e032e18d9db1fe37a88502b5395420b0f08587, \
                 not ea447a634fb1924f0db873cca3023e087233c440550aef192f36fe4d3e311a2e",
                "not the text its hash was kept for: it hashes to fff98556f84f0206fa56345e2cd90115cccee4f224e942de8b98268d4b59b78f, \
                 not ea447a634fb1924f0db873cca3023e087233c440550aef192f36fe4d3e311a2e",
            ]
        );
    }

    #[test]
    fn every_encoding_parses_back_to_its_value_and_is_canonical() {
        let text = vec(any::<char>(), 0..6).prop_map(String::from_iter);
        let leaf = prop_oneof![
            Just(Json::Null),
            any::<bool>().prop_map(Json::Bool),
            any::<u64>().prop_filter_map("a finite double", |bits| {
                Number::new(f64::from_bits(bits)).ok().map(Json::Number)
            }),
            text.clone().prop_map(|text| Json::String(text.into())),
        ];
        let values = leaf.prop_recursive(4, 48, 6, move |inner| {
            prop_oneof![
                vec(inner.clone(), 0..6).prop_map(|items| Json::Array(items.into())),
                btree_map(text.clone().prop_map(String::into_boxed_str), inner, 0..6)
                    .prop_map(|members| Json::Object(Object::new(members))),
            ]
        });

        let outcome = TestRunner::deterministic().run(&values, |value| {
            let canonical = Canonical::new(&value);
            let reparsed = Json::parse(canonical.as_str().as_bytes());
            let rechecked = Canonical::parse(canonical.as_str().as_bytes());

            prop_assert_eq!(reparsed, Ok(value));
            prop_assert_eq!(rechecked, Ok(canonical));
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn an_object_takes_anothers_members_after_its_own_and_keeps_only_its_bytes_once_shrunk() {
        let mut inner = ObjectWriter::new();
        inner.count("b", 1);
        inner.str("c", "Big task");
        let inner = inner.finish().shrunk();

        let mut outer = ObjectWriter::new();
        outer.null("a");
        outer.members(&ObjectWriter::new().finish());
        outer.members(&inner);

        assert_eq!(inner.0.capacity(), inner.as_str().len());
        assert_eq!(
            outer.finish().as_str(),
            r#"{"a":null,"b":1,"c":"Big task"}"#
        );
    }

    #[test]
    fn values_compare_as_the_bytes_of_their_canonical_texts() {
        let leaf = select(vec![
            Json::Null,
            Json::Bool(true),
            Json::Bool(false),
            Json::Number(Number::from(1_u32)),
            Json::Number(Number::from(10_u32)),
            Json::Number(Number::new(1.5).unwrap()),
            Json::String("a".into()),
            Json::String("ab".into()),
            Json::String("a\"".into()),
            Json::String("a\\".into()),
            Json::String("\u{1}".into()),
            Json::String("a#".into()),
        ]);
        let values = leaf.prop_recursive(2, 12, 3, |inner| {
            let keys =
                select(vec!["a", "ab", "b", "a\"", "a\\", "\u{1}", "a#"]).prop_map(Box::from);
            prop_oneof![
                vec(inner.clone(), 0..3).prop_map(|items| Json::Array(items.into())),
                btree_map(keys, inner, 0..3).prop_map(|members| Json::Object(Object::new(members))),
            ]
        });
        let pairs = (values.clone(), values);
        let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
        let mut runner = TestRunner::new_with_rng(Config::with_cases(1_000), rng);

        let outcome = runner.run(&pairs, |(a, b)| {
            let ours = Canonical::new(&a);
            let theirs = Canonical::new(&b);

            let by_bytes = ours.as_str().as_bytes().cmp(theirs.as_str().as_bytes());
            prop_assert_eq!(Canonical::compare(&a, &b), by_bytes);
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn values_alike_but_for_a_later_member_or_item_compare_by_their_canonical_bytes() {
        let pairs = [
            (r#"{"a":1,"b":1}"#, r#"{"a":1,"b":10}"#),
            (r#"{"a":1,"b":1}"#, r#"{"a":1,"c":1}"#),
            (r#"[[1],2]"#, r#"[[1]]"#),
            (r#"{"a":{"b":1},"c":2}"#, r#"{"a":{"b":1}}"#),
            (r#"[true]"#, r#"[true,1]"#),
            (r#"{"a":1,"b":null}"#, r#"{"a":1,"b":null}"#),
            (r#"[0,1,2]"#, r#"[0,10]"#),
            (r#"[0,10]"#, r#"[0,1,2]"#),
            (r#"{"a":0,"b":1,"c":2}"#, r#"{"a":0,"b":10}"#),
            (r#"{"a":0,"b":10}"#, r#"{"a":0,"b":1,"c":2}"#),
        ];

        let orders: Vec<(Ordering, Ordering)> = pairs
            .iter()
            .map(|(a, b)| {
                let a = Json::parse(a.as_bytes()).unwrap();
                let b = Json::parse(b.as_bytes()).unwrap();
                let by_bytes = Canonical::new(&a).as_str().cmp(Canonical::new(&b).as_str());
                (Canonical::compare(&a, &b), by_bytes)
            })
            .collect();

        assert_eq!(
            orders,
            [
                (Ordering::Greater, Ordering::Greater),
                (Ordering::Less, Ordering::Less),
                (Ordering::Less, Ordering::Less),
                (Ordering::Less, Ordering::Less),
                (Ordering::Greater, Ordering::Greater),
                (Ordering::Equal, Ordering::Equal),
                (Ordering::Less, Ordering::Less),
                (Ordering::Greater, Ordering::Greater),
                (Ordering::Less, Ordering::Less),
                (Ordering::Greater, Ordering::Greater),
            ]
        );
    }

    #[test]
    fn strings_escape_quote_backslash_and_controls_only() {
        let controls: String = (0..0x20).filter_map(char::from_u32).collect();
        let text = format!("{controls}\"\\/\u{7f}\u{2028}\u{e9}\u{1f600}");

        let canonical = Canonical::new(&Json::String(text.into()));

        assert_eq!(
            canonical.as_str(),
            concat!(
                r#""\u0000\u0001\u0002\u0003\u0004\u0005\u0006\u0007\b\t\n\u000b\f\r\u000e\u000f"#,
                r#"\u0010\u0011\u0012\u0013\u0014\u0015\u0016\u0017\u0018\u0019\u001a\u001b\u001c\u001d"#,
                r#"\u001e\u001f\"\\/"#,
                "\u{7f}\u{2028}\u{e9}\u{1f600}\"",
            )
        );
    }

    #[test]
    fn records_order_by_the_utf8_bytes_of_their_canonical_ids() {
        let private_use = Canonical::new(&Json::String("\u{e000}".into()));
        let emoji = Canonical::new(&Json::String("\u{1f600}".into()));
        let tuple = Canonical::new(&Json::Array(
            ["a".into(), "b".into()].map(Json::String).into(),
        ));

        let mut ids = [emoji.clone(), tuple.clone(), private_use.clone()];
        ids.sort();

        assert_eq!(ids, [private_use, emoji, tuple]);
    }

    #[test]
    fn writing_appends_to_the_callers_buffer() {
        let value = Json::parse(br#"{"b":[1.50,true],"a":null}"#).unwrap();
        let mut page = String::from("[");

        Canonical::write(&value, &mut page);
        Canonical::write(&value, &mut page);

        assert_eq!(
            page,
            r#"[{"a":null,"b":[1.5,true]}{"a":null,"b":[1.5,true]}"#
        );
    }

    #[test]
    fn a_nested_container_closes_when_the_writer_that_opened_it_writes_again_or_finishes() {
        let stamp = Stamp::parse("5:0:r_aaaaaaaaaaaa").unwrap();
        let mut writer = ObjectWriter::new();

        let mut notes = writer.object("a");
        notes.str("text", "Big \"task\"");
        let mut register = notes.array("u");
        register.json(&Json::Null);
        register.stamp(stamp);
        writer.bool("b", true);
        writer.count("c", 10);
        let mut tags = writer.array("d");
        tags.str("x");
        let mut pages = writer.array("e");
        pages.object().str("kind", "reset");
        pages.object().stored_items("rows", r#"{"t":"card"},{"t":"lap"}"#);
        writer.stored_items("f", "");
        writer.str_or_null("g", None);
        let canonical = writer.finish();

        assert_eq!(
            canonical.as_str(),
            r#"{"a":{"text":"Big \"task\"","u":[null,"5:0:r_aaaaaaaaaaaa"]},"b":true,"c":10,"d":["x"],"e":[{"kind":"reset"},{"rows":[{"t":"card"},{"t":"lap"}]}],"f":[],"g":null}"#
        );
        assert_eq!(
            Canonical::parse(canonical.as_str().as_bytes()),
            Ok(canonical)
        );
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = r#"jcs orders the member "epoch" before one already written"#)]
    fn a_writer_orders_members_by_utf16_units_within_each_object_and_refuses_one_out_of_order() {
        let mut writer = ObjectWriter::new();

        let mut pages = writer.object("pages");
        pages.str("\u{1f600}", "Big task");
        pages.str("\u{ff21}", "Small task");
        writer.count("serverTime", 1000);
        writer.str("epoch", "Epoch one");
    }

    #[test]
    fn parsing_accepts_only_bytes_that_reencode_to_themselves() {
        let parsed = [
            r#"{"a":1,"b":[]}"#,
            r#"{"b":1,"a":2}"#,
            r#"[1.0]"#,
            r#""\u0041""#,
            r#"{"a":1,"a":1}"#,
        ]
        .map(|text| Canonical::parse(text.as_bytes()));

        assert_eq!(
            parsed,
            [
                Ok(Canonical(r#"{"a":1,"b":[]}"#.into())),
                Err(CanonicalError::NotCanonical { at: 2 }),
                Err(CanonicalError::NotCanonical { at: 2 }),
                Err(CanonicalError::NotCanonical { at: 1 }),
                Err(CanonicalError::NotJson(JsonError::RepeatedKey { at: 7 })),
            ]
        );
    }
}
