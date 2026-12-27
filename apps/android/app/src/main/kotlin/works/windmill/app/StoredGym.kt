package works.windmill.app

import works.windmill.core.GymAnswer
import works.windmill.core.GymEnd as StoredEnd
import works.windmill.core.GymRecord
import works.windmill.core.GymRefusal
import works.windmill.core.HeldMovement
import works.windmill.core.HeldProgram
import works.windmill.core.HeldRoutine
import works.windmill.core.MintedId
import works.windmill.core.MovementLoading
import works.windmill.core.MovementPattern
import works.windmill.core.NameFault as StoredFault
import works.windmill.core.PlanLine as StoredLine
import works.windmill.core.PlanSet
import works.windmill.core.TypedMovement
import works.windmill.core.TypedRoutine
import works.windmill.core.gymLimits
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.Limits
import works.windmill.gym.routines.Movement
import works.windmill.gym.routines.MovementChange
import works.windmill.gym.routines.NameFault
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.Program
import works.windmill.gym.routines.ProgramRules
import works.windmill.gym.routines.Refusal
import works.windmill.gym.routines.Routine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget

// The gym in the phone's store.
class StoredGym(private val phone: PhoneDevice) : GymStore {
    private val lane = phone.Lane()

    override suspend fun read(): GymMoment? {
        val (moment, turn) = lane.ask { device ->
            val read = device.gym()
            read.program?.let(::Moment) to read.turn
        }
        phone.tell(turn)

        return moment
    }

    private inner class Moment(private val held: HeldProgram) : GymMoment {
        override val program = StoredProgram(held)

        override suspend fun newRoutineId() = minted(lane.ask { it.mintRoutineId(held) })

        override suspend fun newMovementId() = minted(lane.ask { it.mintMovementId(held) })

        override suspend fun save(save: RoutineSave): GymEnd {
            val typed = TypedRoutine(
                save.id,
                isNew = save.opened == null,
                save.name,
                save.lines.map(::storedLine),
                save.movements.map(::typedMovement),
            )

            return end(lane.ask { it.saveRoutine(held, typed) }, hasLines = save.lines.isNotEmpty())
        }

        override suspend fun delete(routine: String) = end(lane.ask { it.deleteRoutine(held, routine) }, hasLines = true)

        private fun minted(id: MintedId): String? {
            phone.tell(id.turn)

            return id.id
        }

        private fun end(answer: GymAnswer, hasLines: Boolean): GymEnd {
            phone.tell(answer.turn)

            return when (val end = answer.end) {
                StoredEnd.Done -> GymEnd.Done
                is StoredEnd.Refused -> GymEnd.Refused(refusal(end.refusal, hasLines))
                StoredEnd.NotWritten -> GymEnd.NotWritten
                StoredEnd.NotKnown -> GymEnd.NotKnown
            }
        }
    }
}

// The rules a form asks as it is filled in, by the library.
object LibraryRules : ProgramRules {
    override val limits by lazy {
        val limits = gymLimits()
        Limits(
            nameLength = limits.nameLength.toInt(),
            movements = limits.lines.toInt(),
            sets = limits.sets.toInt(),
            reps = limits.reps.toInt(),
            loadKg = limits.loadKg.toInt(),
            loadDecimals = limits.loadDecimals.toInt(),
        )
    }

    override fun nameFault(typed: String, before: String?): NameFault? {
        if (typed == before) return null

        return when (works.windmill.core.nameFault(typed)) {
            StoredFault.BLANK -> NameFault.Missing
            StoredFault.TOO_LONG -> NameFault.TooLong
            null -> null
        }
    }

    override fun takesAssistance(equipment: Equipment, isPair: Boolean) =
        works.windmill.core.takesAssistance(loading(equipment, isPair))
}

private class StoredProgram(private val held: HeldProgram) : Program {
    override val routines = held.routines().map(::shownRoutine)
    override val movements = held.movements(words = "").map(::shownMovement)

    // The log tells them, in step 13 of android.md §12.
    override val foremost = emptyList<Movement>()

    private val byId = movements.associateBy(Movement::id)

