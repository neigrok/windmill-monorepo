package works.windmill.gym.domain.sync

import org.junit.Assert.*
import org.junit.Test
import works.windmill.domain.kit.*
import works.windmill.domain.testing.*
import works.windmill.gym.domain.coach.*
import works.windmill.sync.api.Notice
import works.windmill.sync.api.NoticeContent
import works.windmill.sync.api.ViewMode
import works.windmill.sync.core.Command
import works.windmill.sync.core.Delta
import works.windmill.sync.core.Json
import works.windmill.sync.core.RecordID
import works.windmill.sync.core.RefusalCode
import works.windmill.sync.core.SeededId
import works.windmill.sync.core.ScopeRef
import works.windmill.sync.schema.SyncSchema
import works.windmill.sync.testing.Vector

class CorpusTests {
    val book = GymRules.book
    val corpus = ProductCorpus(book)
    // The replica executor claims catalog/3's corpora; catalog/2's are the server's until they retire (gym Coach on the AI service §9).
    val catalog = Catalog(Contract.json("gym/catalog-3.json"))
    val paths = listOf("gym/domain/rules.json", "gym/domain/values.json", "gym/domain/notes-actions.json",
        "gym/domain/bodyweight-actions.json", "gym/domain/routines-actions.json", "gym/domain/catalogue-actions.json",
        "gym/domain/preferences-actions.json", "gym/domain/proposals-actions.json", "gym/domain/training-actions.json",
        "gym/domain/recovery-actions.json", "gym/domain/coach-onboarding-actions.json", "gym/domain/training-reads.json", "gym/domain/units.json",
        "gym/rules/bodyweight.json", "gym/rules/collation.json", "gym/domain/workout-plan-actions.json", "gym/domain/workout-proposals-actions.json",
        "gym/domain/coach-conversation-actions.json")

    val abilities = Contract.files("gym").filter { it.startsWith("gym/abilities-3/") }

    @Test fun everyProductFileIsClaimedAndEveryVectorPasses() {
        val files = Contract.files("gym")
        // The server turn wire's stories, which this phone no longer speaks: its turn runs on the Coach engine, held to agent/turns/.
        val turnWire = files.filter { it.startsWith("gym/turns/") }
        val readByCatalogTests = "gym/catalog-3.json"
        // A Coach message's shapes are no vectors: the model server admits a message's calls and receipt only in them, as ServerCorpusTests replays the gym admit vectors.
        val readByModelServer = "gym/domain/coach-message.schema.json"
        val catalog2 = files.filter { it == "gym/catalog.json" || it.startsWith("gym/abilities/") }
        // The words Coach's model reads are no vectors: :gym's CoachWordsAssetsTests reads them from its assets.
        val coachWords = files.filter { it.startsWith("gym/coach/") }
        // The web's recovery of a start that lost a race, whose design on the phones is open (local-first open problems LP-6).
        val refusedStart = files.filter { it == "gym/domain/refused-start-actions.json" }
        // The web's Settings rows for the default rest and the rest sound, which no phone sets.
        val restSettings = files.filter { it == "gym/domain/rest-settings-actions.json" }
        assertEquals((paths + abilities + readByCatalogTests + readByModelServer + turnWire + catalog2 + coachWords + refusedStart + restSettings).sorted(), files)
        val failures = mutableListOf<String>()
        try { RuleBookParity.check(book, paths[0]) } catch (error: Exception) {
            failures += "${paths[0]} · ${error.message}"
        }
        var cases = 1
        for (path in paths.drop(1)) for (vector in Contract.vectors(path)) {
            try {
                val actual = run(vector)
                if (vector.expect.jcs != actual.jcs) failures += "$path · ${vector.name}\n  got    ${actual.jcs}\n  expect ${vector.expect.jcs}"
            } catch (error: Exception) { failures += "$path · ${vector.name}\n  threw ${error.javaClass.simpleName}: ${error.message}" }
            cases++
        }
        val abilityCases = abilities.flatMap(Contract::abilityCases)
        // A minting call whose id no turn seeds is a case the server's gate never hands its tool host, so no seeding executor can replay it; it waits for its corpus to give it a seeded id.
        val unseeded = abilityCases.filter { it.call in AbilityRequest.creates && SeededId.parse(it.input["id"]?.str() ?: "") == null }
        for (case in abilityCases - unseeded.toSet()) {
            try {
                val actual = ability(case)
                val expected = abilityExpected(case)
                if (actual.jcs != expected.jcs) failures += "${case.file} · ${case.name}\n  got    ${actual.jcs}\n  expect ${expected.jcs}"
            } catch (error: Exception) { failures += "${case.file} · ${case.name}\n  threw ${error.javaClass.simpleName}: ${error.message}" }
        }
        failures.forEach(::println)
        assertTrue("${failures.size} gym corpus failures:\n${failures.joinToString("\n")}", failures.isEmpty())
        val run = abilityCases - unseeded.toSet()
        val notOffered = run.count { abilityExpected(it)["refused"]?.str() == AbilityRefusal.notOffered.code }
        val refused = run.count { it.expect["refused"] != null } - notOffered
        val notApplicable = catalog2.size + turnWire.size + coachWords.size + refusedStart.size + restSettings.size
        println("Gym corpus: ${paths.size + abilities.size + 1}/${files.size} files, $cases cases, ${run.size} ability cases (${run.size - notOffered - refused} results byte-equal, $refused refused alike, $notOffered withheld or shares refused on the phone), ${unseeded.size} minting cases with no seeded id, $notApplicable explicitly not applicable (catalog/2, the turn wire, the words, the refused start, the rest settings), no unclaimed file")
    }

