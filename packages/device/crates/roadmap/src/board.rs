use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::sync::Arc;

use product_roadmap::account::{Counts, OpeningStatus};
use product_roadmap::folders::FolderName;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::graph::StepState;
use product_roadmap::records::{Hue, Step};
use product_roadmap::time::EpochMillis;

// Why a step is locked: the first step it still follows, how many more, and how many stand before it however far back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    first: StepId,
    first_label: String,
    extra: usize,
    to_go: usize,
}

impl Needs {
    pub fn new(first: &Step, extra: usize, to_go: usize) -> Needs {
        Needs {
            first: first.id().clone(),
            first_label: first.label().to_owned(),
            extra,
            to_go,
        }
    }

    pub fn first(&self) -> &StepId {
        &self.first
    }

    pub fn first_label(&self) -> &str {
        &self.first_label
    }

    pub fn extra(&self) -> usize {
        self.extra
    }

    pub fn to_go(&self) -> usize {
        self.to_go
    }
}

// The roadmap a step opens, and how far it is done where the phone has read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenedRoadmap {
    tree: TreeId,
    status: OpeningStatus,
    counts: Option<Counts>,
}

impl OpenedRoadmap {
    pub fn new(tree: TreeId, status: OpeningStatus, counts: Option<Counts>) -> OpenedRoadmap {
        OpenedRoadmap {
            tree,
            status,
            counts,
        }
    }

    pub fn tree(self) -> TreeId {
        self.tree
    }

    pub fn status(self) -> OpeningStatus {
        self.status
    }

    pub fn counts(self) -> Option<Counts> {
        self.counts
    }
}

// A step as the Board shows it, whatever the Board is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardRow {
    step: StepId,
    label: String,
    icon: String,
    hue: Hue,
    description: String,
    created_at: Option<EpochMillis>,
    completed_at: Option<EpochMillis>,
    state: StepState,
    needs: Option<Needs>,
    unlocks: Vec<StepId>,
    opens: Option<OpenedRoadmap>,
    takes_mark: bool,
}

impl BoardRow {
    pub fn new(step: &Step, state: StepState) -> BoardRow {
        BoardRow {
            step: step.id().clone(),
            label: step.label().to_owned(),
            icon: step.icon().to_owned(),
            hue: step.color(),
            description: step.description().to_owned(),
            created_at: step.created_at(),
            completed_at: None,
            state,
            needs: None,
            unlocks: Vec::new(),
            opens: None,
            takes_mark: true,
        }
    }

    pub fn with_completed_at(self, completed_at: Option<EpochMillis>) -> BoardRow {
        BoardRow {
            completed_at,
            ..self
        }
    }

    pub fn with_needs(self, needs: Option<Needs>) -> BoardRow {
        BoardRow { needs, ..self }
    }

    pub fn with_unlocks(self, unlocks: Vec<StepId>) -> BoardRow {
        BoardRow { unlocks, ..self }
    }

    pub fn with_opens(self, opens: Option<OpenedRoadmap>) -> BoardRow {
        BoardRow { opens, ..self }
    }

    pub fn with_takes_mark(self, takes_mark: bool) -> BoardRow {
        BoardRow { takes_mark, ..self }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn icon(&self) -> &str {
        &self.icon
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn completed_at(&self) -> Option<EpochMillis> {
        self.completed_at
    }

    pub fn state(&self) -> StepState {
        self.state
    }

    // None but of a locked step.
    pub fn needs(&self) -> Option<&Needs> {
        self.needs.as_ref()
    }

    // The steps that wait for this one alone, in authored order.
    pub fn unlocks(&self) -> &[StepId] {
        &self.unlocks
    }

    pub fn opens(&self) -> Option<OpenedRoadmap> {
        self.opens
    }

    // Whether a person may say it is done or not. One that opens a roadmap is as done as that one.
    pub fn takes_mark(&self) -> bool {
        self.takes_mark
    }
}

// How Up next and Locked are ordered. Done is always the newest completed first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoardOrder {
    #[default]
    Nearest,
    Newest,
    Oldest,
}

impl BoardOrder {
    pub fn name(self) -> &'static str {
        match self {
            BoardOrder::Nearest => "roadmap",
            BoardOrder::Newest => "newest",
            BoardOrder::Oldest => "oldest",
        }
    }

    // Steps that tie keep the order they came in, which is the authored one, and a step without a time comes last.
    fn arrange(self, rows: &mut [Arc<BoardRow>]) {
        match self {
            BoardOrder::Nearest => rows.sort_by_key(|row| {
                let to_go = row.needs().map_or(0, Needs::to_go);
                (to_go, Reverse(row.unlocks.len()))
            }),
            BoardOrder::Newest => rows.sort_by_key(|row| Reverse(row.created_at)),
            BoardOrder::Oldest => {
                rows.sort_by_key(|row| (row.created_at.is_none(), row.created_at))
            }
        }
    }
}

// The parts of a query that can hide a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryPart {
    Kinds,
    Search,
    Branch,
}

