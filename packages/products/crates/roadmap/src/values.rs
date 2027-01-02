use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

use crate::errors::{AskError, LinksError, TextError};
use crate::records::Link;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BoundedText(Box<str>);

impl BoundedText {
    const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];

    pub(crate) fn new(text: &str, max_chars: usize) -> Result<BoundedText, TextError> {
        if text.contains('\0') {
            return Err(TextError::Nul);
        }

        let chars = text.chars().count();
        if chars > max_chars {
            return Err(TextError::TooLong { chars, max_chars });
        }

        Ok(BoundedText(text.into()))
    }

    // One that says something, without the white space around it.
    fn written(text: &str, max_chars: usize) -> Result<BoundedText, TextError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(TextError::Blank);
        }

        BoundedText::new(trimmed, max_chars)
    }

    fn is_blank(&self) -> bool {
        self.0.trim_matches(&BoundedText::BLANKS[..]).is_empty()
    }
}

// What tells two names apart: the name without JavaScript's blanks around it, its ASCII case folded.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NameKey(Box<str>);

impl NameKey {
    pub const BLANKS: [char; 25] = [
        '\u{0009}', '\u{000A}', '\u{000B}', '\u{000C}', '\u{000D}', '\u{0020}', '\u{00A0}',
        '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
        '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{2028}', '\u{2029}',
        '\u{202F}', '\u{205F}', '\u{3000}', '\u{FEFF}',
    ];

    pub fn new(name: &str) -> NameKey {
        NameKey(name.trim_matches(&NameKey::BLANKS[..]).to_ascii_lowercase().into())
    }

    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }
}

// What the connection an agent works through is named, such as `Claude Code`; one with no name is still an agent's.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentName(Box<str>);

impl AgentName {
    const UNNAMED: &str = "An agent";

    pub fn new(name: &str) -> AgentName {
        if name.trim().is_empty() {
            return AgentName(AgentName::UNNAMED.into());
        }

        AgentName(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The owner alone is told the name, so nothing that prints a value prints it.
impl fmt::Debug for AgentName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AgentName(..)")
    }
}

// What an owner reads one of their agents as, `windmill · Developer`, which its runner made; two may share one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLabel(BoundedText);

impl AgentLabel {
    pub const MAX_CHARS: usize = 60;

