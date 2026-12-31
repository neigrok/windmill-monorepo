from mistakes import Cargo, Gradle, Mistake

ROADMAP_RUST = Cargo("-p device_roadmap --lib", "packages/device")
APP = Gradle(":app:testProbeUnitTest", minutes=5)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)

CALL = "packages/device/crates/roadmap/src/fork_call.rs"
DOOR = "packages/device/crates/android/src/roadmap_shared.rs"
KEEPER = "apps/android/app/src/main/kotlin/works/windmill/app/SharedRoadmapsKeeper.kt"
FORKING = "apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/sharing/Forking.kt"

MISTAKES = [
    Mistake(
        "a fork without a source is refused as any other",
        ((CALL, '        if answer.is_refused(404, "no-source") {\n            return ForkEnd::NoSource;\n        }\n', ''),),
        ROADMAP_RUST.only("fork_call"),
        (ROADMAP_RUST,),
    ),
    Mistake(
        "every 404 is a fork without a source",
        ((CALL, 'answer.is_refused(404, "no-source")', 'answer.status() == Some(404)'),),
        ROADMAP_RUST.only("fork_call"),
        (ROADMAP_RUST,),
    ),
    Mistake(
        "the code of the service is spelled otherwise",
        ((CALL, 'is_refused(404, "no-source")', 'is_refused(404, "no-such-tree")'),),
        ROADMAP_RUST.only("fork_call"),
        (ROADMAP_RUST,),
    ),
    Mistake(
        "one asked for too often uses up the name",
        ((CALL, "Some(408 | 429) => ForkEnd::Unknown", "Some(408 | 429) => ForkEnd::Refused"),),
        ROADMAP_RUST.only("fork_call"),
        (ROADMAP_RUST,),
    ),
    Mistake(
        "a session that ended is a refusal",
        ((CALL, "            Some(401) => ForkEnd::SignedOut,\n", ""),),
        ROADMAP_RUST.only("fork_call"),
        (ROADMAP_RUST,),
    ),
    Mistake(
        "Kotlin is told of a refusal where there is no source",
        ((DOOR, "ForkEnd::NoSource => ForkEndOut::NoSource", "ForkEnd::NoSource => ForkEndOut::Refused"),),
        APP.only("SharedRoadmapsKeeperTest"),
        (APP,),
    ),
    Mistake(
        "Kotlin is told that a fork without a source is unknown",
        ((KEEPER, "StoredForkEnd.NoSource -> ForkEnd.NoSource", "StoredForkEnd.NoSource -> ForkEnd.Unknown"),),
        APP.only("SharedRoadmapsKeeperTest"),
        (APP,),
    ),
    Mistake(
        "a refusal is told as a fork without a source",
        ((KEEPER, "StoredForkEnd.Refused -> ForkEnd.Refused", "StoredForkEnd.Refused -> ForkEnd.NoSource"),),
        APP.only("SharedRoadmapsKeeperTest"),
        (APP,),
    ),
    Mistake(
        "nobody hears that a fork had no source",
        ((DOOR, "ForkEnd::SignedOut | ForkEnd::NoSource | ForkEnd::Refused", "ForkEnd::NoSource => None,\n            ForkEnd::SignedOut | ForkEnd::Refused"),),
        APP.only("SharedRoadmapsKeeperTest"),
        (APP,),
    ),
    Mistake(
        "a person is told to try what cannot work",
        ((FORKING, "        fork?.end == ForkEnd.NoSource -> R.string.cannot_be_opened\n", ""),),
        ROADMAP.only("PastedLinkTest", "LinkedRoadmapTest"),
        (ROADMAP,),
    ),
    Mistake(
        "a person is told nothing",
        ((FORKING, "ForkEnd.NoSource -> R.string.cannot_be_opened", "ForkEnd.NoSource -> null"),),
        ROADMAP.only("PastedLinkTest", "LinkedRoadmapTest"),
        (ROADMAP,),
    ),
    Mistake(
        "a refusal is told as a roadmap that cannot be opened",
        ((FORKING, "fork?.end == ForkEnd.NoSource ->", "fork?.end == ForkEnd.NoSource || fork?.end == ForkEnd.Refused ->"),),
        ROADMAP.only("PastedLinkTest", "LinkedRoadmapTest"),
        (ROADMAP,),
    ),
    Mistake(
        "a fork without a source uses up its name",
        ((FORKING, "takeUnless { fork?.end == ForkEnd.Refused }", "takeUnless { fork?.end == ForkEnd.Refused || fork?.end == ForkEnd.NoSource }"),),
        ROADMAP.only("PastedLinkTest", "LinkedRoadmapTest"),
        (ROADMAP,),
    ),
]