impl QueryPart {
    pub fn all() -> [QueryPart; 3] {
        [QueryPart::Kinds, QueryPart::Search, QueryPart::Branch]
    }

    pub fn name(self) -> &'static str {
        match self {
            QueryPart::Kinds => "kinds",
            QueryPart::Search => "search",
            QueryPart::Branch => "branch",
        }
    }
}

// What the Board is asked: an order, and what narrows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardQuery {
    order: BoardOrder,
    kinds: BTreeSet<Hue>,
    needle: String,
    branch: Option<StepId>,
    is_done_expanded: bool,
    revealed: Option<StepId>,
}

impl BoardQuery {
    pub fn new(order: BoardOrder) -> BoardQuery {
        BoardQuery {
            order,
            ..BoardQuery::default()
        }
    }

    pub fn with_kinds(self, kinds: BTreeSet<Hue>) -> BoardQuery {
        BoardQuery { kinds, ..self }
    }

    pub fn with_words(self, words: &str) -> BoardQuery {
        BoardQuery {
            needle: words.trim_matches(&FolderName::BLANKS[..]).to_lowercase(),
            ..self
        }
    }

    pub fn with_branch(self, branch: Option<StepId>) -> BoardQuery {
        BoardQuery { branch, ..self }
    }

    pub fn with_done_expanded(self, is_done_expanded: bool) -> BoardQuery {
        BoardQuery {
            is_done_expanded,
            ..self
        }
    }

    // Asks which parts alone hide a step, so that clearing them shows it.
    pub fn with_revealed(self, revealed: Option<StepId>) -> BoardQuery {
        BoardQuery { revealed, ..self }
    }

    pub fn branch(&self) -> Option<&StepId> {
        self.branch.as_ref()
    }

    fn keeps(&self, part: QueryPart, row: &BoardRow, branch: Option<&BTreeSet<StepId>>) -> bool {
        match part {
            QueryPart::Kinds => self.kinds.is_empty() || self.kinds.contains(&row.hue),
            QueryPart::Search => {
                self.needle.is_empty()
                    || row.label.to_lowercase().contains(&self.needle)
                    || row.description.to_lowercase().contains(&self.needle)
            }
            QueryPart::Branch => branch.is_none_or(|branch| branch.contains(&row.step)),
        }
    }

    // What an empty Board offers to clear. A branch is left by its own way.
    fn recovery(&self) -> Vec<QueryPart> {
        let mut recovery = Vec::new();
        if !self.kinds.is_empty() {
            recovery.push(QueryPart::Kinds);
        }
        if !self.needle.is_empty() {
            recovery.push(QueryPart::Search);
        }

        recovery
    }
}

// The steps of one state in their order, frozen, and read in windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardColumn {
    rows: Vec<Arc<BoardRow>>,
    is_folded: bool,
}

impl BoardColumn {
    const FOLDED_ROWS: usize = 12;

    pub fn new(rows: Vec<Arc<BoardRow>>) -> BoardColumn {
        BoardColumn {
            rows,
            is_folded: false,
        }
    }

    pub fn folded(self) -> BoardColumn {
        let is_folded = self.rows.len() > BoardColumn::FOLDED_ROWS;

        BoardColumn { is_folded, ..self }
    }

    pub fn count(&self) -> usize {
        self.rows.len()
    }

    pub fn is_folded(&self) -> bool {
        self.is_folded
    }

    // How many of its steps stand on the Board: all of them, or the first few while it is folded.
    pub fn shown(&self) -> usize {
        if self.is_folded {
            return BoardColumn::FOLDED_ROWS;
        }

        self.rows.len()
    }

    // What there is of the rows asked for.
    pub fn window(&self, first: usize, count: usize) -> &[Arc<BoardRow>] {
        let end = first.saturating_add(count).min(self.rows.len());
        self.rows.get(first..end).unwrap_or_default()
    }

    pub fn place(&self, step: &StepId) -> Option<usize> {
        self.rows.iter().position(|row| row.step() == step)
    }
}

// A roadmap's Board as one query sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    overall: Counts,
    order: BoardOrder,
    branch: Option<StepId>,
    recovery: Vec<QueryPart>,
    revealing: Option<Vec<QueryPart>>,
    up_next: BoardColumn,
    locked: BoardColumn,
    done: BoardColumn,
}

