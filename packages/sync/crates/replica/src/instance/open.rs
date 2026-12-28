use sync_core::id::{ScopeRef, TreeId};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

// A scope a product holds open: a tree, or the account's own overlay of one. A product's scope and a device's are none, so what takes an open scope never meets one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OpenScope {
    Tree(TreeId),
    Overlay(TreeId),
}

impl OpenScope {
    pub fn new(scope: &ScopeRef) -> Option<Self> {
        match scope {
            ScopeRef::Tree(tree) => Some(Self::Tree(tree.clone())),
            ScopeRef::Overlay(tree) => Some(Self::Overlay(tree.clone())),
            ScopeRef::Product(_) | ScopeRef::Device(_) => None,
        }
    }

    pub fn scope(&self) -> ScopeRef {
        match self {
            Self::Tree(tree) => ScopeRef::Tree(tree.clone()),
            Self::Overlay(tree) => ScopeRef::Overlay(tree.clone()),
        }
    }
}

// The id another tab of the store posts under. The law gives it no form: it is whatever text that tab's host chose.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabId(Box<str>);

impl TabId {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What is held open, as one engine instance knows it: this tab's scopes in the order it opened them, each with the number of its holders, and what each other tab last said it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Open {
    held: Vec<(OpenScope, u64)>,
    peers: Vec<(TabId, Vec<OpenScope>)>,
}

impl Open {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    // This tab's scopes in the order it opened them, which is what it tells the other tabs.
    pub fn held(&self) -> Vec<OpenScope> {
        self.held.iter().map(|(scope, _)| scope.clone()).collect()
    }

    // Every scope a tab of the store holds open: this tab's, then each other tab's in the order they were first heard. A scope two tabs hold stands twice.
    pub fn scopes(&self) -> Vec<&OpenScope> {
        let held = self.held.iter().map(|(scope, _)| scope);
        let by_peers = self.peers.iter().flat_map(|(_, scopes)| scopes);
        held.chain(by_peers).collect()
    }

    // One more holder of a scope in this tab. A scope nobody held is opened last.
    pub(crate) fn with_holder(mut self, scope: &OpenScope) -> Self {
        match self.held.iter_mut().find(|(held, _)| held == scope) {
            Some((_, holders)) => *holders += 1,
            None => self.held.push((scope.clone(), 1)),
        }

        self
    }

    // One holder of a scope less in this tab. A scope nobody holds any more is closed.
    pub(crate) fn without_holder(mut self, scope: &OpenScope) -> Self {
        if let Some((_, holders)) = self.held.iter_mut().find(|(held, _)| held == scope) {
            *holders -= 1;
        }
        self.held.retain(|(_, holders)| *holders > 0);

        self
    }

    // What another tab said it holds, in place of all it said before.
    pub(crate) fn with_peer(mut self, tab: &TabId, scopes: &[OpenScope]) -> Self {
        match self.peers.iter_mut().find(|(heard, _)| heard == tab) {
            Some((_, held)) => *held = scopes.to_vec(),
            None => self.peers.push((tab.clone(), scopes.to_vec())),
        }

        self
    }

    // A tab that left holds nothing.
    pub(crate) fn without_peer(mut self, tab: &TabId) -> Self {
        self.peers.retain(|(heard, _)| heard != tab);
        self
    }

    pub(crate) fn to_json(&self) -> Json {
        let named = |scope: &OpenScope| Json::String(scope.scope().to_string().into());

        let held = self.held.iter().map(|(scope, holders)| {
            ObjectBuilder::new().count("holders", *holders).json("scope", named(scope)).object()
        });
        let peers = self.peers.iter().map(|(tab, scopes)| {
            let scopes = Json::Array(scopes.iter().map(named).collect());
            ObjectBuilder::new().json("scopes", scopes).str("tab", tab.as_str()).object()
        });

        ObjectBuilder::new()
            .json("held", Json::Array(held.collect()))
            .json("peers", Json::Array(peers.collect()))
            .object()
    }

