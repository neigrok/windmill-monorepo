use sync_core::declarations::registry::Registry;
use sync_core::id::RecordId;
use sync_replica::call::Call;
use sync_replica::hooks::questions::{NoHooks, ProductHooks};
use sync_replica::outcome::{Decided, Decision, Reading};
use sync_replica::queries::record_id::RecordIdQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::store::selection::Selection;
use sync_replica::store::slice::Slice;

use crate::entropy::Entropy;
use crate::errors::TurnError;
use crate::port::{FileTurn, StorePort};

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

    // One query over the store as the turn found it: evaluated again over what each `Lacks` names.
    pub fn read<Q: TypedQuery>(&self, query: &Q) -> Result<Q::Answer, TurnError> {
        let mut rounds = Rounds::new(query.name());
        let mut loaded = Slice::default();

        loop {
            match self.replica.read(query, &loaded) {
                Reading::Answered(answer) => return Ok(answer),
                Reading::Lacks(lacks) => {
                    rounds.open(lacks.rows()).map_err(TurnError::NothingNew)?;

                    let answered = self.port.load_all(lacks.rows());
                    loaded = loaded.with(answered.map_err(TurnError::File)?);
                }
                Reading::Refused(refusal) => return Err(TurnError::Refused(refusal)),
                Reading::Corrupt(error) => return Err(TurnError::Corrupt(error)),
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
        mut query: RecordIdQuery,
        entropy: &dyn Entropy,
    ) -> Result<RecordId, TurnError> {
        let mut rounds = Rounds::new(query.name());
        let mut loaded = Slice::default();

        loop {
            let lacks = match self.replica.read(&query, &loaded) {
                Reading::Answered(id) => return Ok(id),
                Reading::Lacks(lacks) => lacks,
                Reading::Refused(refusal) => return Err(TurnError::Refused(refusal)),
                Reading::Corrupt(error) => return Err(TurnError::Corrupt(error)),
            };

            if lacks.draws() > 0 {
                let more = rounds.draw(lacks.draws()).map_err(TurnError::NothingNew)?;
                let Some(drawn) = entropy.draw(more) else {
                    return Err(TurnError::LacksDraws {
                        call: query.name(),
                        draws: more,
                    });
                };
                query = query.with_draws(&drawn);
                continue;
            }

            rounds.open(lacks.rows()).map_err(TurnError::NothingNew)?;
            let answered = self.port.load_all(lacks.rows());
            loaded = loaded.with(answered.map_err(TurnError::File)?);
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
                rounds.ask(question.hook()).map_err(TurnError::NothingNew)?;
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
