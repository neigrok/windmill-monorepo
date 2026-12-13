use crate::text::script::{EditScript, Hunk, ScriptWork, Side};
use crate::text::tokens::{Token, Tokens};

// What a region emits: one side's text, or a conflict holding both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegionText {
    Side(String),
    Conflict(String),
}

impl RegionText {
    // `rtrim(head) + "\n\n" + ltrim(mine)`.
    pub fn conflict(head: &str, mine: &str) -> Self {
        let head = head.trim_end_matches(Token::is_whitespace_char);
        let mine = mine.trim_start_matches(Token::is_whitespace_char);
        Self::Conflict(format!("{head}\n\n{mine}"))
    }

    pub fn into_text(self) -> String {
        match self {
            Self::Side(text) | Self::Conflict(text) => text,
        }
    }
}

// Hunks of both sides whose base ranges overlap or touch.
pub struct Region<'h, 'a> {
    start: usize,
    end: usize,
    hunks: Vec<&'h Hunk<'a>>,
}

impl<'h, 'a> Region<'h, 'a> {
    pub(crate) fn new(hunk: &'h Hunk<'a>) -> Self {
        Self {
            start: hunk.start(),
            end: hunk.end(),
            hunks: vec![hunk],
        }
    }

    // Hunks arrive by base start, so a hunk touches the region when it starts by the region's end.
    pub fn touches(&self, hunk: &Hunk<'a>) -> bool {
        hunk.start() <= self.end
    }

    pub(crate) fn add(&mut self, hunk: &'h Hunk<'a>) {
        self.end = self.end.max(hunk.end());
        self.hunks.push(hunk);
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn hunks(&self, side: Side) -> impl Iterator<Item = &'h Hunk<'a>> + '_ {
        self.hunks.iter().copied().filter(move |hunk| hunk.side() == side)
    }

    // The region's base tokens with one side's hunks applied.
    pub fn side_text(&self, side: Side, base: &Tokens<'a>) -> String {
        let mut text = String::new();
        let mut position = self.start;
        for hunk in self.hunks(side) {
            let kept = &base.tokens()[position..hunk.start()];
            text.extend(kept.iter().chain(hunk.inserted()).map(|token| token.text()));
            position = hunk.end();
        }

        let rest = &base.tokens()[position..self.end];
        text.extend(rest.iter().map(|token| token.text()));
        text
    }

    pub fn merged(&self, base: &Tokens<'a>) -> RegionText {
        let head = self.side_text(Side::Head, base);
        let mine = self.side_text(Side::Mine, base);
        if self.hunks(Side::Mine).next().is_none() {
            return RegionText::Side(head);
        }

        if self.hunks(Side::Head).next().is_none() {
            return RegionText::Side(mine);
        }

        if head == mine {
            return RegionText::Side(head);
        }

        let head_blank = self.hunks(Side::Head).all(|hunk| hunk.is_whitespace_only(base));
        let mine_blank = self.hunks(Side::Mine).all(|hunk| hunk.is_whitespace_only(base));
        if head_blank && mine_blank {
            return RegionText::Side(head);
        }

        if head_blank {
            return RegionText::Side(mine);
        }

        if mine_blank {
            return RegionText::Side(head);
        }

        if head.is_empty() {
            return RegionText::Side(mine);
        }

        if mine.is_empty() {
            return RegionText::Side(head);
        }

        RegionText::conflict(&head, &mine)
    }
}

// diff3(base, head, mine). Past MERGE_WORK_CELLS no script is traced and the whole text is one conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Diff3 {
    Regions { text: String, conflict: bool },
    WholeConflict { text: String },
}

