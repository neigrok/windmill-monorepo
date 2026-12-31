use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::slice;
use std::sync::Arc;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::HostError;
use sync_conformance::ledger::LEDGER;
use sync_conformance::probe::PROBE_REGISTRY;
use sync_conformance::replica::byte_store::ByteRecord;
use sync_conformance::replica::client_steps::{
    StepCall, StepHost, StepHosts, VectorTerms, starting_actor,
};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::probe_hooks::ProbeHooks;
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::store::key::{Key, KeyPart, SearchKey, Table};
use sync_replica::views::view::ViewKind;

use crate::corpus_devices::CorpusDevices;

// A build before this one found an entry by one word for each record it touches, whether it draws the record or refers to it. Its store is keyed again by nobody: this build finds a few entries too many in it, and answers and writes as over a store of its own.

// The keys of a record as that build made them, with the number of those that this one makes otherwise.
fn earlier_keys(table: Table, record: &ByteRecord) -> (Vec<Vec<u8>>, usize) {
    let mut renamed = 0;
    let search_keys = record.search_keys().iter().map(|search_key| {
        let search_key = SearchKey::read(table, search_key).unwrap();
        let mut parts = search_key.parts();
        if parts[0] == KeyPart::text("referred") {
            parts[0] = KeyPart::text("touched");
            renamed += 1;
        }
        Key::new(table, &parts).bytes().to_vec()
    });
    let mut search_keys: Vec<Vec<u8>> = search_keys.collect();
    search_keys.sort();
    (search_keys, renamed)
}

// Puts the entries of a host's store, every so manieth of them, under the keys of that build.
fn put_earlier(host: &mut DoorHost<'_>, every: usize) -> usize {
    let queue = Table::OutboxEntry;
    let held = host.store().records().into_iter();
    let entries = held.filter(|(table, _)| *table == queue.name());
    let entries: Vec<ByteRecord> = entries.map(|(_, record)| record.clone()).collect();

    let mut renamed = 0;
    for entry in entries.iter().step_by(every) {
        let (search_keys, made_otherwise) = earlier_keys(queue, entry);
        renamed += made_otherwise;
        let entry = ByteRecord::new(entry.key().to_vec(), entry.body().to_vec(), search_keys);
        host.hold(queue, entry);
    }
    renamed
}

// A host whose store that build wrote too: after each request every so manieth entry stands under its keys, and one that this build writes again stands under those of today.
struct EarlierHost<'d> {
    host: DoorHost<'d>,
    every: usize,
}

impl StepHost for EarlierHost<'_> {
    fn request(&mut self, call: &StepCall) -> Result<Canonical, HostError> {
        let answer = self.host.request(call);
        put_earlier(&mut self.host, self.every);
        answer
    }

    fn query(&self, call: &StepCall) -> Result<Canonical, HostError> {
        self.host.query(call)
    }

    fn events(&self) -> &[Canonical] {
        self.host.events()
    }

    fn telemetry(&self) -> &[Canonical] {
        self.host.telemetry()
    }

    fn changes(&self) -> &[Canonical] {
        self.host.changes()
    }
}

struct EarlierHosts {
    door: Door,
    products: Arc<dyn ProductHooks>,
    every: usize,
}

impl StepHosts for EarlierHosts {
    fn open(&self) -> Box<dyn StepHost + '_> {
        let host = DoorHost::new(&self.door).with_products(Arc::clone(&self.products));
        Box::new(EarlierHost {
            host,
            every: self.every,
        })
    }

    fn under(&self, terms: VectorTerms) -> Box<dyn StepHosts> {
        let hooks = Canonical::new(&terms.products().hooks().to_json());
        let door = self.door.with_limits(terms.limits());
        Box::new(Self {
            door: door.with_hooks(hooks.as_str().as_bytes()).unwrap(),
            products: Arc::clone(terms.products()),
            every: self.every,
        })
    }
}

#[test]
fn over_a_store_an_earlier_build_wrote_or_half_wrote_every_claimed_vector_is_answered_as_over_todays()
 {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let claimed = LEDGER.claimed_steps(&corpus).unwrap();

    for every in [1, 2] {
        let hosts = EarlierHosts {
            door: Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap(),
            products: Arc::new(ProbeHooks),
            every,
        };
        assert_eq!(LEDGER.step(&corpus, &hosts).unwrap().answered(), claimed);
    }
}

