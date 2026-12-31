use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use device_kit::acts::Held;
use device_kit::syncing::awaits::Awaits;
use product_roadmap::account::{Account, Counts, Opening, OpeningKind, OpeningStatus, Standing};
use product_roadmap::addresses::AppOrigin;
use product_roadmap::errors::{AccountError, Capacity};
use product_roadmap::ids::{AccountId, KindId, StepId, TreeId};
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::{Debt, FollowGraph, StepState};
use product_roadmap::reads::legend::{Legend, LegendEntry};
use product_roadmap::reads::progress::Progress;
use product_roadmap::records::{Hue, Kind, Step, Tree};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::{EpochMillis, RecordStamp};
use sync_replica::model::replica_meta::Binding;

use crate::activity::Activity;
use crate::board::{Board, BoardQuery, BoardRow, Needs, Unlocks};
use crate::details::RoadmapDetails;
use crate::export::ExportedRoadmap;
use crate::graph::{RoadmapGraph, Unseated};
use crate::held::Outstanding;
use crate::landed::Landed;
use crate::opened_roadmap::OpenedRoadmap;
use crate::owners_progress::OwnersProgress;
use crate::read_plan::PastedSteps;
use crate::roadmap_names::RoadmapNames;
use crate::set_aside::known_names::KnownNames;
use crate::sharing::RoadmapSharing;
use crate::step::choices::{LinkedStep, Side, StepChoices};
use crate::step::draft::StepDrafts;
use crate::step::new_step::NewStep;
use crate::step::page::StepPage;
use crate::step::workspace::Workspaces;

// What stands beside a roadmap's steps for its own person: what they keep there, what they typed on the pages and have not saved, and what of theirs met what another device did.
#[derive(Default)]
pub struct Beside {
    pub workspaces: Workspaces,
    pub drafts: StepDrafts,
    pub landed: Vec<Landed>,
}

// What came of asking for a roadmap: there is none that stands, it is still on its way and waits for something, or here it is.
pub enum Asked {
    Missing,
    OnItsWay(Awaits),
    Open(Box<Held<OpenRoadmap>>),
}

impl Asked {
    pub fn new(
        binding: Option<Binding>,
        account: Account,
        names: RoadmapNames,
        tree: TreeId,
        beside: Beside,
        outstanding: Outstanding,
    ) -> Asked {
        match account.standing(tree) {
            Standing::Hidden => Asked::Missing,
            Standing::Unknown if account.tree(tree).is_none() => {
                outstanding.unlisted().map_or(Asked::Missing, Asked::OnItsWay)
            }
            Standing::Unknown => Asked::OnItsWay(outstanding.unread()),
            Standing::Stands { .. } => {
                match OpenRoadmap::new(account, &names, tree, outstanding.unlisted().is_none()) {
                    Some(open) => {
                        let open = open.with_beside(beside);
                        Asked::Open(Box::new(Held::new(binding, open)))
                    }
                    None => Asked::OnItsWay(outstanding.unread()),
                }
            }
        }
    }
}

// A kind as it is shown and chosen, with how many steps wear it. A hue no kind has claimed has no name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegendRow {
    kind: Option<KindId>,
    hue: Hue,
    label: String,
    description: String,
    steps: usize,
}

impl LegendRow {
    pub fn new(entry: LegendEntry<'_>, owner: Option<&Kind>) -> LegendRow {
        LegendRow {
            kind: entry.kind().cloned(),
            hue: entry.hue(),
            label: owner.map_or("", Kind::label).to_owned(),
            description: owner.map_or("", Kind::description).to_owned(),
            steps: entry.steps(),
        }
    }

    // None of a hue that steps wear and no kind has claimed.
    pub fn kind(&self) -> Option<&KindId> {
        self.kind.as_ref()
    }

    // A kind goes only while no step wears it.
    pub fn is_removable(&self) -> bool {
        self.kind.is_some() && self.steps == 0
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn steps(&self) -> usize {
        self.steps
    }
}

// Where a step that is still to be made will stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewStepLanding {
    waits: Vec<String>,
}

impl NewStepLanding {
    pub fn new(waits: Vec<String>) -> NewStepLanding {
        NewStepLanding { waits }
    }

    // The names of the steps it will wait for, in authored order.
    pub fn waits(&self) -> &[String] {
        &self.waits
    }

    pub fn state(&self) -> StepState {
        match self.waits.is_empty() {
            true => StepState::Available,
            false => StepState::Locked,
        }
    }
}

// One roadmap as the phone held it at one moment, with all that its Board shows of each step, so that the words being typed ask nothing of the store.
pub struct OpenRoadmap {
    account: Account,
    tree: TreeId,
    counts: Counts,
    rows: Vec<Arc<BoardRow>>,
    names: RoadmapNames,
    is_list_whole: bool,
    beside: Beside,
}

