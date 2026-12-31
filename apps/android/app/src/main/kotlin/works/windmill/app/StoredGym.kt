package works.windmill.app

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import works.windmill.core.Device
import works.windmill.core.GymAnswer
import works.windmill.core.GymEnd as StoredEnd
import works.windmill.core.GymRead
import works.windmill.core.GymRecord
import works.windmill.core.GymRefusal
import works.windmill.core.HeldGym
import works.windmill.core.HeldMovement
import works.windmill.core.HeldRoutine
import works.windmill.core.LaneName
import works.windmill.core.LastTrained as StoredTraining
import works.windmill.core.LogReach as StoredReach
import works.windmill.core.MadeMovement
import works.windmill.core.MintedId
import works.windmill.core.MovementLoading
import works.windmill.core.MovementPattern
import works.windmill.core.NameFault as StoredFault
import works.windmill.core.PlanLine as StoredLine
import works.windmill.core.PlanSet
import works.windmill.core.ReceiptState
import works.windmill.core.RefusedChange as StoredRefusedChange
import works.windmill.core.RefusedWhy
import works.windmill.core.TypedMovement
import works.windmill.core.TypedRoutine
import works.windmill.core.gymLimits
import works.windmill.gym.RefusedChange
import works.windmill.gym.RefusedSet
import works.windmill.gym.WhyRefused
import works.windmill.gym.routines.Equipment
import works.windmill.gym.routines.LastSet
import works.windmill.gym.routines.LastTrained
import works.windmill.gym.routines.Limits
import works.windmill.gym.routines.LogReach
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
import works.windmill.gym.routines.Training
import works.windmill.gym.workout.Lift

// The gym in the phone's store.
class StoredGym(private val phone: PhoneDevice) : GymStore {
    private val lane = phone.lane(LaneName.GYM)
    private val writes = GymWrites(phone, lane)

    override suspend fun readFirst() = moment { it.firstGym() }

    override suspend fun read() = moment { it.gym() }

    private suspend fun moment(read: (Device) -> GymRead): GymMoment? {
        val (moment, turn) = lane.ask { device ->
            val gym = read(device)
            gym.gym?.let(::Moment) to gym.turn
        }
        phone.tell(turn)

        return moment
    }

    override suspend fun receipt(workout: String): AskedReceipt {
        val (receipt, turn) = lane.ask { device ->
            val read = device.receipt(workout)
            val asked = when (val state = read.state) {
                is ReceiptState.Ended -> AskedReceipt.Told(shownReceipt(state.receipt))
                ReceiptState.NoneEnded -> AskedReceipt.NoneEnded
                ReceiptState.NotRead -> AskedReceipt.Unread
            }
            asked to read.turn
        }
        phone.tell(turn)

        return receipt
    }

    private inner class Moment(private val held: HeldGym) : GymMoment {
        override val program = StoredProgram(held, phone.now())
        override val workout = StoredWorkout(held, writes)
        override val log = StoredLog(held, program, phone, lane, writes)
        override val notTaken = StoredNotTaken(held, writes)
        override val routineAtHand = held.routineAtHand()?.let { id -> program.routines.find { it.id == id } }

        override val refused = held.refusedChange()?.let(::shownRefusal)

        override suspend fun newRoutineId() = minted(lane.ask { it.mintRoutineId(held) })

        override suspend fun newMovementId() = minted(lane.ask { it.mintMovementId(held) })

        override suspend fun save(save: RoutineSave): GymEnd<Refusal> {
            val typed = TypedRoutine(
                save.id,
                isNew = save.opened == null,
                save.name,
                save.lines.map(::storedLine),
                save.movements.map(::typedMovement),
            )

            return writes.write({ it.saveRoutine(held, typed) }) { refusal(it, hasLines = save.lines.isNotEmpty()) }
        }

        override suspend fun delete(routine: String) =
            writes.write({ it.deleteRoutine(held, routine) }) { refusal(it, hasLines = true) }

        override suspend fun closeRefused() = writes.write({ it.closeRefusedChange(held) }) { refusal(it, hasLines = true) }

        private fun minted(id: MintedId): String? {
            phone.tell(id.turn)

            return id.id
        }
    }
}

// The writes of the gym's one lane, each told how it ended.
class GymWrites(private val phone: PhoneDevice, private val lane: PhoneDevice.Lane) {
    suspend fun <Why> write(call: (Device) -> GymAnswer, why: (GymRefusal) -> Why): GymEnd<Why> {
        val answer = lane.ask(call)
        phone.tell(answer.turn)

        return when (val end = answer.end) {
            StoredEnd.Done -> GymEnd.Done
            is StoredEnd.Refused -> GymEnd.Refused(why(end.refusal))
            StoredEnd.NotWritten -> GymEnd.NotWritten
            StoredEnd.NotKnown -> GymEnd.NotKnown
        }
    }
}

private fun shownRefusal(refused: StoredRefusedChange) = RefusedChange(
    refused.id,
    shownWhy(refused.why),
    refused.set?.let { RefusedSet(it.movement, Lift(it.loadKg, it.reps.toInt())) },
)

