use crate::errors::IdError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeId(u64);

impl TreeId {
    pub fn new(value: &str) -> Result<TreeId, IdError> {
        let malformed = || IdError::Tree(value.to_owned());
        let Some(digits) = value.strip_prefix("t_") else {
            return Err(malformed());
        };

        let lower_hex = digits.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
        if digits.len() != 16 || !lower_hex {
            return Err(malformed());
        }

        u64::from_str_radix(digits, 16).map(TreeId).map_err(|_| malformed())
    }

    pub fn text(self) -> String {
        format!("t_{:016x}", self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepId(Box<str>);

impl StepId {
    pub const MAX_CHARS: usize = 128;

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
    pub fn new(value: &str) -> FracKey {
        FracKey(value.into())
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
}
