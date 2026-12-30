// Where the words looked for stand in a step's description, as one line that begins shortly before them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundLine {
    before: String,
    found: String,
    after: String,
}

impl FoundLine {
    // How much of the description leads up to the words, so that they stand in sight.
    const LEADS_UP: usize = 24;
    // More than a line has room for on any screen.
    const TRAILS: usize = 200;
    const CUT: char = '…';

    // The words come in small letters. None where the description does not hold them.
    pub fn new(description: &str, words: &str) -> Option<FoundLine> {
        let lowered = description.to_lowercase();
        let mut sources = Vec::with_capacity(lowered.len());
        for (start, letter) in description.char_indices() {
            let end = start + letter.len_utf8();
            let bytes: usize = letter.to_lowercase().map(char::len_utf8).sum();
            sources.resize(sources.len() + bytes, (start, end));
        }

        let at = lowered.find(words)?;
        let (start, _) = *sources.get(at)?;
        let (_, end) = *sources.get(at + words.len().checked_sub(1)?)?;

        Some(FoundLine {
            before: FoundLine::led_up(description.get(..start)?),
            found: FoundLine::one_line(description.get(start..end)?),
            after: FoundLine::trailed(description.get(end..)?),
        })
    }

    pub fn before(&self) -> &str {
        &self.before
    }

    pub fn found(&self) -> &str {
        &self.found
    }

    pub fn after(&self) -> &str {
        &self.after
    }

    // From the first whole word that is near enough, or from within a longer one.
    fn led_up(before: &str) -> String {
        let far = before.char_indices().rev().nth(FoundLine::LEADS_UP);
        if far.is_none() {
            return FoundLine::one_line(before);
        }

        let near = before.char_indices().rev().nth(FoundLine::LEADS_UP - 1);
        let near = near.map_or("", |(start, _)| before.split_at(start).1);
        let whole = near.split_once(char::is_whitespace).map_or(near, |(_, whole)| whole);
        format!("{}{}", FoundLine::CUT, FoundLine::one_line(whole))
    }

    fn trailed(after: &str) -> String {
        match after.char_indices().nth(FoundLine::TRAILS) {
            Some((end, _)) => {
                let near = after.split_at(end).0;
                format!("{}{}", FoundLine::one_line(near), FoundLine::CUT)
            }
            None => FoundLine::one_line(after),
        }
    }

    fn one_line(words: &str) -> String {
        words.replace(['\n', '\r'], " ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(description: &str, words: &str) -> Option<[String; 3]> {
        let line = FoundLine::new(description, words)?;
        Some([line.before, line.found, line.after])
    }

    fn line(parts: [&str; 3]) -> Option<[String; 3]> {
        Some(parts.map(str::to_owned))
    }

    #[test]
    fn a_line_begins_with_a_whole_word_shortly_before_what_was_found() {
        let near = parts("Read the BIG\nbook", "big");
        assert_eq!(near, line(["Read the ", "BIG", " book"]));

        let far = parts("Go to the library first and read the big book", "big");
        assert_eq!(far, line(["…first and read the ", "big", " book"]));

        let long_word = format!("{}big", "a".repeat(30));
        let cut = format!("…{}", "a".repeat(24));
        assert_eq!(parts(&long_word, "big"), line([&cut, "big", ""]));
    }

    #[test]
    fn what_follows_is_cut_where_no_screen_has_room_for_it() {
        let after = "b".repeat(201);
        let cut = format!("{}…", "b".repeat(200));

        assert_eq!(parts(&format!("a{after}"), "a"), line(["", "a", &cut]));
        assert_eq!(
            parts(&format!("a{}", &after[1..]), "a"),
            line(["", "a", &after[1..]])
        );
    }

    #[test]
    fn words_are_found_where_small_letters_take_another_room_than_large_ones() {
        assert_eq!(parts("İİ Plan", "plan"), line(["İİ ", "Plan", ""]));
        assert_eq!(
            parts("ΟΔΟΣ ΜΟΥ", &"ΟΔΟΣ".to_lowercase()),
            line(["", "ΟΔΟΣ", " ΜΟΥ"])
        );
        assert_eq!(parts("Big task", "small"), None);
        assert_eq!(parts("Big task", ""), None);
    }
}
