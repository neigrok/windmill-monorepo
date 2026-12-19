use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::digest::{RegistryFingerprint, RowHash};
use crate::id::AccountName;
use crate::jcs::Canonical;
use crate::json::Json;
use crate::limits::{ACCOUNT_ID_BYTES, JSON_MAX_DEPTH, REQUEST_ID_MAX_BYTES};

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

#[derive(Clone, Debug, PartialEq)]
pub enum JsonError {
    NotUtf8 { at: usize },
    Expected { at: usize, what: &'static str },
    TrailingText { at: usize },
    UnterminatedString { at: usize },
    UnescapedControl { at: usize },
    UnknownEscape { at: usize, escape: u8 },
    ShortUnicodeEscape { at: usize },
    LoneSurrogate { at: usize },
    Number { at: usize, error: LiteralError },
    TooDeep { at: usize },
    RepeatedKey { at: usize, key: Box<str> },
}

impl fmt::Display for JsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 { at } => write!(formatter, "the text is not UTF-8 from byte {at}"),
            Self::Expected { at, what } => write!(formatter, "expected {what} at byte {at}"),
            Self::TrailingText { at } => write!(formatter, "text follows the value at byte {at}"),
            Self::UnterminatedString { at } => {
                write!(formatter, "the string opened at byte {at} never closes")
            }
            Self::UnescapedControl { at } => {
                write!(formatter, "a control character is not escaped at byte {at}")
            }
            Self::UnknownEscape { at, escape } => {
                let escape = escape.escape_ascii();
                write!(formatter, "the escape \\{escape} at byte {at} is unknown")
            }
            Self::ShortUnicodeEscape { at } => {
                write!(
                    formatter,
                    "a \\u escape lacks its four hex digits at byte {at}"
                )
            }
            Self::LoneSurrogate { at } => write!(formatter, "a lone surrogate at byte {at}"),
            Self::Number { at, error } => write!(formatter, "{error} at byte {at}"),
            Self::TooDeep { at } => {
                write!(
                    formatter,
                    "a container at byte {at} nests deeper than {JSON_MAX_DEPTH}"
                )
            }
            Self::RepeatedKey { at, key } => {
                write!(
                    formatter,
                    "{} at byte {at} is a key its object already has",
                    FoundText::string(key)
                )
            }
        }
    }
}

impl Error for JsonError {}

#[derive(Clone, Debug, PartialEq)]
pub enum CanonicalError {
    NotJson(JsonError),
    NotCanonical { at: usize },
    NotHashed { found: RowHash, kept: RowHash },
}

impl fmt::Display for CanonicalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "not JSON: {error}"),
            Self::NotCanonical { at } => {
                write!(
                    formatter,
                    "not canonical: the value re-encodes differently from byte {at}"
                )
            }
            Self::NotHashed { found, kept } => {
                write!(
                    formatter,
                    "not the text its hash was kept for: it hashes to {found}, not {kept}"
                )
            }
        }
    }
}

impl Error for CanonicalError {}

// A value an error found, printed whole as JCS up to MAX_BYTES, and past that by its kind.
pub struct FoundText<'a> {
    value: Cow<'a, Json>,
}

impl<'a> FoundText<'a> {
    pub const MAX_BYTES: usize = 40;

    pub fn new(value: &'a Json) -> Self {
        Self {
            value: Cow::Borrowed(value),
        }
    }

    // A string that is no value of its own, such as a key.
    pub fn string(text: &str) -> Self {
        Self {
            value: Cow::Owned(Json::String(text.into())),
        }
    }
}

impl fmt::Display for FoundText<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = Canonical::new(&self.value);
        if text.as_str().len() > Self::MAX_BYTES {
            return write!(formatter, "{}", self.value.kind());
        }

        write!(formatter, "{}", text.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecimalError {
    NotPlainDecimal,
    BeyondU64,
}

impl fmt::Display for DecimalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPlainDecimal => write!(
                formatter,
                "not plain decimal: digits only, without sign or leading zero"
            ),
            Self::BeyondU64 => write!(formatter, "plain decimal beyond 2^64 - 1"),
        }
    }
}

impl Error for DecimalError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StampError {
    NotText(Box<str>),
    Colons(Box<str>),
    MsNotDecimal(Box<str>),
    MsBeyondSafe { ms: Box<str> },
    CounterNotDecimal(Box<str>),
    CounterBeyond { counter: Box<str> },
    Actor { text: Box<str>, max_bytes: usize },
    PhysicalTimeBeyondSafe { phys_now: u64 },
    ClockExhausted { ms: u64, counter: u32 },
}

impl fmt::Display for StampError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotText(found) => write!(formatter, "{found} is not a stamp string"),
            Self::Colons(text) => {
                write!(
                    formatter,
                    "the stamp {} lacks the two colons of ms:counter:actor",
                    FoundText::string(text)
                )
            }
            Self::MsNotDecimal(text) => {
                write!(
                    formatter,
                    "the stamp {} has an ms that is not plain decimal",
                    FoundText::string(text)
                )
            }
            Self::MsBeyondSafe { ms } => {
                write!(
                    formatter,
                    "a stamp's ms of {} is past 2^53 - 1",
                    FoundText::string(ms)
                )
            }
            Self::CounterNotDecimal(text) => write!(
                formatter,
                "the stamp {} has a counter that is not plain decimal",
                FoundText::string(text)
            ),
            Self::CounterBeyond { counter } => {
                write!(
                    formatter,
                    "a stamp's counter of {} is past 2^32 - 1",
                    FoundText::string(counter)
                )
            }
            Self::Actor { text, max_bytes } => write!(
                formatter,
                "{} holds no actor of 1 to {max_bytes} printable ASCII bytes",
                FoundText::string(text)
            ),
            Self::PhysicalTimeBeyondSafe { phys_now } => {
                write!(
                    formatter,
                    "the physical time {phys_now} ms is past 2^53 - 1"
                )
            }
            Self::ClockExhausted { ms, counter } => {
                write!(
                    formatter,
                    "the clock at {ms}:{counter} has no stamp left at or below 2^53 - 1 ms"
                )
            }
        }
    }
}

impl Error for StampError {}

// Why a name is no account's: PostgreSQL stores no U+0000, and a name is bounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountNameError {
    Nul,
    TooLong { bytes: usize },
}

impl fmt::Display for AccountNameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nul => {
                formatter.write_str("an account name holds U+0000, which PostgreSQL cannot store")
            }
            Self::TooLong { bytes } => write!(
                formatter,
                "an account name of {bytes} bytes is longer than {}",
                AccountName::MAX_BYTES
            ),
        }
    }
}

impl Error for AccountNameError {}

// Why rows are not found by a field: another registry's, their parent, no `ref`, or a kind whose `ref` holds no id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefFieldError {
    Foreign(Box<ForeignDeclaration>),
    Parent {
        type_name: Box<str>,
        field: Box<str>,
    },
    Undeclared {
        type_name: Box<str>,
        field: Box<str>,
    },
    Kind {
        type_name: Box<str>,
        field: Box<str>,
        kind: &'static str,
    },
}

