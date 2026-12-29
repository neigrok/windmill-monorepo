use crate::ids::StepId;
use crate::records::Hue;
use crate::values::TreeTitle;
use crate::written_plan::kinds::{PlanKind, PlanUse};
use crate::written_plan::lines::{LineShape, PlanLine};
use crate::written_plan::reading::PlanReading;
use crate::written_plan::text::PlanText;

// A step as a plan brings it, under a key of its own that is no step's id yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    key: StepId,
    label: String,
    icon: &'static str,
    hue: Hue,
    follows: Option<StepId>,
    is_done: bool,
    description: Option<String>,
    addresses: Vec<String>,
}

impl PlanStep {
    // What the step wears that stands first in a roadmap of its own.
    pub const FIRST_ICON: &'static str = "sparkles";

    pub fn new(key: StepId, label: String, hue: Hue) -> PlanStep {
        PlanStep {
            key,
            label,
            icon: "",
            hue,
            follows: None,
            is_done: false,
            description: None,
            addresses: Vec::new(),
        }
    }

    pub fn with_key(self, key: StepId) -> PlanStep {
        PlanStep { key, ..self }
    }

    pub fn with_label(self, label: String) -> PlanStep {
        PlanStep { label, ..self }
    }

    pub fn with_icon(self, icon: &'static str) -> PlanStep {
        PlanStep { icon, ..self }
    }

    pub fn with_follows(self, follows: Option<StepId>) -> PlanStep {
        PlanStep { follows, ..self }
    }

    pub fn with_done(self, is_done: bool) -> PlanStep {
        PlanStep { is_done, ..self }
    }

    pub fn with_description(self, description: Option<String>) -> PlanStep {
        PlanStep {
            description,
            ..self
        }
    }

    pub fn with_addresses(self, addresses: Vec<String>) -> PlanStep {
        PlanStep { addresses, ..self }
    }

    pub fn key(&self) -> &StepId {
        &self.key
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn icon(&self) -> &'static str {
        self.icon
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn follows(&self) -> Option<&StepId> {
        self.follows.as_ref()
    }

    pub fn is_done(&self) -> bool {
        self.is_done
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn addresses(&self) -> &[String] {
        &self.addresses
    }
}

// What the reading took upon itself in one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Liberty {
    ClampRagged,
    ClampJump,
    Note,
    Clip,
    Rename(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineMark {
    Root,
    Branch,
    Step,
    Done,
    Note,
}

impl LineMark {
    pub fn name(self) -> &'static str {
        match self {
            LineMark::Root => "root",
            LineMark::Branch => "branch",
            LineMark::Step => "step",
            LineMark::Done => "done",
            LineMark::Note => "note",
        }
    }
}

// What came of one line that was not blank: a step, or a part of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadLine {
    mark: LineMark,
    step: StepId,
    liberties: Vec<Liberty>,
}

impl ReadLine {
    pub fn new(mark: LineMark, step: StepId, liberties: Vec<Liberty>) -> ReadLine {
        ReadLine {
            mark,
            step,
            liberties,
        }
    }

    pub fn mark(&self) -> LineMark {
        self.mark
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn liberties(&self) -> &[Liberty] {
        &self.liberties
    }
}

// A text read as a plan, by the grammar every client keeps. It cannot fail: a line that nothing fits is a note of a step, and each value holds its bounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenPlan {
    title: String,
    has_name: bool,
    is_file: bool,
    steps: Vec<PlanStep>,
    kinds: Vec<PlanKind>,
    // One for each line of the text.
    lines: Vec<Option<ReadLine>>,
}

impl WrittenPlan {
    const FIRST_EDITION: &'static str = "<!-- windmill:roadmap -->";
    pub(crate) const SECOND_EDITION: &'static str = "<!-- windmill:roadmap 2 -->";
    pub(crate) const GUIDE_OPEN: &'static str = "<!-- windmill:guide -->";
    pub(crate) const GUIDE_CLOSE: &'static str = "<!-- /windmill:guide -->";

