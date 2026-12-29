package works.windmill.app

import java.time.Instant
import java.time.ZoneId
import works.windmill.core.Aim as StoredAim
import works.windmill.core.Beside
import works.windmill.core.Device
import works.windmill.core.GymAnswer
import works.windmill.core.GymRecord
import works.windmill.core.GymRefusal
import works.windmill.core.HeldGym
import works.windmill.core.Library
import works.windmill.core.LineRevision
import works.windmill.core.LoggedSet as StoredSet
import works.windmill.core.PersonalRecord
import works.windmill.core.PlanOffer
import works.windmill.core.Rack
import works.windmill.core.RackMovement
import works.windmill.core.RackSet
import works.windmill.core.Receipt as StoredReceipt
import works.windmill.core.ReceiptMovement
import works.windmill.core.RecordKind as StoredKind
import works.windmill.core.SetValues
import works.windmill.core.WorkoutEdit
import works.windmill.core.WorkoutState
import works.windmill.core.loadSteps
import works.windmill.core.setLimits
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.workout.Aim
import works.windmill.gym.workout.AimedLoad
import works.windmill.gym.workout.Comparison
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.LoadStep
import works.windmill.gym.workout.LoggedSet
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.PlanChange
import works.windmill.gym.workout.Receipt
import works.windmill.gym.workout.ReceiptLine
import works.windmill.gym.workout.Record
import works.windmill.gym.workout.RecordKind
import works.windmill.gym.workout.Saving
import works.windmill.gym.workout.SetAhead
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutLimits
import works.windmill.gym.workout.WorkoutMovement
import works.windmill.gym.workout.WorkoutRefusal
import works.windmill.gym.workout.WorkoutRules

// The workout in the phone's store, as one moment of the gym holds it.
class StoredWorkout(private val held: HeldGym, private val writes: GymWrites) : WorkoutMoment {
    private val state = held.workout()

    override val isRead = state != WorkoutState.NotRead

    override val open = when (state) {
        is WorkoutState.Open -> shownWorkout(state.rack)
        WorkoutState.NoneOpen, WorkoutState.NotRead -> null
    }

    override suspend fun start(routine: String?) = write { it.startWorkout(held, routine) }

    override suspend fun log(workout: String, set: NewSet, movesOn: Boolean) =
        write { it.logSet(held, workout, rackSet(set), movesOn) }

    override suspend fun fix(workout: String, opened: LoggedSet, lift: Lift, note: String) = write {
        it.correctSet(held, workout, opened.id, values(opened.lift, opened.note), values(lift, note))
    }

    override suspend fun delete(workout: String, set: String) = write { it.deleteSet(held, workout, set) }

    override suspend fun change(workout: String, opened: PlanLine, plan: PlanLine) =
        edit(workout, WorkoutEdit.Retarget(storedLine(opened), storedLine(plan)))

    override suspend fun swap(workout: String, opened: PlanLine, plan: PlanLine, to: Movement, isNew: Boolean) =
        edit(workout, WorkoutEdit.Swap(storedLine(opened), storedLine(plan), to.id), made = to.takeIf { isNew })

    override suspend fun add(workout: String, movement: Movement, isNew: Boolean) =
        edit(workout, WorkoutEdit.Add(movement.id), made = movement.takeIf { isNew })

    override suspend fun remove(workout: String, movement: String) = edit(workout, WorkoutEdit.Remove(movement))

    override suspend fun move(workout: String, movement: String, to: Int) =
        edit(workout, WorkoutEdit.Move(movement, to.toUInt()))

    override suspend fun keepMovement(change: MovementChange) = write { it.saveMovement(held, typedMovement(change)) }

    override suspend fun keepPlace(workout: String, place: Place, dialled: NewSet?) =
        edit(workout, WorkoutEdit.StandAt(place.movement, place.isHidden, dialled?.let(::rackSet)))

    override suspend fun finish(workout: String) = write { it.finishWorkout(held, workout) }

    override suspend fun discard(workout: String) = write { it.discardWorkout(held, workout) }

    override suspend fun saveToRoutine(workout: String) = write { it.keepPlan(held, workout) }

