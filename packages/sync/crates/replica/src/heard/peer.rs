use crate::instance::open::{Open, OpenScope, TabId};
use crate::instance::value::Instance;
use crate::outcome::{Next, Outbound, Prepared};

// What another tab of the store posted, of the law's list: so far the posts that bear on what is held open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerPost {
    // A tab that has opened the store.
    Hello,
    // A tab that came to the front.
    Visible,
    // The scopes a tab holds open, whole, as it posts them on every open and close of one.
    Scopes { tab: TabId, scopes: Vec<OpenScope> },
    // A tab that leaves.
    Bye { tab: TabId },
}

impl PeerPost {
    // What the instance makes of the post: this tab's own scopes told to a tab that is new or in front, and another tab's kept as it last said them.
    pub(crate) fn prepare(&self, instance: Instance) -> Prepared {
        match self {
            Self::Hello | Self::Visible => {
                let told = Outbound::Scopes(instance.open().held());
                Prepared::new(instance, Next::new().with_send(told))
            }
            Self::Scopes { tab, scopes } => {
                let open = instance.open().clone().with_peer(tab, scopes);
                Self::reconciled(instance, open)
            }
            Self::Bye { tab } => {
                let open = instance.open().clone().without_peer(tab);
                Self::reconciled(instance, open)
            }
        }
    }

    // What another tab holds open may bring a scope into the set or take one out: the next run of the puller sees, and brings the socket into step.
    fn reconciled(instance: Instance, open: Open) -> Prepared {
        let puller = instance.puller().clone();
        let puller = match *instance.open() == open {
            true => puller,
            false => puller.joining(),
        };
        Prepared::new(instance.with_open(open).with_puller(puller), Next::new())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::TreeId;
    use sync_core::stamp::Actor;

    use super::*;
    use crate::instance::actor::EngineActor;

    fn tree(id: &str) -> OpenScope {
        OpenScope::Tree(TreeId::new(id).unwrap())
    }

    #[test]
    fn a_tab_that_is_new_or_in_front_is_told_what_this_tab_holds_and_changes_nothing() {
        let open = Open::new()
            .with_holder(&tree("b_00000002"))
            .with_holder(&tree("b_00000001"))
            .with_peer(&TabId::new("first tab"), &[tree("b_00000003")]);
        let actor = EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();
        let instance = Instance::new(actor).with_open(open);

        let greeted = PeerPost::Hello.prepare(instance.clone());
        let seen = PeerPost::Visible.prepare(instance.clone());

        let own = Outbound::Scopes(vec![tree("b_00000002"), tree("b_00000001")]);
        assert_eq!(
            greeted,
            Prepared::new(instance.clone(), Next::new().with_send(own))
        );
        assert_eq!(seen, greeted);
        assert_eq!(
            greeted.next().send()[0].canonical().as_str(),
            r#"{"scopes":["tree/b_00000002","tree/b_00000001"],"type":"scopes"}"#
        );

        // A tab that holds nothing says so: the others drop what it held before.
        let nothing_held = PeerPost::Hello.prepare(Instance::new(actor));
        assert_eq!(nothing_held.next().send(), [Outbound::Scopes(Vec::new())]);
    }

    #[test]
    fn another_tabs_scopes_are_kept_as_it_last_said_them_until_it_leaves_and_nothing_is_sent() {
        let first_tab = TabId::new("first tab");
        let said = |scopes: &[OpenScope]| PeerPost::Scopes {
            tab: first_tab.clone(),
            scopes: scopes.to_vec(),
        };
        let actor = EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();
        let held = Instance::new(actor).with_open(Open::new().with_holder(&tree("b_00000001")));

        let heard = said(&[tree("b_00000002"), tree("b_00000003")]).prepare(held.clone());
        let closed_one = said(&[tree("b_00000003")]).prepare(heard.instance().clone());
        let left = PeerPost::Bye { tab: first_tab }.prepare(closed_one.instance().clone());

        let scopes = |prepared: &Prepared| {
            let scopes = prepared.instance().open().scopes().into_iter();
            scopes.map(|scope| scope.scope().to_string()).collect::<Vec<String>>()
        };
        assert_eq!(
            scopes(&heard),
            ["tree/b_00000001", "tree/b_00000002", "tree/b_00000003"]
        );
        assert_eq!(scopes(&closed_one), ["tree/b_00000001", "tree/b_00000003"]);
        assert_eq!(left.instance().open(), held.open());
        assert_eq!((heard.next(), left.next()), (&Next::new(), &Next::new()));

        // A tab that was not known to hold anything moves nothing by leaving.
        let stranger = PeerPost::Bye {
            tab: TabId::new("second tab"),
        };
        assert_eq!(
            stranger.prepare(held.clone()),
            Prepared::new(held, Next::new())
        );
    }
}
