use crate::ids::{AccountId, TreeId};
use crate::reads::reader::Reader;
use crate::records::{Life, Meta, Step, Tree, Visibility};
use crate::time::{EpochMillis, Stamp};

// What a roadmap is called outside its own page, and whether it may be: its record, its meta and the step it hangs from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    owner: AccountId,
    tree: Tree,
    meta: Meta,
    holder: Option<Step>,
}

impl Heading {
    pub fn new(owner: AccountId, tree: Tree, meta: Meta) -> Heading {
        Heading {
            owner,
            tree,
            meta,
            holder: None,
        }
    }

    pub fn with_holder(self, holder: Step) -> Heading {
        Heading {
            holder: Some(holder),
            ..self
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree.id()
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    // How far it may be read now: a deleted one is nobody's.
    pub fn reach(&self) -> Visibility {
        if !self.tree.present() {
            return Visibility::Private;
        }

        self.meta.reach()
    }

    // When it was planted, where its record tells.
    pub fn born_at(&self) -> Option<EpochMillis> {
        self.tree.born().minted().map(Stamp::epoch_millis)
    }

    // Its name while anybody may read it: its own title at the top, its step's label under another roadmap.
    pub fn public_title(&self) -> Option<&str> {
        let public = self.reach() == Visibility::Public;
        let title = match self.tree.parent() {
            None => self.meta.title(),
            Some(_) => self.holder.as_ref()?.label(),
        };

        (public && !title.is_empty()).then_some(title)
    }

    // The title of a roadmap copies came from, told to who may read it: a public root's.
    pub fn source_title(&self, reader: &Reader) -> Option<&str> {
        let root = self.tree.parent().is_none();
        let readable = reader.may_read(&self.owner, Some(&self.meta));

        self.public_title().filter(|_| root && readable)
    }
}
