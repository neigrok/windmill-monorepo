from mistakes import Cargo, Mistake

ROADMAP_ACT = "packages/device/crates/roadmap/src/acts/act.rs"
GYM_ACT = "packages/device/crates/gym/src/coach/records/act.rs"
DOOR = "packages/device/crates/app/src/door.rs"

DEVICE = Cargo("--workspace", "packages/device", minutes=5)
OF_ROADMAP = Cargo("-p device_roadmap", "packages/device", minutes=3)
OF_GYM = Cargo("-p device_gym", "packages/device", minutes=3)
OF_DOORS = Cargo("-p device_app", "packages/device", minutes=3)

MISTAKES = [
    Mistake(
        "an act of Roadmap that is asked again keeps its first answer",
        ((ROADMAP_ACT, "self.answer = Some(Ok(made));", "self.answer.get_or_insert(Ok(made));"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "an act of Gym's Coach that is asked again keeps its first answer",
        ((GYM_ACT, "self.answer = Some(Ok(made));", "self.answer.get_or_insert(Ok(made));"),),
        OF_GYM,
        (OF_GYM, DEVICE),
    ),
    Mistake(
        "an act does not say that its store is to be asked anew",
        ((DOOR, "answer.followed_by(self.asks_anew())", "answer"),),
        OF_DOORS,
        (OF_DOORS, DEVICE),
    ),
    Mistake(
        "an act that wrote nothing is told as written",
        (
            (
                DOOR,
                "Answer::new(End::Done(made), Turn::default())",
                "Answer::new(End::Done(made), Turn::written(P::LANE))",
            ),
        ),
        OF_DOORS,
        (OF_DOORS, DEVICE),
    ),
]
