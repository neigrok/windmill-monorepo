package works.windmill.gym.workout

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import kotlinx.coroutines.CompletableDeferred
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.ProgramFake
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget

// A workout in memory. Its time stands still until a test moves it, and its first thirty minutes are over.
class WorkoutFake(private val program: ProgramFake) : WorkoutStore {
    var time: Instant = Instant.parse("2030-06-15T12:00:00Z")
    var open by mutableStateOf<Workout?>(null)
    var isRead by mutableStateOf(true)

    // What the next acts are answered with, where that is not what they ask for, and what they wait for before.
    var refuses: WorkoutRefusal? = null
    var writes = true
    var held: CompletableDeferred<Unit>? = null

    var receipt: Receipt? = null
    val told = mutableListOf<Place>()
    var dialled: NewSet? = null

    // What was lifted last time, by the movement. Of one that is unread there is only this much to say.
    val lastTime = mutableMapOf("leg-curl" to 40.0)
    val unread = mutableSetOf<String>()

    private var routine: String? = null
    private var made = 0

    override val limits = WorkoutLimits(reps = 100, noteBytes = 50)

    override fun now() = time

    override fun loadSteps(loadKg: Double) =
        listOf(-10.0, -2.5, 2.5, 10.0).map { LoadStep(it, loadKg + it) }

    fun walked(plan: PlanLine, logged: List<LoggedSet> = emptyList(), movement: Movement? = null): WorkoutMovement {
        val lifted = movement ?: program.program.movement(plan.movement)!!
        val last = lastTime[plan.movement]
        val ahead = plan.sets.mapIndexed { at, set -> SetAhead(at + 1, Aim(aimedLoad(plan, set), set.reps)) }.drop(logged.size)
        val aimed = plan.sets.getOrNull(logged.size)

        return WorkoutMovement(
            lifted,
            logged,
            ahead = ahead.ifEmpty { listOf(SetAhead(logged.size + 1, aim = null)) },
            plannedSets = plan.sets.size.takeIf { it > 0 },
            isDone = plan.sets.isNotEmpty() && logged.size >= plan.sets.size,
            restSeconds = plan.restSeconds,
            offer = logged.lastOrNull()?.lift ?: Lift(
                aimed?.loadKg ?: last ?: if (lifted.equipment == Equipment.Bodyweight) 0.0 else 20.0,
                aimed?.reps ?: 5,
            ),
            plan,
            mayChange = logged.isEmpty(),
        )
    }

    private fun aimedLoad(plan: PlanLine, set: SetTarget): AimedLoad {
        val known = set.loadKg ?: lastTime[plan.movement]
        if (plan.movement in unread) return AimedLoad.Unread
        return if (known == null) AimedLoad.FirstTime else AimedLoad.Known(known)
    }

    fun closesAt(last: Instant): Instant = last.plus(Duration.ofHours(4))

    private suspend fun answered(workout: String?, act: (Workout) -> WorkoutRefusal?): Outcome {
        held?.await()
        if (!writes) return Outcome.NotWritten
        refuses?.let { return Outcome.Refused(it) }

        val now = open?.takeIf { it.id == workout } ?: return Outcome.Refused(WorkoutRefusal.NoLongerOpen)
        return act(now)?.let(Outcome::Refused) ?: Outcome.Made(now.id)
    }

    private fun planned(workout: Workout, movement: String, change: (WorkoutMovement) -> List<WorkoutMovement>): WorkoutRefusal? {
        if (workout.movement(movement)?.mayChange != true) return WorkoutRefusal.MovementLogged

        open = workout.copy(movements = workout.movements.flatMap { if (it.id == movement) change(it) else listOf(it) })
        return null
    }

    private fun withSets(workout: Workout, change: (List<LoggedSet>) -> List<LoggedSet>): WorkoutRefusal? {
        open = workout.copy(movements = workout.movements.map { walked(it.plan, change(it.logged), it.movement) })
        return null
    }

    override suspend fun start(routine: String?): Outcome {
        held?.await()
        if (!writes) return Outcome.NotWritten
        refuses?.let { return Outcome.Refused(it) }
        if (open != null) return Outcome.Refused(WorkoutRefusal.AlreadyOpen)

        val from = program.program.routines.find { it.id == routine }
        if (routine != null && from == null) return Outcome.Refused(WorkoutRefusal.RoutineGone)

        this.routine = routine
        val id = "workout ${++made}"
        open = Workout(id, from?.name, time, lastSetAt = null, closesAt(time), from?.lines.orEmpty().map { walked(it) }, Place(null, isHidden = false))
        return Outcome.Made(id)
    }

