use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::errors::JsonError;
use crate::limits::JSON_MAX_DEPTH;
use crate::number::{self, Number};

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(Number),
    String(Box<str>),
    Array(Box<[Json]>),
    Object(Object),
}

impl Json {
    pub fn parse(bytes: &[u8]) -> Result<Self, JsonError> {
        let text = std::str::from_utf8(bytes).map_err(|error| JsonError::NotUtf8 {
            at: error.valid_up_to(),
        })?;

        Reader::new(text).document()
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "a boolean",
            Self::Number(_) => "a number",
            Self::String(_) => "a string",
            Self::Array(_) => "an array",
            Self::Object(_) => "an object",
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Null | Self::Number(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => {
                None
            }
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    pub fn as_number(&self) -> Option<Number> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(items) => Some(items),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Object(_) => {
                None
            }
        }
    }

    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(object) => Some(object),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Array(_) => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object()?.get(key)
    }

    // How many containers nest at its deepest: none in a scalar, one in an array or an object of scalars.
    pub fn depth(&self) -> usize {
        let mut deepest = 0;
        let mut unread = vec![(self, 0)];
        while let Some((value, above)) = unread.pop() {
            match value {
                Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) => {}
                Self::Array(items) => {
                    deepest = deepest.max(above + 1);
                    unread.extend(items.iter().map(|item| (item, above + 1)));
                }
                Self::Object(object) => {
                    deepest = deepest.max(above + 1);
                    let members = object.members().iter();
                    unread.extend(members.map(|(_, member)| (member, above + 1)));
                }
            }
        }

        deepest
    }

    // Whether a string or a member name anywhere within holds U+0000.
    pub fn holds_nul(&self) -> bool {
        let mut unread = vec![self];
        while let Some(value) = unread.pop() {
            match value {
                Self::Null | Self::Bool(_) | Self::Number(_) => {}
                Self::String(text) => {
                    if text.contains('\0') {
                        return true;
                    }
                }
                Self::Array(items) => unread.extend(items.iter()),
                Self::Object(object) => {
                    for (name, member) in object.members() {
                        if name.contains('\0') {
                            return true;
                        }
                        unread.push(member);
                    }
                }
            }
        }

        false
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object(Box<[(Box<str>, Json)]>);

impl Object {
    pub fn new(members: BTreeMap<Box<str>, Json>) -> Self {
        let mut members: Vec<(Box<str>, Json)> = members.into_iter().collect();
        members.sort_by(|(a, _), (b, _)| Self::compare_keys(a, b));

        Self(members.into_boxed_slice())
    }

    // By UTF-16 code units: as UTF-8 bytes order, but a character past U+FFFF precedes one from U+E000 to U+FFFF.
    pub fn compare_keys(a: &str, b: &str) -> Ordering {
        let differing = a.bytes().zip(b.bytes()).find(|(a_byte, b_byte)| a_byte != b_byte);
        let Some((a_byte, b_byte)) = differing else {
            return a.len().cmp(&b.len());
        };

        let past_ffff = |byte: u8| byte >= 0xF0;
        let from_e000 = |byte: u8| byte == 0xEE || byte == 0xEF;
        let surrogates_meet_e000 =
            (past_ffff(a_byte) && from_e000(b_byte)) || (from_e000(a_byte) && past_ffff(b_byte));
        if surrogates_meet_e000 {
            return b_byte.cmp(&a_byte);
        }

        a_byte.cmp(&b_byte)
    }

    pub fn members(&self) -> &[(Box<str>, Json)] {
        &self.0
    }

    pub fn into_members(self) -> Box<[(Box<str>, Json)]> {
        self.0
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        let found = self.0.binary_search_by(|(probe, _)| Self::compare_keys(probe, key)).ok()?;
        self.0.get(found).map(|(_, value)| value)
    }

    // The object with a member of that name: in place of the one it holds, or beside the others.
    pub fn with_member(&self, name: &str, value: Json) -> Self {
        let found = self.0.binary_search_by(|(probe, _)| Self::compare_keys(probe, name));
        let mut members = self.0.to_vec();
        match found {
            Ok(place) => members[place].1 = value,
            Err(place) => members.insert(place, (name.into(), value)),
        }

        Self(members.into_boxed_slice())
    }

    // Whether it holds no member but these: what a strict reader asks before it reads one.
    pub fn holds_only(&self, names: &[&str]) -> bool {
        self.0.iter().all(|(name, _)| names.contains(&&**name))
    }
}

// A JSON object built member by member, in any order.
#[derive(Debug, Default)]
pub struct ObjectBuilder {
    members: BTreeMap<Box<str>, Json>,
}

impl ObjectBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn json(mut self, name: &str, value: Json) -> Self {
        self.members.insert(name.into(), value);
        self
    }

    pub fn str(self, name: &str, text: &str) -> Self {
        self.json(name, Json::String(text.into()))
    }

    pub fn str_or_null(self, name: &str, text: Option<&str>) -> Self {
        self.json(
            name,
            text.map_or(Json::Null, |text| Json::String(text.into())),
        )
    }

    pub fn count(self, name: &str, count: u64) -> Self {
        self.json(name, Json::Number(Number::count(count)))
    }

    pub fn bool(self, name: &str, value: bool) -> Self {
        self.json(name, Json::Bool(value))
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn object(self) -> Json {
        Json::Object(Object::new(self.members))
    }
}

// A text of JSON read one value at a time, for one too long to hold as a tree: its reader opens the objects and lists it knows, takes each member or item in turn, and lets go of each value before it reads the next.
pub struct JsonWalk<'a> {
    reader: Reader<'a>,
    open: Vec<Walked>,
}