impl fmt::Display for RefFieldError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Foreign(foreign) => write!(
                formatter,
                "the product asked for rows by their {}, a field of the registry {}, which is not the store's \
                 registry {}",
                foreign.name(),
                foreign.foreign_registry(),
                foreign.registry()
            ),
            Self::Parent { type_name, field } => write!(
                formatter,
                "the product asked for {type_name} rows by their {field}, their parent, which a read of children answers"
            ),
            Self::Undeclared { type_name, field } => write!(
                formatter,
                "the product asked for {type_name} rows by their {field}, which declares no `ref`"
            ),
            Self::Kind {
                type_name,
                field,
                kind,
            } => write!(
                formatter,
                "the product asked for {type_name} rows by their {field}, a {kind} field, whose `ref` holds no id: only an lww, fww or const one does"
            ),
        }
    }
}

impl Error for RefFieldError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdError {
    NotAnId(Box<str>),
    Account(Box<str>),
    Replica(Box<str>),
    Request(Box<str>),
    RequestTooLong { bytes: usize },
    ProductName(Box<str>),
    Tree(Box<str>),
    ScopeRef(Box<str>),
    ScopeKey(Box<str>),
    Anonymous(Box<str>),
    Device(Box<str>),
    DeriveBound,
    DeriveStem { label: Box<str>, room: usize },
    DeriveSuffix { suffix: Box<str>, max_chars: usize },
    SeedTooLong { seed: Box<str>, seed_max: usize },
    Ordinal { ordinal: u64, ordinal_max: u64 },
    NotSeeded(Box<str>),
    SeedRule { seed_max: usize, ordinal_max: u64 },
    MintNul(&'static str),
    MintAlphabet(usize),
    MintLength,
    SeedOffPattern { seed: Box<str>, pattern: Box<str> },
    SeededOffPattern { id: Box<str>, pattern: Box<str> },
}

impl fmt::Display for IdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnId(value) => {
                write!(
                    formatter,
                    "{value} is neither a string nor a nonempty array of ids"
                )
            }
            Self::Account(text) => write!(
                formatter,
                "{} is no account id: 1 to {} bytes with no control character, quote, backslash or slash",
                FoundText::string(text),
                ACCOUNT_ID_BYTES.get()
            ),
            Self::Replica(text) => {
                write!(
                    formatter,
                    "{} is no replica id: rp_ and 32 lowercase hex digits",
                    FoundText::string(text)
                )
            }
            Self::Request(text) => {
                write!(
                    formatter,
                    "{} is no requestId: a nonempty string without # or NUL",
                    FoundText::string(text)
                )
            }
            Self::RequestTooLong { bytes } => write!(
                formatter,
                "a requestId of {bytes} bytes is longer than the {} bytes one holds",
                REQUEST_ID_MAX_BYTES.get()
            ),
            Self::ProductName(text) => {
                write!(
                    formatter,
                    "{} is no product name: a lowercase letter, then lowercase letters and digits",
                    FoundText::string(text)
                )
            }
            Self::Tree(text) => {
                write!(
                    formatter,
                    "{} is no tree id: a nonempty id without a slash or NUL",
                    FoundText::string(text)
                )
            }
            Self::ScopeRef(text) => write!(
                formatter,
                "{} is no scope reference: self/<product>, tree/<T>, self/overlay/<T> or device/<product>",
                FoundText::string(text)
            ),
            Self::ScopeKey(text) => write!(
                formatter,
                "{text:?} is no scope key: acct:<A>/<product>, tree:<T> or acct:<A>/overlay/<T>"
            ),
            Self::Anonymous(scope) => {
                write!(
                    formatter,
                    "{scope} names an account, and no account is served"
                )
            }
            Self::Device(scope) => {
                write!(
                    formatter,
                    "{scope} is a device scope, which has no server key"
                )
            }
            Self::DeriveBound => formatter.write_str("a derived id's bound is positive"),
            Self::DeriveStem { label, room } => {
                write!(
                    formatter,
                    "the label {label:?} leaves no nonempty stem within {room} characters"
                )
            }
            Self::DeriveSuffix { suffix, max_chars } => {
                write!(
                    formatter,
                    "a derived id of at most {max_chars} characters has no room for its suffix {suffix}"
                )
            }
            Self::SeedTooLong { seed, seed_max } => {
                write!(
                    formatter,
                    "the seed {seed:?} is longer than {seed_max} characters"
                )
            }
            Self::Ordinal {
                ordinal,
                ordinal_max,
            } => write!(
                formatter,
                "the ordinal {ordinal} is outside 1..={ordinal_max}"
            ),
            Self::NotSeeded(type_name) => {
                write!(formatter, "the type {type_name} declares no seeded ids")
            }
            Self::SeedRule {
                seed_max,
                ordinal_max,
            } => write!(
                formatter,
                "a seed rule bounds seeds at 1 char or more and ordinals at 1 to 2^53 - 1, not {seed_max} and {ordinal_max}"
            ),
            Self::MintNul(part) => write!(formatter, "the mint's {part} holds a NUL"),
            Self::MintAlphabet(alphabet_length) => write!(
                formatter,
                "a mint alphabet of {alphabet_length} Unicode scalar(s) is fewer than 2"
            ),
            Self::MintLength => write!(formatter, "a mint draws at least one character"),
            Self::SeedOffPattern { seed, pattern } => {
                write!(formatter, "the seed {seed:?} is no id matching {pattern}")
            }
            Self::SeededOffPattern { id, pattern } => {
                write!(formatter, "the seeded id {id:?} does not match {pattern}")
            }
        }
    }
}

impl Error for IdError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternError {
    pattern: Box<str>,
    fault: PatternFault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternFault {
    NotPrintable,
    Anchors,
    Escape(usize),
    NegatedClass(usize),
    ClassEscape(usize),
    ClassOperator(char, usize),
    UnclosedClass(usize),
    EmptyClass(usize),
    DoubledDash(usize),
    ReversedRange { at: usize, low: char, high: char },
    ChainedRange(usize),
    Group(usize),
    TooDeep { at: usize, max_depth: usize },
    Unopened(usize),
    Unclosed(usize),
    Alternation(usize),
    NothingToRepeat(usize),
    MalformedCount(usize),
    CountBeyond { at: usize, max_repeat: usize },
    ReversedCount { at: usize, min: usize, max: usize },
    Literal(char, usize),
    TooLarge { steps: usize, max_steps: usize },
}

impl PatternError {
    pub fn new(pattern: &str, fault: PatternFault) -> Self {
        Self {
            pattern: pattern.into(),
            fault,
        }
    }

