from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=6)
ROADMAP = Gradle(":roadmap:testDebugUnitTest", minutes=3)
DEVICE = Cargo("-p device_roadmap --lib", "packages/device")
SYNCING = Cargo("-p device_testing --test syncing", "packages/device", minutes=4)

D = "packages/device/crates/roadmap/src/"
R = "apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/"
A = "apps/android/app/src/main/kotlin/works/windmill/app/"

ROOM = ROADMAP.only("RoadmapRoomTest")
KEEPER = APP.only("RoadmapKeeperTest")
RUST = (DEVICE, SYNCING)

MISTAKES = [
    Mistake("the step whose menu began a new one counts as chosen", ((D + "step/new_step.rs", "        self.hue == NewStep::HUE\n", "        self.requires.is_empty()\n            && self.hue == NewStep::HUE\n"),), DEVICE, RUST),
    Mistake("a kind that was chosen is not kept without a word", ((D + "step/new_step.rs", "        self.hue == NewStep::HUE\n            && self.opens", "        self.opens"),), DEVICE, RUST),
    Mistake("a half-made step stands beside steps that are gone", ((D + "step/new_step.rs", "        self.opens.retain(stands);\n", ""),), SYNCING, RUST),
    Mistake("a half-made step takes the name that was looked for in place of its own", ((D + "step/typed_step.rs", "name: if is_nameless {", "name: if !name.is_empty() {"),), SYNCING, RUST),
    Mistake("the step whose menu began it again does not come before it", ((D + "step/typed_step.rs", "step.requires().iter().cloned().chain(after).collect()", "step.requires().to_vec()"),), SYNCING, RUST),
    Mistake("what is written among the links is not kept", ((D + "step/typed_step.rs", "            .with_line(typed(&self.line).map(|line| DraftLine::new(LineTarget::NewLink, line)))\n", ""),), DEVICE, RUST),
    Mistake("a step that was made is begun once more", ((D + "acts/create_step.rs", "let left = drafts.clone().without_steps(slice::from_ref(&id));", "let left = drafts.clone();"),), SYNCING, RUST),
    Mistake("a late word brings back the form of a step that was made", ((D + "acts/keep_draft.rs", "if is_made || reading", "if reading"),), SYNCING, RUST),
    Mistake("a half-made step is set aside while its roadmap stands", ((D + "set_aside/lost_drafts.rs", "            Standing::Stands { .. } if draft.new_step().is_some() => return None,\n", ""),), SYNCING, RUST),
    Mistake("the form is kept only as the app is left", ((R + "steps/NewStepSheet.kt", "        delay(KEPT_AFTER)\n        work.keep(halfMade, latest)\n", "        delay(KEPT_AFTER)\n"),), ROOM, (ROADMAP,)),
    Mistake("the form is not kept as the app is left", ((R + "steps/NewStepSheet.kt", "    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { work.keep(halfMade, latest) }\n", ""),), ROOM, (ROADMAP,)),
    Mistake("a form that was closed comes back", ((R + "RoadmapRoom.kt", "                work.letGo(draft.step, opened)\n", ""),), ROOM, (ROADMAP,)),
    Mistake("a half-typed link is lost behind the form", ((R + "steps/StepDraft.kt", "        list = StepList.Links.takeIf { left.line.isNotEmpty() },\n", ""),), ROOM, (ROADMAP,)),
    Mistake("the list of links begins without what was typed there", ((R + "steps/StepLinks.kt", "rememberTextFieldState(step.line)", "rememberTextFieldState()"),), ROOM, (ROADMAP,)),
    Mistake("what a half-made step opens is lost on the way to the phone", ((A + "StoredRoadmap.kt", "        typed.step.roadmap,\n", "        null,\n"),), KEEPER, (APP,)),
    Mistake("the half-typed link is lost on the way to the phone", ((A + "StoredRoadmap.kt", "typedStep(step.step, step.line)", 'typedStep(step.step, line = "")'),), KEEPER, (APP,)),
]