// An object or a list a walk is within: the keys met so far, or whether an item was.
enum Walked {
    Object(BTreeSet<Box<str>>),
    Array { begun: bool },
}

impl<'a> JsonWalk<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, JsonError> {
        let text = std::str::from_utf8(bytes).map_err(|error| JsonError::NotUtf8 {
            at: error.valid_up_to(),
        })?;

        Ok(Self {
            reader: Reader::new(text),
            open: Vec::new(),
        })
    }

    pub fn open_object(&mut self) -> Result<(), JsonError> {
        self.open(b'{', "an object", Walked::Object(BTreeSet::new()))
    }

    pub fn open_array(&mut self) -> Result<(), JsonError> {
        self.open(b'[', "a list", Walked::Array { begun: false })
    }

    fn open(&mut self, begins: u8, what: &'static str, within: Walked) -> Result<(), JsonError> {
        self.reader.skip_whitespace();
        let at = self.reader.at;
        if self.reader.peek() != Some(begins) {
            return Err(JsonError::Expected { at, what });
        }
        if self.open.len() == JSON_MAX_DEPTH {
            return Err(JsonError::TooDeep { at });
        }

        self.reader.at += 1;
        self.open.push(within);
        Ok(())
    }

    // The key of the next member of the object the walk is within, whose value stands next; none once the object closed.
    pub fn next_key(&mut self) -> Result<Option<Box<str>>, JsonError> {
        self.reader.skip_whitespace();
        let at = self.reader.at;
        let Some(Walked::Object(met)) = self.open.last_mut() else {
            return Err(JsonError::Expected { at, what: "a key" });
        };

        match (self.reader.peek(), met.is_empty()) {
            (Some(b'}'), _) => {
                self.reader.at += 1;
                self.open.pop();
                return Ok(None);
            }
            (Some(b','), false) => self.reader.at += 1,
            (Some(_) | None, true) => {}
            (Some(_) | None, false) => {
                let what = "',' or '}'";
                return Err(JsonError::Expected { at, what });
            }
        }

        let key = self.reader.key(&Members::new())?;
        if !met.insert(key.clone()) {
            return Err(JsonError::RepeatedKey { at });
        }
        Ok(Some(key))
    }

    // Whether the list the walk is within has another item, which stands next; it closed where it has none.
    pub fn next_item(&mut self) -> Result<bool, JsonError> {
        self.reader.skip_whitespace();
        let at = self.reader.at;
        let Some(Walked::Array { begun }) = self.open.last_mut() else {
            return Err(JsonError::Expected {
                at,
                what: "an item",
            });
        };

        match (self.reader.peek(), *begun) {
            (Some(b']'), _) => {
                self.reader.at += 1;
                self.open.pop();
                return Ok(false);
            }
            (Some(b','), true) => self.reader.at += 1,
            (Some(_) | None, false) => *begun = true,
            (Some(_) | None, true) => {
                let what = "',' or ']'";
                return Err(JsonError::Expected { at, what });
            }
        }
        Ok(true)
    }

    // The value that stands next, whole, and the bytes of the text it is.
    pub fn value(&mut self) -> Result<(Json, std::ops::Range<usize>), JsonError> {
        self.reader.skip_whitespace();
        let from = self.reader.at;
        let value = self.reader.value()?;
        if self.open.len() + value.depth() > JSON_MAX_DEPTH {
            return Err(JsonError::TooDeep { at: from });
        }

        Ok((value, from..self.reader.at))
    }

    // Nothing follows the value the walk read.
    pub fn end(mut self) -> Result<(), JsonError> {
        self.reader.skip_whitespace();
        match self.reader.at < self.reader.text.len() || !self.open.is_empty() {
            true => Err(JsonError::TrailingText { at: self.reader.at }),
            false => Ok(()),
        }
    }
}