    pub fn fault(&self) -> PatternFault {
        self.fault
    }
}

impl fmt::Display for PatternError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pattern = &self.pattern;
        match self.fault {
            PatternFault::NotPrintable => {
                write!(
                    formatter,
                    "the pattern {pattern:?} holds a character outside printable ASCII"
                )
            }
            PatternFault::Anchors => write!(
                formatter,
                "the pattern {pattern:?} is not anchored by ^ and $"
            ),
            PatternFault::Escape(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} escapes no syntax character at {at}"
                )
            }
            PatternFault::NegatedClass(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} opens at {at} a class that starts with ^ or :"
                )
            }
            PatternFault::ClassEscape(at) => write!(
                formatter,
                "the pattern {pattern:?} escapes at {at} inside a class neither a syntax character nor a dash"
            ),
            PatternFault::ClassOperator(operator, at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} uses {operator:?} at {at} inside a class"
                )
            }
            PatternFault::UnclosedClass(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} never closes the class it opens at {at}"
                )
            }
            PatternFault::EmptyClass(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} opens an empty class at {at}"
                )
            }
            PatternFault::DoubledDash(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} doubles a dash in the class at {at}"
                )
            }
            PatternFault::ReversedRange { at, low, high } => write!(
                formatter,
                "the pattern {pattern:?} ranges from {low:?} down to {high:?} in the class at {at}"
            ),
            PatternFault::ChainedRange(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} chains two ranges in the class at {at}"
                )
            }
            PatternFault::Group(at) => write!(
                formatter,
                "the pattern {pattern:?} opens at {at} a group other than (...) or (?:...)"
            ),
            PatternFault::TooDeep { at, max_depth } => write!(
                formatter,
                "the pattern {pattern:?} nests its group at {at} deeper than {max_depth}"
            ),
            PatternFault::Unopened(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} closes at {at} a group never opened"
                )
            }
            PatternFault::Unclosed(groups) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} leaves {groups} group(s) open"
                )
            }
            PatternFault::Alternation(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} alternates at {at} outside a group"
                )
            }
            PatternFault::NothingToRepeat(at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} has at {at} a quantifier with nothing to repeat"
                )
            }
            PatternFault::MalformedCount(at) => write!(
                formatter,
                "the pattern {pattern:?} opens at {at} a count other than {{n}}, {{n,}} or {{n,m}}"
            ),
            PatternFault::CountBeyond { at, max_repeat } => write!(
                formatter,
                "the pattern {pattern:?} counts at {at} beyond {max_repeat}"
            ),
            PatternFault::ReversedCount { at, min, max } => write!(
                formatter,
                "the pattern {pattern:?} counts at {at} from {min} down to {max}"
            ),
            PatternFault::Literal(character, at) => {
                write!(
                    formatter,
                    "the pattern {pattern:?} uses {character:?} unescaped at {at}"
                )
            }
            PatternFault::TooLarge { steps, max_steps } => write!(
                formatter,
                "the pattern {pattern:?} compiles to {steps} steps, beyond {max_steps}"
            ),
        }
    }
}

impl Error for PatternError {}

