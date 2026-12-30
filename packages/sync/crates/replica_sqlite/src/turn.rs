use std::cell::Cell;
use std::mem;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};
use sync_replica::call::Call;
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::errors::{FrameFault, Stopped};
use sync_replica::gestures::gesture::{Gesture, SaidChange};
use sync_replica::hooks::questions::{NoHooks, ProductHooks};
use sync_replica::model::references::RecordName;
use sync_replica::outcome::{Decided, Decision, Reading};
use sync_replica::queries::basis::Basis;
use sync_replica::queries::record_id::RecordIdQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::store::selection::Selection;
use sync_replica::store::slice::{Slice, SliceReader};

use crate::entropy::Entropy;
use crate::errors::TurnError;
use crate::port::{FileTurn, StorePort};

// An act so far, as its product reads through it: what would be committed of it now, and every body its turn loaded for it. The turn is one state of the store, so a body stays as it was loaded.
pub struct ActSoFar<'l> {
    commit: CommitAct,
    loaded: Slice,
    entropy: &'l dyn Entropy,
}

impl<'l> ActSoFar<'l> {
    pub fn new(commit: CommitAct, entropy: &'l dyn Entropy) -> Self {
        Self {
            commit,
            loaded: Slice::default(),
            entropy,
        }
    }

    // Whether it has a gesture to read through yet.
    pub(crate) fn is_empty(&self) -> bool {
        self.commit.act().gestures().is_empty()
    }

    pub(crate) fn add_given(&mut self, scope: ScopeRef, name: RecordName) {
        self.commit = self.commit.clone().with_given(scope, name);
    }

    pub(crate) fn add_gesture(&mut self, gesture: Gesture<SaidChange>) -> Result<(), FrameFault> {
        self.commit = self.commit.clone().with_gesture(gesture)?;
        Ok(())
    }

    pub(crate) fn into_commit(self) -> CommitAct {
        self.commit
    }
}

// A query with its last answer. All that a turn knows of it is that it wants one, which is the same for each query: so a library holds one way through a turn, and not one for each of them.
pub(crate) struct Question<'q, Q: TypedQuery> {
    query: &'q Q,
    answer: Cell<Option<Q::Answer>>,
}

impl<'q, Q: TypedQuery> Question<'q, Q> {
    pub fn new(query: &'q Q) -> Self {
        Self {
            query,
            answer: Cell::new(None),
        }
    }

    pub fn into_answer(self) -> Q::Answer {
        match self.answer.into_inner() {
            Some(answer) => answer,
            None => unreachable!("a question that ended well was answered"),
        }
    }
}

impl<Q: TypedQuery> TypedQuery for Question<'_, Q> {
    type Answer = ();

    fn name(&self) -> &'static str {
        self.query.name()
    }

    fn basis(&self) -> Basis {
        self.query.basis()
    }

    fn answer(&self, registry: &Registry, reader: &mut SliceReader<'_>) -> Result<(), Stopped> {
        let answer = self.query.answer(registry, reader)?;

        self.answer.set(Some(answer));
        Ok(())
    }
}

// What asking came to: an answer, which the question keeps, or how many random bytes of its own it is to come again with.
enum Asked {
    Answered,
    LacksDraws(usize),
}

// One transaction of a store and the replica that is asked inside it. A turn that ends without its commit, dropped by an error or by a panic, leaves the store as it found it.
pub struct Turn<'t> {
    replica: &'t Replica,
    products: &'t dyn ProductHooks,
    port: StorePort<'t>,
}

impl<'t> Turn<'t> {
    pub(crate) fn new(replica: &'t Replica, port: StorePort<'t>) -> Self {
        Self {
            replica,
            products: &NoHooks,
            port,
        }
    }

    // The same turn for products that have hooks, which its decision calls inside it.
    pub fn with_products(self, products: &'t dyn ProductHooks) -> Self {
        Self { products, ..self }
    }

    // One query over the store as the turn found it.
    pub fn read<Q: TypedQuery>(&self, query: &Q) -> Result<Q::Answer, TurnError> {
        self.read_through(None, query)
    }

    // One query over the store as the turn found it, or as an act so far would leave it.
    pub fn read_through<Q: TypedQuery>(
        &self,
        act: Option<&mut ActSoFar<'_>>,
        query: &Q,
    ) -> Result<Q::Answer, TurnError> {
        let question = Question::new(query);
        self.answer(act, &question)?;

        Ok(question.into_answer())
    }

    pub(crate) fn answer(
        &self,
        act: Option<&mut ActSoFar<'_>>,
        question: &dyn TypedQuery<Answer = ()>,
    ) -> Result<(), TurnError> {
        let mut loaded = Slice::default();
        let mut rounds = Rounds::new(question.name());

        match self.ask(act, question, &mut loaded, &mut rounds)? {
            Asked::Answered => Ok(()),
            Asked::LacksDraws(draws) => Err(TurnError::LacksDraws {
                call: question.name(),
                draws,
            }),
        }
    }

