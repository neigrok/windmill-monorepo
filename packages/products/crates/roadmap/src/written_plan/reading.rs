use std::collections::{HashMap, HashSet};
use std::mem;

use crate::ids::StepId;
use crate::records::Hue;
use crate::values::{Links, StepDescription, StepLabel};
use crate::written_plan::kinds::{ClaimedKinds, PlanKind, PlanUse};
use crate::written_plan::lines::{LineShape, PlanLine};
use crate::written_plan::plan::{Liberty, LineMark, PlanStep, ReadLine};
use crate::written_plan::text::PlanText;

// A step while its lines are read. It is known by its place, and has its key once every name is read.
struct DraftedStep {
    label: String,
    hue: Hue,
    follows: Option<usize>,
    is_done: bool,
    notes: Vec<(String, usize)>,
    addresses: Vec<String>,
    line: Option<usize>,
}

impl DraftedStep {
    fn new(label: String, hue: Hue, follows: Option<usize>, line: Option<usize>) -> DraftedStep {
        DraftedStep {
            label,
            hue,
            follows,
            is_done: false,
            notes: Vec::new(),
            addresses: Vec::new(),
            line,
        }
    }
}

struct DraftedLine {
    mark: LineMark,
    step: usize,
    liberties: Vec<Liberty>,
}

impl DraftedLine {
    fn new(mark: LineMark, step: usize) -> DraftedLine {
        DraftedLine {
            mark,
            step,
            liberties: Vec::new(),
        }
    }
}

// An item that a deeper or a later one may still follow.
struct OpenItem {
    level: usize,
    step: usize,
    is_numbered: bool,
    under: Option<usize>,
}

// Names given so far. One once given stays given, so the count of its next form only climbs, and a thousand alike take a thousand looks.
#[derive(Default)]
struct GivenNames {
    given: HashSet<String>,
    counts: HashMap<String, usize>,
}

impl GivenNames {
    // The name itself where nobody has it, or its first counted form that nobody has.
    fn give(&mut self, name: &str, counted: fn(&str, usize) -> String) -> String {
        if self.given.insert(name.to_owned()) {
            return name.to_owned();
        }

        let count = self.counts.entry(name.to_owned()).or_insert(2);
        loop {
            let form = counted(name, *count);
            *count += 1;
            if self.given.insert(form.clone()) {
                return form;
            }
        }
    }
}

// The steps of a plan as they grow, line by line.
pub(crate) struct PlanReading {
    kinds: ClaimedKinds,
    // None for a text no client wrote.
    edition: usize,
    steps: Vec<DraftedStep>,
    lines: Vec<Option<DraftedLine>>,
    // The lines of a file before its first step, which that step takes.
    early: Vec<usize>,
    branch: Option<usize>,
    hue: Hue,
    open: Vec<OpenItem>,
}

