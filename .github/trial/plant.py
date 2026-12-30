import subprocess, sys

STEPS = "packages/products/crates/roadmap/src/steps.rs"
ROADMAP = "packages/products/crates/roadmap/src/roadmap.rs"
LEAVING = "packages/device/crates/roadmap/src/coach/standing_reading.rs"
STANDING = "packages/device/crates/roadmap/src/coach/standing_roadmap.rs"
VIEW = "packages/sync/crates/replica/src/views/view.rs"
REPLICA = [("packages/sync", ["-p", "sync_replica"])]
TAKEN = "            while let Some(record) = read.next_if(|record| record.name < other.name) {\n                records.push(record);\n            }\n"
TESTS = [("packages/products", ["-p", "product_roadmap"])]
COACH = [("packages/device", ["-p", "device_roadmap"])]
KEPT = "            if written.get(held.id()).is_none() {\n                in_order.push(held);\n            }"

PLANTS = {
    "steps": [
        ("nothing", TESTS, []),
        ("the steps written unsorted", TESTS, [(STEPS, "        landed.sort_by(|first, second| first.authored_order().cmp(&second.authored_order()));\n", "")]),
        ("a step written goes behind the one it stands before", TESTS, [(STEPS, "step.authored_order() < held.authored_order()", "step.authored_order() > held.authored_order()")]),
        ("a step of the same order goes before its older self", TESTS, [(STEPS, "step.authored_order() < held.authored_order()", "step.authored_order() <= held.authored_order()")]),
        ("the older self of a step stays", TESTS, [(STEPS, KEPT, "            in_order.push(held);")]),
        ("the steps written last are lost", TESTS, [(STEPS, "        in_order.extend(landed);\n", "")]),
        ("the places held do not move along", TESTS, [(STEPS, "            *position = moved_to[*position];", "            *position += 0 * moved_to[*position];")]),
        ("a place is noted after its step is put", TESTS, [(STEPS, "            moved_to.push(in_order.len());\n" + KEPT, KEPT + "\n            moved_to.push(in_order.len());")]),
        ("a step written keeps no place", TESTS, [(STEPS, "                positions.insert(step.id().clone(), position);\n", "                let _ = position;\n")]),
        ("a step written forgets what it was", TESTS, [(STEPS, "write.onto(self.step(write.record().id()))", "write.onto(None)")]),
        ("the lives are not taken", TESTS, [(STEPS, "Some(&present) => step.with_present(present)", "Some(&_) => step")]),
        ("a link of the same ends is passed over", TESTS, [(ROADMAP, "(edge.from(), edge.to()) < ends", "(edge.from(), edge.to()) <= ends")]),
        ("a link written goes to the front", TESTS, [(ROADMAP, "take(ahead)", "take(0 * ahead)")]),
        ("the older self of a link stays", TESTS, [(ROADMAP, "                    held.next();\n", "")]),
        ("the links behind the last written are lost", TESTS, [(ROADMAP, "            edges.extend(held);\n", "")]),
        ("a link written always takes the next one's place", TESTS, [(ROADMAP, "older.filter(|edge| (edge.from(), edge.to()) == ends)", "older.filter(|edge| (edge.from(), edge.to()) >= ends)")]),
    ],
    "view": [
        ("nothing in the replica", REPLICA, []),
        ("of two new records between the same neighbours one goes in", REPLICA, [(VIEW, "while let Some(record) = read.next_if(", "if let Some(record) = read.next_if(")]),
        ("a record read anew goes behind its neighbour", REPLICA, [(VIEW, TAKEN + "            records.push(other);\n", "            let name = other.name.clone();\n            records.push(other);\n" + TAKEN.replace("other.name", "name"))]),
        ("the names are compared the other way round", REPLICA, [(VIEW, "record.name < other.name", "record.name > other.name")]),
        ("what comes behind the last is lost", REPLICA, [(VIEW, "        records.extend(read);\n", "")]),
        ("the older self of a record stays", REPLICA, [(VIEW, "filter(|record| !names.contains(&record.name))", "filter(|record| !names.contains(&record.name) || true)")]),
        ("only what moved stays", REPLICA, [(VIEW, "filter(|record| !names.contains(&record.name))", "filter(|record| names.contains(&record.name))")]),
        ("a record of the same name goes first, which no reading brings", REPLICA, [(VIEW, "record.name < other.name", "record.name <= other.name")]),
    ],
    "undone": [
        ("nothing in the device", COACH, []),
        ("no step is under a delete", COACH, [(LEAVING, "Ok(steps.into_iter().filter(|step| !is_shown(step)).collect())", "Ok(steps.into_iter().filter(|step| !is_shown(step)).take(0).collect())")]),
        ("a step that came back is left alone too", COACH, [(LEAVING, "filter(|step| !is_shown(step))", "filter(|step| !is_shown(step) || true)")]),
        ("records of any type are taken for steps", COACH, [(LEAVING, "record.type_name() == DrawnRecord::STEP", "record.type_name() == DrawnRecord::STEP || true")]),
        ("what can be undone is asked of another scope", COACH, [(LEAVING, "RoadmapScope::Tree(tree).reference()?;\n        let undoable", "RoadmapScope::Overlay(tree).reference()?;\n        let undoable")]),
        ("a held place counts as free", COACH, [(STANDING, "self.copy.leaving().len()", "0 * self.copy.leaving().len()")]),
    ],
}


def suite(folder, crates):
    limited = "ulimit -v 6000000; exec timeout --kill-after=10 600 cargo test --locked --no-fail-fast " + " ".join(crates)
    ran = subprocess.run(["bash", "-c", limited], cwd=folder, capture_output=True, text=True, errors="replace")
    lines = ran.stdout.splitlines()
    failed = sorted({line.split()[1] for line in lines if line.startswith("test ") and line.endswith("FAILED")})
    passed = sum(line.startswith("test ") and line.endswith("ok") for line in lines)
    return ran.returncode, passed, failed


def run(part):
    broken = False
    for name, suites, changes in PLANTS[part]:
        kept = {file: open(file).read() for file, _, _ in changes}
        for file, old, new in changes:
            text = open(file).read()
            assert text.count(old) == 1, (name, file)
            open(file, "w").write(text.replace(old, new))
        code, passed, failed = 0, 0, []
        for folder, crates in suites:
            built = subprocess.run(["cargo", "test", "--locked", "--no-run", *crates], cwd=folder, capture_output=True, text=True)
            if built.returncode:
                print(f"PLANT {name} -> DOES NOT BUILD\n{built.stderr[-1500:]}", flush=True)
                broken = True
            one_code, one_passed, one_failed = suite(folder, crates)
            code, passed, failed = code or one_code, passed + one_passed, failed + one_failed
        verdict = f"lived, {passed} passed" if code == 0 else f"caught, exit {code}, {len(failed)} failed: {', '.join(failed[:4])}"
        print(f"PLANT {name} -> {verdict}", flush=True)
        broken |= name.startswith("nothing") and code != 0
        for file, text in kept.items():
            open(file, "w").write(text)
    sys.exit(broken)


if __name__ == "__main__":
    run(sys.argv[1])
