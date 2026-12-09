package works.windmill.gym.domain.sync

import works.windmill.domain.kit.*
import works.windmill.sync.core.Json
import works.windmill.sync.core.MeasureUnit
import works.windmill.sync.core.ScopeRef
import works.windmill.sync.schema.Gym

data class Session(override val id: Id<Session>, val startedAt: Instant, val finishedAt: Instant? = null,
    val closedBy: String? = null, val routineId: Id<Routine>? = null, val historyRoutineId: Id<Routine>? = routineId,
    val plan: PlanSnapshot? = null, val displayName: String? = null, val unreadablePlan: Json? = null,
    val planRevision: Int? = null, val routineRevision: Int? = null) : Writable<Session> {
    val isOpen: Boolean get() = finishedAt == null
    val name: String? get() = displayName ?: plan?.routine
    val planUnreadable: Boolean get() = unreadablePlan != null
    override fun fields(): Map<String, Json> = mapOf("startedAt" to Json.of(startedAt.ms), "finishedAt" to (finishedAt?.ms?.let(Json::of) ?: Json.Null),
        "closedBy" to (closedBy?.let(Json::of) ?: Json.Null), "routineId" to (routineId?.json ?: Json.Null),
        "historyRoutineId" to (historyRoutineId?.json ?: Json.Null), "plan" to (unreadablePlan ?: plan?.json ?: Json.Null), "displayName" to (displayName?.let(Json::of) ?: Json.Null))
    companion object : WritableType<Session>, RemovableType<Session> {
        override val type = Gym.Types.session
        override val scope = ScopeRef(Gym.scope)
        override val heldRemoval = true
        override fun decode(f: Fields): Session {
            var unreadablePlan: Json? = null
            val plan = try { PlanSnapshot.decode(f.json("plan")) } catch (error: DecodeError) { unreadablePlan = f.json("plan"); null }
            return Session(Id(f.id, this), f.instant("startedAt"), f.optionalInstant("finishedAt"), f.optionalString("closedBy"),
                f.optionalRef("routineId", Routine), f.optionalRef("historyRoutineId", Routine), plan, f.optionalString("displayName"), unreadablePlan,
                f.optionalInt("planRevision"), f.optionalInt("routineRevision"))
        }
        override val checks = listOf(
            Check<Session>("plan") { value, _ ->
                value.copy(plan = value.plan?.let { it.copy(entries = WorkoutPlanRules.entries.apply(it.entries, Path("plan.entries")) { entry, _ -> entry }) })
            },
        )
    }
}

class VolumePart(val id: String, weightKg: Double?, reps: Int?, loadCount: Int?) {
    val kg: Double? = run {
        if (weightKg == null || !weightKg.isFinite() || reps == null || reps <= 0 || loadCount == null || loadCount <= 0) return@run null
        val lifted = maxOf(weightKg, 0.0) * reps
        if (!lifted.isFinite()) return@run null
        val volume = lifted * loadCount
        volume.takeIf { it.isFinite() }
    }
}