// A text read as `ObjectWriter` writes one: value after value in the order its reader knows, with no tree between. A step that meets anything else answers none. That is no refusal: whoever gets none reads the text as a tree, which reads it after all or says what is wrong with it.
pub struct CanonicalWalk<'a> {
    reader: Reader<'a>,
    depth: usize,
}

impl<'a> CanonicalWalk<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;

        Some(Self {
            reader: Reader::new(text),
            depth: 0,
        })
    }

    fn rest(&self) -> &'a [u8] {
        self.reader.text.as_bytes().get(self.reader.at..).unwrap_or_default()
    }

    // Steps over a brace, a bracket or a comma.
    pub fn sign(&mut self, sign: u8) -> Option<()> {
        if self.reader.peek() != Some(sign) {
            return None;
        }

        self.reader.at += 1;
        match sign {
            b'{' | b'[' => self.depth += 1,
            b'}' | b']' => self.depth = self.depth.checked_sub(1)?,
            _ => {}
        }
        Some(())
    }

    // Whether an object was opened just now, so that no comma stands before its next member. What was read last ends with an opening brace only then.
    fn begins(&self) -> bool {
        self.reader.at > 0 && self.reader.text.as_bytes()[self.reader.at - 1] == b'{'
    }

    // Steps to the value of the next member of the object, where it has this name.
    pub fn member(&mut self, name: &str) -> Option<()> {
        let rest = self.rest();
        let rest = if self.begins() {
            rest
        } else {
            rest.strip_prefix(b",")?
        };
        let value =
            rest.strip_prefix(b"\"")?.strip_prefix(name.as_bytes())?.strip_prefix(b"\":")?;

        self.reader.at = self.reader.text.len() - value.len();
        Some(())
    }

    // Steps to the value of the next member, whose name orders after the one before it, and says that name. Behind the last there is none, and the object is closed.
    pub fn next_member(&mut self, before: Option<&str>) -> Option<Option<&'a str>> {
        if self.sign(b'}').is_some() {
            return Some(None);
        }

        if !self.begins() {
            self.sign(b',')?;
        }
        let name = self.plain_text()?;
        self.sign(b':')?;
        let follows = before.is_none_or(|before| Object::compare_keys(before, name).is_lt());
        follows.then_some(Some(name))
    }

    // A string that holds no escape, and so reads as it is written.
    pub fn plain_text(&mut self) -> Option<&'a str> {
        if self.reader.peek() != Some(b'"') {
            return None;
        }

        let opened = self.reader.at;
        self.reader.at += 1;
        let plain = self.reader.plain_run();
        if self.reader.peek() != Some(b'"') {
            self.reader.at = opened;
            return None;
        }

        self.reader.at += 1;
        Some(plain)
    }

    pub fn text(&mut self) -> Option<Box<str>> {
        if self.reader.peek() != Some(b'"') {
            return None;
        }

        self.reader.string().ok()
    }

    // The text or the count of the next member, where it has this name, or nothing where the text goes on with another member.
    pub fn optional_text(&mut self, name: &str) -> Option<Option<Box<str>>> {
        if self.member(name).is_none() {
            return Some(None);
        }

        self.text().map(Some)
    }

    pub fn optional_count(&mut self, name: &str) -> Option<Option<u64>> {
        if self.member(name).is_none() {
            return Some(None);
        }

        self.count().map(Some)
    }

    pub fn flag(&mut self) -> Option<bool> {
        let rest = self.rest();
        let (flag, length) = match (rest.starts_with(b"true"), rest.starts_with(b"false")) {
            (true, _) => (true, 4),
            (false, true) => (false, 5),
            (false, false) => return None,
        };

        self.reader.at += length;
        Some(flag)
    }

    // A count as its digits, no higher than a number tells every count apart.
    pub fn count(&mut self) -> Option<u64> {
        let digits = self.rest().iter().take_while(|byte| byte.is_ascii_digit()).count();
        let from = self.reader.at;
        let count = number::plain_decimal(&self.reader.text[from..from + digits]).ok()?;
        if count > Number::MAX_SAFE_COUNT {
            return None;
        }

        self.reader.at += digits;
        Some(count)
    }

    // Any value, whole, no deeper than a tree of the text would hold it.
    pub fn value(&mut self) -> Option<Json> {
        let value = self.reader.value().ok()?;
        let nests = matches!(value, Json::Array(_) | Json::Object(_));
        if nests && self.depth + value.depth() > JSON_MAX_DEPTH {
            return None;
        }

        Some(value)
    }

    pub fn end(self) -> Option<()> {
        (self.depth == 0 && self.reader.at == self.reader.text.len()).then_some(())
    }
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    open: Vec<Open>,
}

