use std::ops::RangeInclusive;

use sha2::{Digest as _, Sha256};

use crate::errors::IdError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct HexDigits(u64);

impl HexDigits {
    const DIGITS: usize = 16;

    fn new(value: &str, prefix: &str) -> Option<HexDigits> {
        let digits = value.strip_prefix(prefix)?;

        let lower_hex = digits.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
        if digits.len() != HexDigits::DIGITS || !lower_hex {
            return None;
        }

        u64::from_str_radix(digits, 16).ok().map(HexDigits)
    }

    fn text(self, prefix: &str) -> String {
        format!("{prefix}{:016x}", self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeId(HexDigits);

impl TreeId {
    const PREFIX: &str = "t_";

    pub fn new(value: &str) -> Result<TreeId, IdError> {
        HexDigits::new(value, TreeId::PREFIX).map(TreeId).ok_or_else(|| IdError::Tree {
            value: value.to_owned(),
            prefix: TreeId::PREFIX,
            digits: HexDigits::DIGITS,
        })
    }

    pub fn derived(digits: u64) -> TreeId {
        TreeId(HexDigits(digits))
    }

    pub fn text(self) -> String {
        self.0.text(TreeId::PREFIX)
    }
}

// Whether the id a call proposes for a new tree names no record yet, alive, dead or spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposedId {
    Free,
    Taken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FolderId(HexDigits);

impl FolderId {
    const PREFIX: &str = "f_";

    pub fn new(value: &str) -> Result<FolderId, IdError> {
        HexDigits::new(value, FolderId::PREFIX).map(FolderId).ok_or_else(|| IdError::Folder {
            value: value.to_owned(),
            prefix: FolderId::PREFIX,
            digits: HexDigits::DIGITS,
        })
    }

    pub fn derived(digits: u64) -> FolderId {
        FolderId(HexDigits(digits))
    }

    pub fn text(self) -> String {
        self.0.text(FolderId::PREFIX)
    }
}

// An agent's id, which its runner made and keeps: whatever the agent is named and serves, it is the same one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AgentId(Box<str>);

impl AgentId {
    pub const MAX_CHARS: usize = 64;

    pub fn new(value: &str) -> Result<AgentId, IdError> {
        let length = 1..=AgentId::MAX_CHARS;
        let length_fits = length.contains(&value.len());
        let alphabet_fits =
            value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
        if !length_fits || !alphabet_fits {
            return Err(IdError::Agent {
                value: value.to_owned(),
                length,
            });
        }

        Ok(AgentId(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(Box<str>);

impl RequestId {
    pub const MAX_CHARS: usize = 128;
    pub const PART_MARK: char = '#';
    pub const NUL: char = '\0';

    pub fn new(value: &str) -> Result<RequestId, IdError> {
        if value.is_empty() {
            return Err(IdError::RequestEmpty);
        }

        let chars = value.chars().count();
        if chars > RequestId::MAX_CHARS {
            return Err(IdError::RequestLength {
                value: value.to_owned(),
                chars,
            });
        }

        if value.contains(RequestId::PART_MARK) {
            return Err(IdError::RequestPartMark {
                value: value.to_owned(),
            });
        }

        if value.contains(RequestId::NUL) {
            return Err(IdError::RequestNul {
                value: value.to_owned(),
            });
        }

        Ok(RequestId(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entropy([u8; 16]);

impl Entropy {
    pub fn new(bytes: [u8; 16]) -> Entropy {
        Entropy(bytes)
    }

    pub fn hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    // The draw's last eight bytes, which are as random as the whole of it.
    pub fn digits(&self) -> u64 {
        self.0[8..].iter().fold(0, |digits, &byte| digits << 8 | u64::from(byte))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdSeed {
    Request {
        caller: AccountId,
        request: RequestId,
    },
    Entropy(Entropy),
}

impl IdSeed {
    pub fn new(caller: &AccountId, request: Option<&RequestId>, entropy: Entropy) -> IdSeed {
        let Some(request) = request else {
            return IdSeed::Entropy(entropy);
        };

        IdSeed::Request {
            caller: caller.clone(),
            request: request.clone(),
        }
    }

    // A request names its tree by hash, so a resend finds it; a draw is random already and is the tree's id as drawn.
    pub fn tree(&self) -> TreeId {
        match self {
            IdSeed::Request { .. } => TreeId::derived(self.digits(None)),
            IdSeed::Entropy(entropy) => TreeId::derived(entropy.digits()),
        }
    }

    pub fn copy(&self, source: TreeId) -> TreeId {
        TreeId::derived(self.digits(Some(&source.text())))
    }

    pub fn folder(&self, row: usize) -> FolderId {
        FolderId::derived(self.digits(Some(&row.to_string())))
    }

    fn digits(&self, part: Option<&str>) -> u64 {
        let seed = match self {
            IdSeed::Request { caller, request } => {
                format!("{}\n{}", caller.as_str(), request.as_str())
            }
            IdSeed::Entropy(entropy) => entropy.hex(),
        };
        let message = match part {
            Some(part) => format!("{seed}\n{part}"),
            None => seed,
        };

        let hash = Sha256::digest(message.as_bytes());
        hash.iter().take(8).fold(0, |digits, &byte| digits << 8 | u64::from(byte))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct MintedId(Box<str>);

impl MintedId {
    const LENGTH: RangeInclusive<usize> = 8..=64;

    fn new(value: &str) -> Option<MintedId> {
        let length_fits = MintedId::LENGTH.contains(&value.len());
        let alphabet_fits =
            value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
        if !length_fits || !alphabet_fits {
            return None;
        }

        Some(MintedId(value.into()))
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(MintedId);

impl ThreadId {
    pub fn new(value: &str) -> Result<ThreadId, IdError> {
        MintedId::new(value).map(ThreadId).ok_or_else(|| IdError::Thread {
            value: value.to_owned(),
            length: MintedId::LENGTH,
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(MintedId);

impl MessageId {
    pub fn new(value: &str) -> Result<MessageId, IdError> {
        MintedId::new(value).map(MessageId).ok_or_else(|| IdError::Message {
            value: value.to_owned(),
            length: MintedId::LENGTH,
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProposalId(MintedId);

impl ProposalId {
    pub fn new(value: &str) -> Result<ProposalId, IdError> {
        MintedId::new(value).map(ProposalId).ok_or_else(|| IdError::Proposal {
            value: value.to_owned(),
            length: MintedId::LENGTH,
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WriteFateId(MintedId);

impl WriteFateId {
    pub fn new(value: &str) -> Result<WriteFateId, IdError> {
        MintedId::new(value).map(WriteFateId).ok_or_else(|| IdError::WriteFate {
            value: value.to_owned(),
            length: MintedId::LENGTH,
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubtaskId(MintedId);

impl SubtaskId {
    pub fn new(value: &str) -> Result<SubtaskId, IdError> {
        MintedId::new(value).map(SubtaskId).ok_or_else(|| IdError::Subtask {
            value: value.to_owned(),
            length: MintedId::LENGTH,
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepLinkId(MintedId);

impl StepLinkId {
    pub fn new(value: &str) -> Result<StepLinkId, IdError> {
        MintedId::new(value).map(StepLinkId).ok_or_else(|| IdError::StepLink {
            value: value.to_owned(),
            length: MintedId::LENGTH,
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReplicaId(Box<str>);

impl ReplicaId {
    pub fn new(value: &str) -> ReplicaId {
        ReplicaId(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(Box<str>);

impl AccountId {
    pub const HOUSE: &str = "00000000-0000-4000-8000-00000000d3e0";

    pub fn new(value: &str) -> AccountId {
        AccountId(value.into())
    }

    pub fn is_house(&self) -> bool {
        &*self.0 == AccountId::HOUSE
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GestureId(Box<str>);

impl GestureId {
    pub fn new(value: &str) -> GestureId {
        GestureId(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The version a row was stored at: the store moves it at every write, and a write names the one it loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    pub fn new(value: u64) -> Version {
        Version(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeSeq(u64);

impl TreeSeq {
    pub fn new(seq: u64) -> TreeSeq {
        TreeSeq(seq)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepId(Box<str>);

impl StepId {
    pub const MAX_CHARS: usize = 128;
    pub const FALLBACK: &str = "step";
    pub const SLUG_MAX_CHARS: usize = 40;

    // The ASCII letters and digits of a label, with one `-` for whatever stands between them; none where it has neither.
    pub fn slug(label: &str) -> Option<String> {
        let mut slug = String::new();
        for byte in label.bytes() {
            if slug.len() == StepId::SLUG_MAX_CHARS {
                break;
            }

            let after_separator = slug.is_empty() || slug.ends_with('-');
            match (byte.is_ascii_alphanumeric(), after_separator) {
                (true, _) => slug.push(char::from(byte.to_ascii_lowercase())),
                (false, false) => slug.push('-'),
                (false, true) => {}
            }
        }

        let slug = slug.trim_end_matches('-');
        (!slug.is_empty()).then(|| slug.to_owned())
    }

    pub fn derived(label: &str, ordinal: usize) -> StepId {
        let slug = StepId::slug(label);
        let base = slug.as_deref().unwrap_or(StepId::FALLBACK);
        if ordinal < 2 {
            return StepId(base.into());
        }

        StepId(format!("{base}-{ordinal}").into())
    }

    pub fn new(value: &str) -> Result<StepId, IdError> {
        let chars = value.chars().count();
        if !(1..=StepId::MAX_CHARS).contains(&chars) {
            return Err(IdError::Step {
                value: value.to_owned(),
                chars,
            });
        }

        Ok(StepId(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KindId(Box<str>);

impl KindId {
    pub const MAX_CHARS: usize = 128;

    pub fn new(value: &str) -> Result<KindId, IdError> {
        let chars = value.chars().count();
        if !(1..=KindId::MAX_CHARS).contains(&chars) {
            return Err(IdError::Kind {
                value: value.to_owned(),
                chars,
            });
        }

        Ok(KindId(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FracKey(Box<str>);

impl FracKey {
    pub const FIRST: &str = "a0";
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const SMALLEST_INTEGER: &str = "A00000000000000000000000000";

    pub fn new(value: &str) -> FracKey {
        FracKey(value.into())
    }

    pub fn after(last: Option<&FracKey>) -> FracKey {
        let Some(last) = last else {
            return FracKey::new(FracKey::FIRST);
        };
        let Some(integer) = last.integer() else {
            return FracKey::new(FracKey::FIRST);
        };
        let fraction = &last.as_str().as_bytes()[integer.len()..];
        let Some((&head, digits)) = integer.as_bytes().split_first() else {
            return FracKey::new(FracKey::FIRST);
        };

        if let Some(position) = digits.iter().rposition(|&digit| digit != b'z') {
            let raised = FracKey::DIGITS.iter().position(|&known| known == digits[position]);
            let mut next_digits = digits.to_vec();
            next_digits[position] = FracKey::DIGITS[raised.unwrap_or(0) + 1];
            next_digits[position + 1..].fill(b'0');
            let next_key = [&[head], next_digits.as_slice()].concat();
            return FracKey(next_key.into_iter().map(char::from).collect());
        }

        let zeros = vec![b'0'; digits.len()];
        let next_key = match head {
            b'Z' => return FracKey::new(FracKey::FIRST),
            b'z' => {
                let top_digits = fraction.iter().take_while(|&&digit| digit == b'z').count();
                let below = fraction
                    .get(top_digits)
                    .and_then(|&digit| FracKey::DIGITS.iter().position(|&known| known == digit));
                let middle = (below.unwrap_or(0) + FracKey::DIGITS.len()).div_ceil(2);
                [
                    integer.as_bytes(),
                    &fraction[..top_digits],
                    &[FracKey::DIGITS[middle]],
                ]
                .concat()
            }
            b'a'..=b'y' => [&[head + 1], zeros.as_slice(), b"0"].concat(),
            b'A'..=b'Y' => [&[head + 1], &zeros[1..]].concat(),
            _ => unreachable!("an order key's integer starts with a letter"),
        };

        FracKey(next_key.into_iter().map(char::from).collect())
    }

    pub fn integer(&self) -> Option<&str> {
        let base62 = self.0.bytes().all(|byte| FracKey::DIGITS.contains(&byte));
        if !base62 || &*self.0 == FracKey::SMALLEST_INTEGER {
            return None;
        }

        let head = *self.0.as_bytes().first()?;
        let integer_length = match head {
            b'a'..=b'z' => usize::from(head - b'a') + 2,
            b'A'..=b'Z' => usize::from(b'Z' - head) + 2,
            _ => return None,
        };
        let (integer, fraction) = self.0.split_at_checked(integer_length)?;
        if fraction.ends_with('0') {
            return None;
        }

        Some(integer)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_id_takes_only_the_registry_pattern() {
        let refused = [
            "t_0123456789ABCDEF",
            "t_0123456789abcde",
            "t_0123456789abcdef0",
            "0123456789abcdef",
            "t_0123456789abcdeg",
        ]
        .map(|value| TreeId::new(value).map_err(|error| error.to_string()));

        assert_eq!(
            TreeId::new("t_0123456789abcdef").map(TreeId::text),
            Ok("t_0123456789abcdef".to_owned())
        );
        assert_eq!(
            refused,
            [
                Err(r#"a tree id is t_ and 16 lowercase hex digits, and "t_0123456789ABCDEF" is not"#.to_owned()),
                Err(r#"a tree id is t_ and 16 lowercase hex digits, and "t_0123456789abcde" is not"#.to_owned()),
                Err(r#"a tree id is t_ and 16 lowercase hex digits, and "t_0123456789abcdef0" is not"#.to_owned()),
                Err(r#"a tree id is t_ and 16 lowercase hex digits, and "0123456789abcdef" is not"#.to_owned()),
                Err(r#"a tree id is t_ and 16 lowercase hex digits, and "t_0123456789abcdeg" is not"#.to_owned()),
            ]
        );
    }

    #[test]
    fn an_agent_id_takes_1_to_64_letters_digits_and_marks() {
        let ids = [
            "7",
            "laptop-1_A",
            &"a".repeat(64),
            "",
            &"a".repeat(65),
            "big laptop",
            "é",
        ]
        .map(|value| {
            AgentId::new(value).map(|id| id.as_str().len()).map_err(|error| error.to_string())
        });

        let refused = |value: &str| {
            Err(format!(
                "an agent id is 1 to 64 of A-Z, a-z, 0-9, _ and -, and {value:?} is not"
            ))
        };
        assert_eq!(
            ids,
            [
                Ok(1),
                Ok(10),
                Ok(64),
                refused(""),
                refused(&"a".repeat(65)),
                refused("big laptop"),
                refused("é"),
            ]
        );
    }

    #[test]
    fn folder_and_coach_ids_take_only_their_registry_patterns() {
        let folders = [
            "f_00000000000000a1",
            "f_00000000000000A1",
            "t_00000000000000a1",
        ]
        .map(|value| FolderId::new(value).map(FolderId::text).map_err(|error| error.to_string()));
        let threads = ["thread-1_A", "short-1", &"a".repeat(65), "with space"].map(|value| {
            ThreadId::new(value).map(|id| id.as_str().to_owned()).map_err(|error| error.to_string())
        });

        assert_eq!(
            folders,
            [
                Ok("f_00000000000000a1".to_owned()),
                Err(r#"a folder id is f_ and 16 lowercase hex digits, and "f_00000000000000A1" is not"#.to_owned()),
                Err(r#"a folder id is f_ and 16 lowercase hex digits, and "t_00000000000000a1" is not"#.to_owned()),
            ]
        );
        assert_eq!(
            threads,
            [
                Ok("thread-1_A".to_owned()),
                Err(r#"a conversation id is 8 to 64 of A-Z, a-z, 0-9, _ and -, and "short-1" is not"#.to_owned()),
                Err(format!(
                    "a conversation id is 8 to 64 of A-Z, a-z, 0-9, _ and -, and {:?} is not",
                    "a".repeat(65)
                )),
                Err(r#"a conversation id is 8 to 64 of A-Z, a-z, 0-9, _ and -, and "with space" is not"#.to_owned()),
            ]
        );
    }

    #[test]
    fn a_request_names_the_ids_it_mints_and_a_draw_is_its_trees_id_and_seeds_the_rest() {
        let caller = AccountId::new("John Doe");
        let request = RequestId::new("req-1").unwrap();
        let entropy = Entropy::new([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        let source = TreeId::new("t_0000000000000001").unwrap();
        let requested = IdSeed::new(&caller, Some(&request), entropy);
        let random = IdSeed::new(&caller, None, entropy);

        let minted = [
            requested.tree().text(),
            requested.copy(source).text(),
            random.tree().text(),
            random.copy(source).text(),
        ];
        let folders = [requested.folder(0), requested.folder(1)].map(FolderId::text);

        assert_eq!(
            minted,
            [
                "t_70d118f439e6708f",
                "t_94ab180749bd289a",
                "t_08090a0b0c0d0e0f",
                "t_09d5b92bfcb3a117"
            ]
        );
        assert_eq!(folders, ["f_ec71b73708aec3bb", "f_d22d9f390ee6beca"]);
    }

    #[test]
    fn a_request_id_holds_1_to_128_characters_and_never_names_a_part_or_a_nul() {
        let too_long = "é".repeat(129);
        let refused = ["", too_long.as_str(), "req#1", "req\u{0}1"]
            .map(|value| RequestId::new(value).map_err(|error| error.to_string()));

        assert_eq!(
            RequestId::new(&"é".repeat(128)).map(|id| id.as_str().chars().count()),
            Ok(128)
        );
        assert_eq!(
            refused,
            [
                Err(r#"argument "requestId" must be a non-empty string, got """#.to_owned()),
                Err("requestId is 129 characters, 1 over the 128 cap".to_owned()),
                Err(
                    r##"requestId must not contain "#" — send any other id of your choosing"##
                        .to_owned()
                ),
                Err(
                    "requestId must not contain U+0000 — send any other id of your choosing"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn step_id_counts_characters_not_bytes() {
        let longest = "é".repeat(128);
        let too_long = "é".repeat(129);

        assert_eq!(
            StepId::new(&longest).map(|id| id.as_str().chars().count()),
            Ok(128)
        );
        assert_eq!(
            StepId::new("").map_err(|error| error.to_string()),
            Err(r#"a step id holds 1 to 128 characters, and "" holds 0"#.to_owned())
        );
        assert_eq!(
            KindId::new(&too_long).map_err(|error| error.to_string()),
            Err(format!(
                "a kind id holds 1 to 128 characters, and {too_long:?} holds 129"
            ))
        );
    }

    #[test]
    fn tree_ids_order_as_their_text() {
        let mut texts = vec![
            "t_0000000000000100",
            "t_000000000000000f",
            "t_00000000000000a0",
        ];
        let mut ids: Vec<TreeId> = texts.iter().map(|text| TreeId::new(text).unwrap()).collect();

        texts.sort();
        ids.sort();

        let id_texts: Vec<String> = ids.into_iter().map(TreeId::text).collect();

        assert_eq!(
            texts,
            [
                "t_000000000000000f",
                "t_00000000000000a0",
                "t_0000000000000100"
            ]
        );
        assert_eq!(id_texts, texts);
    }

    #[test]
    fn the_key_after_the_last_counts_up_and_no_valid_last_starts_at_the_first() {
        let after = |last: Option<&str>| {
            FracKey::after(last.map(FracKey::new).as_ref()).as_str().to_owned()
        };
        let top_integer = format!("z{}", "z".repeat(26));

        let keys = [
            None,
            Some("a0"),
            Some("az"),
            Some("b00"),
            Some("Zz"),
            Some("a10"),
            Some("a"),
        ]
        .map(after);
        let past_the_top = after(Some(&top_integer));

        assert_eq!(keys, ["a0", "a1", "b00", "b01", "a0", "a0", "a0"]);
        assert_eq!(past_the_top, format!("{top_integer}V"));
    }

    #[test]
    fn a_derived_step_id_joins_the_label_s_alphanumeric_runs_and_counts_its_ordinal() {
        let derived = [
            ("Big task!", 1),
            ("Big task!", 3),
            ("  --Small__task--", 1),
            ("日本語", 2),
        ]
        .map(|(label, ordinal)| StepId::derived(label, ordinal).as_str().to_owned());

        assert_eq!(derived, ["big-task", "big-task-3", "small-task", "step-2"]);
    }
}