    // A question evaluated again over what each `Lacks` names, until it is answered or lacks random bytes of its own. Those an act's labels draw their ids from are kept with the act, whose commit has to make the same ids.
    fn ask(
        &self,
        mut act: Option<&mut ActSoFar<'_>>,
        question: &dyn TypedQuery<Answer = ()>,
        loaded: &mut Slice,
        rounds: &mut Rounds<Selection>,
    ) -> Result<Asked, TurnError> {
        loop {
            let reading = match &act {
                Some(act) => self.replica.read_through(&act.commit, question, &act.loaded),
                None => self.replica.read(question, loaded),
            };
            let lacks = match reading {
                Reading::Answered(()) => return Ok(Asked::Answered),
                Reading::Lacks(lacks) => lacks,
                Reading::ActRefused(refusal) => return Err(TurnError::ActRefused(refusal)),
                Reading::Refused(refusal) => return Err(TurnError::Refused(refusal)),
                Reading::Forgets(unread) => return Err(TurnError::Forgets(unread)),
                Reading::Corrupt(error) => return Err(TurnError::Corrupt(error)),
            };

            if lacks.draws() > 0 {
                let Some(act) = act.as_deref_mut().filter(|_| lacks.is_of_the_act()) else {
                    return Ok(Asked::LacksDraws(lacks.draws()));
                };
                let more = lacks.draws().saturating_sub(act.commit.draws().len());
                let drawn = act.entropy.draw(more).ok_or(TurnError::LacksDraws {
                    call: CommitAct::NAME,
                    draws: more,
                })?;
                act.commit = act.commit.clone().with_draws(&drawn);
                continue;
            }

            rounds.open(lacks.rows()).map_err(TurnError::NothingNew)?;
            let answered = self.port.load_all(lacks.rows()).map_err(TurnError::File)?;
            match &mut act {
                Some(act) => act.loaded = mem::take(&mut act.loaded).with(answered),
                None => *loaded = mem::take(loaded).with(answered),
            }
        }
    }

    pub(crate) fn registry(&self) -> &Registry {
        self.replica.registry()
    }

    // The last turn that wrote the store as this one finds it.
    pub(crate) fn begins_at(&self) -> Result<FileTurn, TurnError> {
        self.port.file_turn().map_err(TurnError::File)
    }

    // An id for a record a function is about to create, minted of random bytes drawn as the question asks for them: more where the ids they made were taken.
    pub(crate) fn mint_record_id(
        &self,
        mut act: Option<&mut ActSoFar<'_>>,
        mut query: RecordIdQuery,
        entropy: &dyn Entropy,
    ) -> Result<RecordId, TurnError> {
        let mut loaded = Slice::default();
        let mut rounds = Rounds::new(query.name());

        loop {
            let question = Question::new(&query);
            let draws = match self.ask(act.as_deref_mut(), &question, &mut loaded, &mut rounds)? {
                Asked::Answered => return Ok(question.into_answer()),
                Asked::LacksDraws(draws) => draws,
            };

            let more = rounds.draw(draws).map_err(TurnError::NothingNew)?;
            let drawn = entropy.draw(more).ok_or(TurnError::LacksDraws {
                call: query.name(),
                draws: more,
            })?;
            query = query.with_draws(&drawn);
        }
    }

    // The one decision of the turn, which ends it: evaluated again over what each `Lacks` names, with the ids and the random bytes it asks for and what its products answer, then written whole. It is answered once its writes are in, and its host adopts the instance it holds only then. The rounds are the host's, so it can tell of a call that took too many however it ended.
    pub fn decide(
        self,
        mut call: Call,
        entropy: &dyn Entropy,
        rounds: &mut Rounds<Selection>,
    ) -> Result<Decided, TurnError> {
        let mut loaded = Slice::default();

        let decided = loop {
            let (lacks, read) = match self.replica.decide(&call, loaded) {
                Decision::Decided(decided) => break *decided,
                Decision::Lacks(lacks, read) => (lacks, read),
                Decision::Refused(refusal) => return Err(TurnError::Refused(refusal)),
                Decision::Forgets(unread) => return Err(TurnError::Forgets(unread)),
                Decision::Corrupt(error) => return Err(TurnError::Corrupt(error)),
            };

            if lacks.draws() > 0 {
                let more = rounds.draw(lacks.draws()).map_err(TurnError::NothingNew)?;
                let Some(drawn) = entropy.draw(more) else {
                    return Err(TurnError::LacksDraws {
                        call: call.request().name(),
                        draws: more,
                    });
                };
                call = call.with_draws(&drawn);
                loaded = read;
                continue;
            }

            if let Some(question) = lacks.question() {
                rounds.ask(question).map_err(TurnError::NothingNew)?;
                call = call.with_hook_answer(question.answered_by(self.products));
                loaded = read;
                continue;
            }

            if lacks.ids().is_empty() {
                rounds.open(lacks.rows()).map_err(TurnError::NothingNew)?;

                let answered = self.port.load_all(lacks.rows());
                loaded = read.with(answered.map_err(TurnError::File)?);
                continue;
            }

            rounds.mint().map_err(TurnError::NothingNew)?;
            for kind in lacks.ids() {
                let Some(minted) = entropy.mint(*kind) else {
                    return Err(TurnError::LacksIds {
                        call: call.request().name(),
                        kinds: lacks.ids().to_vec(),
                    });
                };
                call = call.with_minted(minted);
            }
            loaded = read;
        };

        self.port.apply(decided.writes()).map_err(TurnError::File)?;
        self.port.commit().map_err(TurnError::File)?;
        Ok(decided)
    }
}
