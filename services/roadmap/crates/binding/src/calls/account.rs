use domain::ids::AccountId as DomainAccount;
use domain::intent::Writes;
use sync_core::id::{ScopeKey, ScopeRef};
use sync_core::json::Json;

use crate::calls::planned::{CallPlan, PlannedAdmit, PlannedCall, ReadHeads};
use crate::codec::RecordCodec;

// An edit of the caller's own account as its call: the account's admit first and pinned, then each tree it writes.
pub struct AccountCall {
    tool: &'static str,
    args: Json,
    plan: CallPlan,
}

impl AccountCall {
    // The scopes whose heads an account edit's read takes: his account, and every tree and overlay its writes reach.
    pub fn read_scopes(
        codec: &RecordCodec,
        caller: &DomainAccount,
        writes: &Writes,
    ) -> Vec<ScopeKey> {
        let Some(caller) = codec.engine_account(caller) else {
            return Vec::new();
        };

        let trees = writes.roadmaps().keys().map(|&tree| codec.tree_scope(tree));
        let overlays = writes.overlays().keys().map(|&tree| codec.overlay_scope(&caller, tree));
        [codec.account_scope(&caller)].into_iter().chain(trees).chain(overlays).collect()
    }

    pub fn new(
        codec: &RecordCodec,
        tool: &'static str,
        args: &str,
        heads: ReadHeads,
        writes: &Writes,
        reply: String,
    ) -> Self {
        let mut admits = PlannedAdmit::all(codec, writes).into_iter();
        let first = admits.next().unwrap_or_else(AccountCall::writeless);

        let plan = CallPlan::Admits {
            first,
            heads,
            kept: admits.collect(),
            reply,
        };
        Self {
            tool,
            args: Json::String(args.into()),
            plan,
        }
    }

    // A refused plan's call, which declines, so a reply its request stored answers where one is.
    pub fn declined(tool: &'static str, args: &str) -> Self {
        Self {
            tool,
            args: Json::String(args.into()),
            plan: CallPlan::Declined {
                admit: AccountCall::writeless(),
            },
        }
    }

    pub fn writeless() -> PlannedAdmit {
        let Ok(account) = ScopeRef::new("self/roadmap") else {
            unreachable!("the caller's roadmap scope is a scope reference");
        };

        PlannedAdmit::new(account, Vec::new(), Vec::new())
    }
}

impl PlannedCall for AccountCall {
    fn tool(&self) -> &'static str {
        self.tool
    }

    fn args(&self) -> &Json {
        &self.args
    }

    fn plan(&self) -> &CallPlan {
        &self.plan
    }
}

#[cfg(test)]
mod tests {
    use std::iter;

    use domain::ids::TreeId;
    use domain::intent::{
        AccountWrites, MetaRegister, OverlayWrites, RoadmapWrites, TreeRegister, Write,
    };
    use domain::records::{Meta, Tree};
    use sync_core::id::{AccountId, TreeId as ScopeTree};
    use sync_core::seq::Seq;

    use crate::binding::RoadmapBinding;

    use super::*;

    #[test]
    fn an_account_edit_admits_the_account_first_naming_no_tree_and_keeps_the_tree_it_creates_at_zero()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = binding.codec();
        let born = TreeId::new("t_0000000000000003").unwrap();

        let mut account = AccountWrites::default();
        account.add_tree(Write::new(Tree::new(born, None), &[TreeRegister::Life]));
        let mut roadmap = RoadmapWrites::default();
        roadmap.add_meta(Write::new(
            Meta::new("Big task".to_owned()),
            &[MetaRegister::Title],
        ));
        let writes = Writes::new(born, roadmap, OverlayWrites::default()).with_account(account);

        let read = AccountCall::read_scopes(codec, &DomainAccount::new("u-john-doe"), &writes);
        let heads = ReadHeads::new(
            read.iter().map(|scope| (scope.clone(), Seq::new(1).unwrap())).collect(),
        );
        let call = AccountCall::new(codec, "create_tree", "{}", heads, &writes, String::new());

        let (first, kept) = match call.plan() {
            CallPlan::Admits { first, kept, .. } => (first, kept),
            CallPlan::Declined { .. } => unreachable!("a plan that writes calls its admits"),
        };
        let john = AccountId::new("u-john-doe").unwrap();
        let admitted: Vec<String> = iter::once(first)
            .chain(kept)
            .map(|admit| ScopeKey::new(admit.scope(), Some(&john)).unwrap().to_string())
            .collect();
        let named: Vec<&str> = first.trees().iter().map(ScopeTree::as_str).collect();
        let read: Vec<String> = read.iter().map(ScopeKey::to_string).collect();

        assert_eq!(
            admitted,
            ["acct:u-john-doe/roadmap", "tree:t_0000000000000003"]
        );
        assert_eq!(named, Vec::<&str>::new());
        assert_eq!(first.own(), &[] as &[ScopeRef]);
        assert_eq!(read, ["acct:u-john-doe/roadmap", "tree:t_0000000000000003"]);
    }
}