    pub fn new(text: &str) -> Result<AgentLabel, TextError> {
        let label = BoundedText::new(text, AgentLabel::MAX_CHARS)?;
        if NameKey::new(text).is_blank() {
            return Err(TextError::Blank);
        }

        Ok(AgentLabel(label))
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeTitle(BoundedText);

impl TreeTitle {
    pub const MAX_CHARS: usize = 200;

    pub fn new(text: &str) -> Result<TreeTitle, TextError> {
        BoundedText::new(text, TreeTitle::MAX_CHARS).map(TreeTitle)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }

    pub fn is_blank(&self) -> bool {
        self.0.is_blank()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuideText(BoundedText);

impl GuideText {
    pub const MAX_CHARS: usize = 5000;

    pub fn new(text: &str) -> Result<GuideText, TextError> {
        let guide = BoundedText::new(text, GuideText::MAX_CHARS)?;
        if guide.is_blank() {
            return BoundedText::new("", GuideText::MAX_CHARS).map(GuideText);
        }

        Ok(GuideText(guide))
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepLabel(BoundedText);

impl StepLabel {
    pub const MAX_CHARS: usize = 200;

    pub fn new(text: &str) -> Result<StepLabel, TextError> {
        BoundedText::new(text, StepLabel::MAX_CHARS).map(StepLabel)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepIcon(BoundedText);

impl StepIcon {
    pub const MAX_CHARS: usize = 64;

    pub fn new(text: &str) -> Result<StepIcon, TextError> {
        BoundedText::new(text, StepIcon::MAX_CHARS).map(StepIcon)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepDescription(BoundedText);

impl StepDescription {
    pub const MAX_CHARS: usize = 16000;
    pub const PARAGRAPH_BREAK: &str = "\n\n";

    pub fn new(text: &str) -> Result<StepDescription, TextError> {
        BoundedText::new(text, StepDescription::MAX_CHARS).map(StepDescription)
    }

    pub fn appended_to(&self, held: &str) -> Result<StepDescription, TextError> {
        if held.is_empty() {
            return Ok(self.clone());
        }

        StepDescription::new(&format!(
            "{held}{}{}",
            StepDescription::PARAGRAPH_BREAK,
            self.as_str()
        ))
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindLabel(BoundedText);

impl KindLabel {
    pub const MAX_CHARS: usize = 24;

    pub fn new(text: &str) -> Result<KindLabel, TextError> {
        BoundedText::new(text, KindLabel::MAX_CHARS).map(KindLabel)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindDescription(BoundedText);

impl KindDescription {
    pub const MAX_CHARS: usize = 80;

    pub fn new(text: &str) -> Result<KindDescription, TextError> {
        BoundedText::new(text, KindDescription::MAX_CHARS).map(KindDescription)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Links(Vec<Link>);

impl Links {
    pub const MAX_LINKS: usize = 32;
    pub const URL_MAX_CHARS: usize = 2048;
    pub const LABEL_MAX_CHARS: usize = 200;
    pub const SCHEMES: [&str; 3] = ["http:", "https:", "mailto:"];
    pub const URL_BLANKS: &[char] = &[' ', '\t', '\n', '\u{c}', '\r'];

    pub fn new(links: Vec<Link>) -> Result<Links, LinksError> {
        if links.len() > Links::MAX_LINKS {
            return Err(LinksError::TooMany {
                links: links.len(),
                max_links: Links::MAX_LINKS,
            });
        }

        for (index, link) in links.iter().enumerate() {
            BoundedText::new(link.url(), Links::URL_MAX_CHARS)
                .map_err(|error| LinksError::Url { index, error })?;
            BoundedText::new(link.label(), Links::LABEL_MAX_CHARS)
                .map_err(|error| LinksError::Label { index, error })?;
        }

        Ok(Links(links))
    }

    pub fn shown_url(url: &str) -> Option<&str> {
        let trimmed = url.trim_matches(Links::URL_BLANKS);
        let opens = Links::SCHEMES.iter().any(|scheme| {
            trimmed.get(..scheme.len()).is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        });

        opens.then_some(trimmed)
    }

    pub fn url_identity(url: &str) -> &str {
        Links::shown_url(url).unwrap_or(url)
    }

    pub fn shown(self, held: &[Link]) -> Result<Links, LinksError> {
        let mut shown = Vec::with_capacity(self.0.len());
        for (index, link) in self.0.into_iter().enumerate() {
            if held.iter().any(|kept| kept.url() == link.url()) {
                shown.push(link);
                continue;
            }

            let Some(url) = Links::shown_url(link.url()) else {
                return Err(LinksError::NotShown { index });
            };
            let url = url.to_owned();
            shown.push(link.with_url(url));
        }

        Ok(Links(shown))
    }

    pub fn added_to(self, held: &[Link]) -> Result<Links, LinksError> {
        let added = self.shown(held)?;

        let mut joined = held.to_vec();
        let mut sent_at: BTreeMap<String, usize> = BTreeMap::new();
        for (index, link) in added.0.into_iter().enumerate() {
            let sent_identity = Links::url_identity(link.url()).to_owned();
            match sent_at.entry(sent_identity.clone()) {
                Entry::Occupied(first) => {
                    return Err(LinksError::Repeated {
                        index,
                        first: *first.get(),
                    });
                }
                Entry::Vacant(vacant) => {
                    vacant.insert(index);
                }
            }

            let same = joined.iter().position(|kept| kept.url() == link.url()).or_else(|| {
                joined.iter().position(|kept| Links::url_identity(kept.url()) == sent_identity)
            });
            let Some(position) = same else {
                joined.push(link);
                continue;
            };

            let kept = joined.remove(position).with_url(link.url().to_owned());
            if link.label().is_empty() {
                joined.insert(position, kept);
                continue;
            }

            joined.insert(position, kept.with_label(link.label().to_owned()));
        }

        Links::new(joined)
    }

    pub fn links(&self) -> &[Link] {
        &self.0
    }
}

// The words of a subtask a person keeps beside a step, without the white space around them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtaskLabel(BoundedText);

impl SubtaskLabel {
    pub const MAX_CHARS: usize = 200;

    pub fn new(text: &str) -> Result<SubtaskLabel, TextError> {
        BoundedText::written(text, SubtaskLabel::MAX_CHARS).map(SubtaskLabel)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

// The address of a link a person keeps beside a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnLinkUrl(BoundedText);

impl OwnLinkUrl {
    pub const MAX_CHARS: usize = 2048;

    pub fn new(text: &str) -> Result<OwnLinkUrl, TextError> {
        BoundedText::written(text, OwnLinkUrl::MAX_CHARS).map(OwnLinkUrl)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

// Its title, which may be empty: the link then goes by its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnLinkTitle(BoundedText);

impl OwnLinkTitle {
    pub const MAX_CHARS: usize = 200;

    pub fn new(text: &str) -> Result<OwnLinkTitle, TextError> {
        BoundedText::new(text.trim(), OwnLinkTitle::MAX_CHARS).map(OwnLinkTitle)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

// A person's note on a step, which is none where it holds nothing but white space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepNoteText(BoundedText);

impl StepNoteText {
    pub const MAX_CHARS: usize = 16000;

    pub fn new(text: &str) -> Result<StepNoteText, TextError> {
        let note = if text.trim().is_empty() { "" } else { text };
        BoundedText::new(note, StepNoteText::MAX_CHARS).map(StepNoteText)
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

// How many items one page of a read holds: its default unless asked, else 1 up to the read's own most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageLimit(usize);

impl PageLimit {
    pub fn new(asked: Option<&str>, default: usize, most: usize) -> Result<PageLimit, AskError> {
        let Some(asked) = asked.filter(|asked| !asked.is_empty()) else {
            return Ok(PageLimit::unasked(default));
        };
        let refused = || AskError::Limit {
            got: asked.to_owned(),
            most,
        };

        let limit: usize = asked.parse().map_err(|_| refused())?;
        if limit == 0 || limit > most {
            return Err(refused());
        }

        Ok(PageLimit(limit))
    }

    // The limit a page takes where none is asked: its read's default.
    pub fn unasked(default: usize) -> PageLimit {
        PageLimit(default)
    }

    pub fn count(self) -> usize {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_limit_is_its_default_unasked_and_refused_outside_1_to_its_most() {
        let asked = [None, Some(""), Some("1"), Some("60")]
            .map(|asked| PageLimit::new(asked, 24, 60).map(PageLimit::count));
        let refused = [Some("0"), Some("61"), Some("-1"), Some("ten")]
            .map(|asked| PageLimit::new(asked, 24, 60).map_err(|error| error.to_string()));

        assert_eq!(asked, [Ok(24), Ok(24), Ok(1), Ok(60)]);
        assert_eq!(
            refused,
            [
                Err("limit must be a number between 1 and 60; got 0".to_owned()),
                Err("limit must be a number between 1 and 60; got 61".to_owned()),
                Err("limit must be a number between 1 and 60; got -1".to_owned()),
                Err("limit must be a number between 1 and 60; got ten".to_owned()),
            ]
        );
    }

    #[test]
    fn a_cap_counts_code_points_and_refuses_a_nul() {
        let longest = "é".repeat(200);
        let too_long = "é".repeat(201);

        assert_eq!(
            StepLabel::new(&longest).map(|label| label.as_str().chars().count()),
            Ok(200)
        );
        assert_eq!(
            StepLabel::new(&too_long),
            Err(TextError::TooLong {
                chars: 201,
                max_chars: 200
            })
        );
        assert_eq!(KindLabel::new("Big\0task"), Err(TextError::Nul));
        assert_eq!(
            KindDescription::new(&"a".repeat(81)),
            Err(TextError::TooLong {
                chars: 81,
                max_chars: 80
            })
        );
        assert_eq!(
            StepIcon::new("star").map(|icon| icon.as_str().to_owned()),
            Ok("star".to_owned())
        );
    }

    #[test]
    fn what_a_person_keeps_beside_a_step_says_something_or_is_none() {
        let label = SubtaskLabel::new(" Small task ").map(|label| label.as_str().to_owned());
        assert_eq!(label, Ok("Small task".to_owned()));
        assert_eq!(SubtaskLabel::new(" \n"), Err(TextError::Blank));
        assert_eq!(OwnLinkUrl::new(" "), Err(TextError::Blank));
        let titles = [" Its title ", " "]
            .map(|title| OwnLinkTitle::new(title).map(|title| title.as_str().to_owned()));
        assert_eq!(titles, [Ok("Its title".to_owned()), Ok(String::new())]);
        let notes = [" Its words\n", " \n"]
            .map(|note| StepNoteText::new(note).map(|note| note.as_str().to_owned()));
        assert_eq!(notes, [Ok(" Its words\n".to_owned()), Ok(String::new())]);
    }

    #[test]
    fn an_agent_is_read_as_1_to_60_characters_that_are_not_all_blank() {
        let longest = "é".repeat(60);
        let too_long = "é".repeat(61);

        let labels = [
            "windmill · Developer",
            &longest,
            &too_long,
            " \n",
            "\u{a0}\u{3000}",
            "Big\0laptop",
        ]
        .map(|text| AgentLabel::new(text).map(|label| label.as_str().chars().count()));

        assert_eq!(
            labels,
            [
                Ok(20),
                Ok(60),
                Err(TextError::TooLong {
                    chars: 61,
                    max_chars: 60
                }),
                Err(TextError::Blank),
                Err(TextError::Blank),
                Err(TextError::Nul),
            ]
        );
    }

    #[test]
    fn a_title_and_a_guide_count_code_points_and_on_blanks_alone_a_title_reads_blank_a_guide_cleared()
     {
        let wide_title = "学".repeat(200);
        let grins = "😀".repeat(5000);

        let titles = [
            wide_title.clone(),
            format!("{wide_title}学"),
            "x".repeat(40000),
        ]
        .map(|text| TreeTitle::new(&text).map(|title| title.as_str().chars().count()));
        let guides = [
            grins.clone(),
            format!("{grins}字"),
            "before\0after".to_owned(),
        ]
        .map(|text| GuideText::new(&text).map(|guide| guide.as_str().chars().count()));
        let blank_titles = [" \t\r\n", "\u{a0}", "", " Sail "]
            .map(|text| TreeTitle::new(text).map(|title| title.is_blank()));
        let blank_guides = [" \t\r\n", " Sail "]
            .map(|text| GuideText::new(text).map(|guide| guide.as_str().to_owned()));

        assert_eq!(
            titles,
            [
                Ok(200),
                Err(TextError::TooLong {
                    chars: 201,
                    max_chars: 200
                }),
                Err(TextError::TooLong {
                    chars: 40000,
                    max_chars: 200
                }),
            ]
        );
        assert_eq!(
            guides,
            [
                Ok(5000),
                Err(TextError::TooLong {
                    chars: 5001,
                    max_chars: 5000
                }),
                Err(TextError::Nul),
            ]
        );
        assert_eq!(blank_titles, [Ok(true), Ok(false), Ok(true), Ok(false)]);
        assert_eq!(blank_guides, [Ok("".to_owned()), Ok(" Sail ".to_owned())]);
    }

    #[test]
    fn an_appended_description_joins_after_a_blank_line_and_holds_the_cap_on_the_result() {
        let appended = StepDescription::new("Then the small task.").unwrap();
        let long = "a".repeat(15990);

        assert_eq!(
            appended.appended_to("").map(|description| description.as_str().to_owned()),
            Ok("Then the small task.".to_owned())
        );
        assert_eq!(
            appended
                .appended_to("First the big task.")
                .map(|description| description.as_str().to_owned()),
            Ok("First the big task.\n\nThen the small task.".to_owned())
        );
        assert_eq!(
            appended.appended_to(&long),
            Err(TextError::TooLong {
                chars: 16012,
                max_chars: 16000
            })
        );
    }

    #[test]
    fn links_refuse_a_long_url_by_index_and_more_than_the_cap() {
        let link = |url: &str| Link::new(url.to_owned(), "Docs".to_owned());
        let long_url = format!("https://example.com/{}", "a".repeat(2048));

        assert_eq!(
            Links::new(vec![link("https://example.com"), link(&long_url)]),
            Err(LinksError::Url {
                index: 1,
                error: TextError::TooLong {
                    chars: 2068,
                    max_chars: 2048
                }
            })
        );
        assert_eq!(
            Links::new(vec![link("https://example.com"); 33]),
            Err(LinksError::TooMany {
                links: 33,
                max_links: 32
            })
        );
    }

    #[test]
    fn a_url_is_shown_when_it_opens_on_the_web_or_in_mail() {
        let cases = [
            "https://example.com",
            "  HTTP://example.com\t",
            "mailto:john@example.com",
            "javascript:alert(1)",
            "example.com",
            " ",
            "https:",
        ];

        let shown = cases.map(Links::shown_url);

        assert_eq!(
            shown,
            [
                Some("https://example.com"),
                Some("HTTP://example.com"),
                Some("mailto:john@example.com"),
                None,
                None,
                None,
                Some("https:"),
            ]
        );
    }

    #[test]
    fn added_links_join_the_held_ones_by_trimmed_url_judge_only_new_urls_and_hold_the_cap() {
        let link = |url: &str, label: &str| Link::new(url.to_owned(), label.to_owned());
        let held = vec![
            link("https://big.example", "Big"),
            link("https://small.example", "Small"),
        ];
        let added = Links::new(vec![
            link(" https://small.example ", "Smaller"),
            link("https://last.example", ""),
            link("https://big.example", ""),
        ])
        .unwrap();
        let repeated = Links::new(vec![
            link("https://last.example", ""),
            link("https://last.example ", ""),
        ])
        .unwrap();
        let unshown = Links::new(vec![link("ftp://big.example", "")]).unwrap();
        let held_unshown = Links::new(vec![link("ftp://old.example", "Old")]).unwrap();
        let one_more = Links::new(vec![link("https://new.example", "")]).unwrap();
        let full = vec![link("https://big.example", ""); 32];

        let joined = added.added_to(&held).map(|links| links.links().to_vec());

        assert_eq!(
            joined,
            Ok(vec![
                link("https://big.example", "Big"),
                link("https://small.example", "Smaller"),
                link("https://last.example", ""),
            ])
        );
        assert_eq!(
            repeated.added_to(&held),
            Err(LinksError::Repeated { index: 1, first: 0 })
        );
        assert_eq!(unshown.shown(&[]), Err(LinksError::NotShown { index: 0 }));
        assert_eq!(
            held_unshown
                .shown(&[link("ftp://old.example", "")])
                .map(|links| links.links().to_vec()),
            Ok(vec![link("ftp://old.example", "Old")])
        );
        assert_eq!(
            one_more.added_to(&full),
            Err(LinksError::TooMany {
                links: 33,
                max_links: 32
            })
        );
    }
}
