use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::diagnostics::{
    Counted, Diagnostics, Listed, PointerDiagnostics, SmellKind,
};
use product_roadmap::records::Edge;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::pages::{Members, PageEntry, ReadPages};
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_roadmap::StandingRoadmap;

// One list of what is wrong, as far as it is told, and how many more there are.
struct Findings {
    name: &'static str,
    told: Vec<Json>,
    omitted: usize,
}

impl Findings {
    fn new<T>(name: &'static str, listed: &Listed<T>, told: fn(&T) -> Json) -> Findings {
        Findings {
            name,
            told: listed.entries().iter().map(told).collect(),
            omitted: listed.omitted(),
        }
    }

    fn omitted_name(&self) -> String {
        format!("{}Omitted", self.name)
    }
}

// What is wrong with how a roadmap is made, and on one of the person's own with the roadmaps its steps open.
pub struct GetDiagnostics<'c> {
    tree: &'c str,
    cursor: Option<&'c str>,
}

impl<'c> GetDiagnostics<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetDiagnostics<'c>, CoachRefusal> {
        Ok(GetDiagnostics {
            tree: input.text("treeId")?,
            cursor: input.optional_text("cursor")?,
        })
    }

    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<Json, CoachRefusal> {
        let roadmap = roadmaps.open(self.tree, about)?;

        let mut findings = GetDiagnostics::step_findings(&roadmap);
        if roadmap.copy().is_own() {
            findings.extend(GetDiagnostics::opening_findings(roadmaps, roadmap.tree()));
        }
        findings.sort_by_key(|findings| findings.name);

        let lists = findings.iter().map(|findings| findings.name).collect();
        let told = findings.iter().flat_map(|findings| &findings.told);
        let read = Json::Array(told.cloned().collect());
        let first = findings.iter().filter(|findings| findings.omitted > 0);
        let first = first.fold(Members::default(), |first, findings| {
            first.with_count(&findings.omitted_name(), findings.omitted)
        });
        let entries = findings.into_iter().flat_map(|findings| {
            findings.told.into_iter().map(move |told| PageEntry::made(findings.name, told))
        });
        ReadPages::new(lists, entries.collect(), read)
            .with_first(first)
            .page(self.cursor, Some(self.tree))
    }

    fn step_findings(roadmap: &StandingRoadmap<'_>) -> Vec<Findings> {
        let diagnostics = Diagnostics::new(roadmap.graph());
        let faults = diagnostics.faults();
        let link = |edge: &&Edge| {
            let from = ObjectBuilder::new().str("from", edge.from().as_str());
            from.str("to", edge.to().as_str()).object()
        };

        let has_no_legend = diagnostics.legend_empty();
        let no_legend =
            has_no_legend.then(|| ObjectBuilder::new().str("kind", "empty-legend").object());
        let smells = diagnostics.smells().iter().map(|smell| {
            let kind = ObjectBuilder::new();
            let kind = match smell.kind() {
                SmellKind::LabelTooLong => kind.str("kind", "label-too-long"),
                SmellKind::EmptyIcon => kind.str("kind", "empty-icon"),
                SmellKind::HighInDegree => kind.str("kind", "high-in-degree"),
                SmellKind::UnclaimedHue(hue) => {
                    kind.str("kind", "unclaimed-hue").str("hue", hue.name())
                }
            };
            GetDiagnostics::counted(kind, smell.steps())
        });
        let smells = Findings {
            name: "smells",
            told: no_legend.into_iter().chain(smells).collect(),
            omitted: 0,
        };

        let cycle = |cycle: &Counted<'_>| GetDiagnostics::counted(ObjectBuilder::new(), cycle);
        vec![
            Findings::new("cycles", faults.cycles(), cycle),
            Findings::new("dangling", faults.missing_edges(), link),
            Findings::new("selfEdges", faults.self_edges(), link),
            smells,
        ]
    }

    fn opening_findings(roadmaps: &StandingRoadmaps, tree: TreeId) -> Vec<Findings> {
        let account = roadmaps.account();
        let pointers = PointerDiagnostics::new(account, tree);
        let named = |step: &StepId| ObjectBuilder::new().str("node", step.as_str());

        let loops = pointers.tree_loops().entries().iter().map(|found| {
            let path = found.path().iter().map(|&passed| {
                let id = ObjectBuilder::new().str("treeId", &passed.text());
                id.str_or_null("title", account.title(passed)).object()
            });
            let line = named(found.step()).json("path", Json::Array(path.collect()));
            match found.path_omitted() {
                0 => line.object(),
                omitted => line.count("pathOmitted", omitted as u64).object(),
            }
        });
        let loops = Findings {
            name: "treeLoops",
            told: loops.collect(),
            omitted: pointers.tree_loops().omitted(),
        };

        let dangling = pointers.dangling().entries().iter();
        let dangling = dangling
            .map(|opening| named(opening.step()).str("treeId", &opening.tree().text()).object());
        let dangling = Findings {
            name: "danglingPointers",
            told: dangling.collect(),
            omitted: pointers.dangling().omitted(),
        };
        vec![loops, dangling]
    }

    fn counted(line: ObjectBuilder, steps: &Counted<'_>) -> Json {
        let named = steps.named().iter().map(|step| Json::String(step.as_str().into()));

        line.count("count", steps.count() as u64)
            .json("nodes", Json::Array(named.collect()))
            .object()
    }
}
