package works.windmill.gym.store

import works.windmill.platform.i18n.Words
import works.windmill.gym.R
import androidx.annotation.StringRes
import java.time.Instant as JavaInstant
import java.time.ZoneId
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.CopyableThreadContextElement
import kotlinx.coroutines.DelicateCoroutinesApi
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import java.util.concurrent.ConcurrentHashMap
import works.windmill.domain.kit.*
import works.windmill.gym.coach.onboarding.CoachRoutineImports
import works.windmill.gym.domain.sync.*
import works.windmill.gym.domain.sync.Exercise as EngineExercise
import works.windmill.gym.domain.sync.LastSet as EngineLastSet
import works.windmill.gym.domain.sync.Note as EngineNote
import works.windmill.gym.domain.sync.Proposal as EngineProposal
import works.windmill.gym.domain.sync.ProposalState as EngineProposalState
import works.windmill.gym.domain.sync.Routine as EngineRoutine
import works.windmill.gym.domain.sync.RoutineEntry as EngineEntry
import works.windmill.gym.domain.sync.Session as EngineSession
import works.windmill.gym.domain.sync.SetTarget as EngineTarget
import works.windmill.gym.domain.sync.TrainingSet as EngineSet
import works.windmill.gym.domain.sync.WeighIn as EngineWeighIn
import works.windmill.gym.domain.sync.WorkoutProposal as EngineWorkoutProposal
import works.windmill.gym.presentation.*
import works.windmill.gym.presentation.Bodyweight
import works.windmill.gym.presentation.Exercise
import works.windmill.gym.presentation.LastSet
import works.windmill.gym.presentation.Note
import works.windmill.gym.presentation.PersonalRecord
import works.windmill.gym.presentation.PlanSnapshot
import works.windmill.gym.presentation.Proposal
import works.windmill.gym.presentation.Stale
import works.windmill.gym.presentation.ProposalState
import works.windmill.gym.presentation.Routine
import works.windmill.gym.presentation.Session
import works.windmill.gym.presentation.SetTarget
import works.windmill.gym.presentation.StatsProgress
import works.windmill.gym.presentation.TargetEntry
import works.windmill.gym.presentation.TrainingSet
import works.windmill.gym.presentation.WeighIn
import works.windmill.platform.net.WindmillApiException
import works.windmill.platform.net.WindmillJson
import works.windmill.platform.telemetry.Telemetry
import works.windmill.sync.api.ActiveBinding
import works.windmill.sync.api.CommitContext
import works.windmill.sync.api.CommitOutcome
import works.windmill.sync.api.CommitReceipt
import works.windmill.sync.api.DeviceWrite
import works.windmill.sync.api.Gesture
import works.windmill.sync.api.IntentResultDeviceWrites
import works.windmill.sync.api.Replica
import works.windmill.sync.api.ActContext
import works.windmill.sync.api.ActRequest
import works.windmill.sync.api.ActCommitOutcome
import works.windmill.sync.api.InverseResult
import works.windmill.sync.api.UndoSegment
import works.windmill.sync.api.ScopeReader
import works.windmill.sync.api.Record
import works.windmill.sync.api.ViewMode
import works.windmill.sync.core.*
import works.windmill.sync.engine.DeviceHooks
import works.windmill.sync.engine.Engine
import works.windmill.sync.schema.Gym

private val <E : Entity<E>> Id<E>.text: String get() = record.string ?: error("gym-string-identity")

// The rows the open workout's controls keep on this phone, each keyed by its session: the movements in their order, the one in hand, and
// the controls' own state.
internal enum class ControlsRow(private val kind: String) {
    order("movementOrder"), movement("movement"), workout("rack");
    fun key(session: String) = "$kind:$session"
}

// The seat a turn holds to: its replica, and whether that replica is anonymous, since a sign-in can rebind it under the same id.
data class ReplicaPin(val replica: String, val anonymous: Boolean)