    // gym Coach §3.5, INV-1, INV-2: the case's call through the executor's action over its records as its seat at its moment, beside a thread and a running Coach message of this replica's turn. A minting call's id is the server gate's seeded id (G-7): the turn is its seed, and the calls before it the ordinal's admitted predecessors, refused by their rule.
    fun ability(case: AbilityCase): Json {
        val seeded = if (case.call in AbilityRequest.creates) SeededId.parse(case.input.member("id").str()) else null
        val turn = Id(seeded?.seed ?: "turnAAAAAAAAAAA1", CoachMessage)
        val thread = "thrdAAAAAAAAAAA1"
        val stamp = "${case.now}:0:r_aaaaaaaaaaaa"
        fun row(type: String, id: String, seq: Int, vararg fields: Pair<String, Json>) = Json.objectOf("t" to Json.of(type), "id" to Json.of(id), "seq" to Json.of(seq),
            "life" to Json.array(Json.of("alive"), Json.of(stamp)), "f" to Json.Obj(fields.map { (name, value) -> name to Json.array(value, Json.of(stamp)) }))
        val before = (1 until (seeded?.ordinal ?: 1L)).map { AbilityCall(CallKey(null, "prior-$it"), case.call, null, AbilityCall.Outcome.Refused(AbilityRefusal.refused)).json }
        val conversation = listOf(
            row(CoachThread.type, thread, 1_000_000, "title" to Json.of("How heavy today?")),
            row(CoachMessage.type, turn.record.string!!, 1_000_001, "threadId" to Json.of(thread), "role" to Json.of("coach"),
                "replica" to Json.of("rp_00000000000000000000000000000001"), "state" to Json.of("running"), "at" to Json.of(case.now), "calls" to Json.Arr(before)),
        )
        val action = RunAbility(AbilityRequest(CallKey(null, "call-1"), case.call, case.input), turn, case.seat, catalog, case.appBaseUrl ?: "https://windmill.works")
        val decision = corpus.decision(action, case.vector(conversation), { outcome -> when (outcome) {
            is AbilityOutcome.Result -> Json.objectOf("result" to Json.parse(outcome.jcs), "sha256" to Json.of(outcome.sha256))
            is AbilityOutcome.Refused -> Json.objectOf("refused" to Json.of(outcome.code.code))
        } }, ::refusalForm)
        return case.answer(decision, CoachMessage.type)
    }

    // What the corpus says of a case on this phone. A withheld ability and a share never reach the executor: G-1 refuses the one and the host calls the Share door for the other, so the executor refuses either that reaches it. Every other case is the corpus's own, since no `abilities-3/` input breaks its schema, and a refusal writes nothing.
    fun abilityExpected(case: AbilityCase): Json {
        val offered = catalog.ability(case.call)
        val code = if (offered == null || offered.agent == AgentRule.withheld || case.call in RunAbility.serverRun) AbilityRefusal.notOffered.code
            else case.expect["refused"]?.str() ?: return case.expect
        return Json.objectOf("refused" to Json.of(code), "writes" to Json.Arr(emptyList()))
    }

    @Test fun everySharedLocalRuleAndCodeIsCovered() {
        RuleBookCheck.check(book, GymRefusal, "gym/domain/values.json", paths.filter { it.endsWith("-actions.json") })
    }

    @Test fun ladderDirectlyRunsTheSharedCrossSurfaceContract() {
        val file = Contract.json("gym-ladder.json")
        for (item in file.member("weightCases").arr()) {
            val value = item.member("weight").num()
            assertEquals(item.member("labels").arr().map { it.str() }, WeightLadder.labels(value))
            for ((field, direction, big) in listOf(Triple("down", -1, false), Triple("downBig", -1, true), Triple("up", 1, false), Triple("upBig", 1, true)))
                assertEquals("$value · $field", item.member(field).num(), WeightLadder.bump(value, direction, big), 0.0)
        }
        for (item in file.member("roundCases").arr())
            assertEquals(item.member("rounded").num(), WeightLadder.round(item.member("value").num()), 0.0)
        for (item in file.member("repCases").arr()) {
            val value = item.member("reps").long().toInt()
            assertEquals(item.member("down").long().toInt(), WeightLadder.bumpReps(value, -1))
            assertEquals(item.member("up").long().toInt(), WeightLadder.bumpReps(value, 1))
        }
    }