impl OpenRoadmap {
    // None of a roadmap that does not stand or was not read. Until the person's list is whole, one that a step opens may still come.
    pub fn new(
        account: Account,
        names: &RoadmapNames,
        tree: TreeId,
        is_list_whole: bool,
    ) -> Option<OpenRoadmap> {
        let roadmap = account.roadmap(tree)?;
        let counts = account.counts(tree)?;
        let rows = OpenRoadmap::board_rows(&account, names, roadmap, is_list_whole)?;

        Some(OpenRoadmap {
            account,
            tree,
            counts,
            rows,
            names: names.clone(),
            is_list_whole,
            beside: Beside::default(),
        })
    }

    // One that somebody shows, as its readers see it: with how far its owner is, and without what nobody tells them, which is where a step of another owns it and what is in those that its own steps open. None of one that is not shown.
    pub fn for_readers(
        roadmap: Roadmap,
        progress: Option<&OwnersProgress>,
    ) -> Result<Option<OpenRoadmap>, AccountError> {
        let tree = roadmap.tree();
        let Some(meta) = roadmap.meta().cloned() else {
            return Ok(None);
        };

        let planted = OwnersProgress::planted(roadmap.steps());
        let progress = progress.unwrap_or(&planted);
        let reach = meta.reach();
        let shown =
            roadmap.with_meta(meta.with_visibility(reach)).with_marks(progress.marks().to_vec());

        let trees = vec![Tree::new(tree, None)];
        let account = Account::new(AccountId::new("owner"), trees, vec![shown])?;
        let account = account.with_told(progress.subtrees().clone());
        Ok(OpenRoadmap::new(
            account,
            &RoadmapNames::default(),
            tree,
            false,
        ))
    }

    pub fn with_beside(self, beside: Beside) -> OpenRoadmap {
        OpenRoadmap { beside, ..self }
    }

