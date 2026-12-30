use std::collections::BTreeSet;

use product_roadmap::addresses::AppOrigin;
use product_roadmap::ids::{KindId, TreeId};
use product_roadmap::reads::graph::StepState;
use product_roadmap::reads::reading::TreeRead;
use product_roadmap::reads::search::StepSearch;
use product_roadmap::records::{Hue, Step};
use serde_json::{Map, Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::shapes::{NodeField, NodePage, NodeView};

// `find_nodes`: the steps every filter set matches, best match first, one page of them.
pub struct FindNodes {
    tree: TreeId,
    color: Option<Hue>,
    kind: Option<String>,
    query: String,
    state: Option<StepState>,
    owns: Option<bool>,
    fields: BTreeSet<NodeField>,
    limit: usize,
    cursor: Option<String>,
}

impl FindNodes {
    pub fn new(arguments: &Arguments<'_>) -> Result<FindNodes, Refusal> {
        let tree = arguments.tree_id()?;
        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();
        let color = arguments.optional_one_of("color", &hues)?;
        let kind = arguments.optional_string("kind", Some(Arguments::ID_CHARS))?;
        let query = arguments.optional_string("query", None)?;
        let states = [
            ("locked", StepState::Locked),
            ("available", StepState::Available),
            ("complete", StepState::Complete),
        ];
        let state = arguments.optional_one_of("state", &states)?;
        let owns = arguments.optional_bool("owns")?;
        let fields = arguments.fields("fields", &NodeField::vocabulary())?;
        let limit = arguments.limit(NodePage::DEFAULT_LIMIT, NodePage::MAX_LIMIT)?;

        Ok(FindNodes {
            tree,
            color,
            kind: kind.filter(|kind| !kind.is_empty()).map(str::to_owned),
            query: query.unwrap_or("").to_owned(),
            state,
            owns,
            fields: fields.unwrap_or_else(NodeField::found_by_default),
            limit,
            cursor: arguments.cursor().map(str::to_owned),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn answer(&self, read: &TreeRead, origin: &AppOrigin) -> Result<Value, Refusal> {
        let mut search = StepSearch::new(&self.query);
        if let Some(color) = self.color {
            search = search.with_color(color);
        }
        let found = match self.kind.as_deref().map(KindId::new) {
            None => search.find(read.roadmap()),
            Some(Ok(kind)) => search.with_kind(kind).find(read.roadmap()),
            Some(Err(_)) => Vec::new(),
        };

        let graph = read.graph();
        let matches: Vec<&Step> = found
            .into_iter()
            .filter(|step| self.state.is_none_or(|state| graph.state(step.id()) == Some(state)))
            .filter(|step| self.owns.is_none_or(|owns| read.subtree(step.id()).is_some() == owns))
            .collect();

        let page = NodePage::new(&matches, self.limit, self.cursor.as_deref())?;
        let nodes = NodeView::new(read, &graph, self.fields.clone(), origin);
        let shown = page.shown(&matches, &nodes);

        let mut answer = Map::new();
        answer.insert("count".to_owned(), json!(matches.len()));
        if let Some(cursor) = shown.next_cursor() {
            answer.insert("nextCursor".to_owned(), json!(cursor));
        }
        if let Some(bytes) = shown.bytes() {
            answer.insert("pageBytes".to_owned(), json!(bytes));
        }
        answer.insert("nodes".to_owned(), Value::Array(shown.into_nodes()));
        Ok(Value::Object(answer))
    }
}
