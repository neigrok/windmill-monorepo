# The mistakes in Rust that lived or hung in run 52884038106, planted again over the tests written for them, and those of the limit of a change's steps.
from mistakes import Cargo, Mistake

DEVICE = Cargo("--workspace --all-features", "packages/device", minutes=9)
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=6)
COACHING = Cargo("-p device_testing --test coaching", "packages/device", minutes=6)
ANDROID = Cargo("-p device_android", "packages/device")
ROADMAP = Cargo("-p device_roadmap", "packages/device")
COACH = Cargo("-p device_coach", "packages/device")
ROADMAP_RULES = Cargo("-p product_roadmap", "packages/products")

DESK = "packages/device/crates/account/src/account_desk.rs"

MISTAKES = [
    Mistake(
        'the binding does not settle them',
        (('packages/device/crates/android/src/roadmap_folders.rs', 'Some(self.0.settle_folders(roadmaps.held()))', 'Some(self.0.settle_folders(roadmaps.held())).filter(|_| false)'),),
        ANDROID.only("roadmap_folders::"),
        (DEVICE,),
    ),
    Mistake(
        'an engine of a new opening is told of nothing that is followed',
        (('packages/device/crates/kit/src/syncing/store_sync.rs', '        for scope in &self.followed {\n', '        for scope in self.followed.iter().take(0) {\n'),),
        SYNCING.only("reopened::"),
        (DEVICE,),
    ),
    Mistake(
        'a site whose name begins like ours counts as ours',
        (('packages/products/crates/roadmap/src/addresses.rs', "if !path.is_empty() && !path.starts_with('/') {", 'if false {'),),
        ROADMAP_RULES.only("addresses::"),
        (DEVICE,),
    ),
    Mistake(
        'a step’s link leads to its roadmap',
        (('packages/device/crates/android/src/roadmap_sharing.rs', 'self.held().shown().link(Some(&step), &AppOrigin', 'self.held().shown().link(Some(&step).filter(|_| false), &AppOrigin'),),
        ANDROID.only("roadmap_sharing::"),
        (DEVICE,),
    ),
    Mistake(
        'one that a step owns has a switch',
        (('packages/device/crates/android/src/roadmap_sharing.rs', '.filter(|sharing| sharing.is_at_top())?;', '?;'),),
        ANDROID.only("roadmap_sharing::"),
        (DEVICE,),
    ),
    Mistake(
        'the switch says the other thing',
        (('packages/device/crates/android/src/roadmap_sharing.rs', 'true => Visibility::Public,\n                false => Visibility::Private,', 'true => Visibility::Private,\n                false => Visibility::Public,'),),
        ANDROID.only("roadmap_sharing::"),
        (DEVICE,),
    ),
    Mistake(
        'a link that is left out has a mark',
        (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', '                    follows.push(SeatedId::new(followed.as_str()));\n                    links.push(*mark);\n                }\n', '                    follows.push(SeatedId::new(followed.as_str()));\n                }\n                links.push(*mark);\n'),),
        ROADMAP.only("review_graph::"),
        (DEVICE,),
    ),
    Mistake(
        'the steps that stand are moved',
        (('packages/device/crates/roadmap/src/coach/proposals/review_graph.rs', 'filter(|step| !step.is_there())', 'filter(|step| step.is_there())'),),
        ROADMAP.only("review_graph::"),
        (DEVICE,),
    ),
    Mistake(
        'a record marks only the links it names',
        (('packages/device/crates/roadmap/src/coach/proposals/review.rs', 'requires || made.contains(id) || made.contains(followed)', 'requires'),),
        ROADMAP.only("review_graph::"),
        (DEVICE,),
    ),
    Mistake(
        'a deleted step stands in the picture',
        (('packages/device/crates/roadmap/src/coach/proposals/review.rs', 'now.roadmap().steps().iter().filter(|step| step.present())', 'now.roadmap().steps().iter().filter(|step| step.present() || !step.present())'),),
        ROADMAP.only("review_graph::"),
        (DEVICE,),
    ),
    Mistake(
        'a Graph is promised of a roadmap that is gone',
        (('packages/device/crates/android/src/roadmap_proposals.rs', 'has_graph: !open.steps().is_empty(),', 'has_graph: true,'),),
        ANDROID.only("roadmap_coach::"),
        (DEVICE,),
    ),
    Mistake(
        'a Graph that cannot be seated is not told',
        (('packages/device/crates/app/src/roadmap.rs', 'Ok(Err(Unseated::Circle)) => Err(failed("graph.circle")),', 'Ok(Err(Unseated::Circle)) => Err(Turn::default()),'),),
        ANDROID.only("graph::"),
        (DEVICE,),
    ),
    Mistake(
        'the unsent work stays both ways',
        (('packages/device/crates/account/src/phone_stores.rs', 'self.sign_out(name, &SignOutChoice::Discard(None)).map(|_| ())', 'self.sign_out(name, &SignOutChoice::Keep).map(|_| ())'), ('packages/device/crates/account/src/account_desk.rs', '                stores.discard_unsent(&store, &replica)?;\n', '                let _ = (&store, &replica);\n')),
        SYNCING.only("signing_out::"),
        (DEVICE,),
    ),
    Mistake(
        'the beginning of a round is not remembered',
        (('packages/device/crates/coach/src/turn.rs', '        self.has_new_text = false;\n        self.shown_at = now;\n        self.is_round_counted', '        self.has_new_text = false;\n        self.is_round_counted'),),
        COACH,
        (DEVICE,),
    ),
    Mistake(
        'words wait beside the end',
        (('packages/device/crates/coach/src/turn.rs', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_));', 'let is_growing = matches!(self.phase, Phase::Asking(_) | Phase::Calling(_) | Phase::Ending(_));'),),
        COACH,
        (DEVICE,),
        harmless="The step that follows writes the end, and these words with it.",
    ),
    Mistake(
        'bytes that come in time show nothing',
        (('packages/device/crates/app/src/coach_turn.rs', '            CoachTurn::hear(standing, heard, now);\n            standing.show_text(now);\n', '            CoachTurn::hear(standing, heard, now);\n'),),
        COACHING.only("kills::"),
        (DEVICE,),
    ),
    Mistake(
        'a change that goes round says that it is done',
        ((DESK, "        Err(Unfinished::GoesRound(self.last_step))", "        Ok(Standstill::Rests)"),),
        SYNCING.only("closing::"),
        (DEVICE,),
    ),
    Mistake(
        'a change that goes round is told of as the wish behind it',
        ((DESK, "TakenStep::new(kept.name(), AccountDesk::word(&step))", "TakenStep::new(self.wish.name(), AccountDesk::word(&step))"),),
        SYNCING.only("closing::"),
        (DEVICE,),
    ),
    Mistake(
        'an honest change is cut short',
        ((DESK, "pub const MOST_STEPS: usize = 100;", "pub const MOST_STEPS: usize = 30;"),),
        SYNCING.only("closing_kills::a_long"),
        (DEVICE,),
    ),
    Mistake(
        'a change that goes round is not told',
        (("packages/device/crates/app/src/account.rs", "(Progress::Failed, told.with_report(round))", "(Progress::Failed, Some(round).map_or(told.clone(), |_| told))"),),
        SYNCING.only("closing::"),
        (DEVICE,),
    ),
]
