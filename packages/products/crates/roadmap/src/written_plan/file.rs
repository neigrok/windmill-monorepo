use std::collections::{BTreeMap, BTreeSet};

use crate::ids::StepId;
use crate::records::{EdgeKey, Hue};
use crate::written_plan::kinds::PlanKind;
use crate::written_plan::lines::PlanLine;
use crate::written_plan::plan::{PlanStep, WrittenPlan};
use crate::written_plan::text::PlanText;

// A step in its place in the file: how deep it stands, and the step it stands under.
struct Indented<'p> {
    step: &'p PlanStep,
    depth: usize,
    under: Option<&'p StepId>,
}

// A roadmap written as a file of the plan grammar's second edition, which reads back to the same steps, links, kinds and marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanFile(String);

impl PlanFile {
    const INDENT: &'static str = "  ";
    const NEEDS_ALSO: &'static str = "needs also: ";

    // The steps in the order to write them, each once. A step follows others in the order of its links, and one of those may not be among the steps. The last of the kinds that wear a hue names it.
    pub fn new(
        title: &str,
        guide: &str,
        kinds: &[PlanKind],
        steps: &[PlanStep],
        links: &[EdgeKey],
    ) -> PlanFile {
        let mut lines = vec![
            format!("# {}", PlanText::new(title).as_name(&[])),
            WrittenPlan::SECOND_EDITION.to_owned(),
        ];
        lines.extend(PlanFile::guide_lines(guide));

        let labels: BTreeMap<Hue, &str> =
            kinds.iter().map(|kind| (kind.hue(), kind.label())).collect();
        let by_key: BTreeMap<&StepId, &PlanStep> =
            steps.iter().map(|step| (step.key(), step)).collect();
        let mut follows: BTreeMap<&StepId, Vec<&StepId>> = BTreeMap::new();
        for link in links {
            follows.entry(link.to()).or_default().push(link.from());
        }

        let mut worn = None;
        for Indented { step, depth, under } in PlanFile::indented(steps, &by_key, &follows) {
            let hue = step.hue();
            let marker = match worn.replace(hue) == Some(hue) {
                true => String::new(),
                false => PlanFile::kind_marker(hue, labels.get(&hue).copied().unwrap_or_default()),
            };
            let done = if step.is_done() { "[x] " } else { "" };
            let name = PlanText::new(step.label()).as_name(&[]);
            let indent = PlanFile::INDENT.repeat(depth);
            lines.push(format!("{indent}- {done}{name}{marker}"));

            let mut notes = Vec::new();
            if let Some(description) = step.description().filter(|text| !text.is_empty()) {
                notes.extend(description.split('\n').map(|line| PlanText::new(line).as_quote()));
            }
            let followed = follows.get(step.key()).map_or(&[][..], Vec::as_slice);
            let also: Vec<&str> = followed
                .iter()
                .enumerate()
                .filter(|&(place, followed)| place > 0 || under != Some(*followed))
                .map(|(_, followed)| {
                    by_key.get(followed).map_or(followed.as_str(), |step| step.label())
                })
                .collect();
            if !also.is_empty() {
                let also = format!("{}{}", PlanFile::NEEDS_ALSO, also.join(", "));
                notes.push(PlanText::new(&also).as_quote());
            }
            let addresses = step.addresses().iter().filter(|address| !address.is_empty());
            notes.extend(addresses.map(|address| PlanText::new(address).as_address()));
            lines.extend(
                notes.into_iter().map(|note| format!("{indent}{}{note}", PlanFile::INDENT)),
            );
        }

        PlanFile(lines.join("\n"))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    // None where it says nothing.
    fn guide_lines(guide: &str) -> Vec<String> {
        if guide.chars().all(PlanText::is_blank) {
            return Vec::new();
        }

        let guide = guide.replace("\r\n", "\n");
        let quoted = guide.split(['\n', '\r']).map(|line| match line.is_empty() {
            true => ">".to_owned(),
            false => format!("> {line}"),
        });

        let mut lines = vec![WrittenPlan::GUIDE_OPEN.to_owned()];
        lines.extend(quoted);
        lines.push(WrittenPlan::GUIDE_CLOSE.to_owned());
        lines
    }

    fn kind_marker(hue: Hue, label: &str) -> String {
        let label = match label.is_empty() {
            true => String::new(),
            false => format!(" {}", PlanText::new(label).as_name(&['-'])),
        };

        format!(
            " {}{}{label}{}",
            PlanLine::KIND_MARKER,
            hue.name(),
            PlanLine::MARKER_END
        )
    }

    // Each step under the first that it follows. A step that no first step reaches stands on a loop or under one: the loop is broken at the step of it that is met first, which is written as a first step.
    fn indented<'p>(
        steps: &'p [PlanStep],
        by_key: &BTreeMap<&'p StepId, &'p PlanStep>,
        follows: &BTreeMap<&'p StepId, Vec<&'p StepId>>,
    ) -> Vec<Indented<'p>> {
        let parent = |step: &PlanStep| {
            let first = follows.get(step.key()).and_then(|followed| followed.first());
            first.and_then(|first| by_key.get(first)).copied()
        };
        let mut children: BTreeMap<&StepId, Vec<&'p PlanStep>> = BTreeMap::new();
        for step in steps {
            if let Some(parent) = parent(step) {
                children.entry(parent.key()).or_default().push(step);
            }
        }

        let mut written = BTreeSet::new();
        let mut indented = Vec::with_capacity(steps.len());
        let mut write = |first: &'p PlanStep, written: &mut BTreeSet<&'p StepId>| {
            let mut waiting = vec![Indented {
                step: first,
                depth: 0,
                under: None,
            }];
            while let Some(next) = waiting.pop() {
                if !written.insert(next.step.key()) {
                    continue;
                }

                let below = children.get(next.step.key()).into_iter().flatten().rev();
                waiting.extend(below.map(|&step| Indented {
                    step,
                    depth: next.depth + 1,
                    under: Some(next.step.key()),
                }));
                indented.push(next);
            }
        };

        for step in steps.iter().filter(|step| parent(step).is_none()) {
            write(step, &mut written);
        }
        for step in steps {
            if written.contains(step.key()) {
                continue;
            }

            let mut met = BTreeSet::new();
            let mut on_loop = step;
            while met.insert(on_loop.key()) {
                on_loop = parent(on_loop).unwrap_or(on_loop);
            }
            write(on_loop, &mut written);
        }
        indented
    }
}
