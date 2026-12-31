from mistakes import Cargo, Mistake

CORE = Cargo("-p sync_core --lib", "packages/sync")
REPLICA = Cargo("-p sync_replica --lib", "packages/sync")
FILE = Cargo("-p sync_replica_sqlite --lib", "packages/sync")
CORPUS = Cargo("-p sync_conformance --test replica", "packages/sync")

SYNC = "packages/sync/crates"
JSON = f"{SYNC}/core/src/json.rs"
DELTA = f"{SYNC}/core/src/delta.rs"
RECORD = f"{SYNC}/core/src/record.rs"
ROW = f"{SYNC}/core/src/row.rs"
KEY = f"{SYNC}/replica/src/store/key.rs"
SLICE = f"{SYNC}/replica/src/store/slice.rs"
INTENT = f"{SYNC}/replica/src/model/intent.rs"
ENTRY = f"{SYNC}/replica/src/model/outbox_entry.rs"
VIEW = f"{SYNC}/replica/src/views/view.rs"
PORT = f"{SYNC}/replica_sqlite/src/port.rs"

ROW_SAME = CORE.only("row::tests::a_row_is_read_from_its_text_as_from_its_tree")
ROW_BYTES = CORE.only("row::tests::a_text_with_a_byte_changed_is_never_read_as_its_tree_is_not")
ROW_MEMBERS = CORE.only("row::tests::a_text_is_read_only_where_its_members_are_its_types_own_and_no_value_nests_too_deep")
ENTRY_SAME = REPLICA.only("model::outbox_entry::tests::an_entry_of_deltas_alone_is_read_from_its_texts_as_from_their_trees")
ENTRY_BYTES = REPLICA.only("model::outbox_entry::tests::an_entry_with_a_byte_changed_is_never_read_from_its_texts_as_its_trees_are_not")
KEYS_BACK = REPLICA.only("store::key::tests::every_key_reads_back_from_its_bytes_and_a_search_key_is_written_as_the_key_of_its_parts")
KEYS_REFUSED = REPLICA.only("store::key::tests::bytes_that_no_key_is_written_as_are_refused_where_they_stop_being_a_key")
STRAY = REPLICA.only("store::slice::tests::what_a_selection_could_not_have_found_is_no_answer_of_it")
DOWNWARDS = REPLICA.only("store::slice::tests::a_limited_range_walked_downwards_knows_from_its_top_down_and_answers_no_walk_upwards")
AMONG_MANY = REPLICA.only("store::slice::tests::among_many_answers_each_key_and_selection_is_told_by_the_answer_that_can_tell")
DRAWN = REPLICA.only("views::view::tests::a_scoped_entry_draws_each_projection_no_cursor_covers_and_in_its_own_scope_what_it_wrote_as_the_server_accepted_it")
ANOTHER_ORDER = FILE.only("port::tests::a_walk_goes_its_own_way_through_a_file_that_holds_its_bodies_in_another_order")


def planted(name, file, now, then, named):
    return Mistake(name, ((file, now, then),), named, (CORE, REPLICA, FILE, CORPUS))


