use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_core::stamp::Actor;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::commit::Commit;
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::decisions::dismiss::Dismiss;
use sync_replica::decisions::holds::release::Release;
use sync_replica::decisions::holds::release_all::ReleaseAll;
use sync_replica::decisions::holds::release_due::ReleaseDue;
use sync_replica::decisions::holds::undo::Undo;
use sync_replica::decisions::lifecycle::ask_sign_in::AskSignIn;
use sync_replica::decisions::lifecycle::begin_sign_in::BeginSignIn;
use sync_replica::decisions::lifecycle::begin_sign_out::BeginSignOut;
use sync_replica::decisions::lifecycle::cancel_sign_in::CancelSignIn;
use sync_replica::decisions::lifecycle::cancel_sign_out::CancelSignOut;
use sync_replica::decisions::lifecycle::clear_cleanup::ClearCleanup;
use sync_replica::decisions::lifecycle::discard_unsent::DiscardUnsent;
use sync_replica::decisions::lifecycle::end_session::EndSession;
use sync_replica::decisions::lifecycle::engine_start::EngineStart;
use sync_replica::decisions::lifecycle::epoch_change::EpochChange;
use sync_replica::decisions::lifecycle::flush_sign_out::FlushSignOut;
use sync_replica::decisions::lifecycle::hear_session::HearSession;
use sync_replica::decisions::lifecycle::reidentify::Reidentify;
use sync_replica::decisions::lifecycle::sign_in::SignIn;
use sync_replica::decisions::lifecycle::sign_out::SignOut;
use sync_replica::decisions::puller::forget::Forget;
use sync_replica::decisions::puller::frame::Frame;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::decisions::puller::pull_response::PullResponse;
use sync_replica::decisions::puller::reconcile::Reconcile;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::decisions::sender::hello::Hello;
use sync_replica::decisions::sender::push::Push;
use sync_replica::decisions::sender::push_response::PushResponse;
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::errors::Refusal;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::identity::IdKind;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::open::OpenScope;
use sync_replica::instance::request_wait::RequestWait;
use sync_replica::limits::Limits;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::model::notice::ReadNotice;
use sync_replica::queries::anchor_place::AnchorPlaceQuery;
use sync_replica::queries::anon_count::AnonCountQuery;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::device_rows::DeviceRowsQuery;
use sync_replica::queries::due::DueQuery;
use sync_replica::queries::freshness::FreshnessQuery;
use sync_replica::queries::head::HeadQuery;
use sync_replica::queries::last_place::LastPlaceQuery;
use sync_replica::queries::notices::NoticesQuery;
use sync_replica::queries::pending_records::PendingRecordsQuery;
use sync_replica::queries::pulled::PulledQuery;
use sync_replica::queries::queued_commands::QueuedCommandsQuery;
use sync_replica::queries::record_id::RecordIdQuery;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::referring::ReferringQuery;
use sync_replica::queries::room::RoomQuery;
use sync_replica::queries::spent::SpentQuery;
use sync_replica::queries::standing::StandingQuery;
use sync_replica::queries::subscriptions::SubscriptionsQuery;
use sync_replica::queries::undo_offers::UndoOffersQuery;
use sync_replica::queries::unsent_writes::UnsentWritesQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::{CorpusError, HostError};
use crate::names::EntryName;
use crate::probe::load_probe_registry;
use crate::replica::probe_hooks::ProbeHooks;
use crate::replica::shown::Shown;
use crate::replica::tabled_hooks::TabledHooks;

// The runner's table: one call by the name the replica knows it by, with the arguments of the corpus's step of that name, and what its host hands it beside them. A host hands exactly that, so a call the table gives too little or too much is found by the call. Each call is written here once, for every host.
#[derive(Clone, Debug)]
pub struct StepCall {
    name: &'static str,
    args: Json,
    // The tab whose instance the call is handed, by the actor that tab's engine started with.
    tab: Option<EngineActor>,
    moment: Option<ClockReading>,
    gesture_ids: Option<Vec<GestureId>>,
    draws: Option<Vec<u8>>,
    replica_ids: Option<Vec<ReplicaId>>,
    actors: Option<Vec<EngineActor>>,
    fork_guards: Option<Vec<ForkGuard>>,
    body: Option<Vec<u8>>,
    // The act a query is read through, as its host would commit it so far.
    act: Option<Box<StepCall>>,
    // How many turns the call has before its process dies; as many as it asks for where it does not.
    turns: Option<usize>,
}

impl StepCall {
    // The request for a vector's given state: its device, written whole into a store that holds nothing.
    pub fn seed_device(device: &Json) -> Self {
        let args = ObjectBuilder::new().json("device", device.clone());
        Self::new(SeedDevice::NAME, args.object())
    }

    // The query for the device the store holds, in the corpus's canonical form, read from its bodies and from nothing else.
    pub fn device() -> Self {
        Self::new(DeviceQuery::NAME, ObjectBuilder::new().object())
    }

    // The same query, ended at a body that does not decode: how an engine meets each that loads its store whole.
    pub fn decoded_device() -> Self {
        let args = ObjectBuilder::new().bool("decoded", true);
        Self::new(DeviceQuery::NAME, args.object())
    }

