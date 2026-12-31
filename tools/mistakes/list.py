# What waited in the line of trials as thirteen lists, each mistake behind the name of its list.
from dataclasses import replace
from runpy import run_path

from mistakes import Cargo, Mistake


# All that the check of a pull request runs of it.
DEVICE = Cargo("--workspace --all-features", "packages/device", minutes=7)
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=5)
PRODUCT = Cargo("-p product_roadmap", "packages/products")
SYNC = Cargo("-p sync_conformance", "packages/sync")


def crate(name: str) -> Cargo:
    return Cargo(f"-p device_{name}", "packages/device")


MISTAKES = []

MISTAKES += [
    Mistake(f"leftover: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ('the steps that open one of several are counted for the first alone', (('packages/device/crates/roadmap/src/reading.rs', 'Openers::new(&account, &own, &self.trees)', 'Openers::new(&account, &own, &self.trees[..1])'),)),
        ('a deleted roadmap can be moved', (('packages/device/crates/roadmap/src/acts/file_roadmap.rs', 'tree.id() == self.tree && tree.present()', 'tree.id() == self.tree'), ('packages/device/crates/roadmap/src/acts/file_roadmap.rs', 'records::{Life, Tree}', 'records::Tree'),)),
    ]
]

MISTAKES += [
    Mistake(f"leftover: {name}", changes, crate("android"), (DEVICE,))
    for name, changes in [
        ('the binding does not settle them', (('packages/device/crates/android/src/roadmap_folders.rs', 'Some(self.0.settle_folders(roadmaps.held()))', 'Some(self.0.settle_folders(roadmaps.held())).filter(|_| false)'),)),
    ]
]