// What is asked of a scope by the records it holds, each question the queue is searched for.
fn questions(registry: &Registry, scope: &ScopeRef, shown: &[Json]) -> Vec<StepCall> {
    let kinds = [ViewKind::Drawn, ViewKind::Stored];
    let mut questions = kinds.map(|kind| StepCall::view(scope, kind)).to_vec();
    questions.push(StepCall::records_of(scope, None));
    questions.push(StepCall::records(scope, shown));
    questions.push(StepCall::unsent_writes(scope, shown));
    questions.push(StepCall::queued_commands(scope));
    questions.push(StepCall::pending_records(scope));

    let of_scope = registry.types().iter();
    let of_scope =
        of_scope.filter(|type_decl| Some(type_decl.scope()) == registry.scope_kind(scope));
    for type_decl in of_scope {
        let type_name = type_decl.name();
        questions.extend(kinds.map(|kind| StepCall::typed_records(scope, kind, type_name)));
        questions.extend(type_decl.cap().map(|_| StepCall::room(scope, type_name)));

        let naming = type_decl.fields().iter().filter(|field| field.names_records());
        for via in naming {
            for name in shown {
                let id = &name.as_array().unwrap()[1];
                questions.extend(
                    kinds.map(|kind| StepCall::referring(scope, kind, type_name, via.name(), id)),
                );
            }
        }
    }
    questions
}

// The names a scope shows, held entries drawn.
fn shown(host: &DoorHost<'_>, scope: &ScopeRef) -> Option<Vec<Json>> {
    let view = host.query(&StepCall::view(scope, ViewKind::Drawn)).ok()?;
    let view = Json::parse(view.as_str().as_bytes()).unwrap();
    Some(view.get("visible").and_then(Json::as_array).unwrap().to_vec())
}

#[test]
fn over_every_corpus_device_a_store_an_earlier_build_wrote_answers_and_takes_writes_as_todays_does()
{
    let moment = ClockReading::new(5000, 1000, "first boot");
    let mut devices = 0;
    let mut renamed = 0;
    let mut asked = 0;
    let mut written = 0;
    let mut refused = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let seeded = StepCall::seed_device(device.device());
            let mut todays = DoorHost::new(corpus.door());
            todays.request(&seeded).unwrap();
            let mut earlier = DoorHost::new(corpus.door());
            earlier.request(&seeded).unwrap();

            // A device whose entries refer to nothing beside what they draw makes the same store in both builds.
            let made_otherwise = put_earlier(&mut earlier, 1);
            if made_otherwise == 0 {
                continue;
            }
            devices += 1;
            renamed += made_otherwise;

            // Both answer alike of the scopes given, and their stores differ by the word alone.
            let mut hold_alike = |todays: &DoorHost<'_>,
                                  earlier: &DoorHost<'_>,
                                  scopes: &[ScopeRef]| {
                let subscriptions = StepCall::subscriptions();
                assert_eq!(earlier.query(&subscriptions), todays.query(&subscriptions));

                for scope in scopes {
                    let shown = shown(todays, scope).unwrap_or_default();
                    for question in questions(corpus.registry(), scope, &shown) {
                        let place = format!("{} · {scope} · {question:?}", device.place());
                        assert_eq!(earlier.query(&question), todays.query(&question), "{place}");
                        asked += 1;
                    }
                }

                let words_aside = |host: &DoorHost<'_>| -> Vec<(String, ByteRecord)> {
                    let records = host.store().records().into_iter();
                    let records = records.map(|(name, record)| {
                        let (keys, _) = earlier_keys(Table::named(name).unwrap(), record);
                        let key = record.key().to_vec();
                        let record = ByteRecord::new(key, record.body().to_vec(), keys);
                        (name.to_string(), record)
                    });
                    records.collect()
                };
                assert!(
                    words_aside(earlier) == words_aside(todays),
                    "{}",
                    device.place()
                );
            };
            let scopes = device.named_scopes();
            hold_alike(&todays, &earlier, &scopes);

            // The first record a scope shows of each type is deleted, which reaches the entries that depend on it, and what this build then writes stands beside what the earlier one left.
            let Ok(binding) = todays.query(&StepCall::binding()) else {
                continue;
            };
            let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
            if binding == Json::Null {
                continue;
            }
            for scope in scopes {
                let mut types: BTreeSet<String> = BTreeSet::new();
                for name in shown(&todays, &scope).unwrap_or_default() {
                    let [type_name, id] = name.as_array().unwrap() else {
                        unreachable!("a name is a type and an id");
                    };
                    if !types.insert(type_name.as_str().unwrap().to_string()) {
                        continue;
                    }

                    let step = format!(
                        r#"{{"op":"commit","scope":"{scope}","opts":{{"gestureId":"g_deletion{}"}},
                            "changes":[{{"op":"delete","t":{},"id":{}}}]}}"#,
                        written + refused,
                        Canonical::new(type_name).as_str(),
                        Canonical::new(id).as_str()
                    );
                    let step = Json::parse(step.as_bytes()).unwrap();
                    let call = StepCall::commit(
                        &step,
                        &binding,
                        starting_actor(),
                        moment.clone(),
                        &[],
                        &[],
                    );
                    let answer = todays.request(&call);
                    assert_eq!(
                        earlier.request(&call),
                        answer,
                        "{} · {step:?}",
                        device.place()
                    );
                    match answer {
                        Ok(_) => written += 1,
                        Err(_) => refused += 1,
                    }
                    hold_alike(&todays, &earlier, slice::from_ref(&scope));
                }
            }
        }
    }

    assert_eq!(
        (devices, renamed, asked, written, refused),
        (101, 241, 15820, 221, 126)
    );
}