    // What `to_json` wrote, and nothing else: each member it names and no other, a holder at least, and no scope or tab twice.
    pub(crate) fn decode(open: &Json) -> Option<Self> {
        let named = |scope: &Json| OpenScope::new(&ScopeRef::new(scope.as_str()?).ok()?);
        let [(held_part, held), (peers_part, peers)] = open.as_object()?.members() else {
            return None;
        };
        if (&**held_part, &**peers_part) != ("held", "peers") {
            return None;
        }

        let mut decoded = Self::new();
        for held in held.as_array()? {
            let [(holders_part, holders), (scope_part, scope)] = held.as_object()?.members() else {
                return None;
            };
            let scope = named(scope)?;
            let holders = holders.as_number().and_then(Number::safe_count)?;
            let named_twice = decoded.held.iter().any(|(held, _)| *held == scope);
            if (&**holders_part, &**scope_part) != ("holders", "scope")
                || holders == 0
                || named_twice
            {
                return None;
            }

            decoded.held.push((scope, holders));
        }

        for peer in peers.as_array()? {
            let [(scopes_part, scopes), (tab_part, tab)] = peer.as_object()?.members() else {
                return None;
            };
            let tab = TabId::new(tab.as_str()?);
            let scopes = scopes.as_array()?.iter().map(named).collect::<Option<Vec<_>>>()?;
            let named_twice = decoded.peers.iter().any(|(heard, _)| *heard == tab);
            if (&**scopes_part, &**tab_part) != ("scopes", "tab") || named_twice {
                return None;
            }

            decoded.peers.push((tab, scopes));
        }

        Some(decoded)
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use sync_core::jcs::Canonical;

    use super::*;

    fn tree(id: &str) -> OpenScope {
        OpenScope::Tree(TreeId::new(id).unwrap())
    }

    #[test]
    fn nobody_opens_a_products_scope_or_a_devices() {
        let opened = |scope: &str| OpenScope::new(&ScopeRef::new(scope).unwrap());

        assert_eq!(opened("tree/b_00000001"), Some(tree("b_00000001")));
        assert_eq!(
            opened("self/overlay/b_00000001"),
            Some(OpenScope::Overlay(TreeId::new("b_00000001").unwrap()))
        );
        assert_eq!(opened("self/probe"), None);
        assert_eq!(opened("device/probe"), None);
    }

    #[test]
    fn a_scope_has_a_holder_for_each_subscribe_and_stands_where_it_was_first_opened() {
        let big = tree("b_00000001");
        let small = tree("b_00000002");

        let open = Open::new().with_holder(&small).with_holder(&big).with_holder(&small);

        assert_eq!(open.held(), [small, big]);
        assert_eq!(
            Canonical::new(&open.to_json()).as_str(),
            concat!(
                r#"{"held":[{"holders":2,"scope":"tree/b_00000002"},{"holders":1,"scope":"tree/b_00000001"}],"#,
                r#""peers":[]}"#
            )
        );
    }

    #[test]
    fn another_tabs_scopes_stand_as_it_last_said_them_after_this_tabs_own() {
        let big = tree("b_00000001");
        let small = tree("b_00000002");
        let shared = tree("b_00000003");
        let first_tab = TabId::new("first tab");
        let second_tab = TabId::new("second tab");

        let open = Open::new()
            .with_peer(&first_tab, slice::from_ref(&big))
            .with_peer(&second_tab, slice::from_ref(&shared))
            .with_holder(&shared)
            .with_peer(&first_tab, &[small.clone(), big.clone()]);
        assert_eq!(open.held(), slice::from_ref(&shared));
        assert_eq!(open.scopes(), [&shared, &small, &big, &shared]);

        let first_left = open.without_peer(&first_tab);
        assert_eq!(first_left.scopes(), [&shared, &shared]);
        assert_eq!(first_left.clone().without_peer(&first_tab), first_left);
    }

    #[test]
    fn what_is_open_is_read_back_from_its_own_form_and_from_no_other() {
        let open = Open::new()
            .with_holder(&tree("b_00000001"))
            .with_holder(&tree("b_00000001"))
            .with_peer(&TabId::new("first tab"), &[tree("b_00000002")])
            .with_peer(&TabId::new("second tab"), &[]);
        let decoded = |open: &str| Open::decode(&Json::parse(open.as_bytes()).unwrap());

        assert_eq!(Open::decode(&open.to_json()), Some(open));
        assert_eq!(decoded(r#"{"held":[],"peers":[]}"#), Some(Open::new()));

        // A member more or less, a holder too few, a scope nobody opens, and a scope or a tab that stands twice.
        assert_eq!(decoded(r#"{"held":[]}"#), None);
        assert_eq!(decoded(r#"{"held":[],"peers":[],"live":[]}"#), None);
        assert_eq!(
            decoded(r#"{"held":[{"holders":0,"scope":"tree/b_00000001"}],"peers":[]}"#),
            None
        );
        assert_eq!(
            decoded(r#"{"held":[{"holders":1,"scope":"self/probe"}],"peers":[]}"#),
            None
        );
        assert_eq!(
            decoded(concat!(
                r#"{"held":[{"holders":1,"scope":"tree/b_00000001"},"#,
                r#"{"holders":1,"scope":"tree/b_00000001"}],"peers":[]}"#
            )),
            None
        );
        assert_eq!(
            decoded(
                r#"{"held":[],"peers":[{"scopes":[],"tab":"first tab"},{"scopes":[],"tab":"first tab"}]}"#
            ),
            None
        );
        assert_eq!(
            decoded(r#"{"held":[],"peers":[{"scopes":["device/probe"],"tab":"first tab"}]}"#),
            None
        );
    }
}
