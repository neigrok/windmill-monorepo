use std::collections::{BTreeSet, HashMap};
use std::fmt;

use crate::arithmetic::max;
use crate::roadmap::Roadmap;
use crate::text::is_white_space;
use crate::theme::{CAPTION_LINE_PX, CAPTION_TEXT_PX};

// A step's name as its caption shows it: one line or two, and the px they take without the caption's padding.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionText {
    lines: Vec<String>,
    width: f64,
    height: f64,
}

impl CaptionText {
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}

// How high a line of a caption is, and how wide its words may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionSize {
    line_px: f64,
    text_px: f64,
}

impl CaptionSize {
    // The web's, and everybody's whose text is not enlarged.
    pub const USUAL: CaptionSize = CaptionSize {
        line_px: CAPTION_LINE_PX,
        text_px: CAPTION_TEXT_PX,
    };

    pub fn new(line_px: f64, text_px: f64) -> CaptionSize {
        CaptionSize { line_px, text_px }
    }
}

// The names of a roadmap, wrapped for one text style: another font, or another size, starts from an empty value.
#[derive(Clone, Debug)]
pub struct CaptionTexts {
    size: CaptionSize,
    texts: HashMap<String, Option<CaptionText>>,
}

impl CaptionTexts {
    pub fn empty(size: CaptionSize) -> CaptionTexts {
        CaptionTexts {
            size,
            texts: HashMap::new(),
        }
    }

    // Wraps the names this value does not hold yet, and forgets those that no step has any more.
    pub fn wrap(mut self, roadmap: &Roadmap) -> Wrapping {
        let mut wrapped = CaptionTexts::empty(self.size);
        let mut unwrapped = BTreeSet::new();
        for step in roadmap.steps() {
            match self.texts.remove_entry(step.label()) {
                Some((label, text)) => {
                    wrapped.texts.insert(label, text);
                }
                None if wrapped.texts.contains_key(step.label()) => {}
                None => {
                    unwrapped.insert(step.label().to_owned());
                }
            }
        }

        Wrapping::new(wrapped, unwrapped, Widths::new(self.size.text_px))
    }

    // None for a blank name, which has no caption, and for a name never wrapped.
    pub fn text(&self, label: &str) -> Option<&CaptionText> {
        self.texts.get(label)?.as_ref()
    }
}

// Where the lines break depends on how wide the host's font draws a text, so the wrapping stops until it is told.
#[derive(Debug)]
pub enum Wrapping {
    Wrapped(CaptionTexts),
    Lacks(Lacks),
}

impl Wrapping {
    fn new(mut wrapped: CaptionTexts, unwrapped: BTreeSet<String>, widths: Widths) -> Wrapping {
        let mut texts = BTreeSet::new();
        let mut still_unwrapped = BTreeSet::new();
        for label in unwrapped {
            match widths.caption(&label, wrapped.size.line_px) {
                Ok(text) => {
                    wrapped.texts.insert(label, text);
                }
                Err(Unmeasured(text)) => {
                    texts.insert(text);
                    still_unwrapped.insert(label);
                }
            }
        }
        if texts.is_empty() {
            return Wrapping::Wrapped(wrapped);
        }

        Wrapping::Lacks(Lacks {
            texts: texts.into_iter().collect(),
            wrapped,
            unwrapped: still_unwrapped,
            widths,
        })
    }
}

// The texts whose width decides how the wrapping goes on, each asked once. Only this value takes the answer.
#[derive(Debug)]
pub struct Lacks {
    texts: Vec<String>,
    wrapped: CaptionTexts,
    unwrapped: BTreeSet<String>,
    widths: Widths,
}

impl Lacks {
    pub fn texts(&self) -> &[String] {
        &self.texts
    }