    fun run(vector: Vector): Json {
        val input = vector.input["input"]
        return when (vector.file) {
            "gym/domain/values.json" -> if (vector.input["nonFinite"] == null) corpus.value(vector) else nonFiniteEntity(vector.input)
            "gym/domain/notes-actions.json" -> when (vector.input.member("action").str()) {
                "SaveNoteCall" -> corpus.decision(SaveNoteCall(Note.fromForm(input!!.member("note"))), vector, { it.json }, ::refusalForm)
                "MoveNote" -> corpus.decision(moveNote(Fields(input!!).ref("id", Note), Fields(input).optionalRef("below", Note)), vector, { Json.Null }, ::refusalForm)
                else -> error("unclaimed notes action")
            }
            "gym/domain/bodyweight-actions.json" -> when (vector.input.member("action").str()) {
                "SaveWeighIn" -> {
                    val blank = WeighIn(LocalDay.parse(input!!.member("day").str())!!)
                    corpus.save(WeighIn, GymRefusal, vector, blank,
                        { it.copy(kg = input["kg"]?.orNull()?.num()) },
                        { Json.objectOf("id" to blank.id.json, "fields" to Json.Obj(it.values.toList())) }, ::refusalForm)
                }
                "DeleteWeighIn" -> corpus.decision(deleteWeighIn(WeighIn(LocalDay.parse(input!!.member("day").str())!!).id), vector, { Json.Null }, ::refusalForm)
                else -> error("unclaimed bodyweight action")
            }
            "gym/rules/bodyweight.json" -> corpus.read(vector, WeighIn.scope) { bodyweightForm(Bodyweight(it), input) }
            "gym/rules/collation.json" -> Json.objectOf("result" to Json.objectOf("order" to Json.Arr(
                vector.input.member("names").arr().map { it.str() }.sortedWith(Collation.order).map(Json::of))))
            "gym/domain/routines-actions.json" -> routines(vector, input!!)
            "gym/domain/catalogue-actions.json" -> catalogue(vector, input!!)
            "gym/domain/preferences-actions.json" -> preferences(vector, input!!)
            "gym/domain/proposals-actions.json" -> proposals(vector, input!!)
            "gym/domain/training-actions.json" -> training(vector, input!!)
            "gym/domain/recovery-actions.json" -> recovery(vector, input!!)
            "gym/domain/coach-onboarding-actions.json" -> {
                val fields = Fields(input!!)
                val routines = input.member("routines").arr().map { value ->
                    val routine = Fields(value)
                    CoachRoutineImport(routine.ref("id", Routine), routine.string("name"), routine.list("entries", RoutineEntry))
                }
                val movements = input.member("movements").arr().map { value ->
                    val movement = Fields(value)
                    Exercise(movement.ref("id", Exercise), movement.string("name"), movement.string("pattern"),
                        movement.string("equipment"), movement.double("stepKg"), loadCount = movement.int("loadCount"))
                }
                corpus.decision(ImportCoachRoutineBatch(fields.string("replica"), fields.string("resultId"),
                    fields.string("fingerprint"), fields.string("receiptKey"), routines, movements), vector, { it.json }, ::refusalForm)
            }
            "gym/domain/training-reads.json" -> corpus.read(vector, Session.scope) { trainingReadsForm(vector, it) }
            "gym/domain/units.json" -> unitsForm(vector.input)
            "gym/domain/workout-plan-actions.json" -> workoutPlan(vector, input!!)
            "gym/domain/workout-proposals-actions.json" -> workoutProposals(vector, input!!)
            "gym/domain/coach-conversation-actions.json" -> coachConversation(vector, input!!)
            else -> error("unclaimed gym file ${vector.file}")
        }
    }

    fun nonFiniteEntity(input: Json): Json {
        val override = input.member("nonFinite")
        val weight = when (override.member("value").str()) {
            "NaN" -> Double.NaN; "Infinity" -> Double.POSITIVE_INFINITY; "-Infinity" -> Double.NEGATIVE_INFINITY
            else -> error("unknown non-finite number")
        }
        val path = override.member("path").str()
        fun <E : Writable<E>> checked(value: E, type: WritableType<E>): Json = try {
            val check = type.checks.single { it.field == path.substringBefore('.') }
            val checked = check.apply(value, moment(input))
            Json.objectOf("fields" to Json.Obj(Valid(checked, type, at = moment(input)).value.fields().toList()))
        } catch (violation: Violation) { Json.objectOf("violation" to violation.json) }
        return when (input.member("entity").str()) {
            "set" -> { require(path == "weightKg"); checked(TrainingSet.fromForm(input).copy(weightKg = weight), TrainingSet) }
            "routine" -> {
                require(path == "entries.0.sets.0.weightKg")
                val value = Routine.fromForm(input)
                val entry = value.entries.first()
                val target = entry.sets!!.first().copy(weightKg = weight)
                checked(value.copy(entries = listOf(entry.copy(sets = listOf(target) + entry.sets.drop(1))) + value.entries.drop(1)), Routine)
            }
            "proposal", "workoutProposal" -> {
                fun overridden(changes: List<RoutineChange>): List<RoutineChange> {
                    val change = changes.first()
                    val side = when (path) {
                        "changes.0.before.sets.0.weightKg" -> change.before!!
                        "changes.0.after.sets.0.weightKg" -> change.after!!
                        else -> error("unknown proposal numeric override")
                    }
                    val changed = side.copy(sets = listOf(side.sets!!.first().copy(weightKg = weight)) + side.sets.drop(1))
                    return listOf(if (path.contains(".before.")) change.copy(before = changed) else change.copy(after = changed)) + changes.drop(1)
                }
                if (input.member("entity").str() == "proposal") Proposal.fromForm(input).let { checked(it.copy(changes = overridden(it.changes)), Proposal) }
                else WorkoutProposal.fromForm(input).let { checked(it.copy(changes = overridden(it.changes)), WorkoutProposal) }
            }
            else -> error("unknown numeric override entity")
        }
    }

