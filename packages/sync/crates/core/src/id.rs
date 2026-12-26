use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use crate::errors::{AccountNameError, IdError};
use crate::jcs::Canonical;
use crate::json::Json;
use crate::limits::{ACCOUNT_ID_BYTES, REQUEST_ID_MAX_BYTES};
use crate::number::{self, Number};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeId(u16);

impl TypeId {
    pub const MAX_COUNT: usize = 1 << 16;

    pub(crate) fn new(index: u16) -> Self {
        Self(index)
    }

    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(u16);

impl FieldId {
    pub const MAX_COUNT: usize = 1 << 16;

    pub(crate) fn new(index: u16) -> Self {
        Self(index)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(u16);

impl CommandId {
    pub const MAX_COUNT: usize = 1 << 16;

    pub(crate) fn new(index: u16) -> Self {
        Self(index)
    }

    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProductId(u16);

impl ProductId {
    pub const MAX_COUNT: usize = 1 << 16;

    pub(crate) fn new(index: u16) -> Self {
        Self(index)
    }

    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordId(Arc<Canonical>);

impl RecordId {
    pub fn new(value: &Json) -> Result<Self, IdError> {
        let mut unvisited = vec![value];
        while let Some(part) = unvisited.pop() {
            match part {
                Json::String(_) => {}
                Json::Array(parts) if !parts.is_empty() => unvisited.extend(parts.iter()),
                Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => {
                    return Err(IdError::NotAnId(value.kind()));
                }
            }
        }

        Ok(Self(Arc::new(Canonical::new(value))))
    }

    // The id of a record whose type names its records by a string.
    pub fn named(text: &str) -> Self {
        Self(Arc::new(Canonical::new(&Json::String(text.into()))))
    }

    pub fn canonical(&self) -> &Canonical {
        &self.0
    }

    // The id as the value a refusal's detail or a write map names it by.
    pub fn to_json(&self) -> Json {
        let Ok(id) = Json::parse(self.0.as_str().as_bytes()) else {
            unreachable!("an id holds the canonical text of the value it was made from");
        };
        id
    }

    // The text that names the record; none where its id is a tuple.
    pub fn text(&self) -> Option<Box<str>> {
        match self.to_json() {
            Json::String(text) => Some(text),
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordKey {
    type_id: TypeId,
    id: RecordId,
}

impl RecordKey {
    pub fn new(type_id: TypeId, id: RecordId) -> Self {
        Self { type_id, id }
    }

    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    pub fn id(&self) -> &RecordId {
        &self.id
    }

    // The record that governs a tree: the governor type's that bears the tree's id.
    pub fn governing(governor: TypeId, tree: &TreeId) -> Result<Self, IdError> {
        let id = RecordId::new(&Json::String(tree.as_str().into()))?;
        Ok(Self::new(governor, id))
    }

    // The tree a governing record's id names: `tree:<id>`, when the id is a tree id.
    pub fn governed_tree(&self) -> Option<ScopeKey> {
        let id = self.id.text()?;
        let tree = TreeId::new(&id).ok()?;
        Some(ScopeKey::tree(&tree))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(Box<str>);

impl AccountId {
    pub fn new(text: &str) -> Result<Self, IdError> {
        let refused = text.bytes().any(|byte| byte < 0x20 || matches!(byte, b'"' | b'\\' | b'/'));
        if text.is_empty() || text.len() > ACCOUNT_ID_BYTES.get() || refused {
            return Err(IdError::Account(text.into()));
        }

        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A tree page header's owner: any text PostgreSQL stores, empty included, bounded to hold 80 characters of any script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountName(Box<str>);

impl AccountName {
    pub const MAX_BYTES: usize = 320;

    pub fn new(text: &str) -> Result<Self, AccountNameError> {
        if text.contains('\0') {
            return Err(AccountNameError::Nul);
        }
        if text.len() > Self::MAX_BYTES {
            return Err(AccountNameError::TooLong { bytes: text.len() });
        }

        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReplicaId([u8; ReplicaId::LENGTH]);

impl ReplicaId {
    pub const LENGTH: usize = 35;

    pub fn new(text: &str) -> Result<Self, IdError> {
        let Ok(bytes) = <[u8; Self::LENGTH]>::try_from(text.as_bytes()) else {
            return Err(IdError::Replica(text.into()));
        };
        let Some(hex) = text.strip_prefix("rp_") else {
            return Err(IdError::Replica(text.into()));
        };
        if !hex.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(IdError::Replica(text.into()));
        }

        Ok(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        match std::str::from_utf8(&self.0) {
            Ok(text) => text,
            Err(_) => unreachable!("a replica id holds ASCII only"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(Box<str>);

impl RequestId {
    pub fn new(text: &str) -> Result<Self, IdError> {
        if text.len() > REQUEST_ID_MAX_BYTES.get() {
            return Err(IdError::RequestTooLong { bytes: text.len() });
        }
        if text.is_empty() || text.contains(['#', '\0']) {
            return Err(IdError::Request(text.into()));
        }

        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What the intents of one gesture, or of one server-origin call, share: any text its sender names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GestureId(Box<str>);

impl GestureId {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    // The id the server mints for a call that names none, from 16 random bytes.
    pub fn minted(bytes: [u8; 16]) -> Self {
        Self(format!("srv_{:032x}", u128::from_be_bytes(bytes)).into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProductName(Box<str>);

impl ProductName {
    pub fn new(text: &str) -> Result<Self, IdError> {
        let mut bytes = text.bytes();
        let starts_lowercase = bytes.next().is_some_and(|byte| byte.is_ascii_lowercase());
        let rest_lowercase_or_digits =
            bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
        if !(starts_lowercase && rest_lowercase_or_digits) {
            return Err(IdError::ProductName(text.into()));
        }

        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeId(Box<str>);

impl TreeId {
    pub fn new(text: &str) -> Result<Self, IdError> {
        if text.is_empty() || text.contains(['/', '\0']) {
            return Err(IdError::Tree(text.into()));
        }

        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScopeRef {
    Product(ProductName),
    Tree(TreeId),
    Overlay(TreeId),
    Device(ProductName),
}

impl ScopeRef {
    pub fn new(text: &str) -> Result<Self, IdError> {
        let parts: Vec<&str> = text.split('/').collect();

        match parts.as_slice() {
            ["self", "overlay", tree] => TreeId::new(tree).map(Self::Overlay),
            ["self", product] => ProductName::new(product).map(Self::Product),
            ["tree", tree] => TreeId::new(tree).map(Self::Tree),
            ["device", product] => ProductName::new(product).map(Self::Device),
            _ => Err(IdError::ScopeRef(text.into())),
        }
        .map_err(|_| IdError::ScopeRef(text.into()))
    }
}

impl fmt::Display for ScopeRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Product(product) => write!(formatter, "self/{}", product.as_str()),
            Self::Tree(tree) => write!(formatter, "tree/{}", tree.as_str()),
            Self::Overlay(tree) => write!(formatter, "self/overlay/{}", tree.as_str()),
            Self::Device(product) => write!(formatter, "device/{}", product.as_str()),
        }
    }
}

// A scope's server key, held as its text, so its bytes are its order and its equality.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeKey(Arc<str>);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ScopePlace {
    Product {
        account: AccountId,
        product: ProductName,
    },
    Tree(TreeId),
    Overlay {
        account: AccountId,
        tree: TreeId,
    },
}

impl ScopePlace {
    pub const PRODUCT_KIND: &str = "product";
    pub const TREE_KIND: &str = "tree";
    pub const OVERLAY_KIND: &str = "overlay";

    // `acct:<A>/<product>`, `tree:<T>` or `acct:<A>/overlay/<T>`: an account id holds no `/`.
    pub fn parse(text: &str) -> Result<Self, IdError> {
        let refused = || IdError::ScopeKey(text.into());

        if let Some(tree) = text.strip_prefix("tree:") {
            let tree = TreeId::new(tree).map_err(|_| refused())?;
            return Ok(Self::Tree(tree));
        }

        let Some(owned) = text.strip_prefix("acct:") else {
            return Err(refused());
        };
        let Some((account, rest)) = owned.split_once('/') else {
            return Err(refused());
        };
        let account = AccountId::new(account).map_err(|_| refused())?;

        if let Some(tree) = rest.strip_prefix("overlay/") {
            let tree = TreeId::new(tree).map_err(|_| refused())?;
            return Ok(Self::Overlay { account, tree });
        }

        let product = ProductName::new(rest).map_err(|_| refused())?;
        Ok(Self::Product { account, product })
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Product { .. } => Self::PRODUCT_KIND,
            Self::Tree(_) => Self::TREE_KIND,
            Self::Overlay { .. } => Self::OVERLAY_KIND,
        }
    }

    // The scope as its own account names it: `self` for what is under the account, or the tree.
    pub fn reference(&self) -> ScopeRef {
        match self {
            Self::Product { product, .. } => ScopeRef::Product(product.clone()),
            Self::Tree(tree) => ScopeRef::Tree(tree.clone()),
            Self::Overlay { tree, .. } => ScopeRef::Overlay(tree.clone()),
        }
    }

    // The account a product or overlay scope belongs to; a tree belongs to no account by its key.
    pub fn account(&self) -> Option<&AccountId> {
        match self {
            Self::Product { account, .. } | Self::Overlay { account, .. } => Some(account),
            Self::Tree(_) => None,
        }
    }

    // The tree a scope is, or is an overlay of.
    pub fn tree(&self) -> Option<&TreeId> {
        match self {
            Self::Tree(tree) | Self::Overlay { tree, .. } => Some(tree),
            Self::Product { .. } => None,
        }
    }
}

impl ScopeKey {
    pub fn new(scope: &ScopeRef, principal: Option<&AccountId>) -> Result<Self, IdError> {
        match (scope, principal) {
            (ScopeRef::Tree(tree), _) => Ok(Self::tree(tree)),
            (ScopeRef::Product(product), Some(account)) => Ok(Self::named(&ScopePlace::Product {
                account: account.clone(),
                product: product.clone(),
            })),
            (ScopeRef::Overlay(tree), Some(account)) => Ok(Self::named(&ScopePlace::Overlay {
                account: account.clone(),
                tree: tree.clone(),
            })),
            (ScopeRef::Product(_) | ScopeRef::Overlay(_), None) => {
                Err(IdError::Anonymous(scope.to_string().into()))
            }
            (ScopeRef::Device(_), _) => Err(IdError::Device(scope.to_string().into())),
        }
    }

    pub fn tree(tree: &TreeId) -> Self {
        Self::named(&ScopePlace::Tree(tree.clone()))
    }

    pub fn named(place: &ScopePlace) -> Self {
        let text = match place {
            ScopePlace::Product { account, product } => {
                format!("acct:{}/{}", account.as_str(), product.as_str())
            }
            ScopePlace::Tree(tree) => format!("tree:{}", tree.as_str()),
            ScopePlace::Overlay { account, tree } => {
                format!("acct:{}/overlay/{}", account.as_str(), tree.as_str())
            }
        };

        Self(text.into())
    }

    pub fn parse(text: &str) -> Result<Self, IdError> {
        ScopePlace::parse(text)?;
        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn place(&self) -> ScopePlace {
        let Ok(place) = ScopePlace::parse(&self.0) else {
            unreachable!("a scope key holds a text it parsed");
        };
        place
    }

    // The scope whose head says who reads this one: an overlay's tree, and every other scope itself.
    pub fn access_scope(&self) -> Self {
        match self.place() {
            ScopePlace::Overlay { tree, .. } => Self::tree(&tree),
            ScopePlace::Product { .. } | ScopePlace::Tree(_) => self.clone(),
        }
    }
}

impl fmt::Display for ScopeKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeriveRule {
    fallback: Box<str>,
    max_chars: Option<usize>,
}

impl DeriveRule {
    pub const BASE_MAX_CHARS: usize = 40;

    pub fn new(fallback: &str, max_chars: Option<usize>) -> Result<Self, IdError> {
        if max_chars == Some(0) {
            return Err(IdError::DeriveBound);
        }

        Ok(Self {
            fallback: fallback.into(),
            max_chars,
        })
    }

    pub fn derive(&self, label: &str, taken: &HashSet<&str>) -> Result<String, IdError> {
        let mut slug = String::new();
        for byte in label.bytes() {
            if slug.len() == Self::BASE_MAX_CHARS {
                break;
            }
            let alphanumeric = byte.is_ascii_alphanumeric();
            let after_separator = slug.is_empty() || slug.ends_with('-');
            match (alphanumeric, after_separator) {
                (true, _) => slug.push(char::from(byte.to_ascii_lowercase())),
                (false, false) => slug.push('-'),
                (false, true) => {}
            }
        }

        let slug = slug.trim_end_matches('-');
        let unbounded = Some(slug).filter(|slug| !slug.is_empty()).unwrap_or(&self.fallback);
        let base = self.max_chars.map_or(unbounded, |max_chars| {
            let end = unbounded.char_indices().nth(max_chars).map_or(unbounded.len(), |(at, _)| at);
            unbounded[..end].trim_end_matches('-')
        });
        if let Some(max_chars) = self.max_chars.filter(|_| base.is_empty()) {
            return Err(IdError::DeriveStem {
                label: label.into(),
                room: max_chars,
            });
        }

        let mut id = base.to_owned();
        for ordinal in 2_usize.. {
            if !taken.contains(id.as_str()) {
                break;
            }

            let suffix = format!("-{ordinal}");
            let Some(max_chars) = self.max_chars else {
                id = format!("{base}{suffix}");
                continue;
            };
            if suffix.len() >= max_chars {
                return Err(IdError::DeriveSuffix {
                    suffix: suffix.into(),
                    max_chars,
                });
            }

            let room = max_chars - suffix.len();
            let end = base.char_indices().nth(room).map_or(base.len(), |(at, _)| at);
            let stem = base[..end].trim_end_matches('-');
            if stem.is_empty() {
                return Err(IdError::DeriveStem {
                    label: label.into(),
                    room,
                });
            }
            id = format!("{stem}{suffix}");
        }

        Ok(id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeedRule {
    seed_max: usize,
    ordinal_max: u64,
}

impl SeedRule {
    pub fn new(seed_max: usize, ordinal_max: u64) -> Result<Self, IdError> {
        let safe_ordinals = (1..=Number::MAX_SAFE_COUNT).contains(&ordinal_max);
        if seed_max == 0 || !safe_ordinals {
            return Err(IdError::SeedRule {
                seed_max,
                ordinal_max,
            });
        }

        Ok(Self {
            seed_max,
            ordinal_max,
        })
    }

    pub fn seed_max(&self) -> usize {
        self.seed_max
    }

    pub fn ordinal_max(&self) -> u64 {
        self.ordinal_max
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeededId {
    seed: Box<str>,
    ordinal: u64,
}

impl SeededId {
    pub fn new(seed: &str, ordinal: u64, rule: &SeedRule) -> Result<Self, IdError> {
        let seed_max = rule.seed_max();
        if seed.chars().count() > seed_max {
            return Err(IdError::SeedTooLong {
                seed: seed.into(),
                seed_max,
            });
        }

        let ordinal_max = rule.ordinal_max();
        if !(1..=ordinal_max).contains(&ordinal) {
            return Err(IdError::Ordinal {
                ordinal,
                ordinal_max,
            });
        }

        Ok(Self {
            seed: seed.into(),
            ordinal,
        })
    }

    // `<seed>-<n>` split at its last dash, n a plain decimal from 1 to 2^53 - 1.
    pub fn parse(id: &str) -> Option<Self> {
        let dash_at = id.rfind('-')?;
        let seed = &id[..dash_at];
        let ordinal = &id[dash_at + 1..];
        let ordinal = number::plain_decimal(ordinal)
            .ok()
            .filter(|ordinal| (1..=Number::MAX_SAFE_COUNT).contains(ordinal))?;
        if seed.is_empty() {
            return None;
        }

        Some(Self {
            seed: seed.into(),
            ordinal,
        })
    }

    pub fn seed(&self) -> &str {
        &self.seed
    }

    pub fn ordinal(&self) -> u64 {
        self.ordinal
    }
}

impl fmt::Display for SeededId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-{}", self.seed, self.ordinal)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MintRecipe {
    prefix: Box<str>,
    alphabet: Box<[char]>,
    length: u64,
}

impl MintRecipe {
    pub fn new(prefix: &str, alphabet: &str, length: u64) -> Result<Self, IdError> {
        if prefix.contains('\0') {
            return Err(IdError::MintNul("prefix"));
        }
        if alphabet.contains('\0') {
            return Err(IdError::MintNul("alphabet"));
        }
        let alphabet: Box<[char]> = alphabet.chars().collect();
        if alphabet.len() < 2 {
            return Err(IdError::MintAlphabet(alphabet.len()));
        }
        if length == 0 {
            return Err(IdError::MintLength);
        }

        Ok(Self {
            prefix: prefix.into(),
            alphabet,
            length,
        })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn alphabet(&self) -> &[char] {
        &self.alphabet
    }

    pub fn length(&self) -> u64 {
        self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A name is any text PostgreSQL stores, empty too, of 320 bytes at most: an emoji counts four.
    #[test]
    fn an_account_name_holds_no_nul_and_at_most_320_bytes() {
        let longest = format!("{}{}", "J".repeat(316), "\u{1F600}");
        let names = [
            "",
            "John Doe",
            longest.as_str(),
            &format!("{longest}e"),
            "John\0Doe",
        ];

        let named: Vec<String> = names
            .iter()
            .map(|name| match AccountName::new(name) {
                Ok(name) => format!("{} bytes", name.as_str().len()),
                Err(error) => error.to_string(),
            })
            .collect();

        assert_eq!(
            named,
            [
                "0 bytes",
                "8 bytes",
                "320 bytes",
                "an account name of 321 bytes is longer than 320",
                "an account name holds U+0000, which PostgreSQL cannot store",
            ]
        );
    }

    #[test]
    fn a_record_id_is_a_string_or_a_nonempty_array_of_ids_ordered_by_its_jcs_bytes() {
        let values = [
            r#"["oak",["ash","elm"]]"#,
            r#""b_00000002""#,
            r#"["oak","ash"]"#,
            r#""b_00000001""#,
            "[]",
            r#"["oak",7]"#,
            "null",
        ]
        .map(|text| Json::parse(text.as_bytes()).unwrap());

        let ids = values.each_ref().map(RecordId::new);
        let mut admitted: Vec<RecordId> = ids.iter().flatten().cloned().collect();
        admitted.sort();
        let refused: Vec<IdError> = ids.into_iter().filter_map(Result::err).collect();

        let ordered: Vec<&str> = admitted.iter().map(|id| id.canonical().as_str()).collect();
        assert_eq!(
            ordered,
            [
                r#""b_00000001""#,
                r#""b_00000002""#,
                r#"["oak","ash"]"#,
                r#"["oak",["ash","elm"]]"#,
            ]
        );
        assert_eq!(
            refused,
            [
                IdError::NotAnId("an array"),
                IdError::NotAnId("an array"),
                IdError::NotAnId("null"),
            ]
        );
    }

    #[test]
    fn principals_and_requests_hold_only_what_their_grammar_allows() {
        let long_account = "a".repeat(65);
        let accounts = ["John Doe", "", "a\"b", &long_account]
            .map(|text| AccountId::new(text).map(|account| account.as_str().to_string()));

        let replicas = [
            "rp_0123456789abcdef0123456789abcdef",
            "rp_0123456789ABCDEF0123456789abcdef",
            "rp_0123456789abcdef",
        ]
        .map(|text| ReplicaId::new(text).map(|replica| replica.as_str().to_string()));

        let widest_request = format!("{}é", "r".repeat(1_022));
        let longer_request = format!("r{widest_request}");
        let requests = [
            "call-1",
            "",
            "call#1",
            "call\u{0}1",
            &widest_request,
            &longer_request,
        ]
        .map(|text| RequestId::new(text).map(|request| request.as_str().to_string()));

        assert_eq!(
            accounts,
            [
                Ok("John Doe".to_string()),
                Err(IdError::Account("".into())),
                Err(IdError::Account("a\"b".into())),
                Err(IdError::Account(long_account.as_str().into())),
            ]
        );
        assert_eq!(
            replicas,
            [
                Ok("rp_0123456789abcdef0123456789abcdef".to_string()),
                Err(IdError::Replica(
                    "rp_0123456789ABCDEF0123456789abcdef".into()
                )),
                Err(IdError::Replica("rp_0123456789abcdef".into())),
            ]
        );
        assert_eq!(
            requests,
            [
                Ok("call-1".to_string()),
                Err(IdError::Request("".into())),
                Err(IdError::Request("call#1".into())),
                Err(IdError::Request("call\u{0}1".into())),
                Ok(widest_request),
                Err(IdError::RequestTooLong { bytes: 1_025 }),
            ]
        );
    }

    #[test]
    fn a_scope_reference_resolves_to_its_server_key_for_the_served_account() {
        let account = AccountId::new("John Doe").unwrap();
        let references = [
            "self/probe",
            "tree/b_00000001",
            "self/overlay/b_00000001",
            "device/probe",
        ]
        .map(|text| ScopeRef::new(text).unwrap());

        let served = references
            .each_ref()
            .map(|scope| ScopeKey::new(scope, Some(&account)).map(|key| key.to_string()));
        let anonymous = references
            .each_ref()
            .map(|scope| ScopeKey::new(scope, None).map(|key| key.to_string()));

        assert_eq!(
            served,
            [
                Ok("acct:John Doe/probe".to_string()),
                Ok("tree:b_00000001".to_string()),
                Ok("acct:John Doe/overlay/b_00000001".to_string()),
                Err(IdError::Device("device/probe".into())),
            ]
        );
        assert_eq!(
            anonymous,
            [
                Err(IdError::Anonymous("self/probe".into())),
                Ok("tree:b_00000001".to_string()),
                Err(IdError::Anonymous("self/overlay/b_00000001".into())),
                Err(IdError::Device("device/probe".into())),
            ]
        );
    }

    #[test]
    fn a_scope_key_reads_back_from_its_text_and_orders_by_its_bytes() {
        let texts = [
            "tree:b_00000001",
            "acct:John Doe/probe",
            "acct:John Doe!/probe",
            "acct:John Doe/overlay/b_00000001",
            "acct:John Doe/overlay",
        ];

        let mut keys: Vec<ScopeKey> = texts.map(|text| ScopeKey::parse(text).unwrap()).to_vec();
        keys.sort();
        let refused = [
            "tree:",
            "acct:John Doe",
            "acct:/probe",
            "acct:John Doe/Probe",
            "acct:John/Doe/probe",
            "self/probe",
        ]
        .map(|text| ScopeKey::parse(text).err());

        let ordered: Vec<&str> = keys.iter().map(ScopeKey::as_str).collect();
        let places: Vec<&str> = keys.iter().map(|key| key.place().kind_name()).collect();
        let decided_by: Vec<ScopeKey> = keys.iter().map(ScopeKey::access_scope).collect();
        assert_eq!(
            ordered,
            [
                "acct:John Doe!/probe",
                "acct:John Doe/overlay",
                "acct:John Doe/overlay/b_00000001",
                "acct:John Doe/probe",
                "tree:b_00000001",
            ]
        );
        assert_eq!(places, ["product", "product", "overlay", "product", "tree"]);
        assert_eq!(
            decided_by.iter().map(ScopeKey::as_str).collect::<Vec<&str>>(),
            [
                "acct:John Doe!/probe",
                "acct:John Doe/overlay",
                "tree:b_00000001",
                "acct:John Doe/probe",
                "tree:b_00000001",
            ]
        );
        assert_eq!(
            keys[2].place(),
            ScopePlace::Overlay {
                account: AccountId::new("John Doe").unwrap(),
                tree: TreeId::new("b_00000001").unwrap(),
            }
        );
        assert_eq!(
            refused,
            [
                Some(IdError::ScopeKey("tree:".into())),
                Some(IdError::ScopeKey("acct:John Doe".into())),
                Some(IdError::ScopeKey("acct:/probe".into())),
                Some(IdError::ScopeKey("acct:John Doe/Probe".into())),
                Some(IdError::ScopeKey("acct:John/Doe/probe".into())),
                Some(IdError::ScopeKey("self/probe".into())),
            ]
        );
    }

    #[test]
    fn an_account_id_holds_no_slash_so_no_product_key_spells_an_overlay() {
        let refused = AccountId::new("John Doe/overlay");

        assert_eq!(refused, Err(IdError::Account("John Doe/overlay".into())));
    }

    #[test]
    fn a_scope_reference_refuses_every_other_shape() {
        let refused = [
            "self/Probe",
            "tree/",
            "tree/a/b",
            "tree/b_0000\u{0}01",
            "shelf/probe",
            "self",
        ]
        .map(|text| ScopeRef::new(text).err());

        assert_eq!(
            refused,
            [
                Some(IdError::ScopeRef("self/Probe".into())),
                Some(IdError::ScopeRef("tree/".into())),
                Some(IdError::ScopeRef("tree/a/b".into())),
                Some(IdError::ScopeRef("tree/b_0000\u{0}01".into())),
                Some(IdError::ScopeRef("shelf/probe".into())),
                Some(IdError::ScopeRef("self".into())),
            ]
        );
    }

    #[test]
    fn a_seeded_id_splits_at_its_last_dash_and_keeps_within_its_seed_rule() {
        let rule = SeedRule::new(8, 99).unwrap();

        let made = [
            ("ab-cd", 12),
            ("abcdefghi", 1),
            ("abcdefgh", 0),
            ("abcdefgh", 100),
        ]
        .map(|(seed, ordinal)| SeededId::new(seed, ordinal, &rule).map(|id| id.to_string()));
        let parsed = [
            "ab-cd-12",
            "abcdefgh-01",
            "-5",
            "abcdefgh",
            "a-9007199254740992",
        ]
        .map(|id| SeededId::parse(id).map(|seeded| (seeded.seed().to_string(), seeded.ordinal())));

        assert_eq!(
            made,
            [
                Ok("ab-cd-12".to_string()),
                Err(IdError::SeedTooLong {
                    seed: "abcdefghi".into(),
                    seed_max: 8
                }),
                Err(IdError::Ordinal {
                    ordinal: 0,
                    ordinal_max: 99
                }),
                Err(IdError::Ordinal {
                    ordinal: 100,
                    ordinal_max: 99
                }),
            ]
        );
        assert_eq!(
            parsed,
            [Some(("ab-cd".to_string(), 12)), None, None, None, None]
        );
    }
}