    private suspend fun edit(workout: String, edit: WorkoutEdit, made: Movement? = null) =
        write { it.editWorkout(held, workout, edit, made?.let(::madeMovement)) }

    private suspend fun write(call: (Device) -> GymAnswer) = writes.write(call, ::workoutRefusal)

    private fun rackSet(set: NewSet) =
        RackSet(set.movement, set.number.toUInt(), set.lift.loadKg, set.lift.reps.toUInt())

    private fun values(lift: Lift, note: String) = SetValues(lift.loadKg, lift.reps.toUInt(), note)
}

// What the rack asks as it is used, by the library.
class LibraryWorkoutRules(private val phone: PhoneDevice) : WorkoutRules {
    override val limits by lazy {
        Library.load()
        val limits = setLimits()
        WorkoutLimits(reps = limits.reps.toInt(), noteBytes = limits.noteBytes.toInt())
    }

    override fun now(): Instant = phone.now()

    override fun loadSteps(loadKg: Double): List<LoadStep> {
        Library.load()

        return loadSteps(fromKg = loadKg).map { LoadStep(it.byKg, it.toKg) }
    }
}

private fun shownWorkout(rack: Rack) = Workout(
    rack.workout,
    rack.routineName,
    Instant.ofEpochMilli(rack.startedAtMs),
    rack.restingSinceMs?.let(Instant::ofEpochMilli),
    Instant.ofEpochMilli(rack.closesAtMs),
    rack.movements.map { shownMovement(it, rack.unsentSets) },
    Place(rack.selected, rack.isHidden),
)

private fun shownMovement(held: RackMovement, unsent: List<String>) = WorkoutMovement(
    // One that the gym no longer has is left with its id.
    movement = held.movement?.let(::shownMovement) ?: Movement(held.id, held.id, Equipment.Other),
    logged = held.sets.mapIndexed { at, set -> shownSet(at + 1, set, isSent = set.id !in unsent) },
    ahead = held.ahead.map { SetAhead(it.number.toInt(), it.aim?.let(::shownAim)) },
    plannedSets = held.plannedSets?.toInt(),
    isDone = held.isDone,
    restSeconds = held.restSeconds?.toInt(),
    offer = Lift(held.next.loadKg, held.next.reps.toInt()),
    plan = held.planned?.let(::shownLine) ?: PlanLine(held.id),
    mayChange = held.mayChange,
)

// Only the rack marks a set by itself. The log marks its workout.
internal fun shownSet(number: Int, held: StoredSet, isSent: Boolean = true) =
    LoggedSet(held.id, number, shownLift(held), held.note, isSent)

private fun shownLift(held: StoredSet) = Lift(held.loadKg, held.reps.toInt())

private fun shownAim(held: StoredAim): Aim {
    val load = held.loadKg?.let(AimedLoad::Known) ?: AimedLoad.FirstTime

    return Aim(load, held.reps?.toInt())
}

internal fun shownReceipt(held: StoredReceipt) = Receipt(
    workout = held.workout,
    routine = held.routineName,
    endedEarly = held.isSlight,
    minutes = held.minutes.toInt(),
    countOfSets = held.setCount.toInt(),
    volumeKg = held.volumeKg,
    record = held.record?.let { best -> shownRecord(best, held.movements.first { it.id == best.movement }) },
    lines = held.movements.map(::shownReceiptLine),
    saving = when (held.offer) {
        PlanOffer.SAVE -> Saving.Offered
        PlanOffer.ROUTINE_CHANGED -> Saving.RoutineChanged
        PlanOffer.NOTHING -> Saving.None
    },
    isFirst = held.isFirst,
)

private fun shownRecord(held: PersonalRecord, movement: ReceiptMovement) = Record(
    kind = when (held.kind) {
        StoredKind.ESTIMATE -> RecordKind.OneRepMax
        StoredKind.HEAVIEST -> RecordKind.Heaviest
        StoredKind.REPS_AT_LOAD -> RecordKind.RepsAtLoad
    },
    movement = movement.shownName,
    lift = Lift(held.loadKg, held.reps.toInt()),
    value = held.value,
    before = held.before,
    beforeOn = Instant.ofEpochMilli(held.beforeMs).atZone(ZoneId.systemDefault()).toLocalDate(),
)

