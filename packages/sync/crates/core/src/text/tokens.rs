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

    // A text that holds no word.
    pub fn is_blank(text: &str) -> bool {
        text.chars().all(Self::is_whitespace_char)
    }

    pub fn text(self) -> &'a str {
        self.0
    }

    pub fn is_whitespace(self) -> bool {
        self.0.starts_with(Self::is_whitespace_char)
    }
}

// A text's tokens, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens<'a>(Vec<Token<'a>>);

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

        Self(tokens)
    }

    pub fn tokens(&self) -> &[Token<'a>] {
        &self.0
    }
}

// A text's words and the whitespace around them: gaps[k] stands before word k, the last one after the last word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words<'a> {
    words: Vec<&'a str>,
    gaps: Vec<&'a str>,
}

impl<'a> Words<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut words = Vec::new();
        let mut gaps = Vec::new();
        let mut gap = "";
        for token in Tokens::new(text).tokens() {
            if token.is_whitespace() {
                gap = token.text();
                continue;
            }

            words.push(token.text());
            gaps.push(gap);
            gap = "";
        }

        gaps.push(gap);
        Self { words, gaps }
    }

    pub fn words(&self) -> &[&'a str] {
        &self.words
    }

    // The whitespace the text opens with, all of it where it has no word.
    pub fn leading(&self) -> &'a str {
        self.gaps[0]
    }

    pub fn trailing(&self) -> &'a str {
        self.gaps[self.words.len()]
    }

    // The whitespace between two words that are neighbours here; none where they are not, or one is not here.
    pub fn gap_between(&self, before: Option<usize>, after: Option<usize>) -> Option<&'a str> {
        let after = after.filter(|after| before.is_some_and(|before| before + 1 == *after))?;
        Some(self.gaps[after])
    }

    // The whitespace before a word that does not open the text.
    pub fn gap_before(&self, word: Option<usize>) -> Option<&'a str> {
        let word = word.filter(|word| *word > 0)?;
        Some(self.gaps[word])
    }

    // The whitespace after a word that does not close the text.
    pub fn gap_after(&self, word: Option<usize>) -> Option<&'a str> {
        let next = word.map(|word| word + 1).filter(|next| *next < self.words.len())?;
        Some(self.gaps[next])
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
