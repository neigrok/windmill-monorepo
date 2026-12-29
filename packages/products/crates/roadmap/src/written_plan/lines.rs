use crate::records::Hue;
use crate::written_plan::text::PlanText;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineShape {
    Blank,
    Heading { depth: usize },
    Item { is_numbered: bool, is_done: bool },
    Text,
}

// The kind a file wrote after the name of a step or at the end of a heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WrittenKind<'t> {
    pub(crate) name: &'t str,
    pub(crate) hue: Hue,
    pub(crate) label: Option<&'t str>,
}

// One line of a written plan, on the grid that the first indented line sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlanLine<'t> {
    pub(crate) shape: LineShape,
    // A heading's words, an item's name, or the whole of a text line, without the blanks around it.
    pub(crate) content: &'t str,
    // All that follows the indent.
    pub(crate) body: &'t str,
    pub(crate) level: usize,
    pub(crate) is_ragged: bool,
}

impl<'t> PlanLine<'t> {
    pub(crate) const KIND_MARKER: &'static str = "<!-- windmill:kind ";
    pub(crate) const MARKER_END: &'static str = " -->";
    const BULLETS: [char; 3] = ['-', '*', '\u{2022}'];

    // The text comes with its line ends made one: a cut is an LF or a CR.
    pub(crate) fn all(text: &'t str) -> Vec<PlanLine<'t>> {
        let mut unit = None;
        let mut lines = Vec::new();
        let mut indents = Vec::new();
        for raw in text.split(['\n', '\r']) {
            let body = raw.trim_start_matches([' ', '\t']);
            let indent = &raw[..raw.len() - body.len()];
            let columns: usize =
                indent.chars().map(|blank| if blank == '\t' { 2 } else { 1 }).sum();

            let line = PlanLine::new(body);
            match line.shape {
                LineShape::Item { .. } | LineShape::Text if columns > 0 => {
                    unit.get_or_insert(columns);
                }
                LineShape::Item { .. }
                | LineShape::Text
                | LineShape::Blank
                | LineShape::Heading { .. } => {}
            }
            lines.push(line);
            indents.push(columns);
        }

        let unit = unit.unwrap_or(2);
        for (line, columns) in lines.iter_mut().zip(indents) {
            line.level = columns / unit;
            line.is_ragged = columns % unit != 0;
        }
        lines
    }

    fn new(body: &'t str) -> PlanLine<'t> {
        let content = PlanText::new(body).trimmed().as_str();
        let line = PlanLine {
            shape: LineShape::Text,
            content,
            body,
            level: 0,
            is_ragged: false,
        };
        if content.is_empty() {
            return PlanLine {
                shape: LineShape::Blank,
                ..line
            };
        }

        line.heading().or_else(|| line.item()).unwrap_or(line)
    }

    fn heading(self) -> Option<PlanLine<'t>> {
        let words = self.body.trim_start_matches('#');
        let depth = self.body.len() - words.len();
        if !(1..=6).contains(&depth) || !words.starts_with(PlanText::is_blank) {
            return None;
        }

        let words = PlanText::new(words).trimmed();
        if words.as_str().is_empty() || words.holds_separator() {
            return None;
        }
        Some(PlanLine {
            shape: LineShape::Heading { depth },
            content: words.as_str(),
            ..self
        })
    }

    fn item(self) -> Option<PlanLine<'t>> {
        let after_digits = self.body.trim_start_matches(|digit: char| digit.is_ascii_digit());
        let is_numbered = after_digits.len() < self.body.len();
        let after_marker = match is_numbered {
            true => after_digits.strip_prefix(['.', ')'])?,
            false => self.body.strip_prefix(PlanLine::BULLETS)?,
        };

        let rest = after_marker.trim_start_matches(PlanText::is_blank);
        if rest.len() == after_marker.len() || PlanText::new(rest).holds_separator() {
            return None;
        }

        let done = rest.strip_prefix("[x]").or_else(|| rest.strip_prefix("[X]"));
        let name = done.or_else(|| rest.strip_prefix("[ ]")).unwrap_or(rest);
        Some(PlanLine {
            shape: LineShape::Item {
                is_numbered,
                is_done: done.is_some(),
            },
            content: PlanText::new(name).trimmed().as_str(),
            ..self
        })
    }

    // The first marker that ends the item's name: at its start or after a space, and to the end of the line.
    pub(crate) fn item_kind(&self) -> Option<WrittenKind<'t>> {
        let marker = PlanLine::KIND_MARKER;

        self.content.match_indices(marker).find_map(|(at, _)| {
            let (before, marked) = self.content.split_at(at);
            let name = match before.is_empty() {
                true => before,
                false => before.strip_suffix(' ')?,
            };
            let hue = |hue: &Hue| marked[marker.len()..].starts_with(hue.name());
            let hue = Hue::palette().into_iter().find(hue)?;

            let rest = &marked[marker.len() + hue.name().len()..];
            if rest == PlanLine::MARKER_END {
                return Some(WrittenKind {
                    name,
                    hue,
                    label: None,
                });
            }
            let label = rest.strip_prefix(' ')?.strip_suffix(PlanLine::MARKER_END)?;
            Some(WrittenKind {
                name,
                hue,
                label: Some(label).filter(|label| !label.is_empty()),
            })
        })
    }

    // The marker that ends a file's heading, alone or after a label and one space.
    pub(crate) fn heading_kind(&self) -> Option<WrittenKind<'t>> {
        let marked = self.content.strip_suffix(PlanLine::MARKER_END)?;
        let hue = Hue::palette().into_iter().find(|hue| marked.ends_with(hue.name()))?;
        let before = marked.strip_suffix(hue.name())?.strip_suffix(PlanLine::KIND_MARKER)?;

        let label = match before.is_empty() {
            true => None,
            false => Some(before.strip_suffix(' ')?),
        };
        Some(WrittenKind {
            name: "",
            hue,
            label,
        })
    }
}
