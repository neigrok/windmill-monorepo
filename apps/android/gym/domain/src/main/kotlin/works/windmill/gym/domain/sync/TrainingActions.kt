package works.windmill.gym.domain.sync

import works.windmill.domain.kit.*
import works.windmill.sync.api.ViewMode
import works.windmill.sync.core.Json
import works.windmill.sync.core.RefusalCode
import works.windmill.sync.schema.Gym

internal class GymCommand(override val name: String, override val args: Map<String, Json>) : ServerCommand {
    override val specs: List<ValueSpec> get() = Companion.specs[name] ?: emptyList()
    companion object {
        val specs: Map<String, List<ValueSpec>> = mapOf(
            Gym.Commands.importSession to listOf(
                TextSpec("gym.importSession.sets.id", works.windmill.sync.core.MeasureUnit.chars, 8, 64, false, false),
                TextSpec("gym.importSession.sets.exerciseId", works.windmill.sync.core.MeasureUnit.chars, 1, 64, false, false),
                TextSpec("gym.importSession.sets.note", works.windmill.sync.core.MeasureUnit.bytes, 0, 4000, false, false),
            ),
            Gym.Commands.correctSession to listOf(
                TextSpec("gym.correctSession.requestId", works.windmill.sync.core.MeasureUnit.chars, 8, 64, false, false),
                TextSpec("gym.correctSession.routineName", works.windmill.sync.core.MeasureUnit.bytes, 0, 240, false, false),
                TextSpec("gym.correctSession.sets.id", works.windmill.sync.core.MeasureUnit.chars, 8, 64, false, false),
                TextSpec("gym.correctSession.sets.exerciseId", works.windmill.sync.core.MeasureUnit.chars, 1, 64, false, false),
                TextSpec("gym.correctSession.sets.note", works.windmill.sync.core.MeasureUnit.bytes, 0, 4000, false, false),
            ),
        )
    }
}

data class TrainingState(val drawn: List<Session>, val stored: List<Session>, val sets: List<TrainingSet>, val catalogue: Catalogue, val moment: Moment, val drawnSets: List<TrainingSet> = sets) {
    constructor(read: Reader) : this(read.repository(Session).all(ViewMode.drawn), read.repository(Session).all(ViewMode.stored),
        read.repository(TrainingSet).all(ViewMode.stored), Catalogue(read, ViewMode.stored), read.moment, read.repository(TrainingSet).all(ViewMode.drawn))
    fun session(id: Id<Session>): Session? = stored.firstOrNull { it.id == id } ?: drawn.firstOrNull { it.id == id }
    fun overlap(start: Instant, finish: Instant, excluding: Id<Session>): Session? = stored
        .filter { it.id != excluding && SessionRules.crosses(start, finish, it) }.minWithOrNull(compareBy({ it.startedAt }, { it.id }))
}

// The sets a write enters, each at its load's path, beside the state that holds the sets recorded before it.
data class EnteredSets(val state: TrainingState, val sets: List<Pair<TrainingSet, Path>>)

// An action through which a person enters loads now. It decides as the log decides a replay of the same facts, which
// holds every load it enters to the bound, then holds the loads the person entered to their movements' floors.
// `recorded` is that replay, for facts already recorded.
interface EntersLoads<L, T> : Action<L, T, GymRefusal> {
    fun decideChecks(loaded: L, ids: IDSource): Decision<T, GymRefusal>
    fun entered(loaded: L): EnteredSets
    override fun decide(loaded: L, ids: IDSource): Decision<T, GymRefusal> {
        val decision = decideReplay(loaded, ids)
        if (decision is Decision.Write) entered(loaded).let { (state, sets) -> sets.forEach { (set, at) -> SetRules.floored(set, state.sets, state.catalogue, at) } }
        return decision
    }
    fun decideReplay(loaded: L, ids: IDSource): Decision<T, GymRefusal> {
        val decision = decideChecks(loaded, ids)
        if (decision is Decision.Write) entered(loaded).let { (state, sets) -> sets.forEach { (set, at) -> SetRules.bounded(set, state.sets, at) } }
        return decision
    }
    val recorded: Recorded<L, T> get() = Recorded(this)
}