    override suspend fun log(workout: String, set: NewSet, movesOn: Boolean) = answered(workout) { now ->
        val movement = now.movement(set.movement)
        when {
            movement == null || movement.current.number != set.number -> WorkoutRefusal.SetChanged
            set.lift.reps !in 1..limits.reps -> WorkoutRefusal.Lift
            else -> {
                val logged = LoggedSet("set ${++made}", set.number, set.lift)
                val walked = walked(movement.plan, movement.logged + logged, movement.movement)
                open = now.copy(lastSetAt = time, movements = now.movements.map { if (it.id == walked.id) walked else it })
                null
            }
        }
    }

    override suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String) = answered(workout) { now ->
        when {
            now.movements.none { opened in it.logged } -> WorkoutRefusal.SetChanged
            lift.reps !in 1..limits.reps -> WorkoutRefusal.Lift
            else -> withSets(now) { sets -> sets.map { if (it.id == opened.id) it.copy(lift = lift, note = note) else it } }
        }
    }

    override suspend fun delete(workout: String, set: String) = answered(workout) { now ->
        withSets(now) { sets -> sets.filter { it.id != set }.mapIndexed { at, left -> left.copy(number = at + 1) } }
    }

    override suspend fun change(workout: String, opened: PlanLine, plan: PlanLine) = answered(workout) { now ->
        if (now.movement(opened.movement)?.plan != opened) return@answered WorkoutRefusal.PlanChanged
        planned(now, opened.movement) { listOf(walked(plan, movement = it.movement)) }
    }

    override suspend fun swap(workout: String, opened: PlanLine, plan: PlanLine, to: Movement, isNew: Boolean) =
        answered(workout) { now -> planned(now, opened.movement) { listOf(walked(plan.copy(movement = to.id), movement = to)) } }

    override suspend fun add(workout: String, movement: Movement, isNew: Boolean) = answered(workout) { now ->
        open = now.copy(movements = now.movements + walked(PlanLine(movement.id), movement = movement))
        null
    }

    override suspend fun remove(workout: String, movement: String) =
        answered(workout) { now -> planned(now, movement) { emptyList() } }

    override suspend fun move(workout: String, movement: String, to: Int) = answered(workout) { now ->
        val moved = now.movement(movement)!!
        val others = now.movements - moved
        open = now.copy(movements = others.take(to) + moved + others.drop(to))
        null
    }

    override suspend fun keepMovement(workout: String, change: MovementChange) = answered(workout) { now ->
        open = now.copy(movements = now.movements.map { if (it.id == change.movement.id) it.copy(movement = change.movement) else it })
        null
    }

    override suspend fun keepPlace(workout: String, place: Place, dialled: NewSet?) {
        told += place
        this.dialled = dialled
        open = open?.takeIf { it.id == workout }?.copy(place = place) ?: open
    }

    override suspend fun finish(workout: String) = answered(workout) { now ->
        open = null
        receipt = receipt ?: Receipt(
            now.id,
            now.routine,
            endedEarly = now.countOfSets < 4,
            minutes = 32,
            now.countOfSets,
            volumeKg = now.movements.sumOf { walked -> walked.logged.sumOf { it.lift.loadKg * it.lift.reps } },
            record = null,
            now.movements.map { walked -> ReceiptLine(walked.movement.name, walked.logged.map { it.lift }) },
            saving = if (now.routine == null) Saving.None else Saving.Offered,
            isFirst = false,
        )
        null
    }

    override suspend fun discard(workout: String) = answered(workout) {
        open = null
        null
    }

    override suspend fun receipt(workout: String) = receipt

    override suspend fun saveToRoutine(workout: String): Outcome {
        if (!writes) return Outcome.NotWritten
        refuses?.let { return Outcome.Refused(it) }

        val kept = program.program.routines.first { it.id == routine }
        val saved = program.save(RoutineSave(kept, kept.id, kept.name, kept.lines, emptyList()))
        return if (saved == Kept.Made) Outcome.Made(workout) else Outcome.NotWritten
    }

    override suspend fun readAgain() {
        isRead = true
    }

    companion object {
        // A best that is passed, for a receipt.
        val best = Record(RecordKind.Heaviest, "Chin-up", Lift(12.5, 8), 12.5, before = 10.0, beforeOn = LocalDate.of(2030, 4, 15))
    }
}
