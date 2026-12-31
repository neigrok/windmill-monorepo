package works.windmill.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import works.windmill.core.Device
import works.windmill.core.DeviceStart
import works.windmill.core.Report
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.sharing.LinkEnd
import works.windmill.gym.sharing.LinkSeat
import works.windmill.gym.sharing.LinkTrouble
import works.windmill.gym.sharing.LinkWork
import works.windmill.gym.sharing.WorkoutLinks
import works.windmill.gym.sharing.WorkoutSharing
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Place
import works.windmill.journal.Echo
import works.windmill.journal.EchoStep
import works.windmill.journal.Echoes
import works.windmill.journal.Verdict

// The library over stores in this folder, as in the app.
fun phoneDevice(folder: File, tell: (Report) -> Unit = { throw AssertionError("${it.call} failed") }) =
    PhoneDevice({ Device(storesIn(folder)) }, tell)

fun storesIn(folder: File): DeviceStart {
    val backedUp = File(folder, "backed_up").apply { mkdirs() }
    val leftOut = File(folder, "left_out").apply { mkdirs() }

    return DeviceStart(backedUp.path, leftOut.path, isPresent = true, boot = "1", appVersion = "1.0.0", "/usr/share/zoneinfo")
}

// For a journal whose pages alone are looked at.
object NoEchoes : Echoes {
    override val arrivedOn = null

    override fun on(day: LocalDate) = emptyList<Echo>()

    override fun arrivalSeen() = Unit

    override suspend fun watch() = Unit

    override suspend fun areFirst() = false

    override suspend fun answer(day: LocalDate, verdict: Verdict) = false

    override suspend fun followed(echo: Echo, from: LocalDate) = Unit

    override fun tell(step: EchoStep) = Unit
}

// For a gym whose pages alone are looked at.
object NothingOutside : GymOutside {
    override suspend fun show(gym: GymMoment) = Unit
}

// For a gym whose workouts nobody shares.
object NoLinks : WorkoutLinks {
    override suspend fun make(account: String, workout: String) = LinkEnd.NotDone(LinkTrouble.NoConnection)

    override suspend fun revoke(account: String, workout: String) = LinkEnd.NotDone(LinkTrouble.NoConnection)
}

fun sharesNothing(scope: CoroutineScope) = WorkoutSharing(LinkWork(NoLinks, scope), LinkSeat())

// A workout is under way where a test says so.
class NoTraining : Training {
    override var isUnderWay by mutableStateOf(false)

    // One of an earlier process, which is known once it is read.
    var wasLeftOpen = false

    override suspend fun readOnce() {
        if (wasLeftOpen) isUnderWay = true
    }
}

// A store that opens or not, and ends a write as it is told, whether it wrote or not.
class UnsteadyGym(private val store: GymStore) : GymStore by store {
    var opens = true
    var writes = true
    var end: GymEnd<Nothing>? = null

    // How many writes were under way together at most.
    var mostAtOnce = 0
        private set
    private var underWay = 0

    // What a reading of the whole waits for once it is made, before it is told.
    var held: CompletableDeferred<Unit>? = null

    override suspend fun readFirst() = if (opens) store.readFirst()?.let(::Moment) else null

    override suspend fun read(): GymMoment? {
        val read = store.read()
        held?.await()

        return read?.takeIf { opens }?.let(::Moment)
    }

    inner class Moment(private val moment: GymMoment) : GymMoment by moment {
        override val workout = InWorkout(moment.workout)
        override val log = InLog(moment.log)

        override suspend fun save(save: RoutineSave) = ended { moment.save(save) }

        override suspend fun delete(routine: String) = ended { moment.delete(routine) }

        override suspend fun closeRefused() = ended { moment.closeRefused() }
    }

    inner class InWorkout(private val moment: WorkoutMoment) : WorkoutMoment by moment {
        override suspend fun start(routine: String?) = ended { moment.start(routine) }

        override suspend fun log(workout: String, set: NewSet, movesOn: Boolean) = ended { moment.log(workout, set, movesOn) }

        override suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String) =
            ended { moment.fix(workout, opened, lift, note) }

        override suspend fun delete(workout: String, set: String) = ended { moment.delete(workout, set) }

        override suspend fun change(workout: String, opened: PlanLine, plan: PlanLine) =
            ended { moment.change(workout, opened, plan) }

        override suspend fun swap(workout: String, opened: PlanLine, plan: PlanLine, to: Movement, isNew: Boolean) =
            ended { moment.swap(workout, opened, plan, to, isNew) }

        override suspend fun add(workout: String, movement: Movement, isNew: Boolean) =
            ended { moment.add(workout, movement, isNew) }

        override suspend fun remove(workout: String, movement: String) = ended { moment.remove(workout, movement) }

        override suspend fun move(workout: String, movement: String, to: Int) = ended { moment.move(workout, movement, to) }

        override suspend fun keepMovement(change: MovementChange) = ended { moment.keepMovement(change) }

        override suspend fun keepPlace(workout: String, place: Place, dialled: NewSet?) =
            ended { moment.keepPlace(workout, place, dialled) }

        override suspend fun finish(workout: String) = ended { moment.finish(workout) }

        override suspend fun discard(workout: String) = ended { moment.discard(workout) }

        override suspend fun saveToRoutine(workout: String) = ended { moment.saveToRoutine(workout) }
    }

    inner class InLog(private val moment: LogMoment) : LogMoment by moment {
        override suspend fun weigh(day: LocalDate, kg: Double) = ended { moment.weigh(day, kg) }

        override suspend fun deleteWeighIn(day: LocalDate) = ended { moment.deleteWeighIn(day) }
    }

    private suspend fun <Why> ended(write: suspend () -> GymEnd<Why>): GymEnd<Why> {
        underWay += 1
        mostAtOnce = maxOf(mostAtOnce, underWay)
        val actual = if (writes) write() else GymEnd.NotWritten
        underWay -= 1

        return end ?: actual
    }
}