    // Takes the width of each text in px, in their order. Each answer measures what none before it did, so it ends.
    pub fn measured(mut self, widths: &[f64]) -> Result<Wrapping, WidthsError> {
        if widths.len() != self.texts.len() {
            return Err(WidthsError::OtherCount {
                asked: self.texts.len(),
                answered: widths.len(),
            });
        }
        if let Some(at) = widths.iter().position(|width| !width.is_finite() || *width < 0.0) {
            return Err(WidthsError::NotAWidth { at });
        }

        self.widths.told.extend(self.texts.into_iter().zip(widths.iter().copied()));
        Ok(Wrapping::new(self.wrapped, self.unwrapped, self.widths))
    }
}

// It names no text: a text is a piece of a person's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidthsError {
    OtherCount { asked: usize, answered: usize },
    NotAWidth { at: usize },
}

impl fmt::Display for WidthsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WidthsError::OtherCount { asked, answered } => {
                write!(
                    formatter,
                    "{asked} texts were asked for and {answered} widths came back"
                )
            }
            WidthsError::NotAWidth { at } => {
                write!(formatter, "what came back for text {at} is no width")
            }
        }
    }
}

impl std::error::Error for WidthsError {}

// The widths told so far. A line that needs another ends there, with the text to measure.
#[derive(Debug)]
struct Widths {
    most_px: f64,
    told: HashMap<String, f64>,
}

struct Unmeasured(String);

impl Widths {
    fn new(most_px: f64) -> Widths {
        Widths {
            most_px,
            told: HashMap::new(),
        }
    }

    fn width(&self, text: &str) -> Result<f64, Unmeasured> {
        self.told.get(text).copied().ok_or_else(|| Unmeasured(text.to_owned()))
    }

    fn fits(&self, text: &str) -> Result<bool, Unmeasured> {
        Ok(self.width(text)? <= self.most_px)
    }

    // The words on one line if they fit, else on two, the second cut short with an ellipsis if it must be.
    fn caption(&self, label: &str, line_px: f64) -> Result<Option<CaptionText>, Unmeasured> {
        let words: Vec<&str> =
            label.split(is_white_space).filter(|word| !word.is_empty()).collect();
        let [first_word, ..] = words.as_slice() else {
            return Ok(None);
        };
        let name = words.join(" ");
        if self.fits(&name)? {
            return Ok(Some(CaptionText {
                width: self.width(&name)?,
                lines: vec![name],
                height: line_px,
            }));
        }

        let first = match self.whole_words(&words)? {
            Some(line) => line,
            None => self.widest_prefix(first_word, "")?.to_owned(),
        };
        let rest = name.strip_prefix(&first).unwrap_or_default().trim_start_matches(' ');
        let second = if self.fits(rest)? {
            rest.to_owned()
        } else {
            format!("{}\u{2026}", self.widest_prefix(rest, "\u{2026}")?)
        };

        Ok(Some(CaptionText {
            width: max(self.width(&first)?, self.width(&second)?),
            lines: vec![first, second],
            height: line_px * 2.0,
        }))
    }

    // The words that fit on one line together; none where the first is too wide by itself.
    fn whole_words(&self, words: &[&str]) -> Result<Option<String>, Unmeasured> {
        let mut line: Option<String> = None;
        for word in words {
            let longer = match &line {
                Some(line) => format!("{line} {word}"),
                None => (*word).to_owned(),
            };
            if !self.fits(&longer)? {
                break;
            }
            line = Some(longer);
        }

        Ok(line)
    }

