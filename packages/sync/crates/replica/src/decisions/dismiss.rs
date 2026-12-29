use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{BodyError, FrameFault, Stopped};
use crate::model::notice::Notice;
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, DecidedAnswer, StoreChange};
use crate::store::batch::Batch;
use crate::store::key::Handle;
use crate::store::slice::{Found, SliceReader};

// A product dismisses notices: each one the active replica holds is hidden from every read, until content folds into it again. It reads no binding: a notice of another replica is one the active replica does not hold.
#[derive(Clone, Debug)]
pub struct Dismiss {
    notices: Vec<Box<str>>,
}

impl Dismiss {
    pub const NAME: &'static str = "dismiss";

    const NO_IDS: FrameFault = FrameFault::shape("args.notices", "the ids of notices, each once");

    // The notices by their ids, in the order they are answered in. One named twice is no list of notices: it would be answered twice and dismissed once.
    pub fn new(notices: Vec<Box<str>>) -> Result<Self, FrameFault> {
        let each_once: BTreeSet<&str> = notices.iter().map(|id| &**id).collect();
        if each_once.len() != notices.len() {
            return Err(Self::NO_IDS);
        }

        Ok(Self { notices })
    }

    // Its arguments: `notices`, the ids. The corpus's step names one notice, which is a list of one.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["notices"]));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "the ids of notices and nothing else",
        ))?;

        let ids = members.get("notices").and_then(Json::as_array).ok_or(Self::NO_IDS)?;
        let ids = ids.iter().map(|id| id.as_str().map(Box::from));
        let ids = ids.collect::<Option<Vec<Box<str>>>>().ok_or(Self::NO_IDS)?;

        Self::new(ids)
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no notice.
        let Some(active) = replicas.active() else {
            let none_held = vec![false; self.notices.len()];
            return Ok(Decided::new().with_answer(DecidedAnswer::Dismissed(none_held)));
        };
        let Some(dismissal) = Dismissal::read(reader, registry, active.handle(), &self.notices)?
        else {
            return Err(Stopped::Lacking);
        };

        dismissal.offload(batch);
        let change = dismissal.shown_in().fold(StoreChange::new(), StoreChange::with_notice);
        let answer = DecidedAnswer::Dismissed(dismissal.held());

        Ok(Decided::new().with_change(change).with_answer(answer))
    }
}

// The notices a decision lets go of, as the replica holds them: by themselves, or with the gesture that carries on what they held.
#[derive(Debug)]
pub(crate) struct Dismissal {
    // Each as it was named. One the replica does not hold is left alone, another replica's among them, and so is one that does not decode: nothing rewrites it.
    named: Vec<Option<Notice>>,
}

impl Dismissal {
    // Every notice is asked before any is read, so one load brings them all; none where the slice lacks one.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        notices: &[Box<str>],
    ) -> Result<Option<Self>, BodyError> {
        let keys = notices.iter().map(|id| Notice::key(handle, id));
        let found: Vec<Found<'_>> = keys.map(|key| reader.find(&key)).collect();
        if found.contains(&Found::Lacking) {
            return Ok(None);
        }

        let named = found.into_iter().map(|found| match found {
            Found::Body(body) => Notice::decoded(body, registry),
            Found::Absent => Ok(None),
            Found::Lacking => unreachable!("a lacking key ended the reading above"),
        });
        let named = named.collect::<Result<Vec<Option<Notice>>, BodyError>>()?;

        Ok(Some(Self { named }))
    }

    // Whether the replica holds each, dismissed already or not, in the order they were named.
    pub(crate) fn held(&self) -> Vec<bool> {
        self.named.iter().map(Option::is_some).collect()
    }

    // The scope of each notice a read showed until now.
    pub(crate) fn shown_in(&self) -> impl Iterator<Item = &ScopeRef> {
        self.named.iter().flatten().filter_map(Notice::shown_in)
    }

    // One dismissed already is the same notice, which a batch leaves out: it is written no second time.
    pub(crate) fn offload(&self, batch: &mut Batch) {
        for notice in self.named.iter().flatten() {
            batch.put(&notice.clone().dismissed());
        }
    }
}