// Facts already recorded, on this phone signed out or by an older build, replayed onto the log: the action's checks, the
// load bound and its write, never the floor, which guards only a load a person enters now.
class Recorded<L, T>(val action: EntersLoads<L, T>) : Action<L, T, GymRefusal> {
    override val scope get() = action.scope
    override val refusals get() = action.refusals
    override fun load(read: Reader): L = action.load(read)
    override fun decide(loaded: L, ids: IDSource): Decision<T, GymRefusal> = action.decideReplay(loaded, ids)
}

// A client's start never joins another device's open workout: the account refuses it `session-open` (engine A.2 `gym.start`).
class StartSessionCommand(id: Id<Session>, routineId: Id<Routine>?, startedAt: Instant) : ServerCommand {
    override val name = Gym.Commands.start
    override val specs = emptyList<ValueSpec>()
    override val args: Map<String, Json> = buildMap {
        put("id", id.json); put("startedAt", Json.of(startedAt.ms)); put("joinOpenSession", Json.of(false))
        routineId?.let { put("routineId", it.json) }
    }
}

// One open workout per account: a start beside a workout the account will hold open is refused here, open by the stale
// rule over the stored sets since a held delete is not yet sent; a start that loses a race with another device's is
// refused `session-open` by the account, its sets folded into that notice.
class StartSession(val id: Id<Session>, val routineId: Id<Routine>? = null, val startedAt: Instant? = null) : Action<StartSession.Loaded, Id<Session>, GymRefusal> {
    data class Loaded(val state: TrainingState, val routine: Routine?, val prior: Boolean)
    override val scope = Session.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = Loaded(TrainingState(read), routineId?.let { read.repository(Routine).find(it, ViewMode.drawn) }, read.repository(Session).record(id, ViewMode.stored) != null)
    override fun decide(loaded: Loaded, ids: IDSource): Decision<Id<Session>, GymRefusal> {
        if (loaded.prior) return Decision.Unchanged(id)
        val state = loaded.state
        if (state.drawn.any { SessionRules.drawn(it, state.sets, state.moment.now).isOpen })
            return Decision.Refuse(GymRefusal.predicted(Gym.Codes.sessionOpen, id.ref))
        val at = startedAt ?: state.moment.now
        SessionRules.instant(at, "session.startedAt", Path("startedAt"))
        val routine = loaded.routine
        val predicted = Session(id, at, routineId = routine?.id, plan = routine?.let(::PlanSnapshot))
        return Decision.Write(Plan(StartSessionCommand(id, routineId, at), listOf(Prediction.create(Session, id, predicted.fields()))), id)
    }
}

class FinishSession(val id: Id<Session>, val finishedAt: Instant? = null) : Action<TrainingState, Unit, GymRefusal> {
    override val scope = Session.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = TrainingState(read)
    override fun decide(loaded: TrainingState, ids: IDSource): Decision<Unit, GymRefusal> {
        val session = loaded.session(id)?.takeIf { loaded.drawn.any { drawn -> drawn.id == id } } ?: return Decision.Refuse(GymRefusal.of(Refused(RefusalCode.unknownRecord, id.ref, path = Refused.Path.predicted)))
        val at = finishedAt ?: maxOf(loaded.moment.now, SessionRules.lastActivity(session, loaded.sets))
        if (!SessionRules.canFinishAt(session, loaded.sets, at)) return Decision.Refuse(GymRefusal.predicted(Gym.Codes.badInstant, id.ref))
        val finished = SessionRules.finish(session, loaded.sets, at)
        if (finished == session) return Decision.Unchanged(Unit)
        return Decision.Write(Plan(GymCommand(Gym.Commands.finish, mapOf("sessionId" to id.json, "finishedAt" to Json.of(at.ms))),
            listOf(Prediction.update(Session, id, mapOf("finishedAt" to Json.of(finished.finishedAt!!.ms), "closedBy" to Json.of("finish"))))), Unit)
    }
}

