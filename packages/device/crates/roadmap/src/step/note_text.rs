use product_roadmap::values::Links;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    Bold,
    Italic,
}

// A stretch of one line that is set in one way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRun {
    text: String,
    emphasis: Option<Emphasis>,
    link: Option<String>,
}

impl NoteRun {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn emphasis(&self) -> Option<Emphasis> {
        self.emphasis
    }

    // The address its words open, or none where they open nothing.
    pub fn opens(&self) -> Option<&str> {
        self.link.as_deref().and_then(Links::shown_url)
    }

    // The first mark from the left is taken, a link before bold before italic. The words inside bold or italic are read again for links.
    fn read(line: &str, emphasis: Option<Emphasis>) -> Vec<NoteRun> {
        let plain = |text: String| NoteRun {
            text,
            emphasis,
            link: None,
        };

        let mut runs = Vec::new();
        let mut words = String::new();
        let mut rest = line;
        while let Some(first) = rest.chars().next() {
            let marked = NoteRun::link(rest, emphasis)
                .or_else(|| NoteRun::emphasised(rest, "**", Emphasis::Bold))
                .or_else(|| NoteRun::emphasised(rest, "*", Emphasis::Italic));
            let Some((taken, left)) = marked else {
                words.push(first);
                rest = rest.strip_prefix(first).unwrap_or_default();
                continue;
            };

            if !words.is_empty() {
                runs.push(plain(std::mem::take(&mut words)));
            }
            runs.extend(taken);
            rest = left;
        }

        if !words.is_empty() {
            runs.push(plain(words));
        }
        runs
    }

    // [words](address), whose address holds no blank.
    fn link(rest: &str, emphasis: Option<Emphasis>) -> Option<(Vec<NoteRun>, &str)> {
        let (words, after) = rest.strip_prefix('[')?.split_once(']')?;
        let (address, left) = after.strip_prefix('(')?.split_once(')')?;
        if words.is_empty() || address.is_empty() || address.contains(NoteLine::is_blank) {
            return None;
        }

        let link = NoteRun {
            text: words.to_owned(),
            emphasis,
            link: Some(address.to_owned()),
        };
        Some((vec![link], left))
    }