MISTAKES += [
    Mistake(f"leftover: {name}", changes, SYNCING.only("roadmap_folders::", "set_aside::"), (DEVICE,))
    for name, changes in [
        ('one that was moved away meanwhile goes too', (('packages/device/crates/roadmap/src/acts/delete_folder.rs', 'roots.filter(is_in_it).map', 'roots.map'),)),
        ('one asking is thought enough, and the younger twin is emptied and stays', (('packages/device/crates/app/src/roadmap.rs', 'End::Done(true) => {\n                let ended = settle();', 'End::Done(true) if false => {\n                let ended = settle();'), ('packages/device/crates/app/src/roadmap.rs', 'End::Done(false) | End::Refused(_) | End::NotWritten | End::NotKnown => filed,', 'End::Done(_) | End::Refused(_) | End::NotWritten | End::NotKnown => filed,'),)),
        ('late words of what went elsewhere are not kept', (('packages/device/crates/roadmap/src/reading.rs', 'view.record(&name).is_some_and(|record| !record.is_alive())', 'view.record(&name).is_none_or(|record| !record.is_alive())'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, SYNCING.only("following::", "waiting::", "arriving::", "signing_in::", "signing_out::"), (DEVICE,))
    for name, changes in [
        ('what a killed process left open is never dropped', (('packages/device/crates/kit/src/syncing/store_sync.rs', '        let reconciled = engine.decide(AskedRequest::Reconcile)?;\n        let dropped = Stepped::default().with_turn(reconciled.decided());\n', '        let dropped = Stepped::default();\n'),)),
        ('whoever is signed out hears of nothing', (('packages/device/crates/kit/src/syncing/store_sync.rs', 'due.asks_for().or(reads_for)', 'due.asks_for().or(reads_for.filter(|_| false))'),)),
        ('a phone where nobody is signed in asks without a reason', (('packages/device/crates/kit/src/syncing/store_sync.rs', 'due.reads_for().filter(|_| !self.followed.is_empty())', 'due.reads_for()'),)),
        ('an engine of a new opening is told of nothing that is followed', (('packages/device/crates/kit/src/syncing/store_sync.rs', '        for scope in &self.followed {\n', '        for scope in self.followed.iter().take(0) {\n'),)),
        ('whoever signs in follows nothing any more', (('packages/device/crates/kit/src/syncing/store_sync.rs', '    pub fn change_account(&mut self) {\n', '    pub fn change_account(&mut self) {\n        self.followed.clear();\n'),)),
        ('what is let go of stays in the store', (('packages/device/crates/kit/src/syncing/store_sync.rs', '        engine.decide(AskedRequest::Unsubscribe(scope.clone()))?;\n', ''),)),
        ('a build that the server refused still asks signed out', (('packages/sync/crates/replica/src/queries/due.rs', 'is_served && !meta.is_paused() && meta.binding().account().is_none()', '!meta.is_paused() && meta.binding().account().is_none()'),)),
        ('whoever is signed out is not told that the build is refused', (('packages/sync/crates/replica/src/queries/due.rs', 'asking.is_none() && reading.is_none()', 'asking.is_none() && reading.is_none()).filter(|meta| meta.binding().account().is_some()'),)),
        ('whoever is signed out needs a newer app though they look at nothing', (('packages/device/crates/kit/src/syncing/store_sync.rs', 'Silence::ReaderRefused => !self.followed.is_empty(),', 'Silence::ReaderRefused => true,'),)),
        ('what is owed to nobody counts as held back', (('packages/device/crates/kit/src/store.rs', 'Some(Silence::ReaderRefused) => false,', 'Some(Silence::ReaderRefused) => true,'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, SYNC, (DEVICE,))
    for name, changes in [
        ("a pause of nobody's asks for a newer app", (('packages/sync/crates/replica/src/queries/due.rs', '(None, true) => None,', '(None, true) => Some(Silence::ReaderRefused),'),)),
        ("a pause of nobody's asks to sign in", (('packages/sync/crates/replica/src/queries/due.rs', '(None, true) => None,', '(None, true) => Some(Silence::CredentialFails),'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, SYNCING.only("following::"), (DEVICE,))
    for name, changes in [
        ('one that nobody shows is on its way for ever', (('packages/device/crates/roadmap/src/reading.rs', 'None => Asked::Missing,', 'None => Asked::OnItsWay(self.awaits),'),)),
        ('one that is not here yet is said to be missing', (('packages/device/crates/roadmap/src/reading.rs', 'return Ok(Asked::OnItsWay(self.awaits));', 'return Ok(Asked::Missing);'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ('a name that is refused is sent again', (('packages/device/crates/roadmap/src/fork_call.rs', 'Some(400..=499) => ForkEnd::Refused,', 'Some(400..=499) => ForkEnd::Unknown,'),)),
        ('one that has to wait is taken for refused', (('packages/device/crates/roadmap/src/fork_call.rs', 'Some(408 | 429) => ForkEnd::Unknown,', 'Some(408) => ForkEnd::Unknown,'),)),
        ('the call goes by no name of its own', (('packages/device/crates/roadmap/src/fork_call.rs', '.str("id", &copy).str("requestId", &copy)', '.str("requestId", &copy)'),)),
    ]
]

MISTAKES += [
    Mistake(f"follow: {name}", changes, PRODUCT, (DEVICE,))
    for name, changes in [
        ('an address without encryption opens too', (('packages/products/crates/roadmap/src/addresses.rs', 'text.strip_prefix(origin.text())?', 'text.strip_prefix(origin.text()).or_else(|| text.strip_prefix("http://app.example"))?'),)),
        ('a site whose name begins like ours counts as ours', (('packages/products/crates/roadmap/src/addresses.rs', "if !path.is_empty() && !path.starts_with('/') {", 'if false {'),)),
        ('a step that no roadmap could hold closes its roadmap', (('packages/products/crates/roadmap/src/addresses.rs', '            step: RoadmapAddress::parsed_step(query),\n', '            step: Some(RoadmapAddress::parsed_step(query)?),\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"cover: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ('more done than there is counts too', (('packages/device/crates/roadmap/src/owners_progress.rs', '(done <= total).then(||', '(done <= total || true).then(||'),)),
        ('a word this phone does not know is not told of', (('packages/device/crates/roadmap/src/owners_progress.rs', 'is_whole: marks.len() == said.len() && subtrees.len() == counted.len(),', 'is_whole: true,'),)),
        ('a step planted as done is open to its readers', (('packages/device/crates/roadmap/src/owners_progress.rs', 'step.status() == Some(MarkStatus::Complete)', 'step.status().is_none()'),)),
        ('its readers see it as private', (('packages/device/crates/roadmap/src/open.rs', 'roadmap.with_meta(meta.with_visibility(reach))', 'roadmap.with_meta(meta)'),)),
    ]
]

MISTAKES += [
    Mistake(f"link: {name}", changes, crate("gym"), (DEVICE,))
    for name, changes in [
        ('a link is ended by the call that makes it', (('packages/device/crates/gym/src/workout_link.rs', 'ServiceCall::new(CallMethod::Delete,', 'ServiceCall::new(CallMethod::Post,'),)),
        ('an address of no letters is a link', (('packages/device/crates/gym/src/workout_link.rs', 'text.filter(|text| !text.is_empty()).map(Secret::new)', 'text.map(Secret::new)'),)),
        ('any address that is not there means a workout that is not', (('packages/device/crates/gym/src/workout_link.rs', 'answer.is_refused(404, "unknown-record")', 'answer.status() == Some(404)'),)),
        ('a session that ended is a failure like others', (('packages/device/crates/gym/src/workout_link.rs', '        if answer.status() == Some(401) {\n            return LinkTrouble::SignedOut;\n        }\n', ''),)),
        ('any good answer ends a link', (('packages/device/crates/gym/src/workout_link.rs', 'Some(204) => Ok(()),', 'Some(200..=299) => Ok(()),'),)),
    ]
]

MISTAKES += [
    Mistake(f"link: {name}", changes, SYNCING.only("sharing::"), (DEVICE,))
    for name, changes in [
        ('its end is read by another name than the service gives it', (('packages/device/crates/gym/src/workout_link.rs', 'answered.get("expiresAt")', 'answered.get("endsAt")'),)),
    ]
]

MISTAKES += [
    Mistake(f"block: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ('a door that is not there yet has blocked somebody', (('packages/device/crates/roadmap/src/blocked_people.rs', 'Some(204) => BlockEnd::Done,', 'Some(204 | 404) => BlockEnd::Done,'),)),
        ('any refusal of a kind means that there is no room', (('packages/device/crates/roadmap/src/blocked_people.rs', 'answer.is_refused(409, "block-limit")', 'answer.status() == Some(409)'),)),
        ('a block is asked after by the call that ends it', (('packages/device/crates/roadmap/src/blocked_people.rs', 'ServiceCall::new(CallMethod::Get, &self.path())', 'ServiceCall::new(CallMethod::Delete, &self.path())'),)),
        ('a block stands wherever the service says nothing', (('packages/device/crates/roadmap/src/blocked_people.rs', 'answer.done(200)?.get("blocked")?.as_bool()', 'Some(answer.done(200)?.get("blocked").and_then(Json::as_bool).unwrap_or(true))'),)),
        ('one whose roadmap is not public is read as no person', (('packages/device/crates/roadmap/src/blocked_people.rs', 'title: said.get("title").and_then(Json::as_str).map(str::to_owned),', 'title: Some(said.get("title")?.as_str()?.to_owned()),'),)),
        ('one row that is not understood is left out', (('packages/device/crates/roadmap/src/blocked_people.rs', 'said.iter().map(BlockedPerson::parse).collect::<Option<Vec<_>>>()?', 'said.iter().filter_map(BlockedPerson::parse).collect()'),)),
        ('a report counts letters and not what a field counts', (('packages/device/crates/roadmap/src/roadmap_report.rs', 'words.encode_utf16().count()', 'words.chars().count()'),)),
        ('a report is of an answer', (('packages/device/crates/roadmap/src/roadmap_report.rs', '.str("context", "roadmap-report")', '.str("context", "coach-answer")'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, crate("gym"), (DEVICE,))
    for name, changes in [
        ('a call for a link asks for its end', (('packages/device/crates/gym/src/coach/link_call.rs', 'LinkCall::workout(input).map(LinkCall::Make)', 'LinkCall::workout(input).map(LinkCall::End)'),)),
        ('the model is not given the token', (('packages/device/crates/gym/src/coach/link_call.rs', '                    .str("token", link.token())\n', ''),)),
        ('an id that no workout can have is a fault of the input', (('packages/device/crates/gym/src/coach/link_call.rs', 'map_err(|_| CoachRefusal::Refused)', 'map_err(|_| CoachRefusal::InvalidInput)'),)),
        ('a link is asked for though the message has no room to tell of it', (('packages/device/crates/gym/src/coach/records/run_call.rs', 'return Ok(Decision::unchanged(Err(RecordRefusal::CallsFull)));', 'return Ok(Decision::unchanged(Ok(ran)));'),)),
        ('a call stands as answered before the service said a word', (('packages/device/crates/gym/src/coach/records/run_call.rs', '        if matches!(ran, RanCall::AsksService(_)) {\n            return Ok(Decision::unchanged(Ok(ran)));\n        }\n', ''),)),
        ('an answer that holds no token is a link', (('packages/device/crates/gym/src/workout_link.rs', 'token: text("token")?,', 'token: text("token").unwrap_or(Secret::new("")),'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, SYNCING.only("coach_shares::"), (DEVICE,))
    for name, changes in [
        ('a link that was refused is told as made', (('packages/device/crates/gym/src/coach/gym_turn.rs', 'Some(heard.map_err(|_| CoachRefusal::Refused))', 'Some(Ok(heard.unwrap_or(Json::Bool(true))))'),)),
        ('what the service said to a turn that is over is written down', (('packages/device/crates/app/src/coach_turn.rs', '.filter(|_| is_awaited)', ''),)),
        ('the turn never hears that its link was made', (('packages/device/crates/app/src/coach_turn.rs', '            standing.engine.hear(Heard::Ability(ran), now);\n', '            drop(ran);\n'),)),
        ('nobody is told that a service waits to be asked', (('packages/device/crates/app/src/coach_turn.rs', 'map_or(TurnNext::Waits, TurnNext::Asks)', 'map_or(TurnNext::Waits, |_| TurnNext::Waits)'),)),
        ('the answer of the service is lost while words wait to be shown', (('packages/device/crates/app/src/coach_turn.rs', 'standing.engine.waits_for_ability()', 'standing.engine.next(now) == Next::Elsewhere'),)),
    ]
]

MISTAKES += [
    Mistake(f"coach-share: {name}", changes, crate("coach"), (DEVICE,))
    for name, changes in [
        ('a turn whose record is gone waits for ever', (('packages/device/crates/coach/src/turn.rs', 'Err(failure) => self.product_failed(failure, now),\n            },\n            Heard::Clock', 'Err(_) => {}\n            },\n            Heard::Clock'),)),
    ]
]

MISTAKES += [
    Mistake(f"sharing: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ('one that is private has a link', (('packages/device/crates/roadmap/src/open.rs', 'self.sharing().filter(|sharing| sharing.is_public())?;', 'self.sharing()?;'),)),
    ]
]

MISTAKES += [
    Mistake(f"sharing: {name}", changes, crate("android"), (DEVICE,))
    for name, changes in [
        ('a step’s link leads to its roadmap', (('packages/device/crates/android/src/roadmap_sharing.rs', 'self.held().shown().link(Some(&step), &AppOrigin', 'self.held().shown().link(Some(&step).filter(|_| false), &AppOrigin'),)),
        ('one that a step owns has a switch', (('packages/device/crates/android/src/roadmap_sharing.rs', '.filter(|sharing| sharing.is_at_top())?;', '?;'),)),
        ('the switch says the other thing', (('packages/device/crates/android/src/roadmap_sharing.rs', 'true => Visibility::Public,\n                false => Visibility::Private,', 'true => Visibility::Private,\n                false => Visibility::Public,'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ('every link that goes is left out at a circle', (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', 'links.filter(|(step, followed)| leads_back(followed, step)).collect()', 'links.collect()'),)),
        ('a circle has no picture at all', (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', 'ReviewGraph::without(steps, &ReviewGraph::circling(steps))', 'ReviewGraph::without(steps, &HashSet::new())'),)),
        ('a link that is left out has a mark', (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', '                    follows.push(SeatedId::new(followed.as_str()));\n                    links.push(*mark);\n                }\n', '                    follows.push(SeatedId::new(followed.as_str()));\n                }\n                links.push(*mark);\n'),)),
        ('the steps that stand are moved', (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', 'filter(|step| !step.is_there())', 'filter(|step| step.is_there())'),)),
        ('a circle is looked for one link far', (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', 'ahead.extend(follows.get(step).into_iter().flatten().copied());', 'ahead.extend(follows.get(step).into_iter().flatten().take(0).copied());'),)),
        ('a record marks only the links it names', (('packages/device/crates/roadmap/src/coach/proposals/review.rs', 'requires || made.contains(id) || made.contains(followed)', 'requires'),)),
        ('a record marks no step that it changed', (('packages/device/crates/roadmap/src/coach/proposals/review.rs', '(false, Some(_)) => ReviewMark::Changed', '(false, Some(_)) => ReviewMark::Kept'),)),
        ('a deleted step stands in the picture', (('packages/device/crates/roadmap/src/coach/proposals/review.rs', 'now.roadmap().steps().iter().filter(|step| step.present())', 'now.roadmap().steps().iter().filter(|step| step.present() || !step.present())'),)),
        ('one that can no more be applied has no Graph', (('packages/device/crates/roadmap/src/coach/proposals/readings.rs', '(None, Ok(opened)) => ReviewStep::standing(opened, made),', '(None, Ok(opened)) => ReviewStep::standing(opened, made).into_iter().take(0).collect(),'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, crate("graph"), (DEVICE,))
    for name, changes in [
        ('a new step stands on another', (('packages/device/crates/graph/src/layout/proposed_seats.rs', 'seat.to(*other).length() >= CLEARANCE', 'seat.to(*other).length() >= 0.0'),)),
        ('the nearest seat is not the one', (('packages/device/crates/graph/src/layout/proposed_seats.rs', 'find(|seat| is_free(*seat))', 'filter(|seat| is_free(*seat)).last()'),)),
        ('a new step is drawn to other new ones', (('packages/device/crates/graph/src/layout/proposed_seats.rs', 'linked.filter(|place| !proposed.contains(place)).collect()', 'linked.collect()'),)),
        ('a new step without links is moved', (('packages/device/crates/graph/src/layout/proposed_seats.rs', 'if linked.is_empty() {\n                continue;\n            }', 'if false {\n                continue;\n            }'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, crate("android"), (DEVICE,))
    for name, changes in [
        ('a Graph is promised of a roadmap that is gone', (('packages/device/crates/android/src/roadmap_proposals.rs', 'has_graph: !open.steps().is_empty(),', 'has_graph: true,'),)),
    ]
]

MISTAKES += [
    Mistake(f"roadmap-coach: {name}", changes, crate("app"), (DEVICE,))
    for name, changes in [
        ('a Graph that cannot be seated is not told', (('packages/device/crates/app/src/roadmap.rs', 'Ok(Err(Unseated::Circle)) => Err(failed("graph.circle")),', 'Ok(Err(Unseated::Circle)) => Err(Turn::default()),'),)),
    ]
]

MISTAKES += [
    Mistake(f"survivors-again: {name}", changes, crate("account"), (DEVICE,))
    for name, changes in [
        ('a copy knows the question of the notification as asked', (('packages/device/crates/account/src/phone_file.rs', '                PhoneFile::NOTICE_ASKED_IN,\n                PhoneFile::NOTICE_ANSWERED,', '                PhoneFile::NOTICE_ANSWERED,'),)),
        ('the name stays as its person leaves', (('packages/device/crates/account/src/phone_file.rs', '            PhoneFile::PERSON,\n', ''),)),
        ('the name of somebody else is shown', (('packages/device/crates/account/src/phone_stores.rs', '.filter(|person| *person.account() == account)', '.filter(|_| true)'),)),
        ('the unsent work stays as a deleted account leaves', (('packages/device/crates/account/src/phone_stores.rs', 'self.sign_out(name, &SignOutChoice::Discard(None)).map(|_| ())', 'self.sign_out(name, &SignOutChoice::Keep).map(|_| ())'),)),
        ('the unsent work that was left before stays', (('packages/device/crates/account/src/account_desk.rs', '                stores.discard_unsent(&store, &replica)?;\n', '                let _ = (&store, &replica);\n'),)),
        ('the unsent work stays both ways', (('packages/device/crates/account/src/phone_stores.rs', 'self.sign_out(name, &SignOutChoice::Discard(None)).map(|_| ())', 'self.sign_out(name, &SignOutChoice::Keep).map(|_| ())'), ('packages/device/crates/account/src/account_desk.rs', '                stores.discard_unsent(&store, &replica)?;\n', '                let _ = (&store, &replica);\n'),)),
    ]
]

MISTAKES += [
    Mistake(f"survivors-again: {name}", changes, crate("android"), (DEVICE,))
    for name, changes in [
        ('the event calls every phone the same', (('packages/device/crates/android/src/events.rs', 'if is_new_phone { "new" }', 'if is_new_phone { "same" }'),)),
    ]
]

MISTAKES += [
    Mistake(f"survivors-again: {name}", changes, crate("roadmap"), (DEVICE,))
    for name, changes in [
        ("a signed-in copy ends the old phone's answer, in the roadmaps", (('packages/device/crates/roadmap/src/coach/records/recover_turns.rs', '!is_signed_in && turn.runs_elsewhere()', 'turn.runs_elsewhere()'),)),
        ('a phone without a live connection ends an answer, in the roadmaps', (('packages/device/crates/roadmap/src/coach/records/interrupt_stale_turn.rs', 'Freshness::Unknown => return Ok(Vec::new()),', 'Freshness::Unknown => EpochMillis::new(self.moment.wall()),'),)),
        ('an answer that is over is looked at, in the roadmaps', (('packages/device/crates/roadmap/src/coach/records/coach_record.rs', '(is_answer && is_running)', 'is_answer'),)),
        ('a question is taken for an answer, in the roadmaps', (('packages/device/crates/roadmap/src/coach/records/coach_record.rs', '(is_answer && is_running)', 'is_running'),)),
    ]
]

MISTAKES += [
    Mistake(f"survivors-again: {name}", changes, crate("gym"), (DEVICE,))
    for name, changes in [
        ('a phone without a live connection ends an answer, in the gym', (('packages/device/crates/gym/src/coach/records/interrupt_stale_turn.rs', 'Freshness::Unknown => return Ok(Vec::new()),', 'Freshness::Unknown => EpochMillis::new(self.moment.wall()),'),)),
        ('a question is taken for an answer, in the gym', (('packages/device/crates/gym/src/records.rs', '.filter(|_| is_answer && is_running)', '.filter(|_| is_running)'),)),
        ('an answer that is over is looked at, in the gym', (('packages/device/crates/gym/src/records.rs', '.filter(|_| is_answer && is_running)', '.filter(|_| is_answer)'),)),
    ]
]

MISTAKES += [
    Mistake(f"pause: {name}", changes, crate("coach"), (DEVICE,))
    for name, changes in [
        ('a show is not remembered', (('packages/device/crates/coach/src/turn.rs', '                        self.has_new_text = false;\n                        self.shown_at = now;\n', '                        self.has_new_text = false;\n'),)),
        ('the beginning of a round is not remembered', (('packages/device/crates/coach/src/turn.rs', '        self.has_new_text = false;\n        self.shown_at = now;\n        self.is_round_counted', '        self.has_new_text = false;\n        self.is_round_counted'),)),
        ('what an earlier process wrote is not remembered', (('packages/device/crates/coach/src/turn.rs', '        self.recovered_before = Some(before);\n        self.shown_at = now;\n', '        self.recovered_before = Some(before);\n'),)),
        ('words wait beside the end', (('packages/device/crates/coach/src/turn.rs', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_) | Phase::Ending(_));'),)),
        ('words wait after the end', (('packages/device/crates/coach/src/turn.rs', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_) | Phase::Over(_));'),)),
        ('no words wait while Coach works', (('packages/device/crates/coach/src/turn.rs', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));', 'let is_growing = matches!(self.phase, Phase::Asking(_));'),)),
        ('a time is named where nothing waits', (('packages/device/crates/coach/src/turn.rs', '(is_growing && self.has_new_text).then_some', 'is_growing.then_some'),)),
        ('the time is a moment late', (('packages/device/crates/coach/src/turn.rs', 'is_some_and(|at| at <= now)', 'is_some_and(|at| at < now)'),)),
        ('the time is not kept', (('packages/device/crates/coach/src/turn.rs', 'self.shows_at().is_some_and(|at| at <= now)', 'self.shows_at().is_some()'),)),
        ('a step shows words before their time', (('packages/device/crates/coach/src/turn.rs', 'if has_text_to_show => {', 'if self.has_new_text => {'),)),
        ('words are shown for ever', (('packages/device/crates/coach/src/turn.rs', '                        self.has_new_text = false;\n                        self.shown_at = now;\n', '                        self.shown_at = now;\n'),)),
        ('words that a round wrote still wait', (('packages/device/crates/coach/src/turn.rs', '        self.has_new_text = false;\n        self.shown_at = now;\n        self.is_round_counted', '        self.shown_at = now;\n        self.is_round_counted'),)),
    ]
]

MISTAKES += [
    Mistake(f"pause: {name}", changes, crate("app"), (DEVICE,))
    for name, changes in [
        ('ten seconds go by', (('packages/device/crates/app/src/coach_turn.rs', 'const SHOWN_EVERY_MS: u64 = 1000;', 'const SHOWN_EVERY_MS: u64 = 10_000;'),)),
        ('a tenth of a second goes by', (('packages/device/crates/app/src/coach_turn.rs', 'const SHOWN_EVERY_MS: u64 = 1000;', 'const SHOWN_EVERY_MS: u64 = 100;'),)),
        ('nobody is told of the time', (('packages/device/crates/app/src/coach_turn.rs', 'shows_at.map(|at| at.saturating_sub(now))', 'shows_at.filter(|_| false).map(|at| at.saturating_sub(now))'),)),
        ('nothing is shown at that time', (('packages/device/crates/app/src/coach_turn.rs', '|standing, now| {\n            standing.show_text(now)\n        })', '|_, _| {})'),)),
        ('bytes that come in time show nothing', (('packages/device/crates/app/src/coach_turn.rs', '            CoachTurn::hear(standing, heard, now);\n            standing.show_text(now);\n', '            CoachTurn::hear(standing, heard, now);\n'),)),
    ]
]

# Those of #1322 have a list of their own.
MISTAKES += [
    replace(mistake, name=f"restore-key: {mistake.name}")
    for mistake in run_path("tools/mistakes/restore_key.py")["MISTAKES"]
]