internal fun shownWhy(why: RefusedWhy): WhyRefused = when (why) {
    RefusedWhy.ChangedElsewhere -> WhyRefused.ChangedElsewhere
    RefusedWhy.Gone -> WhyRefused.Gone
    RefusedWhy.ThereAlready -> WhyRefused.ThereAlready
    is RefusedWhy.Full -> WhyRefused.Full(why.cap.toInt())
    RefusedWhy.WeighInAhead -> WhyRefused.WeighInAhead
    RefusedWhy.WorkoutFinished -> WhyRefused.WorkoutFinished
    RefusedWhy.WorkoutOpen -> WhyRefused.WorkoutOpen
    RefusedWhy.WorkoutOverlap -> WhyRefused.WorkoutOverlap
    RefusedWhy.WorkoutChanged -> WhyRefused.WorkoutChanged
    RefusedWhy.WorkoutUndated -> WhyRefused.WorkoutUndated
    RefusedWhy.MovementGone -> WhyRefused.MovementGone
    RefusedWhy.MovementLogged -> WhyRefused.MovementLogged
    RefusedWhy.ProposalSettled -> WhyRefused.ProposalSettled
    RefusedWhy.ProposalOutdated -> WhyRefused.ProposalOutdated
    RefusedWhy.Other -> WhyRefused.Other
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

private class StoredProgram(private val held: HeldGym, private val now: Instant) : Program {
    private val zone = ZoneId.systemDefault()

    override val isWhole = held.isWhole()
    override val logReach = when (held.logReach()) {
        StoredReach.NOT_READ_YET -> LogReach.NotReadYet
        StoredReach.NOT_WHOLE -> LogReach.NotWhole
        StoredReach.WHOLE -> LogReach.Whole
    }
    override val today: LocalDate = now.atZone(zone).toLocalDate()
    private val listed = held.routines()
    private val trained = listed.associate { it.routine.id to it.lastTrained }
    override val routines = listed.map { shownRoutine(it.routine) }
    override val movements = held.movements(words = "").map(::shownMovement)

    private val byId = movements.associateBy(Movement::id)

    // Only the page to choose a movement asks for these two.
    override val foremost by lazy { held.foremost().mapNotNull { byId[it.id] } }
    private val lastSets by lazy {
        held.lastSets().associate { it.movement to LastSet(it.loadKg, it.reps.toInt(), daysSince(it.startedAtMs)) }
    }

    override fun lastTrained(routine: String): LastTrained = when (val trained = trained[routine]) {
        null, StoredTraining.NotKnown -> LastTrained.NotKnown
        StoredTraining.Never -> LastTrained.Never
        is StoredTraining.At -> daysSince(trained.startedAtMs)
    }

    override fun trainings(routine: String) = held.trainings(routine).map {
        val day = Instant.ofEpochMilli(it.startedAtMs).atZone(zone).toLocalDate()
        Training(it.workout, day, it.setCount.toInt(), it.movementCount.toInt())
    }

    override fun movement(id: String) = byId[id]

    override fun lastSet(movement: String) = lastSets[movement]

    override fun search(words: String) = held.movements(words).mapNotNull { byId[it.id] }

    private fun daysSince(startedAtMs: Long) = LastTrained.DaysAgo.between(Instant.ofEpochMilli(startedAtMs), now, zone)
}

internal fun shownTarget(held: PlanSet) = SetTarget(held.reps?.toInt(), held.loadKg)

internal fun shownRoutine(held: HeldRoutine) = Routine(held.id, held.name, held.lines.map(::shownLine))

internal fun shownLine(held: StoredLine) = PlanLine(
    held.movement,
    held.sets.orEmpty().map(::shownTarget),
    held.restSeconds?.toInt(),
)

internal fun storedLine(line: PlanLine) = StoredLine(
    line.movement,
    line.sets.map { PlanSet(it.reps?.toUInt(), it.loadKg) }.ifEmpty { null },
    line.restSeconds?.toUInt(),
)

internal fun shownMovement(held: HeldMovement): Movement {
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
internal fun madeMovement(movement: Movement) =
    MadeMovement(movement.id, movement.name, MovementPattern.ISOLATION, loading(movement.equipment, movement.isPair))

internal fun typedMovement(change: MovementChange): TypedMovement {
    val movement = change.movement

    return when (change.opened) {
        null -> TypedMovement.New(madeMovement(movement))
        else -> TypedMovement.Edited(movement.id, movement.name, loading(movement.equipment, movement.isPair))
    }
}

private fun refusal(refusal: GymRefusal, hasLines: Boolean): Refusal = when (refusal) {
    GymRefusal.NameBlank, GymRefusal.NameTooLong -> Refusal.Name
    GymRefusal.LineCount -> if (hasLines) Refusal.TooManyMovements else Refusal.NoMovement
    is GymRefusal.SetCount, is GymRefusal.LoadBound -> Refusal.Targets
    is GymRefusal.LoadFloor -> Refusal.LoadUnderZero
    is GymRefusal.Gone -> when (refusal.record) {
        is GymRecord.Routine -> Refusal.Gone
        is GymRecord.Movement, is GymRecord.Workout, is GymRecord.Set, is GymRecord.Note, is GymRecord.Proposal -> Refusal.Other
    }
    is GymRefusal.Stale -> Refusal.ChangedElsewhere
    GymRefusal.OtherRoutines, is GymRefusal.Taken -> Refusal.Other
    // Only an act on a workout is refused by these.
    is GymRefusal.WorkoutOpen, is GymRefusal.WorkoutFinished, GymRefusal.WorkoutUndated, is GymRefusal.MovementUnknown,
    GymRefusal.Reps, GymRefusal.NoteTooLong, GymRefusal.SetLoadBound, GymRefusal.SetLoadFloor, GymRefusal.SetsSpent, is GymRefusal.OtherSet,
    GymRefusal.PlanAbsent, is GymRefusal.MovementAbsent, is GymRefusal.MovementLogged, GymRefusal.MovementRepeated -> Refusal.Other
    // And only a weigh-in by these.
    GymRefusal.BodyWeight, GymRefusal.WeighInAhead -> Refusal.Other
    // And only a note or a decision on a proposal by these.
    GymRefusal.NoteBlank, GymRefusal.CoachNoteTooLong, GymRefusal.NotesFull, is GymRefusal.ProposalSettled,
    is GymRefusal.ProposalOutdated -> Refusal.Other
}