private val ReceiptMovement.shownName get() = movement?.name ?: id

private fun shownReceiptLine(held: ReceiptMovement) = ReceiptLine(
    movement = held.shownName,
    lifted = held.sets.map(::shownLift),
    changes = held.revisions.map(::shownChange),
    comparison = when (val beside = held.beside) {
        is Beside.Planned -> Comparison.Planned(beside.sets.map(::shownTarget))
        is Beside.LastTime -> Comparison.LastTime(List(beside.sets.toInt()) { Lift(beside.loadKg, beside.reps.toInt()) })
        null -> null
    },
)

private fun shownChange(held: LineRevision): PlanChange = when (held) {
    LineRevision.Added -> PlanChange.Added
    LineRevision.Removed -> PlanChange.Removed
    LineRevision.Moved -> PlanChange.Moved
    is LineRevision.OneSet -> PlanChange.OneSet(held.number.toInt(), shownTarget(held.before), shownTarget(held.after))
    is LineRevision.AllSets -> PlanChange.AllSets(held.before.map(::shownTarget), held.after.map(::shownTarget))
    is LineRevision.Rest -> PlanChange.Rest(held.beforeSeconds?.toInt(), held.afterSeconds?.toInt())
}

internal fun workoutRefusal(refusal: GymRefusal): WorkoutRefusal = when (refusal) {
    GymRefusal.Reps, GymRefusal.SetLoadBound -> WorkoutRefusal.Lift
    GymRefusal.SetLoadFloor, is GymRefusal.LoadFloor -> WorkoutRefusal.LoadUnderZero
    GymRefusal.NoteTooLong -> WorkoutRefusal.Note
    is GymRefusal.OtherSet -> WorkoutRefusal.SetChanged
    is GymRefusal.MovementLogged -> WorkoutRefusal.MovementLogged
    is GymRefusal.MovementAbsent, GymRefusal.MovementRepeated -> WorkoutRefusal.PlanChanged
    is GymRefusal.SetCount, is GymRefusal.LoadBound -> WorkoutRefusal.Targets
    GymRefusal.LineCount -> WorkoutRefusal.TooManyMovements
    GymRefusal.NameBlank, GymRefusal.NameTooLong -> WorkoutRefusal.MovementName
    is GymRefusal.WorkoutOpen -> WorkoutRefusal.AlreadyOpen
    is GymRefusal.WorkoutFinished -> WorkoutRefusal.NoLongerOpen
    is GymRefusal.Gone -> when (refusal.record) {
        is GymRecord.Workout -> WorkoutRefusal.NoLongerOpen
        is GymRecord.Set -> WorkoutRefusal.SetGone
        is GymRecord.Routine -> WorkoutRefusal.RoutineGone
        is GymRecord.Movement, is GymRecord.Note, is GymRecord.Proposal -> WorkoutRefusal.Other
    }
    is GymRefusal.Stale -> when (refusal.record) {
        is GymRecord.Workout -> WorkoutRefusal.PlanChanged
        is GymRecord.Set -> WorkoutRefusal.SetChanged
        is GymRecord.Routine -> WorkoutRefusal.RoutineChanged
        is GymRecord.Movement, is GymRecord.Note, is GymRecord.Proposal -> WorkoutRefusal.Other
    }
    // No act of these screens can meet them, or a person can do nothing about them.
    GymRefusal.WorkoutUndated, is GymRefusal.MovementUnknown, GymRefusal.SetsSpent, GymRefusal.PlanAbsent,
    GymRefusal.OtherRoutines, is GymRefusal.Taken, GymRefusal.BodyWeight, GymRefusal.WeighInAhead,
    GymRefusal.NoteBlank, GymRefusal.CoachNoteTooLong, GymRefusal.NotesFull, is GymRefusal.ProposalSettled,
    is GymRefusal.ProposalOutdated -> WorkoutRefusal.Other
}