data class TrainingSet(override val id: Id<TrainingSet>, val sessionId: Id<Session>, val exerciseId: Id<Exercise>,
    val weightKg: Double, val reps: Int, val note: String = "",
    val completedAt: Instant, val setNumber: Int? = null) : Writable<TrainingSet> {
    override fun fields(): Map<String, Json> = mapOf("sessionId" to sessionId.json, "exerciseId" to exerciseId.json, "weightKg" to Json.of(weightKg),
        "reps" to Json.of(reps), "note" to Json.of(note), "completedAt" to Json.of(completedAt.ms))
    val volumeKg: Double? get() = VolumePart(id.json.jcs, weightKg, reps, 1).kg
    fun volumeFor(exercise: Exercise?): Double? = VolumePart(id.json.jcs, weightKg, reps, exercise?.loadCount).kg
    val e1rm: Double? get() = GymEstimate.value(weightKg, reps)
    companion object : WritableType<TrainingSet>, RemovableType<TrainingSet> {
        override val type = Gym.Types.set
        override val scope = ScopeRef(Gym.scope)
        override val heldRemoval = true
        override fun decode(f: Fields) = TrainingSet(Id(f.id, this), f.ref("sessionId", Session), f.ref("exerciseId", Exercise), f.double("weightKg"),
            f.int("reps"), f.string("note", ""), f.instant("completedAt"), f.serial("setNumber") ?: f.optionalInt("setNumber"))
        override val checks = listOf(
            Check<TrainingSet>("weightKg") { value, _ -> value.copy(weightKg = SetRules.weightKg.apply(value.weightKg, Path("weightKg"))) },
            Check<TrainingSet>("reps") { value, _ -> value.copy(reps = SetRules.reps.apply(value.reps, Path("reps"))) },
            Check<TrainingSet>("note") { value, _ -> value.copy(note = SetRules.note.apply(value.note, Path("note"))) },
            Check<TrainingSet>("completedAt") { value, _ -> SessionRules.instant(value.completedAt, "set.completedAt", Path("completedAt")); value },
        )
    }
}

// A.2's load bound: every load a write enters, a set's, a routine target's and a proposal line's alike, lies within
// ±2,000 kg once rounded to the cent. A load a row already holds stands, as the floor leaves it.
object LoadBound {
    const val maxKg = 2000.0
    fun held(weightKg: Double, rule: String, at: Path) {
        if (weightKg > maxKg) throw Violation(rule, at, Violation.Reason.Above(maxKg))
        if (weightKg < -maxKg) throw Violation(rule, at, Violation.Reason.Below(-maxKg))
    }
}

object SetRules {
    val weightKg = NumberSpec("set.weightKg", quantum = 0.01)
    val reps = NumberSpec("set.reps", 1.0, 500.0, integer = true)
    val note = TextSpec("set.note", MeasureUnit.bytes, 0, 4000, trim = false, nfc = false)
    const val loadBound = "set.loadBound"
    const val loadFloor = "set.loadFloor"
    val rules = listOf(weightKg, reps, note).map(Rule::local) + Rule.local("set.completedAt", Gym.Types.set) +
        Rule.local(loadBound, Gym.Types.set) + Rule.local(loadFloor, Gym.Types.set)
    // The load a write enters for a set, rounded to the cent, or null where it leaves the set at the movement and load it
    // was recorded with: a recorded fact the load rules never refuse.
    fun enteredLoad(entered: TrainingSet, recorded: List<TrainingSet>, at: Path): Double? {
        val load = weightKg.apply(entered.weightKg, at)
        return if (recorded.any { it.id == entered.id && it.exerciseId == entered.exerciseId && it.weightKg == load }) null else load
    }
    // A load a write enters lies within the bound, whoever enters it: a replay of recorded facts included.
    fun bounded(entered: TrainingSet, recorded: List<TrainingSet>, at: Path) {
        enteredLoad(entered, recorded, at)?.let { LoadBound.held(it, loadBound, at) }
    }
    // A load a person enters now meets its movement's floor; a movement the catalogue lacks is the log's to refuse.
    fun floored(entered: TrainingSet, recorded: List<TrainingSet>, catalogue: Catalogue, at: Path) {
        enteredLoad(entered, recorded, at)?.let { catalogue.find(entered.exerciseId)?.floored(it, loadFloor, at) }
    }
    fun nextNumber(sets: List<TrainingSet>, sessionId: Id<Session>, exerciseId: Id<Exercise>): Int? {
        val last = sets.filter { it.sessionId == sessionId && it.exerciseId == exerciseId }.maxOfOrNull { it.setNumber ?: 0 } ?: 0
        return if (last == Int.MAX_VALUE) null else last + 1
    }
}

