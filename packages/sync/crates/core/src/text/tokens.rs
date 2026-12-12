// A maximal run of whitespace (ECMAScript `\s`) or of non-whitespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<'a>(&'a str);

impl<'a> Token<'a> {
    pub fn new(text: &'a str) -> Self {
        Self(text)
    }

    // ECMAScript `\s`, which trimStart and trimEnd trim too, unlike char::is_whitespace's set.
    pub fn is_whitespace_char(character: char) -> bool {
        matches!(
            character,
            '\u{9}'..='\u{d}'
                | ' '
                | '\u{a0}'
                | '\u{1680}'
                | '\u{2000}'..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
        )
    }

    pub fn text(self) -> &'a str {
        self.0
    }

    pub fn is_whitespace(self) -> bool {
        self.0.starts_with(Self::is_whitespace_char)
    }
}

// A text and its tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens<'a> {
    text: &'a str,
    tokens: Vec<Token<'a>>,
}

impl<'a> Tokens<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut tokens = Vec::new();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let whitespace = Token::is_whitespace_char(first);
            let run_length = rest
                .find(|character| Token::is_whitespace_char(character) != whitespace)
                .unwrap_or(rest.len());

            let (token, after) = rest.split_at(run_length);
            tokens.push(Token::new(token));
            rest = after;
        }

        Self { text, tokens }
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    pub fn tokens(&self) -> &[Token<'a>] {
        &self.tokens
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    // `self` extends `other` when other's tokens are a prefix of its own.
    pub fn extends(&self, other: &Tokens<'a>) -> bool {
        self.tokens.starts_with(&other.tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_is_ecmascript_s_so_a_byte_order_mark_splits_and_a_next_line_does_not() {
        let tokens = Tokens::new("Big\u{feff}task\u{85}list \u{3000}done");

        let texts: Vec<&str> = tokens.tokens().iter().map(|token| token.text()).collect();

        assert_eq!(
            texts,
            ["Big", "\u{feff}", "task\u{85}list", " \u{3000}", "done"]
        );
    }
}