    fun routines(vector: Vector, input: Json): Json {
        return when (vector.input["action"]?.str()) {
            "SaveRoutine" -> {
                val value = Routine.fromForm(input.member("routine"))
                corpus.save(Routine, GymRefusal, vector, Routine(value.id), { value }, { it.form }, ::refusalForm)
            }
            "CreateRoutine" -> corpus.decision(saveRoutine(Routine.fromForm(input.member("routine"))), vector, { it.form }, ::refusalForm)
            "SaveRoutinePlan" -> {
                val movements = input.member("movements").arr().map { change ->
                    fun exercise(form: Json): Exercise {
                        val value = Exercise.fromForm(form)
                        val count = if (value.equipment == "dumbbell") form["loadCount"]?.long()?.toInt() ?: 2 else 1
                        return value.copy(loadCount = count)
                    }
                    RoutineMovementChange(change["base"]?.orNull()?.let(::exercise), exercise(change.member("current")))
                }
                val result = corpus.decision(SaveRoutinePlan(Routine.fromForm(input.member("base")),
                    Routine.fromForm(input.member("current")), input.member("isNew").bool(), movements), vector, { it.json }, ::refusalForm)
                val write = result["decision"]?.get("write")
                if (write == null) result
                else {
                    val gesture = Json.Obj((write.member("gesture").obj() + ("local" to Json.Arr(emptyList()))).toList())
                    Json.objectOf("decision" to Json.objectOf("write" to Json.Obj((write.obj() + ("gesture" to gesture)).toList())))
                }
            }
            "ReorderRoutines" -> corpus.decision(ReorderRoutines(input.member("order").arr().map { Id(RecordID(it), Routine) }), vector, { Json.Null }, ::refusalForm)
            "DeleteRoutine" -> corpus.decision(deleteRoutine(Id(RecordID(input.member("id")), Routine)), vector, { Json.Null }, ::refusalForm)
            null -> decoded {
                corpus.read(vector, Routine.scope) { read -> when (vector.input.member("read").str()) {
                    "Routines" -> Json.Arr(Routine.ordered(read.repository(Routine).all(ViewMode.drawn)).map { entityForm(it.id, it.fields()) })
                    "RoutineMetadata" -> {
                        val value = read.repository(Routine).find(Id(RecordID(input.member("id")), Routine), ViewMode.drawn)!!
                        Json.objectOf("revision" to nullable(value.revision), "createdEntries" to nullable(value.createdEntries),
                            "createdDoor" to nullable(value.createdDoor), "fields" to Json.Obj(value.fields().toList()))
                    }
                    "SessionPlan" -> PlanSnapshot.decode(input["plan"])?.json ?: Json.Null
                    else -> error("unclaimed routine read")
                } }
            }
            else -> error("unclaimed routine action")
        }
    }

    fun catalogue(vector: Vector, input: Json): Json = when (vector.input["action"]?.str()) {
        "CreateExercise" -> {
            val exercise = Exercise.fromForm(input.member("exercise"))
            val value = input["loadCount"]?.let { exercise.copy(loadCount = it.long().toInt()) } ?: exercise
            corpus.decision(CreateExercise(value), vector, { it.json }, ::refusalForm)
        }
        "EditExercise" -> {
            val form = input.member("base")
            val base = Exercise.fromForm(form).let { it.copy(loadCount = form["loadCount"]?.long()?.toInt() ?: it.loadCount) }
            corpus.decision(EditExercise(base, input.member("name").str(), input.member("equipment").str(),
                input.member("loadCount").long().toInt()), vector, { Json.objectOf("exercise" to exerciseForm(it), "loadCount" to Json.of(it.loadCount)) }, ::refusalForm)
        }
        "RenameExercise" -> corpus.decision(RenameExercise(Id(RecordID(input.member("id")), Exercise), input.member("name").str()), vector, { Json.Null }, ::refusalForm)
        null -> decoded { corpus.read(vector, Exercise.scope) { read -> when (vector.input.member("read").str()) {
            "SeedExercises" -> Json.Arr(SeedExercises.all.map(::exerciseForm))
            "Catalogue" -> {
                val catalogue = Catalogue(read)
                Json.Arr((input["id"]?.let { catalogue.find(Id(RecordID(it), Exercise))?.let(::listOf) ?: emptyList() }
                    ?: catalogue.search(input["query"]?.str() ?: "")).map(::exerciseForm))
            }
            "RenamedAliases" -> Json.Arr(ExerciseRules.renamedAliases(input.member("previous").str(), input.member("next").str(), input.member("aliases").arr().map { it.str() }).map(Json::of))
            "LoadingChoice" -> Json.of(ExerciseRules.loadingChoice(input.member("equipment").str(), input.member("loadCount").long().toInt()))
            "DefaultStepKg" -> Json.Obj(listOf("barbell", "dumbbell", "machine", "cable", "bodyweight", "kettlebell", "other").map { it to Json.of(ExerciseRules.defaultStepKg(it)) })
            else -> error("unclaimed catalogue read")
        } } }
        else -> error("unclaimed catalogue action")
    }

    fun preferences(vector: Vector, input: Json): Json = when (vector.input["action"]?.str()) {
        "SavePreferences" -> {
            val value = Preferences.fromForm(input.member("preferences"))
            corpus.save(Preferences, GymRefusal, vector, Preferences(), { value }, { it.form }, ::refusalForm)
        }
        null -> corpus.read(vector, Preferences.scope) { read -> when (vector.input.member("read").str()) {
            "Preferences" -> (read.repository(Preferences).find(Preferences().id, ViewMode.drawn) ?: Preferences()).let { entityForm(it.id, it.fields()) }
            "RestSettings" -> restSettings(read).let { Json.objectOf("seconds" to nullable(it.seconds), "sound" to Json.of(it.sound)) }
            else -> error("unclaimed preferences read")
        } }
        else -> error("unclaimed preferences action")
    }