object SessionRules {
    const val staleAfterMs = 4L * 60 * 60 * 1000
    const val maxClockAheadMs = 5L * 60 * 1000
    const val maxInstantMs = 253402300799000L
    fun instant(value: Instant, rule: String, path: Path) {
        if (value.ms <= 0) throw Violation(rule, path, Violation.Reason.Below(1.0))
        if (value.ms > maxInstantMs) throw Violation(rule, path, Violation.Reason.Above(maxInstantMs.toDouble()))
    }
    fun lastActivity(session: Session, sets: List<TrainingSet>): Instant =
        sets.filter { it.sessionId == session.id }.maxOfOrNull { it.completedAt } ?: session.startedAt
    fun autoCloseAt(session: Session, sets: List<TrainingSet>, now: Instant): Instant? {
        if (!session.isOpen) return null
        val last = lastActivity(session, sets)
        return last.takeIf { now.ms - it.ms >= staleAfterMs }
    }
    fun drawn(session: Session, sets: List<TrainingSet>, now: Instant): Session =
        autoCloseAt(session, sets, now)?.let { session.copy(finishedAt = it, closedBy = "stale") } ?: session
    // A finish lands inside the instant bounds, never before the workout's start or its last set.
    fun canFinishAt(session: Session, sets: List<TrainingSet>, at: Instant): Boolean =
        at.ms > 0 && at.ms <= maxInstantMs && at >= session.startedAt && at >= lastActivity(session, sets)
    fun canStartAt(at: Instant, now: Instant): Boolean = at.ms > 0 && at.ms <= maxInstantMs && at.ms - now.ms <= maxClockAheadMs
    fun lateSetLands(session: Session, completedAt: Instant): Boolean {
        val finish = session.finishedAt ?: return true
        return session.closedBy == "stale" && completedAt.ms <= finish.ms + staleAfterMs
    }
    fun finish(session: Session, sets: List<TrainingSet>, at: Instant): Session {
        if (!canFinishAt(session, sets, at)) throw Violation("session.finishedAt", Path("finishedAt"), Violation.Reason.Custom("badInstant"))
        val finish = session.finishedAt
        if (finish == null) return session.copy(finishedAt = at, closedBy = "finish")
        if (session.closedBy != "stale") return session
        return session.copy(finishedAt = if (at.ms > finish.ms + staleAfterMs) finish else maxOf(finish, at), closedBy = "finish")
    }
    fun crosses(startedAt: Instant, finishedAt: Instant, other: Session): Boolean {
        val otherFinish = other.finishedAt ?: return false
        val end = maxOf(finishedAt.ms, startedAt.ms + 1)
        val otherEnd = maxOf(otherFinish.ms, other.startedAt.ms + 1)
        return startedAt.ms < otherEnd && other.startedAt.ms < end
    }
}

data class TrainingLog(val sessions: List<Session>, val sets: List<TrainingSet>, val catalogue: Catalogue, val moment: Moment, val firstPullComplete: Boolean = true) {
    constructor(read: Reader) : this(read.repository(Session).all(works.windmill.sync.api.ViewMode.drawn), read.repository(TrainingSet).all(works.windmill.sync.api.ViewMode.drawn), Catalogue(read), read.moment, read.firstPullComplete())
    val drawnSessions: List<Session> get() = sessions.map { SessionRules.drawn(it, sets, moment.now) }
        .sortedWith(compareByDescending<Session> { it.startedAt }.thenBy { it.id })
    val open: Session? get() = drawnSessions.firstOrNull { it.isOpen }
    val liveHint: Boolean get() = open != null
    private val setsBySession by lazy(LazyThreadSafetyMode.NONE) {
        val known = sessions.map { it.id }.toSet()
        sets.filter { it.sessionId in known }.sortedWith(compareBy({ it.completedAt }, { it.id })).groupBy { it.sessionId }
    }
    fun sets(session: Id<Session>): List<TrainingSet> = setsBySession[session].orEmpty()
    fun volumeKg(session: Id<Session>): Double? = GymVolume.of(sets(session), catalogue)
    fun topE1rm(session: Id<Session>): Double? = GymEstimate.top(sets(session))
}