class AppendSet(val value: TrainingSet) : EntersLoads<TrainingState, Id<TrainingSet>> {
    override val scope = TrainingSet.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = TrainingState(read)
    override fun entered(loaded: TrainingState) = EnteredSets(loaded, listOf(value to Path("weightKg")))
    override fun decideChecks(loaded: TrainingState, ids: IDSource): Decision<Id<TrainingSet>, GymRefusal> {
        val valid = Valid(value, TrainingSet, at = loaded.moment)
        val session = loaded.session(value.sessionId)?.takeIf { loaded.drawn.any { drawn -> drawn.id == value.sessionId } }
            ?: return Decision.Refuse(GymRefusal.of(Refused(RefusalCode.unknownRecord, value.sessionId.ref, path = Refused.Path.predicted)))
        refusal(valid, session, loaded)?.let { return Decision.Refuse(it) }
        val plan = Plan()
        plan.create(valid)
        return Decision.Write(plan, value.id)
    }
    companion object {
        // What the log refuses before a set is appended: a workout no late set lands in, a movement the catalogue
        // lacks, a spent identity, or a number past the last, the sets already planned beside it counted.
        fun refusal(valid: Valid<TrainingSet>, session: Session, state: TrainingState, planned: List<TrainingSet> = emptyList()): GymRefusal? {
            val value = valid.value
            if (!SessionRules.lateSetLands(session, value.completedAt)) return GymRefusal.predicted(Gym.Codes.sessionFinished, value.id.ref)
            if (state.catalogue.find(value.exerciseId) == null) return GymRefusal.predicted(Gym.Codes.unknownExercise, value.id.ref)
            if ((state.sets + planned).any { it.id == value.id }) return GymRefusal.of(Refused(RefusalCode.idTaken, value.id.ref, path = Refused.Path.predicted))
            val numbered = planned.count { it.sessionId == value.sessionId && it.exerciseId == value.exerciseId }
            val next = SetRules.nextNumber(state.sets, value.sessionId, value.exerciseId)
            if (next == null || next.toLong() + numbered > Int.MAX_VALUE) throw Violation("set.setNumber", Path("setNumber"), Violation.Reason.Above(Int.MAX_VALUE.toDouble()))
            return null
        }
        // Every recorded set appended to the workout in one plan, in the order given, or the refusal of the first the log
        // would refuse. A recorded load stands as recorded.
        fun appended(sets: List<TrainingSet>, session: Session, state: TrainingState, plan: Plan): GymRefusal? {
            val planned = mutableListOf<TrainingSet>()
            for (set in sets) {
                val valid = Valid(set, TrainingSet, at = state.moment)
                refusal(valid, session, state, planned)?.let { return it }
                plan.create(valid)
                planned += valid.value
            }
            return null
        }
    }
}

class CorrectSet(val value: TrainingSet) : EntersLoads<TrainingState, Unit> {
    override val scope = TrainingSet.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = TrainingState(read)
    override fun entered(loaded: TrainingState) = EnteredSets(loaded, listOf(value to Path("weightKg")))
    override fun decideChecks(loaded: TrainingState, ids: IDSource): Decision<Unit, GymRefusal> {
        val old = loaded.sets.firstOrNull { it.id == value.id && loaded.drawnSets.any { drawn -> drawn.id == value.id } } ?: return Decision.Refuse(GymRefusal.of(Refused(RefusalCode.unknownRecord, value.id.ref, path = Refused.Path.predicted)))
        if (old.sessionId != value.sessionId || old.exerciseId != value.exerciseId || old.completedAt != value.completedAt || old.setNumber != value.setNumber)
            throw Violation("set.identity", Path("id"), Violation.Reason.Custom("immutable"))
        val fields = listOf("weightKg", "reps", "note")
        val valid = Valid(value, TrainingSet, fields, loaded.moment)
        val changed = fields.filter { valid.value.fields()[it] != old.fields()[it] }
        if (changed.isEmpty()) return Decision.Unchanged(Unit)
        val plan = Plan()
        plan.update(valid, changed)
        return Decision.Write(plan, Unit)
    }
}