    // Words between two marks, which hold no asterisk of their own.
    fn emphasised<'a>(
        rest: &'a str,
        mark: &str,
        emphasis: Emphasis,
    ) -> Option<(Vec<NoteRun>, &'a str)> {
        let marked = rest.strip_prefix(mark)?;
        let (words, after) = marked.split_at_checked(marked.find('*')?)?;
        if words.is_empty() {
            return None;
        }

        Some((
            NoteRun::read(words, Some(emphasis)),
            after.strip_prefix(mark)?,
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteLine(Vec<NoteRun>);

impl NoteLine {
    pub fn runs(&self) -> &[NoteRun] {
        &self.0
    }

    // What the web's patterns take for a blank.
    fn is_blank(letter: char) -> bool {
        (letter.is_whitespace() && letter != '\u{85}') || letter == '\u{feff}'
    }

    // The words of an item of a list: blanks, a dash, at least one blank, and then the item.
    fn item(line: &str) -> Option<&str> {
        let after = line.trim_start_matches(NoteLine::is_blank).strip_prefix('-')?;
        let words = after.trim_start_matches(NoteLine::is_blank);
        let ends = words.contains(['\n', '\r', '\u{2028}', '\u{2029}']);

        (words.len() < after.len() && !ends).then_some(words)
    }
}

// Lines that stand together: a paragraph, or a list of items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteBlock {
    is_list: bool,
    lines: Vec<NoteLine>,
}

impl NoteBlock {
    pub fn is_list(&self) -> bool {
        self.is_list
    }

    pub fn lines(&self) -> &[NoteLine] {
        &self.lines
    }

    // A note as its page reads it, in the marks that the web writes: a blank line parts two paragraphs, and a list stands apart from the words around it.
    pub fn read(note: &str) -> Vec<NoteBlock> {
        let mut blocks: Vec<NoteBlock> = Vec::new();
        let mut is_open = false;

        for line in note.split('\n') {
            let item = NoteLine::item(line);
            if item.is_none() && line.chars().all(NoteLine::is_blank) {
                is_open = false;
                continue;
            }

            let read = NoteLine(NoteRun::read(item.unwrap_or(line), None));
            let is_list = item.is_some();
            match blocks.last_mut().filter(|block| is_open && block.is_list == is_list) {
                Some(block) => block.lines.push(read),
                None => blocks.push(NoteBlock {
                    is_list,
                    lines: vec![read],
                }),
            }
            is_open = true;
        }
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(runs: &[NoteRun]) -> String {
        let runs = runs.iter().map(|run| {
            let words = match &run.link {
                Some(link) => format!("{{{}→{link}}}", run.text),
                None => run.text.clone(),
            };
            match run.emphasis {
                Some(Emphasis::Bold) => format!("<{words}>"),
                Some(Emphasis::Italic) => format!("/{words}/"),
                None => words,
            }
        });

        runs.collect::<Vec<String>>().join("|")
    }

    #[test]
    fn a_line_is_read_as_the_web_and_the_iphone_read_it() {
        let read = [
            ("Now **big task** then", "Now |<big task>| then"),
            ("*look* up, then **go**", "/look/| up, then |<go>"),
            (
                "**read [this](https://a.b/c) now**",
                "<read >|<{this→https://a.b/c}>|< now>",
            ),
            ("*a***b**", "/a/|<b>"),
            ("**a***b*", "<a>|/b/"),
            ("***a***", "*|<a>|*"),
            ("2 * 3 * 4", "2 |/ 3 /| 4"),
            ("**a*", "*|/a/"),
            ("a ** b", "a ** b"),
            ("[**t**](https://a.b)", "{**t**→https://a.b}"),
            ("[a[b](https://a.b)", "{a[b→https://a.b}"),
            (
                "[] (x) [a] (b) [a](b c) [a]()",
                "[] (x) [a] (b) [a](b c) [a]()",
            ),
            ("[x](javascript:alert(1))", "{x→javascript:alert(1}|)"),
            ("", ""),
        ];

        for (line, expected) in read {
            assert_eq!(told(&NoteRun::read(line, None)), expected, "{line}");
        }
    }

    #[test]
    fn an_item_begins_with_a_dash_and_a_blank() {
        let lines = [
            "- early",
            "  -   early",
            "-early",
            "- ",
            "-",
            "so - early",
            "-\tearly",
            "- early\r",
            "\u{a0}- early",
        ];

        let items = lines.map(NoteLine::item);

        let early = Some("early");
        assert_eq!(
            items,
            [early, early, None, Some(""), None, None, early, None, early]
        );
    }

    #[test]
    fn a_note_is_read_in_paragraphs_and_lists_and_opens_only_what_a_page_opens() {
        let note = "First *line*\nSecond line\n\n\n- one\n-  see [it](https://example.org)\nThen [go](javascript:1)";

        let blocks = NoteBlock::read(note);

        let told: Vec<(bool, Vec<String>)> = blocks
            .iter()
            .map(|block| {
                (
                    block.is_list(),
                    block.lines().iter().map(|line| told(line.runs())).collect(),
                )
            })
            .collect();
        let expected = [
            (
                false,
                vec!["First |/line/".to_owned(), "Second line".to_owned()],
            ),
            (
                true,
                vec!["one".to_owned(), "see |{it→https://example.org}".to_owned()],
            ),
            (false, vec!["Then |{go→javascript:1}".to_owned()]),
        ];
        assert_eq!(told, expected);

        let runs = blocks.iter().flat_map(NoteBlock::lines).flat_map(NoteLine::runs);
        let opened: Vec<&str> = runs.filter_map(NoteRun::opens).collect();
        assert_eq!(opened, ["https://example.org"]);
        assert_eq!(NoteBlock::read(" \n\n"), []);
    }
}