impl PlanReading {
    const NAMELESS_FIRST: &'static str = "root";
    const SCHEMES: [&'static str; 2] = ["http://", "https://"];

    pub(crate) fn new(
        kinds: Vec<PlanKind>,
        plan_use: PlanUse,
        edition: usize,
        lines: usize,
    ) -> PlanReading {
        let kinds = ClaimedKinds::new(kinds, plan_use);

        PlanReading {
            hue: kinds.first_hue(),
            kinds,
            edition,
            steps: Vec::new(),
            lines: (0..lines).map(|_| None).collect(),
            early: Vec::new(),
            branch: None,
            open: Vec::new(),
        }
    }

    // The step that stands for the plan's name, which every other one comes to follow.
    pub(crate) fn with_first(mut self, title: &str, line: Option<usize>) -> PlanReading {
        self.steps.push(DraftedStep::new(title.to_owned(), self.hue, None, line));
        self.branch = Some(0);
        if let Some(line) = line {
            self.lines[line] = Some(DraftedLine::new(LineMark::Root, 0));
        }

        self
    }

    pub(crate) fn with_lines(mut self, lines: &[PlanLine<'_>], name: Option<usize>) -> PlanReading {
        for (at, line) in lines.iter().enumerate().filter(|&(at, _)| Some(at) != name) {
            match line.shape {
                LineShape::Blank => {}
                LineShape::Heading { .. } => self.take_heading(line, at),
                LineShape::Item {
                    is_numbered,
                    is_done,
                } => {
                    self.take_item(line, at, is_numbered, is_done);
                    self.take_early(lines);
                }
                LineShape::Text => match self.steps.len().checked_sub(1) {
                    Some(last) => self.take_words(line, at, last),
                    None => self.early.push(at),
                },
            }
        }

        if !self.early.is_empty() {
            self.steps.push(DraftedStep::new(String::new(), self.hue, None, None));
            self.take_early(lines);
        }
        self
    }

    fn is_file(&self) -> bool {
        self.edition > 0
    }

    // In a file it only names the kind of the steps after it.
    fn take_heading(&mut self, line: &PlanLine<'_>, at: usize) {
        let written = line.heading_kind().filter(|_| self.is_file());
        self.hue = match written {
            Some(written) => match written.label {
                Some(label) => {
                    let label = PlanText::new(label).trimmed().as_str();
                    self.kinds.claim_written(label, written.hue)
                }
                None => written.hue,
            },
            None => self.kinds.claim(line.content),
        };
        if self.is_file() {
            return;
        }

        let words = PlanText::new(line.content);
        let mut made = DraftedLine::new(LineMark::Branch, self.steps.len());
        if words.chars() > StepLabel::MAX_CHARS {
            made.liberties.push(Liberty::Clip);
        }
        self.lines[at] = Some(made);

        self.branch = Some(self.steps.len());
        self.open.clear();
        let label = words.clipped(StepLabel::MAX_CHARS);
        self.steps.push(DraftedStep::new(label, self.hue, Some(0), Some(at)));
    }

    // An item follows the one it stands under, or the numbered one before it in one list. One that stands too deep is brought up to where it may.
    fn take_item(&mut self, line: &PlanLine<'_>, at: usize, is_numbered: bool, is_done: bool) {
        let mut name = line.content.to_owned();
        if self.is_file() {
            if let Some(written) = line.item_kind() {
                name = written.name.to_owned();
                self.hue = match written.label {
                    Some(label) => {
                        let label = PlanText::new(label).with_entities_read();
                        self.kinds.claim_written(&label, written.hue)
                    }
                    None => written.hue,
                };
            }
            name = PlanText::new(&name).with_entities_read();
        }

        let mark = if is_done {
            LineMark::Done
        } else {
            LineMark::Step
        };
        let mut made = DraftedLine::new(mark, self.steps.len());
        let deepest = self.open.last().map_or(0, |last| last.level + 1);
        let level = line.level.min(deepest);
        if line.is_ragged {
            made.liberties.push(Liberty::ClampRagged);
        }
        if line.level > deepest {
            made.liberties.push(Liberty::ClampJump);
        }
        if PlanText::new(&name).chars() > StepLabel::MAX_CHARS {
            made.liberties.push(Liberty::Clip);
        }
        self.lines[at] = Some(made);

        let mut beside = None;
        while let Some(last) = self.open.pop_if(|last| last.level >= level) {
            beside = Some(last).filter(|last| last.level == level);
        }
        let under = self.open.last().map(|last| last.step).or(self.branch);
        let chained = beside.filter(|beside| is_numbered && beside.is_numbered);
        let chained = chained.filter(|beside| beside.under == under);
        let follows = chained.map(|beside| beside.step).or(under);

        self.open.push(OpenItem {
            level,
            step: self.steps.len(),
            is_numbered,
            under,
        });
        let label = PlanText::new(&name).clipped(StepLabel::MAX_CHARS);
        let step = DraftedStep::new(label, self.hue, follows, Some(at));
        self.steps.push(DraftedStep { is_done, ..step });
    }

    fn take_early(&mut self, lines: &[PlanLine<'_>]) {
        for at in mem::take(&mut self.early) {
            self.take_words(&lines[at], at, 0);
        }
    }

    // A text line of a step: one of its links where it is an address and there is room, or else one of its notes.
    fn take_words(&mut self, line: &PlanLine<'_>, at: usize, step: usize) {
        let mut made = DraftedLine::new(LineMark::Note, step);
        let address = self.address(line);
        let note = match (&address, line.body.strip_prefix('>')) {
            (Some(address), _) => address.clone(),
            (None, Some(quoted)) if self.edition == 2 => {
                let quoted = quoted.strip_prefix(' ').unwrap_or(quoted);
                PlanText::new(quoted).with_entities_read()
            }
            (None, Some(_) | None) => line.content.to_owned(),
        };

        let step = &mut self.steps[step];
        let fits = |address: &String| {
            step.addresses.len() < Links::MAX_LINKS
                && PlanText::new(address).chars() <= Links::URL_MAX_CHARS
        };
        match address.filter(fits) {
            Some(address) => step.addresses.push(address),
            None => {
                made.liberties.push(Liberty::Note);
                step.notes.push((note, at));
            }
        }
        self.lines[at] = Some(made);
    }

    // A file of the second edition quotes its notes, and writes an address between brackets.
    fn address(&self, line: &PlanLine<'_>) -> Option<String> {
        if self.edition == 2 && line.body.starts_with('>') {
            return None;
        }

        let bracketed = line.content.strip_prefix('<').and_then(|rest| rest.strip_suffix('>'));
        if let Some(address) = bracketed.filter(|_| self.edition == 2) {
            let breaks = |character| PlanText::is_blank(character) || "<>".contains(character);
            if !address.is_empty() && !address.contains(breaks) {
                return Some(PlanText::new(address).with_entities_read());
            }
        }

        let mut schemes = PlanReading::SCHEMES.into_iter();
        let place = schemes.find_map(|scheme| line.content.strip_prefix(scheme))?;
        let is_address = !place.is_empty() && !place.contains(PlanText::is_blank);
        is_address.then(|| line.content.to_owned())
    }

    // The steps under their keys, with what was said of each line. Two of one name are told apart, but in a file.
    pub(crate) fn into_parts(mut self) -> (Vec<PlanStep>, Vec<PlanKind>, Vec<Option<ReadLine>>) {
        let counted_label = |label: &str, count: usize| {
            let count = format!(" ({count})");
            let kept = StepLabel::MAX_CHARS - count.len();
            format!("{}{count}", PlanText::new(label).clipped(kept))
        };
        let counted_key = |key: &str, count: usize| format!("{key}-{count}");

        let is_file = self.is_file();
        let mut labels = GivenNames::default();
        let mut keys = GivenNames::default();
        let mut keyed: Vec<StepId> = Vec::with_capacity(self.steps.len());
        for (place, step) in self.steps.iter_mut().enumerate() {
            if !is_file && !step.label.is_empty() {
                let label = labels.give(&step.label, counted_label);
                let line = step.line.and_then(|line| self.lines[line].as_mut());
                if let Some(line) = line.filter(|_| label != step.label) {
                    line.liberties.push(Liberty::Rename(label.clone()));
                }
                step.label = label;
            }

            let nameless = match place {
                0 => PlanReading::NAMELESS_FIRST,
                _ => StepId::FALLBACK,
            };
            let slug = StepId::slug(&step.label.to_lowercase());
            let key = keys.give(slug.as_deref().unwrap_or(nameless), counted_key);
            let Ok(key) = StepId::new(&key) else {
                unreachable!("a slug and its count hold the step id caps");
            };
            keyed.push(key);
        }

        let mut steps = Vec::with_capacity(self.steps.len());
        for (step, key) in self.steps.into_iter().zip(&keyed) {
            let description = PlanReading::description(&step.notes, &mut self.lines);
            let made = PlanStep::new(key.clone(), step.label, step.hue)
                .with_follows(step.follows.map(|followed| keyed[followed].clone()))
                .with_done(step.is_done)
                .with_description(description)
                .with_addresses(step.addresses);
            steps.push(made);
        }

        let lines = self.lines.into_iter().map(|line| {
            line.map(|line| ReadLine::new(line.mark, keyed[line.step].clone(), line.liberties))
        });
        (steps, self.kinds.into_kinds(), lines.collect())
    }

    // The notes in one text, and it is said of each line that the text's bound cuts.
    fn description(notes: &[(String, usize)], lines: &mut [Option<DraftedLine>]) -> Option<String> {
        if notes.is_empty() {
            return None;
        }

        let mut chars = 0;
        for (place, (note, line)) in notes.iter().enumerate() {
            chars += usize::from(place > 0) + PlanText::new(note).chars();
            if let Some(line) = lines[*line].as_mut().filter(|_| chars > StepDescription::MAX_CHARS)
            {
                line.liberties.push(Liberty::Clip);
            }
        }

        let whole: Vec<&str> = notes.iter().map(|(note, _)| note.as_str()).collect();
        Some(PlanText::new(&whole.join("\n")).clipped(StepDescription::MAX_CHARS))
    }
}
