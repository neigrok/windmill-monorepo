use sync_core::json::Json;
use sync_core::number::Number;

// The state a step is drawn over, as a server's dump writes it.
#[derive(Clone, Copy, Debug)]
pub struct Held<'s> {
    state: &'s Json,
}

// One stored row of a held state.
#[derive(Clone, Copy, Debug)]
pub struct Record<'s> {
    row: &'s Json,
}

// A scope an intent or a pull names, and the key a state holds it under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    reference: String,
    key: String,
}

impl<'s> Held<'s> {
    pub fn new(state: &'s Json) -> Self {
        Self { state }
    }

    // The `n` a replica last had admitted, none before it is bound.
    pub fn last_n(&self, replica: &str) -> u64 {
        let replicas = self.state.get("replicas");
        let bound = replicas.and_then(|replicas| replicas.get(replica));
        let last_n = bound.and_then(|bound| bound.get("lastN")).and_then(Json::as_number);
        last_n.and_then(Number::safe_count).unwrap_or(0)
    }

    // Whether an account's requests hold one under this id, in whatever state.
    pub fn holds_request(&self, account: &str, request_id: &str) -> bool {
        let requests = self.state.get("requests").and_then(|requests| requests.get(account));
        let requests = requests.and_then(Json::as_array).unwrap_or_default();
        requests
            .iter()
            .any(|request| request.get("requestId").and_then(Json::as_str) == Some(request_id))
    }

    // The rows a scope holds, alive or dead.
    pub fn rows(&self, scope: &Scope) -> &'s [Json] {
        let rows = self.state.get("rows").and_then(|rows| rows.get(&scope.key));
        rows.and_then(Json::as_array).unwrap_or_default()
    }

    // The rows of type `t` a scope holds, alive or dead.
    pub fn records(&self, scope: &Scope, t: &str) -> Vec<Record<'s>> {
        let rows = self.rows(scope).iter().map(Record::new);
        rows.filter(|record| record.t() == Some(t)).collect()
    }

    // The seq a scope's head holds, none for a scope it does not hold.
    pub fn seq(&self, scope: &Scope) -> Option<u64> {
        let head = self.state.get("scopes").and_then(|scopes| scopes.get(&scope.key));
        let seq = head.and_then(|head| head.get("seq")).and_then(Json::as_number);
        seq.and_then(Number::safe_count)
    }

    // The board of every tree an owner holds, or of every tree at all, in key order.
    pub fn boards(&self, owner: Option<&str>) -> Vec<&'s str> {
        let scopes = self.state.get("scopes").and_then(Json::as_object);
        let scopes = scopes.map(|scopes| scopes.members()).unwrap_or_default();
        scopes
            .iter()
            .filter(|(_, scope)| {
                owner.is_none_or(|owner| scope.get("owner").and_then(Json::as_str) == Some(owner))
            })
            .filter_map(|(key, _)| key.strip_prefix("tree:"))
            .collect()
    }
}

impl<'s> Record<'s> {
    pub fn new(row: &'s Json) -> Self {
        Self { row }
    }

    pub fn t(&self) -> Option<&'s str> {
        self.row.get("t").and_then(Json::as_str)
    }

    pub fn id(&self) -> Json {
        self.row.get("id").cloned().unwrap_or(Json::Null)
    }

    pub fn born(&self) -> Option<Json> {
        self.row.get("born").cloned()
    }

    pub fn seq(&self) -> Option<u64> {
        self.row.get("seq").and_then(Json::as_number).and_then(Number::safe_count)
    }

    pub fn life_stamp(&self) -> Option<Json> {
        let life = self.row.get("life").and_then(Json::as_array);
        life.and_then(|life| life.get(1)).cloned()
    }

    pub fn is_alive(&self) -> bool {
        let life = self.row.get("life").and_then(Json::as_array);
        let state = life.and_then(<[Json]>::first).and_then(Json::as_str);
        state != Some("dead")
    }

    // A field's register, `[value, stamp]`, as stored.
    pub fn register(&self, field: &str) -> Option<Json> {
        self.row.get("f").and_then(|fields| fields.get(field)).cloned()
    }

    // The stamp of a field's register, as stored.
    pub fn stamp(&self, field: &str) -> Option<Json> {
        let register = self.row.get("f").and_then(|fields| fields.get(field));
        register.and_then(Json::as_array).and_then(|register| register.get(1)).cloned()
    }

    // A text field's text, and its revision, as stored.
    pub fn text(&self, field: &str) -> Option<&'s str> {
        let text = self.row.get("x").and_then(|texts| texts.get(field));
        text.and_then(|text| text.get("text")).and_then(Json::as_str)
    }

    pub fn text_rev(&self, field: &str) -> Option<u64> {
        let text = self.row.get("x").and_then(|texts| texts.get(field));
        let rev = text.and_then(|text| text.get("rev")).and_then(Json::as_number);
        rev.and_then(Number::safe_count)
    }
}

impl Scope {
    // The scope a reference names as an account sees it, none for a reference to no scope.
    pub fn new(account: &str, reference: &str) -> Option<Self> {
        if reference == "self/probe" {
            return Some(Self::product(account));
        }
        if let Some(board) = reference.strip_prefix("tree/") {
            return Some(Self::tree(board));
        }

        let board = reference.strip_prefix("self/overlay/")?;
        Some(Self::overlay(account, board))
    }

    pub fn product(account: &str) -> Self {
        Self {
            reference: "self/probe".to_string(),
            key: format!("acct:{account}/probe"),
        }
    }

    pub fn tree(board: &str) -> Self {
        Self {
            reference: format!("tree/{board}"),
            key: format!("tree:{board}"),
        }
    }

    pub fn overlay(account: &str, board: &str) -> Self {
        Self {
            reference: format!("self/overlay/{board}"),
            key: format!("acct:{account}/overlay/{board}"),
        }
    }

    pub fn reference(&self) -> &str {
        &self.reference
    }

    pub fn is_product(&self) -> bool {
        self.reference == "self/probe"
    }

    pub fn is_tree(&self) -> bool {
        self.key.starts_with("tree:")
    }
}