enum Open {
    Array(Vec<Json>),
    Object { members: Members, key: Box<str> },
}

// The members of an object met so far. Canonical text names them in order, and one that does not is put in order beside a map, so no text makes a reader move what it read again and again.
enum Members {
    InOrder(Vec<(Box<str>, Json)>),
    Unordered(BTreeMap<Box<str>, Json>),
}

impl Members {
    fn new() -> Self {
        Self::InOrder(Vec::new())
    }

    fn follows(met: &[(Box<str>, Json)], name: &str) -> bool {
        met.last().is_none_or(|(last, _)| Object::compare_keys(last, name).is_lt())
    }

    fn holds(&self, name: &str) -> bool {
        match self {
            Self::InOrder(met) => {
                !Self::follows(met, name) && met.iter().any(|(held, _)| **held == *name)
            }
            Self::Unordered(met) => met.contains_key(name),
        }
    }

    fn with(self, name: Box<str>, value: Json) -> Self {
        match self {
            Self::InOrder(mut met) if Self::follows(&met, &name) => {
                met.push((name, value));
                Self::InOrder(met)
            }
            Self::InOrder(met) => {
                let mut unordered: BTreeMap<Box<str>, Json> = met.into_iter().collect();
                unordered.insert(name, value);
                Self::Unordered(unordered)
            }
            Self::Unordered(mut met) => {
                met.insert(name, value);
                Self::Unordered(met)
            }
        }
    }