impl Diff3 {
    pub fn new(base: &Tokens<'_>, head: &Tokens<'_>, mine: &Tokens<'_>) -> Self {
        let head_work = ScriptWork::new(base, head);
        let mine_work = ScriptWork::new(base, mine);
        let (Ok(head_work), Ok(mine_work)) = (head_work, mine_work) else {
            let text = RegionText::conflict(head.text(), mine.text()).into_text();
            return Self::WholeConflict { text };
        };

        let mut hunks = EditScript::new(head_work).hunks(Side::Head);
        hunks.extend(EditScript::new(mine_work).hunks(Side::Mine));
        hunks.sort_by_key(|hunk| (hunk.start(), hunk.end(), hunk.side()));

        let mut regions: Vec<Region<'_, '_>> = Vec::new();
        for hunk in &hunks {
            match regions.last_mut() {
                Some(region) if region.touches(hunk) => region.add(hunk),
                Some(_) | None => regions.push(Region::new(hunk)),
            }
        }

        let mut text = String::new();
        let mut conflict = false;
        let mut position = 0;
        for region in &regions {
            let between = &base.tokens()[position..region.start()];
            text.extend(between.iter().map(|token| token.text()));
            position = region.end();

            match region.merged(base) {
                RegionText::Side(chosen) => text.push_str(&chosen),
                RegionText::Conflict(both) => {
                    text.push_str(&both);
                    conflict = true;
                }
            }
        }

        let after = &base.tokens()[position..];
        text.extend(after.iter().map(|token| token.text()));
        Self::Regions { text, conflict }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Regions { text, .. } | Self::WholeConflict { text } => text,
        }
    }

    pub fn into_text(self) -> String {
        match self {
            Self::Regions { text, .. } | Self::WholeConflict { text } => text,
        }
    }

    pub fn conflict(&self) -> bool {
        match self {
            Self::Regions { conflict, .. } => *conflict,
            Self::WholeConflict { .. } => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::ScriptError;

    #[test]
    fn hunks_apart_on_one_side_merge_around_the_other_sides_edit() {
        let base = Tokens::new("Original task for John Doe");
        let head = Tokens::new("Renamed task for Jane Doe");
        let mine = Tokens::new("Original job for John Doe");

        let diff3 = Diff3::new(&base, &head, &mine);

        assert_eq!(
            diff3,
            Diff3::Regions {
                text: "Renamed job for Jane Doe".into(),
                conflict: false,
            }
        );
    }

    #[test]
    fn a_hunk_that_deletes_a_word_is_not_whitespace_only_though_it_inserts_whitespace() {
        let base = Tokens::new("Big task list");
        let head = Tokens::new("Big  list");
        let mine = Tokens::new("Big small list");

        let diff3 = Diff3::new(&base, &head, &mine);

        assert_eq!(
            diff3,
            Diff3::Regions {
                text: "Big\n\nsmall list".into(),
                conflict: true,
            }
        );
    }

    #[test]
    fn a_conflict_trims_whitespace_as_ecmascript_does_the_byte_order_mark_but_not_next_line() {
        let base = Tokens::new("Big task");
        let head = Tokens::new("Big job\u{feff}");
        let mine = Tokens::new("Big \u{85}work");

        let diff3 = Diff3::new(&base, &head, &mine);

        assert_eq!(
            diff3,
            Diff3::Regions {
                text: "Big job\n\n\u{85}work".into(),
                conflict: true,
            }
        );
    }

    #[test]
    fn past_merge_work_cells_no_script_is_computed_and_the_whole_text_is_one_conflict() {
        let within = "a ".repeat(1_023) + "a";
        let past = "a ".repeat(1_024);
        let past_head = format!("{past}head  ");
        let within_tokens = Tokens::new(&within);
        let past_tokens = Tokens::new(&past);

        let exact = ScriptWork::new(&within_tokens, &within_tokens).map(|_| ());
        let refused = ScriptWork::new(&past_tokens, &past_tokens).map(|_| ());
        let diff3 = Diff3::new(
            &past_tokens,
            &Tokens::new(&past_head),
            &Tokens::new("  mine"),
        );

        assert_eq!(exact, Ok(()));
        assert_eq!(
            refused,
            Err(ScriptError::OverWorkBound {
                cells: 4_198_401,
                max: 4_194_304,
            })
        );
        assert_eq!(
            diff3,
            Diff3::WholeConflict {
                text: format!("{past}head\n\nmine"),
            }
        );
    }
}