// A registry refused at load: the declaration it names and the rule that declaration breaks.
#[derive(Clone, Debug, PartialEq)]
pub struct RegistryError {
    place: Box<str>,
    violation: Box<Violation>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Violation {
    Expected {
        expected: &'static str,
        found: Json,
    },
    MissingMember(Box<str>),
    UnknownMember(Box<str>),
    NotAName {
        name: Box<str>,
        grammar: &'static str,
    },
    NotOneOf(Box<str>, &'static str),
    NotACount {
        value: Json,
        least: u64,
        most: u64,
    },
    NotAPathStep(Json),
    TooFew {
        length: usize,
        least: usize,
    },
    TooMany {
        what: &'static str,
        length: usize,
        most: usize,
    },
    Repeated(Box<str>),
    DeclaredTwice(Box<str>),
    UnknownProduct(Box<str>),
    UnknownType(Box<str>),
    UnknownCommand(Box<str>),
    UnknownField(Box<str>),
    MinAboveVersion {
        min_version: u64,
        version: u64,
    },
    Pattern(PatternError),
    Id(IdError),
    Scope(Box<str>),
    DomainType(Box<str>),
    DeclaredAndRetired(Box<str>),
    BoundWithoutUnit(u64),
    Quantum(f64),
    IdDefinitions(Box<[&'static str]>),
    IdDomainShape {
        shape: Box<str>,
        unit: Box<str>,
        min: Json,
    },
    IdDomainIdentity(&'static str),
    IdDomainGlobal,
    KeyRefAndTuple,
    KeyCycle(Box<[Box<str>]>),
    MemberOnlyFor {
        member: &'static str,
        identity: &'static str,
    },
    SingletonWithLife,
    BornWithoutLife,
    RevivableUnborn,
    RevivableSpendsRows,
    GoverningOutsideProduct,
    GoverningNotMinted(&'static str),
    GoverningRevivable,
    GoverningScopedIds,
    TwoGoverningTypes(Box<str>, Box<str>),
    TypeWithoutReplicaOrigin,
    HeadlineNotPrimary,
    HeadlineOutsideProduct,
    TwoHeadlines(Box<str>, Box<str>),
    VisibleWhenWithLife,
    WholePutUnkeyed(&'static str),
    WholePutWithoutLife,
    WholePutText(Box<str>),
    WholePutMergedField(Box<str>),
    MintBeyondDomain {
        id_chars: u64,
        max_chars: u64,
    },
    MintOffPattern {
        drawn: char,
        pattern: Box<str>,
    },
    FallbackBeyondDomain {
        fallback_chars: u64,
        max_chars: u64,
    },
    OrderFieldUnborn,
    TwoParentFields(Box<str>, Box<str>),
    ParentWithoutRef,
    ClientSerial,
    TextWithoutMax,
    RankNotInteger(Box<str>),
    DefaultOffLattice(&'static str),
    DefaultOffDomain(ValueError),
    OpensClientWritten,
    OpensOutsideTreeSingleton,
    OpensOutsideDomain(Box<str>),
    TwoOpeningFields(Box<str>, Box<str>),
    RefAndRefPaths,
    RefPathsKind(&'static str),
    RefPathsIntoScalar(Box<str>),
    UndeclaredArgument(Box<str>),
    PathOutsideDomain(Box<str>),
    LeafDomain,
    TupleLeaf(Box<str>),
    OriginNamesNoTree(Box<str>),
    FixedScope(Box<str>),
    FixedScopeElsewhere(Box<str>, Box<str>),
    TreeFromProductType(Box<str>),
    TreeFromSource(Box<str>, Box<str>),
    OverlappingLeaves(Box<str>, Box<str>),
    CreationUnborn(Box<str>),
    CreationUnpredicted(Box<str>),
    EngineWithoutScopedEffects,
    EngineWithArguments(usize),
    RestorePredictsNothing,
    RestoreRefPaths,
    RestoreElsewhere(Box<str>),
    RestoreGoverning(Box<str>),
    PredictsWholePut(Box<str>),
    InverseWithoutScopedEffects,
    InverseEngine,
    InverseArguments(Box<[Box<str>]>),
    InverseInputKind(&'static str),
    InverseInputOptional,
    ServerInternalFromReplica,
    BeforePullNotInternal,
    EngineCode(Box<str>),
    CodeTwice {
        code: Box<str>,
        first: Box<str>,
        second: Box<str>,
    },
}

impl RegistryError {
    pub fn new(place: &str, violation: Violation) -> Self {
        Self {
            place: place.into(),
            violation: Box::new(violation),
        }
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.place, self.violation)
    }
}

impl Error for RegistryError {}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expected { expected, found } => {
                write!(
                    formatter,
                    "expected {expected}, found {}",
                    FoundText::new(found)
                )
            }
            Self::MissingMember(member) => write!(formatter, "{member} is required"),
            Self::UnknownMember(member) => write!(
                formatter,
                "{member} is no member the registry declares here"
            ),
            Self::NotAName { name, grammar } => {
                write!(formatter, "{name:?} does not match {grammar}")
            }
            Self::NotOneOf(value, allowed) => write!(formatter, "{value:?} is not {allowed}"),
            Self::NotACount { value, least, most } => write!(
                formatter,
                "{} is not an integer from {least} to {most}",
                FoundText::new(value)
            ),
            Self::NotAPathStep(step) => {
                write!(formatter, "{} is not a property name", FoundText::new(step))
            }
            Self::TooFew { length, least } => {
                write!(formatter, "{length} item(s), fewer than {least}")
            }
            Self::TooMany { what, length, most } => {
                write!(
                    formatter,
                    "{length} {what}, more than the {most} an id can number"
                )
            }
            Self::Repeated(value) => write!(formatter, "{value:?} is listed twice"),
            Self::DeclaredTwice(name) => write!(
                formatter,
                "{name} is declared twice, which makes it ambiguous"
            ),
            Self::UnknownProduct(name) => write!(formatter, "the product {name} is not declared"),
            Self::UnknownType(name) => write!(formatter, "the type {name} is not declared"),
            Self::UnknownCommand(name) => write!(formatter, "the command {name} is not declared"),
            Self::UnknownField(name) => write!(formatter, "the field {name} is not declared"),
            Self::MinAboveVersion {
                min_version,
                version,
            } => {
                write!(
                    formatter,
                    "minVersion {min_version} is above version {version}"
                )
            }
            Self::Pattern(error) => write!(formatter, "{error}"),
            Self::Id(error) => write!(formatter, "{error}"),
            Self::Scope(scope) => write!(
                formatter,
                "{scope:?} is not product:<product>, tree or overlay"
            ),
            Self::DomainType(kind) => write!(formatter, "{kind:?} is no domain type"),
            Self::DeclaredAndRetired(name) => {
                write!(formatter, "{name} is both declared and retired")
            }
            Self::BoundWithoutUnit(bound) => write!(formatter, "the bound {bound} states no unit"),
            Self::Quantum(step) => write!(
                formatter,
                "the quantum {step} is neither a positive integer nor 1/k"
            ),
            Self::IdDefinitions(declared) => write!(
                formatter,
                "exactly one of idPattern, idDomain and key defines ids, not [{}]",
                declared.join(", ")
            ),
            Self::IdDomainShape { shape, unit, min } => write!(
                formatter,
                "idDomain is a string of 1 to max chars, not a {shape} counted in {unit} from {}",
                FoundText::new(min)
            ),
            Self::IdDomainIdentity(identity) => {
                write!(
                    formatter,
                    "idDomain is for derived and keyed ids, not {identity}"
                )
            }
            Self::IdDomainGlobal => write!(
                formatter,
                "idDomain is for scope-local ids, never global ones"
            ),
            Self::KeyRefAndTuple => write!(formatter, "a key is a ref or a tuple, never both"),
            Self::KeyCycle(cycle) => {
                write!(formatter, "the keys lead around {}", cycle.join(" -> "))
            }
            Self::MemberOnlyFor { member, identity } => {
                write!(formatter, "{member} is only for {identity} types")
            }
            Self::SingletonWithLife => write!(formatter, "a singleton has no life"),
            Self::BornWithoutLife => write!(formatter, "a minted or derived type has life"),
            Self::RevivableUnborn => {
                write!(formatter, "only a minted or derived type is revivable")
            }
            Self::RevivableSpendsRows => write!(formatter, "a revivable type keeps its dead rows"),
            Self::GoverningOutsideProduct => {
                write!(formatter, "a governing type lives in a product scope")
            }
            Self::GoverningNotMinted(identity) => {
                write!(formatter, "a governing type is minted, not {identity}")
            }
            Self::GoverningRevivable => write!(formatter, "a governing type is not revivable"),
            Self::GoverningScopedIds => {
                write!(
                    formatter,
                    "a governing type mints ids in the global space, not per scope"
                )
            }
            Self::TwoGoverningTypes(first, second) => write!(
                formatter,
                "{first} and {second} both govern trees, so which one a tree belongs to is ambiguous"
            ),
            Self::TypeWithoutReplicaOrigin => {
                write!(formatter, "a type's origins always include replica")
            }
            Self::HeadlineNotPrimary => write!(formatter, "a headline type is a primary type"),
            Self::HeadlineOutsideProduct => {
                write!(formatter, "a headline type lives in a product scope")
            }
            Self::TwoHeadlines(first, second) => write!(
                formatter,
                "{first} and {second} are both headline types of one product, so its tally is ambiguous"
            ),
            Self::VisibleWhenWithLife => write!(formatter, "visibleWhen is for types without life"),
            Self::WholePutUnkeyed(identity) => {
                write!(
                    formatter,
                    "wholePut is for keyed types, not {identity} ones"
                )
            }
            Self::WholePutWithoutLife => write!(formatter, "wholePut is for types with life"),
            Self::WholePutText(field) => write!(
                formatter,
                "a wholePut type holds no text field, but {field} is one"
            ),
            Self::WholePutMergedField(field) => {
                write!(
                    formatter,
                    "a wholePut type's client fields are lww, but {field} is not"
                )
            }
            Self::MintBeyondDomain {
                id_chars,
                max_chars,
            } => {
                write!(
                    formatter,
                    "a minted id of {id_chars} chars exceeds the id domain's {max_chars}"
                )
            }
            Self::MintOffPattern { drawn, pattern } => {
                write!(
                    formatter,
                    "an id drawn from {drawn:?} does not match {pattern}"
                )
            }
            Self::FallbackBeyondDomain {
                fallback_chars,
                max_chars,
            } => write!(
                formatter,
                "the fallback of {fallback_chars} chars exceeds the id domain's {max_chars}"
            ),
            Self::OrderFieldUnborn => write!(
                formatter,
                "an order field belongs to a minted or derived type"
            ),
            Self::TwoParentFields(first, second) => write!(
                formatter,
                "{first} and {second} are both parent fields, so the record's parent is ambiguous"
            ),
            Self::ParentWithoutRef => write!(formatter, "a parent field is a ref"),
            Self::ClientSerial => write!(formatter, "a serial field is server-written"),
            Self::TextWithoutMax => write!(formatter, "a text field states its unit and max"),
            Self::RankNotInteger(value) => {
                write!(formatter, "the rank of {value:?} is not a safe integer")
            }
            Self::DefaultOffLattice(kind) => write!(
                formatter,
                "a default is for a lattice field, not a {kind} one"
            ),
            Self::DefaultOffDomain(error) => {
                write!(formatter, "the default is off the field's domain: {error}")
            }
            Self::OpensClientWritten => write!(formatter, "opens is for a server-written field"),
            Self::OpensOutsideTreeSingleton => {
                write!(formatter, "opens is for a field of a tree singleton")
            }
            Self::OpensOutsideDomain(value) => write!(
                formatter,
                "opens holds {value:?}, outside the field's domain"
            ),
            Self::TwoOpeningFields(first, second) => write!(
                formatter,
                "{first} and {second} both open trees, so which values open a tree is ambiguous"
            ),
            Self::RefAndRefPaths => write!(
                formatter,
                "a field holds one scalar ref or refPaths, not both"
            ),
            Self::RefPathsKind(kind) => write!(
                formatter,
                "refPaths are for an lww, fww or const field, not {kind}"
            ),
            Self::RefPathsIntoScalar(argument) => {
                write!(
                    formatter,
                    "refPaths reach into a json argument, not the argument {argument}"
                )
            }
            Self::UndeclaredArgument(argument) => write!(
                formatter,
                "refPaths name the undeclared argument {argument}"
            ),
            Self::PathOutsideDomain(path) => write!(
                formatter,
                "the path {path} runs outside the declared objects"
            ),
            Self::LeafDomain => write!(formatter, "a typed leaf's domain holds a string"),
            Self::TupleLeaf(target) => write!(
                formatter,
                "a typed leaf holds a string id, never {target}'s tuple"
            ),
            Self::OriginNamesNoTree(target) => {
                write!(
                    formatter,
                    "{target} lives in no scope the holder's origin names"
                )
            }
            Self::FixedScope(value) => {
                write!(formatter, "{value:?} is not self/<a declared product>")
            }
            Self::FixedScopeElsewhere(target, value) => {
                write!(formatter, "{target} does not live in {value}")
            }
            Self::TreeFromProductType(target) => {
                write!(
                    formatter,
                    "treeFrom names a tree or overlay scope, where {target} does not live"
                )
            }
            Self::TreeFromSource(leaf, source) => write!(
                formatter,
                "the treeFrom of {leaf} names {source}, which is no ordinary leaf of the governing type here"
            ),
            Self::OverlappingLeaves(leaf, other) => {
                write!(
                    formatter,
                    "the leaf {leaf} repeats or sits inside the leaf {other}"
                )
            }
            Self::CreationUnborn(target) => write!(
                formatter,
                "a creation names a minted or derived type, not {target}"
            ),
            Self::CreationUnpredicted(target) => {
                write!(
                    formatter,
                    "a creation names a type the command predicts, not {target}"
                )
            }
            Self::EngineWithoutScopedEffects => {
                write!(formatter, "an engine command has scopedEffects")
            }
            Self::EngineWithArguments(arguments_length) => write!(
                formatter,
                "an engine command takes no arguments, but this one declares {arguments_length}"
            ),
            Self::RestorePredictsNothing => {
                write!(formatter, "a restore predicts the types it restores")
            }
            Self::RestoreRefPaths => write!(
                formatter,
                "a restore's arguments are fixed, without refPaths"
            ),
            Self::RestoreElsewhere(target) => write!(
                formatter,
                "a restore restores types of its own scope, and {target} lives in another"
            ),
            Self::RestoreGoverning(target) => write!(
                formatter,
                "a restore restores types that govern no tree, and {target} governs trees"
            ),
            Self::PredictsWholePut(target) => {
                write!(formatter, "no command writes the wholePut type {target}")
            }
            Self::InverseWithoutScopedEffects => {
                write!(formatter, "an inverse command has scopedEffects")
            }
            Self::InverseEngine => write!(formatter, "an inverse command is no engine command"),
            Self::InverseArguments(arguments) => write!(
                formatter,
                "an inverse command declares only its input argument, not [{}]",
                arguments.join(", ")
            ),
            Self::InverseInputKind(kind) => {
                write!(formatter, "an inverse command's input is json, not {kind}")
            }
            Self::InverseInputOptional => {
                write!(
                    formatter,
                    "an inverse command's input is required, not optional"
                )
            }
            Self::ServerInternalFromReplica => write!(
                formatter,
                "a server-internal command has server origin only"
            ),
            Self::BeforePullNotInternal => {
                write!(formatter, "a beforePull command is server-internal")
            }
            Self::EngineCode(code) => write!(formatter, "{code} is an engine code"),
            Self::CodeTwice {
                code,
                first,
                second,
            } => {
                write!(
                    formatter,
                    "{first} and {second} both declare the code {code}, so its product is ambiguous"
                )
            }
        }
    }
}

// A value refused against a declaration: the property path into the value, and the fault there.
#[derive(Clone, Debug, PartialEq)]
pub struct ValueError {
    path: Vec<Box<str>>,
    fault: ValueFault,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueFault {
    Null,
    NotAString(&'static str),
    NotANumber(&'static str),
    NotABoolean(&'static str),
    NotAnArray(&'static str),
    NotAnObject(&'static str),
    NotOneOf(Json),
    OffPattern(Box<str>),
    Shorter {
        length: u64,
        min: u64,
        unit: &'static str,
    },
    Longer {
        length: u64,
        max: u64,
        unit: &'static str,
    },
    NotASafeInteger(f64),
    Below {
        value: f64,
        min: f64,
    },
    Above {
        value: f64,
        max: f64,
    },
    OffQuantum {
        value: f64,
        step: f64,
    },
    NotAnOrderKey(Json),
    NotAStamp(Json),
    TooManyItems {
        items_length: u64,
        max_items: u64,
    },
    MissingProperty(Box<str>),
    UnknownProperty(Box<str>),
    NotTheSingleton(Box<str>),
    TupleParts(usize),
    NulInId,
    IdLength {
        length: u64,
        max_chars: u64,
    },
    NotAStringId(&'static str),
    NotRanked(Json),
    NotEpochMs(Json),
    NotASerial(Json),
    UnknownArgument(Box<str>),
    MissingArgument(Box<str>),
    UnderNonObject,
    NamesNoTree(Box<str>),
    ForeignType(Box<ForeignDeclaration>),
    ForeignField(Box<ForeignDeclaration>),
}

impl ValueError {
    pub fn new(fault: ValueFault) -> Self {
        Self {
            path: Vec::new(),
            fault,
        }
    }

    pub fn within(mut self, step: &str) -> Self {
        self.path.insert(0, step.into());
        self
    }

    pub fn within_path(mut self, steps: &[&str]) -> Self {
        let mut path: Vec<Box<str>> = steps.iter().map(|step| Box::from(*step)).collect();
        path.append(&mut self.path);
        self.path = path;
        self
    }

    pub fn fault(&self) -> &ValueFault {
        &self.fault
    }
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.path.is_empty() {
            write!(formatter, "{}: ", self.path.join("."))?;
        }

        match &self.fault {
            ValueFault::Null => write!(formatter, "null is outside the domain"),
            ValueFault::NotAString(found) => write!(formatter, "{found}, not a string"),
            ValueFault::NotANumber(found) => write!(formatter, "{found}, not a number"),
            ValueFault::NotABoolean(found) => write!(formatter, "{found}, not a boolean"),
            ValueFault::NotAnArray(found) => write!(formatter, "{found}, not an array"),
            ValueFault::NotAnObject(found) => write!(formatter, "{found}, not an object"),
            ValueFault::NotOneOf(value) => write!(
                formatter,
                "{} is not one of the domain's values",
                FoundText::new(value)
            ),
            ValueFault::OffPattern(pattern) => write!(formatter, "does not match {pattern}"),
            ValueFault::Shorter { length, min, unit } => {
                write!(formatter, "{length} {unit} is shorter than {min}")
            }
            ValueFault::Longer { length, max, unit } => {
                write!(formatter, "{length} {unit} is longer than {max}")
            }
            ValueFault::NotASafeInteger(value) => {
                write!(formatter, "{value} is not a safe integer")
            }
            ValueFault::Below { value, min } => write!(formatter, "{value} is below {min}"),
            ValueFault::Above { value, max } => write!(formatter, "{value} is above {max}"),
            ValueFault::OffQuantum { value, step } => {
                write!(formatter, "{value} is off the quantum {step}")
            }
            ValueFault::NotAnOrderKey(key) => {
                write!(formatter, "{} is not an order key", FoundText::new(key))
            }
            ValueFault::NotAStamp(stamp) => {
                write!(formatter, "{} is not a stamp", FoundText::new(stamp))
            }
            ValueFault::TooManyItems {
                items_length,
                max_items,
            } => {
                write!(formatter, "{items_length} items, more than {max_items}")
            }
            ValueFault::MissingProperty(name) => write!(formatter, "missing property {name}"),
            ValueFault::UnknownProperty(name) => {
                write!(formatter, "unknown property {}", FoundText::string(name))
            }
            ValueFault::NotTheSingleton(id) => write!(formatter, "not the singleton id {id}"),
            ValueFault::TupleParts(parts) => write!(formatter, "not a {parts}-part key"),
            ValueFault::NulInId => write!(formatter, "an id holds no NUL"),
            ValueFault::IdLength { length, max_chars } => {
                write!(
                    formatter,
                    "an id of {length} chars is outside 1 to {max_chars}"
                )
            }
            ValueFault::NotAStringId(found) => write!(formatter, "{found}, not a string id"),
            ValueFault::NotRanked(value) => {
                write!(formatter, "{} is not a ranked value", FoundText::new(value))
            }
            ValueFault::NotEpochMs(value) => write!(
                formatter,
                "{} is not an epoch ms from 0 to 2^53 - 1",
                FoundText::new(value)
            ),
            ValueFault::NotASerial(value) => write!(
                formatter,
                "{} is not a serial from 1 to 2^53 - 1",
                FoundText::new(value)
            ),
            ValueFault::UnknownArgument(name) => {
                write!(
                    formatter,
                    "the argument {} is not declared",
                    FoundText::string(name)
                )
            }
            ValueFault::MissingArgument(name) => {
                write!(formatter, "the required argument {name} is missing")
            }
            ValueFault::UnderNonObject => {
                write!(formatter, "lies under a value that is not an object")
            }
            ValueFault::NamesNoTree(source) => {
                write!(formatter, "names no tree: {source} is absent")
            }
            ValueFault::ForeignType(foreign) => write!(
                formatter,
                "the type {} is declared by the registry {}, not by {}",
                foreign.name(),
                foreign.foreign_registry(),
                foreign.registry()
            ),
            ValueFault::ForeignField(foreign) => write!(
                formatter,
                "the field {} is declared by the registry {}, not by {}",
                foreign.name(),
                foreign.foreign_registry(),
                foreign.registry()
            ),
        }
    }
}

impl Error for ValueError {}

#[derive(Clone, Debug, PartialEq)]
pub enum CompositionError {
    Unreadable {
        path: PathBuf,
        kind: io::ErrorKind,
    },
    NotJson {
        path: PathBuf,
        error: JsonError,
    },
    TooLarge {
        path: PathBuf,
        limit: u64,
    },
    ManifestNotObject(&'static str),
    ManifestMembers(Box<[Box<str>]>),
    CompositionName(Json),
    RegistryList(Json),
    RegistryFileName(Json),
    RepeatedRegistry(Box<str>),
    MissingRegistry(Box<str>),
    Member {
        file: Box<str>,
        error: RegistryError,
    },
    VersionsDisagree {
        file: Box<str>,
        version: u64,
        min_version: u64,
        shared_version: u64,
        shared_min_version: u64,
    },
    RepeatedProduct(Box<str>),
    RepeatedType(Box<str>),
    RepeatedCommand(Box<str>),
    Joined(RegistryError),
}

impl fmt::Display for CompositionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, kind } => {
                write!(formatter, "{} cannot be read: {kind}", path.display())
            }
            Self::NotJson { path, error } => {
                write!(formatter, "{} is not JSON: {error}", path.display())
            }
            Self::TooLarge { path, limit } => {
                write!(formatter, "{} is larger than {limit} bytes", path.display())
            }
            Self::ManifestNotObject(found) => {
                write!(
                    formatter,
                    "a composition manifest is an object, not {found}"
                )
            }
            Self::ManifestMembers(members) => write!(
                formatter,
                "a composition manifest holds composition and registries, not [{}]",
                members.join(", ")
            ),
            Self::CompositionName(name) => write!(
                formatter,
                "{} is not a composition name matching ^[a-z][a-z0-9-]*$",
                FoundText::new(name)
            ),
            Self::RegistryList(registries) => write!(
                formatter,
                "the registries {} are not a nonempty list",
                FoundText::new(registries)
            ),
            Self::RegistryFileName(file) => write!(
                formatter,
                "{} is not a file name matching ^[a-z][a-z0-9-]*\\.registry\\.json$",
                FoundText::new(file)
            ),
            Self::RepeatedRegistry(file) => write!(formatter, "the composition lists {file} twice"),
            Self::MissingRegistry(file) => write!(
                formatter,
                "the composition lists {file}, which is not there"
            ),
            Self::Member { file, error } => {
                write!(formatter, "{file} does not load on its own: {error}")
            }
            Self::VersionsDisagree {
                file,
                version,
                min_version,
                shared_version,
                shared_min_version,
            } => write!(
                formatter,
                "{file} declares versions {min_version} to {version}, where the registries before it declare {shared_min_version} to {shared_version}"
            ),
            Self::RepeatedProduct(product) => {
                write!(formatter, "two registries declare the product {product}")
            }
            Self::RepeatedType(name) => write!(formatter, "two registries declare the type {name}"),
            Self::RepeatedCommand(name) => {
                write!(formatter, "two registries declare the command {name}")
            }
            Self::Joined(error) => write!(formatter, "the joined registry does not load: {error}"),
        }
    }
}

impl Error for CompositionError {}

// A record, row or delta refused at decode: where it sits ("f.title", "x.notes.rev", "t") and why.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordError {
    place: Box<str>,
    fault: RecordFault,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecordFault {
    NotAnObject(&'static str),
    UnknownMember(Box<str>),
    MissingMember(&'static str),
    EmptyPart(&'static str),
    NotATypeName(Json),
    UndeclaredType(Box<str>),
    Id(IdError),
    NotASeq(Json),
    NotEpochMs(Json),
    NotASerial(Json),
    NotAString(Json),
    NotABool(Json),
    LifeOnLifelessType(Box<str>),
    BornOnUnbornType(Box<str>),
    NotALife(Json),
    NotALifeState(Json),
    Stamp(StampError),
    WrongPart {
        kind: &'static str,
        part: &'static str,
    },
    UndeclaredField {
        type_name: Box<str>,
        field: Box<str>,
    },
    OtherTypeField {
        type_name: Box<str>,
        field: Box<str>,
    },
    ForeignField(Box<ForeignField>),
    NotARegister(Json),
    NotRanked(Json),
    BothBases,
}

impl RecordError {
    pub fn new(place: &str, fault: RecordFault) -> Self {
        Self {
            place: place.into(),
            fault,
        }
    }

    // The same refusal, placed inside `outer`: "rev" within "x.notes" sits at "x.notes.rev".
    pub fn within(self, outer: &str) -> Self {
        if self.place.is_empty() {
            return Self::new(outer, self.fault);
        }

        let place = format!("{outer}.{}", self.place);
        Self::new(&place, self.fault)
    }

    // Where in the record it was refused, which names a field without its value.
    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn fault(&self) -> &RecordFault {
        &self.fault
    }
}

impl fmt::Display for RecordError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.place.is_empty() {
            write!(formatter, "{}: ", self.place)?;
        }

        match &self.fault {
            RecordFault::NotAnObject(found) => write!(formatter, "{found}, not an object"),
            RecordFault::UnknownMember(name) => {
                write!(
                    formatter,
                    "{} is no member it may hold",
                    FoundText::string(name)
                )
            }
            RecordFault::MissingMember(name) => write!(formatter, "missing member {name}"),
            RecordFault::EmptyPart(part) => write!(
                formatter,
                "the part {part} holds no field, where a record leaves an empty part out"
            ),
            RecordFault::NotATypeName(found) => {
                write!(formatter, "{} is not a type name", FoundText::new(found))
            }
            RecordFault::UndeclaredType(name) => {
                write!(
                    formatter,
                    "{} is no type the registry declares",
                    FoundText::string(name)
                )
            }
            RecordFault::Id(error) => write!(formatter, "{error}"),
            RecordFault::NotASeq(found) => write!(
                formatter,
                "{} is not a seq from 0 to 2^53 - 1",
                FoundText::new(found)
            ),
            RecordFault::NotEpochMs(found) => write!(
                formatter,
                "{} is not an epoch ms from 0 to 2^53 - 1",
                FoundText::new(found)
            ),
            RecordFault::NotASerial(found) => write!(
                formatter,
                "{} is not a serial from 1 to 2^53 - 1",
                FoundText::new(found)
            ),
            RecordFault::NotAString(found) => {
                write!(formatter, "{} is not a string", FoundText::new(found))
            }
            RecordFault::NotABool(found) => {
                write!(
                    formatter,
                    "{} is neither true nor false",
                    FoundText::new(found)
                )
            }
            RecordFault::LifeOnLifelessType(name) => {
                write!(formatter, "the type {name} declares no life")
            }
            RecordFault::BornOnUnbornType(name) => {
                write!(formatter, "the type {name} has no born identity")
            }
            RecordFault::NotALife(found) => write!(
                formatter,
                "{} is not a life [state, stamp]",
                FoundText::new(found)
            ),
            RecordFault::NotALifeState(found) => write!(
                formatter,
                "the state {} is neither alive nor dead",
                FoundText::new(found)
            ),
            RecordFault::Stamp(error) => write!(formatter, "{error}"),
            RecordFault::WrongPart { kind, part } => {
                write!(formatter, "a {kind} field is not carried in {part}")
            }
            RecordFault::UndeclaredField { type_name, field } => {
                write!(
                    formatter,
                    "{} is no field the type {type_name} declares",
                    FoundText::string(field)
                )
            }
            RecordFault::OtherTypeField { type_name, field } => write!(
                formatter,
                "the field {field} is not the type {type_name}'s own but another type's"
            ),
            RecordFault::ForeignField(foreign) => foreign.fmt(formatter),
            RecordFault::NotARegister(found) => write!(
                formatter,
                "{} is not a register [value, stamp]",
                FoundText::new(found)
            ),
            RecordFault::NotRanked(found) => {
                write!(formatter, "{} is not a ranked value", FoundText::new(found))
            }
            RecordFault::BothBases => {
                formatter.write_str("a base is {rev} or {text}, and this one holds both")
            }
        }
    }
}

impl Error for RecordError {}

// A field of one registry met by a type of another, each named with its registry's fingerprint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignField {
    type_name: Box<str>,
    registry: RegistryFingerprint,
    field: Box<str>,
    foreign_registry: RegistryFingerprint,
}

impl ForeignField {
    pub fn new(
        type_name: &str,
        registry: RegistryFingerprint,
        field: &str,
        foreign_registry: RegistryFingerprint,
    ) -> Self {
        Self {
            type_name: type_name.into(),
            registry,
            field: field.into(),
            foreign_registry,
        }
    }
}

impl fmt::Display for ForeignField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the field {} is of the registry {}, and the type {} of {}",
            self.field, self.foreign_registry, self.type_name, self.registry
        )
    }
}

// A type or field declared by one registry met by another: its name, the meeting registry's fingerprint and its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignDeclaration {
    name: Box<str>,
    registry: RegistryFingerprint,
    foreign_registry: RegistryFingerprint,
}

impl ForeignDeclaration {
    pub fn new(
        name: &str,
        registry: RegistryFingerprint,
        foreign_registry: RegistryFingerprint,
    ) -> Self {
        Self {
            name: name.into(),
            registry,
            foreign_registry,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn registry(&self) -> RegistryFingerprint {
        self.registry
    }

    pub fn foreign_registry(&self) -> RegistryFingerprint {
        self.foreign_registry
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinError {
    OtherType { record: Box<str>, delta: Box<str> },
    ForeignRegistry(Box<ForeignDeclaration>),
}

impl fmt::Display for JoinError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherType { record, delta } => write!(
                formatter,
                "a delta of the type {delta} joins no record of the type {record}"
            ),
            Self::ForeignRegistry(foreign) => write!(
                formatter,
                "the record of the type {} is of the registry {} and the delta of {}",
                foreign.name(),
                foreign.registry(),
                foreign.foreign_registry()
            ),
        }
    }
}

impl Error for JoinError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptError {
    OverWorkBound { cells: u64, max: u64 },
}

impl fmt::Display for ScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OverWorkBound { cells, max } => write!(
                formatter,
                "an edit script of {cells} cells is over the bound of {max}"
            ),
        }
    }
}

impl Error for ScriptError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeError {
    BaseUnknown { rev: u64, head_rev: u64 },
}

impl fmt::Display for MergeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BaseUnknown { rev, head_rev } => write!(
                formatter,
                "the base rev {rev} is neither the head rev {head_rev} nor a kept revision"
            ),
        }
    }
}