    // Whether the server tells of a scope as it changes. No step of the corpus asks it.
    pub fn freshness(scope: &ScopeRef, tab: EngineActor, moment: ClockReading) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string());
        Self {
            moment: Some(moment),
            ..Self::new(FreshnessQuery::NAME, args.object()).with_tab(tab)
        }
    }

    // The request that forgets the scopes a call before it met, by the arguments that call's outcome named.
    pub fn forget(unread: &Canonical, tab: EngineActor, moment: ClockReading) -> Self {
        let args = Json::parse(unread.as_str().as_bytes()).unwrap_or(Json::Null);
        Self {
            moment: Some(moment),
            ..Self::new(Forget::NAME, args).with_tab(tab)
        }
    }

    // The query for a scope's records in the active replica, with the names of those the view shows. Its arguments are the step's: the scope, and whether the held entries are drawn.
    pub fn view(scope: &ScopeRef, kind: ViewKind) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args =
            ObjectBuilder::new().str("scope", &scope.to_string()).bool("withHeld", with_held);

        Self::new(ViewQuery::NAME, args.object())
    }

    // The same query for the records named alone, each `[type, id]` as a view's `visible` names one. No step of the corpus asks it: it is what a decision reads of a scope, held by the proof.
    pub fn named_records(scope: &ScopeRef, kind: ViewKind, names: &[Json]) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .bool("withHeld", with_held)
            .json("names", Json::Array(names.into()));

        Self::new(ViewQuery::NAME, args.object())
    }

    // The same query for the records of one type. No step of the corpus asks it: it is what a product's function reads of a type.
    pub fn typed_records(scope: &ScopeRef, kind: ViewKind, type_name: &str) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .bool("withHeld", with_held)
            .str("type", type_name);

        Self::new(ViewQuery::NAME, args.object())
    }

    // The query for the records named, each as it is drawn, as it is stored and as its row confirmed it.
    pub fn records(scope: &ScopeRef, names: &[Json]) -> Self {
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .json("names", Json::Array(names.into()));

        Self::new(RecordsQuery::NAME, args.object())
    }

    // The same query for every record of the scope, or for those of one type: what a product reads of a scope where it asks when the server received each record.
    pub fn records_of(scope: &ScopeRef, type_name: Option<&str>) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string());
        let args = match type_name {
            Some(type_name) => args.str("type", type_name),
            None => args,
        };

        Self::new(RecordsQuery::NAME, args.object())
    }

    // The query for the spent ids among the names asked.
    pub fn spent(scope: &ScopeRef, names: &[Json]) -> Self {
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .json("names", Json::Array(names.into()));

        Self::new(SpentQuery::NAME, args.object())
    }

    // The query for the gestures that wrote the records named and were never sent, oldest first.
    pub fn unsent_writes(scope: &ScopeRef, names: &[Json]) -> Self {
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .json("names", Json::Array(names.into()));

        Self::new(UnsentWritesQuery::NAME, args.object())
    }

    // The query for the commands the queue holds for a scope, as they were committed.
    pub fn queued_commands(scope: &ScopeRef) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string());

        Self::new(QueuedCommandsQuery::NAME, args.object())
    }

    // The query for the names of the records of a scope that an entry of the queue still draws.
    pub fn pending_records(scope: &ScopeRef) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string());

        Self::new(PendingRecordsQuery::NAME, args.object())
    }

    // The query for an id of a record a function is about to create, with the ids it was given before and the random bytes drawn for it so far.
    pub fn record_id(scope: &ScopeRef, type_name: &str, taken: &[&str], drawn: &[u8]) -> Self {
        let taken = taken.iter().map(|id| Json::String((*id).into()));
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .str("type", type_name)
            .json("taken", Json::Array(taken.collect()));

        Self {
            draws: Some(drawn.to_vec()),
            ..Self::new(RecordIdQuery::NAME, args.object())
        }
    }

    // The query for the device rows of a scope's product under the keys named.
    pub fn device_rows(scope: &ScopeRef, keys: &[&str]) -> Self {
        let keys = keys.iter().map(|key| Json::String((*key).into()));
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .json("keys", Json::Array(keys.collect()));

        Self::new(DeviceRowsQuery::NAME, args.object())
    }

    // The same query for the rows of one kind.
    pub fn device_rows_of_kind(scope: &ScopeRef, kind: &str) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string()).str("kind", kind);

        Self::new(DeviceRowsQuery::NAME, args.object())
    }

    // The query for the records of a type that name a record in one of their fields, as drawn or as stored.
    pub fn referring(
        scope: &ScopeRef,
        kind: ViewKind,
        type_name: &str,
        via: &str,
        id: &Json,
    ) -> Self {
        let with_held = match kind {
            ViewKind::Drawn => true,
            ViewKind::Stored => false,
        };
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .bool("withHeld", with_held)
            .str("type", type_name)
            .str("via", via)
            .json("id", id.clone());

        Self::new(ReferringQuery::NAME, args.object())
    }

    // The query for how many records of a capped type a scope shows, and the cap.
    pub fn room(scope: &ScopeRef, type_name: &str) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string()).str("type", type_name);

        Self::new(RoomQuery::NAME, args.object())
    }

    // The query for the last member of a list: the records of a type in the order of a field.
    pub fn last_place(scope: &ScopeRef, type_name: &str, field: &str) -> Self {
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .str("type", type_name)
            .str("field", field);

        Self::new(LastPlaceQuery::NAME, args.object())
    }

    // The query for the key a record dropped into a list would have, below the member named or at the top.
    pub fn anchor_place(
        scope: &ScopeRef,
        type_name: &str,
        field: &str,
        dropped: &RecordId,
        below: Option<&RecordId>,
    ) -> Self {
        let args = ObjectBuilder::new()
            .str("scope", &scope.to_string())
            .str("type", type_name)
            .str("field", field)
            .json("id", dropped.to_json())
            .json("below", below.map_or(Json::Null, RecordId::to_json));

        Self::new(AnchorPlaceQuery::NAME, args.object())
    }

    // The query for how much of a scope a tab's replica received.
    pub fn pulled(scope: &ScopeRef, tab: EngineActor) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string());

        Self::new(PulledQuery::NAME, args.object()).with_tab(tab)
    }

    // The query of the corpus's `notices` step: the notices of the active replica a product is shown, with how many that replica holds that do not decode.
    pub fn notices(product: &str) -> Self {
        let args = ObjectBuilder::new().str("product", product);

        Self::new(NoticesQuery::NAME, args.object())
    }

    // The request by which a product dismisses notices, by their ids. It answers for each whether the active replica holds it; the corpus's `dismiss` step names one.
    pub fn dismiss(notices: &[&str]) -> Self {
        let notices: Vec<ReadNotice> = notices.iter().map(|id| ReadNotice::whole(id)).collect();
        Self::dismiss_as_read(&notices)
    }

    // The same, where a person has read so much of each notice and no more.
    pub fn dismiss_as_read(notices: &[ReadNotice]) -> Self {
        let notices = notices.iter().map(ReadNotice::to_json);
        let args = ObjectBuilder::new().json("notices", Json::Array(notices.collect()));

        Self::new(Dismiss::NAME, args.object())
    }

    // The request by which a product opens a scope in the host's first tab: one more holder of it. It answers as the corpus's step does, `gone` of a scope known gone and otherwise nothing.
    pub fn subscribe(scope: &OpenScope) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.scope().to_string());
        Self {
            tab: Some(starting_actor()),
            ..Self::new(Subscribe::NAME, args.object())
        }
    }

    // The query for the scopes the active replica is subscribed to, with what the host's first tab holds open, by their names.
    pub fn subscriptions() -> Self {
        Self {
            tab: Some(starting_actor()),
            ..Self::new(SubscriptionsQuery::NAME, ObjectBuilder::new().object())
        }
    }

    // The query for the active replica's binding, which a write is planned under.
    pub fn binding() -> Self {
        Self::new(BindingQuery::NAME, ObjectBuilder::new().object())
    }

    // The corpus's `engineStart` step as a host with somebody before it asks it: every member of the step but the runner's own, which is its copy of the fork guard where it keeps one, with the replica ids, the actors and the fork guards minted for it so far. It is handed no instance: it answers the first.
    pub fn engine_start(
        step: &Json,
        replica_ids: &[ReplicaId],
        actors: &[EngineActor],
        fork_guards: &[ForkGuard],
    ) -> Self {
        let members = step.as_object().map(Object::members).unwrap_or_default().iter();
        let said = members.filter(|(name, _)| !Self::RUNNERS.contains(&&**name));
        let present = ObjectBuilder::new().bool("present", true);
        let args = said.fold(present, |args, (name, value)| {
            args.json(name, value.clone())
        });

        Self {
            replica_ids: Some(replica_ids.to_vec()),
            actors: Some(actors.to_vec()),
            fork_guards: Some(fork_guards.to_vec()),
            ..Self::new(EngineStart::NAME, args.object())
        }
    }

    // The gate of a write planned under a binding, asked by a tab at the clocks' one reading.
    pub fn head(binding: &Json, tab: EngineActor, moment: ClockReading) -> Self {
        let args = ObjectBuilder::new().json("binding", binding.clone());
        Self {
            tab: Some(tab),
            moment: Some(moment),
            ..Self::new(HeadQuery::NAME, args.object())
        }
    }

    // The corpus's `commit` step as a tab asks it: every member of the step but the runner's own, with the binding it was planned under, at the clocks' one reading, with the gesture ids minted and the random bytes drawn for it so far.
    pub fn commit(
        step: &Json,
        binding: &Json,
        tab: EngineActor,
        moment: ClockReading,
        minted: &[GestureId],
        drawn: &[u8],
    ) -> Self {
        let members = step.as_object().map(Object::members).unwrap_or_default().iter();
        let said = members.filter(|(name, _)| !Self::RUNNERS.contains(&&**name));
        let planned = ObjectBuilder::new().json("binding", binding.clone());
        let args = said.fold(planned, |args, (name, value)| {
            args.json(name, value.clone())
        });

        Self {
            tab: Some(tab),
            moment: Some(moment),
            gesture_ids: Some(minted.to_vec()),
            draws: Some(drawn.to_vec()),
            ..Self::new(Commit::NAME, args.object())
        }
    }

    // The corpus's `release` step: the hold of one entry of the active replica ends, by the entry's local id.
    pub fn release(local_id: &str) -> Self {
        let args = ObjectBuilder::new().str("localId", local_id);
        Self::new(Release::NAME, args.object())
    }

    // The corpus's `releaseAll` step: the app is left, and every hold of the store ends.
    pub fn release_all() -> Self {
        Self::new(ReleaseAll::NAME, ObjectBuilder::new().object())
    }

    // The corpus's `releaseDue` step: the timer of the holds fires at the clocks' one reading.
    pub fn release_due(moment: ClockReading) -> Self {
        Self {
            moment: Some(moment),
            ..Self::new(ReleaseDue::NAME, ObjectBuilder::new().object())
        }
    }

    // The corpus's `undo` step: a held gesture of the active replica is taken back, by its id.
    pub fn undo(gesture_id: &str) -> Self {
        let args = ObjectBuilder::new().str("gestureId", gesture_id);
        Self::new(Undo::NAME, args.object())
    }

    // The corpus's `commitAct` step as a tab asks it: its segments, each the scope, the changes and the opts of a commit, held whole where one of them holds, under the id its opts give, with what a commit is handed.
    pub fn commit_act(
        step: &Json,
        binding: &Json,
        tab: EngineActor,
        moment: ClockReading,
        minted: &[GestureId],
        drawn: &[u8],
    ) -> Self {
        let segments = step.get("segments").and_then(Json::as_array).unwrap_or_default();
        let holds = |segment: &Json| {
            let hold = segment.get("opts").and_then(|opts| opts.get("hold"));
            hold.and_then(Json::as_bool) == Some(true)
        };
        let args = ObjectBuilder::new()
            .json("binding", binding.clone())
            .json("gestures", Json::Array(segments.into()))
            .bool("hold", segments.iter().any(holds));
        let args = match step.get("given") {
            Some(given) => args.json("given", given.clone()),
            None => args,
        };
        let args = match step.get("opts").and_then(|opts| opts.get("gestureId")) {
            Some(gesture_id) => args.json("gestureId", gesture_id.clone()),
            None => args,
        };

        Self {
            tab: Some(tab),
            moment: Some(moment),
            gesture_ids: Some(minted.to_vec()),
            draws: Some(drawn.to_vec()),
            ..Self::new(CommitAct::NAME, args.object())
        }
    }

    // The corpus's `signIn` step: every member of the step but the runner's own, with the replica ids minted for it so far.
    pub fn sign_in(step: &Json, replica_ids: &[ReplicaId]) -> Self {
        Self {
            replica_ids: Some(replica_ids.to_vec()),
            ..Self::new(SignIn::NAME, Self::said(step))
        }
    }

    // The corpus's `signOut` step, as a sign-in's is made.
    pub fn sign_out(step: &Json, replica_ids: &[ReplicaId]) -> Self {
        Self {
            replica_ids: Some(replica_ids.to_vec()),
            ..Self::new(SignOut::NAME, Self::said(step))
        }
    }

    // The corpus's `discardUnsent` step: what an account that signed out left is given up, by its replica's id.
    pub fn discard_unsent(step: &Json) -> Self {
        Self::new(DiscardUnsent::NAME, Self::said(step))
    }

    // The `beginSignIn` step: a sign-in as an account is remembered, or the account signed in signs in again.
    pub fn begin_sign_in(step: &Json) -> Self {
        Self::new(BeginSignIn::NAME, Self::said(step))
    }

    // The `askSignIn` step: what a sign-in would ask of the store.
    pub fn ask_sign_in(step: &Json) -> Self {
        Self::new(AskSignIn::NAME, Self::said(step))
    }

    // The query for where the store stands in an account change.
    pub fn standing() -> Self {
        Self::new(StandingQuery::NAME, ObjectBuilder::new().object())
    }

    // The query for when the first hold ends, and for whom a version of the app asks its server and what it owes.
    pub fn due(app_version: &str) -> Self {
        Self::new(
            DueQuery::NAME,
            ObjectBuilder::new().str("appVersion", app_version).object(),
        )
    }

    // The corpus's `cancelSignIn` step: the sign-in that waits as an account, or by a session, is turned away from.
    pub fn cancel_sign_in(step: &Json) -> Self {
        Self::new(CancelSignIn::NAME, Self::said(step))
    }

    // The corpus's `beginSignOut` step, at the clocks' one reading.
    pub fn begin_sign_out(step: &Json, moment: ClockReading) -> Self {
        Self {
            moment: Some(moment),
            ..Self::new(BeginSignOut::NAME, Self::said(step))
        }
    }

    // The corpus's `flushSignOut` step, which says how far the open sign-out has come.
    pub fn flush_sign_out(moment: ClockReading) -> Self {
        Self {
            moment: Some(moment),
            ..Self::new(FlushSignOut::NAME, ObjectBuilder::new().object())
        }
    }

    // The corpus's `cancelSignOut` step: the open sign-out ends, or that of the holder it names.
    pub fn cancel_sign_out(step: &Json) -> Self {
        Self::new(CancelSignOut::NAME, Self::said(step))
    }

    // The corpus's `clearCleanup` step: the host did what a finished sign-out left it.
    pub fn clear_cleanup(step: &Json) -> Self {
        Self::new(ClearCleanup::NAME, Self::said(step))
    }

    // The corpus's `hearSession` step: what a browser's page read of the account.
    pub fn hear_session(step: &Json) -> Self {
        Self::new(HearSession::NAME, Self::said(step))
    }

    // The corpus's `endSession` step: the server answered the end of a session.
    pub fn end_session(step: &Json) -> Self {
        Self::new(EndSession::NAME, Self::said(step))
    }

    // The corpus's `reidentify` step, asked by a tab, with the replica id and the actor minted for it so far.
    pub fn reidentify(tab: EngineActor, replica_ids: &[ReplicaId], actors: &[EngineActor]) -> Self {
        Self {
            replica_ids: Some(replica_ids.to_vec()),
            actors: Some(actors.to_vec()),
            ..Self::new(Reidentify::NAME, ObjectBuilder::new().object()).with_tab(tab)
        }
    }

    // The corpus's `epochChange` step, as a re-identify's is made.
    pub fn epoch_change(
        step: &Json,
        tab: EngineActor,
        replica_ids: &[ReplicaId],
        actors: &[EngineActor],
    ) -> Self {
        Self {
            replica_ids: Some(replica_ids.to_vec()),
            actors: Some(actors.to_vec()),
            ..Self::new(EpochChange::NAME, Self::said(step)).with_tab(tab)
        }
    }

    // The corpus's `anonCount` step: how many records a replica's queue creates or changes in a product.
    pub fn anon_count(step: &Json) -> Self {
        Self::new(AnonCountQuery::NAME, Self::said(step))
    }

    // The query for the gestures a scope of the active replica can still take back. No step of the corpus asks it: it is what an Undo banner reads.
    pub fn undo_offers(scope: &ScopeRef) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.to_string());
        Self::new(UndoOffersQuery::NAME, args.object())
    }

    // The members of a step that the runner reads for itself: which step it is, the device's clock and the tab that asks.
    const RUNNERS: [&'static str; 3] = ["actor", "deviceNow", "op"];

    // What a step says of its request: every member of it but the runner's own.
    fn said(step: &Json) -> Json {
        let members = step.as_object().map(Object::members).unwrap_or_default().iter();
        let said = members.filter(|(name, _)| !Self::RUNNERS.contains(&&**name));
        let args = said.fold(ObjectBuilder::new(), |args, (name, value)| {
            args.json(name, value.clone())
        });
        args.object()
    }

    // A call that is handed nothing beside its arguments.
    fn new(name: &'static str, args: Json) -> Self {
        Self {
            name,
            args,
            tab: None,
            moment: None,
            gesture_ids: None,
            draws: None,
            replica_ids: None,
            actors: None,
            fork_guards: None,
            body: None,
            act: None,
            turns: None,
        }
    }

    // The same query over what an act so far would leave, which is its `commitAct` as a tab asks it. No step of the corpus asks one: it is what an act's product reads before its next gesture.
    pub fn through(self, act: StepCall) -> Self {
        Self {
            act: Some(Box::new(act)),
            ..self
        }
    }

    // The corpus's `push` step: what the device has to send now, asked by a tab of a build at the clocks' one reading.
    pub fn push(step: &Json, tab: EngineActor, moment: ClockReading) -> Self {
        let args = ObjectBuilder::new().str("appVersion", Self::app_version(step));
        let args = match step.get("limit") {
            Some(limit) => args.json("limit", limit.clone()),
            None => args,
        };

        Self {
            moment: Some(moment),
            ..Self::new(Push::NAME, args.object()).with_tab(tab)
        }
    }

    // The corpus's `pushResponse` step: the server's answer to the last push, with the ids minted and the random bytes drawn for it so far.
    pub fn push_response(
        step: &Json,
        tab: EngineActor,
        moment: ClockReading,
        replica_ids: &[ReplicaId],
        actors: &[EngineActor],
        drawn: &[u8],
    ) -> Self {
        // A process that dies after so many results had one turn before them, which checked the answer.
        let died = step.get("dieAfter").and_then(Json::as_number).and_then(Number::safe_count);
        let turns = died.and_then(|results| usize::try_from(results + 1).ok());
        let answered = Self::answered(PushResponse::NAME, step, tab, &moment, drawn);

        Self {
            moment: Some(moment),
            replica_ids: Some(replica_ids.to_vec()),
            actors: Some(actors.to_vec()),
            turns,
            ..answered
        }
    }

    // The corpus's `pull` step: of the scopes it names, or of the whole subscription set.
    pub fn pull(step: &Json, tab: EngineActor, moment: ClockReading) -> Self {
        let args = ObjectBuilder::new().str("appVersion", Self::app_version(step));
        let args = match step.get("scopes") {
            Some(scopes) => args.json("scopes", scopes.clone()),
            None => args.bool("every", true),
        };

        Self {
            moment: Some(moment),
            ..Self::new(Pull::NAME, args.object()).with_tab(tab)
        }
    }

    // The corpus's `pullResponse` step: the server's answer to the last pull, with the ids minted and the random bytes drawn for it so far.
    pub fn pull_response(
        step: &Json,
        tab: EngineActor,
        moment: ClockReading,
        replica_ids: &[ReplicaId],
        actors: &[EngineActor],
        drawn: &[u8],
    ) -> Self {
        // The one turn before the first page's says nothing of a page, and the law counts it not.
        let died = step.get("dieAfter").and_then(Json::as_number).and_then(Number::safe_count);
        let turns = died.and_then(|written| usize::try_from(written + 1).ok());
        let answered = Self::answered(PullResponse::NAME, step, tab, &moment, drawn);

        Self {
            moment: Some(moment),
            replica_ids: Some(replica_ids.to_vec()),
            actors: Some(actors.to_vec()),
            turns,
            ..answered
        }
    }

    // The corpus's `reconcile` step: of the scopes it names, or of the subscription set as the store has it.
    pub fn reconcile(step: &Json, tab: EngineActor) -> Self {
        let args = match step.get("scopes") {
            Some(scopes) => ObjectBuilder::new().json("scopes", scopes.clone()),
            None => ObjectBuilder::new(),
        };
        Self::new(Reconcile::NAME, args.object()).with_tab(tab)
    }

    pub fn unsubscribe(scope: &OpenScope, tab: EngineActor) -> Self {
        let args = ObjectBuilder::new().str("scope", &scope.scope().to_string());
        Self::new(Reconcile::UNSUBSCRIBE, args.object()).with_tab(tab)
    }

    // The corpus's `frame` step: a message of the live socket, as the bytes of its canonical form. The corpus opens no socket, so it says no binding.
    pub fn frame(step: &Json, tab: EngineActor, moment: ClockReading, drawn: &[u8]) -> Self {
        let args = ObjectBuilder::new().str("appVersion", Self::app_version(step));
        let frame = Canonical::new(step.get("frame").unwrap_or(&Json::Null));
        Self {
            moment: Some(moment),
            draws: Some(drawn.to_vec()),
            body: Some(frame.into_string().into_bytes()),
            ..Self::new(Frame::NAME, args.object()).with_tab(tab)
        }
    }

    // The corpus's `hello` step: the server's answer to a hello.
    pub fn hello(step: &Json, tab: EngineActor, moment: &ClockReading, drawn: &[u8]) -> Self {
        Self::answered(Hello::NAME, step, tab, moment, drawn)
    }

    // An answer of the server's as a step gives it: its body as the bytes of its canonical form, and the clocks read around the request, which the step gives whole, or as two instants of a steady clock, or not at all.
    fn answered(
        name: &'static str,
        step: &Json,
        tab: EngineActor,
        moment: &ClockReading,
        drawn: &[u8],
    ) -> Self {
        let reading = |whole: &str, instant: &str| {
            let at = step.get(instant).and_then(Json::as_number).and_then(Number::safe_count);
            let steady = at.map(|at| ClockReading::new(at, at, "boot-1").to_json());
            step.get(whole).cloned().or(steady).unwrap_or_else(|| moment.to_json())
        };
        let response = step.get("response");
        let status = response.and_then(|response| response.get("status")).cloned();
        let body = response.and_then(|response| response.get("body"));
        let body = body.map(|body| Canonical::new(body).into_string().into_bytes());

        let args = ObjectBuilder::new()
            .str("appVersion", Self::app_version(step))
            .bool("live", false)
            .json("recv", reading("recv", "tRecv"))
            .json("send", reading("send", "tSend"))
            .json("status", status.unwrap_or(Json::Null));
        Self {
            draws: Some(drawn.to_vec()),
            body: Some(body.unwrap_or_default()),
            ..Self::new(name, args.object()).with_tab(tab)
        }
    }

    // The version of the app a step names, or the one the corpus's runner has where it names none.
    fn app_version(step: &Json) -> &str {
        step.get("appVersion").and_then(Json::as_str).unwrap_or("1")
    }

    // The same call as another tab asks it: the one an engine start made, once a vector ran one.
    pub fn with_tab(self, tab: EngineActor) -> Self {
        Self {
            tab: Some(tab),
            ..self
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn args(&self) -> &Json {
        &self.args
    }

    // The tab whose instance the call is handed; none where it takes no instance.
    pub fn tab(&self) -> Option<EngineActor> {
        self.tab
    }

    // The clocks' reading the call is handed; none where it reads no clock.
    pub fn moment(&self) -> Option<&ClockReading> {
        self.moment.as_ref()
    }

    // The gesture ids the call is handed; none where it names no gesture.
    pub fn gesture_ids(&self) -> Option<&[GestureId]> {
        self.gesture_ids.as_deref()
    }

    // The random bytes the call is handed; none where it mints no id.
    pub fn draws(&self) -> Option<&[u8]> {
        self.draws.as_deref()
    }

    // The replica ids the call is handed; none where it makes no replica and re-identifies none.
    pub fn replica_ids(&self) -> Option<&[ReplicaId]> {
        self.replica_ids.as_deref()
    }

    // The actors the call is handed; none where it gives no instance a new one.
    pub fn actors(&self) -> Option<&[EngineActor]> {
        self.actors.as_deref()
    }

    // The body of the server's answer the call is handed; none where it takes none in.
    pub fn act(&self) -> Option<&StepCall> {
        self.act.as_deref()
    }

    pub fn body(&self) -> Option<&[u8]> {
        self.body.as_deref()
    }

    // The call as its next turn makes it: an instance that took a new actor is held by the tab of that one from there on.
    pub fn next_turn(&self) -> Self {
        let renewed = self.actors.as_ref().and_then(|actors| actors.first().copied());
        Self {
            tab: renewed.or(self.tab),
            ..self.clone()
        }
    }

    // Whether the call is made again after so many turns of it, where the last one asked for another.
    pub fn goes_on_after(&self, turns: usize) -> bool {
        self.turns.is_none_or(|most| turns < most)
    }

    // The fork guards the call is handed; none where it gives the store none.
    pub fn fork_guards(&self) -> Option<&[ForkGuard]> {
        self.fork_guards.as_deref()
    }
}

// The actor a vector's engine instance starts with where the vector names none and runs no start, as the corpus's README has it.
pub fn starting_actor() -> EngineActor {
    match Actor::new("r_aaaaaaaaaaaa").ok().and_then(EngineActor::new) {
        Some(actor) => actor,
        None => unreachable!("the corpus's starting actor is an engine's actor"),
    }
}

// The client-step runner's port: a host that holds one vector's store and the instance of each tab that asks, and carries a call in whichever form of the replica's calls it makes. It knows no call by its name.
pub trait StepHost {
    // A request decided inside one transaction, its writes applied and its instance adopted. What it answered whoever asked, and null where it answers nothing.
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError>;

    // A query answered inside one read transaction.
    fn query(&self, call: &StepCall) -> Result<Canonical, HostError>;

    // What the requests it decided told whoever observes the engine, in order, each as the corpus names it.
    fn events(&self) -> &[Canonical];

    // What the requests it decided reported to whoever runs the service, in order, each word as the library names it.
    fn telemetry(&self) -> &[Canonical];

    // What the requests it decided moved in what the active replica's views show, in order: one change for each that moved anything.
    fn changes(&self) -> &[Canonical];
}

// What a vector runs under that the others do not: the bounds it shrinks, and the hooks its tables answer for.
#[derive(Clone)]
pub struct VectorTerms {
    limits: Limits,
    products: Arc<dyn ProductHooks>,
}

impl VectorTerms {
    pub fn new(limits: Limits, products: Arc<dyn ProductHooks>) -> Self {
        Self { limits, products }
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn products(&self) -> &Arc<dyn ProductHooks> {
        &self.products
    }
}

// Where the runner gets its hosts: a new one for each vector, whose store holds nothing.
pub trait StepHosts {
    fn open(&self) -> Box<dyn StepHost + '_>;

    // The same hosts under what a vector says of its own.
    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts>;
}

// What one vector's steps came to: the corpus's expectation of it as the runner answers it, and why each step that threw did.
pub struct Stepped {
    vector: EntryName,
    answer: Json,
    thrown: Vec<HostError>,
}

impl Stepped {
    pub fn vector(&self) -> &EntryName {
        &self.vector
    }

    // What every step returned, the device after the last, and the entries they ended.
    pub fn answer(&self) -> &Json {
        &self.answer
    }

    // Why each step that answered `{throws: true}` did, in the host's words: the corpus tells no throw from another.
    pub fn thrown(&self) -> &[HostError] {
        &self.thrown
    }
}

// The client-step runner, as far as it is built: it gives each vector a host of its own, seeds its device, and runs the steps that commit a gesture, open a scope, start the engine, end a hold, take a held gesture back, sign an account in or out by its phases, begin a sign-in or ask what it would, say where a store stands in one, hear of a browser's session, give up what one left, read the binding, read a view, read a product's notices and dismiss one. It holds each step's change to what the step moved in what the active replica shows.
pub struct StepRunner<'h> {
    hosts: &'h dyn StepHosts,
}

impl<'h> StepRunner<'h> {
    pub fn new(hosts: &'h dyn StepHosts) -> Self {
        Self { hosts }
    }

    // Each vector of a file of client steps: the device it starts from, seeded into its host and read back from the store.
    pub fn seeded_devices(
        &self,
        file: &CorpusFile,
    ) -> Result<Vec<(EntryName, Canonical)>, CorpusError> {
        let mut seeded = Vec::new();
        for vector in file.vectors()? {
            let failed = |error: HostError| CorpusError::HostFailed {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            };
            if vector.input().get("steps").and_then(Json::as_array).is_none() {
                return Err(file.malformed(vector, "holds no list of steps"));
            }
            let Some(device) = vector.input().get("device") else {
                return Err(file.malformed(vector, "holds no device to start from"));
            };

            let mut host = self.hosts.open();
            host.request(&StepCall::seed_device(device)).map_err(failed)?;
            let read_back = host.query(&StepCall::device()).map_err(failed)?;

            seeded.push((vector.name().clone(), read_back));
        }

        Ok(seeded)
    }

    // Every vector of a file of client steps but those that still wait for their claim, each run from its device.
    pub fn stepped(
        &self,
        file: &CorpusFile,
        waiting: &BTreeSet<EntryName>,
    ) -> Result<Vec<Stepped>, CorpusError> {
        let claimed = file.vectors()?.iter().filter(|vector| !waiting.contains(vector.name()));
        claimed.map(|vector| self.vector_stepped(file, vector)).collect()
    }

    // One vector: its device seeded into a host of its own, its steps run in order, and the device read back. A step of a kind the runner does not run yet ends the run: nothing is passed over.
    pub fn vector_stepped(
        &self,
        file: &CorpusFile,
        vector: &Vector,
    ) -> Result<Stepped, CorpusError> {
        let failed = |error: HostError| CorpusError::HostFailed {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        };
        let parsed = |answer: Canonical| {
            let answer = Json::parse(answer.as_str().as_bytes());
            answer.map_err(|error| CorpusError::AnswerNotJson {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            })
        };
        let Some(steps) = vector.input().get("steps").and_then(Json::as_array) else {
            return Err(file.malformed(vector, "holds no list of steps"));
        };
        let Some(device) = vector.input().get("device") else {
            return Err(file.malformed(vector, "holds no device to start from"));
        };

        // A vector may shrink a bound for itself, and runs in hosts under it. The runner shrinks the two a commit holds a gesture to; a vector that names another fails: nothing is passed over.
        let shrunk = match vector.input().get("limits") {
            Some(limits) => {
                let known = ["EFFECT_MAX_BYTES", "PUSH_MAX_BYTES"];
                let limits = limits.as_object().filter(|limits| limits.holds_only(&known));
                let other = "names limits other than PUSH_MAX_BYTES and EFFECT_MAX_BYTES, or one that is no count of bytes";
                let named = limits.ok_or_else(|| file.malformed(vector, other))?;

                let mut shrunk = Limits::new();
                for (name, bytes) in named.members() {
                    let bytes = bytes.as_number().and_then(Number::safe_count);
                    let bytes = bytes.and_then(|bytes| usize::try_from(bytes).ok());
                    let bytes = bytes.ok_or_else(|| file.malformed(vector, other))?;
                    shrunk = match &**name {
                        "EFFECT_MAX_BYTES" => shrunk.with_effect_max_bytes(ByteCount::new(bytes)),
                        _ => shrunk.with_push_max_bytes(ByteCount::new(bytes)),
                    };
                }
                Some(shrunk)
            }
            None => None,
        };
        // A step whose process dies counts the results it had taken, and so does one whose hook fails, so each has a turn of its own.
        let tabled = TabledHooks::new(vector.input());
        let dies = steps.iter().any(|step| step.get("dieAfter").is_some());
        let shrunk = match dies || tabled.is_some() {
            true => Some(shrunk.unwrap_or_default().with_results_per_turn(1)),
            false => shrunk,
        };
        // A step may say how many rows of a page one transaction takes, and how many entries it settles. No vector says two things of either.
        let shrunk = ["chunk", "settle"].into_iter().fold(shrunk, |shrunk, bound| {
            let said = steps.iter().find_map(|step| step.get(bound)?.as_number()?.safe_count());
            let Some(most) = said.and_then(|most| usize::try_from(most).ok()) else {
                return shrunk;
            };
            let limits = shrunk.unwrap_or_default();
            Some(match bound {
                "chunk" => limits.with_rows_per_turn(most),
                _ => limits.with_settled_per_turn(most),
            })
        });
        let products: Arc<dyn ProductHooks> = match tabled {
            Some(tabled) => Arc::new(tabled),
            None => Arc::new(ProbeHooks),
        };
        let under = shrunk.map(|limits| self.hosts.under(VectorTerms::new(limits, products)));
        let hosts: &dyn StepHosts = match &under {
            Some(under) => under.as_ref(),
            None => self.hosts,
        };

        // A vector's draws are indices, each below the length of the alphabet it chooses from. An index is the byte that chooses its symbol, so the queue is handed as bytes.
        let mut draws: Vec<u8> = match vector.input().get("draws") {
            Some(draws) => {
                let indices = draws.as_array().map(|indices| indices.iter());
                let bytes = indices.map(|indices| {
                    indices.map(|index| {
                        let index = index.as_number().and_then(Number::safe_count);
                        index.and_then(|index| u8::try_from(index).ok())
                    })
                });
                let bytes = bytes.and_then(|bytes| bytes.collect::<Option<Vec<u8>>>());
                bytes.ok_or_else(|| file.malformed(vector, "draws are not indices below 256"))?
            }
            None => Vec::new(),
        };

        // The ids a vector gives its steps of the lifecycle to take: replica ids, actors and fork guards, each a queue taken from its front.
        let listed = |member: &str| match vector.input().get(member) {
            Some(listed) => {
                let texts = listed.as_array().map(|texts| texts.iter().map(Json::as_str));
                texts.and_then(|texts| texts.collect::<Option<Vec<&str>>>())
            }
            None => Some(Vec::new()),
        };
        let replica_ids = listed("ids").and_then(|ids| {
            ids.into_iter().map(|id| ReplicaId::new(id).ok()).collect::<Option<VecDeque<_>>>()
        });
        let actors = listed("actors").and_then(|actors| {
            let actor = |actor: &str| Actor::new(actor).ok().and_then(EngineActor::new);
            actors.into_iter().map(actor).collect::<Option<VecDeque<EngineActor>>>()
        });
        let fork_guards = listed("forkGuards");
        let (Some(mut replica_ids), Some(mut actors), Some(fork_guards)) =
            (replica_ids, actors, fork_guards)
        else {
            let not_ids = "gives ids, actors or forkGuards that are no list of them";
            return Err(file.malformed(vector, not_ids));
        };
        let mut fork_guards: VecDeque<ForkGuard> =
            fork_guards.into_iter().map(ForkGuard::new).collect();

        let mut host = hosts.open();
        host.request(&StepCall::seed_device(device)).map_err(failed)?;

        // The host's first tab: the one the corpus's engine starts with, until a step starts another.
        let mut first_tab = starting_actor();

        // What the active replica shows whoever observes it, as its queries answer: the device, and the drawn view of each scope it may draw a record in. A seed names no change, so the first reading is the one after it.
        let shown = |host: &dyn StepHost| -> Result<Shown, CorpusError> {
            let device = parsed(host.query(&StepCall::device()).map_err(failed)?)?;
            let binding = parsed(host.query(&StepCall::binding()).map_err(failed)?)?;
            let mut views = Vec::new();
            for scope in Shown::scopes(&device) {
                let view = host.query(&StepCall::view(&scope, ViewKind::Drawn)).map_err(failed)?;
                views.push((scope, parsed(view)?));
            }

            Ok(Shown::new(&device, &binding, &views))
        };

        // The corpus's engine loads its store whole, and so meets what does not decode before its first step: a scope it is in is forgotten, and a body nothing else holds stops every call.
        let mut stopped = None;
        while let Err(error) = host.query(&StepCall::decoded_device()) {
            match error {
                HostError::Forgets(unread) => {
                    let moment = ClockReading::new(0, 0, "boot-1");
                    let forget = StepCall::forget(&unread, first_tab, moment);
                    host.request(&forget).map_err(failed)?;
                }
                HostError::Corrupt(error) => {
                    stopped = Some(error.table().name().to_owned());
                    break;
                }
                HostError::DoorCorrupt { table } => {
                    stopped = Some(table);
                    break;
                }
                error @ (HostError::Refused(_)
                | HostError::NothingNew(_)
                | HostError::LacksIds { .. }
                | HostError::LacksDraws { .. }
                | HostError::ActRefused(_)
                | HostError::Answer(_)
                | HostError::Arguments(_)
                | HostError::DoorRefused { .. }
                | HostError::DoorUnreadable { .. }
                | HostError::OutcomeUnread { .. }) => return Err(failed(error)),
            }
        }
        if let Some(table) = stopped {
            let corrupt = ObjectBuilder::new().str("corrupt", &table).object();
            let returns = steps.iter().map(|_| corrupt.clone()).collect();
            let device = parsed(host.query(&StepCall::device()).map_err(failed)?)?;
            let answer = ObjectBuilder::new()
                .json("returns", Json::Array(returns))
                .json("device", device)
                .json("ended", Json::Array(Box::default()));
            return Ok(Stepped {
                vector: vector.name().clone(),
                answer: answer.object(),
                thrown: Vec::new(),
            });
        }

        let mut shown_before = shown(host.as_ref())?;
        let mut changes: Vec<Json> = Vec::new();
        let mut events_told = 0;

        // The corpus's gesture ids are `g1`, `g2` and so on, one for each commit that takes one, but an id the device carries: a gesture id names one gesture of the device. What a device carries is read off it as the reference's runner reads its own: an entry's gesture, a notice's by its id, and an Undo record's.
        let carried_gestures = |device: &Json| -> BTreeSet<String> {
            let mut carried = BTreeSet::new();
            for replica in device.get("replicas").and_then(Json::as_array).unwrap_or_default() {
                let records = |part: &str| {
                    replica.get(part).and_then(Json::as_array).unwrap_or_default().iter()
                };
                let named = |record: &Json, member: &str| {
                    record.get(member).and_then(Json::as_str).map(str::to_owned)
                };

                carried.extend(records("outbox").filter_map(|entry| named(entry, "gestureId")));
                carried.extend(records("notices").filter_map(|notice| {
                    let local_id =
                        notice.get("id").and_then(Json::as_str)?.strip_prefix("notice:")?;
                    local_id.rsplit_once('/').map(|(gesture, _)| gesture.to_owned())
                }));
                carried.extend(records("journal").filter_map(|act| named(act, "actId")));
                carried
                    .extend(records("inverses").filter_map(|request| named(request, "requestId")));
                carried.extend(
                    records("inverses").filter_map(|request| named(request, "inverseActId")),
                );
                carried.extend(
                    records("cancellations").filter_map(|receipt| named(receipt, "inverseActId")),
                );
            }

            carried
        };
        let mut gestures = 0;
        let mut returns = Vec::new();
        let mut thrown = Vec::new();
        for (place, step) in steps.iter().enumerate() {
            let throws = ObjectBuilder::new().bool("throws", true).object();
            let now = match step.get("deviceNow") {
                Some(now) => now.as_number().and_then(|now| now.safe_count()),
                None => Some(0),
            };
            let Some(now) = now else {
                return Err(file.malformed(vector, "a step's deviceNow is no count"));
            };
            let moment = ClockReading::new(now, now, "boot-1");
            let tab = match step.get("actor") {
                Some(actor) => {
                    let actor = actor.as_str().and_then(|actor| Actor::new(actor).ok());
                    actor.and_then(EngineActor::new)
                }
                None => Some(first_tab),
            };
            let Some(tab) = tab else {
                return Err(file.malformed(vector, "a step's actor is no actor of an engine"));
            };

            let returned = match step.get("op").and_then(Json::as_str) {
                Some("subscribe") => {
                    let scope = step.get("scope").and_then(Json::as_str);
                    let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                    let Some(scope) = scope.as_ref().and_then(OpenScope::new) else {
                        return Err(file.malformed(vector, "a subscribe names no tree or overlay"));
                    };

                    let subscribe = StepCall::subscribe(&scope).with_tab(first_tab);
                    parsed(host.request(&subscribe).map_err(failed)?)?
                }
                Some("engineStart") => {
                    let mut given_ids = Vec::new();
                    let mut given_actors = Vec::new();
                    let mut given_guards = Vec::new();
                    let started = loop {
                        let start =
                            StepCall::engine_start(step, &given_ids, &given_actors, &given_guards);
                        let kinds = match host.request(&start) {
                            Ok(started) => break started,
                            Err(HostError::LacksIds { kinds, .. }) => kinds,
                            Err(
                                error @ (HostError::Refused(_)
                                | HostError::Arguments(_)
                                | HostError::DoorRefused { .. }
                                | HostError::DoorUnreadable { .. }
                                | HostError::Forgets(_)
                                | HostError::Corrupt(_)
                                | HostError::ActRefused(_)
                                | HostError::NothingNew(_)
                                | HostError::LacksDraws { .. }
                                | HostError::Answer(_)
                                | HostError::DoorCorrupt { .. }
                                | HostError::OutcomeUnread { .. }),
                            ) => return Err(failed(error)),
                        };

                        // The start names what it lacks of its host's minting, once all its rows are in: the vector's next of each kind, and the same call again. A vector that gives fewer than its start takes fails: the runner makes up none.
                        for kind in &kinds {
                            let handed = match IdKind::named(kind) {
                                Some(IdKind::Replica) => {
                                    replica_ids.pop_front().map(|id| given_ids.push(id))
                                }
                                Some(IdKind::Actor) => {
                                    actors.pop_front().map(|actor| given_actors.push(actor))
                                }
                                Some(IdKind::ForkGuard) => {
                                    fork_guards.pop_front().map(|guard| given_guards.push(guard))
                                }
                                Some(IdKind::Gesture) | None => None,
                            };
                            if handed.is_none() {
                                let too_few = "gives its engine start fewer ids than it takes";
                                return Err(file.malformed(vector, too_few));
                            }
                        }
                    };

                    // The tab the start made is the host's first from here on.
                    if let [started] = given_actors.as_slice() {
                        first_tab = *started;
                    }
                    parsed(started)?
                }
                Some("notices") => {
                    let Some(product) = step.get("product").and_then(Json::as_str) else {
                        return Err(file.malformed(vector, "a notices step names no product"));
                    };

                    parsed(host.query(&StepCall::notices(product)).map_err(failed)?)?
                }
                Some("dismiss") => {
                    let Some(notice) = step.get("id").and_then(Json::as_str) else {
                        return Err(file.malformed(vector, "a dismiss names no notice"));
                    };

                    // The step names one notice and answers for it alone; the request answers for each it is given.
                    let dismiss = StepCall::dismiss(&[notice]);
                    let held = parsed(host.request(&dismiss).map_err(failed)?)?;
                    let held = held.as_array().and_then(|held| held.first());
                    held.cloned().unwrap_or(Json::Null)
                }
                Some(op @ ("commit" | "commitAct")) => {
                    let binding = parsed(host.query(&StepCall::binding()).map_err(failed)?)?;

                    // A product's function that decides no gesture passed the gate and read its views, and nothing more.
                    let is_act = op == CommitAct::NAME;
                    let commits =
                        is_act || step.get("changes").is_some_and(|changes| *changes != Json::Null);
                    let mut minted = Vec::new();
                    let mut passed = gestures;
                    let mut drawn: Vec<u8> = Vec::new();
                    let ended = loop {
                        let ended = match commits {
                            true => {
                                let moment = moment.clone();
                                let asked = match is_act {
                                    true => StepCall::commit_act,
                                    false => StepCall::commit,
                                };
                                host.request(&asked(step, &binding, tab, moment, &minted, &drawn))
                            }
                            false => host
                                .query(&StepCall::head(&binding, tab, moment.clone()))
                                .map(|_| Canonical::new(&Json::Null)),
                        };

                        // The decision asks for random bytes once it is to mint: as many of the vector's as it asks, or all that are left, and the same call again. It asks for more than it takes, so a second commit that mints finds the queue short and fails its vector: no vector the runner runs has one.
                        if let Err(HostError::LacksDraws { draws: asked, .. }) = &ended {
                            let more = asked.saturating_sub(drawn.len()).min(draws.len());
                            if more > 0 {
                                drawn.extend(draws.drain(..more));
                                continue;
                            }
                        }

                        // And for a gesture id once it is to write: the next of the vector's that the device does not carry as its store holds it now, and the same call again.
                        let lacked = matches!(
                            &ended,
                            Err(HostError::LacksIds { kinds, .. }) if *kinds == [IdKind::Gesture.name()]
                        );
                        if !lacked || !minted.is_empty() {
                            break ended;
                        }

                        let held = parsed(host.query(&StepCall::device()).map_err(failed)?)?;
                        let carried = carried_gestures(&held);
                        passed += 1;
                        while carried.contains(&format!("g{passed}")) {
                            passed += 1;
                        }
                        minted.push(GestureId::new(&format!("g{passed}")));
                    };

                    match ended {
                        // The ids the commit passed are spent, the one it took among them. An act that wrote nothing gives its id back.
                        Ok(answer) => {
                            let answer = parsed(answer)?;
                            if !is_act || answer.get("gestureId").is_some() {
                                gestures = passed;
                            }
                            answer
                        }
                        // A throw of the corpus is a request the replica refuses or a call it cannot read; it takes no gesture id.
                        Err(
                            error @ (HostError::Refused(_)
                            | HostError::Arguments(_)
                            | HostError::DoorRefused { .. }
                            | HostError::DoorUnreadable { .. }),
                        ) => {
                            thrown.push(error);
                            throws
                        }
                        Err(
                            error @ (HostError::Forgets(_)
                            | HostError::Corrupt(_)
                            | HostError::ActRefused(_)
                            | HostError::NothingNew(_)
                            | HostError::LacksIds { .. }
                            | HostError::LacksDraws { .. }
                            | HostError::Answer(_)
                            | HostError::DoorCorrupt { .. }
                            | HostError::OutcomeUnread { .. }),
                        ) => return Err(failed(error)),
                    }
                }
                Some("release") => {
                    let Some(local_id) = step.get("localId").and_then(Json::as_str) else {
                        return Err(file.malformed(vector, "a release names no entry"));
                    };

                    parsed(host.request(&StepCall::release(local_id)).map_err(failed)?)?
                }
                Some("releaseAll") => {
                    parsed(host.request(&StepCall::release_all()).map_err(failed)?)?
                }
                Some("releaseDue") => {
                    parsed(host.request(&StepCall::release_due(moment)).map_err(failed)?)?
                }
                Some("undo") => {
                    let Some(gesture_id) = step.get("gestureId").and_then(Json::as_str) else {
                        return Err(file.malformed(vector, "an undo names no gesture"));
                    };

                    parsed(host.request(&StepCall::undo(gesture_id)).map_err(failed)?)?
                }
                Some("binding") => {
                    let binding = parsed(host.query(&StepCall::binding()).map_err(failed)?)?;

                    // The corpus says of nobody's replica that its account is null, where the binding a host hands back says nothing.
                    let handle = binding.get("handle").cloned().unwrap_or(Json::Null);
                    let account = binding.get("account").cloned().unwrap_or(Json::Null);
                    let binding = ObjectBuilder::new().json("handle", handle);
                    binding.json("account", account).object()
                }
                Some("standing") => parsed(host.query(&StepCall::standing()).map_err(failed)?)?,
                Some("anonCount") => {
                    parsed(host.query(&StepCall::anon_count(step)).map_err(failed)?)?
                }
                Some(
                    op @ ("beginSignIn" | "askSignIn" | "signIn" | "signOut" | "beginSignOut"
                    | "flushSignOut" | "cancelSignOut" | "clearCleanup" | "cancelSignIn"
                    | "hearSession" | "endSession" | "discardUnsent" | "reidentify"
                    | "epochChange"),
                ) => {
                    let mut given_ids: Vec<ReplicaId> = Vec::new();
                    let mut given_actors: Vec<EngineActor> = Vec::new();
                    let ended = loop {
                        let ended = host.request(&match op {
                            "beginSignIn" => StepCall::begin_sign_in(step),
                            "askSignIn" => StepCall::ask_sign_in(step),
                            "signIn" => StepCall::sign_in(step, &given_ids),
                            "signOut" => StepCall::sign_out(step, &given_ids),
                            "cancelSignIn" => StepCall::cancel_sign_in(step),
                            "beginSignOut" => StepCall::begin_sign_out(step, moment.clone()),
                            "flushSignOut" => StepCall::flush_sign_out(moment.clone()),
                            "cancelSignOut" => StepCall::cancel_sign_out(step),
                            "clearCleanup" => StepCall::clear_cleanup(step),
                            "hearSession" => StepCall::hear_session(step),
                            "endSession" => StepCall::end_session(step),
                            "reidentify" => StepCall::reidentify(tab, &given_ids, &given_actors),
                            "epochChange" => {
                                StepCall::epoch_change(step, tab, &given_ids, &given_actors)
                            }
                            _ => StepCall::discard_unsent(step),
                        });

                        // The replica it makes or names anew takes the vector's next id, and the instance its next actor, asked for once all its rows are in, and the same call comes again.
                        let Err(HostError::LacksIds { kinds, .. }) = &ended else {
                            break ended;
                        };
                        for kind in kinds {
                            let handed = match IdKind::named(kind) {
                                Some(IdKind::Replica) => {
                                    replica_ids.pop_front().map(|id| given_ids.push(id))
                                }
                                Some(IdKind::Actor) => {
                                    actors.pop_front().map(|actor| given_actors.push(actor))
                                }
                                Some(IdKind::ForkGuard | IdKind::Gesture) | None => None,
                            };
                            if handed.is_none() {
                                let too_few = "gives an account change fewer ids than it takes";
                                return Err(file.malformed(vector, too_few));
                            }
                        }
                    };

                    // The tab whose actor is another from here on is the host's first.
                    if let [renewed] = given_actors.as_slice() {
                        first_tab = *renewed;
                    }
                    match ended {
                        Ok(answer) => parsed(answer)?,
                        // A throw of the corpus is an account change the store's state refuses.
                        Err(error @ (HostError::Refused(_) | HostError::DoorRefused { .. })) => {
                            thrown.push(error);
                            throws
                        }
                        Err(
                            error @ (HostError::Arguments(_)
                            | HostError::DoorUnreadable { .. }
                            | HostError::Forgets(_)
                            | HostError::Corrupt(_)
                            | HostError::ActRefused(_)
                            | HostError::NothingNew(_)
                            | HostError::LacksIds { .. }
                            | HostError::LacksDraws { .. }
                            | HostError::Answer(_)
                            | HostError::DoorCorrupt { .. }
                            | HostError::OutcomeUnread { .. }),
                        ) => return Err(failed(error)),
                    }
                }
                Some("push") => {
                    parsed(host.request(&StepCall::push(step, tab, moment)).map_err(failed)?)?
                }
                Some("pull") => {
                    parsed(host.request(&StepCall::pull(step, tab, moment)).map_err(failed)?)?
                }
                Some("reconcile") => {
                    parsed(host.request(&StepCall::reconcile(step, tab)).map_err(failed)?)?
                }
                Some("unsubscribe") => {
                    let scope = step.get("scope").and_then(Json::as_str);
                    let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                    let Some(scope) = scope.as_ref().and_then(OpenScope::new) else {
                        let none = "an unsubscribe names no tree or overlay";
                        return Err(file.malformed(vector, none));
                    };
                    parsed(host.request(&StepCall::unsubscribe(&scope, tab)).map_err(failed)?)?
                }
                Some("subscriptions") => {
                    let set = StepCall::subscriptions().with_tab(tab);
                    parsed(host.query(&set).map_err(failed)?)?
                }
                Some(op @ ("pushResponse" | "pullResponse" | "hello" | "frame")) => {
                    let mut given_ids: Vec<ReplicaId> = Vec::new();
                    let mut given_actors: Vec<EngineActor> = Vec::new();
                    // An answer to a pull takes many turns. It is given its bytes with the first, since asked again halfway it would go on under an actor its first turn may have renewed.
                    let mut drawn: Vec<u8> = match op {
                        "pullResponse" => vec![0; RequestWait::DRAWS],
                        _ => Vec::new(),
                    };
                    let ended = loop {
                        let ended = host.request(&match op {
                            "hello" => StepCall::hello(step, tab, &moment, &drawn),
                            "frame" => StepCall::frame(step, tab, moment.clone(), &drawn),
                            "pullResponse" => StepCall::pull_response(
                                step,
                                tab,
                                moment.clone(),
                                &given_ids,
                                &given_actors,
                                &drawn,
                            ),
                            _ => StepCall::push_response(
                                step,
                                tab,
                                moment.clone(),
                                &given_ids,
                                &given_actors,
                                &drawn,
                            ),
                        });

                        // How long the sender sleeps is no part of a vector, so its bytes are any.
                        if let Err(HostError::LacksDraws { draws: asked, .. }) = &ended
                            && *asked > drawn.len()
                        {
                            drawn.resize(*asked, 0);
                            continue;
                        }

                        let Err(HostError::LacksIds { kinds, .. }) = &ended else {
                            break ended;
                        };
                        for kind in kinds {
                            let handed = match IdKind::named(kind) {
                                Some(IdKind::Replica) => {
                                    replica_ids.pop_front().map(|id| given_ids.push(id))
                                }
                                Some(IdKind::Actor) => {
                                    actors.pop_front().map(|actor| given_actors.push(actor))
                                }
                                Some(IdKind::ForkGuard | IdKind::Gesture) | None => None,
                            };
                            if handed.is_none() {
                                let too_few = "gives an answer fewer ids than it takes";
                                return Err(file.malformed(vector, too_few));
                            }
                        }
                    };

                    if let [renewed] = given_actors.as_slice() {
                        first_tab = *renewed;
                    }
                    match ended {
                        Ok(answer) => parsed(answer)?,
                        // A hook whose answer cannot be applied fails its turn, and the corpus says so in a word of its own.
                        Err(HostError::Refused(Refusal::Misanswered(_))) => {
                            ObjectBuilder::new().str("failed", "hook").object()
                        }
                        Err(HostError::DoorRefused { code, .. }) if &*code == "misanswered" => {
                            ObjectBuilder::new().str("failed", "hook").object()
                        }
                        // A throw of the corpus is an answer that is none of the law's.
                        Err(error @ (HostError::Refused(_) | HostError::DoorRefused { .. })) => {
                            thrown.push(error);
                            throws
                        }
                        Err(
                            error @ (HostError::Arguments(_)
                            | HostError::DoorUnreadable { .. }
                            | HostError::Forgets(_)
                            | HostError::Corrupt(_)
                            | HostError::ActRefused(_)
                            | HostError::NothingNew(_)
                            | HostError::LacksIds { .. }
                            | HostError::LacksDraws { .. }
                            | HostError::Answer(_)
                            | HostError::DoorCorrupt { .. }
                            | HostError::OutcomeUnread { .. }),
                        ) => return Err(failed(error)),
                    }
                }
                Some("view") => {
                    let scope = step.get("scope").and_then(Json::as_str);
                    let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                    let kind = match step.get("withHeld").and_then(Json::as_bool) {
                        Some(true) => Some(ViewKind::Drawn),
                        Some(false) => Some(ViewKind::Stored),
                        None => None,
                    };
                    let (Some(scope), Some(kind)) = (scope, kind) else {
                        let neither = "a view names no scope, or not whether the held are drawn";
                        return Err(file.malformed(vector, neither));
                    };
                    let view = parsed(host.query(&StepCall::view(&scope, kind)).map_err(failed)?)?;
                    let records = view.get("records").and_then(Json::as_array).unwrap_or_default();

                    // The corpus's view holds beside its records the count under each cap of the scope's kind, whichever view was asked: a capped type's room, which a query of its own answers.
                    let registry = load_probe_registry()?;
                    let scope_kind = registry.scope_kind(&scope);
                    let mut counts = ObjectBuilder::new();
                    for capped in registry.types() {
                        if capped.cap().is_none() || Some(capped.scope()) != scope_kind {
                            continue;
                        }

                        let room = StepCall::room(&scope, capped.name());
                        let room = parsed(host.query(&room).map_err(failed)?)?;
                        let used = room.get("used").cloned().unwrap_or(Json::Null);
                        counts = counts.json(capped.name(), used);
                    }

                    ObjectBuilder::new()
                        .json("records", Json::Array(records.into()))
                        .json("capCount", counts.object())
                        .object()
                }
                Some(_) | None => {
                    return Err(file.malformed(vector, "holds a step the runner does not run yet"));
                }
            };
            returns.push(returned);

            // The step's changes name what it moved in what the active replica shows: a record, a device row and a notice where they are, an entry that stands among the entries, and one that ended among the ended.
            let shown_after = shown(host.as_ref())?;
            let told = host.changes()[changes.len()..].iter().cloned().map(parsed);
            let told = told.collect::<Result<Vec<Json>, CorpusError>>()?;
            let events = host.events()[events_told..].iter().cloned().map(parsed);
            let events = events.collect::<Result<Vec<Json>, CorpusError>>()?;
            let moved = shown_before.unnamed(&shown_after, &told, &events);
            if !moved.is_empty() {
                return Err(CorpusError::ChangeUnnamed {
                    path: file.path().clone(),
                    vector: vector.name().clone(),
                    step: place,
                    moved,
                });
            }

            shown_before = shown_after;
            changes.extend(told);
            events_told += events.len();
        }

        // The entries the steps ended are those their changes named ended, in order. The events are named only where a step emitted one, as the corpus names them.
        let ended = changes
            .iter()
            .flat_map(|change| change.get("ended").and_then(Json::as_array).unwrap_or_default());
        let ended: Vec<Json> = ended.cloned().collect();
        let device = parsed(host.query(&StepCall::device()).map_err(failed)?)?;
        let events = host.events().iter().cloned().map(parsed);
        let events = events.collect::<Result<Vec<Json>, CorpusError>>()?;
        let answer = ObjectBuilder::new()
            .json("returns", Json::Array(returns.into()))
            .json("device", device)
            .json("ended", Json::Array(ended.into()));
        let answer = match events.as_slice() {
            [] => answer,
            [_, ..] => answer.json("events", Json::Array(events.into())),
        };

        // What they reported is named the same way.
        let telemetry = host.telemetry().iter().cloned().map(parsed);
        let telemetry = telemetry.collect::<Result<Vec<Json>, CorpusError>>()?;
        let answer = match telemetry.as_slice() {
            [] => answer,
            [_, ..] => answer.json("telemetry", Json::Array(telemetry.into())),
        };

        Ok(Stepped {
            vector: vector.name().clone(),
            answer: answer.object(),
            thrown,
        })
    }
}