    override fun movement(id: String) = byId[id]

    override fun search(words: String) = held.movements(words).mapNotNull { byId[it.id] }
}

private fun shownRoutine(held: HeldRoutine) = Routine(held.id, held.name, held.lines.map(::shownLine))

private fun shownLine(held: StoredLine) = PlanLine(
    held.movement,
    held.sets.orEmpty().map { SetTarget(it.reps?.toInt(), it.loadKg) },
    held.restSeconds?.toInt(),
)

private fun storedLine(line: PlanLine) = StoredLine(
    line.movement,
    line.sets.map { PlanSet(it.reps?.toUInt(), it.loadKg) }.ifEmpty { null },
    line.restSeconds?.toUInt(),
)

private fun shownMovement(held: HeldMovement): Movement {
    val equipment = when (held.loading) {
        MovementLoading.BARBELL -> Equipment.Barbell
        MovementLoading.ONE_DUMBBELL, MovementLoading.PAIR_OF_DUMBBELLS -> Equipment.Dumbbell
        MovementLoading.MACHINE -> Equipment.Machine
        MovementLoading.CABLE -> Equipment.Cable
        MovementLoading.BODYWEIGHT -> Equipment.Bodyweight
        MovementLoading.KETTLEBELL -> Equipment.Kettlebell
        MovementLoading.OTHER -> Equipment.Other
    }

    return Movement(held.id, held.name, equipment, isPair = held.loading != MovementLoading.ONE_DUMBBELL, held.formerNames)
}

private fun loading(equipment: Equipment, isPair: Boolean): MovementLoading = when (equipment) {
    Equipment.Barbell -> MovementLoading.BARBELL
    Equipment.Dumbbell -> if (isPair) MovementLoading.PAIR_OF_DUMBBELLS else MovementLoading.ONE_DUMBBELL
    Equipment.Machine -> MovementLoading.MACHINE
    Equipment.Cable -> MovementLoading.CABLE
    Equipment.Bodyweight -> MovementLoading.BODYWEIGHT
    Equipment.Kettlebell -> MovementLoading.KETTLEBELL
    Equipment.Other -> MovementLoading.OTHER
}

// The form asks for no pattern, so a person's own movement is an isolation, as on the iPhone.
private fun typedMovement(change: MovementChange): TypedMovement {
    val movement = change.movement
    val loading = loading(movement.equipment, movement.isPair)

    return when (change.opened) {
        null -> TypedMovement.New(movement.id, movement.name, MovementPattern.ISOLATION, loading)
        else -> TypedMovement.Edited(movement.id, movement.name, loading)
    }
}

private fun refusal(refusal: GymRefusal, hasLines: Boolean): Refusal = when (refusal) {
    GymRefusal.NameBlank, GymRefusal.NameTooLong -> Refusal.Name
    GymRefusal.LineCount -> if (hasLines) Refusal.TooManyMovements else Refusal.NoMovement
    is GymRefusal.SetCount, is GymRefusal.LoadBound -> Refusal.Targets
    is GymRefusal.LoadFloor -> Refusal.LoadUnderZero
    is GymRefusal.Gone -> when (refusal.record) {
        is GymRecord.Routine -> Refusal.Gone
        is GymRecord.Movement, is GymRecord.Workout, is GymRecord.Set -> Refusal.Other
    }
    is GymRefusal.Stale -> Refusal.ChangedElsewhere
    GymRefusal.OtherRoutines, is GymRefusal.Taken -> Refusal.Other
    // Only an act on a workout is refused by these.
    is GymRefusal.WorkoutOpen, is GymRefusal.WorkoutFinished, GymRefusal.WorkoutUndated, is GymRefusal.MovementUnknown,
    GymRefusal.Reps, GymRefusal.NoteTooLong, GymRefusal.SetLoadBound, GymRefusal.SetLoadFloor, GymRefusal.SetsSpent,
    GymRefusal.PlanAbsent, is GymRefusal.MovementAbsent, is GymRefusal.MovementLogged, GymRefusal.MovementRepeated,
    GymRefusal.OtherMovements -> Refusal.Other
}