impl Error for MergeError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestError {
    Length(usize),
    NotLowercaseHex { at: usize, found: char },
}

impl fmt::Display for DigestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length(length) => write!(
                formatter,
                "a digest is 64 hexadecimal characters, not {length} bytes"
            ),
            Self::NotLowercaseHex { at, found } => write!(
                formatter,
                "{found:?} at {at} is not a lowercase hexadecimal digit"
            ),
        }
    }
}

impl Error for DigestError {}

#[derive(Clone, Debug, PartialEq)]
pub enum CursorError {
    NotBase64Url(base64::DecodeError),
    NotJson(JsonError),
    NotAnObject(&'static str),
    UnknownMember(Box<str>),
    MissingMember(&'static str),
    NotAnEpoch(Json),
    NotAMode(Json),
    NotASeq { member: &'static str, found: Json },
    NotAKeyPair(Json),
    NotAKeyType(Json),
    NotAKeyId(Json),
    LiveWithAsOf,
    BootWithoutAsOf,
    AsOfBelowSeq { as_of: u64, seq: u64 },
    NotCanonical { at: usize },
}

impl fmt::Display for CursorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotBase64Url(error) => write!(formatter, "not unpadded base64url: {error}"),
            Self::NotJson(error) => write!(formatter, "not JSON: {error}"),
            Self::NotAnObject(found) => write!(formatter, "a cursor is an object, not {found}"),
            Self::UnknownMember(name) => {
                write!(
                    formatter,
                    "{} is no member of a cursor",
                    FoundText::string(name)
                )
            }
            Self::MissingMember(name) => write!(formatter, "a cursor lacks its member {name}"),
            Self::NotAnEpoch(found) => {
                write!(
                    formatter,
                    "the epoch {} is not a string",
                    FoundText::new(found)
                )
            }
            Self::NotAMode(found) => write!(
                formatter,
                "the mode {} is neither boot nor live",
                FoundText::new(found)
            ),
            Self::NotASeq { member, found } => write!(
                formatter,
                "{member}: {} is not a seq from 0 to 2^53 - 1",
                FoundText::new(found)
            ),
            Self::NotAKeyPair(found) => write!(
                formatter,
                "the key {} is not [type, id]",
                FoundText::new(found)
            ),
            Self::NotAKeyType(found) => write!(
                formatter,
                "the key's type {} is not a string",
                FoundText::new(found)
            ),
            Self::NotAKeyId(found) => write!(
                formatter,
                "the key's id {} is not a record id: a string or a nonempty array of record ids",
                FoundText::new(found)
            ),
            Self::LiveWithAsOf => formatter.write_str("a live cursor carries no asOf"),
            Self::BootWithoutAsOf => formatter.write_str("a boot cursor carries its asOf"),
            Self::AsOfBelowSeq { as_of, seq } => {
                write!(formatter, "the asOf {as_of} is below the seq {seq}")
            }
            Self::NotCanonical { at } => write!(
                formatter,
                "not canonical: the cursor re-encodes differently from byte {at}"
            ),
        }
    }
}