    fun proposals(vector: Vector, input: Json): Json {
        val f = Fields(input)
        return when (vector.input.member("action").str()) {
            "ProposeRoutine" -> corpus.decision(ProposeRoutine(f.ref("id", Proposal), f.ref("routineId", Routine), f.string("name", ""),
                f.list("entries", RoutineEntry), f.string("summary", ""), f.bool("removing", false)), vector, { it.json }, ::refusalForm)
            "ApplyProposal" -> corpus.decision(ApplyProposal(f.ref("id", Proposal)), vector, { Json.Null }, ::refusalForm)
            "DismissProposal" -> corpus.decision(DismissProposal(f.ref("id", Proposal)), vector, { Json.Null }, ::refusalForm)
            "Diff" -> Json.objectOf("changes" to Json.Arr(ProposalRules.changesBetween(f.list("base", RoutineEntry), f.list("proposed", RoutineEntry)).map { it.json }))
            "ChangeCount" -> Json.objectOf("changeCount" to Json.of(Proposal.fromForm(input.member("proposal")).changeCount(Routine.fromForm(input.member("base")))))
            "ChangeBlocks" -> {
                val each = input["each"]?.arr()?.map { Id(it.str(), Exercise) }?.toSet() ?: emptySet()
                val diff = ProposalDiff(Proposal.fromForm(input.member("proposal")), input["routine"]?.let { Routine.fromForm(it) }, GymUnits.reading(input["units"]?.str()), each)
                Json.objectOf("unchanged" to Json.of(diff.unchanged), "blocks" to Json.Arr(diff.blocks.map { block ->
                    Json.objectOf("kind" to Json.of(block.kind.name), "exerciseId" to nullable(block.exerciseId?.record?.string), "fields" to Json.Arr(block.fields.map { field ->
                        Json.objectOf("label" to Json.of(field.label), "before" to nullable(field.before), "after" to nullable(field.after), "state" to Json.of(field.state.name))
                    }))
                }))
            }
            "Metadata" -> {
                val p = Proposal.fromForm(input)
                val provenance = when (p.door) {
                    "ask" -> Json.objectOf("door" to Json.of("ask"), "threadId" to nullable(p.threadId))
                    else -> Json.objectOf("door" to Json.of(p.door), "connection" to Json.of(p.connection), "agent" to Json.of(p.agent))
                }
                Json.objectOf("baseRevision" to nullable(p.baseRevision), "baseName" to nullable(p.baseName), "changeCount" to nullable(p.changeCount),
                    "state" to Json.of(p.state), "provenance" to provenance)
            }
            "RoutineCreation" -> Json.objectOf("snapshot" to (RoutineCreation.fromForm(input).snapshot ?: Json.Null))
            "StateRefusal", "OutOfDate" -> {
                val p = input["proposal"]?.orNull()?.let { Proposal.fromForm(it) }
                val r = input["routine"]?.orNull()?.let { Routine.fromForm(it) }
                val state = ProposalState(p, r, moment(vector.input), f.bool("routineVisible", true), input["confirmedRoutine"]?.let { Routine.fromForm(it) } ?: r)
                if (vector.input.member("action").str() == "OutOfDate") Json.objectOf("outOfDate" to Json.of(state.outOfDate))
                else Json.objectOf("refusal" to (state.refusal(Id("proposal1", Proposal), f.bool("applying"))?.let(::refusalForm) ?: Json.Null))
            }
            "ValidateProposal" -> try { Json.objectOf("fields" to Json.Obj(Valid(Proposal.fromForm(input), Proposal, at = moment(vector.input)).value.fields().toList())) }
                catch (violation: Violation) { Json.objectOf("violation" to violation.json) }
            else -> error("unclaimed proposal action")
        }
    }

    fun training(vector: Vector, input: Json): Json {
        val f = Fields(input)
        if (vector.input["read"] != null) return corpus.read(vector, Session.scope) { read ->
            when (vector.input.member("read").str()) {
                "TrainingLog" -> {
                    val log = TrainingLog(read)
                    val id = f.ref("sessionId", Session)
                    Json.objectOf("sessions" to Json.Arr(log.drawnSessions.map { entityForm(it.id, it.fields()) }),
                        "sets" to Json.Arr(log.sets(id).map { entityForm(it.id, it.fields() + (it.setNumber?.let { number -> mapOf("setNumber" to Json.of(number)) } ?: emptyMap())) }),
                        "open" to (log.open?.id?.json ?: Json.Null), "liveHint" to Json.of(log.liveHint), "volumeKg" to nullable(log.volumeKg(id)), "topE1rm" to nullable(log.topE1rm(id)))
                }
                "SessionRules" -> when (f.string("operation")) {
                    "drawn" -> SessionRules.drawn(Session.fromForm(input.member("session")), read.repository(TrainingSet).all(ViewMode.drawn), read.moment.now).let { entityForm(it.id, it.fields()) }
                    "crosses" -> Json.of(SessionRules.crosses(f.instant("startedAt"), f.instant("finishedAt"), Session.fromForm(input.member("session"))))
                    "canStartAt" -> Json.of(SessionRules.canStartAt(f.instant("startedAt"), read.moment.now))
                    "canFinishAt" -> Json.of(SessionRules.canFinishAt(Session.fromForm(input.member("session")), read.repository(TrainingSet).all(ViewMode.stored), f.instant("finishedAt")))
                    else -> error("unclaimed session rule")
                }
                "SetRules" -> nullable(SetRules.nextNumber(read.repository(TrainingSet).all(ViewMode.stored), f.ref("sessionId", Session), f.ref("exerciseId", Exercise)))
                else -> error("unclaimed training read")
            }
        }
        val name = vector.input.member("action").str()
        // `<Action>.recorded` is the action's replay of facts already recorded, never held to the load floor.
        fun <L, T> door(action: EntersLoads<L, T>): Action<L, T, GymRefusal> = if (name.endsWith(".recorded")) action.recorded else action
        return when (name.removeSuffix(".recorded")) {
            "StartSession" -> corpus.decision(StartSession(f.ref("id", Session), f.optionalRef("routineId", Routine), f.optionalInstant("startedAt")), vector, { it.json }, ::refusalForm)
            "FinishSession" -> corpus.decision(FinishSession(f.ref("id", Session), f.optionalInstant("finishedAt")), vector, { Json.Null }, ::refusalForm)
            "AppendSet" -> corpus.decision(door(AppendSet(TrainingSet.fromForm(input.member("set")))), vector, { it.json }, ::refusalForm)
            "CorrectSet" -> corpus.decision(door(CorrectSet(TrainingSet.fromForm(input.member("set")))), vector, { Json.Null }, ::refusalForm)
            "DiscardSession" -> corpus.decision(DiscardSession(f.ref("id", Session)), vector, { Json.Null }, ::refusalForm)
            "DeleteSet" -> corpus.decision(deleteSet(f.ref("id", TrainingSet)), vector, { Json.Null }, ::refusalForm)
            "ImportSession" -> {
                val sets = input.member("sets").arr().map { raw ->
                    val s = Fields(raw)
                    ImportedSet(s.ref("id", TrainingSet), s.ref("exerciseId", Exercise), s.double("weightKg"), s.int("reps"), s.instant("completedAt"),
                        s.optionalString("note"))
                }
                corpus.decision(door(ImportSession(f.ref("id", Session), f.instant("startedAt"), f.instant("finishedAt"), sets, f.optionalRef("routineId", Routine))), vector, { it.json }, ::refusalForm)
            }
            "CorrectSession" -> {
                val sets = input.member("sets").arr().map { raw ->
                    val s = Fields(raw)
                    CorrectedSet(s.ref("id", TrainingSet), s.ref("exerciseId", Exercise), raw.member("setNumber").long(), s.double("weightKg"), s.int("reps"), s.instant("completedAt"),
                        s.optionalString("note"))
                }
                corpus.decision(door(CorrectSession(f.ref("sessionId", Session), f.string("requestId"), f.instant("startedAt"), f.instant("finishedAt"), f.optionalString("routineName"), sets,
                    input["preserveOtherSets"] == Json.of(true))), vector, { Json.Null }, ::refusalForm)
            }
            else -> error("unclaimed training action")
        }
    }