impl Board {
    // The rows come in authored order. A branch around a step that is not there narrows nothing.
    pub fn new(
        overall: Counts,
        rows: &[Arc<BoardRow>],
        branch: Option<&BTreeSet<StepId>>,
        query: &BoardQuery,
    ) -> Board {
        let kept = |state: StepState| -> Vec<Arc<BoardRow>> {
            let of_state = rows.iter().filter(|row| row.state == state);
            let kept = of_state.filter(|row| {
                QueryPart::all().into_iter().all(|part| query.keeps(part, row, branch))
            });
            kept.cloned().collect()
        };

        let mut up_next = kept(StepState::Available);
        query.order.arrange(&mut up_next);

        let mut locked = kept(StepState::Locked);
        query.order.arrange(&mut locked);

        let mut done = kept(StepState::Complete);
        done.sort_by_key(|row| Reverse(row.completed_at));
        let done = BoardColumn::new(done);

        let revealed = query.revealed.as_ref();
        let revealed = revealed.and_then(|step| rows.iter().find(|row| row.step() == step));
        let revealing = revealed.map(|row| {
            let hides = |part: &QueryPart| !query.keeps(*part, row, branch);
            QueryPart::all().into_iter().filter(hides).collect()
        });

        Board {
            overall,
            order: query.order,
            branch: branch.and(query.branch.clone()),
            recovery: query.recovery(),
            revealing,
            up_next: BoardColumn::new(up_next),
            locked: BoardColumn::new(locked),
            done: if query.is_done_expanded {
                done
            } else {
                done.folded()
            },
        }
    }

    // How far the whole roadmap is, whatever the query keeps.
    pub fn overall(&self) -> Counts {
        self.overall
    }

    pub fn order(&self) -> BoardOrder {
        self.order
    }

    pub fn branch(&self) -> Option<&StepId> {
        self.branch.as_ref()
    }

    pub fn recovery(&self) -> &[QueryPart] {
        &self.recovery
    }

    // None where the query reveals no step, or one that is not there.
    pub fn revealing(&self) -> Option<&[QueryPart]> {
        self.revealing.as_deref()
    }

    // The column a step stands in and its place there, or none where the query hides it.
    pub fn place(&self, step: &StepId) -> Option<(StepState, usize)> {
        let states = [StepState::Available, StepState::Locked, StepState::Complete];

        states.into_iter().find_map(|state| Some((state, self.column(state).place(step)?)))
    }

    pub fn column(&self, state: StepState) -> &BoardColumn {
        match state {
            StepState::Available => &self.up_next,
            StepState::Locked => &self.locked,
            StepState::Complete => &self.done,
        }
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::time::RecordStamp;

    use super::*;

    fn id(place: usize) -> StepId {
        StepId::new(&format!("step {place:02}")).unwrap()
    }

    fn row(place: usize, state: StepState) -> BoardRow {
        BoardRow::new(&Step::new(id(place), RecordStamp::Unstamped), state)
    }

    fn board(rows: Vec<BoardRow>, query: &BoardQuery) -> Board {
        let rows: Vec<Arc<BoardRow>> = rows.into_iter().map(Arc::new).collect();
        Board::new(Counts::new(0, rows.len()), &rows, None, query)
    }

    fn places(rows: &[Arc<BoardRow>]) -> Vec<&str> {
        rows.iter().map(|row| row.step().as_str()).collect()
    }

    #[test]
    fn the_nearest_steps_come_first_and_of_those_the_ones_that_unlock_most() {
        let first = Step::new(id(0), RecordStamp::Unstamped);
        let locked = |place: usize, to_go: usize, unlocks: usize| {
            row(place, StepState::Locked)
                .with_needs(Some(Needs::new(&first, 0, to_go)))
                .with_unlocks((20..20 + unlocks).map(id).collect())
        };
        let rows = vec![
            locked(1, 2, 3),
            locked(2, 1, 0),
            locked(3, 1, 2),
            locked(4, 1, 0),
        ];

        let board = board(rows, &BoardQuery::default());
        let column = board.column(StepState::Locked);
        assert_eq!(
            places(column.window(0, 10)),
            ["step 03", "step 02", "step 04", "step 01"]
        );
    }

    #[test]
    fn done_folds_past_twelve_steps_and_is_read_in_windows_all_the_same() {
        let done = |count: usize| {
            let rows = (1..=count).map(|place| row(place, StepState::Complete)).collect();
            board(rows, &BoardQuery::default())
        };

        let twelve = done(12);
        let twelve = twelve.column(StepState::Complete);
        assert!(!twelve.is_folded());
        assert_eq!(twelve.shown(), 12);

        let thirteen = done(13);
        let thirteen = thirteen.column(StepState::Complete);
        assert!(thirteen.is_folded());
        assert_eq!((thirteen.shown(), thirteen.count()), (12, 13));

        assert_eq!(places(thirteen.window(3, 2)), ["step 04", "step 05"]);
        assert_eq!(places(thirteen.window(12, usize::MAX)), ["step 13"]);
        assert_eq!(places(thirteen.window(20, 5)), Vec::<&str>::new());
        assert_eq!(thirteen.place(&id(13)), Some(12));
    }

    #[test]
    fn a_step_that_is_not_there_narrows_nothing_and_reveals_nothing() {
        let rows = vec![row(1, StepState::Available), row(2, StepState::Available)];
        let query = BoardQuery::default().with_branch(Some(id(0))).with_revealed(Some(id(0)));

        let board = board(rows, &query);
        assert_eq!(board.column(StepState::Available).count(), 2);
        assert_eq!(board.branch(), None);
        assert_eq!(board.revealing(), None);
    }
}