    // What it and all that was read with it are called, for when one of them is gone.
    pub fn known_names(&self, binding: Option<Binding>) -> KnownNames {
        KnownNames::new(binding, &self.account)
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn title(&self) -> &str {
        self.account.title(self.tree).unwrap_or_default()
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    // Whether a step of another roadmap owns it, so that it is copied with that one alone.
    pub fn is_subtree(&self) -> bool {
        let meta = self.account.roadmap(self.tree).and_then(Roadmap::meta);

        meta.is_some_and(|meta| meta.parent().is_some())
    }

    pub fn row(&self, step: &StepId) -> Option<&Arc<BoardRow>> {
        self.rows.iter().find(|row| row.step() == step)
    }

    // Every step that is there, in authored order.
    pub fn rows(&self) -> &[Arc<BoardRow>] {
        &self.rows
    }

    // What happened to its steps, or to one of them alone.
    pub fn activity(&self, step: Option<&StepId>) -> Activity {
        match step {
            Some(step) => Activity::new(self.row(step).map(slice::from_ref).unwrap_or_default()),
            None => Activity::new(&self.rows),
        }
    }

    // What of the person's own met what another device did, and they have yet to be told.
    pub fn landed(&self) -> &[Landed] {
        &self.beside.landed
    }

    // None of a step that is not there.
    pub fn page(&self, step: &StepId) -> Option<StepPage> {
        let row = self.row(step)?;
        let roadmap = self.account.roadmap(self.tree)?;
        let completed = self.account.completed_steps(self.tree);
        let graph = FollowGraph::new(roadmap, &completed);

        let requires = self.linked(&graph, step, Side::Requires);
        let opens = self.linked(&graph, step, Side::Opens);
        let draft = self.beside.drafts.draft(step).cloned().unwrap_or_default();
        let effects = Effects::new(&graph, slice::from_ref(step));
        Some(
            StepPage::new(Arc::clone(row))
                .with_links(roadmap.step(step)?.links().to_vec())
                .with_neighbours(self.rows_of(&requires), self.rows_of(&opens))
                .with_relocks(effects.relocks().len())
                .with_set_aside(effects.set_aside().map(|steps| steps.len()))
                .with_workspace(self.beside.workspaces.step(step).clone())
                .with_draft(draft),
        )
    }

    // A step that is still to be made, as its page will show it. Of what was chosen, a step that is gone since is left out.
    pub fn new_page(&self, step: &NewStep) -> StepPage {
        let steps = |chosen: &[StepId]| self.rows_of(&chosen.iter().cloned().collect());
        let opened = step.roadmap().map(|opened| {
            let is_read = self.account.roadmap(opened).is_some();
            let status = OpeningStatus::new(self.account.standing(opened), is_read);
            let opening = Opening::new(step.id().clone(), OpeningKind::Pointer, opened, status);

            OpenedRoadmap::new(
                &self.account,
                &self.names,
                self.tree,
                &opening,
                self.is_list_whole,
            )
        });

        let drawn = Step::new(step.id().clone(), RecordStamp::Unstamped).with_color(step.hue());
        let row = BoardRow::new(&drawn, self.landing(step.requires()).state()).with_opens(opened);
        StepPage::new(Arc::new(row))
            .with_links(step.links().to_vec())
            .with_neighbours(steps(step.requires()), steps(step.opens()))
    }

    // The other steps a step may follow, or may be followed by, that hold the words.
    pub fn choices(&self, chosen_for: &LinkedStep, side: Side, words: &str) -> Option<StepChoices> {
        let roadmap = self.account.roadmap(self.tree)?;
        let graph = FollowGraph::new(roadmap, &[]);
        let standing = match chosen_for {
            LinkedStep::Standing(step) => Some(step),
            LinkedStep::New(_) => None,
        };
        if standing.is_some_and(|step| !graph.is_present(step)) {
            return None;
        }

        let linked = match (chosen_for, side) {
            (LinkedStep::Standing(step), side) => self.linked(&graph, step, side),
            (LinkedStep::New(step), Side::Requires) => step.requires().iter().cloned().collect(),
            (LinkedStep::New(step), Side::Opens) => step.opens().iter().cloned().collect(),
        };
        let looping: Vec<&Step> = match (chosen_for, side) {
            (LinkedStep::Standing(step), Side::Requires) => graph.after(step),
            (LinkedStep::Standing(step), Side::Opens) => graph.before(step),
            (LinkedStep::New(step), Side::Requires) => {
                step.opens().iter().flat_map(|opened| graph.after(opened)).collect()
            }
            (LinkedStep::New(step), Side::Opens) => {
                step.requires().iter().flat_map(|required| graph.before(required)).collect()
            }
        };
        let looping: BTreeSet<StepId> = looping.iter().map(|step| step.id().clone()).collect();

        let query = BoardQuery::default().with_words(words);
        let found = self.rows.iter().filter(|row| Some(row.step()) != standing && query.finds(row));
        let (looping, open): (Vec<_>, Vec<_>) = found
            .cloned()
            .partition(|row| looping.contains(row.step()) && !linked.contains(row.step()));
        Some(StepChoices::new(open, linked, looping))
    }

    fn linked(&self, graph: &FollowGraph<'_>, step: &StepId, side: Side) -> BTreeSet<StepId> {
        match side {
            Side::Requires => {
                let followed = graph.followed(step).into_iter();
                followed.map(|followed| followed.step().id().clone()).collect()
            }
            Side::Opens => {
                let followers = Effects::new(graph, slice::from_ref(step)).followers();
                followers.into_iter().cloned().collect()
            }
        }
    }

    fn rows_of(&self, steps: &BTreeSet<StepId>) -> Vec<Arc<BoardRow>> {
        self.rows.iter().filter(|row| steps.contains(row.step())).cloned().collect()
    }

    pub fn board(&self, query: &BoardQuery) -> Board {
        let branch = query.branch().and_then(|step| self.branch(step));

        Board::new(self.counts, &self.rows, branch.as_ref(), query)
    }

    // Its Graph, which keeps the seats of an earlier one while no step has come, gone or changed its place.
    pub fn graph(&self, earlier: Option<&RoadmapGraph>) -> Result<RoadmapGraph, Unseated> {
        let Some(roadmap) = self.account.roadmap(self.tree) else {
            return Err(Unseated::Unfit);
        };
        let completed = self.account.completed_steps(self.tree);

        RoadmapGraph::new(&self.rows, &FollowGraph::new(roadmap, &completed), earlier)
    }

    // The kinds a step may be given: those that have a name, and then each hue that is left.
    pub fn kinds(&self) -> Vec<LegendRow> {
        let Some(roadmap) = self.account.roadmap(self.tree) else {
            return Vec::new();
        };
        let legend = Legend::new(roadmap);

        let choices = legend.choices().into_iter();
        choices.map(|entry| LegendRow::new(entry, legend.owner(entry.hue()))).collect()
    }

    // What the roadmap says of itself beside its steps.
    pub fn details(&self) -> Option<RoadmapDetails> {
        RoadmapDetails::new(&self.account, self.tree)
    }

    // None where the roadmap at the top was not read.
    pub fn sharing(&self) -> Option<RoadmapSharing> {
        RoadmapSharing::new(&self.account, self.tree)
    }

    // Where others open it, or one of its steps. None where only its owner can.
    pub fn link(&self, step: Option<&StepId>, origin: &AppOrigin) -> Option<String> {
        self.sharing().filter(|sharing| sharing.is_public())?;

        Some(match step {
            Some(step) => origin.step_url(self.tree, false, step),
            None => origin.tree_url(self.tree, false),
        })
    }

    // The roadmap as a file that a new one can be made of, under the name it is shown by.
    pub fn exported(&self, shown_name: &str) -> Option<ExportedRoadmap> {
        let roadmap = self.account.roadmap(self.tree)?;
        let graph = FollowGraph::new(roadmap, &[]);

        Some(ExportedRoadmap::new(
            self.title(),
            shown_name,
            &graph,
            &self.rows,
        ))
    }

    // The kinds that narrow a Board, which are none where its steps wear one hue.
    pub fn filters(&self) -> Vec<LegendRow> {
        let Some(roadmap) = self.account.roadmap(self.tree) else {
            return Vec::new();
        };
        let legend = Legend::new(roadmap);

        let filters = legend.filters().into_iter();
        filters.map(|entry| LegendRow::new(entry, legend.owner(entry.hue()))).collect()
    }

    // Where a new step stands that follows these.
    pub fn landing(&self, follows: &[StepId]) -> NewStepLanding {
        let Some(roadmap) = self.account.roadmap(self.tree) else {
            return NewStepLanding::new(Vec::new());
        };
        let completed = self.account.completed_steps(self.tree);
        let graph = FollowGraph::new(roadmap, &completed);

        let waits = Effects::new(&graph, follows).waits();
        let waits = waits.into_iter().filter_map(|step| self.row(step));
        NewStepLanding::new(waits.map(|row| row.label().to_owned()).collect())
    }

    // The steps that were not there yet at an earlier moment, in authored order.
    pub fn steps_since(&self, earlier: &OpenRoadmap) -> Vec<&StepId> {
        let held: BTreeSet<&StepId> = earlier.rows.iter().map(|row| row.step()).collect();
        let steps = self.rows.iter().map(|row| row.step());

        steps.filter(|step| !held.contains(step)).collect()
    }

    // Whether there is room for one more step.
    pub fn takes_steps(&self) -> bool {
        let roadmap = self.account.roadmap(self.tree);

        roadmap.is_some_and(|roadmap| {
            roadmap.refuse_growth(Capacity::Steps, roadmap.present_steps() + 1).is_ok()
        })
    }

    // A copied text read into this roadmap, under its first step. None where it holds no step.
    pub fn pasted(&self, text: &str) -> Option<PastedSteps> {
        let roadmap = self.account.roadmap(self.tree)?;
        let completed = self.account.completed_steps(self.tree);

        PastedSteps::new(text, &FollowGraph::new(roadmap, &completed))
    }

    fn branch(&self, step: &StepId) -> Option<BTreeSet<StepId>> {
        let roadmap = self.account.roadmap(self.tree)?;
        let completed = self.account.completed_steps(self.tree);
        let branch = FollowGraph::new(roadmap, &completed).branch(step)?;

        Some(branch.into_iter().map(|step| step.id().clone()).collect())
    }

    fn board_rows(
        account: &Account,
        names: &RoadmapNames,
        roadmap: &Roadmap,
        is_list_whole: bool,
    ) -> Option<Vec<Arc<BoardRow>>> {
        let tree = roadmap.tree();
        let progress = Progress::new(account, tree)?;
        let dates: BTreeMap<&StepId, Option<EpochMillis>> =
            progress.completed().iter().map(|dated| (dated.step(), dated.at())).collect();

        // One that cannot be found is shown too, though the step's own mark counts then.
        let openings = account.openings(tree).into_iter();
        let openings: BTreeMap<&StepId, &Opening> =
            openings.map(|opening| (opening.step(), opening)).collect();

        let completed = account.completed_steps(tree);
        let graph = FollowGraph::new(roadmap, &completed);
        let debt = Debt::new(&graph);
        let kept = Effects::new(&graph, &[]).kept();

        let rows = graph.steps().iter().filter_map(|step| {
            let state = graph.state(step.id())?;
            let unmet = graph.unmet(step.id());
            let needs = match (state, unmet.split_first()) {
                (StepState::Locked, Some((first, others))) => {
                    let to_go = debt.owed(step.id()).len();
                    Some(Needs::new(first, others.len(), to_go))
                }
                (StepState::Locked, None) | (StepState::Available | StepState::Complete, _) => None,
            };

            let opening = openings.get(step.id());
            let opens = opening
                .map(|opening| OpenedRoadmap::new(account, names, tree, opening, is_list_whole));

            let row = BoardRow::new(step, state)
                .with_completed_at(dates.get(step.id()).copied().flatten())
                .with_needs(needs)
                .with_unlocks(Unlocks::new(&graph.unlocks(step.id())))
                .with_opens(opens)
                .with_takes_mark(roadmap.takes_mark(step.id()))
                .with_is_kept(kept == Some(step.id()));
            Some(Arc::new(row))
        });
        Some(rows.collect())
    }
}

#[cfg(test)]
mod tests {
    use device_kit::service_call::ServiceAnswer;
    use product_roadmap::account::OpeningStatus;
    use product_roadmap::ids::FracKey;
    use product_roadmap::records::{Branch, Edge, Hue, MarkStatus, Meta, Parent, Visibility};
    use product_roadmap::time::RecordStamp;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};

    use crate::board::{BoardColumn, BoardOrder};

    use super::*;

    fn asked(query: &Value) -> BoardQuery {
        let step = |member: &str| query[member].as_str().map(|id| StepId::new(id).unwrap());
        let orders = [BoardOrder::Nearest, BoardOrder::Newest, BoardOrder::Oldest];
        let order = query["sort"].as_str().unwrap_or("roadmap");
        let kinds = query["kinds"].as_array().into_iter().flatten();
        let hue = |kind: &Value| Hue::palette().into_iter().find(|hue| kind == hue.name()).unwrap();

        BoardQuery::new(orders.into_iter().find(|known| known.name() == order).unwrap())
            .with_kinds(kinds.map(hue).collect())
            .with_words(query["search"].as_str().unwrap_or_default())
            .with_branch(step("branch"))
            .with_done_expanded(query["doneExpanded"].as_bool().unwrap_or(false))
            .with_revealed(step("reveal"))
    }

    fn column(name: &str, column: &BoardColumn) -> Value {
        let ids = |count: usize| -> Vec<String> {
            let rows = column.window(0, count).iter();
            rows.map(|row| row.step().as_str().to_owned()).collect()
        };

        json!({
            "name": name,
            "count": column.count(),
            "ids": ids(column.count()),
            "shown": ids(column.shown()),
            "folded": column.is_folded(),
        })
    }

    fn card(row: &BoardRow) -> Value {
        let name = match row.state() {
            StepState::Locked => "locked",
            StepState::Available => "upNext",
            StepState::Complete => "done",
        };
        let needs = row.needs().map(|needs| {
            json!({ "first": needs.first().as_str(), "extra": needs.extra(), "toGo": needs.to_go() })
        });
        let unlocks = row.unlocks().filter(|_| row.state() == StepState::Available);
        let unlocks = unlocks.map(
            |unlocks| json!({ "first": unlocks.steps()[0].as_str(), "extra": unlocks.extra() }),
        );

        json!({
            "id": row.step().as_str(),
            "column": name,
            "needs": needs,
            "unlocks": unlocks,
            "unlockCount": row.unlocks().map_or(0, |unlocks| unlocks.steps().len()),
        })
    }

    fn answer(open: &OpenRoadmap, query: &Value) -> Value {
        let board = open.board(&asked(query));
        let recovery: Vec<&str> = board.recovery().iter().map(|part| part.name()).collect();
        let recovery = match recovery[..] {
            [] => None,
            [one] => Some(one),
            _ => Some("both"),
        };
        let revealing = board.revealing().map(|parts| -> serde_json::Map<String, Value> {
            let cleared = |name: &str| match name {
                "kinds" => json!([]),
                "search" => json!(""),
                _ => Value::Null,
            };
            parts.iter().map(|part| (part.name().to_owned(), cleared(part.name()))).collect()
        });
        let kept =
            open.rows().iter().filter(|row| board.column(row.state()).place(row.step()).is_some());

        json!({
            "overall": { "done": board.overall().done(), "total": board.overall().total() },
            "sort": board.order().name(),
            "branch": board.branch().map(StepId::as_str),
            "recovery": recovery,
            "columns": [
                column("locked", board.column(StepState::Locked)),
                column("upNext", board.column(StepState::Available)),
                column("done", board.column(StepState::Complete)),
            ],
            "cards": kept.map(|row| card(row)).collect::<Vec<Value>>(),
            "revealing": revealing,
        })
    }

    #[test]
    fn the_board_answers_every_query_as_the_shared_cases_say() {
        let cases = include_str!("../../../../api-contract/roadmap/domain/board.json");
        let cases: Vec<Value> = serde_json::from_str(cases).unwrap();

        for case in &cases {
            let input = &case["input"];
            let trees = input.get("trees").cloned().unwrap_or_else(|| json!([input["tree"]]));
            let records: Vec<RoadmapRecord> = serde_json::from_value(trees).unwrap();
            let named = input["tree"].as_str().or(input["tree"]["id"].as_str()).unwrap_or_default();
            let names = Names::new(&records, None).unwrap();
            let account = RoadmapRecord::account(&records, &names).unwrap();

            let open = OpenRoadmap::new(
                account,
                &RoadmapNames::default(),
                names.id(named).unwrap(),
                true,
            )
            .unwrap();
            assert_eq!(
                answer(&open, &input["query"]),
                case["expect"],
                "{}",
                case["name"]
            );
        }
        assert_eq!(cases.len(), 14);
    }

    fn account(trees: Value) -> (Account, Names) {
        let records: Vec<RoadmapRecord> = serde_json::from_value(trees).unwrap();
        let names = Names::new(&records, Some("Gone")).unwrap();

        (RoadmapRecord::account(&records, &names).unwrap(), names)
    }

    #[test]
    fn a_roadmap_under_a_step_elsewhere_says_where_it_stands_and_whether_its_name_is_enough() {
        let trees = |other: &str| {
            json!([
                { "id": "Year", "meta": { "title": "Year" },
                  "nodes": [{ "id": "big", "label": "Small roadmap", "branch": "Small" }] },
                { "id": "Small", "parent": { "tree": "Year", "step": "big" }, "nodes": [] },
                { "id": "Here", "meta": { "title": other }, "nodes": [{ "id": "one" }],
                  "pointers": [{ "node": "one", "opens": "Small" }] },
            ])
        };
        let opened = |other: &str, tree: &str| {
            let (account, names) = account(trees(other));
            let shared = RoadmapNames::new(&account);
            let open = OpenRoadmap::new(account, &shared, names.id(tree).unwrap(), true).unwrap();
            let opened = open.rows()[0].opens().unwrap();
            let words = |words: Option<&str>| words.map(str::to_owned);
            (
                words(opened.title()),
                words(opened.home()),
                opened.has_namesake(),
                opened.is_owned(),
            )
        };

        let said = |has_namesake| {
            (
                Some("Small roadmap".to_owned()),
                Some("Year".to_owned()),
                has_namesake,
                false,
            )
        };
        assert_eq!(opened("Second roadmap", "Here"), said(false));
        assert_eq!(opened("Small roadmap", "Here"), said(true));
        assert_eq!(opened("Second roadmap", "Year"), (None, None, false, true));
    }

    #[test]
    fn a_step_that_opens_a_roadmap_says_which_and_how_far_that_one_is() {
        let (account, names) = account(json!([
            { "id": "Home", "nodes": [{ "id": "big", "label": "Big task" }, { "id": "small" },
                { "id": "own", "label": "Small roadmap", "branch": "Below" }, { "id": "back" }],
              "pointers": [{ "node": "big", "opens": "Away" }, { "node": "back", "opens": "Loop" }] },
            { "id": "Away", "meta": { "title": "Second roadmap" }, "nodes": [{ "id": "first" }, { "id": "second" }],
              "marks": [{ "node": "first", "status": "complete" }] },
            { "id": "Below", "parent": { "tree": "Home", "step": "own" }, "nodes": [{ "id": "one" }] },
            { "id": "Loop", "meta": { "title": "Last roadmap" }, "nodes": [{ "id": "home" }],
              "pointers": [{ "node": "home", "opens": "Home" }] },
        ]));

        let open = OpenRoadmap::new(
            account,
            &RoadmapNames::default(),
            names.id("Home").unwrap(),
            true,
        )
        .unwrap();
        let opens = open.rows().iter().filter_map(|row| {
            let opened = row.opens()?;
            let step = row.step().as_str();
            Some((
                step,
                names.name(opened.tree()),
                opened.title(),
                opened.counts(),
                opened.loops_back(),
            ))
        });
        let mut opens: Vec<_> = opens.collect();
        opens.sort_by_key(|(step, ..)| *step);
        assert_eq!(
            opens,
            [
                (
                    "back",
                    "Loop",
                    Some("Last roadmap"),
                    Some(Counts::new(0, 1)),
                    true
                ),
                (
                    "big",
                    "Away",
                    Some("Second roadmap"),
                    Some(Counts::new(1, 2)),
                    false
                ),
                ("own", "Below", None, Some(Counts::new(0, 1)), false),
            ]
        );
    }

    #[test]
    fn the_readers_of_a_roadmap_see_how_far_its_owner_is_and_what_it_was_planted_with_until_then() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let below = TreeId::new("t_0000000000000002").unwrap();
        let step = |id: &str| {
            Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_label(id.to_owned())
                .with_ord(FracKey::new(id))
        };
        let shown = |parent: Option<Parent>| {
            let meta = Meta::new("Original roadmap".to_owned())
                .with_visibility(Visibility::Private)
                .with_reach(Visibility::Public)
                .with_parent(parent);
            let subtree = Branch::new(below, RecordStamp::Unstamped);
            let steps = vec![
                step("big"),
                step("last"),
                step("small").with_branch(Some(subtree)),
                step("start").with_status(Some(MarkStatus::Complete)),
            ];
            let edges = [("start", "big"), ("small", "last")];
            let edges = edges
                .map(|(from, to)| Edge::new(StepId::new(from).unwrap(), StepId::new(to).unwrap()));
            Roadmap::new(
                tree,
                Some(meta),
                steps,
                edges.to_vec(),
                vec![],
                vec![],
                vec![],
            )
            .unwrap()
        };
        let stands = |open: &OpenRoadmap| -> Vec<(String, StepState)> {
            let rows = open.rows().iter();
            rows.map(|row| (row.label().to_owned(), row.state())).collect()
        };
        let named = |stands: [(&str, StepState); 4]| {
            stands.map(|(label, state)| (label.to_owned(), state)).to_vec()
        };

        let open = OpenRoadmap::for_readers(shown(None), None).unwrap().unwrap();
        assert_eq!(
            stands(&open),
            named([
                ("big", StepState::Available),
                ("last", StepState::Locked),
                ("small", StepState::Available),
                ("start", StepState::Complete),
            ])
        );
        let origin = AppOrigin::new("https://windmill.works");
        assert_eq!(
            open.link(None, &origin).as_deref(),
            Some("https://windmill.works/t/t_0000000000000001")
        );
        assert!(!open.is_subtree());

        let body = r#"{"marks":[{"node":"big","status":"complete","at":"3000:1:phone","markedAt":4000}],
            "subtrees":[{"node":"small","tree":"t_0000000000000002","done":2,"total":2}]}"#;
        let answer = ServiceAnswer::new(Some((200, body.as_bytes())));
        let progress = OwnersProgress::heard(answer).unwrap();
        let open = OpenRoadmap::for_readers(shown(None), Some(&progress)).unwrap().unwrap();
        assert_eq!(
            stands(&open),
            named([
                ("big", StepState::Complete),
                ("last", StepState::Available),
                ("small", StepState::Complete),
                ("start", StepState::Available),
            ])
        );
        let opened = open.rows()[2].opens().unwrap();
        assert_eq!(opened.counts(), Some(Counts::new(2, 2)));

