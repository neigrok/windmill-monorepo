from mistakes import Cargo, Gradle, Mistake

REPLICA = Cargo("-p sync_replica --lib", "packages/sync")
FILE = Cargo("-p sync_replica_sqlite --lib", "packages/sync")
CORPUS = Cargo("-p sync_conformance --test replica", "packages/sync", minutes=4)
DEVICE = Cargo("-p device_testing --test syncing", "packages/device", minutes=3)
APP = Gradle(":app:testProbeUnitTest", minutes=4)

SYNC = "packages/sync/crates/replica/src"
SELECTION = f"{SYNC}/store/selection.rs"
KEYS = f"{SYNC}/store/key.rs"
UNSENT = f"{SYNC}/queries/unsent_writes.rs"
ENTRY = f"{SYNC}/model/outbox_entry.rs"
CANDIDATES = f"{SYNC}/views/candidates.rs"
DEPENDENTS = f"{SYNC}/queue/dependents.rs"
ACCEPTED = f"{SYNC}/sender/accepted_versions.rs"
WRITES = f"{SYNC}/sender/write_map.rs"
PICTURE = "packages/device/crates/gym/src/picture.rs"
GYM = "apps/android/gym/src/main/kotlin/works/windmill/gym/GymRoom.kt"
JOURNAL = "apps/android/journal/src/main/kotlin/works/windmill/journal/JournalRoom.kt"
ROADMAP = "apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/RoadmapRoom.kt"

NAMES = CORPUS.only("keys::an_entry_is_found_by_every_record_it_names_and_by_no_record_it_does_not_hold")
EARLIER = CORPUS.only("earlier_keys::over_every_corpus_device_a_store_an_earlier_build_wrote_answers_and_takes_writes_as_todays_does")
CHILDREN = CORPUS.only("readers::a_reader_over_a_keys_candidates_loads_no_other_row_of_its_type")
BOTH_SAY = DEVICE.only("first_picture::the_first_picture_says_nothing_that_the_whole_denies")
LOADS = APP.only("LaunchTest.a room whose store takes long to open shows that it loads, and one that opens at once does not")


def in_the_engine(name, file, now, then, named=CORPUS, **more):
    return Mistake(name, ((file, now, then),), named, (REPLICA, FILE, CORPUS, DEVICE), **more)


def in_a_room(name, file, now, then):
    return Mistake(name, ((file, now, then),), LOADS, (APP,))


MISTAKES = [
    # What an entry is found by.
    in_the_engine("a record that an entry draws is one that it refers to as well", ENTRY, "            if !drawn.contains(&(scope, name)) {\n", "            {\n                let _ = &drawn;\n", NAMES),
    in_the_engine("a record that an entry only refers to finds no entry", ENTRY, "            if !drawn.contains(&(scope, name)) {\n", "            if false && !drawn.contains(&(scope, name)) {\n", NAMES),
    in_the_engine("whoever asks for all that touch a record is given those that draw it", SELECTION, "            SearchKey::drawing(handle, type_name, id),\n            SearchKey::referring(handle, type_name, id),\n", "            SearchKey::drawing(handle, type_name, id),\n            SearchKey::drawing(handle, type_name, id),\n", NAMES),
    in_the_engine("whoever asks for all that touch a record in its scope is given those that draw it", SELECTION, "            SearchKey::referred(handle, type_name, id, scope),\n", "            SearchKey::drawn(handle, type_name, id, scope),\n"),
    in_the_engine("whoever asks for all that touch a type is given those that draw it", SELECTION, "            SearchKey::referring_type(handle, type_name),\n", "            SearchKey::drawing_type(handle, type_name),\n"),
    # Who asks for both.
    in_the_engine("a guard does not follow a stamp that the account moved", ACCEPTED, "names.flat_map(|name| KeySet::touching(handle, name.type_name(), name.id())).collect();", "names.map(|name| KeySet::drawing(handle, name.type_name(), name.id())).collect();"),
    in_the_engine("a renamed record keeps its old name where it is only referred to", WRITES, "ranges.extend(KeySet::touching(handle, name.type_name(), name.id()));", "ranges.insert(KeySet::drawing(handle, name.type_name(), name.id()));"),
    in_the_engine("a type's renamed records keep their old names where they are only referred to", WRITES, "ranges.extend(KeySet::touching_type(handle, type_name));", "ranges.insert(KeySet::drawing_type(handle, type_name));"),
    in_the_engine("what depends on a record created is only what draws it", DEPENDENTS, "        let created = self.created.iter().flat_map(|(scope, name)| {\n            KeySet::touching_in(", "        let created = self.created.iter().map(|(scope, name)| {\n            KeySet::drawing_in("),
    in_the_engine("a life that was written holds nothing later", DEPENDENTS, "created.chain(governed).chain(lives).collect()", "{\n            let _ = lives.count();\n            created.chain(governed).collect()\n        }"),
    # A parent's children.
    in_the_engine("a child that only the queue knows is no child", CANDIDATES, "let named = ViewPart::Named(met_names.chain(drawn.iter().cloned()).collect());", "let drawn = BTreeSet::new();\n        let named = ViewPart::Named(met_names.collect());", CHILDREN),
    in_the_engine("what is queued for a confirmed child is not asked", CANDIDATES, "let named = ViewPart::Named(met_names.chain(drawn.iter().cloned()).collect());", "let _ = met_names.count();\n        let named = ViewPart::Named(drawn.iter().cloned().collect());"),
    in_the_engine("a child of another scope is one of this scope's", CANDIDATES, "effects.filter(|(drawn_in, _)| *drawn_in == scope);", "effects.filter(|(drawn_in, _)| *drawn_in == scope || true);"),
    # A store that an earlier build wrote.
    in_the_engine("the records an entry draws are found by a word of their own", KEYS, 'Self::new("touched", &[handle.as_str(), type_name]', 'Self::new("drawn", &[handle.as_str(), type_name]', EARLIER),
    in_the_engine("whatever is met at a record's key writes that record", UNSENT, "let names_one = written.any(|delta| named.names().contains(delta.name()));", "let names_one = written.next().is_some();", EARLIER),
    # The gym's first picture.
    Mistake("the first picture stands beside a refusal", ((PICTURE, "Ok(undoable.offers().is_empty() && refusals.all().is_empty())", "Ok(undoable.offers().is_empty() || refusals.all().is_empty())"),), BOTH_SAY, (DEVICE,)),
    # A room that opens.
    in_a_room("the gym opens on an empty page", GYM, "Tabs(tabs, chosen, choose, menu) { LoadingPage() }", "Tabs(tabs, chosen, choose, menu)"),
    in_a_room("the journal opens on an empty page", JOURNAL, "LoadingPage(Modifier.padding(inside))", "Modifier.padding(inside)"),
    in_a_room("the roadmaps open on an empty page", ROADMAP, "{ inside -> LoadingPage(Modifier.padding(inside)) }", "{ inside -> Modifier.padding(inside) }"),
]
