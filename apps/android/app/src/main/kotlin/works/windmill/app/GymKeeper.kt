package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.gym.Gym
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramRules
import works.windmill.gym.routines.ProgramStore
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.RoutineSave

// Where the gym is kept.
interface GymStore {
    // None where it could not be read.
    suspend fun read(): GymMoment?
}

// The gym as it stood when it was read. After a write another one is read.
interface GymMoment {
    val program: Program

    suspend fun newRoutineId(): String?

    suspend fun newMovementId(): String?

    suspend fun save(save: RoutineSave): GymEnd

    suspend fun delete(routine: String): GymEnd
}

sealed interface GymEnd {
    data object Done : GymEnd

    data class Refused(val why: Refusal) : GymEnd

    data object NotWritten : GymEnd

    data object NotKnown : GymEnd
}

// The gym while the app lives: read as a person comes to it and after each write. It outlives every screen, so what was
// being saved as the last one went is saved.
class GymKeeper(private val store: GymStore, rules: ProgramRules, private val scope: CoroutineScope) :
    ProgramStore, ProgramRules by rules {
    private var moment by mutableStateOf<GymMoment?>(null)
    private val work = ProgramWork(this, scope)

    // None until the gym is read for the first time.
    val gym: Gym? by derivedStateOf { moment?.let { Gym(it.program, work) } }

    // It could not be read, and nothing of it is there to show.
    var isShut by mutableStateOf(false)
        private set

    // A person has come to the gym, or asks for it once more.
    fun look() {
        scope.launch { isShut = !read() && moment == null }
    }

    override suspend fun newRoutineId() = moment?.newRoutineId()

    override suspend fun newMovementId() = moment?.newMovementId()

    // It is written over the newest program, so what the editor was opened over has to stand there still.
    override suspend fun save(save: RoutineSave): Kept {
        val moment = moment ?: return Kept.NotWritten
        moment.program.refusal(save)?.let { return Kept.Refused(it) }

        return when (val end = moment.save(save)) {
            GymEnd.Done -> {
                read()
                Kept.Made
            }
            is GymEnd.Refused -> Kept.Refused(end.why)
            GymEnd.NotWritten -> Kept.NotWritten
            GymEnd.NotKnown -> if (read() && checkNotNull(this.moment).program.holds(save)) Kept.Made else Kept.NotWritten
        }
    }

    override suspend fun delete(routine: String): Boolean {
        val moment = moment ?: return false

        return when (moment.delete(routine)) {
            GymEnd.Done -> {
                read()
                true
            }
            is GymEnd.Refused, GymEnd.NotWritten -> false
            GymEnd.NotKnown -> read() && checkNotNull(this.moment).program.routines.none { it.id == routine }
        }
    }

    private suspend fun read(): Boolean {
        val read = store.read() ?: return false
        moment = read

        return true
    }
}

private fun Program.refusal(save: RoutineSave): Refusal? {
    val opened = save.opened
    val stored = routines.find { it.id == save.id }
    val movedOn = save.movements.any { it.opened != null && it.opened != movement(it.movement.id) }

    return when {
        opened != null && stored == null -> Refusal.Gone
        opened != null && stored != opened || movedOn -> Refusal.ChangedElsewhere
        else -> null
    }
}

// Whether all of it stands. A name is kept without the spaces around it.
private fun Program.holds(save: RoutineSave): Boolean {
    val routine = routines.find { it.id == save.id } ?: return false
    val holdsMovements = save.movements.all { (_, changed) ->
        val stored = movement(changed.id)
        stored != null && stored.name == changed.name.trim() && stored.equipment == changed.equipment && stored.isPair == changed.isPair
    }

    return routine.name == save.name.trim() && routine.lines == save.lines && holdsMovements
}