class EngineTraining(val engine: Engine, private val releaseIntent: (String) -> Boolean = engine::release,
    private val writeAuthority: () -> Boolean = { true }, private val telemetry: Telemetry = Telemetry.None) {
    companion object {
        val intentResultWrites: IntentResultDeviceWrites = { intent, result, epoch, gestureId, values ->
            WorkoutImports.intentResultWrites(intent, result, epoch, gestureId, values) +
                RemovalReceipts.intentResultWrites(intent, result, epoch, gestureId, values)
        }
        // What gym does to its own device rows as the engine applies the server's answers: a joined routine or movement renamed in the
        // coach-import receipts, and a joined session in the adoption journal and in the rows of the sets deleted from it (`rewriteValue`);
        // the workout controls this phone kept under the id a start minted moved to the workout the server joined it to (`renameKey`,
        // engine §7.7); the result writes above; and the rows holding unsaved work.
        val deviceHooks = DeviceHooks(
            rewriteValue = { product, key, value, type, from, to ->
                val deletedSet = if (product == "gym" && type == Gym.Types.session && key.startsWith("rack:deletedSet") && value["sessionId"] == from.json)
                    value.with("sessionId" to to.json) else value
                CoachRoutineImports.rewriteDeviceValue(product, key, WorkoutImports.rewriteDeviceValue(product, key, deletedSet, type, from, to), type, from, to)
            },
            renameKey = { product, key, type, from, to ->
                if (product != "gym" || type != Gym.Types.session) key
                else ControlsRow.entries.firstOrNull { it.key(from.json.str()) == key }?.key(to.json.str()) ?: key
            },
            intentResultWrites = intentResultWrites, pendingWork = WorkoutImports.pendingDeviceWork)
    }
    private data class ParsedLog(val replica: String, val revision: Long, val at: Long, val until: Long,
        val details: List<SessionDetail>, val openId: String?, val lastTrainedAt: Map<String, Long>,
        val staleSessions: Set<String>, val pendingSetIds: Set<String>)
    private var parsedLog: ParsedLog? = null
    // The kinds of record a read met one of that this build cannot decode. That record costs itself alone, and the seat says so once.
    private val undecodedKinds = ConcurrentHashMap.newKeySet<String>()
    internal val undecoded: Set<String> get() = undecodedKinds
    private val removalReceipts = RemovalReceipts(engine, writeAuthority)
    fun removalReceipts(): Map<String, Proposal> = removalReceipts.confirmed()
    fun removalProposals(): Map<String, Proposal> = removalReceipts.proposals()
    fun removalPending(id: String): Boolean = removalReceipts.pending(id)
    fun removalReceiptShown(proposal: Proposal, replica: String) = removalReceipts.shown(proposal, replica)
    // What keeps the selected replica's gym work from the log, as the engine observes it: a paused session; no network, or a last push that got no answer the engine could read; or a last push the log answered with a 5xx. An upgrade the server requires, or another failure it answered, names no blocker here.
    val deliveryBlocker: Blocker? get() {
        val status = engine.status.state.value
        val gym = ScopeRef.product("gym")
        return when {
            status.authPaused -> Blocker.SignInLapsed
            !status.online || gym in status.unansweredPushes -> Blocker.Offline
            status.upgradeRequired -> null
            gym in status.unavailablePushes -> Blocker.LogFailed
            else -> null
        }
    }
    private val zone = Zone { at ->
        ZoneId.systemDefault().rules.getOffset(JavaInstant.ofEpochMilli(at.ms)).totalSeconds
    }
    private fun requireWriteAuthority() {
        if (!writeAuthority()) throw TrainingRefused.accountChanged()
    }
    private val writable = object : Replica by engine {
        override fun <T> commit(scope: ScopeRef, planned: ActiveBinding?, body: (CommitContext) -> Pair<Gesture?, T>): Pair<CommitOutcome?, T> =
            engine.commit(scope, planned) { context -> requireWriteAuthority(); body(context) }
        override fun <T> commitAct(prepare: (ActContext) -> Pair<ActRequest?, T>, segment: (T, Int, CommitContext) -> Gesture, planned: ActiveBinding?): Pair<ActCommitOutcome?, T> =
            engine.commitAct({ context -> requireWriteAuthority(); prepare(context) }, segment, planned)
        override fun cancelHeld(gestureId: String): Boolean {
            requireWriteAuthority()
            return engine.cancelHeld(gestureId)
        }
        override fun requestInverse(actId: String, slots: List<UndoSegment>?): InverseResult {
            requireWriteAuthority()
            return engine.requestInverse(actId, slots)
        }
        override fun releaseReversibleAct(actId: String): Boolean {
            requireWriteAuthority()
            return engine.releaseReversibleAct(actId)
        }
    }
    private fun requireSeat(pin: ReplicaPin, reader: ScopeReader) {
        if (engine.activeReplica() != pin.replica || engine.signInAsking() || reader.isAnonymous != pin.anonymous) throw TrainingRefused.accountChanged()
    }
    // A turn's door: `writable`'s one rule, and the seat the turn opened under alone. Reads hold to it too, or an account's records would leave under the seat before it. A sign-in waiting on its decision closes it, since what the decision counted must hold still.
    private fun pinnedTo(pin: ReplicaPin) = object : Replica by writable {
        override fun <T> commit(scope: ScopeRef, planned: ActiveBinding?, body: (CommitContext) -> Pair<Gesture?, T>): Pair<CommitOutcome?, T> =
            writable.commit(scope, planned) { context -> requireSeat(pin, context); body(context) }
        override fun <T> commitAct(prepare: (ActContext) -> Pair<ActRequest?, T>, segment: (T, Int, CommitContext) -> Gesture, planned: ActiveBinding?): Pair<ActCommitOutcome?, T> =
            writable.commitAct({ context ->
                if (engine.activeReplica() != pin.replica || engine.signInAsking() || context.isAnonymous != pin.anonymous) throw TrainingRefused.accountChanged()
                prepare(context)
            }, segment, planned)
        override fun <T> read(scope: ScopeRef, body: (ScopeReader) -> T): T =
            writable.read(scope) { reader -> requireSeat(pin, reader); body(reader) }
    }
    // The seat in hand, for a turn to hold to.
    fun pin() = ReplicaPin(engine.activeReplica(), anonymous)
    // Whether the seat in hand may write now. It reads past the engine's lock, so Main may ask it.
    val mayWrite: Boolean get() = writeAuthority() && !engine.signInAsking()
    // Whether `pinnedOn` would let a turn through now: asking first keeps a refused commit, which the engine files as a fault, for the race.
    fun mayWriteOn(pin: ReplicaPin): Boolean = mayWrite && engine.activeReplica() == pin.replica && anonymous == pin.anonymous
    suspend fun <T> pinnedOn(pin: ReplicaPin, body: (ActionRunner) -> T): T = writing(pinnedTo(pin), body)
    // A held removal lasts the window the room asked for; every other gesture keeps the engine's own.
    internal fun holding(holdMs: Long) = object : Replica by writable {
        override fun <T> commit(scope: ScopeRef, planned: ActiveBinding?, body: (CommitContext) -> Pair<Gesture?, T>): Pair<CommitOutcome?, T> =
            writable.commit(scope, planned) { context -> body(context).also { (gesture, _) -> gesture?.holdMs = holdMs } }
        override fun <T> commitAct(prepare: (ActContext) -> Pair<ActRequest?, T>, segment: (T, Int, CommitContext) -> Gesture, planned: ActiveBinding?): Pair<ActCommitOutcome?, T> =
            writable.commitAct({ context -> prepare(context).let { (request, value) -> request?.copy(holdMs = holdMs) to value } }, segment, planned)
    }
    private val reader = ActionRunner(engine, engine.registry, zone, object : ActionContext { override var insideRun = false })
    val imports = WorkoutImports(engine, writeAuthority)
    val anonymous: Boolean get() = read { it.isAnonymous }
    val firstPullComplete: Boolean get() = read { it.firstPullComplete() }
    // The account's sequence this phone holds every change up to; null while it is behind.
    val caughtUpTo: Long? get() = read { it.checkpoint().cleanSeq }
    val notesReady: Boolean get() = anonymous || firstPullComplete
    val planUnreadable: Boolean get() = read { reader ->
        reader.repository(EngineSession).all(ViewMode.stored).any { it.planUnreadable } ||
            reader.repository(EngineSession).all(ViewMode.drawn).any { it.planUnreadable }
    }

    private fun <T> read(body: (Reader) -> T): T = reader.read(EngineSession.scope, body)
    private fun <E : Entity<E>> decoded(type: EntityType<E>, record: Record): E? = try {
        type.decode(Fields(record))
    } catch (_: DecodeError) {
        undecodedKinds += type.type
        null
    } catch (_: JsonError) {
        undecodedKinds += type.type
        null
    }
    private fun <E : Entity<E>> Reader.readable(type: EntityType<E>): List<E> =
        Repository.ordered(type, source.drawn(type.type).filter { it.isVisible }).mapNotNull { decoded(type, it) }
    // Coach's read models over the same scope, for the seat's guarded read.
    fun <T> reading(body: (Reader) -> T): T = read(body)
    private suspend fun <T> writing(replica: Replica = writable, body: (ActionRunner) -> T): T = withGymActionContext { context ->
        check(!context.insideRun) { "a run cannot enter inside a run" }
        body(ActionRunner(replica, engine.registry, zone, context))
    }
    private suspend fun <L, T> apply(action: Decider<L, T, GymRefusal>): T =
        writing { runner -> runner.execute(action) }
    private fun <L, T> ActionRunner.execute(action: Decider<L, T, GymRefusal>): T {
        val wrapped = object : Action<L, T, GymRefusal> {
            override val scope = action.scope
            override val refusals = action.refusals
            override fun load(read: Reader) = action.load(read)
            override fun decide(loaded: L, ids: IDSource) = action.decide(loaded, ids)
        }
        return when (val outcome = run(wrapped)) {
            is Outcome.Committed -> outcome.result
            is Outcome.Unchanged -> outcome.result
            is Outcome.Refused -> throw refusal(outcome.refusal)
        }
    }
    fun catalogue(): List<Exercise> = read { reader ->
        val aliases = reader.device("rack:aliases0")?.obj().orEmpty()
        val formerNames = reader.device(Catalogue.formerNamesKey)?.obj().orEmpty()
        Catalogue(reader).exercises.map { value -> value.ui().let { exercise ->
            val phone = aliases[exercise.id]?.arr()?.map(Json::str).orEmpty()
            val pending = reader.repository(EngineExercise).record(value.id, ViewMode.drawn)?.isPending == true ||
                reader.repository(ExerciseName).record(Id(value.id.record, ExerciseName), ViewMode.drawn)?.isPending == true
            val currentOverlay = formerNames[exercise.id]?.member("name")?.str() == exercise.name
            val ordered = if (pending && !currentOverlay) phone + exercise.aliases else exercise.aliases + phone
            exercise.copy(aliases = ordered.filter { it != exercise.name }.distinct().take(5))
        } }
    }.sortedWith { a, b -> compareBytes(a.pattern, b.pattern).takeIf { it != 0 }
        ?: compareBytes(a.name, b.name).takeIf { it != 0 } ?: compareBytes(a.id, b.id) }
    suspend fun createExercise(write: ExerciseWrite, expectedReplica: String = engine.activeReplica(),
        expectedAnonymous: Boolean = anonymous, expectedSession: String? = null): Exercise {
        val value = EngineExercise(Id(write.id, EngineExercise), write.name, write.pattern, write.equipment,
            write.stepKg ?: ExerciseRules.defaultStepKg(write.equipment),
            loadCount = write.loadCount ?: ExerciseRules.defaultLoadCount(write.equipment, write.id))
        val action = CreateExercise(value)
        val accepted = apply(object : Action<Pair<EngineExercise?, Moment>?, EngineExercise?, GymRefusal> {
            override val scope = action.scope
            override val refusals = action.refusals
            override fun load(read: Reader): Pair<EngineExercise?, Moment>? {
                if (engine.activeReplica() != expectedReplica || read.isAnonymous != expectedAnonymous) return null
                if (expectedSession != null && TrainingLog(read).open?.id?.text != expectedSession) return null
                return Catalogue(read).find(value.id) to read.moment
            }
            override fun decide(loaded: Pair<EngineExercise?, Moment>?, ids: IDSource): Decision<EngineExercise?, GymRefusal> {
                if (loaded == null) return Decision.Unchanged(null)
                val canonical = Valid(value, EngineExercise, at = loaded.second).value
                loaded.first?.let { return Decision.Unchanged(it) }
                return when (val decision = action.decide(loaded.second, ids)) {
                    is Decision.Write -> Decision.Write(decision.plan, canonical)
                    is Decision.Unchanged -> Decision.Unchanged(canonical)
                    is Decision.Refuse -> decision
                }
            }
        })
        return accepted?.ui() ?: throw TrainingRefused("account-changed", Words.Message(R.string.gym_store_workout_changed))
    }
    suspend fun editExercise(exerciseId: String, name: String, equipment: String? = null, loadCount: Int? = null,
        base: Exercise? = null, expectedReplica: String = engine.activeReplica(), expectedAnonymous: Boolean = anonymous): Exercise {
        val opened = base ?: catalogue().firstOrNull { it.id == exerciseId }
            ?: throw missing(R.string.gym_store_movement_gone)
        require(opened.id == exerciseId)
        val value = EngineExercise(Id(exerciseId, EngineExercise), opened.name, opened.pattern, opened.equipment,
            opened.stepKg ?: ExerciseRules.defaultStepKg(opened.equipment), opened.aliases, opened.loadCount)
        val action = EditExercise(value, name, equipment ?: opened.equipment, loadCount ?: opened.loadCount)
        val accepted = apply(object : Action<EditExercise.Loaded?, EngineExercise?, GymRefusal> {
            override val scope = action.scope
            override val refusals = action.refusals
            override fun load(read: Reader): EditExercise.Loaded? {
                if (engine.activeReplica() != expectedReplica || read.isAnonymous != expectedAnonymous) return null
                return action.load(read)
            }
            override fun decide(loaded: EditExercise.Loaded?, ids: IDSource): Decision<EngineExercise?, GymRefusal> {
                if (loaded == null) return Decision.Unchanged(null)
                return when (val decision = action.decide(loaded, ids)) {
                    is Decision.Write -> Decision.Write(decision.plan, decision.result)
                    is Decision.Unchanged -> Decision.Unchanged(decision.result)
                    is Decision.Refuse -> decision
                }
            }
        })
        return accepted?.ui() ?: throw TrainingRefused.accountChanged()
    }
    suspend fun startSession(start: SessionStart, requireRoutine: Boolean = false): Session {
        val action = StartSession(Id(start.id, EngineSession), start.routineId?.let { Id(it, EngineRoutine) }, Instant(start.startedAt))
        val id = try {
            apply(object : Action<StartSession.Loaded, Id<EngineSession>, GymRefusal> {
                override val scope = action.scope
                override val refusals = action.refusals
                override fun load(read: Reader) = action.load(read)
                override fun decide(loaded: StartSession.Loaded, ids: IDSource): Decision<Id<EngineSession>, GymRefusal> {
                    val decision = action.decide(loaded, ids)
                    if (decision is Decision.Write && requireRoutine && loaded.routine == null)
                        return Decision.Refuse(GymRefusal.Gone(requireNotNull(action.routineId).ref, Refused.Path.predicted))
                    return decision
                }
            })
        } catch (refused: TrainingRefused) {
            if (refused.code != Gym.Codes.sessionOpen) throw refused
            throw TrainingRefused("session-already-open", Words.Message(R.string.gym_store_workout_already_open))
        }
        return writtenSession(id.text) ?: error("The engine does not hold the record it just wrote.")
    }
    suspend fun appendSet(sessionId: String, write: SetWrite): TrainingSet {
        val value = engineSet(sessionId, write)
        alreadyWritten(value)?.let { return it.ui() }
        apply(AppendSet(value))
        return storedSet(value.id)
    }
    private fun engineSet(sessionId: String, write: SetWrite) = EngineSet(Id(write.id, EngineSet), Id(sessionId, EngineSession),
        Id(write.exerciseId, EngineExercise), write.weightKg, write.reps, completedAt = Instant(write.completedAt))
    // A set id names one set: a redelivered append finds it written, and a different set under it is refused.
    private fun alreadyWritten(value: EngineSet): EngineSet? = read { it.repository(EngineSet).find(value.id, ViewMode.drawn) }?.also { existing ->
        if (existing.sessionId != value.sessionId || existing.exerciseId != value.exerciseId || existing.completedAt != value.completedAt)
            throw TrainingRefused("set-id-taken", Words.Message(R.string.gym_store_set_id_taken))
    }
    private fun storedSet(id: Id<EngineSet>): TrainingSet =
        read { it.repository(EngineSet).find(id, ViewMode.drawn) }?.ui() ?: error("The engine does not hold the record it just wrote.")
    suspend fun fixSet(sessionId: String, setId: String, fix: SetFix,
        expectedReplica: String = engine.activeReplica(), expectedAnonymous: Boolean = anonymous): TrainingSet {
        val accepted = apply(object : Action<TrainingState?, EngineSet?, GymRefusal> {
            override val scope = EngineSet.scope
            override val refusals = GymRefusal
            override fun load(read: Reader): TrainingState? {
                if (engine.activeReplica() != expectedReplica || read.isAnonymous != expectedAnonymous) return null
                return TrainingState(read)
            }
            override fun decide(loaded: TrainingState?, ids: IDSource): Decision<EngineSet?, GymRefusal> {
                if (loaded == null) return Decision.Unchanged(null)
                val old = loaded.drawnSets.firstOrNull { it.id.text == setId && it.sessionId.text == sessionId }
                    ?: return Decision.Refuse(GymRefusal.Gone(Id(setId, EngineSet).ref, Refused.Path.predicted))
                val next = old.copy(weightKg = fix.weightKg ?: old.weightKg, reps = fix.reps ?: old.reps, note = fix.note ?: old.note)
                return when (val decision = CorrectSet(next).decide(loaded, ids)) {
                    is Decision.Write -> {
                        val values = decision.plan.operations.single().values
                        val saved = EngineSet.decode(Fields(EngineSet.type, old.id.record, values)).copy(setNumber = old.setNumber)
                        Decision.Write(decision.plan, saved)
                    }
                    is Decision.Unchanged -> Decision.Unchanged(old)
                    is Decision.Refuse -> decision
                }
            }
        })
        return accepted?.ui() ?: throw TrainingRefused.accountChanged()
    }
    suspend fun deleteSet(sessionId: String, setId: String,
        expectedReplica: String = engine.activeReplica(), expectedAnonymous: Boolean = anonymous) {
        val id = Id(setId, EngineSet)
        val action = Remove(EngineSet, id, GymRefusal)
        remove(object : Action<EngineSet?, Unit, GymRefusal> {
            override val scope = action.scope
            override val refusals = action.refusals
            override fun load(read: Reader) = action.load(read)
            override fun decide(loaded: EngineSet?, ids: IDSource): Decision<Unit, GymRefusal> {
                if (loaded != null && loaded.sessionId.text != sessionId)
                    return Decision.Refuse(GymRefusal.Gone(id.ref, Refused.Path.predicted))
                return action.decide(loaded, ids).also { decision ->
                    if (decision is Decision.Write) decision.plan.device("rack:deletedSet${Sha256.hex(setId.toByteArray()).take(32)}", Json.objectOf(
                        "setId" to Json.of(setId), "sessionId" to Json.of(sessionId)))
                }
            }
        }, expectedReplica, expectedAnonymous)
    }
    suspend fun finishSession(sessionId: String, finishedAtMs: Long? = null): Session {
        reconcileImports()
        if (imports.hasUnsubmittedSets(sessionId)) throw TrainingUnanswered
        apply(FinishSession(Id(sessionId, EngineSession), finishedAtMs?.let(::Instant)))
        return writtenSession(sessionId) ?: throw missing(R.string.gym_store_workout_gone)
    }
    // The workout a write just recorded, read by its id and its own sets; the history is read only when the log draws no such workout and a retained import may answer for it.
    private fun writtenSession(id: String): Session? = read { reader ->
        val identity = Id(id, EngineSession)
        reader.repository(EngineSession).find(identity, ViewMode.drawn)?.let { session ->
            SessionRules.drawn(session, reader.repository(EngineSet).children(identity, "sessionId", ViewMode.drawn), reader.moment.now).ui()
        }
    } ?: session(id)?.session
    suspend fun discardSession(sessionId: String, expectedReplica: String = engine.activeReplica(),
        expectedAnonymous: Boolean = anonymous) {
        remove(DiscardSession(Id(sessionId, EngineSession)), expectedReplica, expectedAnonymous)
    }
    // Failed items remain local while other workouts adopt; an outer failure retains the anonymous replica.
    fun prepareAdoption(telemetry: Telemetry = Telemetry.None): Boolean {
        try {
            if (!anonymous) return true
            for (detail in details()) {
                val deleted = read { reader -> reader.devices("rack:deletedSet").values.filter { it["sessionId"] == Json.of(detail.session.id) }
                    .map { it.member("setId").str() } }
                imports.prepareForAdoption(SavedWorkout(detail.session, detail.sets, deleted))?.let { failure ->
                    telemetry.failure("gym.prepareAdoption", failure)
                }
            }
            return true
        } catch (failure: Exception) {
            telemetry.failure("gym.prepareAdoption", failure)
            return false
        }
    }
    fun openWorkout(): SessionDetail? = read {
        val history = details()
        val openId = requireNotNull(parsedLog).openId
        history.firstOrNull { it.session.id == openId }
    }
    fun details(): List<SessionDetail> = read { reader ->
        val replica = engine.activeReplica()
        val revision = engine.readRevision()
        val now = reader.moment.now.ms
        parsedLog?.takeIf { it.replica == replica && it.revision == revision && now >= it.at && now < it.until }
            ?.let { return@read it.details }
        val log = TrainingLog(reader)
        val heldStarts = if (reader.isAnonymous || reader.firstPullComplete()) emptyList() else imports.startSources()
        val drawn = log.drawnSessions.map { session ->
            val sets = log.sets(session.id).map { it.ui() }
            val held = heldStarts.firstOrNull { it.session.id == session.id.text }?.sets.orEmpty()
                .filter { reader.repository(EngineSet).record(Id(it.id, EngineSet), ViewMode.stored) == null }
            SessionDetail(session.ui(), (sets + held).distinctBy { it.id }.sortedWith(compareBy({ it.completedAtMs }, { it.id })))
        }
        val retained = imports.retainedWorkouts()
        val details = drawn + retained.filter { pending -> drawn.none { it.session.id == pending.session.id } }
            .map { SessionDetail(it.session, it.sets.filterNot { set -> set.id in it.deleted }) }
        val until = log.sessions.filter { it.isOpen }.map { SessionRules.lastActivity(it, log.sets).ms + SessionRules.staleAfterMs }
            .filter { it > now }.minOrNull() ?: Long.MAX_VALUE
        parsedLog = ParsedLog(replica, revision, now, until, details, log.open?.id?.text,
            log.drawnSessions.filter { it.routineId != null }.groupBy { it.routineId!!.text }
                .mapValues { (_, sessions) -> sessions.maxOf { it.startedAt.ms } },
            log.drawnSessions.filter { it.closedBy == "stale" }.mapTo(mutableSetOf()) { it.id.text },
            reader.source.drawn(EngineSet.type).filter { it.isVisible && (reader.isAnonymous || it.isPending) }
                .mapTo(mutableSetOf()) { it.id.toString() } +
                imports.operations().filter { it.entry.write != Owed.Delete }.map { it.entry.set.id } +
                retained.flatMap { row -> row.sets.filterNot { it.id in row.deleted }.map { it.id } })
        details
    }
    fun pendingSetIds(): Set<String> = read {
        details()
        requireNotNull(parsedLog).pendingSetIds
    }
    fun pendingSessionIds(): Set<String> = read { reader ->
        val sessions = reader.source.drawn(EngineSession.type).filter { it.isVisible && (reader.isAnonymous || it.isPending) }
            .mapTo(mutableSetOf()) { it.id.toString() }
        reader.source.drawn(EngineSet.type).filter { reader.isAnonymous || it.isPending }.mapNotNullTo(sessions) {
            (it.values["sessionId"] as? Json.Str)?.value
        }
        reader.devices("rack:deletedSet").values.filter { value ->
            reader.repository(EngineSet).record(RecordID(value.member("setId").str()), ViewMode.drawn)?.isPending == true
        }.mapTo(sessions) { it.member("sessionId").str() }
        sessions
    } + imports.operations().map { it.sessionId } + imports.retainedWorkouts().map { it.session.id }
    // The log newest first below the cursor: `limit` rows, or as many as reach down to `through`, the deepest row the reader holds, so a re-read covers every row it has walked.
    fun sessions(limit: Int, before: Long?, beforeId: String?, through: SessionSummary? = null): List<SessionSummary> = read {
        val history = details()
        if (!anonymous && !firstPullComplete && history.isEmpty()) throw TrainingUnanswered
        val catalog = catalogue()
        val names = catalog.associate { it.id to it.name }
        val newest = history.sortedWith(compareByDescending<SessionDetail> { it.session.startedAtMs }.thenByDescending { it.session.id })
            .filter { before == null || it.session.startedAtMs < before || it.session.startedAtMs == before && (beforeId == null || it.session.id < beforeId) }
        val reach = through?.let { deepest -> newest.count { it.session.startedAtMs > deepest.startedAtMs ||
            it.session.startedAtMs == deepest.startedAtMs && it.session.id >= deepest.id } } ?: 0
        newest.take(maxOf(limit, reach)).map { detail ->
                val stale = detail.session.id in parsedLog?.staleSessions.orEmpty()
                val summary = SessionSummary(detail.session, detail.sets, catalog)
                summary.copy(closedItself = stale, exercises = summary.exercises.map { names[it] ?: it })
            }
    }
    fun routineHistory(routineId: String): List<SessionSummary> = read {
        val catalog = catalogue()
        details().asSequence()
            .filter { !it.session.isOpen && it.session.routineId == routineId }
            .sortedWith(compareByDescending<SessionDetail> { it.session.startedAtMs }.thenByDescending { it.session.id })
            .take(20)
            .map { SessionSummary(it.session, it.sets, catalog) }
            .toList()
    }
    fun session(id: String): SessionDetail? = details().firstOrNull { it.session.id == id }
    fun restoredSession(id: String): SessionDetail? = read { reader ->
        session(id)?.let { return@read it }
        val record = reader.repository(EngineSession).record(Id(id, EngineSession), ViewMode.drawn)
        if (record?.isHeld == true) throw TrainingUnanswered
        if (imports.discardedWorkout(id)) return@read null
        if (!reader.isAnonymous && !reader.firstPullComplete() && record?.life?.isAlive != false) throw TrainingUnanswered
        null
    }
    // The shared review over the replica. A workout this phone holds that the replica does not draw yet has nothing to say: its record and comparison need the account's history.
    fun review(sessionId: String): Review = read { reader ->
        val review = SessionReview.of(Id(sessionId, EngineSession), TrainingLog(reader))
        if (review == null && session(sessionId) == null) throw missing(R.string.gym_store_workout_gone)
        review?.ui() ?: Review()
    }
    // The shared read, unread while the account's history is not all here and holds no workout of the movement.
    fun lastTime(exerciseId: String): LastTime = read { reader ->
        if (catalogue().none { it.id == exerciseId }) throw TrainingRefused("unknown-exercise", Words.Message(R.string.gym_store_movement_not_in_catalog))
        TrainingLog(reader).lastTime(Id(exerciseId, EngineExercise))
    }
    fun lastSets(): List<LastSet> = read { reader ->
        val known = EngineLastSet.all(TrainingLog(reader)).map { LastSet(it.exerciseId.text, it.weightKg, it.reps, it.at.ms) }
        if (!reader.isAnonymous && !reader.firstPullComplete() && known.isEmpty()) throw TrainingUnanswered
        known
    }
    fun program(): List<Routine> = read { reader ->
        details()
        val lastTrainedAt = requireNotNull(parsedLog).lastTrainedAt
        val log = lazy { TrainingLog(reader) }
        val decisions = reader.commands().filter { it.command.name in setOf(Gym.Commands.applyProposal, Gym.Commands.dismissProposal) }
            .mapNotNull { it.command.args["proposalId"]?.str() }.toSet()
        val proposals = reader.readable(EngineProposal).map { proposal ->
            if (proposal.id.text !in decisions) proposal else reader.confirmed(EngineProposal, proposal.id)
                ?.takeIf { it.isVisible }?.let { decoded(EngineProposal, it) } ?: proposal
        }
        val decisionRoutines = proposals.filter { it.id.text in decisions }.map { it.routineId }.toSet()
        val drawnRoutines = reader.repository(EngineRoutine).all(ViewMode.drawn)
        val drawnAndHeld = drawnRoutines + decisionRoutines.filter { id -> drawnRoutines.none { it.id == id } }.mapNotNull { id ->
            reader.confirmed(EngineRoutine, id)?.takeIf { it.isVisible }?.let { EngineRoutine.decode(Fields(it)) }
        }
        val served = drawnAndHeld.map { drawn ->
            val value = if (drawn.id !in decisionRoutines) drawn else reader.confirmed(EngineRoutine, drawn.id)
                ?.takeIf { it.isVisible }?.let { EngineRoutine.decode(Fields(it)) } ?: drawn
            value.ui(
            lastTrainedAt[value.id.text],
            proposals.filter { it.routineId == value.id && it.state == "pending" }.maxWithOrNull(compareBy<EngineProposal> { proposalCreatedAt(it, reader) }.thenBy { it.id.text })?.ui(reader, log)) }
        served.sortedWith(compareByDescending<Routine> { it.lastTrainedAtMs ?: Long.MIN_VALUE }.thenBy { it.position }.thenBy { it.id })
    }
    fun routine(id: String): Routine? = program().firstOrNull { it.id == id }
    suspend fun createRoutine(write: RoutineWrite): Routine {
        val value = write.engine(null)
        if (routine(write.id) == null) apply(saveRoutine(value))
        return routine(write.id) ?: error("The engine does not hold the record it just wrote.")
    }
    suspend fun replaceRoutine(id: String, write: RoutineWrite): Routine = writing { runner ->
        val old = read { it.repository(EngineRoutine).find(Id(id, EngineRoutine), ViewMode.drawn) }
        if (old == null) throw missing(R.string.gym_store_routine_gone)
        if (write.expectedRevision != null && old.revision != null && write.expectedRevision != old.revision)
            throw TrainingRefused("stale", Words.Message(R.string.gym_store_routine_changed))
        val draft = Draft.opening(old).edit { write.copy(id = id).engine(old) }
        when (val result = runner.save(draft, EngineRoutine, GymRefusal) {}) {
            is SaveResult.Refused -> throw refusal(result.refusal)
            is SaveResult.Failed -> throw result.error
            is SaveResult.Saved -> Unit
        }
        read { it.repository(EngineRoutine).find(Id(id, EngineRoutine), ViewMode.drawn) }!!.ui()
    }
    data class RoutinePlanSaved(val routine: Routine, val movements: List<Exercise>)
    private data class RoutinePlanLoad(val action: SaveRoutinePlan, val loaded: SaveRoutinePlan.Loaded,
        val edits: List<RoutineMovementChange>, val routineIdentityKnown: Boolean)

    suspend fun saveRoutinePlan(draft: RoutineDraft, expectedReplica: String, expectedAnonymous: Boolean): RoutinePlanSaved {
        val identity = draft.id ?: requireNotNull(draft.creationId)
        val write = RoutineWrite(identity, draft.name, draft.position, draft.write)
        val base = (draft.original ?: write).engine(null)
        val current = write.engine(base)
        val result = apply(object : Action<RoutinePlanLoad?, RoutinePlanSaved?, GymRefusal> {
            override val scope = EngineRoutine.scope
            override val refusals = GymRefusal
            override fun load(read: Reader): RoutinePlanLoad? {
                if (engine.activeReplica() != expectedReplica || read.isAnonymous != expectedAnonymous) return null
                val catalogue = Catalogue(read)
                val edits = draft.entries.map { entry ->
                    val staged = draft.movements.firstOrNull { it.current.id == entry.exerciseId }
                    val existing = catalogue.find(Id(entry.exerciseId, EngineExercise))
                    if (staged == null) {
                        val nextTargets = current.entries.first { it.exerciseId.text == entry.exerciseId }.sets
                        val openingTargets = draft.original?.entries?.firstOrNull { it.exerciseId == entry.exerciseId }?.sets
                            ?.takeIf { it.isNotEmpty() }?.map { EngineTarget(it.reps, it.weightKg) }
                        if (nextTargets != openingTargets)
                            throw TrainingRefused("stale", Words.Message(R.string.gym_store_routine_review_targets))
                        val value = existing ?: throw missing(R.string.gym_store_movement_gone)
                        RoutineMovementChange(value, value)
                    } else RoutineMovementChange(staged.base?.engine(), staged.current.engine())
                }
                val action = SaveRoutinePlan(base, current, draft.id == null, edits)
                return RoutinePlanLoad(action, action.load(read), edits,
                    read.repository(EngineRoutine).record(current.id, ViewMode.stored) != null)
            }
            override fun decide(loaded: RoutinePlanLoad?, ids: IDSource): Decision<RoutinePlanSaved?, GymRefusal> {
                if (loaded == null) return Decision.Unchanged(null)
                val normalized = Valid(current, EngineRoutine, at = loaded.loaded.moment).value
                val standing = loaded.loaded.routine
                val normalizedEdits = loaded.edits.map { it.copy(current = Valid(it.current, EngineExercise, at = loaded.loaded.moment).value) }
                if (draft.id == null && loaded.routineIdentityKnown && standing == null)
                    return Decision.Refuse(GymRefusal.of(Refused(RefusalCode.unknownRecord, current.id.ref, path = Refused.Path.predicted)))
                val action = if (draft.id == null && standing != null) {
                    val sameMovements = normalizedEdits.all { edit ->
                        val stored = loaded.loaded.catalogue.find(edit.current.id) ?: return@all false
                        val next = edit.current
                        val before = edit.base
                        if (before == null) stored.fields() == next.fields() && stored.loadCount == next.loadCount
                        else (next.name == before.name || next.name == stored.name) &&
                            (next.equipment == before.equipment || next.equipment == stored.equipment) &&
                            (next.loadCount == before.loadCount || next.loadCount == stored.loadCount)
                    }
                    if (standing.fields() != normalized.fields() || !sameMovements)
                        throw TrainingRefused("id-taken", Words.Message(R.string.gym_store_routine_save_differs))
                    SaveRoutinePlan(current, current, false, normalizedEdits.map { edit ->
                        if (edit.base == null) edit.copy(base = loaded.loaded.catalogue.find(edit.current.id)) else edit
                    })
                } else loaded.action
                val decision = action.decide(loaded.loaded, ids)
                if (decision is Decision.Refuse) return decision
                val accepted = if (standing == null) normalized else standing.copy(
                    name = if (current.name != base.name) normalized.name else standing.name,
                    position = if (current.position != base.position) normalized.position else standing.position,
                    entries = if (current.entries != base.entries) normalized.entries else standing.entries,
                )
                val movements = normalizedEdits.map { edit ->
                    val next = edit.current
                    val stored = loaded.loaded.catalogue.find(next.id)
                    val before = edit.base
                    if (stored == null) next.ui() else if (before == null) stored.ui() else {
                        val name = if (next.name != before.name) next.name else stored.name
                        stored.copy(name = name,
                            equipment = if (next.equipment != before.equipment) next.equipment else stored.equipment,
                            loadCount = if (next.loadCount != before.loadCount) next.loadCount else stored.loadCount,
                            aliases = if (name != stored.name) ExerciseRules.renamedAliases(stored.name, name, stored.aliases) else stored.aliases,
                        ).ui()
                    }
                }
                val saved = RoutinePlanSaved(accepted.ui(), movements)
                return when (decision) {
                    is Decision.Write -> Decision.Write(decision.plan, saved)
                    is Decision.Unchanged -> Decision.Unchanged(saved)
                    is Decision.Refuse -> error("a refused routine plan has no accepted snapshot")
                }
            }
        })
        return result ?: throw TrainingRefused.accountChanged()
    }

    private fun Exercise.engine() = EngineExercise(Id(id, EngineExercise), name, pattern, equipment,
        stepKg ?: ExerciseRules.defaultStepKg(equipment), aliases, loadCount)

    suspend fun deleteRoutine(id: String, expectedReplica: String = engine.activeReplica(), expectedAnonymous: Boolean = anonymous) {
        remove(deleteRoutine(Id(id, EngineRoutine)), expectedReplica, expectedAnonymous)
    }
    fun proposal(id: String): Proposal? = read { reader ->
        val identity = Id(id, EngineProposal)
        val queued = reader.commands().any { it.command.name in setOf(Gym.Commands.applyProposal, Gym.Commands.dismissProposal) && it.command.args["proposalId"] == identity.json }
        if (queued) reader.confirmed(EngineProposal, identity)?.takeIf { it.isVisible }?.let { EngineProposal.decode(Fields(it)).ui(reader) }
        else reader.repository(EngineProposal).find(identity, ViewMode.drawn)?.ui(reader)
    } ?: removalReceipts.proposals()[id]?.takeIf { it.isPending }
    // Whether this phone holds any row of the proposal, alive or dead.
    fun proposalRecorded(id: String): Boolean = read { reader ->
        reader.repository(EngineProposal).record(Id(id, EngineProposal), ViewMode.drawn) != null || reader.repository(EngineWorkoutProposal).record(Id(id, EngineWorkoutProposal), ViewMode.drawn) != null
    }
    // The proposals the log would refuse to apply, decided against the routine as the engine holds and confirms it.
    fun outOfDateProposals(): Set<String> = read { reader ->
        reader.readable(EngineProposal).filter { EngineProposalState(reader, it.id).outOfDate }.mapTo(mutableSetOf()) { it.id.text }
    }
    // A proposal is decided against the log, so it asks an account: a phone signed out reads the door it has never used, and a session that lapsed the one it has.
    private fun requireDecidingSeat() {
        if (anonymous) throw TrainingRefused("sign-in", Words.Message(R.string.gym_proposal_sign_in_to_review))
        if (engine.status.state.value.authPaused) throw TrainingRefused("sign-in", Words.Message(R.string.gym_store_proposal_sign_in_again))
    }
    suspend fun applyProposal(id: String) = decideProposal(id, applying = true)
    suspend fun dismissProposal(id: String) = decideProposal(id, applying = false)
    private suspend fun decideProposal(id: String, applying: Boolean): ProposalDecision {
        val replica = engine.activeReplica()
        val status = engine.status.state.value
        requireDecidingSeat()
        if (applying) removalReceipts.result(id, replica)?.let { return ProposalDecision(it) }
        if (!status.online) throw TrainingUnanswered
        val before = engine.notices("gym").notices.value.map { it.id }.toSet()
        val removal = if (applying) proposal(id)?.takeIf { it.isPending && it.intent == ProposalIntent.Remove } else null
        val trackingRemoval = applying && (removal != null || removalReceipts.contains(id))
        if (trackingRemoval) {
            removalReceipts.begin(id, replica, zone) { reader ->
                reader.confirmed(EngineProposal, Id(id, EngineProposal))?.takeIf { it.isVisible }
                    ?.let { EngineProposal.decode(Fields(it)).ui(reader) }
                    ?.takeIf { it.isPending && it.intent == ProposalIntent.Remove }
            }?.let { throw refusal(it) }
        } else {
            val written = writing { runner ->
                if (applying) runner.run(ApplyProposal(Id(id, EngineProposal))) else runner.run(DismissProposal(Id(id, EngineProposal)))
            }
            if (written is Outcome.Refused) throw refusal(written.refusal)
        }
        return withTimeoutOrNull(15_000) {
            while (true) {
                if (engine.activeReplica() != replica) throw TrainingRefused.accountChanged()
                if (applying) {
                    removalReceipts.refusal(id, replica)?.let { throw refusal(it) }
                    removalReceipts.result(id, replica)?.let { return@withTimeoutOrNull ProposalDecision(it) }
                }
                engine.notices("gym").notices.value.firstOrNull { notice -> !trackingRemoval && notice.id !in before &&
                    notice.content.command?.args?.get("proposalId") == Json.of(id) }?.let {
                    throw refusal(DomainNotice(it, engine.registry, GymRefusal).refusal)
                }
                val confirmed = read { reader ->
                    val identity = Id(id, EngineProposal)
                    val record = reader.confirmed(EngineProposal, identity)?.takeIf { it.isVisible }
                    val pending = reader.repository(EngineProposal).record(identity, ViewMode.drawn)?.isPending == true
                    record?.let { EngineProposal.decode(Fields(it)) }?.takeIf { !pending && it.state == if (applying) "applied" else "dismissed" }
                        ?.let { proposal -> ProposalDecision(proposal.ui(reader), reader.confirmed(EngineRoutine, proposal.routineId)
                            ?.takeIf { it.isVisible }?.let { EngineRoutine.decode(Fields(it)).ui() }) }
                }
                if (confirmed != null) return@withTimeoutOrNull confirmed
                delay(25)
            }
            @Suppress("UNREACHABLE_CODE") error("The receipt loop returns or is cancelled.")
        } ?: throw TrainingUnanswered
    }
    // Coach's changes to the open workout as this phone draws them. A decision stands as soon as it is made: Apply rewrites the running plan at once and the log confirms it, offline too.
    fun workoutProposals(): List<Proposal> = read { reader ->
        val workouts = OpenWorkouts(reader)
        reader.readable(EngineWorkoutProposal).map { it.ui(reader, workouts) }
    }
    suspend fun decideWorkoutProposal(id: String, applying: Boolean) {
        requireDecidingSeat()
        val identity = Id(id, EngineWorkoutProposal)
        if (applying) apply(ApplyWorkoutProposal(identity)) else apply(DismissWorkoutProposal(identity))
    }
    // The workout proposals whose decision still waits on the log.
    fun workoutDecisionsWaiting(): Set<String> = read { reader ->
        reader.commands().filter { it.command.name in setOf(Gym.Commands.applyWorkoutProposal, Gym.Commands.dismissWorkoutProposal) }
            .mapNotNullTo(mutableSetOf()) { it.command.args["proposalId"]?.str() }
    }
    fun progress(): StatsProgress = read {
        val refused = imports.refusals().filter { it.session != null }.mapTo(mutableSetOf()) { it.id }
        StatsProgress.of(details().filterNot { it.session.id in refused }, engine.physNow(), complete = anonymous || firstPullComplete)
    }
    fun record(exerciseId: String): MovementRecord? = catalogue().firstOrNull { it.id == exerciseId }?.let { exercise ->
        val refused = imports.refusals().filter { it.session != null }.mapTo(mutableSetOf()) { it.id }
        MovementRecord.of(exercise, details().filterNot { it.session.id in refused }, engine.physNow())
    }
    fun settings(): GymPreferences = read { reader ->
        val value = reader.repository(Preferences).find(Preferences().id, ViewMode.drawn) ?: Preferences()
        GymPreferences(value.confirmHaptic, value.confirmSound)
    }
    fun notes(): List<Note> = read { reader -> reader.repository(EngineNote).all(ViewMode.drawn)
        .mapIndexed { index, note -> Note(note.id.text, index, note.title, note.body, note.updatedAt?.ms ?: 0) } }
    suspend fun writeNote(id: String, write: NoteWrite): Note {
        val next = EngineNote(Id(id, EngineNote), write.title, write.body)
        writing { runner ->
            val old = runner.open(EngineNote, next.id)
            if (old == null) runner.execute(SaveNoteCall(next))
            else when (val result = runner.save(old.edit { next }, EngineNote, GymRefusal) {}) {
                is SaveResult.Refused -> throw refusal(result.refusal)
                is SaveResult.Failed -> throw result.error
                is SaveResult.Saved -> Unit
            }
        }
        return notes().firstOrNull { it.id == id } ?: notes().first { it.title == write.title.trim() && it.body == write.body.trim() }
    }
    suspend fun deleteNote(id: String, expectedReplica: String = engine.activeReplica(), expectedAnonymous: Boolean = anonymous) {
        remove(deleteNote(Id(id, EngineNote)), expectedReplica, expectedAnonymous)
    }
    suspend fun moveNote(id: String, drawn: List<String>): Boolean = writing { runner ->
        val move = moveNote(Id(id, EngineNote), drawn.getOrNull(drawn.indexOf(id) - 1)?.let { Id(it, EngineNote) })
        val action = object : Action<Pair<MoveLoaded<EngineNote>, List<String>>, Unit, GymRefusal> {
            override val scope = move.scope
            override val refusals = GymRefusal
            override fun load(read: Reader) = move.load(read) to read.repository(EngineNote).all(ViewMode.drawn)
                .map { it.id.text }
            override fun decide(loaded: Pair<MoveLoaded<EngineNote>, List<String>>, ids: IDSource): Decision<Unit, GymRefusal> {
                val visible = loaded.second
                if (id !in visible || drawn.size != visible.size || drawn.toSet().size != drawn.size ||
                    drawn.toSet() != visible.toSet() || drawn.filterNot { it == id } != visible.filterNot { it == id }) {
                    return Decision.Refuse(GymRefusal.Stale(move.id.ref, Refused.Path.predicted))
                }
                if (drawn == visible) return Decision.Unchanged(Unit)
                return move.decision(loaded.first, ids)
            }
        }
        when (val outcome = runner.run(action)) {
            is Outcome.Committed -> true
            is Outcome.Unchanged -> false
            is Outcome.Refused -> if (outcome.refusal is GymRefusal.Stale)
                throw TrainingRefused("stale", Words.Message(R.string.gym_store_notes_changed))
                else throw refusal(outcome.refusal)
        }
    }
    fun weighins(from: String? = null, to: String? = null): List<WeighIn> = read { reader ->
        reader.repository(EngineWeighIn).all(ViewMode.drawn).mapNotNull { it.kg?.let { kg -> WeighIn(it.id.text, kg, it.recordedAt?.ms) } }
            .filter { (from == null || it.dateLocal >= from) && (to == null || it.dateLocal <= to) }.sortedBy { it.dateLocal }
    }
    suspend fun putBodyweight(dateLocal: String, weightKg: Double,
        expectedReplica: String = engine.activeReplica(), expectedAnonymous: Boolean = anonymous): WeighIn {
        val day = LocalDay.parse(dateLocal) ?: throw TrainingRefused("bad-instant", Bodyweight.inTheFuture)
        val saved = writing { runner ->
            val blank = EngineWeighIn(day)
            val draft = runner.open(EngineWeighIn, blank.id, blank).edit { it.copy(kg = weightKg) }
            val action = SaveDraft.fromDraft(draft, EngineWeighIn, GymRefusal)
            runner.execute(object : Action<SaveDraftLoaded<EngineWeighIn>?, Saved?, GymRefusal> {
                override val scope = action.scope
                override val refusals = action.refusals
                override fun load(read: Reader): SaveDraftLoaded<EngineWeighIn>? {
                    if (engine.activeReplica() != expectedReplica || read.isAnonymous != expectedAnonymous) return null
                    return action.load(read)
                }
                override fun decide(loaded: SaveDraftLoaded<EngineWeighIn>?, ids: IDSource): Decision<Saved?, GymRefusal> {
                    if (loaded == null) return Decision.Unchanged(null)
                    return when (val decision = action.decide(loaded, ids)) {
                        is Decision.Write -> Decision.Write(decision.plan, decision.result)
                        is Decision.Unchanged -> Decision.Unchanged(decision.result)
                        is Decision.Refuse -> decision
                    }
                }
            })
        }
        if (saved == null) throw TrainingRefused.accountChanged()
        return WeighIn(dateLocal, saved.values.getValue("kg").num(), saved.values.getValue("recordedAt").long())
    }
    suspend fun deleteBodyweight(dateLocal: String) { apply(deleteWeighIn(Id(dateLocal, EngineWeighIn))) }
    suspend fun holdBodyweight(dateLocal: String, holdMs: Long, expectedReplica: String = engine.activeReplica(),
        expectedAnonymous: Boolean = anonymous): CommitReceipt? =
        remove(deleteWeighIn(Id(dateLocal, EngineWeighIn)), expectedReplica, expectedAnonymous, holdMs = holdMs)

    private data class RemovalLoaded<L>(val value: L)

    // A removal is released at once, or held for `holdMs` while Undo can still take it back.
    private suspend fun <L> remove(action: Decider<L, Unit, GymRefusal>, expectedReplica: String,
        expectedAnonymous: Boolean, holdMs: Long? = null): CommitReceipt? = writing(holdMs?.let(::holding) ?: writable) { runner ->
        val guarded = object : Action<RemovalLoaded<L>?, Boolean, GymRefusal> {
            override val scope = action.scope
            override val refusals = action.refusals
            override fun load(read: Reader): RemovalLoaded<L>? {
                if (engine.activeReplica() != expectedReplica || read.isAnonymous != expectedAnonymous) return null
                return RemovalLoaded(action.load(read))
            }
            override fun decide(loaded: RemovalLoaded<L>?, ids: IDSource): Decision<Boolean, GymRefusal> {
                if (loaded == null) return Decision.Unchanged(false)
                return when (val decision = action.decide(loaded.value, ids)) {
                    is Decision.Write -> Decision.Write(decision.plan, true)
                    is Decision.Unchanged -> Decision.Unchanged(true)
                    is Decision.Refuse -> decision
                }
            }
        }
        when (val outcome = runner.run(guarded)) {
            is Outcome.Committed -> {
                if (holdMs == null) {
                    try { outcome.receipt.localIds.forEach { releaseIntent(it) } }
                    catch (failure: Exception) {
                        val restored = try { engine.cancelHeld(outcome.receipt.gestureId) }
                        catch (rollback: Exception) { failure.addSuppressed(rollback); false }
                        if (!restored) throw TrainingDeleteUnconfirmed(failure)
                        throw failure
                    }
                }
                outcome.receipt
            }
            is Outcome.Unchanged -> {
                if (!outcome.result) throw TrainingRefused.accountChanged()
                null
            }
            is Outcome.Refused -> throw refusal(outcome.refusal)
        }
    }

    // Signed-out training prepared for this account: confirmed starts settle, then the sets an unfinished workout still owes follow it under their own ids, replayed as they were recorded.
    suspend fun reconcileImports() {
        val deferredFailure = imports.reconcileConfirmed()
        if (anonymous || firstPullComplete) for (deletion in imports.deletedSets()) {
            deleteSet(deletion.sessionId, deletion.setId)
            imports.resolveDeletion(deletion.token)
        }
        for (proposal in imports.owedProposals()) {
            if (anonymous || !firstPullComplete) break
            if (read { it.confirmed(EngineSession, proposal.proposal.sessionId) == null }) continue
            reconcileProposal(proposal)
        }
        for (code in imports.takeLostProposals()) telemetry.failure("gym.reissueWorkoutProposal", LostWorkoutProposal(), mapOf("outcome" to code))
        val awaitingProposal = imports.owedProposals().mapTo(mutableSetOf()) { it.proposal.sessionId.text }
        for (operation in imports.operations()) {
            if (!anonymous && !firstPullComplete) continue
            if (operation.sessionId in awaitingProposal) continue
            if (imports.continuesRecovery(operation)) {
                imports.recoverFinishedOperation(operation)
                continue
            }
            if (imports.refusals().any { it.id == operation.sessionId && it.session?.isOpen == true }) continue
            if (!anonymous && read { it.confirmed(EngineSession, Id(operation.sessionId, EngineSession))?.isVisible != true }) continue
            try {
                reconcileOperation(operation)
            } catch (refused: TrainingRefused) {
                if (!currentCoroutineContext().isActive) throw refused
                if (refused.code == Gym.Codes.sessionFinished && imports.recoverFinishedOperation(operation)) continue
                imports.refuseOperation(operation, refused.code)
            }
        }
        deferredFailure?.let { throw it }
    }

    // A proposal the signed-out phone held, minted again against the plan the account holds, ahead of the sets that follow it: a set on a movement it changes reads it out of date, as that set did on this phone. A finished workout has nothing left to apply, so its refusal is said by the card and reports nothing.
    private fun reconcileProposal(owed: ImportProposal) {
        val action = ReissueWorkoutProposal(owed.proposal)
        val outcome = engine.commit(EngineWorkoutProposal.scope) { context ->
            requireWriteAuthority()
            val read = Reader(context, EngineWorkoutProposal.scope, Moment(Instant(context.now), zone), engine.registry)
            val decision = try { action.decide(action.load(read), IDSource(context)) }
                catch (violation: Violation) { Decision.Refuse(GymRefusal.Invalid(violation)) }
            val gesture = (decision as? Decision.Write)?.plan?.gesture(EngineWorkoutProposal.scope, engine.registry) ?: Gesture(emptyList())
            gesture.gestureId = (decision as? Decision.Write)?.let { context.opaqueID() }
            val code = (decision as? Decision.Refuse)?.refusal?.let { refusal(it).code }?.takeUnless { it == Gym.Codes.sessionFinished }
            imports.proposalAnswered(owed, context, gesture.gestureId, code)?.let { gesture.local += it }
            (if (gesture.local.isEmpty()) null else gesture) to Unit
        }.first
        if (outcome is CommitOutcome.Refused) engine.commit(EngineWorkoutProposal.scope) { context ->
            (imports.proposalAnswered(owed, context, null, outcome.code.text)?.let { Gesture(emptyList(), local = listOf(it)) }) to Unit
        }
    }

    internal suspend fun reconcileOperation(operation: ImportOperation) {
        val entry = operation.entry
        val value = engineSet(operation.sessionId, SetWrite(entry.set)).copy(note = entry.set.note)
        writing {
            val outcome = engine.commit(EngineSet.scope) { context ->
                requireWriteAuthority()
                if (imports.operationSubmission(operation, context, null) == null) return@commit null to Unit
                val read = Reader(context, EngineSet.scope, Moment(Instant(context.now), zone), engine.registry)
                val state = TrainingState(read)
                val ids = IDSource(context)
                val known = state.drawnSets.firstOrNull { it.id == value.id }
                if (known != null && (known.sessionId != value.sessionId || entry.write == Owed.Append &&
                        (known.exerciseId != value.exerciseId || known.completedAt != value.completedAt)))
                    throw TrainingRefused("set-id-taken", Words.Message(R.string.gym_store_set_id_taken))
                val decision = when {
                    entry.write == Owed.Delete -> Remove(EngineSet, value.id, GymRefusal).decide(known, ids)
                    known == null -> AppendSet(value).recorded.decide(state, ids)
                    entry.write == Owed.Fix -> CorrectSet(known.copy(weightKg = value.weightKg, reps = value.reps, note = value.note))
                        .recorded.decide(state, ids)
                    else -> Decision.Unchanged(Unit)
                }
                val plan = when (decision) {
                    is Decision.Write -> decision.plan
                    is Decision.Unchanged -> Plan()
                    is Decision.Refuse -> throw refusal(decision.refusal)
                }
                if (entry.write == Owed.Delete && known != null) plan.device("rack:deletedSet${Sha256.hex(entry.set.id.toByteArray()).take(32)}",
                    Json.objectOf("setId" to Json.of(entry.set.id), "sessionId" to Json.of(operation.sessionId)))
                val gesture = plan.gesture(EngineSet.scope, engine.registry)
                val submission = if (gesture.changes.isEmpty() || context.isAnonymous) null else context.opaqueID()
                if (submission == null && context.stored(Gym.Types.set, value.id.record)?.isPending == true) return@commit null to Unit
                gesture.gestureId = submission
                gesture.local += checkNotNull(imports.operationSubmission(operation, context, submission))
                gesture to Unit
            }.first
            if (outcome is CommitOutcome.Refused)
                throw refusal(GymRefusal.of(Refused(outcome.code, subject = null, detail = outcome.detail, path = Refused.Path.predicted)))
        }
    }
    fun refusedWrites(): List<RefusedWrite> = engine.notices("gym").notices.value.map { notice ->
        val domain = DomainNotice(notice, engine.registry, GymRefusal)
        val reason = refusal(domain.refusal).words
        val subject = domain.subject
        if (subject?.type == EngineSet.type) {
            val values = domain.values(subject)
            val id = subject.id.string ?: notice.id
            RefusedSet(id, (values["exerciseId"] as? Json.Str)?.value.orEmpty(),
                (values["weightKg"] as? Json.Num)?.value ?: 0.0, (values["reps"] as? Json.Num)?.value?.toInt() ?: 0, reason)
        } else if (subject?.type == EngineSession.type || notice.content.command?.name in setOf(Gym.Commands.start, Gym.Commands.importSession, Gym.Commands.correctSession)) {
            val at = subject?.let { domain.values(it)["startedAt"] } ?: notice.content.command?.args?.get("startedAt")
            val startedAt = at?.let { runCatching { it.long() }.getOrNull() }
            RefusedWorkout(notice.id, startedAt, reason)
        } else RefusedChange(notice.id, subject?.let { (domain.values(it)["name"] as? Json.Str)?.value }?.let(Words::Plain), reason)
    }
    fun refusedNotes(): List<RefusedWrite> = engine.notices("gym").notices.value.mapNotNull { notice ->
        val domain = DomainNotice(notice, engine.registry, GymRefusal)
        val subject = domain.subject?.takeIf { it.type == EngineNote.type } ?: return@mapNotNull null
        val title = domain.values(subject)["title"]?.str().orEmpty()
        RefusedChange(notice.id, Words.Message(R.string.gym_store_refused_note, listOf(title)), refusal(domain.refusal).words)
    }
    fun dismissRefusals() {
        requireWriteAuthority()
        val notices = engine.notices("gym").notices.value
        removalReceipts.dismissRefused(notices.mapNotNull { it.content.command?.args?.get("proposalId")?.str() }.toSet())
        for (notice in notices) engine.dismissNotice(notice.id)
    }

    // A set the logger accepted, committed together with the controls that consumed its offer.
    fun commitAccepted(controls: WorkoutControls, set: TrainingSet, sessionId: String): TrainingSet {
        val value = engineSet(sessionId, SetWrite(set))
        val action = AppendSet(value)
        val runner = ActionRunner(writable, engine.registry, zone, object : ActionContext { override var insideRun = false })
        if (alreadyWritten(value) == null) when (val outcome = runner.run(object : Action<TrainingState, Id<EngineSet>, GymRefusal> {
            override val scope = action.scope
            override val refusals = action.refusals
            override fun load(read: Reader) = action.load(read)
            override fun decide(loaded: TrainingState, ids: IDSource): Decision<Id<EngineSet>, GymRefusal> = when (val decision = action.decide(loaded, ids)) {
                is Decision.Write -> decision.also { controls(controls).forEach { write -> it.plan.device(write.key, write.value) } }
                else -> decision
            }
        })) {
            is Outcome.Refused -> throw refusal(outcome.refusal)
            else -> Unit
        }
        return storedSet(value.id)
    }
    // Recover controls-only acceptances; engine rows, refusals and import sources already retain their work.
    fun recoverAcceptedSets(controls: WorkoutControls) {
        if (controls.engineReplica != engine.activeReplica()) return
        val session = controls.session ?: return
        val imported = imports.retainedWorkouts().flatMap { it.sets }.mapTo(mutableSetOf()) { it.id } +
            imports.retainedOperationSetIds()
        val missing = controls.sets(session.id).filter { set ->
            set.id in controls.workout.consumed && set.id !in imported &&
                !engine.retainsRecord(EngineSet.scope, RecordKey(EngineSet.type, RecordID(set.id)))
        }
        for (set in missing) controls.store(commitAccepted(controls, set, session.id), session.id)
    }
    private fun controls(controls: WorkoutControls): List<DeviceWrite> = controls.session?.let { session -> listOf(
        DeviceWrite(ControlsRow.order.key(session.id), Json.Arr(controls.order.map(Json::of))),
        DeviceWrite(ControlsRow.movement.key(session.id), controls.chosenMovement?.let(Json::of)),
        DeviceWrite(ControlsRow.workout.key(session.id), Json.parse(WindmillJson.encodeToString(WorkoutState.serializer(), controls.workout))),
    ) }.orEmpty()
    fun persistControls(controls: WorkoutControls) {
        if (controls.engineReplica != engine.activeReplica()) return
        val wanted = controls(controls)
        if (engine.read(EngineSession.scope) { reader -> wanted.all { reader.device(it.key) == it.value } }) return
        engine.commit(EngineSession.scope) { reader ->
            requireWriteAuthority()
            val changed = wanted.filter { reader.device(it.key) != it.value }
            if (changed.isEmpty()) null to Unit else Gesture(emptyList(), local = changed) to Unit
        }
    }
    fun restoreControls(controls: WorkoutControls) {
        val session = controls.session ?: return
        engine.read(EngineSession.scope) { reader ->
            fun device(row: ControlsRow) = reader.device(row.key(session.id))
            device(ControlsRow.order)?.arr()?.map(Json::str)?.let(controls::hold)
            device(ControlsRow.movement)?.str()?.let(controls::choose)
            device(ControlsRow.workout)?.let { value -> controls.control(WindmillJson.decodeFromString(WorkoutState.serializer(), value.jcs).invalidate()) }
        }
    }

    private fun EngineExercise.ui() = Exercise(id.text, name, pattern, equipment, stepKg,
        SeedExercises.all.none { it.id == id }, aliases, loadCount)
    private fun EngineSession.ui() = Session(id.text, startedAt.ms, finishedAt?.ms, (historyRoutineId ?: routineId)?.text,
        plan?.let { PlanSnapshot(name ?: it.routine, it.entries.map { entry -> PlanEntry(entry.exerciseId.text, entry.sets.orEmpty().map { set -> SetTarget(set.reps, set.weightKg) }) }) })
    private fun EngineSet.ui() = TrainingSet(id.text, exerciseId.text, setNumber, weightKg, reps, note, completedAt.ms)
    private fun SessionReview.ui() = Review(record?.let { PersonalRecord(it.kind, it.exerciseId.text, it.value, it.weightKg, it.reps, it.previous, it.previousAt.ms) },
        against?.let { against -> Against(against.previous.id.text, against.previous.plan?.routine?.takeIf { it.isNotEmpty() }, against.previous.startedAt.ms,
            against.movements.map { movement -> AgainstMovement(movement.exerciseId.text, movement.now.effort()!!, movement.before.effort(),
                movement.planned?.let { entry -> PlannedLine(entry.sets.orEmpty().map { SetTarget(it.reps, it.weightKg) }) }) }) })
    private fun List<EngineSet>.effort(): Effort? = topSet(this)?.let { top ->
        Effort(size, top.reps, top.weightKg, minOf { it.reps }, maxOf { it.reps }, minOf { it.weightKg })
    }
    private fun EngineRoutine.ui(last: Long? = null, proposal: Proposal? = null) = Routine(id.text, name, position, last,
        entries.mapIndexed { index, entry -> RoutineEntry(index + 1, entry.exerciseId.text, entry.sets.orEmpty().map { SetTarget(it.reps, it.weightKg) }, entry.restSeconds) }, revision ?: 1, proposal)
    private fun RoutineWrite.engine(old: EngineRoutine?) = EngineRoutine(Id(id, EngineRoutine), name, position,
        entries.map { entry -> EngineEntry(Id(entry.exerciseId, EngineExercise), entry.sets.takeIf { it.isNotEmpty() }?.map { EngineTarget(it.reps, it.weightKg) },
            entry.restSeconds ?: old?.entries?.firstOrNull { it.exerciseId.text == entry.exerciseId }?.restSeconds) }, old?.revision)
    private fun proposalCreatedAt(proposal: EngineProposal, reader: Reader): Long = reader.repository(EngineProposal).record(proposal.id, ViewMode.drawn)?.let { it.rc ?: it.born?.ms } ?: 0
    private fun EngineProposal.ui(reader: Reader, log: Lazy<TrainingLog> = lazy { TrainingLog(reader) }): Proposal {
        val standing = standingRoutine(reader)
        return Proposal(id.text, routineId.text, ProposalIntent.parse(intent), ProposalState.parse(state), summary,
            // The log's own count once it has answered; until then the domain's over the routine it waits on. With neither, what only reordered keeps every line and still changes one thing.
            changeCount ?: standing?.let { changeCount(it) } ?: changes.count { it.kind != "kept" }.coerceAtLeast(1),
            proposalCreatedAt(this, reader), settledAt?.ms, ProposalSource(door, connection, agent, threadId), baseRevision,
            // The log stamps the name it read; a proposal this phone's own turn just minted is still addressed by its routine.
            baseName ?: reader.repository(EngineRoutine).find(routineId, ViewMode.drawn)?.name.orEmpty(), proposedName,
            changes.ui(standing?.entries) { log.value.sets.count { set -> set.exerciseId == it } })
    }
    // The routine a waiting proposal reads against: as drawn, or as the log confirmed it once an Apply on its way has moved the drawn one.
    private fun EngineProposal.standingRoutine(reader: Reader): EngineRoutine? {
        if (state != "pending") return null
        val deciding = reader.commands().any { it.command.name in setOf(Gym.Commands.applyProposal, Gym.Commands.dismissProposal) && it.command.args["proposalId"] == id.json }
        if (deciding) return reader.confirmed(EngineRoutine, routineId)?.takeIf { it.isVisible }?.let { EngineRoutine.decode(Fields(it)) }
        return reader.repository(EngineRoutine).find(routineId, ViewMode.drawn)
    }
    private fun List<RoutineChange>.ui(base: List<EngineEntry>?, logged: (Id<EngineExercise>) -> Int?): List<ProposalChange> {
        val moves = base?.let { ProposalDiff.moves(this, it) }.orEmpty()
        return mapIndexed { index, change ->
            ProposalChange(index + 1, ChangeKind.parse(change.kind), change.exerciseId.text,
                change.before?.let { ProposalTargets(it.sets.orEmpty().map { SetTarget(it.reps, it.weightKg) }) },
                change.after?.let { ProposalTargets(it.sets.orEmpty().map { SetTarget(it.reps, it.weightKg) }) },
                if (change.kind == "removed") logged(change.exerciseId) else null,
                moves[index]?.field?.let { FieldMove(Words.Plain(it.label), Words.Plain(it.before.orEmpty()), Words.Plain(it.after.orEmpty())) })
        }
    }
    // Only a proposal still waiting is read against its workout: one settled or set aside says all it can of itself.
    private fun EngineWorkoutProposal.ui(reader: Reader, workouts: OpenWorkouts): Proposal {
        val standing = if (state == "pending") WorkoutProposalState(reader, id, workouts) else WorkoutProposalState(this, null, reader.moment)
        val workout = standing.workout
        val stale = standing.outOfDate?.let { Stale(it.reason, it.exerciseId?.let { movement -> workout?.catalogue?.find(movement)?.name }) }
        // The log's own count once it has answered. Until then Apply has already moved this phone's plan, so a decided proposal counts against the plan the log last confirmed, and says the same before and after.
        val counted = changeCount ?: (workout?.session ?: reader.confirmed(EngineSession, sessionId)?.takeIf { it.isVisible }?.let { decoded(EngineSession, it) })?.plan
            ?.let { RoutineChange.count(it.entries, changes) } ?: changes.count { it.kind != "kept" }.coerceAtLeast(1)
        return Proposal(id.text, sessionId.text, state = ProposalState.parse(state), summary = summary,
            changeCount = counted,
            createdAtMs = reader.repository(EngineWorkoutProposal).record(id, ViewMode.drawn)?.let { it.rc ?: it.born?.ms } ?: 0,
            settledAtMs = settledAt?.ms, source = ProposalSource(door, connection, agent, threadId), baseRevision = baseRevision,
            changes = changes.ui(workout?.session?.plan?.entries.takeIf { state == "pending" }) { movement -> workout?.sets?.count { it.exerciseId == movement } }, target = ProposalTarget.Workout, stale = stale)
    }
    private fun missing(@StringRes said: Int) = TrainingRefused("unknown-record", Words.Message(said))
    private fun refusal(refusal: GymRefusal): TrainingRefused {
        val (code, message) = when (refusal) {
            is GymRefusal.Invalid -> "invalid" to when {
                refusal.violation.rule == NoteRules.title.path && refusal.violation.reason == Violation.Reason.Blank -> Words.Message(R.string.gym_store_note_needs_title)
                refusal.violation.rule == NoteRules.title.path && refusal.violation.reason is Violation.Reason.TooLong -> Words.Message(R.string.gym_store_note_title_too_long)
                refusal.violation.rule == NoteRules.body.path && refusal.violation.reason is Violation.Reason.TooLong -> Words.Message(R.string.gym_store_note_too_long)
                refusal.violation.rule == SetRules.loadFloor || refusal.violation.rule == RoutineRules.loadFloor ->
                    TargetEntry.underFloor((refusal.violation.reason as? Violation.Reason.Below)?.min ?: 0.0)
                else -> Words.Message(R.string.gym_store_check_field, listOf(refusal.violation.path.text.substringAfterLast('.')))
            }
            is GymRefusal.Stale -> "stale" to Words.Message(R.string.gym_store_changed)
            is GymRefusal.Gone -> "unknown-record" to Words.Message(R.string.gym_store_gone)
            is GymRefusal.Taken -> "id-taken" to Words.Message(R.string.gym_store_identity_taken)
            is GymRefusal.Full -> "cap" to Words.Message(R.string.gym_store_log_full)
            is GymRefusal.Future -> "bad-instant" to Bodyweight.inTheFuture
            is GymRefusal.SessionFinished -> refusal.refused.code.text to Words.Message(R.string.gym_store_workout_finished)
            is GymRefusal.SessionOpen -> refusal.refused.code.text to Words.Message(R.string.gym_store_finish_workout_first)
            is GymRefusal.SessionOverlap -> refusal.refused.code.text to Words.Message(R.string.gym_store_workout_overlaps)
            is GymRefusal.PayloadConflict -> refusal.refused.code.text to Words.Message(R.string.gym_store_workout_differs)
            is GymRefusal.UnknownExercise -> refusal.refused.code.text to Words.Message(R.string.gym_store_movement_gone)
            is GymRefusal.BadInstant -> refusal.refused.code.text to Words.Message(R.string.gym_store_check_times)
            is GymRefusal.ProposalSettled -> refusal.refused.code.text to Words.Message(R.string.gym_store_proposal_decided)
            is GymRefusal.ProposalSuperseded -> refusal.refused.code.text to Words.Message(R.string.gym_store_proposal_replaced)
            is GymRefusal.PlanLogged -> refusal.refused.code.text to Words.Message(R.string.gym_store_movement_logged)
            is GymRefusal.Other -> refusal.refused.code.text to Words.Message(R.string.gym_store_change_unsaved)
        }
        return TrainingRefused(code, message)
    }
}

