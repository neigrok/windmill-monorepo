use crate::folders::FolderName;

// A part of a written plan by the plan's own rules of text, which no locale and no library's idea of a blank or of a line changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlanText<'t>(&'t str);

impl<'t> PlanText<'t> {
    // The characters a file writes by their numbers, beside every blank.
    const ENTITIES: [char; 5] = ['&', '<', '>', '-', '['];
    // The two blanks that end no line of a text, and that no heading and no item holds.
    const SEPARATORS: [char; 2] = ['\u{2028}', '\u{2029}'];

    pub(crate) fn new(text: &'t str) -> PlanText<'t> {
        PlanText(text)
    }

    pub(crate) fn is_blank(character: char) -> bool {
        FolderName::BLANKS.contains(&character)
    }

    pub(crate) fn as_str(self) -> &'t str {
        self.0
    }

    pub(crate) fn chars(self) -> usize {
        self.0.chars().count()
    }

    pub(crate) fn trimmed(self) -> PlanText<'t> {
        PlanText(self.0.trim_matches(PlanText::is_blank))
    }

    pub(crate) fn holds_separator(self) -> bool {
        self.0.contains(PlanText::SEPARATORS)
    }

    pub(crate) fn clipped(self, max_chars: usize) -> String {
        self.0.chars().take(max_chars).collect()
    }

    // As two labels are compared, whatever their case.
    pub(crate) fn folded(self) -> String {
        self.trimmed().0.to_lowercase()
    }

    // Each `&#` with the number of a character a file writes so, and `;`, read as that character.
    pub(crate) fn with_entities_read(self) -> String {
        let mut read = String::with_capacity(self.0.len());
        let mut rest = self.0;
        while let Some(at) = rest.find("&#") {
            let (before, entity) = rest.split_at(at);
            read.push_str(before);

            match PlanText::entity(entity) {
                Some((character, after)) => {
                    read.push(character);
                    rest = after;
                }
                None => {
                    read.push('&');
                    rest = &entity[1..];
                }
            }
        }

        read.push_str(rest);
        read
    }

    // A name as the reading takes it back whole: what would end it or say something else is written by its number, and so are the blanks around it and a bracket that would begin a checkbox.
    pub(crate) fn as_name(self, also: &[char]) -> String {
        let trimmed = self.trimmed().0;
        let blanks = self.0.len() - self.0.trim_start_matches(PlanText::is_blank).len();
        let (before, after) = match trimmed.is_empty() {
            true => (self.0, ""),
            false => (&self.0[..blanks], &self.0[blanks + trimmed.len()..]),
        };

        let numbered = |blanks: &str| blanks.chars().map(PlanText::numbered).collect::<String>();
        let words = trimmed.chars().enumerate().map(|(place, character)| {
            let is_marked = matches!(character, '&' | '<' | '>' | '\r' | '\n')
                || PlanText::SEPARATORS.contains(&character)
                || also.contains(&character)
                || (place == 0 && character == '[');

            match is_marked {
                true => PlanText::numbered(character),
                false => character.to_string(),
            }
        });
        let words: String = words.collect();
        format!("{}{words}{}", numbered(before), numbered(after))
    }

    // A line of a text as a quote.
    pub(crate) fn as_quote(self) -> String {
        if self.0.is_empty() {
            return ">".to_owned();
        }

        format!(
            "> {}",
            self.with_numbered(|character| matches!(character, '&' | '\r' | '\n'))
        )
    }

    pub(crate) fn as_address(self) -> String {
        let is_marked =
            |character| matches!(character, '&' | '<' | '>') || PlanText::is_blank(character);

        format!("<{}>", self.with_numbered(is_marked))
    }

    fn with_numbered(self, is_marked: fn(char) -> bool) -> String {
        let written = self.0.chars().map(|character| match is_marked(character) {
            true => PlanText::numbered(character),
            false => character.to_string(),
        });

        written.collect()
    }

    fn numbered(character: char) -> String {
        format!("&#{};", u32::from(character))
    }

    fn entity(text: &str) -> Option<(char, &str)> {
        let numbered = text.strip_prefix("&#")?;
        let after = numbered.trim_start_matches(|digit: char| digit.is_ascii_digit());
        let number = &numbered[..numbered.len() - after.len()];
        let after = after.strip_prefix(';')?;

        let number = number.parse().ok().filter(|_| !number.starts_with('0'))?;
        let character = char::from_u32(number)?;

        let is_known = PlanText::is_blank(character) || PlanText::ENTITIES.contains(&character);
        is_known.then_some((character, after))
    }
}