class DiscardSession(val id: Id<Session>) : Action<TrainingState, Unit, GymRefusal> {
    override val scope = Session.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = TrainingState(read)
    override fun decide(loaded: TrainingState, ids: IDSource): Decision<Unit, GymRefusal> {
        val session = loaded.session(id)?.takeIf { loaded.drawn.any { drawn -> drawn.id == id } } ?: return Decision.Unchanged(Unit)
        if (session.isOpen && SessionRules.autoCloseAt(session, loaded.sets, loaded.moment.now) == null)
            return Decision.Refuse(GymRefusal.predicted(Gym.Codes.sessionOpen, id.ref))
        val plan = Plan()
        plan.remove(id)
        return Decision.Write(plan, Unit)
    }
}

data class ImportedSet(val id: Id<TrainingSet>, val exerciseId: Id<Exercise>, val weightKg: Double, val reps: Int,
    val completedAt: Instant, val note: String? = null) {
    fun value(session: Id<Session>) = TrainingSet(id, session, exerciseId, weightKg, reps, note ?: "", completedAt)
}

class ImportSession(val id: Id<Session>, val startedAt: Instant, val finishedAt: Instant, val sets: List<ImportedSet>, val routineId: Id<Routine>? = null) : EntersLoads<ImportSession.Loaded, Id<Session>> {
    data class Loaded(val state: TrainingState, val routine: Routine?)
    override val scope = Session.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = Loaded(TrainingState(read), routineId?.let { read.repository(Routine).find(it, ViewMode.drawn) })
    override fun entered(loaded: Loaded) = EnteredSets(loaded.state, sets.mapIndexed { at, set -> set.value(id) to Path("sets") + at + "weightKg" })
    // The import's own checks, before the log: the window's instants, the count and identities of its sets, their
    // place inside the window, then each set's values.
    fun refusal(at: Moment): GymRefusal? {
        SessionRules.instant(startedAt, "session.startedAt", Path("startedAt"))
        SessionRules.instant(finishedAt, "session.finishedAt", Path("finishedAt"))
        if (sets.size > 200 || sets.map { it.id }.distinct().size != sets.size) throw Violation("session.sets", Path("sets"), Violation.Reason.Custom("invalid"))
        if (finishedAt < startedAt || sets.any { it.completedAt !in startedAt..finishedAt }) return GymRefusal.predicted(Gym.Codes.badInstant, id.ref)
        for (set in sets) Valid(set.value(id), TrainingSet, at = at)
        return null
    }
    override fun decideChecks(loaded: Loaded, ids: IDSource): Decision<Id<Session>, GymRefusal> {
        refusal(loaded.state.moment)?.let { return Decision.Refuse(it) }
        val checked = sets.map { set -> Valid(set.value(id), TrainingSet, at = loaded.state.moment).value }
        val routine = loaded.routine
        val predicted = Session(id, startedAt, finishedAt, "finish", routine?.id, plan = routine?.let(::PlanSnapshot))
        val args = buildMap {
            put("id", id.json); routineId?.let { put("routineId", it.json) }; put("startedAt", Json.of(startedAt.ms)); put("finishedAt", Json.of(finishedAt.ms))
            put("sets", Json.Arr(sets.map { set -> Json.Obj(buildList {
                add("id" to set.id.json); add("exerciseId" to set.exerciseId.json)
                add("weightKg" to Json.of(set.weightKg)); add("reps" to Json.of(set.reps)); add("completedAt" to Json.of(set.completedAt.ms))
                set.note?.let { add("note" to Json.of(it)) }
            }) }))
        }
        val predictions = listOf(Prediction.create(Session, id, predicted.fields())) + checked.map { Prediction.create(TrainingSet, it.id, it.fields()) }
        return Decision.Write(Plan(GymCommand(Gym.Commands.importSession, args), predictions), id)
    }
}

data class CorrectedSet(val id: Id<TrainingSet>, val exerciseId: Id<Exercise>, val setNumber: Long, val weightKg: Double, val reps: Int,
    val completedAt: Instant, val note: String? = null) {
    fun value(session: Id<Session>) = TrainingSet(id, session, exerciseId, weightKg, reps, note ?: "", completedAt, setNumber.toInt())
}