MISTAKES = [
    # A canonical text, read without a tree.
    planted("a member may come twice or out of its order", JSON, "        follows.then_some(Some(name))", "        let _ = follows;\n        Some(Some(name))", ROW_MEMBERS),
    planted("a value may nest deeper than its tree would", JSON, "if nests && self.depth + value.depth() > JSON_MAX_DEPTH {", "if nests && value.depth() > JSON_MAX_DEPTH {", ROW_MEMBERS),
    planted("a count may be higher than a number tells apart", JSON, "if count > Number::MAX_SAFE_COUNT {", "if count == u64::MAX {", ROW_BYTES),
    planted("what stands behind a text's end is let be", JSON, "(self.depth == 0 && self.reader.at == self.reader.text.len()).then_some(())", "(self.depth == 0).then_some(())", ROW_BYTES),
    planted("a member needs no comma before it", JSON, '            rest.strip_prefix(b",")?\n', '            rest.strip_prefix(b",").unwrap_or(rest)\n', ROW_BYTES),
    planted("a text's base loses its revision", DELTA, "            Self::Rev(Seq::new(text.count()?)?)\n        } else {\n            text.member", "            text.count()?;\n            Self::Rev(Seq::ZERO)\n        } else {\n            text.member", ENTRY_SAME),
    planted("a text that was merged is read as one that was not", RECORD, "let merged = text.flag()?;", "let merged = !text.flag()?;", ROW_SAME),
    planted("a part of no fields is read as one", RECORD, "        read.map(|_| ())\n", "        read.map_or(Some(()), |_| Some(()))\n", ROW_MEMBERS),
    planted("a row's two times change places", ROW, "let [rc, ru] = times;", "let [ru, rc] = times;", ROW_SAME),
    planted("a living row without its times is read all the same", ROW, "        } else if record.is_alive() {\n            return None;\n        }\n", "        }\n", ROW_MEMBERS),
    planted("a row is read under a type that is not its own", ROW, "        if row.plain_text()? != type_decl.name() {\n            return None;\n        }\n", "        row.plain_text()?;\n", ROW_BYTES),
    # Keys, held as their bytes.
    planted("a zero byte inside a key's text ends it", KEY, "                        bytes.extend([0, Self::PAST]);", "                        bytes.extend([0]);", KEYS_BACK),
    planted("a key whose last text has no end is a key", KEY, "let held = CStr::from_bytes_until_nul(bytes.get(from..)?).ok()?;", "let Ok(held) = CStr::from_bytes_until_nul(bytes.get(from..)?) else {\n                        return Some(bytes.len());\n                    };", KEYS_REFUSED),
    # A slice, which finds a range's bodies by their order.
    planted("a key asked by name may be answered twice", SLICE, "KeySet::Keys(_) => !named.insert(key),", "KeySet::Keys(_) => {\n                    named.insert(key);\n                    false\n                }", STRAY),
    planted("a range walked downwards finds its bodies as one walked upwards", SLICE, "Direction::Descending => key.cmp(body.key()),", "Direction::Descending => body.key().cmp(key),", DOWNWARDS),
    planted("a body that a range alone met is not found", SLICE, "        let Some((answer, position)) = self.found.get(key) else {\n            return self.walked(key);\n        };", "        let (answer, position) = self.found.get(key)?;", AMONG_MANY),
    # An entry, read without a tree.
    planted("an entry's deltas are read without what they touch", INTENT, "written.into_iter().map(|delta| delta.in_scope(registry, &scope)).collect();\n        Some(Self {\n            scope,\n            gesture,\n            deltas: Some(deltas),\n            guards: None,", "{\n            let _ = registry;\n            written\n        };\n        Some(Self {\n            scope,\n            gesture,\n            deltas: Some(deltas),\n            guards: None,", ENTRY_SAME),
    planted("a member that this build does not know is lost", INTENT, "            others: others.cloned().collect(),", "            others: others.cloned().take(0).collect(),", CORPUS),
    planted("a register beneath takes the place of the one written", INTENT, "if registers.get(field).is_none() {", "if registers.get(field).is_none() || register.value() != &Json::Null {", CORPUS),
    planted("an entry keeps a part of which nothing is left", INTENT, "        (!values.is_empty()).then_some(Self { values })", "        Some(Self { values })", CORPUS),
    planted("an entry's writing may go on behind its end", ENTRY, "        writing.sign(b'}')?;\n        writing.end()?;\n", "        writing.sign(b'}')?;\n", ENTRY_BYTES),
    planted("an entry's standing may go on behind its end", ENTRY, "        standing.sign(b'}')?;\n        standing.end()?;\n", "        standing.sign(b'}')?;\n", ENTRY_BYTES),
    # A view, which shares what it draws.
    planted("the first pending delta of a record draws its own stamps", VIEW, "let declared = delta.declared(type_decl, accepted);\n        let record = Record::new", "let _ = accepted;\n        let declared = delta.declared(type_decl, &[]);\n        let record = Record::new", DRAWN),
    planted("a pending text takes the revision from the text it replaces", VIEW, "let rev = record.text(field).map_or(Seq::ZERO, Text::rev);", "let rev = record.text(field).map_or(Seq::ZERO, |_| Seq::ZERO);", CORPUS),
    planted("a serial that a command predicted is not drawn", VIEW, "record.put_serial(field, serial).ok();", "let _ = (field, serial);", CORPUS),
    # The file, read once in its own order.
    planted("a walk answers in the order of the file", PORT, "        let bodies = self.met.iter().map(|(id, _)| match read.get(id) {", "        let mut met: Vec<i64> = self.met.iter().map(|(id, _)| *id).collect();\n        met.sort_unstable();\n        let bodies = met.iter().map(|id| match read.get(id) {", ANOTHER_ORDER),
    planted("a walk names no key that is damaged", PORT, "                    let place: Vec<u8> = row.get(1).map_err(FileFault::new)?;\n                    met.push((id, Key::read(&place).map_err(FileFault::Key)?));\n                }\n            }\n            KeySet::SearchRange", "                    let place: Vec<u8> = row.get(1).map_err(FileFault::new)?;\n                    if let Ok(key) = Key::read(&place) {\n                        met.push((id, key));\n                    }\n                }\n            }\n            KeySet::SearchRange", ANOTHER_ORDER),
]