    fun workoutPlan(vector: Vector, input: Json): Json {
        val f = Fields(input)
        if (vector.input["read"] != null) return corpus.read(vector, Session.scope) { read ->
            when (vector.input.member("read").str()) {
                "PlanChanges" -> PlanChanges.of(read, f.ref("sessionId", Session)).let { card ->
                    Json.objectOf("changes" to Json.Arr(card.changes.map { it.json }), "changeCount" to Json.of(card.changeCount), "offer" to Json.of(card.offer.name))
                }
                else -> trainingReadsForm(vector, read)
            }
        }
        return when (vector.input.member("action").str()) {
            "ReviseWorkoutPlan" -> corpus.decision(ReviseWorkoutPlan(f.ref("sessionId", Session), PlanSnapshot.decode(input["base"]),
                input.member("operations").arr().map(::planOperation)), vector, { Json.Null }, ::refusalForm)
            else -> error("unclaimed workout plan action")
        }
    }

    fun planOperation(json: Json): PlanOperation {
        val f = Fields(json)
        return when (f.string("op")) {
            "retarget" -> PlanOperation.Retarget(f.int("index"), f.int("set"), f.value("target", SetTarget))
            "add_set" -> PlanOperation.AddSet(f.int("index"))
            "remove_set" -> PlanOperation.RemoveSet(f.int("index"), f.int("set"))
            "swap" -> PlanOperation.Swap(f.int("index"), f.ref("exerciseId", Exercise))
            "add_movement" -> PlanOperation.AddMovement(f.ref("exerciseId", Exercise))
            "remove_movement" -> PlanOperation.RemoveMovement(f.int("index"))
            "set_rest" -> PlanOperation.SetRest(f.int("index"), f.optionalInt("restSeconds"))
            else -> error("unknown plan operation")
        }
    }

    fun workoutProposals(vector: Vector, input: Json): Json {
        val f = Fields(input)
        if (vector.input["read"] != null) return corpus.read(vector, WorkoutProposal.scope) { read ->
            when (vector.input.member("read").str()) {
                "WorkoutOutOfDate" -> Json.objectOf("outOfDate" to (WorkoutProposalState(read, f.ref("id", WorkoutProposal)).outOfDate?.json ?: Json.Null))
                else -> error("unclaimed workout proposal read")
            }
        }
        return when (vector.input.member("action").str()) {
            "ProposeWorkout" -> corpus.decision(ProposeWorkout(f.ref("id", WorkoutProposal), f.ref("sessionId", Session), f.list("entries", RoutineEntry),
                f.string("summary", "")), vector, { it.json }, ::refusalForm)
            "ApplyWorkoutProposal" -> corpus.decision(ApplyWorkoutProposal(f.ref("id", WorkoutProposal)), vector, { Json.Null }, ::refusalForm)
            "DismissWorkoutProposal" -> corpus.decision(DismissWorkoutProposal(f.ref("id", WorkoutProposal)), vector, { Json.Null }, ::refusalForm)
            else -> error("unclaimed workout proposal action")
        }
    }

