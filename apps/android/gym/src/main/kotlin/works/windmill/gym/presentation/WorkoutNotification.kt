package works.windmill.gym.presentation

import kotlinx.serialization.Serializable
import works.windmill.gym.R
import works.windmill.gym.domain.sync.Prefill
import works.windmill.platform.i18n.Words

@Serializable
data class WorkoutMoment(val wallMs: Long, val elapsedMs: Long, val bootId: String) {
    fun reconciled(now: WorkoutMoment): WorkoutMoment? {
        if (bootId == now.bootId && elapsedMs <= now.elapsedMs) return this
        val age = now.wallMs - wallMs
        if (age !in 0..AutoClose.AFTER_MS) return null
        return WorkoutMoment(wallMs, now.elapsedMs - age, now.bootId)
    }
}

fun interface WorkoutClock {
    fun now(): WorkoutMoment
}

@Serializable
data class WorkoutKey(val ownerKey: String, val sessionId: String)

@Serializable
data class WorkoutRack(
    val exerciseId: String,
    val weightKg: Double,
    val reps: Int,
    val basisSetCount: Int,
    val edited: Boolean,
    val revision: Long,
)

@Serializable
data class LogSetOffer(
    val key: WorkoutKey,
    val id: String,
    val rackRevision: Long,
    val exerciseId: String,
    val workingOrdinal: Int,
    val weightKg: Double,
    val reps: Int,
)

// The card's words: the routine's own name or the app's for a workout without one, the movement in hand, what the rack holds, and where the count stands.
data class WorkoutNotification(
    val key: WorkoutKey,
    val heading: Words,
    val doing: Words,
    val racked: Words,
    val counted: Words,
    val offer: LogSetOffer?,
    val hidden: Boolean,
    val sinceSetAtMs: Long,
) {
    constructor(key: WorkoutKey, session: Session, movement: Words, sets: List<TrainingSet>,
        state: WorkoutState, ready: Boolean) : this(
        key, session.plan?.routine?.let(Words::Plain) ?: Readout.freeWorkout, movement,
        state.rack?.let { Words.Message(R.string.gym_notification_rack, listOf(Readout.weight(it.weightKg), it.reps)) }
            ?: Words.Message(R.string.gym_notification_rack_open),
        LiveLines.counted(LiveLines.setCount(sets.filter { it.exerciseId == state.rack?.exerciseId }),
            state.rack?.exerciseId?.let { session.plan?.entry(it) }),
        state.offer.takeIf { ready }, state.hidden,
        sets.maxOfOrNull { it.completedAtMs } ?: session.startedAtMs,
    )
}

data class LogSetCommand(val key: WorkoutKey, val offerId: String)

sealed interface LogSetAcceptance {
    data class Accepted(val setId: String) : LogSetAcceptance
    data object Stale : LogSetAcceptance
    data class Unavailable(val why: Words) : LogSetAcceptance
    // The log's rules refused the set, in their words: nothing was logged and the workout logs the next one.
    data class Refused(val why: Words) : LogSetAcceptance
}

sealed interface WorkoutChange {
    data object Saved : WorkoutChange
    data object Stale : WorkoutChange
    data class Unavailable(val why: Words) : WorkoutChange
}

@Serializable
data class WorkoutEvent(val id: String, val origin: WorkoutMoment)

@Serializable
data class WorkoutState(
    val version: Int = 1,
    val revision: Long = 0,
    val bootId: String? = null,
    val started: WorkoutMoment? = null,
    val rack: WorkoutRack? = null,
    val editedRacks: Map<String, WorkoutRack> = emptyMap(),
    val offer: LogSetOffer? = null,
    val consumed: Set<String> = emptySet(),
    val editorOpen: Boolean = false,
    val hidden: Boolean = false,
) {
    init { require(version == 1) { "The workout controls use an unsupported format." } }

    fun invalidate(): WorkoutState = copy(revision = revision + 1,
        rack = rack?.copy(revision = revision + 1), offer = null)

    fun redial(movement: String, count: Int, prefill: Prefill): WorkoutState {
        val previous = rack
        if (previous?.exerciseId == movement && previous.basisSetCount == count &&
            (previous.edited || (previous.weightKg == prefill.weightKg && previous.reps == prefill.reps))) return this
        val saved = if (previous?.edited == true && previous.exerciseId != movement) {
            editedRacks + (previous.exerciseId to previous)
        } else editedRacks
        val draft = saved[movement]?.takeIf { it.exerciseId == movement && it.basisSetCount == count && it.edited }
        val next = invalidate()
        return next.copy(
            rack = draft?.copy(revision = next.revision) ?: WorkoutRack(movement, prefill.weightKg, prefill.reps, count, false, next.revision),
            editedRacks = if (draft == null) saved - movement else saved,
        )
    }

    fun edit(weightKg: Double, reps: Int): WorkoutState {
        val current = rack ?: return this
        val next = if (current.weightKg == weightKg && current.reps == reps) this else invalidate()
        val edited = current.copy(weightKg = weightKg, reps = reps, edited = true, revision = next.revision)
        return next.copy(rack = edited, editedRacks = next.editedRacks + (current.exerciseId to edited))
    }

    fun editor(open: Boolean): WorkoutState {
        if (open == editorOpen) return this
        return invalidate().copy(editorOpen = open)
    }

    fun visibility(hide: Boolean): WorkoutState {
        if (hide == hidden) return this
        return invalidate().copy(hidden = hide)
    }

    fun reconcile(now: WorkoutMoment): WorkoutState =
        if (bootId == now.bootId) this else invalidate().copy(bootId = now.bootId)

    fun offered(key: WorkoutKey, ordinal: Int, ready: Boolean, id: String): WorkoutState {
        val current = rack
        if (!ready || editorOpen || current == null || !LoggedSetLimits.permits(current.weightKg, current.reps)) {
            return if (offer == null) this else invalidate()
        }
        val previous = offer
        if (previous != null && previous.key == key && previous.rackRevision == current.revision &&
            previous.workingOrdinal == ordinal && previous.id !in consumed) return this
        require(id !in consumed) { "The next set needs a new identity." }
        return copy(offer = LogSetOffer(key, id, current.revision, current.exerciseId, ordinal, current.weightKg, current.reps))
    }

    fun accepts(command: LogSetCommand): Boolean = offer?.let {
        LoggedSetLimits.permits(it.weightKg, it.reps) && it.key == command.key && it.id == command.offerId && it.id !in consumed && !editorOpen &&
            rack?.revision == it.rackRevision && rack.exerciseId == it.exerciseId
    } == true

    fun consume(command: LogSetCommand): WorkoutState {
        require(accepts(command))
        val next = invalidate()
        val current = requireNotNull(next.rack)
        return next.copy(consumed = consumed + command.offerId,
            rack = current.copy(edited = false), editedRacks = editedRacks - current.exerciseId)
    }
}