class CorrectSession(val id: Id<Session>, val requestId: String, val startedAt: Instant, val finishedAt: Instant,
    val routineName: String?, val sets: List<CorrectedSet>, val preserveOtherSets: Boolean = false) : EntersLoads<TrainingState, Unit> {
    override val scope = Session.scope
    override val refusals = GymRefusal
    override fun load(read: Reader) = TrainingState(read)
    override fun entered(loaded: TrainingState) = EnteredSets(loaded, sets.mapIndexed { at, set -> set.value(id) to Path("sets") + at + "weightKg" })
    override fun decideChecks(loaded: TrainingState, ids: IDSource): Decision<Unit, GymRefusal> {
        val session = loaded.session(id)
        if (!requestId.matches(Regex("^[A-Za-z0-9_-]{8,64}$"))) throw Violation("session.requestId", Path("requestId"), Violation.Reason.Custom("invalid"))
        SessionRules.instant(startedAt, "session.startedAt", Path("startedAt"))
        SessionRules.instant(finishedAt, "session.finishedAt", Path("finishedAt"))
        if (sets.size !in 1..200 || sets.map { it.id }.distinct().size != sets.size || sets.any { it.setNumber !in 1..Int.MAX_VALUE.toLong() } ||
            sets.map { it.exerciseId to it.setNumber }.distinct().size != sets.size)
            throw Violation("session.sets", Path("sets"), Violation.Reason.Custom("invalid"))
        if (finishedAt < startedAt || sets.any { it.completedAt !in startedAt..finishedAt })
            return Decision.Refuse(GymRefusal.predicted(Gym.Codes.badInstant, id.ref))
        val old = loaded.sets.filter { it.sessionId == id }
        val retained = if (preserveOtherSets) old.filter { prior -> sets.none { it.id == prior.id } } else emptyList()
        if (retained.any { it.completedAt !in startedAt..finishedAt })
            return Decision.Refuse(GymRefusal.predicted(Gym.Codes.badInstant, id.ref))
        if (sets.any { named -> retained.any { it.exerciseId == named.exerciseId && it.setNumber?.toLong() == named.setNumber } })
            throw Violation("session.sets", Path("sets"), Violation.Reason.Custom("invalid"))
        val checked = sets.map { set ->
            val previous = loaded.sets.firstOrNull { it.id == set.id }
            val current = TrainingSet(set.id, id, set.exerciseId, set.weightKg, set.reps,
                set.note ?: previous?.note ?: "", set.completedAt, set.setNumber.toInt())
            Valid(current, TrainingSet, at = loaded.moment).value
        }
        val name = routineName?.let { TextSpec("gym.correctSession.routineName", works.windmill.sync.core.MeasureUnit.bytes, 0, 240, trim = false, nfc = false).apply(it, Path("routineName")) }
        val predicted = session?.copy(startedAt = startedAt, finishedAt = finishedAt, closedBy = "finish", displayName = name)
        val args = mapOf("sessionId" to id.json, "requestId" to Json.of(requestId), "startedAt" to Json.of(startedAt.ms), "finishedAt" to Json.of(finishedAt.ms),
            "routineName" to (name?.let(Json::of) ?: Json.Null), "sets" to Json.Arr(sets.zip(checked).map { (input, value) -> Json.Obj(buildList {
                add("id" to value.id.json); add("exerciseId" to value.exerciseId.json); add("setNumber" to Json.of(input.setNumber))
                add("weightKg" to Json.of(input.weightKg)); add("reps" to Json.of(input.reps)); add("completedAt" to Json.of(input.completedAt.ms))
                input.note?.let { add("note" to Json.of(it)) }
            }) })) + if (preserveOtherSets) mapOf("preserveOtherSets" to Json.of(true)) else emptyMap()
        val predictions = (predicted?.let { listOf(Prediction.update(Session, id, it.fields())) } ?: emptyList()) + checked.map { set ->
            if (old.any { it.id == set.id }) Prediction.update(TrainingSet, set.id, set.fields())
            else Prediction.create(TrainingSet, set.id, set.fields())
        } + if (preserveOtherSets) emptyList() else old.filter { prior -> checked.none { it.id == prior.id } }.map { Prediction.remove(TrainingSet, it.id) }
        return Decision.Write(Plan(GymCommand(Gym.Commands.correctSession, args), predictions), Unit)
    }
}

fun deleteSet(id: Id<TrainingSet>) = Remove(TrainingSet, id, GymRefusal)