    fun coachConversation(vector: Vector, input: Json): Json {
        val f = Fields(input)
        return when (vector.input.member("action").str()) {
            "OpenTurn" -> corpus.decision(OpenTurn(f.optionalRef("thread", CoachThread), f.string("question"), f.optionalList("pictures", Picture) ?: emptyList()), vector,
                { Json.objectOf("thread" to it.thread.json, "lifter" to it.lifter.json, "coach" to it.coach.json) }, ::refusalForm)
            "EndTurn" -> corpus.decision(EndTurn(f.ref("message", CoachMessage), MessageState.valueOf(f.string("state")), f.optionalString("text"), f.bool("truncated", false)), vector,
                { Json.Null }, ::refusalForm)
            "FailTurn" -> corpus.decision(FailTurn(f.ref("message", CoachMessage)), vector, { Json.Null }, ::refusalForm)
            "BeginRound" -> corpus.decision(BeginRound(f.ref("message", CoachMessage), f.string("callId"), f.int("bytesBefore")), vector, { Json.Null }, ::refusalForm)
            "StreamTurnText" -> corpus.decision(StreamTurnText(f.ref("message", CoachMessage), f.string("text")), vector, { Json.Null }, ::refusalForm)
            "RunAbility" -> {
                val call = Fields(input.member("call"))
                corpus.decision(RunAbility(AbilityRequest(CallKey(call.optionalString("round"), call.string("callId")), call.string("name"), input.member("call").member("input")), f.ref("message", CoachMessage),
                    Seat.valueOf(f.string("seat")), catalog, "https://windmill.works"), vector, ::abilityForm, ::refusalForm)
            }
            "RecordShareCall" -> {
                val call = Fields(input.member("call"))
                val answered = input.member("outcome")
                val outcome = answered["result"]?.let { AbilityOutcome.Result(it.jcs.encodeToByteArray()) }
                    ?: AbilityOutcome.Refused(AbilityRefusal.entries.single { it.code == answered.member("refused").str() })
                corpus.decision(RecordShareCall(AbilityRequest(CallKey(call.optionalString("round"), call.string("callId")), call.string("name"), input.member("call").member("input")),
                    f.ref("message", CoachMessage), outcome), vector, ::abilityForm, ::refusalForm)
            }
            "RecoverMark" -> corpus.decision(RecoverMark(), vector, { mark ->
                Json.objectOf("turnId" to (mark.turnId?.let(Json::of) ?: Json.Null), "callId" to (mark.callId?.let(Json::of) ?: Json.Null),
                    "textBytesBeforeRound" to Json.of(mark.textBytesBeforeRound)) }, ::refusalForm)
            "ForgetRunningTurn" -> corpus.decision(ForgetRunningTurn(f.ref("message", CoachMessage)), vector, { Json.Null }, ::refusalForm)
            "WithdrawTurn" -> corpus.decision(WithdrawTurn(OpenTurn.Turn(f.ref("thread", CoachThread), f.ref("lifter", CoachMessage), f.ref("coach", CoachMessage))), vector,
                { pictures -> Json.Arr(pictures.map(Json::of)) }, ::refusalForm)
            "DeleteConversation" -> corpus.decision(DeleteConversation(f.ref("thread", CoachThread)), vector, { pictures -> Json.Arr(pictures.map(Json::of)) }, ::refusalForm)
            "AbilityCall.recorded" -> {
                val message = CoachMessage.fromForm(input.member("message"))
                val recorded = message.recorded(AbilityCall.decode(input.member("call")))
                Json.objectOf("recorded" to (recorded?.json ?: Json.Null), "callsBytes" to Json.of(message.copy(calls = message.calls + listOfNotNull(recorded)).callsBytes))
            }
            "ReadServed.week" -> Json.objectOf("week" to Json.of(ReadServed.week(f.instant("at"))))
            "CoachRules.held" -> CoachRules.Held(f.string("answer")).let { Json.objectOf("held" to Json.of(it.text), "truncated" to Json.of(it.truncated)) }
            else -> error("unclaimed coach conversation action")
        }
    }

    fun abilityForm(outcome: AbilityOutcome): Json = when (outcome) {
        is AbilityOutcome.Result -> Json.objectOf("result" to Json.parse(outcome.jcs), "sha256" to Json.of(outcome.sha256))
        is AbilityOutcome.Refused -> Json.objectOf("refused" to Json.of(outcome.code.code))
    }

    fun recovery(vector: Vector, input: Json): Json {
        val f = Fields(input)
        if (vector.input["read"] != null) return corpus.read(vector, Session.scope) { read ->
            val saved = SignedOutWorkout.read(read)
            val log = TrainingLog(read)
            val catalogue = Catalogue(read)
            val rows = WorkoutRecovery.review(saved, input["notices"]?.arr().orEmpty().map(::notice), log, catalogue)
            when (vector.input.member("read").str()) {
                "WorkoutRecovery" -> Json.Arr(rows.map { row ->
                    Json.objectOf("id" to row.id.json, "reason" to Json.of(row.reason.label), "retry" to Json.of(row.retry.name),
                        "noticeIds" to Json.Arr(row.noticeIds.map(Json::of)), "strandedSets" to Json.Arr(row.strandedSets.map { it.id.json }),
                        "refusal" to (row.refusal?.let(::refusalForm) ?: Json.Null), "canFix" to Json.of(row.canFix))
                })
                "owns" -> Json.of(saved.first { it.session.id == f.ref("id", Session) }.owns(notice(input.member("notice"))))
                "WorkoutFix" -> {
                    val id = f.ref("id", Session)
                    var fix = rows.firstOrNull { it.id == id }?.let { WorkoutFix(it) } ?: WorkoutFix(saved.first { it.session.id == id })
                    f.optionalInstant("startedAt")?.let { fix = fix.copy(startedAt = it) }
                    if (input["finishedAt"] != null) fix = fix.copy(finishedAt = f.optionalInstant("finishedAt"))
                    input["sets"]?.let { sets -> fix = fix.copy(sets = sets.arr().map { set ->
                        WorkoutFix.SetFix(TrainingSet.decode(Fields(TrainingSet.type, RecordID(set.member("id")), set.obj() - "id" + ("sessionId" to id.json))))
                    }) }
                    Json.objectOf("landed" to Json.of(fix.landed), "sets" to Json.Arr(fix.sets.map { it.id.json }),
                        "refusal" to (fix.refusal(log.moment, log.drawnSessions, catalogue)?.let(::refusalForm) ?: Json.Null))
                }
                else -> error("unclaimed recovery read")
            }
        }
        if (vector.input.member("action").str() == "ReissueWorkoutProposal") {
            val saved = input.member("proposal")
            return corpus.decision(ReissueWorkoutProposal(WorkoutProposal.decode(Fields(WorkoutProposal.type, RecordID(saved.member("id")), saved.obj() - "id"))),
                vector, { it.json }, ::refusalForm)
        }
        val id = f.ref("id", Session)
        val revised = input["revised"]?.let(SignedOutWorkout::decode)
        return when (vector.input.member("action").str()) {
            "AdoptWorkout" -> corpus.decision(AdoptWorkout(id, if (f.string("mode") == "keep") AdoptWorkout.Mode.keep else AdoptWorkout.Mode.restart, revised), vector, { Json.Null }, ::refusalForm)
            "RecoverStrandedSets" -> corpus.decision(RecoverStrandedSets(id,
                if (f.string("placement") == "intoWorkout") RecoverStrandedSets.Placement.intoWorkout else RecoverStrandedSets.Placement.separately, revised), vector, { Json.Null }, ::refusalForm)
            "DiscardSignedOutWorkout" -> corpus.decision(DiscardSignedOutWorkout(id), vector, { Json.Null }, ::refusalForm)
            else -> error("unclaimed recovery action")
        }
    }
}