impl Error for CursorError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarations::pattern::Pattern;
    use crate::digest::Digest;
    use crate::id::{AccountId, RecordId, ReplicaId, RequestId, ScopeRef, TreeId};
    use crate::number::{self, Number};
    use crate::stamp::Stamp;
    use crate::text::script::ScriptWork;
    use crate::text::tokens::Tokens;

    #[test]
    fn a_refused_number_digest_pattern_merge_script_or_composition_names_its_fault() {
        let past_bound = "a ".repeat(1_024);
        let past_bound = Tokens::new(&past_bound);

        let refusals = [
            Number::new(f64::INFINITY).unwrap_err().to_string(),
            number::plain_decimal("007").unwrap_err().to_string(),
            number::plain_decimal("18446744073709551616").unwrap_err().to_string(),
            Json::parse(b"[1e400]").unwrap_err().to_string(),
            Digest::parse("abc").unwrap_err().to_string(),
            Digest::parse(&format!("{}G", "0".repeat(63))).unwrap_err().to_string(),
            Pattern::new("abc").unwrap_err().to_string(),
            MergeError::BaseUnknown {
                rev: 2,
                head_rev: 5,
            }
            .to_string(),
            ScriptWork::new(&past_bound, &past_bound).map(|_| ()).unwrap_err().to_string(),
            CompositionError::RepeatedRegistry("probe.registry.json".into()).to_string(),
        ];

        assert_eq!(
            refusals,
            [
                "an infinity is not a JSON number",
                "not plain decimal: digits only, without sign or leading zero",
                "plain decimal beyond 2^64 - 1",
                "a number literal rounds to infinity at byte 1",
                "a digest is 64 hexadecimal characters, not 3 bytes",
                "'G' at 63 is not a lowercase hexadecimal digit",
                r#"the pattern "abc" is not anchored by ^ and $"#,
                "the base rev 2 is neither the head rev 5 nor a kept revision",
                "an edit script of 4198401 cells is over the bound of 4194304",
                "the composition lists probe.registry.json twice",
            ]
        );
    }

    #[test]
    fn a_refusal_prints_a_text_it_was_sent_whole_up_to_forty_bytes_and_past_that_by_its_kind() {
        let refusals = ["a".repeat(38), "a".repeat(39)].map(|sent| {
            let repeated = format!(r#"{{"{sent}":1,"{sent}":2}}"#);
            let ids = Json::Array([Json::String(sent.as_str().into()), Json::Null].into());
            let record = |fault| RecordError::new("f", fault).to_string();
            let value = |fault| ValueError::new(fault).to_string();
            let refused_id = format!("{}/", &sent[1..]);

            [
                Json::parse(repeated.as_bytes()).unwrap_err().to_string(),
                CursorError::UnknownMember(sent.as_str().into()).to_string(),
                record(RecordFault::UnknownMember(sent.as_str().into())),
                record(RecordFault::UndeclaredType(sent.as_str().into())),
                record(RecordFault::UndeclaredField {
                    type_name: "task".into(),
                    field: sent.as_str().into(),
                }),
                Stamp::parse(&sent).unwrap_err().to_string(),
                RecordId::new(&ids).unwrap_err().to_string(),
                value(ValueFault::UnknownProperty(sent.as_str().into())),
                value(ValueFault::UnknownArgument(sent.as_str().into())),
                AccountId::new(&refused_id).unwrap_err().to_string(),
                ReplicaId::new(&sent).unwrap_err().to_string(),
                RequestId::new(&format!("{}#", &sent[1..])).unwrap_err().to_string(),
                TreeId::new(&refused_id).unwrap_err().to_string(),
                ScopeRef::new(&sent).unwrap_err().to_string(),
            ]
        });

        let kept = "a".repeat(38);
        let refused_id = format!("{}/", "a".repeat(37));
        let refused_request = format!("{}#", "a".repeat(37));
        assert_eq!(
            refusals,
            [
                [
                    format!(r#""{kept}" at byte 44 is a key its object already has"#),
                    format!(r#""{kept}" is no member of a cursor"#),
                    format!(r#"f: "{kept}" is no member it may hold"#),
                    format!(r#"f: "{kept}" is no type the registry declares"#),
                    format!(r#"f: "{kept}" is no field the type task declares"#),
                    format!(r#"the stamp "{kept}" lacks the two colons of ms:counter:actor"#),
                    "an array is neither a string nor a nonempty array of ids".to_string(),
                    format!(r#"unknown property "{kept}""#),
                    format!(r#"the argument "{kept}" is not declared"#),
                    format!(r#""{refused_id}" is no account id: 1 to 64 bytes with no control character, quote, backslash or slash"#),
                    format!(r#""{kept}" is no replica id: rp_ and 32 lowercase hex digits"#),
                    format!(r#""{refused_request}" is no requestId: a nonempty string without # or NUL"#),
                    format!(r#""{refused_id}" is no tree id: a nonempty id without a slash or NUL"#),
                    format!(r#""{kept}" is no scope reference: self/<product>, tree/<T>, self/overlay/<T> or device/<product>"#),
                ],
                [
                    "a string at byte 45 is a key its object already has".to_string(),
                    "a string is no member of a cursor".to_string(),
                    "f: a string is no member it may hold".to_string(),
                    "f: a string is no type the registry declares".to_string(),
                    "f: a string is no field the type task declares".to_string(),
                    "the stamp a string lacks the two colons of ms:counter:actor".to_string(),
                    "an array is neither a string nor a nonempty array of ids".to_string(),
                    "unknown property a string".to_string(),
                    "the argument a string is not declared".to_string(),
                    "a string is no account id: 1 to 64 bytes with no control character, quote, backslash or slash".to_string(),
                    "a string is no replica id: rp_ and 32 lowercase hex digits".to_string(),
                    "a string is no requestId: a nonempty string without # or NUL".to_string(),
                    "a string is no tree id: a nonempty id without a slash or NUL".to_string(),
                    "a string is no scope reference: self/<product>, tree/<T>, self/overlay/<T> or device/<product>".to_string(),
                ],
            ]
        );
    }
}