        let parent = Parent::new(below, StepId::new("big").unwrap());
        let open = OpenRoadmap::for_readers(shown(Some(parent)), None).unwrap().unwrap();
        assert!(open.is_subtree());

        let nothing = Roadmap::new(tree, None, vec![], vec![], vec![], vec![], vec![]).unwrap();
        assert!(OpenRoadmap::for_readers(nothing, None).unwrap().is_none());
    }

    #[test]
    fn a_new_step_lands_locked_by_what_is_not_done_of_the_steps_it_follows() {
        let steps =
            json!([{ "id": "done", "label": "Done task" }, { "id": "big", "label": "Big task" }]);
        let marks = json!([{ "node": "done", "status": "complete" }]);
        let (account, names) = account(json!([{ "id": "Home", "nodes": steps, "marks": marks }]));
        let open = OpenRoadmap::new(
            account,
            &RoadmapNames::default(),
            names.id("Home").unwrap(),
            true,
        )
        .unwrap();
        let landing = |follows: &[&str]| {
            let follows: Vec<StepId> = follows.iter().map(|id| StepId::new(id).unwrap()).collect();
            let landing = open.landing(&follows);
            (landing.state(), landing.waits().to_vec())
        };

        assert_eq!(landing(&[]), (StepState::Available, vec![]));
        assert_eq!(
            landing(&["done", "missing"]),
            (StepState::Available, vec![])
        );
        let big = vec!["Big task".to_owned()];
        assert_eq!(landing(&["done", "big"]), (StepState::Locked, big));
    }

    #[test]
    fn the_one_step_a_roadmap_starts_with_is_kept_and_no_other() {
        let kept = |links: Value| -> Vec<String> {
            let steps = json!([{ "id": "big" }, { "id": "small" }]);
            let (account, names) =
                account(json!([{ "id": "Home", "nodes": steps, "edges": links }]));
            let open = OpenRoadmap::new(
                account,
                &RoadmapNames::default(),
                names.id("Home").unwrap(),
                true,
            )
            .unwrap();
            let kept = open.rows().iter().filter(|row| row.is_kept());
            kept.map(|row| row.step().as_str().to_owned()).collect()
        };

        assert_eq!(kept(json!([{ "from": "big", "to": "small" }])), ["big"]);
        assert_eq!(kept(json!([])), Vec::<String>::new());
    }

    #[test]
    fn a_steps_page_shows_what_it_waits_for_first_and_offers_no_step_that_closes_a_loop() {
        let trees = json!([{
            "id": "Original",
            "nodes": [
                { "id": "done" }, { "id": "waiting", "label": "Waiting" }, { "id": "ready" }, { "id": "big" },
                { "id": "last" }, { "id": "other" },
            ],
            "edges": [
                { "from": "ready", "to": "waiting" }, { "from": "done", "to": "big" },
                { "from": "waiting", "to": "big" }, { "from": "ready", "to": "big" },
                { "from": "big", "to": "last" },
            ],
            "marks": [{ "node": "done", "status": "complete" }],
        }]);
        let (account, names) = account(trees);
        let open = OpenRoadmap::new(
            account,
            &RoadmapNames::default(),
            names.id("Original").unwrap(),
            true,
        )
        .unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let ids = |rows: &[Arc<BoardRow>]| -> Vec<String> {
            rows.iter().map(|row| row.step().as_str().to_owned()).collect()
        };

        let standing = |id: &str| LinkedStep::Standing(step(id));
        let page = open.page(&step("big")).unwrap();
        assert_eq!(ids(page.requires()), ["ready", "waiting", "done"]);
        assert_eq!(ids(page.opens()), ["last"]);
        assert_eq!(open.page(&step("missing")), None);

        let requires = open.choices(&standing("big"), Side::Requires, "").unwrap();
        assert_eq!(ids(requires.rows()), ["other", "ready", "waiting", "done"]);
        assert_eq!(ids(requires.looping()), ["last"]);
        let is_linked = |id: &str| requires.is_linked(&step(id));
        assert_eq!(["ready", "other"].map(is_linked), [true, false]);
        let led = requires.clone().with_leading(&[step("done"), step("waiting")]);
        assert_eq!(ids(led.rows()), ["waiting", "done", "other", "ready"]);

        let opens = open.choices(&standing("ready"), Side::Opens, "").unwrap();
        assert_eq!(
            ids(opens.rows()),
            ["other", "big", "last", "waiting", "done"]
        );
        assert_eq!(ids(opens.looping()), Vec::<String>::new());
        let last = open.choices(&standing("last"), Side::Opens, "WAIT").unwrap();
        assert_eq!(ids(last.rows()), Vec::<String>::new());
        assert_eq!(ids(last.looping()), ["waiting"]);

        let new = NewStep::new(step("new")).with_requires(vec![step("waiting")]);
        let new = LinkedStep::New(new.with_opens(vec![step("big")]));
        let requires = open.choices(&new, Side::Requires, "").unwrap();
        assert_eq!(ids(requires.rows()), ["other", "ready", "waiting", "done"]);
        assert_eq!(ids(requires.looping()), ["big", "last"]);
        assert!(requires.is_linked(&step("waiting")) && !requires.is_linked(&step("big")));
        let opens = open.choices(&new, Side::Opens, "").unwrap();
        assert_eq!(ids(opens.looping()), ["ready", "waiting"]);
        assert!(opens.is_linked(&step("big")));
    }

    #[test]
    fn a_new_steps_page_shows_what_was_chosen_as_it_stands_now() {
        let trees = json!([
            { "id": "Original", "nodes": [{ "id": "big" }, { "id": "small" }, { "id": "last" }], "edges": [] },
            { "id": "Other", "meta": { "title": "Other roadmap" }, "nodes": [{ "id": "upper" }] },
        ]);
        let (account, names) = account(trees);
        let tree = names.id("Original").unwrap();
        let open = OpenRoadmap::new(account, &RoadmapNames::default(), tree, true).unwrap();
        let steps = |ids: &[&str]| ids.iter().map(|id| StepId::new(id).unwrap()).collect();
        let new = NewStep::new(StepId::new("new").unwrap());

        let page = open.new_page(&new);
        assert_eq!(page.row().hue(), Hue::Sky);
        assert_eq!(page.row().state(), StepState::Available);
        assert_eq!(page.row().opens(), None);

        let placed = new
            .with_hue(Hue::Plum)
            .with_requires(steps(&["small", "missing"]))
            .with_opens(steps(&["last"]))
            .with_roadmap(names.id("Other").ok());
        let page = open.new_page(&placed);
        let ids = |rows: &[Arc<BoardRow>]| -> Vec<String> {
            rows.iter().map(|row| row.step().as_str().to_owned()).collect()
        };
        assert_eq!(page.row().hue(), Hue::Plum);
        assert_eq!(page.row().state(), StepState::Locked);
        assert_eq!(ids(page.requires()), ["small"]);
        assert_eq!(ids(page.opens()), ["last"]);
        let opened = page.row().opens().unwrap();
        assert_eq!(opened.title(), Some("Other roadmap"));
        assert_eq!(opened.status(), OpeningStatus::Loaded);
    }

    #[test]
    fn a_roadmap_that_is_gone_is_told_from_one_that_is_still_on_its_way() {
        let trees = json!([
            { "id": "Here", "nodes": [{ "id": "big" }] },
            { "id": "Deleted", "present": false },
            { "id": "Coming", "read": "unread" },
            { "id": "Below", "parent": { "tree": "Coming", "step": "big" }, "nodes": [] },
        ]);
        let said = |name: &str, is_list_whole: bool| {
            let (account, names) = account(trees.clone());
            let id = names.id(name).unwrap();
            match Asked::new(
                None,
                account,
                RoadmapNames::default(),
                id,
                Beside::default(),
                Outstanding::new(is_list_whole, Awaits::Network),
            ) {
                Asked::Missing => "missing",
                Asked::OnItsWay(Awaits::Network) => "on its way",
                Asked::OnItsWay(Awaits::Answers | Awaits::SignIn | Awaits::Update) => "misled",
                Asked::Open(_) => "open",
            }
        };

        let asked = ["Here", "Deleted", "Gone", "Coming", "Below"];
        assert_eq!(
            asked.map(|name| said(name, true)),
            ["open", "missing", "missing", "on its way", "on its way"]
        );
        // One that is not known may be in the part of the list that is still to come.
        assert_eq!(
            asked.map(|name| said(name, false)),
            ["open", "missing", "on its way", "on its way", "on its way"]
        );
    }

    #[test]
    fn a_step_whose_roadmap_the_phone_does_not_know_waits_for_the_rest_of_the_list() {
        let trees = json!([
            {
                "id": "Original",
                "nodes": [{ "id": "deleted" }, { "id": "unknown" }],
                "pointers": [
                    { "node": "deleted", "opens": "Deleted" },
                    { "node": "unknown", "opens": "Unknown" },
                ],
            },
            { "id": "Deleted", "present": false },
        ]);
        let opened = |is_list_whole: bool| {
            let (account, names) = account(trees.clone());
            let tree = names.id("Original").unwrap();
            let open = OpenRoadmap::new(account, &RoadmapNames::default(), tree, is_list_whole);
            let open = open.unwrap();
            ["deleted", "unknown"].map(|step| {
                open.row(&StepId::new(step).unwrap()).unwrap().opens().unwrap().status()
            })
        };

        assert_eq!(
            opened(true),
            [OpeningStatus::Dangling, OpeningStatus::Unknown]
        );
        assert_eq!(
            opened(false),
            [OpeningStatus::Dangling, OpeningStatus::Unread]
        );
    }
}