// The kit corpus's notice form, `{id, scope, code, detail?, content: {d, cmd?, dependents?}, at, dismissed?}`.
fun notice(json: Json): DomainNotice<GymRefusal> {
    fun content(json: Json): NoticeContent = NoticeContent(json["d"]?.arr().orEmpty().map { Delta(it) }, json["cmd"]?.let { Command(it) },
        json["dependents"]?.arr().orEmpty().map { content(it) })
    val notice = Notice(json.member("id").str(), "gym", ScopeRef(json.member("scope").str()), RefusalCode(json.member("code").str()), json["detail"],
        content(json.member("content")), json["at"]?.long() ?: 0, json["dismissed"]?.bool() ?: false)
    return DomainNotice(notice, SyncSchema.registry, GymRefusal)
}

fun nullable(value: Number?): Json = value?.let(Json::of) ?: Json.Null
fun nullable(value: String?): Json = value?.let(Json::of) ?: Json.Null
fun <E : Entity<E>> entityForm(id: Id<E>, fields: Map<String, Json>): Json = Json.objectOf("id" to id.json, "fields" to Json.Obj(fields.toList()))
fun exerciseForm(value: Exercise): Json = Json.objectOf("id" to value.id.json, "fields" to Json.Obj(value.fields().toList()), "aliases" to Json.Arr(value.aliases.map(Json::of)))
fun decoded(body: () -> Json): Json = try { body() } catch (error: DecodeError) {
    Json.objectOf("decodeError" to Json.objectOf("type" to Json.of(error.type), "field" to Json.of(error.field), "reason" to Json.of(error.reason)))
}

fun refusalForm(value: GymRefusal): Json = when (value) {
    is GymRefusal.Invalid -> Json.objectOf("invalid" to value.violation.json)
    is GymRefusal.Stale -> Json.objectOf("stale" to Json.objectOf("subject" to value.subject.form, "path" to Json.of(value.path.name)))
    is GymRefusal.Gone -> Json.objectOf("gone" to Json.objectOf("subject" to value.subject.form, "path" to Json.of(value.path.name)))
    is GymRefusal.Taken -> Json.objectOf("taken" to Json.objectOf("subject" to value.subject.form, "path" to Json.of(value.path.name)))
    is GymRefusal.Future -> Json.objectOf("future" to Json.objectOf("subject" to value.subject.form, "path" to Json.of(value.path.name)))
    is GymRefusal.Full -> Json.objectOf("full" to Json.objectOf("type" to Json.of(value.type), "cap" to Json.of(value.cap), "path" to Json.of(value.path.name)))
    is GymRefusal.Other -> Json.objectOf("other" to value.refused.form)
    is GymRefusal.SessionFinished -> Json.objectOf("sessionFinished" to value.refused.form)
    is GymRefusal.SessionOpen -> Json.objectOf("sessionOpen" to value.refused.form)
    is GymRefusal.SessionOverlap -> Json.objectOf("sessionOverlap" to value.refused.form)
    is GymRefusal.PayloadConflict -> Json.objectOf("payloadConflict" to value.refused.form)
    is GymRefusal.UnknownExercise -> Json.objectOf("unknownExercise" to value.refused.form)
    is GymRefusal.BadInstant -> Json.objectOf("badInstant" to value.refused.form)
    is GymRefusal.ProposalSettled -> Json.objectOf("proposalSettled" to value.refused.form)
    is GymRefusal.ProposalSuperseded -> Json.objectOf("proposalSuperseded" to value.refused.form)
    is GymRefusal.PlanLogged -> Json.objectOf("planLogged" to value.refused.form)
}

fun bodyweightForm(value: Bodyweight, input: Json?): Json {
    fun entry(item: Bodyweight.Entry) = Json.objectOf("day" to Json.of(item.day.text), "kg" to Json.of(item.kg))
    fun chart(window: Bodyweight.Window): Json {
        val drawn = value.chart(window)
        return Json.objectOf("dots" to Json.Arr(drawn.dots.map(::entry)), "gaps" to Json.Arr(drawn.gaps.map {
            Json.objectOf("after" to Json.of(it.after.text), "before" to Json.of(it.before.text))
        }))
    }
    return Json.objectOf("stance" to Json.of(value.stance.name), "today" to Json.of(value.today.text), "reading" to (value.reading?.let {
        Json.objectOf("entry" to entry(it.entry), "daysAgo" to Json.of(it.daysAgo))
    } ?: Json.Null), "recent" to chart(Bodyweight.Window.recent), "all" to chart(Bodyweight.Window.all),
        "list" to Json.Arr(value.entries(input?.get("from")?.orNull()?.str()?.let(LocalDay::parse), input?.get("to")?.orNull()?.str()?.let(LocalDay::parse)).map(::entry)))
}
