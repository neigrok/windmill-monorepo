from mistakes import Cargo, Mistake

ROADMAP = "packages/device/crates/roadmap/src/acts/act.rs"
COACH = "packages/device/crates/gym/src/coach/records/act.rs"
STORE = "packages/device/crates/kit/src/store.rs"
DRAFTED = "packages/sync/crates/replica_sqlite/src/function.rs"

DEVICE = Cargo("--workspace", "packages/device", minutes=5)
OF_ROADMAP = Cargo("-p device_roadmap", "packages/device", minutes=3)
OF_GYM = Cargo("-p device_gym", "packages/device", minutes=2)

MISTAKES = [
    Mistake(
        "an act's note is not written with it",
        ((ROADMAP, "Some(note) => draft.with_device_row(&MadeNote::key(note.tree()), note.into_row()?),", "Some(_) => draft,"),),
        OF_ROADMAP.only("roadmaps::"),
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "an act is said to be done and its gesture is lost",
        ((DRAFTED, "            answer,\n            gesture: self.gesture,\n", "            answer,\n            gesture: self.gesture.filter(|_| false),\n"),),
        OF_ROADMAP.only("roadmaps::"),
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "Coach's act that changes nothing is committed all the same",
        ((COACH, "if self.draft.is_empty() {", "if false {"),),
        OF_GYM,
        (OF_GYM, DEVICE),
    ),
    Mistake(
        "a write that is made again answers what it answered first",
        ((STORE, "        let (answer, drafted) = self.function.clone().run(desk)?.parted();\n\n        self.answer = Some(answer);\n", "        let (answer, drafted) = self.function.clone().run(desk)?.parted();\n\n        self.answer.get_or_insert(answer);\n"),),
        Cargo("-p device_kit --lib", "packages/device").only("store::"),
        (DEVICE,),
    ),
]