    fn object(self) -> Object {
        match self {
            Self::InOrder(met) => Object(met.into_boxed_slice()),
            Self::Unordered(met) => Object::new(met),
        }
    }
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            at: 0,
            open: Vec::new(),
        }
    }

    fn document(mut self) -> Result<Json, JsonError> {
        let value = self.value()?;

        self.skip_whitespace();
        if self.at < self.text.len() {
            return Err(JsonError::TrailingText { at: self.at });
        }

        Ok(value)
    }

    fn value(&mut self) -> Result<Json, JsonError> {
        loop {
            let Some(value) = self.read_or_open()? else {
                continue;
            };

            let Some(outermost) = self.close_containers(value)? else {
                continue;
            };

            return Ok(outermost);
        }
    }

    fn read_or_open(&mut self) -> Result<Option<Json>, JsonError> {
        self.skip_whitespace();
        let at = self.at;
        let rest = self.text.as_bytes().get(at..).unwrap_or_default();

        match rest.first() {
            Some(b'{' | b'[') if self.open.len() == JSON_MAX_DEPTH => {
                Err(JsonError::TooDeep { at })
            }
            Some(b'{') => {
                self.at += 1;
                self.skip_whitespace();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Some(Json::Object(Object::default())));
                }

                let members = Members::new();
                let key = self.key(&members)?;
                self.open.push(Open::Object { members, key });
                Ok(None)
            }
            Some(b'[') => {
                self.at += 1;
                self.skip_whitespace();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Some(Json::Array(Box::default())));
                }

                self.open.push(Open::Array(Vec::new()));
                Ok(None)
            }
            Some(b'"') => {
                let text = self.string()?;
                Ok(Some(Json::String(text)))
            }
            Some(b't') if rest.starts_with(b"true") => {
                self.at += 4;
                Ok(Some(Json::Bool(true)))
            }
            Some(b'f') if rest.starts_with(b"false") => {
                self.at += 5;
                Ok(Some(Json::Bool(false)))
            }
            Some(b'n') if rest.starts_with(b"null") => {
                self.at += 4;
                Ok(Some(Json::Null))
            }
            Some(b'-' | b'0'..=b'9') => {
                let number = self.number()?;
                Ok(Some(Json::Number(number)))
            }
            Some(_) | None => Err(JsonError::Expected {
                at,
                what: "a value",
            }),
        }
    }

    fn close_containers(&mut self, mut value: Json) -> Result<Option<Json>, JsonError> {
        while let Some(innermost) = self.open.pop() {
            self.skip_whitespace();
            match innermost {
                Open::Array(mut items) => {
                    items.push(value);
                    match self.peek() {
                        Some(b',') => {
                            self.at += 1;
                            self.open.push(Open::Array(items));
                            return Ok(None);
                        }
                        Some(b']') => {
                            self.at += 1;
                            value = Json::Array(items.into_boxed_slice());
                        }
                        Some(_) | None => {
                            return Err(JsonError::Expected {
                                at: self.at,
                                what: "',' or ']'",
                            });
                        }
                    }
                }
                Open::Object { members, key } => {
                    let members = members.with(key, value);
                    match self.peek() {
                        Some(b',') => {
                            self.at += 1;
                            let key = self.key(&members)?;
                            self.open.push(Open::Object { members, key });
                            return Ok(None);
                        }
                        Some(b'}') => {
                            self.at += 1;
                            value = Json::Object(members.object());
                        }
                        Some(_) | None => {
                            return Err(JsonError::Expected {
                                at: self.at,
                                what: "',' or '}'",
                            });
                        }
                    }
                }
            }
        }

        Ok(Some(value))
    }

    fn key(&mut self, members: &Members) -> Result<Box<str>, JsonError> {
        self.skip_whitespace();
        let at = self.at;
        if self.peek() != Some(b'"') {
            return Err(JsonError::Expected { at, what: "a key" });
        }

        let key = self.string()?;
        if members.holds(&key) {
            return Err(JsonError::RepeatedKey { at });
        }

        self.skip_whitespace();
        if self.peek() != Some(b':') {
            return Err(JsonError::Expected {
                at: self.at,
                what: "':'",
            });
        }
        self.at += 1;

        Ok(key)
    }

    // A string without an escape is its one plain run, taken whole.
    fn string(&mut self) -> Result<Box<str>, JsonError> {
        let opened = self.at;
        self.at += 1;

        let plain = self.plain_run();
        if self.peek() == Some(b'"') {
            self.at += 1;
            return Ok(Box::from(plain));
        }

        let mut decoded = String::from(plain);
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(decoded.into_boxed_str());
                }
                Some(b'\\') => {
                    let escaped = self.escape(opened)?;
                    decoded.push(escaped);
                }
                Some(_) => return Err(JsonError::UnescapedControl { at: self.at }),
                None => return Err(JsonError::UnterminatedString { at: opened }),
            }
            decoded.push_str(self.plain_run());
        }
    }

    // The characters from here up to a quote, a backslash or a control character, which read as written.
    fn plain_run(&mut self) -> &'a str {
        let run_start = self.at;
        let rest = self.text.as_bytes().get(run_start..).unwrap_or_default();
        let plain_length =
            rest.iter().take_while(|&&byte| byte != b'"' && byte != b'\\' && byte >= 0x20).count();
        self.at += plain_length;

        &self.text[run_start..self.at]
    }

    fn escape(&mut self, opened: usize) -> Result<char, JsonError> {
        let at = self.at;
        let Some(escape) = self.text.as_bytes().get(at + 1).copied() else {
            return Err(JsonError::UnterminatedString { at: opened });
        };
        self.at += 2;

        match escape {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\u{8}'),
            b'f' => Ok('\u{c}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => {
                let first = self.hex_unit(at)?;
                let mut units = vec![first];

                let high_surrogate = (0xD800..=0xDBFF).contains(&first);
                let rest = self.text.get(self.at..).unwrap_or_default();
                if high_surrogate && rest.starts_with("\\u") {
                    let second_at = self.at;
                    self.at += 2;
                    let second = self.hex_unit(second_at)?;
                    units.push(second);
                }

                char::decode_utf16(units)
                    .next()
                    .and_then(Result::ok)
                    .ok_or(JsonError::LoneSurrogate { at })
            }
            _ => Err(JsonError::UnknownEscape { at, escape }),
        }
    }

    fn hex_unit(&mut self, escape_at: usize) -> Result<u16, JsonError> {
        let unit = self
            .text
            .get(self.at..self.at + 4)
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|digits| u16::from_str_radix(digits, 16).ok())
            .ok_or(JsonError::ShortUnicodeEscape { at: escape_at })?;
        self.at += 4;

        Ok(unit)
    }

    fn number(&mut self) -> Result<Number, JsonError> {
        let at = self.at;
        let rest = self.text.as_bytes().get(at..).unwrap_or_default();
        let literal_length = rest
            .iter()
            .take_while(|byte| matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
            .count();
        let literal = &self.text[at..at + literal_length];

        let number = Number::parse(literal).map_err(|error| JsonError::Number { at, error })?;
        self.at += literal_length;

        Ok(number)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A walk takes the texts a whole reading takes and no other: each is walked as an object of lists, whose items are values.
    #[test]
    fn a_walk_reads_what_a_whole_reading_does_and_says_where_each_value_stands() {
        let walked = |text: &str| -> Result<Vec<String>, JsonError> {
            let mut walk = JsonWalk::new(text.as_bytes())?;
            let mut values = Vec::new();
            walk.open_object()?;
            while let Some(key) = walk.next_key()? {
                walk.open_array()?;
                while walk.next_item()? {
                    let (value, stands) = walk.value()?;
                    values.push(format!("{key} {} {}", value.kind(), &text[stands]));
                }
            }
            walk.end()?;
            Ok(values)
        };

        assert_eq!(
            walked(r#" {"small" : [ 1 , "two" ] , "none":[], "big":[{"a":[3]}]} "#).unwrap(),
            [
                "small a number 1",
                r#"small a string "two""#,
                r#"big an object {"a":[3]}"#
            ]
        );
        assert_eq!(walked("{}").unwrap(), [] as [&str; 0]);

        let faulty = [
            r#"{"a":[1 2]}"#,
            r#"{"a":[1,]}"#,
            r#"{"a":[,1]}"#,
            r#"{"a":[1]"#,
            r#"{"a":[1"#,
            r#"{"a":[1]"b":[]}"#,
            r#"{"a":[1],}"#,
            r#"{,"a":[1]}"#,
            r#"{"a":[],"a":[]}"#,
            r#"{"a" []}"#,
            r#"{"a":[]} {}"#,
        ];
        for text in faulty {
            assert!(Json::parse(text.as_bytes()).is_err(), "{text}");
            assert!(walked(text).is_err(), "{text}");
        }
    }
    use crate::errors::LiteralError;

    #[test]
    fn keys_order_by_utf16_code_units_not_by_utf8_bytes() {
        let private_use = "\u{e000}";
        let emoji = "\u{1f600}";

        let utf16 = Object::compare_keys(emoji, private_use);
        let utf8 = emoji.as_bytes().cmp(private_use.as_bytes());

        assert_eq!(utf16, Ordering::Less);
        assert_eq!(utf8, Ordering::Greater);
    }

    #[test]
    fn keys_compare_as_their_utf16_code_units_whatever_characters_they_hold() {
        let characters = [
            "a",
            "é",
            "\u{d7ff}",
            "\u{e000}",
            "\u{ffff}",
            "\u{10000}",
            "\u{1f600}",
            "\u{10ffff}",
        ];
        let pairs = characters
            .iter()
            .flat_map(|first| characters.iter().map(move |second| format!("{first}{second}")));
        let keys: Vec<String> = characters.iter().map(|key| key.to_string()).chain(pairs).collect();

        let disagreeing: Vec<(&str, &str)> = keys
            .iter()
            .flat_map(|a| keys.iter().map(move |b| (a.as_str(), b.as_str())))
            .filter(|(a, b)| Object::compare_keys(a, b) != a.encode_utf16().cmp(b.encode_utf16()))
            .collect();

        assert_eq!(disagreeing, []);
    }

    #[test]
    fn an_object_keeps_its_keys_in_utf16_order_and_finds_each() {
        let parsed = Json::parse(br#"{"\ue000":1,"b":2,"\ud83d\ude00":3,"a":4}"#).unwrap();
        let object = parsed.as_object().unwrap();

        let keys: Vec<&str> = object.members().iter().map(|(key, _)| &**key).collect();
        let found = ["a", "\u{e000}", "\u{1f600}", "c"]
            .map(|key| object.get(key).and_then(Json::as_number).map(Number::get));

        assert_eq!(keys, ["a", "b", "\u{1f600}", "\u{e000}"]);
        assert_eq!(found, [Some(4.0), Some(1.0), Some(3.0), None]);
    }

    #[test]
    fn a_repeated_key_is_refused_at_any_depth_and_in_any_spelling() {
        let refused = [
            r#"{"a":1,"a":2}"#,
            r#"{"b":1,"a":2,"b":3}"#,
            r#"[{"\u0061":1,"a":2}]"#,
        ]
        .map(|text| Json::parse(text.as_bytes()));

        assert_eq!(
            refused,
            [
                Err(JsonError::RepeatedKey { at: 7 }),
                Err(JsonError::RepeatedKey { at: 13 }),
                Err(JsonError::RepeatedKey { at: 13 }),
            ]
        );
    }

    // Four members under every four of four names: 24 of the 256 texts name each once, in each order there is.
    #[test]
    fn members_read_as_one_object_in_whatever_order_and_the_first_that_comes_again_is_refused() {
        let names = ["a", "ab", "\u{1f600}", "\u{e000}"];
        let in_order: Vec<(Box<str>, Json)> =
            names.iter().map(|name| ((*name).into(), Json::Null)).collect();

        let mut whole = 0;
        for order in 0..256 {
            let taken = [order / 64, order / 16 % 4, order / 4 % 4, order % 4].map(|at| names[at]);
            let members = taken.map(|name| format!(r#""{name}":null"#));
            let read = Json::parse(format!("{{{}}}", members.join(",")).as_bytes());

            let again = (1..4).find(|at| taken[..*at].contains(&taken[*at]));
            let Some(again) = again else {
                whole += 1;
                assert_eq!(read.unwrap().as_object().unwrap().members(), in_order);
                continue;
            };
            let at = 1 + members[..again].iter().map(|member| member.len() + 1).sum::<usize>();
            assert_eq!(read, Err(JsonError::RepeatedKey { at }));
        }
        assert_eq!(whole, 24);
    }

    #[test]
    fn a_broken_structure_names_what_was_expected_and_where() {
        let refused = ["[1,]", r#"{"a":1,}"#, "[1 2]", r#"{"a" 1}"#, "1 2"]
            .map(|text| Json::parse(text.as_bytes()));

        assert_eq!(
            refused,
            [
                Err(JsonError::Expected {
                    at: 3,
                    what: "a value"
                }),
                Err(JsonError::Expected {
                    at: 7,
                    what: "a key"
                }),
                Err(JsonError::Expected {
                    at: 3,
                    what: "',' or ']'"
                }),
                Err(JsonError::Expected { at: 5, what: "':'" }),
                Err(JsonError::TrailingText { at: 2 }),
            ]
        );
    }

    #[test]
    fn every_literal_and_escape_reads_as_its_value_and_a_cut_literal_is_no_value() {
        let read = Json::parse(br#"[true, false, null, "\" \\ \/ \b \f \n \r \t \u00e9"]"#);
        let cut = ["[tru]", "[fals]", "[nul]"].map(|text| Json::parse(text.as_bytes()));

        assert_eq!(
            read,
            Ok(Json::Array(
                [
                    Json::Bool(true),
                    Json::Bool(false),
                    Json::Null,
                    Json::String("\" \\ / \u{8} \u{c} \n \r \t \u{e9}".into()),
                ]
                .into()
            ))
        );
        assert_eq!(
            cut,
            [
                Err(JsonError::Expected {
                    at: 1,
                    what: "a value"
                }),
                Err(JsonError::Expected {
                    at: 1,
                    what: "a value"
                }),
                Err(JsonError::Expected {
                    at: 1,
                    what: "a value"
                }),
            ]
        );
    }

    #[test]
    fn a_nul_is_found_in_a_string_or_a_member_name_at_any_depth() {
        let texts = [
            r#"{"a": [1, {"b": "x\u0000"}]}"#,
            r#"[{"\u0000": 1}]"#,
            r#"{"a": [null, true, 1, "x"]}"#,
        ];

        let held = texts.map(|text| Json::parse(text.as_bytes()).unwrap().holds_nul());

        assert_eq!(held, [true, true, false]);
    }

    #[test]
    fn a_broken_string_names_the_byte_where_it_breaks() {
        let refused = [
            "\"a\tb\"",
            r#""\x""#,
            r#""\u12""#,
            r#""\ud800\u0041""#,
            r#""\ud800\u12""#,
            r#""abc"#,
        ]
        .map(|text| Json::parse(text.as_bytes()));
        let not_utf8 = Json::parse(b"[\"\xff\"]");

        assert_eq!(
            refused,
            [
                Err(JsonError::UnescapedControl { at: 2 }),
                Err(JsonError::UnknownEscape {
                    at: 1,
                    escape: b'x'
                }),
                Err(JsonError::ShortUnicodeEscape { at: 1 }),
                Err(JsonError::LoneSurrogate { at: 1 }),
                Err(JsonError::ShortUnicodeEscape { at: 7 }),
                Err(JsonError::UnterminatedString { at: 0 }),
            ]
        );
        assert_eq!(not_utf8, Err(JsonError::NotUtf8 { at: 2 }));
    }

    #[test]
    fn a_refused_number_names_where_its_literal_starts() {
        let refused =
            ["-Infinity", "01", "1e400", "[1e-400]"].map(|text| Json::parse(text.as_bytes()));

        assert_eq!(
            refused,
            [
                Err(JsonError::Number {
                    at: 0,
                    error: LiteralError::Malformed
                }),
                Err(JsonError::Number {
                    at: 0,
                    error: LiteralError::Malformed
                }),
                Err(JsonError::Number {
                    at: 0,
                    error: LiteralError::RoundsToInfinity
                }),
                Err(JsonError::Number {
                    at: 1,
                    error: LiteralError::RoundsToZero
                }),
            ]
        );
    }

    #[test]
    fn objects_nest_a_thousand_deep_and_no_deeper() {
        let deepest = format!("{}{{}}{}", r#"{"a":"#.repeat(999), "}".repeat(999));
        let deeper = format!("{}{{}}{}", r#"{"a":"#.repeat(1_000), "}".repeat(1_000));

        let mut nested = Json::Object(Object::default());
        for _ in 0..999 {
            let members = BTreeMap::from([("a".into(), nested)]);
            nested = Json::Object(Object::new(members));
        }

        let parsed = Json::parse(deepest.as_bytes());
        let refused = Json::parse(deeper.as_bytes());

        assert_eq!(parsed, Ok(nested));
        assert_eq!(refused, Err(JsonError::TooDeep { at: 5_000 }));
    }
}
