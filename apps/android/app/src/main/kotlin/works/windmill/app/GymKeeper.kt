package works.windmill.app

import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import works.windmill.coach.CoachCalls
import works.windmill.coach.TalkWork
import works.windmill.gym.Gym
import works.windmill.gym.coach.Coach
import works.windmill.gym.coach.CoachWork
import works.windmill.gym.log.LogWork
import works.windmill.gym.log.Logs
import works.windmill.gym.log.WeightLimits
import works.windmill.gym.nottaken.NotTaken
import works.windmill.gym.nottaken.NotTakenWork
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramRules
import works.windmill.gym.routines.ProgramStore
import works.windmill.gym.routines.ProgramWork
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.sharing.WorkoutSharing
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.WorkoutRules
import works.windmill.gym.workout.WorkoutWork
import works.windmill.gym.workout.Workouts
import works.windmill.shell.SignInOffer

// The gym while the app lives: read as a person comes to it, after each write and as the store changes by itself. It
// outlives every screen, so what was being saved as the last one went is saved.
class GymKeeper(
    store: GymStore,
    coachStore: GymCoachStore,
    rules: ProgramRules,
    workoutRules: WorkoutRules,
    weightLimits: () -> WeightLimits,
    outside: GymOutside,
    private val sharing: () -> WorkoutSharing,
    private val scope: CoroutineScope,
    private val wayToKeep: (SignInOffer) -> (() -> Unit)? = { null },
    private val coachCalls: () -> CoachCalls = { CoachCalls() },
) : ProgramStore, ProgramRules by rules, Training {
    private val newest = NewestGym(store, outside)
    private val workouts = WorkoutKeeper(newest, workoutRules)
    private val work = ProgramWork(this, scope)
    private val workoutWork = WorkoutWork(workouts, scope)
    private val logWork = LogWork(LogKeeper(newest, weightLimits), scope)
    private val notTakenWork = NotTakenWork(NotTakenKeeper(newest), scope)
    private val coach = GymCoachKeeper(coachStore, newest, workoutRules::now)
    private val talkWork = TalkWork(coach, scope)
    private val coachWork = CoachWork(coach, scope)

    // None until the gym is read for the first time. A `wayToKeep` leads to an account for as long as nobody is signed in.
    val gym: Gym? by derivedStateOf {
        newest.moment?.let { now ->
            val workouts = Workouts(newest.workout, workoutWork, newest.isWorkoutRead, wayToKeep(SignInOffer.KeepLog))
            Gym(
                now.program,
                work,
                workouts,
                Logs(newest.log, logWork, sharing()),
                coach.talks?.let { Coach(it, talkWork, coachWork, coachCalls(), wayToKeep(SignInOffer.KeepRoutines)) },
                NotTaken(now.notTaken.workouts, now.notTaken::trouble, notTakenWork),
                now.refused,
                closeRefused = { closeRefused(now) },
            )
        }
    }

    // It could not be read, and nothing of it is there to show.
    var isShut by mutableStateOf(false)
        private set

    // One that is open or its receipt stands before the person.
    var isWorkoutInFront by mutableStateOf(false)

    override val isUnderWay get() = isWorkoutInFront || newest.workout != null

    // A person has come to the gym, or asks for it once more.
    fun look() {
        scope.launch {
            isShut = !newest.read() && newest.moment == null
            newest.readRest()
        }
    }

    // The store has changed by itself, which matters once anybody has come to the gym.
    suspend fun readAgain() {
        if (newest.moment != null) newest.read()
    }

    // Whether there is a gym to show then.
    suspend fun readNow(): Boolean {
        newest.read()

        return newest.moment != null
    }

    fun followSignIn() = talkWork.followSignIn()

    // Whoever was signed in has left, and what was typed for Coach goes from the screen with them.
    fun forgetQuestions() = talkWork.forgetQuestions()

    // For what stands outside the app, which may be the first to ask in this process. It shows the open workout alone, which
    // the first reading tells whole.
    override suspend fun readOnce() {
        if (newest.moment == null) newest.read()
    }

    suspend fun logOutside(workout: String, set: NewSet): LoggedOutside {
        readOnce()

        return workouts.logOutside(workout, set)
    }

    // What `told` tells, as the person read it there: a newer one is not closed with it. It outlives the page it was closed on.
    private suspend fun closeRefused(told: GymMoment): Boolean = scope.async {
        val end = newest.write({ told.closeRefused() }) { _, now -> now.refused?.id != told.refused?.id }

        end == GymEnd.Done
    }.await()

    override suspend fun newRoutineId() = newest.moment?.newRoutineId()

    override suspend fun newMovementId() = newest.moment?.newMovementId()

    // It is written over the newest program, so what the editor was opened over has to stand there still.
    override suspend fun save(save: RoutineSave): Kept {
        val end = newest.write({ now -> now.program.refusal(save)?.let { GymEnd.Refused(it) } ?: now.save(save) }) { _, now ->
            now.program.holds(save)
        }

        return when (end) {
            GymEnd.Done -> Kept.Made
            is GymEnd.Refused -> Kept.Refused(end.why)
            GymEnd.NotWritten -> Kept.NotWritten
        }
    }

    override suspend fun delete(routine: String): Boolean {
        val end = newest.write({ it.delete(routine) }) { _, now -> now.program.routines.none { it.id == routine } }

        return end == GymEnd.Done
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

// Whether all of it stands.
private fun Program.holds(save: RoutineSave): Boolean {
    val routine = routines.find { it.id == save.id } ?: return false

    return routine.name == save.name.trim() && routine.lines == save.lines && save.movements.all(::holds)
}

// A name is kept without the spaces around it.
internal fun Program.holds(change: MovementChange): Boolean {
    val changed = change.movement
    val stored = movement(changed.id) ?: return false

    return stored.name == changed.name.trim() && stored.equipment == changed.equipment && stored.isPair == changed.isPair
}