    // The kinds are the legend it is read over: that a new roadmap starts from, or that of the roadmap it is pasted into.
    pub fn new(text: &str, kinds: Vec<PlanKind>, plan_use: PlanUse) -> WrittenPlan {
        let text = text.replace('\0', "").replace("\r\n", "\n");
        let mut lines = PlanLine::all(&text);
        let is_written = |line: &PlanLine<'_>| line.shape != LineShape::Blank;

        let first = lines.iter().position(is_written);
        let name = first.filter(|&at| match lines[at].shape {
            LineShape::Heading { depth } => depth == 1,
            LineShape::Text => true,
            LineShape::Item { .. } | LineShape::Blank => false,
        });
        let words = name.map_or("", |at| lines[at].content);
        let mut title = PlanText::new(words).clipped(TreeTitle::MAX_CHARS);

        let second = name.and_then(|name| WrittenPlan::next_written(&lines, name));
        let edition = second.map_or(0, |at| match lines[at].content {
            WrittenPlan::FIRST_EDITION => 1,
            WrittenPlan::SECOND_EDITION => 2,
            _ => 0,
        });
        if let Some((name, marker)) = name.zip(second).filter(|_| edition > 0) {
            if lines[name].shape == LineShape::Text && words == "#" {
                title.clear();
            } else if edition == 2 {
                let words = PlanText::new(words).with_entities_read();
                title = PlanText::new(&words).clipped(TreeTitle::MAX_CHARS);
            }

            lines[marker].shape = LineShape::Blank;
            WrittenPlan::pass_guide(&mut lines, marker);
        }

        let reading = PlanReading::new(kinds, plan_use, edition, lines.len());
        let reading = match edition {
            0 => reading.with_first(&title, name),
            _ => reading,
        };
        let (steps, kinds, lines) = reading.with_lines(&lines, name).into_parts();
        WrittenPlan {
            title,
            has_name: name.is_some(),
            is_file: edition > 0,
            steps,
            kinds,
            lines,
        }
    }

    fn next_written(lines: &[PlanLine<'_>], after: usize) -> Option<usize> {
        let mut later = lines.iter().enumerate().skip(after + 1);
        later.find(|(_, line)| line.shape != LineShape::Blank).map(|(at, _)| at)
    }

    // A file's guide is the roadmap's, and no step takes a line of it.
    fn pass_guide(lines: &mut [PlanLine<'_>], marker: usize) {
        let open = WrittenPlan::next_written(lines, marker);
        let Some(open) = open.filter(|&at| lines[at].content == WrittenPlan::GUIDE_OPEN) else {
            return;
        };
        let mut later = lines.iter().enumerate().skip(open + 1);
        let close = later.find(|(_, line)| line.content == WrittenPlan::GUIDE_CLOSE);
        let Some((close, _)) = close else {
            return;
        };

        for line in &mut lines[open..=close] {
            line.shape = LineShape::Blank;
        }
    }

    // Empty where it has none, and where a file says so.
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn has_name(&self) -> bool {
        self.has_name
    }

    // Whether a client wrote it out of a roadmap, so that no step stands for its name.
    pub fn is_file(&self) -> bool {
        self.is_file
    }

    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }

    pub fn kinds(&self) -> &[PlanKind] {
        &self.kinds
    }

    pub fn lines(&self) -> &[Option<ReadLine>] {
        &self.lines
    }

    pub fn branches(&self) -> usize {
        let made = self.lines.iter().flatten();
        made.filter(|line| line.mark == LineMark::Branch).count()
    }

    pub fn done(&self) -> usize {
        self.steps.iter().filter(|step| step.is_done).count()
    }

    pub fn liberties(&self) -> impl Iterator<Item = &Liberty> {
        self.lines.iter().flatten().flat_map(|line| &line.liberties)
    }

    // The lines that nothing else fitted, each kept as a note.
    pub fn notes(&self) -> usize {
        self.liberties().filter(|&liberty| *liberty == Liberty::Note).count()
    }
}