    // The most code points that still fit with a tail after them, and at least one.
    fn widest_prefix<'a>(&self, text: &'a str, tail: &str) -> Result<&'a str, Unmeasured> {
        let prefix = |points: usize| {
            let end = text.char_indices().nth(points).map_or(text.len(), |(end, _)| end);
            text.split_at(end).0.trim_end_matches(' ')
        };

        let mut fitting = 1;
        let mut most = text.chars().count();
        while fitting < most {
            let middle = (fitting + most).div_ceil(2);
            if self.fits(&format!("{}{tail}", prefix(middle)))? {
                fitting = middle;
            } else {
                most = middle - 1;
            }
        }

        Ok(prefix(fitting))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::{Stamp, Step, StepId};

    fn roadmap(labels: &[&str]) -> Roadmap {
        let steps = labels.iter().enumerate().map(|(at, label)| {
            let id = StepId::new(&format!("s{at}"));
            Step::new(id, label, "a0", Stamp::new(0, 0, ""), "sky", Vec::new())
        });
        Roadmap::new(steps.collect()).unwrap()
    }

    fn lacks(wrapping: Wrapping) -> Lacks {
        match wrapping {
            Wrapping::Lacks(lacks) => lacks,
            Wrapping::Wrapped(texts) => panic!("nothing was asked for: {texts:?}"),
        }
    }

    #[test]
    fn a_name_is_asked_for_once_and_a_wrapped_one_never_again() {
        let first = roadmap(&["Big task", "Small task", "Big task", "  "]);
        let renamed = roadmap(&["Big task", "Other task", "Big task", "  "]);

        let asked = lacks(CaptionTexts::empty(CaptionSize::USUAL).wrap(&first));
        assert_eq!(asked.texts(), ["Big task", "Small task"]);

        let Wrapping::Wrapped(texts) = asked.measured(&[60.0, 160.0]).unwrap() else {
            panic!("both names fit on one line");
        };
        assert_eq!(texts.text("Small task").unwrap().lines(), ["Small task"]);
        assert_eq!(texts.text("  "), None);

        let asked = lacks(texts.wrap(&renamed));
        assert_eq!(asked.texts(), ["Other task"]);

        let Wrapping::Wrapped(texts) = asked.measured(&[70.0]).unwrap() else {
            panic!("the name fits on one line");
        };
        assert_eq!(texts.text("Big task").unwrap().width(), 60.0);
        assert_eq!(texts.text("Small task"), None);
    }

    #[test]
    fn an_answer_that_is_not_the_widths_asked_for_is_refused_without_the_texts() {
        let roadmap = roadmap(&["Big task", "Small task"]);
        let refusal = |widths: &[f64]| {
            let asked = lacks(CaptionTexts::empty(CaptionSize::USUAL).wrap(&roadmap));
            asked.measured(widths).unwrap_err().to_string()
        };

        assert_eq!(
            refusal(&[]),
            "2 texts were asked for and 0 widths came back"
        );
        assert_eq!(
            refusal(&[60.0]),
            "2 texts were asked for and 1 widths came back"
        );
        assert_eq!(
            refusal(&[60.0, 80.0, 0.0]),
            "2 texts were asked for and 3 widths came back"
        );
        assert_eq!(
            refusal(&[60.0, f64::NAN]),
            "what came back for text 1 is no width"
        );
        assert_eq!(
            refusal(&[60.0, f64::INFINITY]),
            "what came back for text 1 is no width"
        );
        assert_eq!(
            refusal(&[-1.0, 80.0]),
            "what came back for text 0 is no width"
        );
    }

    // A ruler that contradicts itself still ends the wrapping: every round measures a text no round before it did.
    #[test]
    fn a_ruler_that_finds_everything_too_wide_is_asked_for_few_rounds() {
        let roadmap = roadmap(&["One big task and another small task after it"]);

        let mut wrapping = CaptionTexts::empty(CaptionSize::USUAL).wrap(&roadmap);
        let mut rounds = Vec::new();
        for _ in 0..20 {
            let asked = match wrapping {
                Wrapping::Lacks(asked) => asked,
                Wrapping::Wrapped(texts) => {
                    wrapping = Wrapping::Wrapped(texts);
                    break;
                }
            };
            rounds.push(asked.texts().join("|"));
            wrapping = asked.measured(&[1000.0]).unwrap();
        }

        let Wrapping::Wrapped(texts) = wrapping else {
            panic!("still asking after {rounds:?}");
        };
        let name = "One big task and another small task after it";
        assert_eq!(texts.text(name).unwrap().lines(), ["O", "n\u{2026}"]);
        assert_eq!(
            rounds,
            [
                "One big task and another small task after it",
                "One",
                "On",
                "ne big task and another small task after it",
                "ne big task and anothe\u{2026}",
                "ne big task\u{2026}",
                "ne big\u{2026}",
                "ne\u{2026}",
                "O",
                "n\u{2026}",
            ]
        );
    }
}