// A write the log's rules refuse, in the words a person reads: an expected answer, never a failure to report.
class TrainingRefused(val code: String, val words: Words) : Exception() {
    companion object {
        fun accountChanged() = TrainingRefused("account-changed", TrainingSeat.accountChange)
    }
}
class TrainingDeleteUnconfirmed(cause: Exception) : Exception(cause)
// A proposal a signed-out phone held that never reached the account.
class LostWorkoutProposal : Exception()

// What the replica cannot answer yet: the account's first pull, or the log's receipt for a decision, has not arrived.
data object TrainingUnanswered : Exception()

// Refusals and transport answers are expected; each suspending boundary checks cancellation before reporting.
internal fun Telemetry.unexpected(operation: String, error: Exception) {
    if (error is WindmillApiException || error is TrainingRefused || error is TrainingUnanswered) return
    failure(operation, error)
}

@OptIn(ExperimentalCoroutinesApi::class, DelicateCoroutinesApi::class)
internal class GymActionContext : AbstractCoroutineContextElement(Key), ActionContext, CopyableThreadContextElement<Unit> {
    override var insideRun = false
    override fun updateThreadContext(context: CoroutineContext) = Unit
    override fun restoreThreadContext(context: CoroutineContext, oldState: Unit) = Unit
    override fun copyForChild() = GymActionContext().also { it.insideRun = insideRun }
    override fun mergeForChild(overwritingElement: CoroutineContext.Element): CoroutineContext = overwritingElement
    companion object Key : CoroutineContext.Key<GymActionContext>
}

internal suspend fun <T> withGymActionContext(body: suspend (ActionContext) -> T): T {
    val inherited = coroutineContext[GymActionContext]
    if (inherited?.insideRun == true) return body(inherited)
    return withContext(GymActionContext()) { body(requireNotNull(coroutineContext[GymActionContext])) }
}
