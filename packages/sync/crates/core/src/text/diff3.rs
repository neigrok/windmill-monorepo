use crate::text::edit::{Edit, Hunk, Side};
use crate::text::tokens::Words;

// Hunks that contend for one place: they share a base word, lie inside one another or put words in at one point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    start: usize,
    end: usize,
    hunks: Vec<Hunk>,
}

impl Place {
    pub fn new(hunk: Hunk) -> Self {
        Self {
            start: hunk.base().start,
            end: hunk.base().end,
            hunks: vec![hunk],
        }
    }

    // Both sides' hunks by their base range, head's first, those that contend for one place together.
    pub fn find_all(mut hunks: Vec<Hunk>) -> Vec<Place> {
        hunks.sort_by_key(|hunk| (hunk.base().start, hunk.base().end, hunk.side()));

        let mut places: Vec<Place> = Vec::new();
        for hunk in hunks {
            let base = hunk.base();
            match places.last_mut() {
                Some(place) if base.start < place.end || base.end == place.start => {
                    place.end = place.end.max(base.end);
                    place.hunks.push(hunk);
                }
                Some(_) | None => places.push(Place::new(hunk)),
            }
        }
        places
    }

    // The words one side puts in there, each by its index in that side's text.
    pub fn put(&self, side: Side, edit: &Edit<'_>) -> Vec<usize> {
        let hunks = self.hunks.iter().filter(|hunk| hunk.side() == side);
        hunks.flat_map(|hunk| edit.put(hunk)).collect()
    }
}

// A word of the result, by its index in each text that has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergedWord {
    base: Option<usize>,
    head: Option<usize>,
    mine: Option<usize>,
    // Mine's first word of a conflict, which an empty line sets apart from head's.
    is_apart: bool,
}

// The texts a result takes its words from, and the whitespace between them.
pub struct Texts<'t, 'a> {
    base: &'t Words<'a>,
    head: &'t Words<'a>,
    mine: &'t Words<'a>,
}

impl<'a> Texts<'_, 'a> {
    pub fn word(&self, word: &MergedWord) -> &'a str {
        let in_head = word.head.map(|index| self.head.words()[index]);
        let in_mine = word.mine.map(|index| self.mine.words()[index]);
        let Some(found) = in_head.or(in_mine) else {
            unreachable!("a word of the result is head's or mine's");
        };
        found
    }

    // What stands between two neighbours of the result where they are neighbours, else beside one of them.
    pub fn gap(&self, before: &MergedWord, after: &MergedWord) -> &'a str {
        if after.is_apart {
            return "\n\n";
        }

        let in_base = self.base.gap_between(before.base, after.base);
        let in_head = self.head.gap_between(before.head, after.head);
        let in_mine = self.mine.gap_between(before.mine, after.mine);
        let gap = match (in_head, in_mine) {
            (Some(in_head), Some(in_mine)) if in_base == Some(in_head) => Some(in_mine),
            (Some(in_head), Some(_) | None) => Some(in_head),
            (None, Some(in_mine)) => Some(in_mine),
            (None, None) => self
                .head
                .gap_before(after.head)
                .or_else(|| self.mine.gap_before(after.mine))
                .or_else(|| self.head.gap_after(before.head))
                .or_else(|| self.mine.gap_after(before.mine)),
        };
        let Some(gap) = gap else {
            unreachable!("no word that closes its text stands before one that opens its own");
        };
        gap
    }

    // The whitespace at an end of the result: mine's where head left the base's.
    pub fn end(&self, whitespace: fn(&Words<'a>) -> &'a str) -> &'a str {
        let in_head = whitespace(self.head);
        if in_head == whitespace(self.base) {
            return whitespace(self.mine);
        }
        in_head
    }
}

// diff3(base, head, mine): the base with both edits carried out, word by word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff3 {
    text: Box<str>,
    conflict: bool,
}

impl Diff3 {
    pub fn new(base: &str, head: &str, mine: &str) -> Self {
        let base = Words::new(base);
        let mut head = Edit::new(Side::Head, &base, head);
        let mut mine = Edit::new(Side::Mine, &base, mine);
        mine.tell_once(&mut head);
        head.tell_once(&mut mine);

        let mut standing = vec![MergedWord::default(); base.words().len()];
        for (position, word) in standing.iter_mut().enumerate() {
            word.base = Some(position);
        }
        for (position, index) in head.kept() {
            standing[position].head = Some(index);
        }
        for (position, index) in mine.kept() {
            standing[position].mine = Some(index);
        }

        let hunks = [head.hunks(), mine.hunks()].concat();
        let mut result: Vec<MergedWord> = Vec::new();
        let mut conflict = false;
        let mut position = 0;
        for place in Place::find_all(hunks) {
            result.extend(&standing[position..place.start]);
            position = place.end;

            let from_head = place.put(Side::Head, &head);
            let from_mine = place.put(Side::Mine, &mine);
            let is_contended = !from_head.is_empty() && !from_mine.is_empty();
            conflict |= is_contended;

            result.extend(from_head.into_iter().map(|index| MergedWord {
                head: Some(index),
                ..MergedWord::default()
            }));
            result.extend(
                from_mine.into_iter().enumerate().map(|(order, index)| MergedWord {
                    mine: Some(index),
                    is_apart: is_contended && order == 0,
                    ..MergedWord::default()
                }),
            );
        }
        result.extend(&standing[position..]);

        let texts = Texts {
            base: &base,
            head: head.words(),
            mine: mine.words(),
        };
        let mut text = String::from(texts.end(Words::leading));
        for (index, word) in result.iter().enumerate() {
            if index > 0 {
                text.push_str(texts.gap(&result[index - 1], word));
            }
            text.push_str(texts.word(word));
        }
        if !result.is_empty() {
            text.push_str(texts.end(Words::trailing));
        }

        Self {
            text: text.into(),
            conflict,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn conflict(&self) -> bool {
        self.conflict
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_edits_are_carried_out_and_a_deleted_page_keeps_only_what_the_delete_never_saw() {
        let base = "Had tea. Read.";
        let edited = "Had late tea. Read.\n\nWalked.";

        let merged =
            [("Had tea. Slept.", edited), ("", edited), (edited, "")].map(|(head, mine)| {
                let diff3 = Diff3::new(base, head, mine);
                (diff3.text().to_string(), diff3.conflict())
            });

        assert_eq!(
            merged,
            [
                ("Had late tea. Slept.\n\nWalked.".to_string(), false),
                ("late\n\nWalked.".to_string(), false),
                ("late\n\nWalked.".to_string(), false),
            ]
        );
    }

    #[test]
    fn a_write_merged_again_over_its_own_result_changes_nothing() {
        let base = "Had tea.";
        let mine = "Had tea. Walked home.";

        let first = Diff3::new(base, "Read. Had tea.", mine);
        let again = Diff3::new(base, first.text(), mine);

        assert_eq!(first.text(), "Read. Had tea. Walked home.");
        assert_eq!(again, first);
    }

    #[test]
    fn a_conflict_holds_both_sides_apart_and_trims_whitespace_as_ecmascript_does() {
        let merged = Diff3::new("Big task", "Big job\u{feff}", "Big \u{85}work");

        assert_eq!(merged.text(), "Big job\n\n\u{85}work\u{feff}");
        assert!(merged.conflict());
    }
}
